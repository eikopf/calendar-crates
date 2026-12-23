//! The wire format of values which do not depend on any parameters.

use std::{
    fmt::{Display, Write},
    num::NonZero,
    str::FromStr,
};

use winnow::{
    Parser,
    ascii::Caseless,
    combinator::{alt, opt, preceded},
    error::ParserError,
    stream::Stream,
    token::take_while,
};

use super::*;
use crate::{error::ReadErrorKind, fold::Folded};

pub(super) type PResult<T> = Result<T, WireError>;

/// An error produced by a parser.
#[derive(Debug)]
pub struct WireError {
    /// The length of the unfolded input that remained when the error occurred.
    remaining: usize,
    /// Set iff the error is not one of syntax.
    kind: Option<ReadErrorKind>,
}

impl<'t> ParserError<Folded<'t>> for WireError {
    type Inner = Self;

    fn from_input(input: &Folded<'t>) -> Self {
        Self {
            remaining: input.unfolded_len(),
            kind: None,
        }
    }

    fn into_inner(self) -> Result<Self::Inner, Self> {
        Ok(self)
    }
}

impl WireError {
    /// An error for input which is well-formed but meaningless.
    pub(super) const IMPOSSIBLE: Self = Self {
        remaining: 0,
        kind: Some(ReadErrorKind::Impossible),
    };
}

/// Runs a parser over an entire value.
pub(crate) fn parse_all<'t, T>(
    mut input: Folded<'t>,
    mut parser: impl Parser<Folded<'t>, T, WireError>,
) -> Result<T, ReadErrorKind> {
    let len = input.unfolded_len();
    let syntax = |remaining| ReadErrorKind::Syntax {
        offset: len - remaining,
    };

    let value = parser
        .parse_next(&mut input)
        .map_err(|e| e.kind.unwrap_or(syntax(e.remaining)))?;
    match input.unfolded_len() {
        0 => Ok(value),
        remaining => Err(syntax(remaining)),
    }
}

/// A type with a single wire format, usable as [`Wire`](crate::property::Wire).
pub trait WireValue: Sized {
    /// The name of the value type (RFC 5545 §3.3).
    #[doc(hidden)]
    const VALUE_TYPE: &'static str;

    /// Returns `true` iff text which can be parsed also conforms to the grammar. These differ where
    /// parsing is deliberately lenient.
    #[doc(hidden)]
    fn is_strict(_text: &str) -> bool {
        true
    }

    #[doc(hidden)]
    fn parse(input: &mut Folded<'_>) -> Result<Self, WireError>;

    /// Appends the wire format, which never contains a line break.
    #[doc(hidden)]
    fn write(&self, out: &mut String);
}

/// Appends formatted text to a [`String`], which cannot fail.
macro_rules! push {
    ($out:expr, $($arg:tt)*) => {
        write!($out, $($arg)*).expect("writing to a String cannot fail")
    };
}
pub(super) use push;

// ============================================================================
// Lists
// ============================================================================

/// Parses one or more comma-separated items.
pub(crate) fn comma_separated<T, C: Default + Extend<T>>(
    mut item: impl FnMut(&mut Folded<'_>) -> PResult<T>,
) -> impl FnMut(&mut Folded<'_>) -> PResult<C> {
    move |input| {
        let mut items = C::default();
        loop {
            items.extend([item(input)?]);
            if !eat(input, b',') {
                return Ok(items);
            }
        }
    }
}

/// Appends comma-separated items.
pub(super) fn write_list<T>(
    out: &mut String,
    items: impl IntoIterator<Item = T>,
    mut write: impl FnMut(T, &mut String),
) {
    for (i, item) in items.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write(item, out);
    }
}

impl<T: WireValue> WireValue for Vec<T> {
    const VALUE_TYPE: &'static str = T::VALUE_TYPE;

    fn is_strict(text: &str) -> bool {
        text.split(',').all(T::is_strict)
    }

    fn parse(input: &mut Folded<'_>) -> PResult<Self> {
        comma_separated(T::parse)(input)
    }

    fn write(&self, out: &mut String) {
        write_list(out, self, T::write);
    }
}

// ============================================================================
// Names and enumerations
// ============================================================================

/// Consumes a byte if it is the next one.
pub(super) fn eat(input: &mut Folded<'_>, expected: u8) -> bool {
    let matches = input.peek_token() == Some(expected);
    if matches {
        input.next_token();
    }
    matches
}

/// Parses a non-empty sequence of ASCII letters, digits, and hyphens.
pub(super) fn token<'t>(input: &mut Folded<'t>) -> PResult<Cow<'t, str>> {
    let span: Folded<'t> =
        take_while(1.., |b: u8| b.is_ascii_alphanumeric() || b == b'-').parse_next(input)?;
    Ok(span.to_str().expect("the token is ASCII"))
}

impl<T: FromStr + Display> WireValue for Token<T, Box<Name>> {
    const VALUE_TYPE: &'static str = "TEXT";

    fn parse(input: &mut Folded<'_>) -> PResult<Self> {
        let token = token(input)?;
        Ok(match token.parse() {
            Ok(known) => Token::Known(known),
            Err(_) => Token::Unknown(Name::new(&token).expect("the token is a name").into()),
        })
    }

    fn write(&self, out: &mut String) {
        match self {
            Token::Known(known) => push!(out, "{known}"),
            Token::Unknown(name) => out.push_str(name.as_str()),
        }
    }
}

macro_rules! closed_enums {
    ($($ty:ty),+) => {$(
        impl WireValue for $ty {
            const VALUE_TYPE: &'static str = "TEXT";

            fn parse(input: &mut Folded<'_>) -> PResult<Self> {
                let start = *input;
                token(input)?
                    .parse()
                    .map_err(|_| WireError::from_input(&start))
            }

            fn write(&self, out: &mut String) {
                push!(out, "{self}");
            }
        }
    )+};
}

closed_enums!(Css3Color, Status, TimeTransparency);

impl WireValue for Gregorian {
    const VALUE_TYPE: &'static str = "TEXT";

    fn parse(input: &mut Folded<'_>) -> PResult<Self> {
        Caseless("GREGORIAN").value(Self).parse_next(input)
    }

    fn write(&self, out: &mut String) {
        out.push_str("GREGORIAN");
    }
}

impl WireValue for Version {
    const VALUE_TYPE: &'static str = "TEXT";

    fn parse(input: &mut Folded<'_>) -> PResult<Self> {
        Caseless("2.0").value(Self::V2_0).parse_next(input)
    }

    fn write(&self, out: &mut String) {
        match self {
            Self::V2_0 => out.push_str("2.0"),
        }
    }
}

// ============================================================================
// Numbers
// ============================================================================

fn digit(input: &mut Folded<'_>) -> PResult<u8> {
    match input.peek_token() {
        Some(b @ b'0'..=b'9') => {
            input.next_token();
            Ok(b - b'0')
        }
        _ => Err(WireError::from_input(input)),
    }
}

/// Parses exactly `N` digits.
fn digits<const N: usize>(input: &mut Folded<'_>) -> PResult<u16> {
    const { assert!(N <= 4, "u16 cannot hold every number with this many digits") }
    (0..N).try_fold(0, |n, _| Ok(10 * n + u16::from(digit(input)?)))
}

/// Parses one or more digits.
pub(super) fn uint<T: TryFrom<u64>>(input: &mut Folded<'_>) -> PResult<T> {
    let mut value = Some(u64::from(digit(input)?));
    while let Ok(digit) = digit(input) {
        value = value
            .and_then(|n| n.checked_mul(10))
            .and_then(|n| n.checked_add(digit.into()));
    }
    value
        .and_then(|n| n.try_into().ok())
        .ok_or(WireError::IMPOSSIBLE)
}

/// Parses an optional sign, defaulting to positive.
pub(super) fn sign(input: &mut Folded<'_>) -> Sign {
    if eat(input, b'-') {
        Sign::Neg
    } else {
        eat(input, b'+');
        Sign::Pos
    }
}

impl WireValue for Integer {
    const VALUE_TYPE: &'static str = "INTEGER";

    fn parse(input: &mut Folded<'_>) -> PResult<Self> {
        let sign = sign(input) as i64;
        let magnitude: u32 = uint(input)?;
        (sign * i64::from(magnitude))
            .try_into()
            .map_err(|_| WireError::IMPOSSIBLE)
    }

    fn write(&self, out: &mut String) {
        push!(out, "{self}");
    }
}

impl WireValue for PositiveInteger {
    const VALUE_TYPE: &'static str = "INTEGER";

    fn parse(input: &mut Folded<'_>) -> PResult<Self> {
        NonZero::new(uint(input)?).ok_or(WireError::IMPOSSIBLE)
    }

    fn write(&self, out: &mut String) {
        push!(out, "{self}");
    }
}

impl WireValue for Priority {
    const VALUE_TYPE: &'static str = "INTEGER";

    fn parse(input: &mut Folded<'_>) -> PResult<Self> {
        Ok(match uint::<u64>(input)? {
            0 => Self::Zero,
            1 => Self::A1,
            2 => Self::A2,
            3 => Self::A3,
            4 => Self::B1,
            5 => Self::B2,
            6 => Self::B3,
            7 => Self::C1,
            8 => Self::C2,
            9 => Self::C3,
            _ => return Err(WireError::IMPOSSIBLE),
        })
    }

    fn write(&self, out: &mut String) {
        push!(out, "{}", *self as u8);
    }
}

impl WireValue for Percent {
    const VALUE_TYPE: &'static str = "INTEGER";

    fn parse(input: &mut Folded<'_>) -> PResult<Self> {
        Self::new(uint(input)?).ok_or(WireError::IMPOSSIBLE)
    }

    fn write(&self, out: &mut String) {
        push!(out, "{}", self.get());
    }
}

fn float(input: &mut Folded<'_>) -> PResult<Float> {
    let start = *input;
    sign(input);
    let digits = |input: &mut Folded<'_>| -> PResult<()> {
        digit(input)?;
        while digit(input).is_ok() {}
        Ok(())
    };
    digits(input)?;
    if eat(input, b'.') {
        digits(input)?;
    }
    let span = Folded(&start.0[..start.0.len() - input.0.len()]);
    let text = span.to_str().expect("the number is ASCII");
    Ok(text.parse().expect("the syntax is a subset of Rust's"))
}

impl WireValue for Geo {
    const VALUE_TYPE: &'static str = "FLOAT";

    fn parse(input: &mut Folded<'_>) -> PResult<Self> {
        let lat = float(input)?;
        ';'.parse_next(input)?;
        let lon = float(input)?;
        if lat.abs() <= 90.0 && lon.abs() <= 180.0 {
            Ok(Self { lat, lon })
        } else {
            Err(WireError::IMPOSSIBLE)
        }
    }

    fn write(&self, out: &mut String) {
        push!(out, "{};{}", self.lat, self.lon);
    }
}

impl WireValue for StatusCode {
    const VALUE_TYPE: &'static str = "TEXT";

    fn parse(input: &mut Folded<'_>) -> PResult<Self> {
        let class = StatusClass::from_u8(uint(input)?).ok_or(WireError::IMPOSSIBLE)?;
        '.'.parse_next(input)?;
        Ok(Self {
            class,
            major: uint(input)?,
            minor: opt(preceded('.', uint)).parse_next(input)?,
        })
    }

    fn write(&self, out: &mut String) {
        push!(out, "{self}");
    }
}

// ============================================================================
// Dates and times
// ============================================================================

/// Converts a pair of digits to a component of a date or time.
fn component<T, E>(input: &mut Folded<'_>, new: impl Fn(u8) -> Result<T, E>) -> PResult<T> {
    let value = digits::<2>(input)? as u8;
    new(value).map_err(|_| WireError::IMPOSSIBLE)
}

pub(crate) fn date(input: &mut Folded<'_>) -> PResult<Date> {
    let year = Year::new(digits::<4>(input)?).map_err(|_| WireError::IMPOSSIBLE)?;
    let month = component(input, Month::new)?;
    let day = component(input, Day::new)?;
    Date::new(year, month, day).map_err(|_| WireError::IMPOSSIBLE)
}

fn time(input: &mut Folded<'_>) -> PResult<Time> {
    let hour = component(input, Hour::new)?;
    let minute = component(input, Minute::new)?;
    let second = component(input, Second::new)?;
    Time::new(hour, minute, second, None).map_err(|_| WireError::IMPOSSIBLE)
}

pub(crate) fn date_time(input: &mut Folded<'_>) -> PResult<DateTime<TimeFormat>> {
    match DateTimeOrDate::parse(input)? {
        DateTimeOrDate::DateTime(date_time) => Ok(date_time),
        DateTimeOrDate::Date(_) => Err(WireError::from_input(input)),
    }
}

fn write_date(date: &Date, out: &mut String) {
    let (year, month, day) = (date.year().get(), date.month() as u8, date.day() as u8);
    push!(out, "{year:04}{month:02}{day:02}");
}

fn write_date_time<M>(date_time: &DateTime<M>, out: &mut String) {
    let DateTime { date, time, .. } = date_time;
    write_date(date, out);
    let (hour, minute, second) = (time.hour() as u8, time.minute() as u8, time.second() as u8);
    push!(out, "T{hour:02}{minute:02}{second:02}");
}

impl WireValue for Date {
    const VALUE_TYPE: &'static str = "DATE";

    fn parse(input: &mut Folded<'_>) -> PResult<Self> {
        date(input)
    }

    fn write(&self, out: &mut String) {
        write_date(self, out);
    }
}

impl WireValue for DateTime<Utc> {
    const VALUE_TYPE: &'static str = "DATE-TIME";

    fn parse(input: &mut Folded<'_>) -> PResult<Self> {
        let DateTime { date, time, marker } = date_time(input)?;
        match marker {
            TimeFormat::Utc => Ok(Self {
                date,
                time,
                marker: Utc,
            }),
            TimeFormat::Local => Err(WireError::from_input(input)),
        }
    }

    fn write(&self, out: &mut String) {
        write_date_time(self, out);
        out.push('Z');
    }
}

impl WireValue for DateTime<TimeFormat> {
    const VALUE_TYPE: &'static str = "DATE-TIME";

    fn parse(input: &mut Folded<'_>) -> PResult<Self> {
        date_time(input)
    }

    fn write(&self, out: &mut String) {
        write_date_time(self, out);
        if self.marker == TimeFormat::Utc {
            out.push('Z');
        }
    }
}

impl WireValue for DateTimeOrDate {
    const VALUE_TYPE: &'static str = "DATE-TIME";

    fn parse(input: &mut Folded<'_>) -> PResult<Self> {
        let date = date(input)?;
        if !eat(input, b'T') {
            return Ok(Self::Date(date));
        }
        let time = time(input)?;
        let marker = match eat(input, b'Z') {
            true => TimeFormat::Utc,
            false => TimeFormat::Local,
        };
        Ok(Self::DateTime(DateTime { date, time, marker }))
    }

    fn write(&self, out: &mut String) {
        match self {
            Self::DateTime(date_time) => date_time.write(out),
            Self::Date(date) => date.write(out),
        }
    }
}

impl WireValue for UtcOffset {
    const VALUE_TYPE: &'static str = "UTC-OFFSET";

    fn is_strict(text: &str) -> bool {
        !matches!(text, "-0000" | "-000000")
    }

    fn parse(input: &mut Folded<'_>) -> PResult<Self> {
        let sign = alt(('+'.value(Sign::Pos), '-'.value(Sign::Neg))).parse_next(input)?;
        let hour = component(input, Hour::new)?;
        let minute = component(input, Minute::new)?;
        let second = match input.is_empty() {
            true => NonLeapSecond::S00,
            false => component(input, NonLeapSecond::new)?,
        };
        // "-0000" is explicitly forbidden, but its meaning is clear.
        Ok(Self {
            sign,
            hour,
            minute,
            second,
        })
    }

    fn write(&self, out: &mut String) {
        let (hour, minute, second) = (self.hour as u8, self.minute as u8, self.second as u8);
        let sign = match (self.sign, hour, minute, second) {
            (Sign::Neg, 0, 0, 0) => Sign::Pos,
            (sign, ..) => sign,
        };
        push!(out, "{}{hour:02}{minute:02}", sign.as_char());
        if second != 0 {
            push!(out, "{second:02}");
        }
    }
}

fn exact_duration(input: &mut Folded<'_>) -> PResult<ExactDuration> {
    'T'.parse_next(input)?;
    let mut duration = ExactDuration::default();
    let mut last_unit = 0;
    loop {
        let value = uint(input)?;
        // RFC 5545 does not allow minutes to be omitted between hours and seconds, but the meaning
        // is clear when they are.
        let (unit, slot) = match input.peek_token() {
            Some(b'H') => (1, &mut duration.hours),
            Some(b'M') => (2, &mut duration.minutes),
            Some(b'S') => (3, &mut duration.seconds),
            _ => return Err(WireError::from_input(input)),
        };
        if unit <= last_unit {
            return Err(WireError::from_input(input));
        }
        *slot = value;
        last_unit = unit;
        input.next_token();
        if !matches!(input.peek_token(), Some(b'0'..=b'9')) {
            return Ok(duration);
        }
    }
}

impl WireValue for Duration {
    const VALUE_TYPE: &'static str = "DURATION";

    fn is_strict(text: &str) -> bool {
        let has = |unit| text.contains(unit);
        let mixes_weeks = has('W') && (has('D') || has('T'));
        let omits_minutes = has('H') && has('S') && !has('M');
        !mixes_weeks && !omits_minutes
    }

    fn parse(input: &mut Folded<'_>) -> PResult<Self> {
        'P'.parse_next(input)?;
        if input.peek_token() == Some(b'T') {
            return exact_duration(input).map(Self::Exact);
        }

        // Likewise, weeks may not be combined with anything else, but the meaning is clear.
        let mut nominal = NominalDuration::default();
        let mut value = uint(input)?;
        let has_weeks = eat(input, b'W');
        if has_weeks {
            nominal.weeks = value;
        }
        if !has_weeks || matches!(input.peek_token(), Some(b'0'..=b'9')) {
            if has_weeks {
                value = uint(input)?;
            }
            'D'.parse_next(input)?;
            nominal.days = value;
        }
        if input.peek_token() == Some(b'T') {
            nominal.exact = Some(exact_duration(input)?);
        }
        Ok(Self::Nominal(nominal))
    }

    fn write(&self, out: &mut String) {
        out.push('P');
        let exact = match self {
            Self::Exact(exact) => Some(exact),
            Self::Nominal(NominalDuration {
                weeks: weeks @ 1..,
                days: 0,
                exact: None,
            }) => {
                push!(out, "{weeks}W");
                None
            }
            Self::Nominal(NominalDuration { weeks, days, exact }) => {
                push!(out, "{}D", 7 * u64::from(*weeks) + u64::from(*days));
                exact.as_ref()
            }
        };
        if let Some(exact) = exact {
            let exact = ExactDuration {
                frac: None,
                ..*exact
            };
            push!(out, "T{exact}");
        }
    }
}

impl WireValue for SignedDuration {
    const VALUE_TYPE: &'static str = "DURATION";

    fn is_strict(text: &str) -> bool {
        Duration::is_strict(text)
    }

    fn parse(input: &mut Folded<'_>) -> PResult<Self> {
        Ok(Self {
            sign: sign(input),
            duration: Duration::parse(input)?,
        })
    }

    fn write(&self, out: &mut String) {
        if self.sign == Sign::Neg {
            out.push('-');
        }
        self.duration.write(out);
    }
}

pub(crate) fn period(input: &mut Folded<'_>) -> PResult<Period> {
    let start = date_time(input)?;
    '/'.parse_next(input)?;
    if matches!(input.peek_token(), Some(b'P' | b'+')) {
        eat(input, b'+');
        let duration = Duration::parse(input)?;
        Ok(Period::Start { start, duration })
    } else {
        let end = date_time(input)?;
        Ok(Period::Explicit { start, end })
    }
}

impl WireValue for Period {
    const VALUE_TYPE: &'static str = "PERIOD";

    fn is_strict(text: &str) -> bool {
        // The end is distinguished from a duration by the lack of any designators but 'T' and 'Z'.
        text.split_once('/')
            .is_none_or(|(_, end)| !end.contains('P') || Duration::is_strict(end))
    }

    fn parse(input: &mut Folded<'_>) -> PResult<Self> {
        period(input)
    }

    fn write(&self, out: &mut String) {
        let (Self::Explicit { start, .. } | Self::Start { start, .. }) = self;
        start.write(out);
        out.push('/');
        match self {
            Self::Explicit { end, .. } => end.write(out),
            Self::Start { duration, .. } => duration.write(out),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{date, time};
    use proptest::{option, prelude::*};

    fn parse<T: WireValue>(source: &str) -> Result<T, ReadErrorKind> {
        parse_all(Folded(source.as_bytes()), T::parse)
    }

    fn write<T: WireValue>(value: &T) -> String {
        let mut out = String::new();
        value.write(&mut out);
        out
    }

    const IMPOSSIBLE: ReadErrorKind = ReadErrorKind::Impossible;

    fn syntax(offset: usize) -> ReadErrorKind {
        ReadErrorKind::Syntax { offset }
    }

    #[test]
    fn integers() {
        assert_eq!(parse::<Integer>("007"), Ok(7));
        assert_eq!(parse::<Integer>("+2147483647"), Ok(Integer::MAX));
        assert_eq!(parse::<Integer>("-2147483648"), Ok(Integer::MIN));
        assert_eq!(parse::<Integer>("2147483648"), Err(IMPOSSIBLE));
        assert_eq!(parse::<Integer>("99999999999999999999999"), Err(IMPOSSIBLE));
        assert_eq!(parse::<Integer>("12a"), Err(syntax(2)));
        assert_eq!(parse::<Integer>(""), Err(syntax(0)));
        assert_eq!(parse::<Priority>("9"), Ok(Priority::C3));
        assert_eq!(parse::<Priority>("10"), Err(IMPOSSIBLE));
        assert_eq!(parse::<Percent>("100"), Ok(Percent::new(100).unwrap()));
        assert_eq!(parse::<Percent>("101"), Err(IMPOSSIBLE));
    }

    #[test]
    fn coordinates() {
        let geo = |lat, lon| Ok(Geo { lat, lon });
        assert_eq!(parse("37.386013;-122.082932"), geo(37.386013, -122.082932));
        assert_eq!(parse("+00;90"), geo(0.0, 90.0));
        assert_eq!(parse::<Geo>("90.1;0"), Err(IMPOSSIBLE));
        assert_eq!(parse::<Geo>("0;-180.1"), Err(IMPOSSIBLE));
        assert_eq!(parse::<Geo>("1.;2"), Err(syntax(2)));
        assert_eq!(parse::<Geo>("1,2"), Err(syntax(1)));
        assert_eq!(parse::<Geo>("nan;0"), Err(syntax(0)));
    }

    #[test]
    fn tokens() {
        type Class = Token<ClassValue, Box<Name>>;
        assert_eq!(parse("private"), Ok(Token::Known(ClassValue::Private)));
        let unknown: Class = parse("X-Secret").unwrap();
        assert_eq!(write(&unknown), "X-Secret");
        assert_eq!(parse::<Class>(""), Err(syntax(0)));
        assert_eq!(parse("rebeccapurple").ok(), None::<Css3Color>);
        assert_eq!(parse("Tomato"), Ok(Css3Color::Tomato));
        assert_eq!(parse::<Status>("ONGOING"), Err(syntax(0)));
        assert_eq!(parse::<Version>("2.5"), Err(syntax(0)));
    }

    #[test]
    fn dates_and_times() {
        let (date, time) = (date!(1997; 7; 14), time!(4; 50; 15));
        let utc = DateTime {
            date,
            time,
            marker: Utc,
        };
        let local = DateTime {
            date,
            time,
            marker: TimeFormat::Local,
        };

        assert_eq!(parse("19970714"), Ok(date));
        assert_eq!(parse("19970714T045015Z"), Ok(utc));
        assert_eq!(parse("19970714T045015"), Ok(local));
        assert_eq!(parse("19970\r\n\t714T\r\n 045015"), Ok(local));
        assert_eq!(parse("19970714"), Ok(DateTimeOrDate::Date(date)));
        assert_eq!(
            parse("19970714T045015"),
            Ok(DateTimeOrDate::DateTime(local))
        );

        assert_eq!(parse::<DateTime<Utc>>("19970714T045015"), Err(syntax(15)));
        assert_eq!(parse::<DateTime<Utc>>("19970714"), Err(syntax(8)));
        assert_eq!(parse::<Date>("20150229"), Err(IMPOSSIBLE));
        assert_eq!(parse::<Date>("20151301"), Err(IMPOSSIBLE));
        assert_eq!(parse::<Date>("1234"), Err(syntax(4)));
        assert_eq!(parse::<DateTimeOrDate>("20200101T240000"), Err(IMPOSSIBLE));
        // Leap seconds are permitted.
        assert!(parse::<DateTime<Utc>>("19970630T235960Z").is_ok());
    }

    #[test]
    fn fractional_seconds_are_not_written() {
        let frac = calendar_types::time::FractionalSecond::new(500_000_000).ok();
        let time = Time::new(
            Hour::new(1).unwrap(),
            Minute::new(2).unwrap(),
            Second::new(3).unwrap(),
            frac,
        )
        .unwrap();
        let date_time = DateTime {
            date: date!(2020; 1; 2),
            time,
            marker: Utc,
        };
        assert_eq!(write(&date_time), "20200102T010203Z");
        let duration = Duration::Exact(ExactDuration {
            hours: 0,
            minutes: 0,
            seconds: 1,
            frac,
        });
        assert_eq!(write(&duration), "PT1S");
    }

    #[test]
    fn utc_offsets() {
        let round_trip = |source: &str| parse::<UtcOffset>(source).map(|offset| write(&offset));
        assert_eq!(round_trip("+0530").unwrap(), "+0530");
        assert_eq!(round_trip("-235959").unwrap(), "-235959");
        assert_eq!(round_trip("+010000").unwrap(), "+0100");
        // Forbidden, but only because it is redundant.
        assert_eq!(round_trip("-0000").unwrap(), "+0000");
        assert_eq!(round_trip("0100"), Err(syntax(0)));
        assert_eq!(round_trip("+2400"), Err(IMPOSSIBLE));
        assert_eq!(round_trip("+000060"), Err(IMPOSSIBLE));
        assert_eq!(round_trip("+01000"), Err(syntax(6)));
    }

    #[test]
    fn durations() {
        for (source, expected) in [
            ("P7W", "P7W"),
            ("+P15DT5H0M20S", "P15DT5H0M20S"),
            ("-PT15M", "-PT15M"),
            ("PT0S", "PT0S"),
            ("P0D", "P0D"),
            // Not permitted by the grammar, but unambiguous.
            ("PT1H20S", "PT1H0M20S"),
            ("P1W2DT3H", "P9DT3H"),
        ] {
            let duration: SignedDuration = parse(source).unwrap();
            assert_eq!(write(&duration), expected);
        }
        for source in [
            "", "P", "PT", "P1", "P1DT", "PT1M1H", "PT1M1M", "P1D1W", "PT5", "1D", "P1.5D",
        ] {
            assert!(
                matches!(
                    parse::<SignedDuration>(source),
                    Err(ReadErrorKind::Syntax { .. })
                ),
                "{source}"
            );
        }
    }

    #[test]
    fn periods() {
        let start = "19970101T180000Z";
        for end in ["19970102T070000Z", "PT5H30M", "P1W"] {
            let source = format!("{start}/{end}");
            assert_eq!(write(&parse::<Period>(&source).unwrap()), source);
        }
        assert_eq!(parse::<Period>("19970101T180000Z"), Err(syntax(16)));
        assert_eq!(parse::<Period>("19970101T180000Z/-PT1H"), Err(syntax(17)));
        let list: Vec<Period> = parse(&format!("{start}/PT1H,{start}/PT2H")).unwrap();
        assert_eq!(list.len(), 2);
    }

    fn exact_durations() -> impl Strategy<Value = ExactDuration> {
        any::<(u32, u32, u32)>().prop_map(|(hours, minutes, seconds)| ExactDuration {
            hours,
            minutes,
            seconds,
            frac: None,
        })
    }

    proptest! {
        #[test]
        fn dates_round_trip(year in 0..=9999u16, month in 1..=12u8, day in 1..=31u8) {
            let (month, day) = (Month::new(month).unwrap(), Day::new(day).unwrap());
            if let Ok(date) = Date::new(Year::new(year).unwrap(), month, day) {
                prop_assert_eq!(parse(&write(&date)), Ok(date));
            }
        }

        #[test]
        fn durations_round_trip(
            negative: bool,
            days: u32,
            exact in option::of(exact_durations()),
        ) {
            let duration = SignedDuration {
                sign: if negative { Sign::Neg } else { Sign::Pos },
                duration: Duration::Nominal(NominalDuration { weeks: 0, days, exact }),
            };
            prop_assert_eq!(parse(&write(&duration)), Ok(duration));
        }

        #[test]
        fn coordinates_round_trip(lat in -90.0..=90.0, lon in -180.0..=180.0) {
            let geo = Geo { lat, lon };
            prop_assert_eq!(parse(&write(&geo)), Ok(geo));
        }

        #[test]
        fn integers_round_trip(n: Integer) {
            prop_assert_eq!(parse(&write(&n)), Ok(n));
        }
    }
}
