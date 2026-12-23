//! Time zones, and the conversion of local times to and from UTC.

use std::{
    cmp::Reverse,
    iter::Peekable,
    rc::Rc,
    sync::{Arc, Mutex},
    vec,
};

use thiserror::Error;

use crate::{
    duration::{Duration, SignedDuration},
    rrule::{ExpansionError, Occurrences, RRule, Termination},
    time::{
        Date, DateTime, DateTimeOrDate, Hour, Local, Minute, Second, Time, TimeFormat, Utc,
        UtcOffset,
    },
};

/// A correspondence between local times and UTC.
///
/// Results which are not within the years 0 through 9999 are clamped to that range.
pub trait TimeZone {
    /// Converts a time in UTC to the local time at that moment.
    fn to_local(&self, utc: DateTime<Utc>) -> DateTime<Local>;

    /// Converts a local time to UTC (RFC 5545 §3.3.5, RFC 8984 §1.4.5).
    ///
    /// A local time does not exist if it is skipped by a change to the offset, and exists twice if
    /// it is repeated by one. In both cases, it is interpreted using the offset from before the
    /// change. Hence a time which is skipped is effectively moved forward by the length of the gap,
    /// and a time which is repeated refers to the first of the two.
    fn to_utc(&self, local: DateTime<Local>) -> DateTime<Utc>;

    /// Adds a duration to a time (RFC 5545 §3.3.6, RFC 8984 §1.4.6).
    ///
    /// Weeks and days are nominal, i.e. adding them preserves the local time even if the offset
    /// changes in between. Hours, minutes, and seconds are exact. Fractions of a second are
    /// disregarded.
    fn add(&self, time: DateTime<Utc>, duration: SignedDuration) -> DateTime<Utc> {
        let (days, exact) = match duration.duration {
            Duration::Nominal(nominal) => {
                let days = 7 * i64::from(nominal.weeks) + i64::from(nominal.days);
                (days, nominal.exact)
            }
            Duration::Exact(exact) => (0, Some(exact)),
        };
        let exact = exact.map_or(0, |exact| {
            let minutes = 60 * i64::from(exact.hours) + i64::from(exact.minutes);
            60 * minutes + i64::from(exact.seconds)
        });
        let sign = duration.sign as i64;
        let time = match days {
            // The local time may be one of two which are repeated, which should not be confused.
            0 => time,
            _ => self.to_utc(
                self.to_local(time)
                    .add_seconds(sign * days * SECONDS_PER_DAY),
            ),
        };
        time.add_seconds(sign * exact)
    }
}

macro_rules! delegate {
    ($($pointer:ty),*) => {$(
        impl<Z: TimeZone + ?Sized> TimeZone for $pointer {
            fn to_local(&self, utc: DateTime<Utc>) -> DateTime<Local> {
                (**self).to_local(utc)
            }

            fn to_utc(&self, local: DateTime<Local>) -> DateTime<Utc> {
                (**self).to_utc(local)
            }
        }
    )*};
}

delegate!(&Z, Rc<Z>, Arc<Z>);

/// UTC itself.
impl TimeZone for Utc {
    fn to_local(&self, utc: DateTime<Utc>) -> DateTime<Local> {
        utc.with_marker(Local)
    }

    fn to_utc(&self, local: DateTime<Local>) -> DateTime<Utc> {
        local.with_marker(Utc)
    }
}

/// A time zone in which the offset never changes.
impl TimeZone for UtcOffset {
    fn to_local(&self, utc: DateTime<Utc>) -> DateTime<Local> {
        utc.add_seconds(self.to_seconds()).with_marker(Local)
    }

    fn to_utc(&self, local: DateTime<Local>) -> DateTime<Utc> {
        local.add_seconds(-self.to_seconds()).with_marker(Utc)
    }
}

/// A time zone provided by `jiff`, such as one from the IANA time zone database.
#[cfg(feature = "jiff")]
impl TimeZone for jiff::tz::TimeZone {
    fn to_local(&self, utc: DateTime<Utc>) -> DateTime<Local> {
        let offset = match jiff::tz::TimeZone::UTC.to_timestamp(to_jiff(utc)) {
            Ok(timestamp) => self.to_offset(timestamp),
            // Jiff's timestamps end slightly before the year 9999 does.
            Err(_) => self.to_offset(jiff::Timestamp::MAX),
        };
        utc.add_seconds(offset.seconds().into()).with_marker(Local)
    }

    fn to_utc(&self, local: DateTime<Local>) -> DateTime<Utc> {
        use jiff::tz::AmbiguousOffset;

        let offset = match self.to_ambiguous_timestamp(to_jiff(local)).offset() {
            AmbiguousOffset::Unambiguous { offset } => offset,
            AmbiguousOffset::Gap { before, .. } | AmbiguousOffset::Fold { before, .. } => before,
        };
        local
            .add_seconds(-i64::from(offset.seconds()))
            .with_marker(Utc)
    }
}

/// Converts to the equivalent type of `jiff`, disregarding fractional seconds.
#[cfg(feature = "jiff")]
fn to_jiff<M>(date_time: DateTime<M>) -> jiff::civil::DateTime {
    let (date, time) = (date_time.date, date_time.time);
    jiff::civil::date(
        date.year().get() as i16,
        date.month().number().get() as i8,
        date.day() as i8,
    )
    .at(
        time.hour() as i8,
        time.minute() as i8,
        (time.second() as i8).min(59),
        0,
    )
}

const SECONDS_PER_DAY: i64 = 86_400;

impl UtcOffset {
    /// Returns the number of seconds by which local time is ahead of UTC.
    pub const fn to_seconds(self) -> i64 {
        let hours = self.hour as i64;
        let minutes = 60 * hours + self.minute as i64;
        self.sign as i64 * (60 * minutes + self.second as i64)
    }
}

impl DateTime<TimeFormat> {
    /// Returns the same time as a local time, or `None` if it is in UTC.
    pub fn to_local(self) -> Option<DateTime<Local>> {
        (self.marker == TimeFormat::Local).then(|| self.with_marker(Local))
    }

    /// Returns the same time as a time in UTC, or `None` if it is a local time.
    pub fn to_utc(self) -> Option<DateTime<Utc>> {
        (self.marker == TimeFormat::Utc).then(|| self.with_marker(Utc))
    }
}

impl<M> DateTime<M> {
    fn with_marker<N>(self, marker: N) -> DateTime<N> {
        DateTime {
            date: self.date,
            time: self.time,
            marker,
        }
    }
}

impl<M: Copy> DateTime<M> {
    /// Returns the number of seconds from `earlier` until this time, disregarding leap seconds. This
    /// is negative if `earlier` is in fact later.
    pub fn seconds_since(self, earlier: Self) -> i64 {
        self.to_seconds() - earlier.to_seconds()
    }

    /// Returns the number of seconds since the start of the year 0, disregarding leap seconds.
    fn to_seconds(self) -> i64 {
        let (hour, minute) = (self.time.hour() as i64, self.time.minute() as i64);
        let second = (self.time.second() as i64).min(59);
        SECONDS_PER_DAY * self.date.day_number() + 60 * (60 * hour + minute) + second
    }

    /// Moves this time by a number of seconds, which may be negative, stopping at the first and last
    /// representable times. Leap seconds are disregarded.
    pub fn add_seconds(self, seconds: i64) -> Self {
        const VALID: &str = "the remainder is within a day";
        // Leap seconds are kept if possible, i.e. unless they would end up within a minute.
        if seconds % 60 != 0 || self.time.second() != Second::S60 {
            let total = self.to_seconds().saturating_add(seconds);
            let last_day = Date::MAX.day_number();
            let (day, second) = match total.div_euclid(SECONDS_PER_DAY) {
                ..0 => (0, 0),
                day if day > last_day => (last_day, SECONDS_PER_DAY - 1),
                day => (day, total.rem_euclid(SECONDS_PER_DAY)),
            };
            let time = Time::new(
                Hour::new((second / 3600) as u8).expect(VALID),
                Minute::new((second / 60 % 60) as u8).expect(VALID),
                Second::new((second % 60) as u8).expect(VALID),
                self.time.frac(),
            );
            return Self {
                date: Date::from_day_number(day).expect("the day is within range"),
                time: time.expect(VALID),
                marker: self.marker,
            };
        }
        let with_second = |date_time: Self, second| {
            let (hour, minute) = (date_time.time.hour(), date_time.time.minute());
            let time = Time::new(hour, minute, second, date_time.time.frac()).expect(VALID);
            Self { time, ..date_time }
        };
        with_second(
            with_second(self, Second::S59).add_seconds(seconds),
            Second::S60,
        )
    }
}

/// A part of the definition of a time zone, which describes when some offset takes effect.
///
/// This corresponds to the `STANDARD` and `DAYLIGHT` components of iCalendar (RFC 5545 §3.6.5), and
/// to the `TimeZoneRule` objects of JSCalendar (RFC 8984 §4.7.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observance {
    /// The time at which the offset first takes effect.
    ///
    /// Like all other times of an observance, this is given in terms of the offset which was
    /// previously in effect.
    pub start: DateTime<Local>,
    /// The offset which was previously in effect.
    pub offset_from: UtcOffset,
    /// The offset which takes effect.
    pub offset_to: UtcOffset,
    /// The rules according to which the offset takes effect again.
    pub rules: Vec<RRule>,
    /// Further times at which the offset takes effect.
    pub dates: Vec<DateTime<Local>>,
    /// Times at which the offset does not take effect, despite the above.
    pub exceptions: Vec<DateTime<Local>>,
}

/// The reasons for which a time zone cannot be constructed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum InvalidTimeZoneError {
    /// There are no observances, so no offset is ever in effect.
    #[error("a time zone must have at least one observance")]
    NoObservances,
    /// A recurrence rule cannot be expanded.
    #[error(transparent)]
    Expansion(#[from] ExpansionError),
}

/// A time zone which is defined by a set of [`Observance`]s.
///
/// Before the first observance takes effect, the offset is the one which that observance describes
/// as having been in effect previously.
///
/// Changes to the offset are found as they are needed, and at most the first 20,000 are
/// considered. This is enough for two in every representable year.
#[derive(Debug)]
pub struct CustomTimeZone {
    first_transition: i64,
    transitions: Mutex<Transitions>,
}

impl Clone for CustomTimeZone {
    fn clone(&self) -> Self {
        Self {
            first_transition: self.first_transition,
            transitions: Mutex::new(self.lock().clone()),
        }
    }
}

/// A change to the offset of a time zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transition {
    /// The moment at which it occurs, in seconds since the start of the year 0 in UTC.
    at: i64,
    /// The offset which was previously in effect according to the [`Observance`].
    ///
    /// If this differs from the `offset_to` of the previous transition, then the definition of the
    /// time zone is inconsistent. The time zone uses the latter in this case.
    pub offset_from: UtcOffset,
    /// The offset which takes effect.
    pub offset_to: UtcOffset,
}

/// The transitions of a time zone, which are only evaluated as far as they have been needed.
#[derive(Debug, Clone)]
struct Transitions {
    /// The offset which is in effect before the first transition, in seconds.
    initial_offset: i64,
    /// The known transitions in ascending order.
    known: Vec<Transition>,
    sources: Vec<Source>,
}

/// A source of transitions to a particular offset.
#[derive(Debug, Clone)]
struct Source {
    offset_from: UtcOffset,
    offset_to: UtcOffset,
    onsets: Peekable<Onsets>,
}

#[derive(Debug, Clone)]
struct Onsets {
    times: Times,
    /// These are in ascending order.
    exceptions: Vec<DateTime<Local>>,
}

#[derive(Debug, Clone)]
enum Times {
    Rule(Box<Occurrences<Local>>),
    List(vec::IntoIter<DateTime<Local>>),
}

impl Iterator for Onsets {
    type Item = DateTime<Local>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let time = match &mut self.times {
                Times::Rule(occurrences) => occurrences.next(),
                Times::List(dates) => dates.next(),
            }?;
            if self.exceptions.binary_search(&time).is_err() {
                return Some(time);
            }
        }
    }
}

impl Source {
    /// The next transition of this source.
    fn peek(&mut self) -> Option<Transition> {
        let onset = self.onsets.peek()?;
        Some(Transition {
            at: onset.to_seconds() - self.offset_from.to_seconds(),
            offset_from: self.offset_from,
            offset_to: self.offset_to,
        })
    }
}

impl Transitions {
    const MAX: usize = 20_000;

    /// Evaluates every transition up to and including the given moment.
    fn extend_to(&mut self, moment: i64) {
        while self.evaluate_next(moment) {}
    }

    /// Evaluates the next transition, unless it is after the given moment. Returns `false` iff
    /// there is no such transition.
    fn evaluate_next(&mut self, latest: i64) -> bool {
        if self.known.len() >= Self::MAX {
            return false;
        }
        let next = self.sources.iter_mut().filter_map(|source| {
            let transition = source.peek()?;
            Some((transition, source))
        });
        match next.min_by_key(|(transition, _)| transition.at) {
            Some((transition, source)) if transition.at <= latest => {
                source.onsets.next();
                match self.known.last_mut() {
                    Some(last) if last.at == transition.at => *last = transition,
                    _ => self.known.push(transition),
                }
                true
            }
            _ => false,
        }
    }

    /// Returns the offset after the first `count` known transitions.
    fn offset_after(&self, count: usize) -> i64 {
        match count.checked_sub(1) {
            Some(index) => self.known[index].offset_to.to_seconds(),
            None => self.initial_offset,
        }
    }
}

impl CustomTimeZone {
    /// Creates a time zone from its definition.
    pub fn new(
        observances: impl IntoIterator<Item = Observance>,
    ) -> Result<Self, InvalidTimeZoneError> {
        let mut sources = Vec::new();
        for observance in observances {
            let Observance {
                start,
                offset_from,
                offset_to,
                rules,
                mut dates,
                mut exceptions,
            } = observance;
            exceptions.sort_unstable();

            let mut add = |times| {
                let onsets = Onsets {
                    times,
                    exceptions: exceptions.clone(),
                };
                sources.push(Source {
                    offset_from,
                    offset_to,
                    onsets: onsets.peekable(),
                });
            };

            for mut rule in rules {
                // The end must be in UTC even though the start is not.
                if let Some(Termination::Until(DateTimeOrDate::DateTime(until))) =
                    &mut rule.termination
                    && until.marker == TimeFormat::Utc
                {
                    let local = offset_from.to_local(until.with_marker(Utc));
                    *until = local.with_marker(TimeFormat::Local);
                }
                add(Times::Rule(Box::new(rule.occurrences(start)?)));
            }
            dates.push(start);
            dates.sort_unstable();
            add(Times::List(dates.into_iter()));
        }

        // The offset before the first transition is taken from its source.
        let initial = sources.iter_mut().filter_map(|source| {
            let transition = source.peek()?;
            Some((transition.at, source.offset_from.to_seconds()))
        });
        let initial = initial.min_by_key(|&(at, _)| at);
        let (first_transition, initial_offset) =
            initial.ok_or(InvalidTimeZoneError::NoObservances)?;
        Ok(Self {
            first_transition,
            transitions: Mutex::new(Transitions {
                initial_offset,
                known: Vec::new(),
                sources,
            }),
        })
    }

    /// Iterates over the changes to the offset in order, as they are defined.
    ///
    /// The number of changes may be very large, but is finite.
    pub fn transitions(&self) -> impl Iterator<Item = Transition> {
        let mut sources = self.lock().clone();
        let mut index = 0;
        std::iter::from_fn(move || {
            while sources.known.len() <= index && sources.evaluate_next(i64::MAX) {}
            index += 1;
            sources.known.get(index - 1).copied()
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Transitions> {
        // The transitions are consistent at every point at which evaluating them could panic.
        self.transitions
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    /// Returns `true` iff any observance has taken effect at a moment, i.e. the definition of the
    /// time zone covers it.
    pub fn covers(&self, utc: DateTime<Utc>) -> bool {
        utc.to_seconds() >= self.first_transition
    }
}

impl Transition {
    /// The moment at which the change occurs.
    pub fn at(&self) -> DateTime<Utc> {
        let midnight = Time::new(Hour::H00, Minute::M00, Second::S00, None);
        let start = DateTime {
            date: Date::MIN,
            time: midnight.expect("midnight is a valid time"),
            marker: Utc,
        };
        start.add_seconds(self.at)
    }
}

impl TimeZone for CustomTimeZone {
    fn to_local(&self, utc: DateTime<Utc>) -> DateTime<Local> {
        let moment = utc.to_seconds();
        let mut transitions = self.lock();
        transitions.extend_to(moment);
        let known = &transitions.known;
        let count = known.partition_point(|transition| transition.at <= moment);
        let offset = transitions.offset_after(count);
        utc.add_seconds(offset).with_marker(Local)
    }

    fn to_utc(&self, local: DateTime<Local>) -> DateTime<Utc> {
        let time = local.to_seconds();
        let mut transitions = self.lock();
        // Offsets are less than a day, so nothing outside of this range is relevant.
        let (earliest, latest) = (time - SECONDS_PER_DAY, time + SECONDS_PER_DAY);
        transitions.extend_to(latest);
        let known = &transitions.known;

        // Go through the periods between transitions in order, starting with that which contains the
        // earliest relevant moment.
        let mut count = known.partition_point(|transition| transition.at <= earliest);
        while let Some(next) = known.get(count) {
            let offset = transitions.offset_after(count);
            // The time is within this period, or in a gap between it and the next.
            if time - offset < next.at || time - next.offset_to.to_seconds() < next.at {
                break;
            }
            count += 1;
        }
        let offset = transitions.offset_after(count);
        local.add_seconds(-offset).with_marker(Utc)
    }
}

/// An occurrence of a recurrence rule in some time zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZonedOccurrence {
    /// The local time given by the rule, which may not exist.
    pub local: DateTime<Local>,
    /// The moment at which the occurrence takes place.
    pub utc: DateTime<Utc>,
}

impl RRule {
    /// Like [`occurrences`](Self::occurrences), but in the given time zone.
    ///
    /// Occurrences are in ascending order. Those whose local time does not exist are moved as
    /// described by [`TimeZone::to_utc`]. If this would result in more than one occurrence at the
    /// same moment, then only one of them is included.
    pub fn occurrences_in<Z: TimeZone>(
        &self,
        start: DateTime<Local>,
        zone: Z,
    ) -> Result<ZonedOccurrences<Z>, ExpansionError> {
        self.expand_in(zone, |rule| rule.occurrences(start))
    }

    /// Like [`matches`](Self::matches), but in the given time zone.
    pub fn matches_in<Z: TimeZone>(
        &self,
        start: DateTime<Local>,
        zone: Z,
    ) -> Result<ZonedOccurrences<Z>, ExpansionError> {
        self.expand_in(zone, |rule| rule.matches(start))
    }

    fn expand_in<Z: TimeZone>(
        &self,
        zone: Z,
        expand: impl FnOnce(&Self) -> Result<Occurrences<Local>, ExpansionError>,
    ) -> Result<ZonedOccurrences<Z>, ExpansionError> {
        // The end cannot be evaluated in terms of local time.
        let mut rule = self.clone();
        let termination = rule.termination.take();
        let (mut remaining, mut until) = (None, None);
        match termination {
            Some(Termination::Count(count)) => remaining = Some(count),
            Some(Termination::Until(DateTimeOrDate::DateTime(end)))
                if end.marker == TimeFormat::Utc =>
            {
                until = Some(end.with_marker(Utc));
            }
            local => rule.termination = local,
        }
        Ok(ZonedOccurrences {
            occurrences: expand(&rule)?,
            zone,
            pending: Vec::new(),
            last: None,
            remaining,
            until,
        })
    }
}

/// The iterator returned by [`RRule::occurrences_in`].
#[derive(Debug, Clone)]
pub struct ZonedOccurrences<Z> {
    occurrences: Occurrences<Local>,
    zone: Z,
    /// Occurrences which have been evaluated already, in descending order.
    pending: Vec<ZonedOccurrence>,
    last: Option<DateTime<Utc>>,
    remaining: Option<u64>,
    until: Option<DateTime<Utc>>,
}

impl<Z: TimeZone> ZonedOccurrences<Z> {
    /// Evaluates at least one more occurrence, if there are any.
    fn evaluate(&mut self) -> Option<()> {
        // Occurrences in a gap are moved past those which directly follow the gap, and so the latter
        // have to be evaluated as well before any can be returned.
        let mut latest: Option<DateTime<Local>> = None;
        for local in self.occurrences.by_ref() {
            let utc = self.zone.to_utc(local);
            self.pending.push(ZonedOccurrence { local, utc });
            let actual = self.zone.to_local(utc);
            if actual > local {
                latest = latest.max(Some(actual));
            } else if latest.is_none_or(|latest| local >= latest) {
                break;
            }
        }
        // Of those at the same moment, prefer the one whose local time actually exists.
        self.pending.sort_unstable_by_key(|occurrence| {
            Reverse((occurrence.utc, Reverse(occurrence.local)))
        });
        (!self.pending.is_empty()).then_some(())
    }
}

impl<Z: TimeZone> Iterator for ZonedOccurrences<Z> {
    type Item = ZonedOccurrence;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == Some(0) {
            return None;
        }
        let next = loop {
            match self.pending.pop() {
                Some(next) if self.last.is_none_or(|last| next.utc > last) => break next,
                Some(_) => {}
                None => self.evaluate()?,
            }
        };
        if self.until.is_some_and(|until| next.utc > until) {
            self.remaining = Some(0);
            return None;
        }
        self.remaining = self.remaining.map(|remaining| remaining - 1);
        self.last = Some(next.utc);
        Some(next)
    }
}
