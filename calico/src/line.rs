//! Content lines (RFC 5545 §3.1).

use std::{borrow::Cow, num::NonZeroUsize, str::Utf8Error};

use crate::{
    codec::{self, Codec},
    error::{LineError, ReadError, ReadErrorKind, ReservedNameError},
    fold::{Folded, Tokens},
    param::{ParamCodec, ParamKind},
    storage::Storage,
    value::Name,
};

/// The longest permitted physical line, excluding its terminator (RFC 5545 §3.1).
const MAX_LINE_OCTETS: usize = 75;

/// Iterates over the non-blank logical lines of a source, leaving folds in place.
pub(crate) struct Lines<'a> {
    rest: &'a [u8],
    next_line: NonZeroUsize,
}

impl<'a> Lines<'a> {
    pub(crate) fn new(source: &'a [u8]) -> Self {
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
            if !Folded(line).is_empty() {
                return Some((source_line, line));
            }
        }
        None
    }
}

type ParamValueOf<'t, P> = <<P as ParamKind>::Codec as ParamCodec>::Value<'t>;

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
    line: Storage<'a>,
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
pub(crate) const fn is_name(name: &str) -> bool {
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
    pub(crate) fn parse(line: Storage<'a>, source_line: NonZeroUsize) -> Result<Self, LineError> {
        let mut bytes = Folded(&line).tokens();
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
            unquoted(bytes.clone(), b':')
                .next()
                .or_else(|| bytes.find(|&(_, b)| b == b':').map(|(offset, _)| offset))
                .ok_or(LineError::MissingColon)?
        };

        Ok(Self {
            line,
            name_end,
            value_start: colon + 1,
            source_line: Some(source_line),
        })
    }

    /// Creates a property whose name need not be known at compile time.
    ///
    /// Where the name is known, prefer to describe the property with a
    /// [`PropertyKind`](crate::property::PropertyKind) and to use [`ViewMut`](crate::ViewMut).
    ///
    /// ```
    /// use calico::{Property, property::Text, value::Name};
    ///
    /// let name = Name::new("X-WR-CALNAME")?;
    /// let property = Property::new::<Text>(name, &"Work, etc.".into())?;
    /// assert_eq!(&*property.raw_value(), br"Work\, etc.");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// Properties which `calico` does not know are assumed by other software to be text. If the
    /// value is anything else, then its type should be declared by setting the `VALUE` parameter
    /// with [`Property::set_param_values`], unless the codec already does so.
    pub fn new<C: Codec>(
        name: &Name,
        value: &C::Value<'_>,
    ) -> Result<Property<'static>, ReservedNameError> {
        match codec::is_reserved(name.as_str()) {
            true => Err(ReservedNameError),
            false => Ok(codec::encode::<C>(name.as_str(), None, value)),
        }
    }

    /// Builds a property from parts which are already encoded.
    pub(crate) fn from_encoded(name: &str, params: &str, value: &str) -> Property<'static> {
        debug_assert!(is_name(name));
        debug_assert!(!params.contains('\n') && !value.contains('\n'));
        let line = format!("{name}{params}:{value}");
        Property {
            name_end: name.len(),
            value_start: line.len() - value.len(),
            line: Storage::Owned(line.into_bytes()),
            source_line: None,
        }
    }

    /// The name of this property as written.
    pub fn name(&self) -> Cow<'_, str> {
        lossy(Folded(&self.line[..self.name_end]))
    }

    /// Returns `true` iff this property has the given name, ignoring case.
    pub fn is_named(&self, name: &str) -> bool {
        eq_ignore_case(Folded(&self.line[..self.name_end]), name)
    }

    /// The value of this property as written, except that folds are removed.
    pub fn raw_value(&self) -> Cow<'_, [u8]> {
        self.value().unfold()
    }

    pub(crate) fn value(&self) -> Folded<'_> {
        Folded(&self.line[self.value_start..])
    }

    /// Interprets the value of this property using a codec of your choice.
    ///
    /// This is most useful for properties with no
    /// [`PropertyKind`](crate::property::PropertyKind), since any such property can be read as
    /// [`Text`](crate::property::Text).
    pub fn read_as<C: Codec>(&self) -> Result<C::Value<'_>, ReadError> {
        C::read(self).map_err(|kind| ReadError::new(self.name().into_owned(), self, kind))
    }

    /// The 1-based line number of this property, or `None` if it did not come from a source.
    pub fn source_line(&self) -> Option<NonZeroUsize> {
        self.source_line
    }

    /// Iterates over the parameters in the order they were written.
    pub fn params(&self) -> impl Iterator<Item = Param<'_>> {
        let span = &self.line[self.name_end..self.value_start - 1];
        split_unquoted(Folded(span), b';')
            .filter(|param| !param.is_empty())
            .map(Param::parse)
    }

    /// Reads a parameter, or returns `None` if it is absent. If it is repeated, the first
    /// occurrence is used.
    pub fn param<P: ParamKind>(&self) -> Result<Option<ParamValueOf<'_, P>>, ReadError> {
        self.params()
            .find(|param| param.is_named(P::NAME))
            .map(|param| P::Codec::read(param).map_err(|kind| ReadError::new(P::NAME, self, kind)))
            .transpose()
    }

    /// Sets a parameter, replacing any previous occurrences.
    pub fn set_param<P: ParamKind>(&mut self, value: &ParamValueOf<'_, P>) -> &mut Self {
        const { assert!(is_name(P::NAME), "invalid parameter name") }

        let param = encode_param(P::NAME, P::Codec::write(value), P::Codec::IS_QUOTED);
        self.replace_param(P::NAME, param.as_bytes());
        self
    }

    /// Sets a parameter whose name need not be known at compile time, replacing any previous
    /// occurrences. The values are quoted and escaped as necessary.
    ///
    /// Take care with `VALUE` and `ENCODING`, which must agree with the value of the property.
    pub fn set_param_values<'v>(
        &mut self,
        name: &Name,
        values: impl IntoIterator<Item = Cow<'v, str>>,
    ) -> &mut Self {
        let param = encode_param(name.as_str(), values, false);
        self.replace_param(name.as_str(), param.as_bytes());
        self
    }

    /// Removes every occurrence of a parameter.
    pub fn remove_param<P: ParamKind>(&mut self) {
        self.replace_param(P::NAME, b"");
    }

    fn replace_param(&mut self, name: &str, replacement: &[u8]) {
        let value = self.raw_value().into_owned();
        self.rewrite(|param| param.is_named(name), replacement, &value);
    }

    /// Modifies the value, keeping every parameter which still applies.
    ///
    /// If this has no effect on the value, then the property is not changed at all, even if it is
    /// not written in the way that `calico` would.
    pub(crate) fn update<C: Codec>(
        &mut self,
        explicit_value_type: Option<&'static str>,
        update: impl FnOnce(&mut C::Value<'_>),
    ) -> Result<(), ReadErrorKind> {
        // The name is irrelevant, since only the parameters and value are used.
        let encode = |value: &C::Value<'_>| codec::encode::<C>("X", explicit_value_type, value);
        let mut value = C::read(self)?;
        let before = encode(&value);
        update(&mut value);
        let after = encode(&value);
        let inapplicable = C::inapplicable_params(&value);
        drop(value);
        if before == after {
            return Ok(());
        }

        let is_written = |param: &Param<'_>| {
            let mut written = before.params().chain(after.params());
            written.any(|other| param.is_named(&other.name()))
        };
        let is_removed = |param: &Param<'_>| {
            let is_untrue = param.is_named("VALUE")
                && !param.text().is_ok_and(|declared| {
                    let mut types = C::DEFAULT_TYPES.iter();
                    types.any(|ty| declared.eq_ignore_ascii_case(ty))
                });
            is_untrue
                || param.is_named("ENCODING")
                || is_written(param)
                || inapplicable.iter().any(|name| param.is_named(name))
        };
        let params = &after.line[after.name_end..after.value_start - 1];
        self.rewrite(is_removed, params, &after.raw_value());
        Ok(())
    }

    /// Replaces some of the parameters, and the value. The replacements must be valid and unfolded.
    fn rewrite(&mut self, is_removed: impl Fn(&Param<'_>) -> bool, params: &[u8], value: &[u8]) {
        let name = Folded(&self.line[..self.name_end]).unfold();
        let name_end = name.len();
        let mut line = Vec::with_capacity(self.line.len() + params.len());
        line.extend_from_slice(&name);
        for param in self.params().filter(|param| !is_removed(param)) {
            let param = param.source.unfold();
            line.push(b';');
            line.extend_from_slice(&param);
            // An unbalanced quote would extend over whatever follows.
            if param.iter().filter(|&&b| b == b'"').count() % 2 != 0 {
                line.push(b'"');
            }
        }
        line.extend_from_slice(params);
        line.push(b':');
        let value_start = line.len();
        line.extend_from_slice(value);

        self.name_end = name_end;
        self.value_start = value_start;
        self.line = Storage::Owned(line);
    }

    /// Detaches the property from its source. If the source is a `Bytes`, this copies nothing, and
    /// the property continues to keep the source alive.
    pub fn into_owned(self) -> Property<'static> {
        Property {
            line: self.line.into_owned(),
            ..self
        }
    }

    pub(crate) fn write_to(&self, out: &mut Vec<u8>) {
        write_folded(&Folded(&self.line).unfold(), out);
    }
}

impl PartialEq for Property<'_> {
    fn eq(&self, other: &Self) -> bool {
        fn content<'l>(line: &'l Storage<'_>) -> impl Iterator<Item = u8> + use<'l> {
            Folded(line).tokens().map(|(_, b)| b)
        }
        content(&self.line).eq(content(&other.line))
    }
}

impl Eq for Property<'_> {}

impl std::fmt::Debug for Property<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Property({:?})", lossy(Folded(&self.line)))
    }
}

/// A property parameter.
#[derive(Debug, Clone, Copy)]
pub struct Param<'t> {
    source: Folded<'t>,
    name: Folded<'t>,
    value: Folded<'t>,
}

impl<'t> Param<'t> {
    fn parse(source: Folded<'t>) -> Self {
        let equals = source.tokens().find(|&(_, b)| b == b'=');
        let (name, value) = match equals {
            Some((offset, _)) => (&source.0[..offset], &source.0[offset + 1..]),
            None => (source.0, &[][..]),
        };
        Self {
            source,
            name: Folded(name),
            value: Folded(value),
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

    /// The entire value, without quotes and with RFC 6868 escapes decoded.
    ///
    /// This is appropriate for parameters which are not lists, since it does not require commas
    /// to have been quoted.
    pub fn text(&self) -> Result<Cow<'t, str>, Utf8Error> {
        decode_param_value(self.value)
    }

    /// Returns `true` iff each of the comma-separated values is quoted.
    pub(crate) fn is_quoted(&self) -> bool {
        split_unquoted(self.value, b',').all(|value| {
            let value = value.unfold();
            value.len() >= 2 && value.starts_with(b"\"") && value.ends_with(b"\"")
        })
    }

    /// Iterates over the comma-separated values, without quotes and with RFC 6868 escapes decoded.
    pub fn values(&self) -> impl Iterator<Item = Result<Cow<'t, str>, Utf8Error>> + use<'t> {
        split_unquoted(self.value, b',').map(decode_param_value)
    }
}

fn decode_param_value(span: Folded<'_>) -> Result<Cow<'_, str>, Utf8Error> {
    fn unquote(s: &str) -> &str {
        s.strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(s)
    }

    Ok(match span.to_str()? {
        Cow::Borrowed(s) => unescape_param(unquote(s)),
        Cow::Owned(s) => unescape_param(unquote(&s)).into_owned().into(),
    })
}

/// Decodes the escapes of RFC 6868 §3.
fn unescape_param(s: &str) -> Cow<'_, str> {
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

/// Encodes a parameter, including the preceding semicolon. Values are quoted if `is_quoted` is set or
/// if they would otherwise be ambiguous.
pub(crate) fn encode_param<'v>(
    name: &str,
    values: impl IntoIterator<Item = Cow<'v, str>>,
    is_quoted: bool,
) -> String {
    let mut out = format!(";{name}=");
    for (i, value) in values.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let quote = if is_quoted || value.contains([',', ';', ':']) {
            "\""
        } else {
            ""
        };
        out.push_str(quote);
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
        out.push_str(quote);
    }
    out
}

/// Yields the offsets of each unquoted `target`.
fn unquoted(bytes: Tokens<'_>, target: u8) -> impl Iterator<Item = usize> + use<'_> {
    let mut quoted = false;
    bytes.filter_map(move |(offset, b)| {
        quoted ^= b == b'"';
        (b == target && !quoted).then_some(offset)
    })
}

fn split_unquoted(span: Folded<'_>, separator: u8) -> impl Iterator<Item = Folded<'_>> {
    split_at_offsets(span, unquoted(span.tokens(), separator))
}

/// Splits a span at single-byte separators located at the given offsets.
pub(crate) fn split_at_offsets<'t>(
    span: Folded<'t>,
    offsets: impl Iterator<Item = usize>,
) -> impl Iterator<Item = Folded<'t>> {
    let mut start = 0;
    offsets.chain([span.0.len()]).map(move |end| {
        let part = Folded(&span.0[start..end]);
        start = end + 1;
        part
    })
}

fn eq_ignore_case(span: Folded<'_>, s: &str) -> bool {
    let bytes = span.tokens().map(|(_, b)| b.to_ascii_lowercase());
    bytes.eq(s.bytes().map(|b| b.to_ascii_lowercase()))
}

fn lossy(span: Folded<'_>) -> Cow<'_, str> {
    match span.unfold() {
        Cow::Borrowed(bytes) => String::from_utf8_lossy(bytes),
        Cow::Owned(bytes) => String::from_utf8_lossy(&bytes).into_owned().into(),
    }
}

/// Writes a line which contains no folds, adding folds and a terminator.
pub(crate) fn write_folded(mut line: &[u8], out: &mut Vec<u8>) {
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
