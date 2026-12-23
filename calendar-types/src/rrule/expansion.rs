//! Expansion of recurrence rules into the dates and times that they describe.
//!
//! This follows the algorithm of RFC 8984 §4.3.3.1, which is a more precise formulation of RFC 5545
//! §3.3.10. The only intentional difference is that a numbered weekday in a yearly rule counts from
//! the start of the month if there is a BYMONTH part, as is specified by RFC 5545. Otherwise, rules
//! such as "the first Sunday in November" could not be expressed.

use thiserror::Error;

use super::{
    FreqByRules, MonthDaySet, MonthDaySetIndex, RRule, Skip, Termination, WeekNoSet,
    WeekNoSetIndex, WeekdayNum,
};
use crate::{
    primitive::Sign,
    time::{
        Date, DateTime, DateTimeOrDate, Day, FractionalSecond, Hour, IsoWeek, Minute, Month,
        Second, Time, TimeFormat, Weekday, Year,
    },
};

/// The reasons for which a recurrence rule cannot be expanded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum ExpansionError {
    /// The rule uses a calendar system other than the Gregorian calendar.
    #[error("only recurrence rules in the Gregorian calendar can be expanded")]
    UnsupportedCalendar,
    /// The rule ends at a time in UTC, but the start is a local time. These can only be compared
    /// given a time zone.
    #[error("the end of the rule is in UTC, but its start is not")]
    UntilRequiresTimeZone,
    /// The rule repeats more often than daily, but the start is a date.
    #[error("a rule which starts with a date cannot repeat more often than daily")]
    FrequencyRequiresTime,
}

impl RRule {
    /// Iterates over the occurrences of this rule, in ascending order.
    ///
    /// The first occurrence is always `start`, whether or not it matches the rule. Occurrences are
    /// local to the time zone of `start`. In particular, they do not take into account that some
    /// may not exist because of changes to the offset of that time zone.
    ///
    /// To convert the occurrences to a time zone, use [`occurrences_in`](Self::occurrences_in).
    ///
    /// The iterator is infinite in principle if the rule has neither a COUNT nor an UNTIL part, but
    /// stops at the end of the year 9999.
    ///
    /// ```
    /// use calendar_types::{
    ///     rrule::{ByMonthDayRule, CoreByRules, FreqByRules, RRule, Termination},
    ///     time::{Date, DateTime, Day, Hour, Local, Minute, Month, Second, Time, Year},
    /// };
    ///
    /// // Monthly on the 31st. Months with fewer days are skipped.
    /// let rule = RRule {
    ///     freq: FreqByRules::Monthly(ByMonthDayRule { by_month_day: None }),
    ///     core_by_rules: CoreByRules::default(),
    ///     interval: None,
    ///     termination: Some(Termination::Count(4)),
    ///     week_start: None,
    ///     rscale: None,
    /// };
    /// let start = DateTime {
    ///     date: Date::new(Year::new(2026)?, Month::Jan, Day::D31)?,
    ///     time: Time::new(Hour::H09, Minute::M00, Second::S00, None)?,
    ///     marker: Local,
    /// };
    ///
    /// let months: Vec<_> = rule.occurrences(start)?.map(|dt| dt.date.month()).collect();
    /// assert_eq!(months, [Month::Jan, Month::Mar, Month::May, Month::Jul]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn occurrences<M>(&self, start: DateTime<M>) -> Result<Occurrences<M>, ExpansionError>
    where
        M: Copy + Into<TimeFormat>,
    {
        Occurrences::new(self, start, true)
    }

    /// Like [`occurrences`](Self::occurrences), but only includes `start` if it matches the rule.
    ///
    /// This is the interpretation of rules which describe exceptions, i.e. the `EXRULE` property of
    /// iCalendar and the `excludedRecurrenceRules` property of JSCalendar.
    pub fn matches<M>(&self, start: DateTime<M>) -> Result<Occurrences<M>, ExpansionError>
    where
        M: Copy + Into<TimeFormat>,
    {
        Occurrences::new(self, start, false)
    }

    /// Like [`occurrences`](Self::occurrences), but for a start without a time.
    ///
    /// Parts of the rule which refer to times are ignored (RFC 5545 §3.3.10).
    pub fn dates(&self, start: Date) -> Result<Dates, ExpansionError> {
        Dates::new(self, start, true)
    }

    /// Like [`matches`](Self::matches), but for a start without a time.
    pub fn matching_dates(&self, start: Date) -> Result<Dates, ExpansionError> {
        Dates::new(self, start, false)
    }
}

/// The iterator returned by [`RRule::occurrences`].
#[derive(Debug, Clone)]
pub struct Occurrences<M> {
    expansion: Expansion,
    /// The fraction of a second, which is the same for every occurrence.
    frac: Option<FractionalSecond>,
    marker: M,
}

impl<M: Copy + Into<TimeFormat>> Occurrences<M> {
    fn new(rule: &RRule, start: DateTime<M>, includes_start: bool) -> Result<Self, ExpansionError> {
        let until = match &rule.termination {
            Some(Termination::Until(DateTimeOrDate::DateTime(until))) => {
                if until.marker == TimeFormat::Utc && start.marker.into() == TimeFormat::Local {
                    return Err(ExpansionError::UntilRequiresTimeZone);
                }
                Some(Moment::new(until.date, until.time))
            }
            // The type should be the same as that of the start, but the intent is clear.
            Some(Termination::Until(DateTimeOrDate::Date(until))) => Some(Moment::end_of(*until)),
            Some(Termination::Count(_)) | None => None,
        };
        let moment = Moment::new(start.date, start.time);
        Ok(Self {
            expansion: Expansion::new(rule, moment, until, includes_start)?,
            frac: start.time.frac(),
            marker: start.marker,
        })
    }
}

impl<M: Copy> Iterator for Occurrences<M> {
    type Item = DateTime<M>;

    fn next(&mut self) -> Option<Self::Item> {
        let Moment(day, hour, minute, second) = self.expansion.next()?;
        let time = Time::new(
            Hour::new(hour).expect(VALID),
            Minute::new(minute).expect(VALID),
            Second::new(second).expect(VALID),
            self.frac,
        );
        Some(DateTime {
            date: Date::from_day_number(day).expect(VALID),
            time: time.expect(VALID),
            marker: self.marker,
        })
    }
}

const VALID: &str = "occurrences are valid dates and times";

/// The iterator returned by [`RRule::dates`].
#[derive(Debug, Clone)]
pub struct Dates(Expansion);

impl Dates {
    fn new(rule: &RRule, start: Date, includes_start: bool) -> Result<Self, ExpansionError> {
        if let FreqByRules::Secondly(_) | FreqByRules::Minutely(_) | FreqByRules::Hourly(_) =
            rule.freq
        {
            return Err(ExpansionError::FrequencyRequiresTime);
        }
        let until = match &rule.termination {
            Some(Termination::Until(DateTimeOrDate::DateTime(until))) => Some(until.date),
            Some(Termination::Until(DateTimeOrDate::Date(until))) => Some(*until),
            Some(Termination::Count(_)) | None => None,
        };

        let start = Moment(start.day_number(), 0, 0, 0);
        let mut expansion = Expansion::new(rule, start, until.map(Moment::end_of), includes_start)?;
        expansion.rule.hours = vec![0];
        expansion.rule.minutes = vec![0];
        expansion.rule.seconds = vec![0];
        Ok(Self(expansion))
    }
}

impl Iterator for Dates {
    type Item = Date;

    fn next(&mut self) -> Option<Self::Item> {
        let Moment(day, ..) = self.0.next()?;
        Some(Date::from_day_number(day).expect(VALID))
    }
}

/// A day number, followed by an hour, minute, and second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Moment(i64, u8, u8, u8);

impl Moment {
    fn new(date: Date, time: Time) -> Self {
        let (hour, minute, second) = (time.hour(), time.minute(), time.second());
        Self(date.day_number(), hour as u8, minute as u8, second as u8)
    }

    /// The last moment of a day, including any leap second.
    fn end_of(date: Date) -> Self {
        Self(date.day_number(), 23, 59, 60)
    }
}

/// The number of days in 400 years, which is always the same, and is a whole number of weeks.
const DAYS_PER_CYCLE: i64 = 146_097;

const HOURS_PER_DAY: i64 = 24;
const MINUTES_PER_DAY: i64 = 60 * HOURS_PER_DAY;
const SECONDS_PER_DAY: i64 = 60 * MINUTES_PER_DAY;

/// The length of the periods into which time is divided by the FREQ part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    Year,
    Month,
    Week,
    Day,
    /// An even division of a day into the given number of parts.
    Fraction(i64),
}

/// A rule from which any information implied by the start has been made explicit.
#[derive(Debug, Clone)]
struct Rule {
    unit: Unit,
    /// A bitset of the months from 1 through 12.
    months: Option<u16>,
    week_nos: Option<WeekNoSet>,
    year_days: Option<Vec<i16>>,
    month_days: Option<MonthDaySet>,
    weekdays: Option<Vec<WeekdayNum>>,
    /// The period within which numbered weekdays are counted. If this is `None`, then the numbers
    /// are not permitted, and are ignored.
    numbering: Option<Unit>,
    hours: Vec<u8>,
    minutes: Vec<u8>,
    seconds: Vec<u8>,
    positions: Option<Vec<i16>>,
    week_start: Weekday,
    skip: Skip,
}

/// A day, and its position within its year and month.
#[derive(Debug, Clone, Copy)]
struct DayInfo {
    number: i64,
    date: Date,
    /// The day of the year, starting from 1.
    year_day: i64,
}

impl DayInfo {
    fn new(number: i64) -> Option<Self> {
        let date = Date::from_day_number(number)?;
        Some(Self {
            number,
            date,
            year_day: number - start_of_year(date.year().get().into()) + 1,
        })
    }

    fn days_in_year(&self) -> i64 {
        if self.date.year().is_leap_year() {
            366
        } else {
            365
        }
    }

    fn days_in_month(&self) -> i64 {
        Date::maximum_day(self.date.year(), self.date.month()) as i64
    }
}

/// The day number of January 1st, which need not be in a representable year.
fn start_of_year(year: i64) -> i64 {
    let past = year - 1;
    365 * year + past.div_euclid(4) - past.div_euclid(100) + past.div_euclid(400) + 1
}

/// Counts from both ends of a period of the given length, starting from 1 and -1 respectively.
fn from_both_ends(position: i64, length: i64) -> [i64; 2] {
    [position, position - length - 1]
}

impl Rule {
    fn new(rule: &RRule, start: Moment) -> Result<Self, ExpansionError> {
        let Moment(start_day, hour, minute, second) = start;
        let day = DayInfo::new(start_day).expect("the start is a valid date");
        let core = &rule.core_by_rules;

        let (unit, by_month_day, by_year_day, week_nos) = match &rule.freq {
            FreqByRules::Secondly(by) => (
                Unit::Fraction(SECONDS_PER_DAY),
                by.by_month_day,
                by.by_year_day.as_ref(),
                None,
            ),
            FreqByRules::Minutely(by) => (
                Unit::Fraction(MINUTES_PER_DAY),
                by.by_month_day,
                by.by_year_day.as_ref(),
                None,
            ),
            FreqByRules::Hourly(by) => (
                Unit::Fraction(HOURS_PER_DAY),
                by.by_month_day,
                by.by_year_day.as_ref(),
                None,
            ),
            FreqByRules::Daily(by) => (Unit::Day, by.by_month_day, None, None),
            FreqByRules::Weekly => (Unit::Week, None, None, None),
            FreqByRules::Monthly(by) => (Unit::Month, by.by_month_day, None, None),
            FreqByRules::Yearly(by) => (
                Unit::Year,
                by.by_month_day,
                by.by_year_day.as_ref(),
                by.by_week_no,
            ),
        };

        let skip = match &rule.rscale {
            Some(rscale) if !rscale.is_gregorian() => {
                return Err(ExpansionError::UnsupportedCalendar);
            }
            Some(rscale) => rscale.skip,
            None => Skip::Omit,
        };
        let mut months = match &core.by_month {
            Some(set) => {
                let mut months = 0;
                for month in set.iter() {
                    let month = month.to_gregorian();
                    months |= 1 << month.ok_or(ExpansionError::UnsupportedCalendar)? as u8;
                }
                Some(months)
            }
            None => None,
        };
        let numbering = match unit {
            Unit::Month => Some(Unit::Month),
            Unit::Year if week_nos.is_some() => None,
            Unit::Year if months.is_some() => Some(Unit::Month),
            Unit::Year => Some(Unit::Year),
            _ => None,
        };

        // Anything which is not determined by the rule is taken from the start.
        let mut month_days = by_month_day;
        let mut weekdays: Option<Vec<_>> = core.by_day.as_ref().map(|set| set.iter().collect());
        let start_month_day = || {
            let mut set = MonthDaySet::default();
            set.set(MonthDaySetIndex::from_signed_month_day(
                Sign::Pos,
                day.date.day(),
            ));
            Some(set)
        };
        let start_weekday = || {
            Some(vec![WeekdayNum {
                ordinal: None,
                weekday: day.date.weekday(),
            }])
        };
        match unit {
            Unit::Year if by_year_day.is_none() => {
                let is_missing_month = months.is_none() && week_nos.is_none();
                if is_missing_month && (month_days.is_some() || weekdays.is_none()) {
                    months = Some(1 << day.date.month() as u8);
                }
                if month_days.is_none() && weekdays.is_none() {
                    match week_nos {
                        None => month_days = start_month_day(),
                        Some(_) => weekdays = start_weekday(),
                    }
                }
            }
            Unit::Month if month_days.is_none() && weekdays.is_none() => {
                month_days = start_month_day();
            }
            Unit::Week if weekdays.is_none() => weekdays = start_weekday(),
            _ => {}
        }

        // A time is only taken from the start if it is not already determined by the period.
        let per_day = match unit {
            Unit::Fraction(per_day) => per_day,
            _ => 1,
        };
        let default = |is_free: bool, end: u8, start: u8| match is_free {
            true => (0..end).collect(),
            false => vec![start],
        };

        // Leap seconds are treated as the second before, since whether a given minute has one is
        // not known (RFC 5545 §3.3.5).
        let mut seconds: Vec<_> = match core.by_second {
            Some(set) => Second::iter()
                .filter(|&second| set.get(second))
                .map(|second| (second as u8).min(59))
                .collect(),
            None => default(per_day >= SECONDS_PER_DAY, 60, second.min(59)),
        };
        seconds.dedup();

        Ok(Self {
            unit,
            months,
            week_nos,
            year_days: by_year_day.map(|days| days.iter().map(|day| day.get()).collect()),
            month_days,
            weekdays,
            numbering,
            hours: match core.by_hour {
                Some(set) => Hour::iter()
                    .filter(|&hour| set.get(hour))
                    .map(|hour| hour as u8)
                    .collect(),
                None => default(per_day >= HOURS_PER_DAY, 24, hour),
            },
            minutes: match core.by_minute {
                Some(set) => Minute::iter()
                    .filter(|&minute| set.get(minute))
                    .map(|minute| minute as u8)
                    .collect(),
                None => default(per_day >= MINUTES_PER_DAY, 60, minute),
            },
            seconds,
            positions: core
                .by_set_pos
                .as_ref()
                .map(|set| set.iter().map(|position| position.get()).collect()),
            week_start: rule.week_start.unwrap_or(Weekday::Monday),
            skip,
        })
    }

    fn has_month(&self, month: Month) -> bool {
        self.months
            .is_none_or(|months| months & (1 << month as u8) != 0)
    }

    fn has_month_day(&self, sign: Sign, day: i64) -> bool {
        self.month_days.is_none_or(|set| {
            let day = u8::try_from(day).ok().and_then(|day| Day::new(day).ok());
            day.is_some_and(|day| set.get(MonthDaySetIndex::from_signed_month_day(sign, day)))
        })
    }

    /// Evaluates the BYDAY part.
    fn has_weekday(&self, day: &DayInfo) -> bool {
        let Some(weekdays) = &self.weekdays else {
            return true;
        };
        let (position, length) = match self.numbering {
            Some(Unit::Month) => (day.date.day() as i64, day.days_in_month()),
            _ => (day.year_day, day.days_in_year()),
        };
        let weekday = day.date.weekday();
        weekdays.iter().any(|expected| {
            expected.weekday == weekday
                && match expected.ordinal {
                    Some((sign, n)) if self.numbering.is_some() => {
                        let n = n as i64;
                        match sign {
                            Sign::Pos => (position - 1) / 7 + 1 == n,
                            Sign::Neg => (length - position) / 7 + 1 == n,
                        }
                    }
                    _ => true,
                }
        })
    }

    /// Evaluates the BYWEEKNO part. The first week of a year is the first with at least four days in
    /// that year.
    fn has_week_no(&self, day: &DayInfo) -> bool {
        let Some(week_nos) = &self.week_nos else {
            return true;
        };
        let first_week_of = |year: i64| {
            let start = start_of_year(year);
            let offset = days_since(self.week_start, weekday_of(start));
            if offset <= 3 {
                start - offset
            } else {
                start - offset + 7
            }
        };

        let year = i64::from(day.date.year().get());
        // Days at either end of a year can belong to a week of the adjacent year.
        let year = match day.number {
            number if number < first_week_of(year) => year - 1,
            number if number >= first_week_of(year + 1) => year + 1,
            _ => year,
        };
        let (start, end) = (first_week_of(year), first_week_of(year + 1));
        let week = (day.number - start) / 7 + 1;
        let weeks = (end - start) / 7;
        from_both_ends(week, weeks).into_iter().any(|week| {
            let sign = if week > 0 { Sign::Pos } else { Sign::Neg };
            let week = IsoWeek::from_index(week.unsigned_abs() as u8);
            week.is_some_and(|week| week_nos.get(WeekNoSetIndex::from_signed_week(sign, week)))
        })
    }

    /// Evaluates every part which refers to days, other than BYSETPOS.
    fn has_day(&self, day: &DayInfo) -> bool {
        let month_day = day.date.day() as i64;
        self.has_month(day.date.month())
            && self.has_week_no(day)
            && self.year_days.as_ref().is_none_or(|days| {
                let positions = from_both_ends(day.year_day, day.days_in_year());
                days.iter().any(|&day| positions.contains(&day.into()))
            })
            && (self.has_month_day(Sign::Pos, month_day)
                || self.has_month_day(Sign::Neg, day.days_in_month() - month_day + 1))
            && self.has_weekday(day)
    }

    /// Finds the replacements for days which do not exist in the given month, such as the 31st of
    /// June (RFC 7529 §4.1).
    fn replacements(&self, year: Year, month: Month) -> Option<i64> {
        let is_applicable = self.skip != Skip::Omit
            && self.month_days.is_some()
            && self.week_nos.is_none()
            && self.year_days.is_none()
            && self.has_month(month);
        let last = Date::maximum_day(year, month);
        let mut missing = last as i64 + 1..=31;
        if !is_applicable || !missing.any(|day| self.has_month_day(Sign::Pos, day)) {
            return None;
        }
        let last = Date::new(year, month, last).expect("the month has this day");
        let number = match self.skip {
            Skip::Forward => last.day_number() + 1,
            _ => last.day_number(),
        };
        let day = DayInfo::new(number)?;
        self.has_weekday(&day).then_some(number)
    }

    /// Returns the days of a period, in ascending order.
    fn days_in(&self, period: i64) -> Vec<i64> {
        let to_year = |year: i64| Year::new(u16::try_from(year).ok()?).ok();
        let (range, months) = match self.unit {
            Unit::Year => {
                let range = start_of_year(period)..start_of_year(period + 1);
                (range, to_year(period).map(|year| (year, 1..=12)))
            }
            Unit::Month => {
                let year = to_year(period.div_euclid(12)).expect("the period is in range");
                let number = period.rem_euclid(12) as u8 + 1;
                let month = Month::new(number).expect("the month is in range");
                let first = Date::new(year, month, Day::D01).expect("every month has a first day");
                let start = first.day_number();
                let range = start..start + Date::maximum_day(year, month) as i64;
                (range, Some((year, number..=number)))
            }
            Unit::Week => {
                let start = 7 * period + start_of_weeks(self.week_start);
                (start..start + 7, None)
            }
            Unit::Day | Unit::Fraction(_) => (period..period + 1, None),
        };

        let days = range
            .filter_map(DayInfo::new)
            .filter(|day| self.has_day(day));
        let mut days: Vec<_> = days.map(|day| day.number).collect();
        if self.skip != Skip::Omit
            && let Some((year, months)) = months
        {
            let months = months.filter_map(|month| Month::new(month).ok());
            days.extend(months.filter_map(|month| self.replacements(year, month)));
            days.sort_unstable();
            days.dedup();
        }
        days
    }
}

/// The weekday of a day number.
fn weekday_of(day: i64) -> Weekday {
    // Day 0 is January 1st of the year 0, which was a Saturday in the proleptic Gregorian calendar.
    Weekday::from_repr((day + 5).rem_euclid(7) as u8).expect("the remainder is less than 7")
}

/// The number of days from the last `start` up to and including `weekday`.
fn days_since(start: Weekday, weekday: Weekday) -> i64 {
    (weekday as i64 - start as i64).rem_euclid(7)
}

/// The first day of some week, from which others can be counted.
fn start_of_weeks(week_start: Weekday) -> i64 {
    days_since(weekday_of(0), week_start)
}

impl Date {
    /// The first representable date.
    pub(crate) const MIN: Self = match Self::new(Year::MIN, Month::Jan, Day::D01) {
        Ok(date) => date,
        Err(_) => unreachable!(),
    };

    /// The last representable date.
    pub(crate) const MAX: Self = match Self::new(Year::MAX, Month::Dec, Day::D31) {
        Ok(date) => date,
        Err(_) => unreachable!(),
    };

    /// Returns the day of the week.
    pub fn weekday(self) -> Weekday {
        weekday_of(self.day_number())
    }

    /// Returns the number of days since January 1st of the year 0.
    pub(crate) fn day_number(self) -> i64 {
        let days_before: i64 = Month::iter()
            .take_while(|&month| month < self.month())
            .map(|month| Self::maximum_day(self.year(), month) as i64)
            .sum();
        start_of_year(self.year().get().into()) + days_before + self.day() as i64 - 1
    }

    /// The inverse of [`day_number`](Self::day_number).
    pub(crate) fn from_day_number(number: i64) -> Option<Self> {
        // Every 400 years have the same number of days, so this is off by at most one.
        let mut year = (400 * number).div_euclid(DAYS_PER_CYCLE);
        if start_of_year(year) > number {
            year -= 1;
        } else if start_of_year(year + 1) <= number {
            year += 1;
        }
        let mut day = number - start_of_year(year) + 1;
        let year = Year::new(u16::try_from(year).ok()?).ok()?;
        for month in Month::iter() {
            let length = Self::maximum_day(year, month) as i64;
            if day <= length {
                let day = Day::new(day as u8).expect("the day is within the month");
                return Some(Self::new(year, month, day).expect("the day is within the month"));
            }
            day -= length;
        }
        unreachable!("the day is within the year")
    }
}

/// The occurrences within a single period, which are every combination of its days and times.
#[derive(Debug, Clone, Default)]
struct Period {
    days: Vec<i64>,
    /// The part of the day to which the period is limited, if it is shorter than a day. Each of
    /// these takes the place of the corresponding part of the rule.
    hour: Option<u8>,
    minute: Option<u8>,
    second: Option<u8>,
    /// The indices which are selected by BYSETPOS, in ascending order.
    selection: Option<Vec<usize>>,
    /// The index of the next occurrence, or of the next index if there is a selection.
    cursor: usize,
}

/// The iterator underlying both [`Occurrences`] and [`Dates`].
#[derive(Debug, Clone)]
struct Expansion {
    rule: Rule,
    /// The number of the next period, in terms of the [`Unit`] of the rule. This is `None` once
    /// there are no further periods.
    next_period: Option<i64>,
    interval: i64,
    period: Period,
    start: Moment,
    until: Option<Moment>,
    /// The number of occurrences left according to the COUNT part.
    remaining: Option<u64>,
    includes_start: bool,
    last: Option<Moment>,
}

impl Expansion {
    fn new(
        rrule: &RRule,
        start: Moment,
        until: Option<Moment>,
        includes_start: bool,
    ) -> Result<Self, ExpansionError> {
        let rule = Rule::new(rrule, start)?;
        let Moment(day, hour, minute, second) = start;
        let date = Date::from_day_number(day).expect("the start is a valid date");
        let first_period = match rule.unit {
            Unit::Year => date.year().get().into(),
            Unit::Month => 12 * i64::from(date.year().get()) + date.month() as i64 - 1,
            Unit::Week => (day - start_of_weeks(rule.week_start)).div_euclid(7),
            Unit::Day => day,
            Unit::Fraction(per_day) => {
                let second =
                    60 * (60 * i64::from(hour) + i64::from(minute)) + i64::from(second.min(59));
                per_day * day + second / (SECONDS_PER_DAY / per_day)
            }
        };
        // Any longer interval would end the iteration after the first period regardless.
        let interval = rrule.interval.map_or(1, |interval| interval.get().get());
        let interval = interval.min(1 << 40) as i64;

        let mut expansion = Self {
            rule,
            next_period: Some(first_period),
            interval,
            period: Period::default(),
            start,
            until,
            remaining: match rrule.termination {
                Some(Termination::Count(count)) => Some(count),
                _ => None,
            },
            includes_start,
            last: None,
        };
        if !expansion.is_satisfiable() {
            expansion.next_period = None;
        }
        Ok(expansion)
    }

    /// Returns `false` if no period can ever satisfy the parts of the rule which refer to times, or
    /// in some cases those which refer to days.
    ///
    /// Without this, a rule such as "every 2 hours, at an odd hour" which starts at an even hour
    /// would be searched in vain until the end of time.
    fn is_satisfiable(&self) -> bool {
        let (Unit::Fraction(per_day), Some(first)) = (self.rule.unit, self.next_period) else {
            return true;
        };
        // If days are passed over, then `advance` cannot tell when it has seen every kind of day.
        let Moment(start, ..) = self.start;
        let mut days = (start..start + DAYS_PER_CYCLE).filter_map(DayInfo::new);
        if self.interval > per_day && !days.any(|day| self.rule.has_day(&day)) {
            return false;
        }
        // Every period has the same number of occurrences, so BYSETPOS either always selects one of
        // them or never does.
        let is_free = |unit| per_day < unit;
        let length = [
            (MINUTES_PER_DAY, &self.rule.minutes),
            (SECONDS_PER_DAY, &self.rule.seconds),
        ]
        .iter()
        .map(|&(unit, values)| if is_free(unit) { values.len() } else { 1 })
        .product::<usize>();
        let mut positions = self.rule.positions.iter().flatten();
        if self.rule.positions.is_some()
            && !positions.any(|position| usize::from(position.unsigned_abs()) <= length)
        {
            return false;
        }
        // The periods which are reached on some day are exactly those which are congruent.
        let step = gcd(self.interval, per_day);
        let first = first.rem_euclid(step);
        (first..per_day)
            .step_by(step as usize)
            .any(|n| self.time_of_period(per_day, n).is_some())
    }

    /// Returns the limits on times within the `n`th period of a day, provided that they satisfy the
    /// parts of the rule which refer to times.
    fn time_of_period(&self, per_day: i64, n: i64) -> Option<[Option<u8>; 3]> {
        let second = n * (SECONDS_PER_DAY / per_day);
        let rule = &self.rule;
        let limit = |applies: bool, value: i64, permitted: &[u8]| {
            let value = value as u8;
            match applies {
                true => permitted.contains(&value).then_some(Some(value)),
                false => Some(None),
            }
        };
        Some([
            limit(true, second / 3600, &rule.hours)?,
            limit(per_day >= MINUTES_PER_DAY, second / 60 % 60, &rule.minutes)?,
            limit(per_day >= SECONDS_PER_DAY, second % 60, &rule.seconds)?,
        ])
    }

    /// Finds the first period of a day which is after the `n`th, can be reached from it, and satisfies
    /// the parts of the rule which refer to times.
    fn next_period_of_day(&self, per_day: i64, n: i64) -> Option<i64> {
        // This goes through the times permitted by the rule, rather than the periods of the day, since
        // the latter can be numerous even if there are few of the former.
        const ANY: &[u8] = &[0];
        let minutes = if per_day >= MINUTES_PER_DAY {
            &self.rule.minutes
        } else {
            ANY
        };
        let seconds = if per_day >= SECONDS_PER_DAY {
            &self.rule.seconds
        } else {
            ANY
        };
        let (per_hour, per_minute) = (per_day / 24, (per_day / MINUTES_PER_DAY).max(1));

        let hours = self
            .rule
            .hours
            .iter()
            .map(|&hour| per_hour * i64::from(hour));
        for hour in hours.filter(|hour| hour + per_hour > n) {
            let minutes = minutes
                .iter()
                .map(|&minute| hour + per_minute * i64::from(minute));
            for minute in minutes.filter(|minute| minute + per_minute > n) {
                let mut periods = seconds.iter().map(|&second| minute + i64::from(second));
                let next = periods.find(|&next| next > n && (next - n) % self.interval == 0);
                if next.is_some() {
                    return next;
                }
            }
        }
        None
    }

    /// Moves to the next period which has any occurrences, or returns `None` if there are none.
    fn advance(&mut self) -> Option<()> {
        /// The day number of January 1st of the year 10000.
        const END: i64 = 3_652_425;

        // The calendar repeats itself every 400 years, including the days of the week. Hence if every
        // period since the last occurrence was empty and there have been this many, then a period
        // has been reached which is equivalent to an earlier one, and so must all others be empty.
        let cycle = match self.rule.unit {
            Unit::Year => 400,
            Unit::Month => 12 * 400,
            Unit::Week => DAYS_PER_CYCLE / 7,
            Unit::Day => DAYS_PER_CYCLE,
            // This counts days, which only works if none are passed over.
            Unit::Fraction(per_day) if self.interval <= per_day => DAYS_PER_CYCLE,
            Unit::Fraction(_) => i64::MAX,
        };
        let mut empty_periods = 0;

        loop {
            if empty_periods >= cycle {
                self.next_period = None;
            }
            let period = self.next_period?;
            let is_over = match self.rule.unit {
                Unit::Year => period >= 10_000,
                Unit::Month => period >= 12 * 10_000,
                Unit::Week => 7 * period >= END,
                Unit::Day => period >= END,
                Unit::Fraction(per_day) => period >= per_day * END,
            };
            if is_over {
                self.next_period = None;
                return None;
            }
            self.next_period = Some(period + self.interval);

            self.period = match self.rule.unit {
                Unit::Fraction(per_day) => {
                    let (day, n) = (period.div_euclid(per_day), period.rem_euclid(per_day));
                    let days = match self.period.days[..] {
                        // The days are the same as those of the previous period, which had some.
                        [last] if last == day => vec![day],
                        _ => self.rule.days_in(day),
                    };
                    if days.is_empty() {
                        // Proceed to the first period of a later day.
                        let distance = per_day * (day + 1) - period;
                        let steps = (distance + self.interval - 1) / self.interval;
                        self.next_period = Some(period + steps * self.interval);
                        empty_periods += 1;
                        continue;
                    }
                    let Some([hour, minute, second]) = self.time_of_period(per_day, n) else {
                        // Proceed to the next period of this day which satisfies the rule, if any.
                        // Otherwise, any step which leaves the day will do.
                        let next = self.next_period_of_day(per_day, n);
                        let distance = next.unwrap_or(per_day) - n;
                        let steps = (distance + self.interval - 1) / self.interval;
                        self.next_period = Some(period + steps * self.interval);
                        self.period.days = days;
                        self.period.selection = Some(Vec::new());
                        continue;
                    };
                    Period {
                        days,
                        hour,
                        minute,
                        second,
                        ..Period::default()
                    }
                }
                _ => Period {
                    days: self.rule.days_in(period),
                    ..Period::default()
                },
            };

            let length = self.length();
            if let Some(positions) = &self.rule.positions {
                let to_index = |&position: &i16| {
                    let distance = usize::from(position.unsigned_abs());
                    match position > 0 {
                        true => Some(distance - 1).filter(|&index| index < length),
                        false => length.checked_sub(distance),
                    }
                };
                let mut selection: Vec<_> = positions.iter().filter_map(to_index).collect();
                selection.sort_unstable();
                selection.dedup();
                self.period.selection = Some(selection);
            } else {
                // Days before the start would be discarded one by one otherwise.
                let is_early = |&day: &i64| day < self.start.0;
                let early_days = self.period.days.partition_point(is_early);
                let times_per_day = length.checked_div(self.period.days.len()).unwrap_or(0);
                self.period.cursor = early_days * times_per_day;
            }
            let is_empty = match &self.period.selection {
                Some(selection) => selection.is_empty(),
                None => length == 0,
            };
            if !is_empty {
                return Some(());
            }
            if !matches!(self.rule.unit, Unit::Fraction(_)) {
                empty_periods += 1;
            }
        }
    }

    /// The times of day in the current period.
    fn times(&self) -> [&[u8]; 3] {
        fn of<'a>(limit: &'a Option<u8>, permitted: &'a [u8]) -> &'a [u8] {
            match limit {
                Some(value) => std::slice::from_ref(value),
                None => permitted,
            }
        }
        let (rule, period) = (&self.rule, &self.period);

        [
            of(&period.hour, &rule.hours),
            of(&period.minute, &rule.minutes),
            of(&period.second, &rule.seconds),
        ]
    }

    /// The number of occurrences in the current period, disregarding BYSETPOS.
    fn length(&self) -> usize {
        let [hours, minutes, seconds] = self.times();
        self.period.days.len() * hours.len() * minutes.len() * seconds.len()
    }

    /// Returns the next occurrence of the current period.
    fn next_in_period(&mut self) -> Option<Moment> {
        let index = match &self.period.selection {
            Some(selection) => *selection.get(self.period.cursor)?,
            None => self.period.cursor,
        };
        let [hours, minutes, seconds] = self.times();
        let (index, second) = (index / seconds.len(), seconds[index % seconds.len()]);
        let (index, minute) = (index / minutes.len(), minutes[index % minutes.len()]);
        let (index, hour) = (index / hours.len(), hours[index % hours.len()]);
        let day = *self.period.days.get(index)?;
        self.period.cursor += 1;
        Some(Moment(day, hour, minute, second))
    }

    fn next_moment(&mut self) -> Option<Moment> {
        if self.includes_start && self.last.is_none() {
            return Some(self.start);
        }
        loop {
            let Some(moment) = self.next_in_period() else {
                self.advance()?;
                continue;
            };
            // Moments can only be repeated if dates which do not exist are replaced.
            if moment >= self.start && self.last.is_none_or(|last| moment > last) {
                return Some(moment);
            }
        }
    }
}

impl Iterator for Expansion {
    type Item = Moment;

    fn next(&mut self) -> Option<Moment> {
        if self.remaining == Some(0) {
            return None;
        }
        let moment = self.next_moment()?;
        if self.until.is_some_and(|until| moment > until) {
            self.remaining = Some(0);
            return None;
        }
        self.remaining = self.remaining.map(|remaining| remaining - 1);
        self.last = Some(moment);
        Some(moment)
    }
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a } else { gcd(b, a % b) }
}
