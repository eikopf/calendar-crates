//! Conversions between property values and their wire format.
//!
//! Reading is lenient exactly where a non-conforming value still has one plausible meaning:
//!
//! - The shape of a date or date-time decides its type, whatever `VALUE` claims.
//! - Unescaped `;` and `,` in text stand for themselves, as do unknown escapes.
//! - `ENCODING=BASE64` implies `VALUE=BINARY`.
//!
//! Anything that would require a guess is an error on that property, although a [`LenientCodec`] can
//! still report what was written. Writing is always strict.

use std::{borrow::Cow, marker::PhantomData, num::NonZeroUsize, str::Utf8Error};

use base64::{Engine, prelude::BASE64_STANDARD};
use winnow::{
    Parser,
    combinator::separated,
    error::{FromExternalError, ParserError},
};

use super::{
    line::{Property, encode_param, is_name, split_at_offsets},
    property::PropertyKind,
};
use crate::{
    model::{
        css::Css3Color,
        primitive::{
            AlarmAction, ClassValue, CompletionPercentage, DateTime, DateTimeOrDate, ExDateSeq,
            Geo, Gregorian, Integer, Method, ParticipantType, Period, Priority, ProximityValue,
            RDateSeq, RequestStatus, ResourceType, SignedDuration, Status, StructuredDataValue,
            StyledDescriptionValue, TimeFormat, TimeTransparency, Token, TriggerValue, Utc,
            UtcOffset, Version,
        },
        rrule::RRule,
        string::{Name, Uid, Uri},
    },
    parser::{
        error::CalendarParseError,
        escaped::{Escaped, IterOffsets},
        primitive as parse,
        rrule::rrule,
    },
    serializer::{WriteIcal, escape_text},
};

/// An error reading the value of a single property.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadError {
    /// The name of the property.
    pub property: &'static str,
    /// The 1-based line number of the property, if it came from a source.
    pub source_line: Option<NonZeroUsize>,
    pub kind: ReadErrorKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ReadErrorKind {
    /// The value does not have the expected form. The offset counts bytes of the unfolded value.
    #[error("unexpected input at byte {offset} of the value")]
    Syntax { offset: usize },
    /// The value has the expected form, but denotes something impossible such as February 30th.
    #[error("value is out of range")]
    OutOfRange,
    #[error("value is not valid UTF-8")]
    Encoding(#[from] Utf8Error),
}

impl ReadError {
    fn new(property: &'static str, source: &Property<'_>, kind: ReadErrorKind) -> Self {
        Self {
            property,
            source_line: source.source_line(),
            kind,
        }
    }
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(line) = self.source_line {
            write!(f, "line {line}: ")?;
        }
        write!(f, "invalid {}: {}", self.property, self.kind)
    }
}

impl std::error::Error for ReadError {}

/// The error type given to the `winnow` parsers.
pub struct WireError {
    /// The input that remained when the error occurred, in unfolded bytes.
    remaining: usize,
    /// Set iff the error is not one of syntax.
    kind: Option<ReadErrorKind>,
}

fn unfolded_len(span: Escaped<'_>) -> usize {
    IterOffsets::new(span.0).count()
}

impl<'t> ParserError<Escaped<'t>> for WireError {
    type Inner = Self;

    fn from_input(input: &Escaped<'t>) -> Self {
        Self {
            remaining: unfolded_len(*input),
            kind: None,
        }
    }

    fn into_inner(self) -> Result<Self::Inner, Self> {
        Ok(self)
    }
}

impl<'t> FromExternalError<Escaped<'t>, CalendarParseError<Escaped<'t>>> for WireError {
    fn from_external_error(input: &Escaped<'t>, error: CalendarParseError<Escaped<'t>>) -> Self {
        Self {
            remaining: unfolded_len(*input),
            kind: Some(match error {
                CalendarParseError::Utf8Error(error) => error.into(),
                _ => ReadErrorKind::OutOfRange,
            }),
        }
    }
}

/// Runs a parser over an entire value.
fn parse_all<'t, T>(
    mut input: Escaped<'t>,
    mut parser: impl Parser<Escaped<'t>, T, WireError>,
) -> Result<T, ReadErrorKind> {
    let len = unfolded_len(input);
    let syntax = |remaining| ReadErrorKind::Syntax {
        offset: len - remaining,
    };

    let value = parser
        .parse_next(&mut input)
        .map_err(|e| e.kind.unwrap_or(syntax(e.remaining)))?;
    match unfolded_len(input) {
        0 => Ok(value),
        remaining => Err(syntax(remaining)),
    }
}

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

    fn wire(value: &impl WriteIcal) -> Self {
        Self::new(value.to_ical_string())
    }

    fn base64(data: &[u8]) -> Self {
        Self {
            value_type: Some("BINARY".into()),
            params: encode_param("ENCODING", "BASE64"),
            value: BASE64_STANDARD.encode(data),
        }
    }

    fn typed(mut self, value_type: impl Into<Cow<'static, str>>) -> Self {
        self.value_type = Some(value_type.into());
        self
    }
}

mod sealed {
    pub trait Sealed {}
}

/// A conversion between the wire format of a property and a typed value.
pub trait Codec: sealed::Sealed {
    type Value<'t>;

    #[doc(hidden)]
    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind>;

    #[doc(hidden)]
    fn write(value: &Self::Value<'_>) -> Encoded;
}

pub(super) fn read<'t, C: Codec>(
    name: &'static str,
    property: &'t Property<'_>,
) -> Result<C::Value<'t>, ReadError> {
    C::read(property).map_err(|kind| ReadError::new(name, property, kind))
}

pub(super) fn read_lenient<'t, C: LenientCodec>(
    name: &'static str,
    property: &'t Property<'_>,
) -> Result<C::Lenient<'t>, ReadError> {
    C::read_lenient(property).map_err(|kind| ReadError::new(name, property, kind))
}

pub(super) fn write<P: PropertyKind>(value: &<P::Codec as Codec>::Value<'_>) -> Property<'static> {
    const {
        assert!(is_name(P::NAME), "invalid property name");
        assert!(
            !P::NAME.eq_ignore_ascii_case("BEGIN"),
            "BEGIN is not a property"
        );
        assert!(
            !P::NAME.eq_ignore_ascii_case("END"),
            "END is not a property"
        );
    }
    let Encoded {
        value_type,
        mut params,
        value,
    } = P::Codec::write(value);
    if let Some(value_type) = value_type.or(P::EXPLICIT_VALUE_TYPE.map(Cow::Borrowed)) {
        params += &encode_param("VALUE", &value_type);
    }
    Property::from_encoded(P::NAME, &params, &value)
}

// ============================================================================
// Text
// ============================================================================

/// Decodes the escapes of RFC 5545 §3.3.11, copying only if there are folds or escapes.
fn decode_text(span: Escaped<'_>) -> Result<Cow<'_, str>, Utf8Error> {
    if !span.0.contains(&b'\\') {
        return span.try_into_cow_str();
    }

    let mut out = Vec::with_capacity(span.0.len());
    let mut bytes = IterOffsets::new(span.0).map(|(_, b)| b);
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
    let text: Cow<'_, str> = if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n").into()
    } else {
        text.into()
    };
    escape_text(&text, &mut out).expect("writing to a String cannot fail");
    out
}

/// A single text value.
#[derive(Debug, Clone, Copy)]
pub enum Text {}

impl sealed::Sealed for Text {}
impl Codec for Text {
    type Value<'t> = Cow<'t, str>;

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

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        let span = property.value();
        let mut escaped = false;
        let commas = IterOffsets::new(span.0).filter_map(|(offset, b)| {
            let separates = b == b',' && !escaped;
            escaped = b == b'\\' && !escaped;
            separates.then_some(offset)
        });
        split_at_offsets(span, commas)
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
    type Value<'t> = Cow<'t, Uid>;

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        Ok(match decode_text(property.value())? {
            Cow::Borrowed(s) => Cow::Borrowed(Uid::new(s).unwrap_or_else(|e| match e {})),
            Cow::Owned(s) => Cow::Owned(Uid::new(&s).unwrap_or_else(|e| match e {}).into()),
        })
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        Encoded::new(encode_text(value.as_str()))
    }
}

/// A URI or calendar user address. Its syntax is not checked, since invalid URIs are common.
#[derive(Debug, Clone, Copy)]
pub enum UriRef {}

impl sealed::Sealed for UriRef {}
impl Codec for UriRef {
    type Value<'t> = Cow<'t, Uri>;

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        Ok(match property.value().try_into_cow_str()? {
            Cow::Borrowed(s) => Cow::Borrowed(Uri::new(s).unwrap_or_else(|e| match e {})),
            Cow::Owned(s) => Cow::Owned(Uri::new(&s).unwrap_or_else(|e| match e {}).into()),
        })
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        Encoded::new(encode_uri(value.as_str()))
    }
}

/// Line breaks cannot occur in a URI, but neither URI type rules them out.
fn encode_uri(uri: &str) -> String {
    uri.replace('\r', "%0D").replace('\n', "%0A")
}

// ============================================================================
// Structured values
// ============================================================================

/// A value whose wire format does not depend on any parameters.
#[derive(Debug, Clone, Copy)]
pub struct Wire<T>(PhantomData<T>);

/// A type usable with [`Wire`].
pub trait WireValue: WriteIcal + Sized + sealed::Sealed {
    #[doc(hidden)]
    fn parse(input: &mut Escaped<'_>) -> Result<Self, WireError>;
}

impl<T> sealed::Sealed for Wire<T> {}
impl<T: WireValue> Codec for Wire<T> {
    type Value<'t> = T;

    fn read(property: &Property<'_>) -> Result<T, ReadErrorKind> {
        parse_all(property.value(), T::parse)
    }

    fn write(value: &T) -> Encoded {
        Encoded::wire(value)
    }
}

macro_rules! wire_values {
    ($($ty:ty => $parser:path;)+) => {$(
        impl sealed::Sealed for $ty {}
        impl WireValue for $ty {
            fn parse(input: &mut Escaped<'_>) -> Result<Self, WireError> {
                $parser(input)
            }
        }
    )+};
}

wire_values! {
    CompletionPercentage => parse::completion_percentage;
    Css3Color => parse::color;
    Geo => parse::geo;
    Gregorian => parse::gregorian;
    Integer => parse::integer;
    Priority => parse::priority;
    RRule => rrule;
    RequestStatus => parse::request_status;
    SignedDuration => parse::duration;
    Status => parse::status;
    TimeTransparency => parse::time_transparency;
    Token<AlarmAction, Box<Name>> => parse::alarm_action;
    Token<ClassValue, Box<Name>> => parse::class_value;
    Token<Method, Box<Name>> => parse::method;
    Token<ParticipantType, Box<Name>> => parse::participant_type;
    Token<ProximityValue, Box<Name>> => parse::proximity_value;
    Token<ResourceType, Box<Name>> => parse::resource_type;
    UtcOffset => parse::utc_offset;
    Vec<Period> => periods;
    Version => parse::version;
}

/// A date-time, or a date marked by `VALUE=DATE`.
#[derive(Debug, Clone, Copy)]
pub enum DateOrDateTime {}

impl sealed::Sealed for DateOrDateTime {}
impl Codec for DateOrDateTime {
    type Value<'t> = DateTimeOrDate;

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        parse_all(property.value(), parse::datetime_or_date)
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        let encoded = Encoded::wire(value);
        match value {
            DateTimeOrDate::DateTime(_) => encoded,
            DateTimeOrDate::Date(_) => encoded.typed("DATE"),
        }
    }
}

/// Returns `true` iff the first item of a comma-separated value contains `target`.
fn first_item_contains(span: Escaped<'_>, target: u8) -> bool {
    span.0
        .iter()
        .take_while(|&&b| b != b',')
        .any(|&b| b == target)
}

/// The value of `EXDATE`.
#[derive(Debug, Clone, Copy)]
pub enum ExDates {}

impl sealed::Sealed for ExDates {}
impl Codec for ExDates {
    type Value<'t> = ExDateSeq;

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        let span = property.value();
        if first_item_contains(span, b'T') {
            parse_all(span, separated(1.., parse::datetime, ',')).map(ExDateSeq::DateTime)
        } else {
            parse_all(span, separated(1.., parse::date, ',')).map(ExDateSeq::Date)
        }
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        let encoded = Encoded::wire(value);
        match value {
            ExDateSeq::DateTime(_) => encoded,
            ExDateSeq::Date(_) => encoded.typed("DATE"),
        }
    }
}

/// The value of `RDATE`.
#[derive(Debug, Clone, Copy)]
pub enum RDates {}

impl sealed::Sealed for RDates {}
impl Codec for RDates {
    type Value<'t> = RDateSeq;

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        let span = property.value();
        if first_item_contains(span, b'/') {
            parse_all(span, separated(1.., parse::period, ',')).map(RDateSeq::Period)
        } else if first_item_contains(span, b'T') {
            parse_all(span, separated(1.., parse::datetime, ',')).map(RDateSeq::DateTime)
        } else {
            parse_all(span, separated(1.., parse::date, ',')).map(RDateSeq::Date)
        }
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        let encoded = Encoded::wire(value);
        match value {
            RDateSeq::DateTime(_) => encoded,
            RDateSeq::Date(_) => encoded.typed("DATE"),
            RDateSeq::Period(_) => encoded.typed("PERIOD"),
        }
    }
}

fn periods(input: &mut Escaped<'_>) -> Result<Vec<Period>, WireError> {
    separated(1.., parse::period, ',').parse_next(input)
}

/// A date-time which must be in UTC, marking the moment at which something happened.
#[derive(Debug, Clone, Copy)]
pub enum Timestamp {}

impl sealed::Sealed for Timestamp {}
impl Codec for Timestamp {
    type Value<'t> = DateTime<Utc>;

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        parse_all(property.value(), parse::datetime_utc)
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        Encoded::wire(value)
    }
}

/// A codec which can represent some invalid values faithfully, using a less precise type.
pub trait LenientCodec: Codec {
    type Lenient<'t>;

    #[doc(hidden)]
    fn read_lenient<'t>(property: &'t Property<'_>) -> Result<Self::Lenient<'t>, ReadErrorKind>;
}

/// Accepts timestamps which are not marked as UTC. If the result is [`TimeFormat::Local`], it is
/// relative to the [`TzId`](super::param::TzId) parameter if there is one, and is otherwise
/// relative to an unknown time zone.
impl LenientCodec for Timestamp {
    type Lenient<'t> = DateTime<TimeFormat>;

    fn read_lenient<'t>(property: &'t Property<'_>) -> Result<Self::Lenient<'t>, ReadErrorKind> {
        parse_all(property.value(), parse::datetime)
    }
}

/// The value of `TRIGGER`.
#[derive(Debug, Clone, Copy)]
pub enum TriggerTime {}

impl sealed::Sealed for TriggerTime {}
impl Codec for TriggerTime {
    type Value<'t> = TriggerValue;

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        let span = property.value();
        if span.0.contains(&b'P') {
            parse_all(span, parse::duration).map(TriggerValue::Duration)
        } else {
            parse_all(span, parse::datetime_utc).map(TriggerValue::DateTime)
        }
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        let encoded = Encoded::wire(value);
        match value {
            TriggerValue::Duration(_) => encoded,
            TriggerValue::DateTime(_) => encoded.typed("DATE-TIME"),
        }
    }
}

// ============================================================================
// Values whose type is given by parameters
// ============================================================================

/// Returns the first value of a parameter.
fn param_value<'t>(property: &'t Property<'_>, name: &str) -> Option<Cow<'t, str>> {
    property
        .params()
        .find(|param| param.is_named(name))
        .and_then(|param| param.values().next()?.ok())
}

fn is_binary(property: &Property<'_>) -> bool {
    let is = |name, expected| {
        param_value(property, name).is_some_and(|value| value.eq_ignore_ascii_case(expected))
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

fn decode_uri(property: &Property<'_>) -> Result<Box<calendar_types::string::Uri>, ReadErrorKind> {
    let value = property.value().try_into_cow_str()?;
    match calendar_types::string::Uri::new(&value) {
        Ok(uri) => Ok(uri.into()),
        Err(_) => Err(ReadErrorKind::Syntax { offset: 0 }),
    }
}

/// A URI or inline binary data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attachment<'t> {
    /// As with [`UriRef`], the syntax is not checked. In particular, alarms written by Apple software
    /// refer to sounds by a bare name such as `Basso`.
    Uri(Cow<'t, Uri>),
    Binary(Vec<u8>),
}

/// An [`Attachment`].
#[derive(Debug, Clone, Copy)]
pub enum UriOrBinary {}

impl sealed::Sealed for UriOrBinary {}
impl Codec for UriOrBinary {
    type Value<'t> = Attachment<'t>;

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        if is_binary(property) {
            decode_base64(property).map(Attachment::Binary)
        } else {
            UriRef::read(property).map(Attachment::Uri)
        }
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        match value {
            Attachment::Uri(uri) => Encoded::new(encode_uri(uri.as_str())),
            Attachment::Binary(data) => Encoded::base64(data),
        }
    }
}

/// The value of `STRUCTURED-DATA`.
#[derive(Debug, Clone, Copy)]
pub enum Structured {}

impl sealed::Sealed for Structured {}
impl Codec for Structured {
    type Value<'t> = StructuredDataValue;

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        if is_binary(property) {
            return decode_base64(property).map(StructuredDataValue::Binary);
        }
        match param_value(property, "VALUE") {
            Some(ty) if ty.eq_ignore_ascii_case("URI") => {
                decode_uri(property).map(StructuredDataValue::Uri)
            }
            _ => Ok(StructuredDataValue::Text(
                decode_text(property.value())?.into_owned(),
            )),
        }
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        match value {
            StructuredDataValue::Text(text) => Encoded::new(encode_text(text)).typed("TEXT"),
            StructuredDataValue::Binary(data) => Encoded::base64(data),
            StructuredDataValue::Uri(uri) => Encoded::new(encode_uri(uri.as_str())).typed("URI"),
        }
    }
}

/// The value of `STYLED-DESCRIPTION`.
#[derive(Debug, Clone, Copy)]
pub enum Styled {}

impl sealed::Sealed for Styled {}
impl Codec for Styled {
    type Value<'t> = StyledDescriptionValue;

    fn read<'t>(property: &'t Property<'_>) -> Result<Self::Value<'t>, ReadErrorKind> {
        let text = || Ok(decode_text(property.value())?.into_owned());
        match param_value(property, "VALUE") {
            Some(ty) if ty.eq_ignore_ascii_case("URI") => {
                decode_uri(property).map(StyledDescriptionValue::Uri)
            }
            Some(ty) if !ty.eq_ignore_ascii_case("TEXT") => Ok(StyledDescriptionValue::Iana {
                value_type: ty.into_owned(),
                value: text()?,
            }),
            _ => text().map(StyledDescriptionValue::Text),
        }
    }

    fn write(value: &Self::Value<'_>) -> Encoded {
        match value {
            StyledDescriptionValue::Text(text) => Encoded::new(encode_text(text)).typed("TEXT"),
            StyledDescriptionValue::Uri(uri) => Encoded::new(encode_uri(uri.as_str())).typed("URI"),
            StyledDescriptionValue::Iana { value_type, value } => {
                Encoded::new(encode_text(value)).typed(value_type.clone())
            }
        }
    }
}
