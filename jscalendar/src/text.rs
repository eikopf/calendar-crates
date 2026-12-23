//! The formats of dates, times, and durations.

use std::num::NonZero;

use calendar_types::{
    duration::{Duration, ExactDuration, NominalDuration, SignedDuration},
    primitive::Sign,
    time::{
        Date, DateTime, Day, FractionalSecond, Hour, Minute, Month, NonLeapSecond, Second, Time,
        UtcOffset, Year,
    },
};

/// The rest of a string which is being parsed.
struct Cursor<'t>(&'t str);

impl<'t> Cursor<'t> {
    fn eat(&mut self, c: char) -> Option<()> {
        self.0 = self.0.strip_prefix(c)?;
        Some(())
    }

    fn digits(&mut self) -> &'t str {
        let end = self.0.find(|c: char| !c.is_ascii_digit());
        let (digits, rest) = self.0.split_at(end.unwrap_or(self.0.len()));
        self.0 = rest;
        digits
    }

    /// Parses exactly `N` digits.
    fn fixed<const N: usize>(&mut self) -> Option<u16> {
        let digits = self.0.get(..N)?;
        self.0 = &self.0[N..];
        let is_valid = digits.bytes().all(|b| b.is_ascii_digit());
        is_valid.then(|| digits.parse().ok()).flatten()
    }

    fn two(&mut self) -> Option<u8> {
        self.fixed::<2>()?.try_into().ok()
    }

    /// Parses fractions of a second, which are only permitted in version 1.0.
    fn fraction(&mut self) -> Option<Option<FractionalSecond>> {
        if self.eat('.').is_none() {
            return Some(None);
        }
        let digits = self.digits();
        if !(1..=9).contains(&digits.len()) || digits.ends_with('0') {
            return None;
        }
        let nanoseconds = format!("{digits:0<9}").parse().ok()?;
        FractionalSecond::new(nanoseconds).ok().map(Some)
    }

    fn date_time(&mut self) -> Option<DateTime<()>> {
        let year = Year::new(self.fixed::<4>()?).ok()?;
        self.eat('-')?;
        let month = NonZero::new(self.two()?)?.get();
        let month = Month::iter().nth(usize::from(month) - 1)?;
        self.eat('-')?;
        let day = Day::new(self.two()?).ok()?;
        self.eat('T')?;
        let hour = Hour::new(self.two()?).ok()?;
        self.eat(':')?;
        let minute = Minute::new(self.two()?).ok()?;
        self.eat(':')?;
        let second = Second::new(self.two()?).ok()?;
        let fraction = self.fraction()?;
        Some(DateTime {
            date: Date::new(year, month, day).ok()?,
            time: Time::new(hour, minute, second, fraction).ok()?,
            marker: (),
        })
    }

    /// Parses a number followed by a unit, if there is one.
    fn amount(&mut self, unit: char) -> Option<u32> {
        let mut rest = Cursor(self.0);
        let amount = rest.digits().parse().ok()?;
        rest.eat(unit)?;
        *self = rest;
        Some(amount)
    }

    fn exact(&mut self) -> Option<ExactDuration> {
        let (hours, minutes) = (self.amount('H'), self.amount('M'));
        let mut exact = ExactDuration {
            hours: hours.unwrap_or(0),
            minutes: minutes.unwrap_or(0),
            seconds: 0,
            frac: None,
        };
        let has_seconds = !self.0.is_empty();
        if has_seconds {
            exact.seconds = self.digits().parse().ok()?;
            exact.frac = self.fraction()?;
            self.eat('S')?;
        }
        // There must be at least one component, and minutes cannot be skipped.
        let is_valid = match (hours, minutes) {
            (Some(_), None) => !has_seconds,
            (None, None) => has_seconds,
            _ => true,
        };
        is_valid.then_some(exact)
    }

    fn duration(&mut self) -> Option<Duration> {
        self.eat('P')?;
        if self.eat('T').is_some() {
            return self.exact().map(Duration::Exact);
        }
        let (weeks, days) = (self.amount('W'), self.amount('D'));
        if weeks.is_none() && days.is_none() {
            return None;
        }
        let exact = match self.eat('T') {
            Some(()) => Some(self.exact()?),
            None => None,
        };
        Some(Duration::Nominal(NominalDuration {
            weeks: weeks.unwrap_or(0),
            days: days.unwrap_or(0),
            exact,
        }))
    }
}

/// Applies a parser to the whole of a string.
fn parse<'t, T>(text: &'t str, parser: impl FnOnce(&mut Cursor<'t>) -> Option<T>) -> Option<T> {
    let mut cursor = Cursor(text);
    let value = parser(&mut cursor)?;
    cursor.0.is_empty().then_some(value)
}

/// Parses a date and time followed by a suffix, which gives the marker.
pub(crate) fn date_time<M>(text: &str, suffix: &str, marker: M) -> Option<DateTime<M>> {
    let time = parse(text.strip_suffix(suffix)?, Cursor::date_time)?;
    Some(DateTime {
        date: time.date,
        time: time.time,
        marker,
    })
}

pub(crate) fn duration(text: &str) -> Option<Duration> {
    parse(text, Cursor::duration)
}

pub(crate) fn signed_duration(text: &str) -> Option<SignedDuration> {
    let (sign, text) = match text.strip_prefix('-') {
        Some(text) => (Sign::Neg, text),
        None => (Sign::Pos, text.strip_prefix('+').unwrap_or(text)),
    };
    duration(text).map(|duration| SignedDuration { sign, duration })
}

/// Parses an offset such as `+01:00` or `-00:44:30` (RFC 8984 §4.7.2).
pub(crate) fn utc_offset(text: &str) -> Option<UtcOffset> {
    parse(text, |cursor| {
        let sign = match cursor.eat('-') {
            Some(()) => Sign::Neg,
            None => {
                cursor.eat('+')?;
                Sign::Pos
            }
        };
        let hour = Hour::new(cursor.two()?).ok()?;
        cursor.eat(':')?;
        let minute = Minute::new(cursor.two()?).ok()?;
        let second = match cursor.eat(':') {
            Some(()) => cursor.two()?,
            None => 0,
        };
        let second = NonLeapSecond::new(second).ok()?;
        Some(UtcOffset {
            sign,
            hour,
            minute,
            second,
        })
    })
}

#[cfg(test)]
mod tests {
    use calendar_types::time::Local;

    use super::*;

    #[test]
    fn dates_and_times() {
        let valid = [
            "2026-01-05T12:30:00",
            "2024-02-29T23:59:60",
            "0000-01-01T00:00:00",
            "2026-01-05T12:30:00.5",
            "2026-01-05T12:30:00.000000001",
        ];
        for text in valid {
            let time = date_time(text, "", Local).expect(text);
            assert_eq!(time.to_string(), text);
        }
        let invalid = [
            "",
            "2026-01-05",
            "2026-1-05T12:30:00",
            "2026-02-29T00:00:00",
            "2026-13-01T00:00:00",
            "2026-00-01T00:00:00",
            "2026-01-05t12:30:00",
            "2026-01-05T24:00:00",
            "2026-01-05T12:30:00Z",
            "2026-01-05T12:30:00.",
            "2026-01-05T12:30:00.50",
            "2026-01-05T12:30",
            " 2026-01-05T12:30:00",
            "2026-01-05T12:30:00é",
            "é",
            "+026-01-05T12:30:00",
        ];
        for text in invalid {
            assert_eq!(date_time(text, "", Local), None, "{text}");
        }
    }

    #[test]
    fn durations() {
        for text in [
            "PT0S", "P1D", "P2W3D", "P1WT1H", "PT1H30M", "PT90S", "PT1H0M5S", "PT1.5S",
        ] {
            assert_eq!(duration(text).expect(text).to_string(), text);
        }
        let invalid = [
            "",
            "P",
            "PT",
            "P1",
            "1D",
            "P1DT",
            "PT1H5S",
            "PT5S1M",
            "P1D2W",
            "PT1.S",
            "p1d",
            "P-1D",
            "P1Y",
            "PT1M30",
            "PT99999999999S",
            "P1D ",
        ];
        for text in invalid {
            assert_eq!(duration(text), None, "{text}");
        }
        assert_eq!(signed_duration("-PT5M").unwrap().sign, Sign::Neg);
        assert_eq!(signed_duration("+PT5M"), signed_duration("PT5M"));
        assert_eq!(signed_duration("--PT5M"), None);
    }

    #[test]
    fn offsets() {
        assert_eq!(utc_offset("-05:30").unwrap().to_seconds(), -19800);
        assert_eq!(utc_offset("+00:00:01").unwrap().to_seconds(), 1);
        for text in ["", "05:00", "+5:00", "+0500", "+05:60", "+05:00:"] {
            assert_eq!(utc_offset(text), None, "{text}");
        }
    }
}
