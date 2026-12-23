//! Conversions between property values and their wire format.

use std::{borrow::Cow, marker::PhantomData, str::Utf8Error};

use base64::{Engine, prelude::BASE64_STANDARD};

use crate::{
    error::{ReadError, ReadErrorKind},
    fold::Folded,
    line::{Property, encode_param, is_name, split_at_offsets},
    property::PropertyKind,
    value::{
        self, Attachment, DateTime, DateTimeOrDate, ExDateSeq, RDateSeq, StyledDescription,
        TimeFormat, TriggerValue, Uri, Utc, WireValue, comma_separated, parse_all,
    },
};

/// The encoded parts of a property which depend on its value.
#[derive(Default)]
pub struct Encoded {
    /// The value type, if it differs from the default of the property.
    value_type: Option<Cow<'static, str>>,
    params: String,
    value: String,
}

impl Encoded {
    fn new(value: String) -> Self {
        Self {
            value,
            ..Self::default()
        }
    }

    fn wire(value: &impl WireValue) -> Self {
        let mut out = String::new();
        value.write(&mut out);
        Self::new(out)
    }

    /// Line breaks cannot occur in a URI, but [`Uri`] does not rule them out.
    fn uri(uri: &Uri) -> Self {
        Self::new(uri.as_str().replace('\r', "%0D").replace('\n', "%0A"))
    }

    fn base64(data: &[u8]) -> Self {
        Self {
            value_type: Some("BINARY".into()),
            params: encode_param("ENCODING", ["BASE64".into()], false),
            value: BASE64_STANDARD.encode(data),
        }
    }

    /// The value type which must be declared, if any.
    pub(crate) fn value_type(self) -> Option<Cow<'static, str>> {
        self.value_type
    }

    fn typed(mut self, value_type: impl Into<Cow<'static, str>>) -> Self {
        self.value_type = Some(value_type.into());
        self
    }
}

/// A conversion between the wire format of a property and a typed value.
///
/// This trait is implemented by the codecs in [`property`](crate::property), and cannot be
/// implemented outside of this crate.
pub trait Codec: sealed::Sealed {
    /// The typed value, which may borrow from the property.
    type Value<'t>;

    /// The value types which may be declared, but need not be, for a value whose encoding does not
    /// call for any particular one. The first is the most typical.
    #[doc(hidden)]
    const DEFAULT_TYPES: &'static [&'static str];

    /// Returns `true` iff a property which can be read has a value that conforms to the grammar.
    #[doc(hidden)]
    fn is_strict(_property: &Property<'_>) -> bool {
        true
    }

    #[doc(hidden)]
    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind>;

    #[doc(hidden)]
    fn write(value: &Self::Value<'_>) -> Encoded;

    /// Returns the parameters which have no meaning in combination with a value.
    #[doc(hidden)]
    fn inapplicable_params(_value: &Self::Value<'_>) -> &'static [&'static str] {
        &[]
    }
}

/// A codec which can represent some invalid values faithfully, using a less precise type.
pub trait LenientCodec: Codec {
    /// The less precise type.
    type Lenient<'t>;

    #[doc(hidden)]
    fn read_lenient<'t>(property: &'t Property<'_>) -> Result<Self::Lenient<'t>, ReadErrorKind>;
}

mod sealed {
    pub trait Sealed {}
}

pub(crate) fn write<P: PropertyKind>(value: &<P::Codec as Codec>::Value<'_>) -> Property<'static> {
    const {
        assert!(is_name(P::NAME), "invalid property name");
        assert!(!is_reserved(P::NAME), "BEGIN and END are not properties");
    }
    encode::<P::Codec>(P::NAME, P::EXPLICIT_VALUE_TYPE, value)
}

/// Returns `true` iff `name` delimits components, and so cannot be the name of a property.
pub(crate) const fn is_reserved(name: &str) -> bool {
    name.eq_ignore_ascii_case("BEGIN") || name.eq_ignore_ascii_case("END")
}

/// Builds a property from a name, which must be valid and not reserved, and a value.
pub(crate) fn encode<C: Codec>(
    name: &str,
    explicit_value_type: Option<&'static str>,
    value: &C::Value<'_>,
) -> Property<'static> {
    let Encoded {
        value_type,
        mut params,
        value,
    } = C::write(value);
    if let Some(value_type) = value_type.or(explicit_value_type.map(Cow::Borrowed)) {
        params += &encode_param("VALUE", [value_type], false);
    }
    Property::from_encoded(name, &params, &value)
}

impl ReadError {
    pub(crate) fn new(
        name: impl Into<Cow<'static, str>>,
        property: &Property<'_>,
        kind: ReadErrorKind,
    ) -> Self {
        Self {
            name: name.into(),
            source_line: property.source_line(),
            kind,
        }
    }
}

// ============================================================================
// Text
// ============================================================================

/// Decodes the escapes of RFC 5545 §3.3.11, copying only if there are folds or escapes.
fn decode_text(span: Folded<'_>) -> Result<Cow<'_, str>, Utf8Error> {
    if !span.0.contains(&b'\\') {
        return span.to_str();
    }

    let mut out = Vec::with_capacity(span.0.len());
    let mut bytes = span.tokens().map(|(_, b)| b);
    while let Some(b) = bytes.next() {
        if b != b'\\' {
            out.push(b);
            continue;
        }
        match bytes.next() {
            Some(b'n' | b'N') => out.push(b'\n'),
            Some(b @ (b'\\' | b';' | b',')) => out.push(b),
            Some(b) => out.extend([b'\\', b]),
            None => out.push(b'\\'),
        }
    }
    match String::from_utf8(out) {
        Ok(text) => Ok(text.into()),
        Err(error) => Err(error.utf8_error()),
    }
}

/// Encodes text such that the result contains no line breaks.
fn encode_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' | ';' | ',' => out.extend(['\\', c]),
            '\r' if chars.peek() == Some(&'\n') => {}
            '\r' | '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out
}

/// Returns `true` iff text conforms to RFC 5545 §3.3.11, given that `separators` need not be escaped.
fn is_strict_text(span: Folded<'_>, separators: &[u8]) -> bool {
    let mut bytes = span.tokens().map(|(_, b)| b);
    while let Some(b) = bytes.next() {
        let conforms = match b {
            b'\\' => matches!(bytes.next(), Some(b'\\' | b';' | b',' | b'n' | b'N')),
            b';' | b',' => separators.contains(&b),
            b => b == b'\t' || !b.is_ascii_control(),
        };
        if !conforms {
            return false;
        }
    }
    true
}

/// Splits text at unescaped separators.
fn split_text(span: Folded<'_>, separator: u8) -> impl Iterator<Item = Folded<'_>> {
    let mut escaped = false;
    let offsets = span.tokens().filter_map(move |(offset, b)| {
        let separates = b == separator && !escaped;
        escaped = b == b'\\' && !escaped;
        separates.then_some(offset)
    });
    split_at_offsets(span, offsets)
}

/// A single text value.
#[derive(Debug, Clone, Copy)]
pub enum Text {}

impl sealed::Sealed for Text {}
impl Codec for Text {
    type Value<'t> = Cow<'t, str>;

    const DEFAULT_TYPES: &'static [&'static str] = &["TEXT"];

    fn is_strict(property: &Property<'_>) -> bool {
        is_strict_text(property.value(), b"")
    }

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        Ok(decode_text(property.value())?)
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        Encoded::new(encode_text(value))
    }
}

/// A comma-separated list of text values.
#[derive(Debug, Clone, Copy)]
pub enum TextList {}

impl sealed::Sealed for TextList {}
impl Codec for TextList {
    type Value<'t> = Vec<Cow<'t, str>>;

    const DEFAULT_TYPES: &'static [&'static str] = &["TEXT"];

    fn is_strict(property: &Property<'_>) -> bool {
        is_strict_text(property.value(), b",")
    }

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        split_text(property.value(), b',')
            .map(|item| Ok(decode_text(item)?))
            .collect()
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        let items: Vec<_> = value.iter().map(|item| encode_text(item)).collect();
        Encoded::new(items.join(","))
    }
}

/// A text value which is a unique identifier.
#[derive(Debug, Clone, Copy)]
pub enum UidText {}

impl sealed::Sealed for UidText {}
impl Codec for UidText {
    type Value<'t> = Cow<'t, value::Uid>;

    const DEFAULT_TYPES: &'static [&'static str] = &["TEXT"];

    fn is_strict(property: &Property<'_>) -> bool {
        is_strict_text(property.value(), b"")
    }

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        Ok(value::Uid::from_cow(decode_text(property.value())?))
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        Encoded::new(encode_text(value.as_str()))
    }
}

/// A URI or calendar user address.
#[derive(Debug, Clone, Copy)]
pub enum UriRef {}

impl sealed::Sealed for UriRef {}
impl Codec for UriRef {
    type Value<'t> = Cow<'t, Uri>;

    const DEFAULT_TYPES: &'static [&'static str] = &["URI", "CAL-ADDRESS"];

    fn is_strict(property: &Property<'_>) -> bool {
        property.value().to_str().is_ok_and(|uri| {
            let is_visible = |c: char| !c.is_ascii_control() && c != ' ';
            uri.chars().all(is_visible) && calendar_types::string::Uri::new(&uri).is_ok()
        })
    }

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        Ok(Uri::from_cow(property.value().to_str()?))
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        Encoded::uri(value)
    }
}

/// The value of `REQUEST-STATUS`.
#[derive(Debug, Clone, Copy)]
pub enum RequestStatus {}

impl sealed::Sealed for RequestStatus {}
impl Codec for RequestStatus {
    type Value<'t> = value::RequestStatus;

    const DEFAULT_TYPES: &'static [&'static str] = &["TEXT"];

    fn is_strict(property: &Property<'_>) -> bool {
        let span = property.value();
        is_strict_text(span, b";") && matches!(split_text(span, b';').count(), 2 | 3)
    }

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        let span = property.value();
        let mut parts = split_text(span, b';');
        let text = |part| Ok::<_, Utf8Error>(Box::<str>::from(decode_text(part)?));

        let code = parts.next().expect("splitting yields at least one part");
        let description = parts.next().unwrap_or(Folded(b""));
        // Any further semicolons should have been escaped, and so belong to the data.
        let exception_data = parts.next().map(|data| {
            let start = data.0.as_ptr() as usize - span.0.as_ptr() as usize;
            Folded(&span.0[start..])
        });
        Ok(value::RequestStatus {
            code: parse_all(code, value::StatusCode::parse)?,
            description: text(description)?,
            exception_data: exception_data.map(text).transpose()?,
        })
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        let mut encoded = Encoded::wire(&value.code);
        for text in [Some(&value.description), value.exception_data.as_ref()]
            .into_iter()
            .flatten()
        {
            encoded.value += ";";
            encoded.value += &encode_text(text);
        }
        encoded
    }
}

// ============================================================================
// Structured values
// ============================================================================

/// A value whose wire format does not depend on any parameters.
#[derive(Debug, Clone, Copy)]
pub struct Wire<T>(PhantomData<T>);

impl<T> sealed::Sealed for Wire<T> {}
impl<T: WireValue> Codec for Wire<T> {
    type Value<'t> = T;

    const DEFAULT_TYPES: &'static [&'static str] = &[T::VALUE_TYPE];

    fn is_strict(property: &Property<'_>) -> bool {
        let value = property.raw_value();
        str::from_utf8(&value).is_ok_and(T::is_strict)
    }

    fn read(property: &Property<'_>) -> Result<T, ReadErrorKind> {
        parse_all(property.value(), T::parse)
    }

    fn write(value: &T) -> Encoded {
        Encoded::wire(value)
    }
}

/// The parameters which do not apply to dates, nor to times in UTC (RFC 5545 §3.2.19).
const NO_ZONE: &[&str] = &["TZID"];

fn is_local(time: &DateTime<TimeFormat>) -> bool {
    time.marker == TimeFormat::Local
}

/// A date-time which must be in UTC, marking the moment at which something happened.
///
/// Timestamps which are not marked as UTC can be read leniently. If the result is
/// [`TimeFormat::Local`], it is relative to the [`TzId`](crate::param::TzId) parameter if there is
/// one, and is otherwise relative to an unknown time zone.
#[derive(Debug, Clone, Copy)]
pub enum Timestamp {}

impl sealed::Sealed for Timestamp {}
impl Codec for Timestamp {
    type Value<'t> = DateTime<Utc>;

    const DEFAULT_TYPES: &'static [&'static str] = &["DATE-TIME"];

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        parse_all(property.value(), DateTime::<Utc>::parse)
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        Encoded::wire(value)
    }

    fn inapplicable_params(_value: &Self::Value<'_>) -> &'static [&'static str] {
        NO_ZONE
    }
}

impl LenientCodec for Timestamp {
    type Lenient<'t> = DateTime<TimeFormat>;

    fn read_lenient<'t>(property: &'t Property<'_>) -> Result<Self::Lenient<'t>, ReadErrorKind> {
        parse_all(property.value(), value::date_time)
    }
}

/// A date-time, or a date marked by `VALUE=DATE`.
#[derive(Debug, Clone, Copy)]
pub enum DateOrDateTime {}

impl sealed::Sealed for DateOrDateTime {}
impl Codec for DateOrDateTime {
    type Value<'t> = DateTimeOrDate;

    const DEFAULT_TYPES: &'static [&'static str] = &["DATE-TIME"];

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        parse_all(property.value(), DateTimeOrDate::parse)
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        let encoded = Encoded::wire(value);
        match value {
            DateTimeOrDate::DateTime(_) => encoded,
            DateTimeOrDate::Date(_) => encoded.typed("DATE"),
        }
    }

    fn inapplicable_params(value: &Self::Value<'_>) -> &'static [&'static str] {
        match value {
            DateTimeOrDate::DateTime(time) if time.marker == TimeFormat::Local => &[],
            _ => NO_ZONE,
        }
    }
}

/// Returns `true` iff the first item of a comma-separated value contains `target`.
fn first_item_contains(span: Folded<'_>, target: u8) -> bool {
    let mut item = span.0.iter().take_while(|&&b| b != b',');
    item.any(|&b| b == target)
}

/// The value of `EXDATE`.
#[derive(Debug, Clone, Copy)]
pub enum ExDates {}

impl sealed::Sealed for ExDates {}
impl Codec for ExDates {
    type Value<'t> = ExDateSeq;

    const DEFAULT_TYPES: &'static [&'static str] = &["DATE-TIME"];

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        let span = property.value();
        if first_item_contains(span, b'T') {
            parse_all(span, comma_separated(value::date_time)).map(ExDateSeq::DateTime)
        } else {
            parse_all(span, comma_separated(value::date)).map(ExDateSeq::Date)
        }
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        match value {
            ExDateSeq::DateTime(date_times) => Encoded::wire(date_times),
            ExDateSeq::Date(dates) => Encoded::wire(dates).typed("DATE"),
        }
    }

    fn inapplicable_params(value: &Self::Value<'_>) -> &'static [&'static str] {
        match value {
            ExDateSeq::DateTime(times) if times.iter().any(is_local) => &[],
            _ => NO_ZONE,
        }
    }
}

/// The value of `RDATE`.
#[derive(Debug, Clone, Copy)]
pub enum RDates {}

impl sealed::Sealed for RDates {}
impl Codec for RDates {
    type Value<'t> = RDateSeq;

    const DEFAULT_TYPES: &'static [&'static str] = &["DATE-TIME"];

    fn is_strict(property: &Property<'_>) -> bool {
        let value = property.raw_value();
        str::from_utf8(&value).is_ok_and(Vec::<value::Period>::is_strict)
    }

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        let span = property.value();
        if first_item_contains(span, b'/') {
            parse_all(span, comma_separated(value::period)).map(RDateSeq::Period)
        } else if first_item_contains(span, b'T') {
            parse_all(span, comma_separated(value::date_time)).map(RDateSeq::DateTime)
        } else {
            parse_all(span, comma_separated(value::date)).map(RDateSeq::Date)
        }
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        match value {
            RDateSeq::DateTime(date_times) => Encoded::wire(date_times),
            RDateSeq::Date(dates) => Encoded::wire(dates).typed("DATE"),
            RDateSeq::Period(periods) => Encoded::wire(periods).typed("PERIOD"),
        }
    }

    fn inapplicable_params(value: &Self::Value<'_>) -> &'static [&'static str] {
        let is_zoned = match value {
            RDateSeq::DateTime(times) => times.iter().any(is_local),
            RDateSeq::Period(periods) => periods.iter().any(|period| match period {
                value::Period::Explicit { start, .. } | value::Period::Start { start, .. } => {
                    is_local(start)
                }
            }),
            RDateSeq::Date(_) => false,
        };
        if is_zoned { &[] } else { NO_ZONE }
    }
}

/// The value of `TRIGGER`.
#[derive(Debug, Clone, Copy)]
pub enum TriggerTime {}

impl sealed::Sealed for TriggerTime {}
impl Codec for TriggerTime {
    type Value<'t> = TriggerValue;

    const DEFAULT_TYPES: &'static [&'static str] = &["DURATION"];

    fn is_strict(property: &Property<'_>) -> bool {
        let value = property.raw_value();
        str::from_utf8(&value)
            .is_ok_and(|text| !text.contains('P') || value::SignedDuration::is_strict(text))
    }

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        let span = property.value();
        if span.0.contains(&b'P') {
            parse_all(span, value::SignedDuration::parse).map(TriggerValue::Duration)
        } else {
            parse_all(span, DateTime::<Utc>::parse).map(TriggerValue::DateTime)
        }
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        match value {
            TriggerValue::Duration(duration) => Encoded::wire(duration),
            TriggerValue::DateTime(date_time) => Encoded::wire(date_time).typed("DATE-TIME"),
        }
    }

    fn inapplicable_params(value: &Self::Value<'_>) -> &'static [&'static str] {
        match value {
            TriggerValue::Duration(_) => &[],
            TriggerValue::DateTime(_) => &["RELATED"],
        }
    }
}

// ============================================================================
// Values whose type is given by parameters
// ============================================================================

/// Returns the value of a parameter which is not a list.
pub(crate) fn param_text<'t>(property: &'t Property<'_>, name: &str) -> Option<Cow<'t, str>> {
    let param = property.params().find(|param| param.is_named(name))?;
    param.text().ok()
}

pub(crate) fn is_binary(property: &Property<'_>) -> bool {
    let is = |name, expected| {
        param_text(property, name).is_some_and(|value| value.eq_ignore_ascii_case(expected))
    };
    is("ENCODING", "BASE64") || is("VALUE", "BINARY")
}

fn decode_base64(property: &Property<'_>) -> Result<Vec<u8>, ReadErrorKind> {
    use base64::DecodeError::*;

    let value = property.raw_value();
    BASE64_STANDARD
        .decode(&value)
        .map_err(|error| ReadErrorKind::Syntax {
            offset: match error {
                InvalidByte(offset, _) | InvalidLastSymbol(offset, _) => offset,
                InvalidLength(_) | InvalidPadding => value.len(),
            },
        })
}

/// A URI or inline binary data.
#[derive(Debug, Clone, Copy)]
pub enum UriOrBinary {}

impl sealed::Sealed for UriOrBinary {}
impl Codec for UriOrBinary {
    type Value<'t> = Attachment<'t>;

    const DEFAULT_TYPES: &'static [&'static str] = &["URI"];

    fn is_strict(property: &Property<'_>) -> bool {
        is_binary(property) || UriRef::is_strict(property)
    }

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        if is_binary(property) {
            decode_base64(property).map(Attachment::Binary)
        } else {
            UriRef::read(property).map(Attachment::Uri)
        }
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        match value {
            Attachment::Uri(uri) => Encoded::uri(uri),
            Attachment::Binary(data) => Encoded::base64(data),
        }
    }
}

/// The value of `STRUCTURED-DATA`.
#[derive(Debug, Clone, Copy)]
pub enum Structured {}

impl sealed::Sealed for Structured {}
impl Codec for Structured {
    type Value<'t> = value::StructuredData<'t>;

    const DEFAULT_TYPES: &'static [&'static str] = &["TEXT"];

    fn is_strict(property: &Property<'_>) -> bool {
        match Self::read(property) {
            Ok(value::StructuredData::Text(_)) => Text::is_strict(property),
            Ok(value::StructuredData::Uri(_)) => UriRef::is_strict(property),
            Ok(value::StructuredData::Binary(_)) => true,
            Err(_) => false,
        }
    }

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        if is_binary(property) {
            return decode_base64(property).map(value::StructuredData::Binary);
        }
        match param_text(property, "VALUE") {
            Some(ty) if ty.eq_ignore_ascii_case("URI") => {
                UriRef::read(property).map(value::StructuredData::Uri)
            }
            _ => Text::read(property).map(value::StructuredData::Text),
        }
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        match value {
            value::StructuredData::Text(text) => Encoded::new(encode_text(text)).typed("TEXT"),
            value::StructuredData::Binary(data) => Encoded::base64(data),
            value::StructuredData::Uri(uri) => Encoded::uri(uri).typed("URI"),
        }
    }
}

/// The value of `STYLED-DESCRIPTION`.
#[derive(Debug, Clone, Copy)]
pub enum Styled {}

impl sealed::Sealed for Styled {}
impl Codec for Styled {
    type Value<'t> = StyledDescription<'t>;

    const DEFAULT_TYPES: &'static [&'static str] = &["TEXT"];

    fn is_strict(property: &Property<'_>) -> bool {
        match Self::read(property) {
            Ok(StyledDescription::Text(_)) => Text::is_strict(property),
            Ok(StyledDescription::Uri(_)) => UriRef::is_strict(property),
            Ok(StyledDescription::Other { .. }) | Err(_) => false,
        }
    }

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        match param_text(property, "VALUE") {
            Some(ty) if ty.eq_ignore_ascii_case("URI") => {
                UriRef::read(property).map(StyledDescription::Uri)
            }
            Some(value_type) if !value_type.eq_ignore_ascii_case("TEXT") => {
                Ok(StyledDescription::Other {
                    value_type,
                    value: Text::read(property)?,
                })
            }
            _ => Text::read(property).map(StyledDescription::Text),
        }
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        match value {
            StyledDescription::Text(text) => Encoded::new(encode_text(text)).typed("TEXT"),
            StyledDescription::Uri(uri) => Encoded::uri(uri).typed("URI"),
            StyledDescription::Other { value_type, value } => {
                Encoded::new(encode_text(value)).typed(value_type.clone().into_owned())
            }
        }
    }
}
