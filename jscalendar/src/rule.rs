//! The representation of recurrence rules (§3.3.3).

use std::{collections::BTreeSet, num::NonZero};

use calendar_types::{
    primitive::Sign,
    rrule::{
        ByMonthDayRule, ByPeriodDayRules, ByRuleName, CoreByRules, Freq, FreqByRules, HourSet,
        Interval, MinuteSet, MonthDaySet, MonthDaySetIndex, MonthNum, MonthSet, RRule, RScale,
        SecondSet, Skip, Termination, WeekNoSet, WeekNoSetIndex, WeekdayNum, YearDayNum,
        YearlyByRules, weekday_num_set::WeekdayNumSet,
    },
    string::Name,
    time::{
        DateTime, DateTimeOrDate, Day, Hour, IsoWeek, Local, Minute, Second, TimeFormat, Weekday,
    },
};
use serde_json::{Map, Value, json};

use crate::{
    codec::{Codec, Text, read_array, read_int, read_map, read_str, read_unsigned},
    error::{ReadError, ReadErrorKind},
    value::Version,
};

const FREQUENCIES: [(&str, Freq); 7] = [
    ("secondly", Freq::Secondly),
    ("minutely", Freq::Minutely),
    ("hourly", Freq::Hourly),
    ("daily", Freq::Daily),
    ("weekly", Freq::Weekly),
    ("monthly", Freq::Monthly),
    ("yearly", Freq::Yearly),
];

const WEEKDAYS: [(&str, Weekday); 7] = [
    ("mo", Weekday::Monday),
    ("tu", Weekday::Tuesday),
    ("we", Weekday::Wednesday),
    ("th", Weekday::Thursday),
    ("fr", Weekday::Friday),
    ("sa", Weekday::Saturday),
    ("su", Weekday::Sunday),
];

const PARTS: [(&str, ByRuleName); 9] = [
    ("bySecond", ByRuleName::BySecond),
    ("byMinute", ByRuleName::ByMinute),
    ("byHour", ByRuleName::ByHour),
    ("byDay", ByRuleName::ByDay),
    ("byMonthDay", ByRuleName::ByMonthDay),
    ("byYearDay", ByRuleName::ByYearDay),
    ("byWeekNo", ByRuleName::ByWeekNo),
    ("byMonth", ByRuleName::ByMonth),
    ("bySetPosition", ByRuleName::BySetPos),
];

/// Reads a property, if it is present.
fn read_part<'t, T>(
    map: &'t Map<String, Value>,
    name: &str,
    read: impl FnOnce(&'t Value) -> Result<T, ReadError>,
) -> Result<Option<T>, ReadError> {
    let value = map.get(name).filter(|value| !value.is_null());
    value
        .map(read)
        .transpose()
        .map_err(|error| error.within(name))
}

/// Reads an array, which must not be empty, into a set.
fn read_set<S: Default>(
    map: &Map<String, Value>,
    name: &str,
    mut insert: impl FnMut(&mut S, &Value) -> Result<(), ReadError>,
) -> Result<Option<S>, ReadError> {
    read_part(map, name, |value| {
        let items = read_array(value)?;
        if items.is_empty() {
            return Err(ReadError::invalid("at least one item"));
        }
        let mut set = S::default();
        for (i, item) in items.iter().enumerate() {
            insert(&mut set, item).map_err(|error| error.within(&i.to_string()))?;
        }
        Ok(set)
    })
}

fn read_weekday(value: &Value) -> Result<Weekday, ReadError> {
    let text = read_str(value)?;
    let mut weekdays = WEEKDAYS.iter();
    let weekday = weekdays.find(|(name, _)| name.eq_ignore_ascii_case(text));
    let weekday = weekday.map(|&(_, weekday)| weekday);
    weekday.ok_or_else(|| ReadError::invalid("a day of the week such as \"mo\""))
}

/// Reads an integer other than 0 as its sign and absolute value.
fn read_signed<T>(
    value: &Value,
    expected: &'static str,
    convert: impl FnOnce(u16) -> Option<T>,
) -> Result<(Sign, T), ReadError> {
    let int = read_int(value)?;
    let sign = if int < 0 { Sign::Neg } else { Sign::Pos };
    let number = u16::try_from(int.unsigned_abs()).ok().filter(|&n| n != 0);
    let number = number.and_then(convert);
    let number = number.ok_or_else(|| ReadError::invalid(expected))?;
    Ok((sign, number))
}

fn read_unsigned_as<T>(
    value: &Value,
    expected: &'static str,
    convert: impl FnOnce(u8) -> Option<T>,
) -> Result<T, ReadError> {
    let number = u8::try_from(read_unsigned(value)?).ok().and_then(convert);
    number.ok_or_else(|| ReadError::invalid(expected))
}

fn read_year_days(
    map: &Map<String, Value>,
    name: &str,
) -> Result<Option<BTreeSet<YearDayNum>>, ReadError> {
    const EXPECTED: &str = "an integer from 1 to 366 or from -366 to -1";

    read_set(map, name, |set: &mut BTreeSet<_>, value| {
        let (sign, day) = read_signed(value, EXPECTED, Some)?;
        let day = YearDayNum::from_signed_index(sign, day);
        set.insert(day.ok_or_else(|| ReadError::invalid(EXPECTED))?);
        Ok(())
    })
}

fn read_by_day(value: &Value) -> Result<WeekdayNum, ReadError> {
    let map = read_map(value)?;
    let day = read_part(map, "day", read_weekday)?.ok_or_else(|| ReadError::missing("day"))?;
    let ordinal = read_part(map, "nthOfPeriod", |value| {
        read_signed(value, "an integer from 1 to 53 or from -53 to -1", |week| {
            IsoWeek::from_index(week.try_into().ok()?)
        })
    })?;
    Ok(WeekdayNum {
        ordinal,
        weekday: day,
    })
}

fn read_month(value: &Value) -> Result<MonthNum, ReadError> {
    let text = read_str(value)?;
    let (number, is_leap) = match text.strip_suffix('L') {
        Some(number) => (number, true),
        None => (text, false),
    };
    let number = number
        .parse()
        .ok()
        .filter(|_| !number.starts_with(['+', '0']));
    let month = number.and_then(|number| match is_leap {
        true => MonthNum::leap(number),
        false => MonthNum::regular(number),
    });
    month.ok_or_else(|| ReadError::invalid("a month such as \"1\" or \"5L\""))
}

pub(crate) fn read(value: &Value) -> Result<RRule, ReadError> {
    let map = read_map(value)?;
    if let Some(kind) = read_part(map, "@type", read_str)?
        && kind != "RecurrenceRule"
    {
        return Err(ReadError::new(ReadErrorKind::WrongObject {
            expected: "RecurrenceRule",
            actual: kind.to_owned(),
        }));
    }

    let freq = read_part(map, "frequency", |value| {
        let text = read_str(value)?;
        let freq = FREQUENCIES
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(text));
        let freq = freq.map(|&(_, freq)| freq);
        freq.ok_or_else(|| ReadError::invalid("a frequency such as \"daily\""))
    })?;
    let freq = freq.ok_or_else(|| ReadError::missing("frequency"))?;
    for (name, part) in PARTS {
        if map.contains_key(name) && part.behavior_with(freq).is_none() {
            return Err(ReadError::new(ReadErrorKind::Inapplicable).within(name));
        }
    }

    let by_month_day = read_set(map, "byMonthDay", |set: &mut MonthDaySet, value| {
        let (sign, day) = read_signed(value, "an integer from 1 to 31 or from -31 to -1", |day| {
            Day::new(day.try_into().ok()?).ok()
        })?;
        set.set(MonthDaySetIndex::from_signed_month_day(sign, day));
        Ok(())
    })?;
    let by_year_day = read_year_days(map, "byYearDay")?;
    let by_week_no = read_set(map, "byWeekNo", |set: &mut WeekNoSet, value| {
        let (sign, week) =
            read_signed(value, "an integer from 1 to 53 or from -53 to -1", |week| {
                IsoWeek::from_index(week.try_into().ok()?)
            })?;
        set.set(WeekNoSetIndex::from_signed_week(sign, week));
        Ok(())
    })?;
    // Parts which do not apply to the frequency have been ruled out above.
    let by_day = ByPeriodDayRules {
        by_month_day,
        by_year_day,
    };
    let freq = match freq {
        Freq::Secondly => FreqByRules::Secondly(by_day),
        Freq::Minutely => FreqByRules::Minutely(by_day),
        Freq::Hourly => FreqByRules::Hourly(by_day),
        Freq::Daily => FreqByRules::Daily(ByMonthDayRule { by_month_day }),
        Freq::Weekly => FreqByRules::Weekly,
        Freq::Monthly => FreqByRules::Monthly(ByMonthDayRule { by_month_day }),
        Freq::Yearly => FreqByRules::Yearly(YearlyByRules {
            by_month_day: by_day.by_month_day,
            by_year_day: by_day.by_year_day,
            by_week_no,
        }),
    };

    let core_by_rules = CoreByRules {
        by_second: read_set(map, "bySecond", |set: &mut SecondSet, value| {
            let second = |n| Second::new(n).ok();
            set.set(read_unsigned_as(value, "an integer from 0 to 60", second)?);
            Ok(())
        })?,
        by_minute: read_set(map, "byMinute", |set: &mut MinuteSet, value| {
            let minute = |n| Minute::new(n).ok();
            set.set(read_unsigned_as(value, "an integer from 0 to 59", minute)?);
            Ok(())
        })?,
        by_hour: read_set(map, "byHour", |set: &mut HourSet, value| {
            let hour = |n| Hour::new(n).ok();
            set.set(read_unsigned_as(value, "an integer from 0 to 23", hour)?);
            Ok(())
        })?,
        by_month: read_set(map, "byMonth", |set: &mut MonthSet, value| {
            set.set(read_month(value)?);
            Ok(())
        })?,
        by_day: read_set(map, "byDay", |set: &mut WeekdayNumSet, value| {
            set.insert(read_by_day(value)?);
            Ok(())
        })?,
        by_set_pos: read_year_days(map, "bySetPosition")?,
    };

    let interval = read_part(map, "interval", |value| {
        let interval = NonZero::new(read_unsigned(value)?);
        interval.ok_or_else(|| ReadError::invalid("a positive integer"))
    })?;
    let count = read_part(map, "count", read_unsigned)?;
    let until = read_part(map, "until", Text::<DateTime<Local>>::read)?;
    let termination = match (count, until) {
        (Some(_), Some(_)) => {
            let error = ReadError::invalid("either count or until, but not both");
            return Err(error.within("until"));
        }
        (Some(count), None) => Some(Termination::Count(count)),
        (None, Some(until)) => Some(Termination::Until(DateTimeOrDate::DateTime(DateTime {
            date: until.date,
            time: until.time,
            marker: TimeFormat::Local,
        }))),
        (None, None) => None,
    };

    let calendar = read_part(map, "rscale", |value| {
        let name = Name::new(read_str(value)?);
        name.map_err(|_| ReadError::invalid("the name of a calendar system"))
    })?;
    let skip = read_part(map, "skip", |value| {
        let skip: Result<Skip, _> = read_str(value)?.parse();
        skip.map_err(|_| ReadError::invalid("\"omit\", \"backward\", or \"forward\""))
    })?;
    // The calendar system is Gregorian by default, so it is only omitted if there is neither.
    let rscale = (calendar.is_some() || skip.is_some()).then(|| RScale {
        calendar: calendar
            .unwrap_or_else(|| Name::new("gregorian").expect("this is a name"))
            .into(),
        skip: skip.unwrap_or_default(),
    });

    Ok(RRule {
        freq,
        core_by_rules,
        interval: interval.map(Interval::new),
        termination,
        week_start: read_part(map, "firstDayOfWeek", read_weekday)?,
        rscale,
    })
}

/// Writes a rule. The end of a rule in JSCalendar is always a local time, so any marker is dropped,
/// and a date is taken to include the entire day.
pub(crate) fn write(rule: &RRule) -> Value {
    let mut map = Map::new();
    let mut insert = |name: &str, value: Value| {
        map.insert(name.to_owned(), value);
    };
    insert("@type", "RecurrenceRule".into());

    if let Some(RScale { calendar, skip }) = &rule.rscale {
        insert("rscale", calendar.as_str().to_ascii_lowercase().into());
        if *skip != Skip::default() {
            insert("skip", skip.to_string().to_ascii_lowercase().into());
        }
    }

    let freq = Freq::from(&rule.freq);
    if let Some((name, _)) = FREQUENCIES.iter().find(|&&(_, other)| other == freq) {
        insert("frequency", (*name).into());
    }
    let (by_month_day, by_year_day, by_week_no) = match &rule.freq {
        FreqByRules::Secondly(rules)
        | FreqByRules::Minutely(rules)
        | FreqByRules::Hourly(rules) => (rules.by_month_day, rules.by_year_day.as_ref(), None),
        FreqByRules::Daily(rules) | FreqByRules::Monthly(rules) => (rules.by_month_day, None, None),
        FreqByRules::Weekly => (None, None, None),
        FreqByRules::Yearly(rules) => (
            rules.by_month_day,
            rules.by_year_day.as_ref(),
            rules.by_week_no,
        ),
    };

    if let Some(interval) = rule.interval {
        insert("interval", interval.get().get().into());
    }
    match &rule.termination {
        Some(Termination::Count(count)) => insert("count", (*count).into()),
        Some(Termination::Until(DateTimeOrDate::DateTime(until))) => {
            let until = DateTime {
                date: until.date,
                time: until.time,
                marker: Local,
            };
            insert("until", until.to_string().into());
        }
        Some(Termination::Until(DateTimeOrDate::Date(until))) => {
            insert("until", format!("{until}T23:59:59").into());
        }
        None => {}
    }
    let weekday_name = |weekday: Weekday| {
        let mut weekdays = WEEKDAYS.iter();
        weekdays
            .find(|&&(_, other)| other == weekday)
            .map(|(name, _)| *name)
    };
    if let Some(day) = rule.week_start {
        insert("firstDayOfWeek", weekday_name(day).into());
    }

    let year_days = |days: &BTreeSet<YearDayNum>| days.iter().map(|day| day.get()).collect();
    let signs = [(Sign::Pos, 1), (Sign::Neg, -1)];
    let core = &rule.core_by_rules;
    if let Some(set) = core.by_second {
        insert(
            "bySecond",
            Second::iter()
                .filter(|&s| set.get(s))
                .map(|s| s as u8)
                .collect(),
        );
    }
    if let Some(set) = core.by_minute {
        insert(
            "byMinute",
            Minute::iter()
                .filter(|&m| set.get(m))
                .map(|m| m as u8)
                .collect(),
        );
    }
    if let Some(set) = core.by_hour {
        insert(
            "byHour",
            Hour::iter()
                .filter(|&h| set.get(h))
                .map(|h| h as u8)
                .collect(),
        );
    }
    if let Some(set) = core.by_month {
        insert(
            "byMonth",
            set.iter().map(|month| month.to_string()).collect(),
        );
    }
    if let Some(set) = &core.by_day {
        let days = set.iter().map(|day| {
            let mut object = json!({"@type": "NDay", "day": weekday_name(day.weekday)});
            if let Some((sign, week)) = day.ordinal {
                object["nthOfPeriod"] = (sign as i64 * i64::from(week.index().get())).into();
            }
            object
        });
        insert("byDay", days.collect());
    }
    if let Some(set) = &core.by_set_pos {
        insert("bySetPosition", year_days(set));
    }
    if let Some(set) = by_month_day {
        let days = signs.into_iter().flat_map(|(sign, factor)| {
            let days = Day::iter()
                .filter(move |&day| set.get(MonthDaySetIndex::from_signed_month_day(sign, day)));
            days.map(move |day| factor * i64::from(day as u8))
        });
        insert("byMonthDay", days.collect());
    }
    if let Some(set) = by_year_day {
        insert("byYearDay", year_days(set));
    }
    if let Some(set) = by_week_no {
        let weeks = signs.into_iter().flat_map(|(sign, factor)| {
            let weeks = (1..=53).filter_map(IsoWeek::from_index);
            weeks
                .filter(move |&week| set.get(WeekNoSetIndex::from_signed_week(sign, week)))
                .map(move |week| factor * i64::from(week.index().get()))
        });
        insert("byWeekNo", weeks.collect());
    }
    Value::Object(map)
}

/// Checks that names are in lowercase, and that the end conforms to the version.
pub(crate) fn is_strict(value: &Value, version: Version) -> bool {
    let text = |value: Option<&Value>| value.and_then(Value::as_str).unwrap_or_default().to_owned();
    let days = value["byDay"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|day| day.get("day"));
    let names = ["frequency", "skip", "firstDayOfWeek", "rscale"].map(|name| value.get(name));
    let mut names = names.into_iter().chain(days).map(text);
    names.all(|name| !name.bytes().any(|b| b.is_ascii_uppercase()))
        && value
            .get("until")
            .is_none_or(|until| Text::<DateTime<Local>>::is_strict(until, version))
}
