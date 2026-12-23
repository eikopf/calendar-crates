//! Content lines (RFC 5545 §3.1).

use std::{borrow::Cow, num::NonZeroUsize, str::Utf8Error};

use super::param::ParamKind;
use crate::parser::escaped::{Escaped, IterOffsets};

/// The longest permitted physical line, excluding its terminator (RFC 5545 §3.1).
const MAX_LINE_OCTETS: usize = 75;

/// Iterates over the non-blank logical lines of a source, leaving folds in place.
pub(super) struct Lines<'a> {
    rest: &'a [u8],
    next_line: NonZeroUsize,
}

impl<'a> Lines<'a> {
    pub(super) fn new(source: &'a [u8]) -> Self {
        Self {
            rest: source.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(source),
            next_line: NonZeroUsize::MIN,
        }
    }
}

impl<'a> Iterator for Lines<'a> {
    type Item = (NonZeroUsize, &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        while !self.rest.is_empty() {
            let source_line = self.next_line;
            let mut end = self.rest.len();
            let mut next = self.rest.len();

            for (i, _) in self.rest.iter().enumerate().filter(|&(_, &b)| b == b'\n') {
                self.next_line = self.next_line.saturating_add(1);
                if !matches!(self.rest.get(i + 1), Some(b' ' | b'\t')) {
                    end = i;
                    next = i + 1;
                    break;
                }
            }

            let line = &self.rest[..end];
            let terminated = next > end;
            self.rest = &self.rest[next..];

            let line = match line {
                [line @ .., b'\r'] if terminated => line,
                line => line,
            };
            if !Escaped(line).is_empty() {
                return Some((source_line, line));
            }
        }
        None
    }
}

/// The reason a line is not a property.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LineError {
    #[error("line does not start with a property name")]
    InvalidName,
    #[error("line has no ':' separating its name from its value")]
    MissingColon,
}

/// A property, stored as an uninterpreted content line.
///
/// Equality compares names, parameters, and values as written, ignoring folds and the position in
/// the source.
#[derive(Clone)]
pub struct Property<'a> {
    // INVARIANTS:
    // - `line` has the form `name *(";" param) ":" value`, and every newline in it is part of a
    //   fold; hence it cannot be mistaken for more than one line when written
    // - `name_end` is the offset of the first ';' or ':'
    // - `value_start` is the offset following the ':'
    line: Cow<'a, [u8]>,
    name_end: usize,
    value_start: usize,
    source_line: Option<NonZeroUsize>,
}

/// Names are not restricted to the RFC 5545 grammar, since e.g. `X-LOTUS-CHILD_UID` occurs in
/// practice. The bytes excluded here are those that would make a line ambiguous.
const fn is_name_byte(b: u8) -> bool {
    b.is_ascii_graphic() && !matches!(b, b'"' | b',' | b':' | b';' | b'=')
}

/// Returns `true` iff `name` can be written as a property or parameter name.
pub(super) const fn is_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !is_name_byte(bytes[i]) {
            return false;
        }
        i += 1;
    }
    !bytes.is_empty()
}

impl<'a> Property<'a> {
    /// Parses a single line, which must contain no newlines other than folds.
    pub(super) fn parse(line: &'a [u8], source_line: NonZeroUsize) -> Result<Self, LineError> {
        let mut bytes = IterOffsets::new(line);
        let mut has_name = false;
        let (name_end, delimiter) = loop {
            match bytes.next() {
                Some((offset, b @ (b':' | b';'))) if has_name => break (offset, b),
                Some((_, b)) if is_name_byte(b) => has_name = true,
                Some(_) => return Err(LineError::InvalidName),
                None if has_name => return Err(LineError::MissingColon),
                None => return Err(LineError::InvalidName),
            }
        };

        let colon = if delimiter == b':' {
            name_end
        } else {
            // An unbalanced quote would hide the separator, so fall back to the first colon.
            unquoted(bytes, b':')
                .next()
                .or_else(|| bytes.find(|&(_, b)| b == b':').map(|(offset, _)| offset))
                .ok_or(LineError::MissingColon)?
        };

        Ok(Self {
            line: line.into(),
            name_end,
            value_start: colon + 1,
            source_line: Some(source_line),
        })
    }

    /// Builds a property from parts which are already encoded.
    pub(super) fn from_encoded(name: &str, params: &str, value: &str) -> Property<'static> {
        debug_assert!(is_name(name));
        debug_assert!(!params.contains('\n') && !value.contains('\n'));
        let line = format!("{name}{params}:{value}");
        Property {
            name_end: name.len(),
            value_start: line.len() - value.len(),
            line: line.into_bytes().into(),
            source_line: None,
        }
    }

    /// The name of this property as written.
    pub fn name(&self) -> Cow<'_, str> {
        lossy(Escaped(&self.line[..self.name_end]))
    }

    /// Returns `true` iff this property has the given name, ignoring case.
    pub fn is_named(&self, name: &str) -> bool {
        eq_ignore_case(Escaped(&self.line[..self.name_end]), name)
    }

    /// The value of this property as written, except that folds are removed.
    pub fn raw_value(&self) -> Cow<'_, [u8]> {
        self.value().into_escaped_bytes()
    }

    pub(super) fn value(&self) -> Escaped<'_> {
        Escaped(&self.line[self.value_start..])
    }

    /// The 1-based line number of this property, or `None` if it did not come from a source.
    pub fn source_line(&self) -> Option<NonZeroUsize> {
        self.source_line
    }

    /// Iterates over the parameters in the order they were written.
    pub fn params(&self) -> impl Iterator<Item = Param<'_>> {
        let span = &self.line[self.name_end..self.value_start - 1];
        split_unquoted(Escaped(span), b';')
            .filter(|param| !param.is_empty())
            .map(Param::parse)
    }

    /// Reads a parameter, or `None` if it is absent or its value is not a valid `P`.
    pub fn param<P: ParamKind>(&self) -> Option<P::Value<'_>> {
        self.params()
            .find(|param| param.is_named(P::NAME))
            .and_then(|param| param.values().next()?.ok())
            .and_then(P::read)
    }

    /// Sets a parameter, replacing any previous occurrences.
    pub fn set_param<P: ParamKind>(&mut self, value: &P::Value<'_>) -> &mut Self {
        const { assert!(is_name(P::NAME), "invalid parameter name") }

        let mut line = Escaped(&self.line[..self.name_end])
            .into_escaped_bytes()
            .into_owned();
        let name_end = line.len();
        for param in self.params().filter(|param| !param.is_named(P::NAME)) {
            line.push(b';');
            line.extend_from_slice(&param.source.into_escaped_bytes());
        }
        line.extend_from_slice(encode_param(P::NAME, &P::write(value)).as_bytes());
        line.push(b':');
        let value_start = line.len();
        line.extend_from_slice(&self.raw_value());

        self.line = line.into();
        self.name_end = name_end;
        self.value_start = value_start;
        self
    }

    /// Detaches the property from its source.
    pub fn into_owned(self) -> Property<'static> {
        Property {
            line: self.line.into_owned().into(),
            ..self
        }
    }

    pub(super) fn write_to(&self, out: &mut Vec<u8>) {
        write_folded(&Escaped(&self.line).into_escaped_bytes(), out);
    }
}

impl PartialEq for Property<'_> {
    fn eq(&self, other: &Self) -> bool {
        let bytes = |line| IterOffsets::new(line).map(|(_, b)| b);
        bytes(&self.line).eq(bytes(&other.line))
    }
}

impl Eq for Property<'_> {}

impl std::fmt::Debug for Property<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Property({:?})", lossy(Escaped(&self.line)))
    }
}

/// A property parameter.
#[derive(Debug, Clone, Copy)]
pub struct Param<'t> {
    source: Escaped<'t>,
    name: Escaped<'t>,
    value: Escaped<'t>,
}

impl<'t> Param<'t> {
    fn parse(source: Escaped<'t>) -> Self {
        let equals = IterOffsets::new(source.0).find(|&(_, b)| b == b'=');
        let (name, value) = match equals {
            Some((offset, _)) => (&source.0[..offset], &source.0[offset + 1..]),
            None => (source.0, &[][..]),
        };
        Self {
            source,
            name: Escaped(name),
            value: Escaped(value),
        }
    }

    /// The name of this parameter as written.
    pub fn name(&self) -> Cow<'t, str> {
        lossy(self.name)
    }

    /// Returns `true` iff this parameter has the given name, ignoring case.
    pub fn is_named(&self, name: &str) -> bool {
        eq_ignore_case(self.name, name)
    }

    /// Iterates over the comma-separated values, removing quotes and decoding RFC 6868 escapes.
    pub fn values(&self) -> impl Iterator<Item = Result<Cow<'t, str>, Utf8Error>> + use<'t> {
        split_unquoted(self.value, b',').map(|value| {
            let value = value.try_into_cow_str()?;
            Ok(match value {
                Cow::Borrowed(s) => decode_param_value(unquote(s)),
                Cow::Owned(s) => decode_param_value(unquote(&s)).into_owned().into(),
            })
        })
    }
}

fn unquote(s: &str) -> &str {
    s.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(s)
}

/// Decodes the escapes of RFC 6868 §3.
fn decode_param_value(s: &str) -> Cow<'_, str> {
    if !s.contains('^') {
        return s.into();
    }
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        let decoded = match (c, chars.peek()) {
            ('^', Some('n')) => '\n',
            ('^', Some('\'')) => '"',
            ('^', Some('^')) => '^',
            _ => {
                out.push(c);
                continue;
            }
        };
        out.push(decoded);
        chars.next();
    }
    out.into()
}

/// Encodes a parameter, including the preceding semicolon.
pub(super) fn encode_param(name: &str, value: &str) -> String {
    let quote = if value.contains([',', ';', ':']) {
        "\""
    } else {
        ""
    };
    let mut out = format!(";{name}={quote}");
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '^' => out.push_str("^^"),
            '"' => out.push_str("^'"),
            '\r' if chars.peek() == Some(&'\n') => {}
            '\r' | '\n' => out.push_str("^n"),
            c => out.push(c),
        }
    }
    out + quote
}

/// Yields the offsets of each unquoted `target`.
fn unquoted(bytes: IterOffsets<'_>, target: u8) -> impl Iterator<Item = usize> + use<'_> {
    let mut quoted = false;
    bytes.filter_map(move |(offset, b)| {
        quoted ^= b == b'"';
        (b == target && !quoted).then_some(offset)
    })
}

fn split_unquoted(span: Escaped<'_>, separator: u8) -> impl Iterator<Item = Escaped<'_>> {
    split_at_offsets(span, unquoted(IterOffsets::new(span.0), separator))
}

/// Splits a span at single-byte separators located at the given offsets.
pub(super) fn split_at_offsets<'t>(
    span: Escaped<'t>,
    offsets: impl Iterator<Item = usize>,
) -> impl Iterator<Item = Escaped<'t>> {
    let mut start = 0;
    offsets.chain([span.0.len()]).map(move |end| {
        let part = Escaped(&span.0[start..end]);
        start = end + 1;
        part
    })
}

fn eq_ignore_case(span: Escaped<'_>, s: &str) -> bool {
    let bytes = IterOffsets::new(span.0).map(|(_, b)| b.to_ascii_lowercase());
    bytes.eq(s.bytes().map(|b| b.to_ascii_lowercase()))
}

fn lossy(span: Escaped<'_>) -> Cow<'_, str> {
    match span.into_escaped_bytes() {
        Cow::Borrowed(bytes) => String::from_utf8_lossy(bytes),
        Cow::Owned(bytes) => String::from_utf8_lossy(&bytes).into_owned().into(),
    }
}

/// Writes a line which contains no folds, adding folds and a terminator.
pub(super) fn write_folded(mut line: &[u8], out: &mut Vec<u8>) {
    let is_continuation = |b: u8| b & 0b1100_0000 == 0b1000_0000;

    let mut limit = MAX_LINE_OCTETS;
    while line.len() > limit {
        // Avoid splitting characters, if the line is indeed UTF-8.
        let cut = (limit - 3..=limit)
            .rev()
            .find(|&i| !is_continuation(line[i]))
            .unwrap_or(limit);
        out.extend_from_slice(&line[..cut]);
        out.extend_from_slice(b"\r\n ");
        line = &line[cut..];
        limit = MAX_LINE_OCTETS - 1;
    }
    out.extend_from_slice(line);
    out.extend_from_slice(b"\r\n");
}
