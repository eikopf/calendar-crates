//! The wire format of recurrence rules (RFC 5545 §3.3.10).

use std::collections::BTreeSet;
use std::fmt::Write;
use std::num::NonZero;

use calendar_types::rrule::{
    ByMonthDayRule, ByPeriodDayRules, CoreByRules, Freq, FreqByRules, HourSet, Interval, MinuteSet,
    MonthDaySet, MonthDaySetIndex, MonthNum, MonthSet, RRule, RScale, SecondSet, Skip, Termination,
    WeekNoSet, WeekNoSetIndex, WeekdayNum, YearDayNum, YearlyByRules,
    weekday_num_set::WeekdayNumSet,
};
use winnow::{Parser, error::ParserError, stream::Stream};

use super::{
    DateTimeOrDate, Day, Hour, IsoWeek, Minute, Name, Second, Sign, Weekday,
    wire::{PResult, WireError, WireValue, eat, push, sign, token, uint, write_list},
};
use crate::fold::Folded;

/// The parts of a rule, in the order that they are written.
#[derive(Default)]
struct Parts {
    freq: Option<Freq>,
    interval: Option<Interval>,
    termination: Option<Termination>,
    by_month: Option<MonthSet>,
    by_week_no: Option<WeekNoSet>,
    by_year_day: Option<BTreeSet<YearDayNum>>,
    by_month_day: Option<MonthDaySet>,
    by_day: Option<WeekdayNumSet>,
    by_hour: Option<HourSet>,
    by_minute: Option<MinuteSet>,
    by_second: Option<SecondSet>,
    by_set_pos: Option<BTreeSet<YearDayNum>>,
    week_start: Option<Weekday>,
    calendar: Option<Box<Name>>,
    skip: Option<Skip>,
}

/// Parses a comma-separated list of small unsigned numbers into a set.
fn set<T, S: Default>(
    input: &mut Folded<'_>,
    from_number: impl Fn(u8) -> Option<T>,
    insert: impl Fn(&mut S, T),
) -> PResult<S> {
    signed_set(
        input,
        |sign, n| from_number(n).filter(|_| sign == Sign::Pos),
        insert,
    )
}

fn signed_set<N: TryFrom<u64>, T, S: Default>(
    input: &mut Folded<'_>,
    from_number: impl Fn(Sign, N) -> Option<T>,
    insert: impl Fn(&mut S, T),
) -> PResult<S> {
    let mut set = S::default();
    loop {
        let sign = sign(input);
        let item = from_number(sign, uint(input)?).ok_or(WireError::IMPOSSIBLE)?;
        insert(&mut set, item);
        if !eat(input, b',') {
            return Ok(set);
        }
    }
}

fn year_days(input: &mut Folded<'_>) -> PResult<BTreeSet<YearDayNum>> {
    signed_set(input, YearDayNum::from_signed_index, |set, day| {
        BTreeSet::insert(set, day);
    })
}

const WEEKDAYS: [(Weekday, &str); 7] = [
    (Weekday::Monday, "MO"),
    (Weekday::Tuesday, "TU"),
    (Weekday::Wednesday, "WE"),
    (Weekday::Thursday, "TH"),
    (Weekday::Friday, "FR"),
    (Weekday::Saturday, "SA"),
    (Weekday::Sunday, "SU"),
];

const FREQUENCIES: [(Freq, &str); 7] = [
    (Freq::Secondly, "SECONDLY"),
    (Freq::Minutely, "MINUTELY"),
    (Freq::Hourly, "HOURLY"),
    (Freq::Daily, "DAILY"),
    (Freq::Weekly, "WEEKLY"),
    (Freq::Monthly, "MONTHLY"),
    (Freq::Yearly, "YEARLY"),
];

/// Parses one of the names in a table.
fn named<T: Copy>(input: &mut Folded<'_>, table: &[(T, &str)]) -> PResult<T> {
    let start = *input;
    let token = token(input)?;
    table
        .iter()
        .find(|(_, name)| token.eq_ignore_ascii_case(name))
        .map(|&(value, _)| value)
        .ok_or_else(|| WireError::from_input(&start))
}

fn name_of<T: PartialEq>(value: T, table: &[(T, &'static str)]) -> &'static str {
    let entry = table.iter().find(|(v, _)| *v == value);
    entry.expect("the table is exhaustive").1
}

const SKIPS: [(Skip, &str); 3] = [
    (Skip::Omit, "OMIT"),
    (Skip::Backward, "BACKWARD"),
    (Skip::Forward, "FORWARD"),
];

fn month_num(input: &mut Folded<'_>) -> PResult<MonthNum> {
    let number = uint(input)?;
    let month = match input.peek_token() {
        Some(b'L' | b'l') => {
            input.next_token();
            MonthNum::leap(number)
        }
        _ => MonthNum::regular(number),
    };
    month.ok_or(WireError::IMPOSSIBLE)
}

fn weekday_num(input: &mut Folded<'_>) -> PResult<WeekdayNum> {
    let ordinal = match input.peek_token() {
        Some(b'+' | b'-' | b'0'..=b'9') => {
            let sign = sign(input);
            let week = IsoWeek::from_index(uint(input)?).ok_or(WireError::IMPOSSIBLE)?;
            Some((sign, week))
        }
        _ => None,
    };
    let weekday = named(input, &WEEKDAYS)?;
    Ok(WeekdayNum { ordinal, weekday })
}

impl Parts {
    fn parse_part(&mut self, input: &mut Folded<'_>) -> PResult<()> {
        /// Fills a slot, each of which may only be filled once.
        fn fill<T>(slot: &mut Option<T>, value: T) -> PResult<()> {
            match slot.replace(value) {
                None => Ok(()),
                Some(_) => Err(WireError::IMPOSSIBLE),
            }
        }

        let start = *input;
        let mut name = token(input)?;
        name.to_mut().make_ascii_uppercase();
        '='.parse_next(input)?;

        match &*name {
            "FREQ" => fill(&mut self.freq, named(input, &FREQUENCIES)?),
            "INTERVAL" => {
                let interval = NonZero::new(uint(input)?).ok_or(WireError::IMPOSSIBLE)?;
                fill(&mut self.interval, Interval::new(interval))
            }
            // Sharing a slot makes COUNT and UNTIL mutually exclusive.
            "COUNT" => fill(&mut self.termination, Termination::Count(uint(input)?)),
            "UNTIL" => {
                let until = DateTimeOrDate::parse(input)?;
                fill(&mut self.termination, Termination::Until(until))
            }
            "BYSECOND" => {
                let seconds = set(input, |n| Second::new(n).ok(), SecondSet::set)?;
                fill(&mut self.by_second, seconds)
            }
            "BYMINUTE" => {
                let minutes = set(input, |n| Minute::new(n).ok(), MinuteSet::set)?;
                fill(&mut self.by_minute, minutes)
            }
            "BYHOUR" => {
                let hours = set(input, |n| Hour::new(n).ok(), HourSet::set)?;
                fill(&mut self.by_hour, hours)
            }
            "BYDAY" => {
                let mut days = WeekdayNumSet::default();
                loop {
                    days.insert(weekday_num(input)?);
                    if !eat(input, b',') {
                        break;
                    }
                }
                fill(&mut self.by_day, days)
            }
            "BYMONTHDAY" => {
                let from_number = |sign, n| {
                    Day::new(n)
                        .ok()
                        .map(|day| MonthDaySetIndex::from_signed_month_day(sign, day))
                };
                let days = signed_set(input, from_number, MonthDaySet::set)?;
                fill(&mut self.by_month_day, days)
            }
            "BYYEARDAY" => fill(&mut self.by_year_day, year_days(input)?),
            "BYWEEKNO" => {
                let from_number = |sign, n| {
                    IsoWeek::from_index(n).map(|week| WeekNoSetIndex::from_signed_week(sign, week))
                };
                let weeks = signed_set(input, from_number, WeekNoSet::set)?;
                fill(&mut self.by_week_no, weeks)
            }
            "BYMONTH" => {
                let mut months = MonthSet::default();
                loop {
                    months.set(month_num(input)?);
                    if !eat(input, b',') {
                        break;
                    }
                }
                fill(&mut self.by_month, months)
            }
            "RSCALE" => {
                let calendar = token(input)?;
                let calendar = Name::new(&calendar).expect("the token is a name");
                fill(&mut self.calendar, calendar.into())
            }
            "SKIP" => fill(&mut self.skip, named(input, &SKIPS)?),
            "BYSETPOS" => fill(&mut self.by_set_pos, year_days(input)?),
            "WKST" => fill(&mut self.week_start, named(input, &WEEKDAYS)?),
            _ => Err(WireError::from_input(&start)),
        }
    }

    /// Assembles a rule, provided that it has a frequency which permits its BYxxx parts, and that its
    /// months exist in its calendar system.
    fn finish(self) -> Option<RRule> {
        // SKIP is not permitted without RSCALE, but can then only refer to the Gregorian calendar.
        let gregorian = || Name::new("GREGORIAN").expect("this is a name").into();
        let calendar = self.calendar.or_else(|| self.skip.map(|_| gregorian()));
        let rscale = calendar.map(|calendar| RScale {
            calendar,
            skip: self.skip.unwrap_or_default(),
        });
        let is_gregorian = rscale.as_ref().is_none_or(RScale::is_gregorian);
        let mut months = self.by_month.iter().flat_map(MonthSet::iter);
        if is_gregorian && months.any(|month| month.to_gregorian().is_none()) {
            return None;
        }

        let (by_month_day, by_year_day) = (self.by_month_day, self.by_year_day);
        let freq = match (self.freq?, by_month_day, by_year_day, self.by_week_no) {
            (Freq::Secondly, by_month_day, by_year_day, None) => {
                FreqByRules::Secondly(ByPeriodDayRules {
                    by_month_day,
                    by_year_day,
                })
            }
            (Freq::Minutely, by_month_day, by_year_day, None) => {
                FreqByRules::Minutely(ByPeriodDayRules {
                    by_month_day,
                    by_year_day,
                })
            }
            (Freq::Hourly, by_month_day, by_year_day, None) => {
                FreqByRules::Hourly(ByPeriodDayRules {
                    by_month_day,
                    by_year_day,
                })
            }
            (Freq::Daily, by_month_day, None, None) => {
                FreqByRules::Daily(ByMonthDayRule { by_month_day })
            }
            (Freq::Weekly, None, None, None) => FreqByRules::Weekly,
            (Freq::Monthly, by_month_day, None, None) => {
                FreqByRules::Monthly(ByMonthDayRule { by_month_day })
            }
            (Freq::Yearly, by_month_day, by_year_day, by_week_no) => {
                FreqByRules::Yearly(YearlyByRules {
                    by_month_day,
                    by_year_day,
                    by_week_no,
                })
            }
            _ => return None,
        };

        Some(RRule {
            freq,
            core_by_rules: CoreByRules {
                by_second: self.by_second,
                by_minute: self.by_minute,
                by_hour: self.by_hour,
                by_month: self.by_month,
                by_day: self.by_day,
                by_set_pos: self.by_set_pos,
            },
            interval: self.interval,
            termination: self.termination,
            week_start: self.week_start,
            rscale,
        })
    }
}

impl WireValue for RRule {
    const VALUE_TYPE: &'static str = "RECUR";

    fn is_strict(text: &str) -> bool {
        let mut names = text
            .split(';')
            .map(|part| part.split('=').next().unwrap_or(part));
        let has = |expected: &str| {
            let mut names = names.clone();
            names.any(|name| name.eq_ignore_ascii_case(expected))
        };
        let has_skip_alone = has("SKIP") && !has("RSCALE");
        // FREQ must come first for the sake of older software, but every example of RSCALE has it
        // come before FREQ.
        let starts_correctly = names.next().is_some_and(|name| {
            name.eq_ignore_ascii_case("FREQ") || name.eq_ignore_ascii_case("RSCALE")
        });
        starts_correctly && !has_skip_alone && !text.ends_with(';')
    }

    fn parse(input: &mut Folded<'_>) -> PResult<Self> {
        let mut parts = Parts::default();
        loop {
            parts.parse_part(input)?;
            // A trailing semicolon is common, and harmless.
            if !eat(input, b';') || input.is_empty() {
                break;
            }
        }
        parts.finish().ok_or(WireError::IMPOSSIBLE)
    }

    fn write(&self, out: &mut String) {
        let freq = Freq::from(&self.freq);
        push!(out, "FREQ={}", name_of(freq, &FREQUENCIES));
        if let Some(rscale) = &self.rscale {
            push!(out, ";RSCALE={}", rscale.calendar.as_str());
            if rscale.skip != Skip::default() {
                push!(out, ";SKIP={}", rscale.skip);
            }
        }
        if let Some(interval) = self.interval {
            push!(out, ";INTERVAL={}", interval.get());
        }
        match &self.termination {
            Some(Termination::Count(count)) => push!(out, ";COUNT={count}"),
            Some(Termination::Until(until)) => {
                out.push_str(";UNTIL=");
                until.write(out);
            }
            None => {}
        }

        let (by_month_day, by_year_day, by_week_no) = match &self.freq {
            FreqByRules::Secondly(by) | FreqByRules::Minutely(by) | FreqByRules::Hourly(by) => {
                (&by.by_month_day, &by.by_year_day, &None)
            }
            FreqByRules::Daily(by) | FreqByRules::Monthly(by) => (&by.by_month_day, &None, &None),
            FreqByRules::Weekly => (&None, &None, &None),
            FreqByRules::Yearly(by) => (&by.by_month_day, &by.by_year_day, &by.by_week_no),
        };
        let core = &self.core_by_rules;

        if let Some(set) = &core.by_month {
            write_part(out, "BYMONTH", set.iter());
        }
        if let Some(set) = by_week_no {
            let weeks = signed(53).filter(|&(sign, n)| {
                IsoWeek::from_index(n)
                    .is_some_and(|week| set.get(WeekNoSetIndex::from_signed_week(sign, week)))
            });
            write_part(out, "BYWEEKNO", weeks.map(to_number));
        }
        if let Some(set) = by_year_day {
            write_part(out, "BYYEARDAY", set.iter().map(|day| day.get()));
        }
        if let Some(set) = by_month_day {
            let days = signed(31).filter(|&(sign, n)| {
                Day::new(n)
                    .is_ok_and(|day| set.get(MonthDaySetIndex::from_signed_month_day(sign, day)))
            });
            write_part(out, "BYMONTHDAY", days.map(to_number));
        }
        if let Some(set) = &core.by_day {
            let days = set.iter().map(|day| {
                let ordinal = day
                    .ordinal
                    .map(|(sign, week)| to_number((sign, week as u8)));
                let ordinal = ordinal.map_or(String::new(), |n| n.to_string());
                ordinal + name_of(day.weekday, &WEEKDAYS)
            });
            write_part(out, "BYDAY", days);
        }
        if let Some(set) = &core.by_hour {
            let hours = Hour::iter().filter(|&hour| set.get(hour));
            write_part(out, "BYHOUR", hours.map(|hour| hour as u8));
        }
        if let Some(set) = &core.by_minute {
            let minutes = Minute::iter().filter(|&minute| set.get(minute));
            write_part(out, "BYMINUTE", minutes.map(|minute| minute as u8));
        }
        if let Some(set) = &core.by_second {
            let seconds = Second::iter().filter(|&second| set.get(second));
            write_part(out, "BYSECOND", seconds.map(|second| second as u8));
        }
        if let Some(set) = &core.by_set_pos {
            write_part(out, "BYSETPOS", set.iter().map(|pos| pos.get()));
        }
        if let Some(day) = self.week_start {
            push!(out, ";WKST={}", name_of(day, &WEEKDAYS));
        }
    }
}

/// Iterates over 1, 2, ..., `max`, and then -1, -2, ..., -`max`.
fn signed(max: u8) -> impl Iterator<Item = (Sign, u8)> {
    [Sign::Pos, Sign::Neg]
        .into_iter()
        .flat_map(move |sign| (1..=max).map(move |n| (sign, n)))
}

fn to_number((sign, n): (Sign, u8)) -> i16 {
    sign as i16 * i16::from(n)
}

fn write_part<T: std::fmt::Display>(out: &mut String, name: &str, items: impl Iterator<Item = T>) {
    push!(out, ";{name}=");
    write_list(out, items, |item, out| push!(out, "{item}"));
}

#[cfg(test)]
mod tests {
    use proptest::{collection::vec, option, prelude::*, sample::select};

    use super::*;
    use crate::{
        error::ReadErrorKind,
        value::{Month, parse_all},
    };

    fn parse(source: &str) -> Result<RRule, ReadErrorKind> {
        parse_all(Folded(source.as_bytes()), RRule::parse)
    }

    fn write(rule: &RRule) -> String {
        let mut out = String::new();
        rule.write(&mut out);
        out
    }

    #[test]
    fn parts_are_interpreted() {
        // From RFC 5545, page 45.
        let rule = parse("FREQ=YEARLY;INTERVAL=2;BYMONTH=1;BYDAY=SU,-1MO;BYHOUR=8,9;BYMINUTE=30");
        let rule = rule.unwrap();
        assert_eq!(rule.freq, FreqByRules::Yearly(YearlyByRules::default()));
        assert_eq!(rule.interval.unwrap().get().get(), 2);
        assert_eq!(rule.termination, None);
        assert_eq!(rule.week_start, None);
        assert_eq!(rule.rscale, None);

        let by = rule.core_by_rules;
        let months: Vec<_> = by.by_month.unwrap().iter().collect();
        assert_eq!(months, [MonthNum::from(Month::Jan)]);
        let hours: Vec<_> = Hour::iter()
            .filter(|&h| by.by_hour.unwrap().get(h))
            .collect();
        assert_eq!(hours.iter().map(|&h| h as u8).collect::<Vec<_>>(), [8, 9]);
        let days = by.by_day.unwrap();
        assert_eq!(days.len(), 2);
        let sunday = WeekdayNum {
            ordinal: None,
            weekday: Weekday::Sunday,
        };
        let last_monday = WeekdayNum {
            ordinal: Some((Sign::Neg, IsoWeek::from_index(1).unwrap())),
            weekday: Weekday::Monday,
        };
        assert!(days.contains(sunday) && days.contains(last_monday));
        assert_eq!((by.by_second, by.by_set_pos), (None, None));
    }

    #[test]
    fn written_rules_are_equivalent() {
        for (source, expected) in [
            ("FREQ=DAILY", "FREQ=DAILY"),
            ("wkst=su;freq=weekly;", "FREQ=WEEKLY;WKST=SU"),
            ("COUNT=010;FREQ=DAILY", "FREQ=DAILY;COUNT=10"),
            ("FREQ=DAILY;UNTIL=20200101", "FREQ=DAILY;UNTIL=20200101"),
            // From RFC 7529, sections 4.3.2 and 4.3.3.
            (
                "RSCALE=ETHIOPIC;FREQ=MONTHLY;BYMONTH=13",
                "FREQ=MONTHLY;RSCALE=ETHIOPIC;BYMONTH=13",
            ),
            (
                "RSCALE=HEBREW;FREQ=YEARLY;BYMONTH=6,5l,5;BYMONTHDAY=8;SKIP=FORWARD",
                "FREQ=YEARLY;RSCALE=HEBREW;SKIP=FORWARD;BYMONTH=5,5L,6;BYMONTHDAY=8",
            ),
            (
                "RSCALE=x-mine;FREQ=DAILY;SKIP=OMIT",
                "FREQ=DAILY;RSCALE=x-mine",
            ),
            // Not permitted, but unambiguous.
            (
                "FREQ=YEARLY;SKIP=FORWARD",
                "FREQ=YEARLY;RSCALE=GREGORIAN;SKIP=FORWARD",
            ),
            (
                "FREQ=MONTHLY;BYMONTHDAY=-1,+15,2",
                "FREQ=MONTHLY;BYMONTHDAY=2,15,-1",
            ),
            ("FREQ=YEARLY;BYWEEKNO=-1,20", "FREQ=YEARLY;BYWEEKNO=20,-1"),
            (
                "FREQ=YEARLY;BYYEARDAY=366,-366",
                "FREQ=YEARLY;BYYEARDAY=-366,366",
            ),
        ] {
            assert_eq!(write(&parse(source).unwrap()), expected);
        }
    }

    #[test]
    fn invalid_rules_are_rejected() {
        for source in [
            // Missing or contradictory parts.
            "COUNT=1",
            "FREQ=DAILY;FREQ=DAILY",
            "FREQ=DAILY;COUNT=1;UNTIL=20200101",
            "FREQ=DAILY;INTERVAL=0",
            // Parts which are not permitted by the frequency.
            "FREQ=WEEKLY;BYMONTHDAY=1",
            "FREQ=MONTHLY;BYYEARDAY=1",
            "FREQ=DAILY;BYWEEKNO=1",
            // Values out of range.
            "FREQ=DAILY;BYHOUR=24",
            "FREQ=DAILY;BYMINUTE=-1",
            "FREQ=DAILY;BYSECOND=61",
            "FREQ=DAILY;BYMONTH=13",
            "FREQ=DAILY;BYMONTH=5L",
            "FREQ=DAILY;RSCALE=gregorian;BYMONTH=5L",
            "FREQ=DAILY;RSCALE=CHINESE;BYMONTH=14",
            "FREQ=DAILY;RSCALE=CHINESE;RSCALE=CHINESE",
            "FREQ=MONTHLY;BYMONTHDAY=0",
            "FREQ=MONTHLY;BYDAY=54MO",
            "FREQ=MONTHLY;BYSETPOS=367",
        ] {
            assert_eq!(parse(source), Err(ReadErrorKind::Impossible), "{source}");
        }
        for (source, offset) in [
            ("", 0),
            ("FREQ=OFTEN", 5),
            ("FREQ=DAILY;COUNT=", 17),
            ("FREQ=DAILY;COUNT=x", 17),
            ("FREQ=DAILY;X-FOO=1", 11),
            ("FREQ=DAILY;;", 11),
            ("FREQ=DAILY;RSCALE=", 18),
            ("FREQ=DAILY;RSCALE=CHINESE;SKIP=x", 31),
            ("FREQ=DAILY;BYDAY=MO,", 20),
        ] {
            assert_eq!(
                parse(source),
                Err(ReadErrorKind::Syntax { offset }),
                "{source}"
            );
        }
    }

    fn numbers(range: std::ops::RangeInclusive<i16>) -> impl Strategy<Value = Option<String>> {
        option::of(
            vec(range.prop_filter("zero", |&n| n != 0), 1..5).prop_map(|numbers| {
                numbers
                    .iter()
                    .map(i16::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            }),
        )
    }

    proptest! {
        /// Yearly rules permit every part.
        #[test]
        fn rules_round_trip(
            interval in option::of(1..=u64::MAX),
            count in option::of(any::<u64>()),
            month in numbers(1..=12),
            week_no in numbers(-53..=53),
            year_day in numbers(-366..=366),
            month_day in numbers(-31..=31),
            day in option::of(vec((option::of(numbers(-53..=53)), select(&WEEKDAYS[..])), 1..5)),
            hour in numbers(1..=23),
            second in numbers(1..=60),
            set_pos in numbers(-366..=366),
        ) {
            let mut source = "FREQ=YEARLY".to_owned();
            let mut part = |name, value: Option<String>| {
                if let Some(value) = value {
                    source += &format!(";{name}={value}");
                }
            };
            part("INTERVAL", interval.map(|n| n.to_string()));
            part("COUNT", count.map(|n| n.to_string()));
            part("BYMONTH", month);
            part("BYWEEKNO", week_no);
            part("BYYEARDAY", year_day);
            part("BYMONTHDAY", month_day);
            part("BYDAY", day.map(|days| {
                let days = days.iter().map(|(ordinal, (_, name))| {
                    let ordinal = ordinal.iter().flatten().next();
                    let first = ordinal.and_then(|list| list.split(',').next());
                    format!("{}{name}", first.unwrap_or_default())
                });
                days.collect::<Vec<_>>().join(",")
            }));
            part("BYHOUR", hour);
            part("BYSECOND", second);
            part("BYSETPOS", set_pos);

            let rule = parse(&source).unwrap();
            prop_assert_eq!(parse(&write(&rule)), Ok(rule));
        }
    }
}
