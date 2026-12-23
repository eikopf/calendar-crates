//! Tests for the expansion of recurrence rules.
//!
//! These are here rather than in `calendar-types` because that crate cannot parse rules.

use calico::{
    Document,
    component::Event,
    property::{DtStart, RRule},
    value::{DateTimeOrDate, recurrence::ExpansionError},
};
use proptest::{collection::vec, option, prelude::*, sample::select};

/// Expands a rule, returning at most `limit` occurrences.
fn try_expand(
    start: &str,
    rule: &str,
    limit: usize,
    includes_start: bool,
) -> Result<Vec<String>, ExpansionError> {
    let source = format!("BEGIN:VEVENT\nDTSTART:{start}\nRRULE:{rule}\nEND:VEVENT\n");
    let document = Document::parse(source.as_bytes()).unwrap();
    let event = document.components[0].view::<Event>().unwrap();
    let rule = event.get_all::<RRule>().next().unwrap().unwrap().value;
    let start = event.get::<DtStart>().unwrap().unwrap().value;

    let compact = |s: String| s.replace(['-', ':'], "");
    Ok(match start {
        DateTimeOrDate::DateTime(start) => {
            let occurrences = match includes_start {
                true => rule.occurrences(start)?,
                false => rule.matches(start)?,
            };
            occurrences
                .take(limit)
                .map(|dt| compact(dt.to_string()))
                .collect()
        }
        DateTimeOrDate::Date(start) => {
            let dates = match includes_start {
                true => rule.dates(start)?,
                false => rule.matching_dates(start)?,
            };
            dates
                .take(limit)
                .map(|date| compact(date.to_string()))
                .collect()
        }
    })
}

/// Checks that a rule has exactly the given occurrences, or at least begins with them if they are
/// followed by "...".
#[track_caller]
fn check(start: &str, rule: &str, expected: &str) {
    let mut expected: Vec<_> = expected.split_whitespace().collect();
    let is_partial = expected.last() == Some(&"...");
    if is_partial {
        expected.pop();
    }
    let limit = expected.len() + usize::from(!is_partial);
    assert_eq!(
        try_expand(start, rule, limit, true).unwrap(),
        expected,
        "{rule}"
    );
}

/// Like [`check`], for dates given as a month followed by its days. All are in the time zone and at
/// the time of the start.
#[track_caller]
fn check_days(start: &str, rule: &str, months: &[(&str, &[u8])], is_partial: bool) {
    let time = &start[8..];
    let days = months.iter().flat_map(|(month, days)| {
        days.iter()
            .map(move |day| format!("{month}{day:02}{time} "))
    });
    let expected: String = days.collect();
    check(
        start,
        rule,
        &(expected + if is_partial { "..." } else { "" }),
    );
}

/// The examples of RFC 5545 §3.8.5.3, in order. Where the end of a rule is given in UTC, it has been
/// converted to local time.
#[test]
fn examples_from_rfc_5545() {
    let sep2 = "19970902T090000";
    let all: Vec<u8> = (1..=31).collect();

    check_days(
        sep2,
        "FREQ=DAILY;COUNT=10",
        &[("199709", &all[1..11])],
        false,
    );
    check_days(
        sep2,
        "FREQ=DAILY;UNTIL=19971223T190000",
        &[
            ("199709", &all[1..30]),
            ("199710", &all),
            ("199711", &all[..30]),
            ("199712", &all[..23]),
        ],
        false,
    );
    check_days(
        sep2,
        "FREQ=DAILY;INTERVAL=2",
        &[
            (
                "199709",
                &[2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30],
            ),
            ("199710", &[2, 4, 6]),
        ],
        true,
    );
    check_days(
        sep2,
        "FREQ=DAILY;INTERVAL=10;COUNT=5",
        &[("199709", &[2, 12, 22]), ("199710", &[2, 12])],
        false,
    );
    for rule in [
        "FREQ=YEARLY;UNTIL=20000131T090000;BYMONTH=1;BYDAY=SU,MO,TU,WE,TH,FR,SA",
        "FREQ=DAILY;UNTIL=20000131T090000;BYMONTH=1",
    ] {
        let januaries: [(&str, &[u8]); 3] = [("199801", &all), ("199901", &all), ("200001", &all)];
        check_days("19980101T090000", rule, &januaries, false);
    }
    check_days(
        sep2,
        "FREQ=WEEKLY;COUNT=10",
        &[
            ("199709", &[2, 9, 16, 23, 30]),
            ("199710", &[7, 14, 21, 28]),
            ("199711", &[4]),
        ],
        false,
    );
    check_days(
        sep2,
        "FREQ=WEEKLY;UNTIL=19971223T190000",
        &[
            ("199709", &[2, 9, 16, 23, 30]),
            ("199710", &[7, 14, 21, 28]),
            ("199711", &[4, 11, 18, 25]),
            ("199712", &[2, 9, 16, 23]),
        ],
        false,
    );
    check_days(
        sep2,
        "FREQ=WEEKLY;INTERVAL=2;WKST=SU",
        &[
            ("199709", &[2, 16, 30]),
            ("199710", &[14, 28]),
            ("199711", &[11, 25]),
            ("199712", &[9, 23]),
            ("199801", &[6, 20]),
            ("199802", &[3, 17]),
        ],
        true,
    );
    for rule in [
        "FREQ=WEEKLY;UNTIL=19971006T200000;WKST=SU;BYDAY=TU,TH",
        "FREQ=WEEKLY;COUNT=10;WKST=SU;BYDAY=TU,TH",
    ] {
        let days: [(&str, &[u8]); 2] = [
            ("199709", &[2, 4, 9, 11, 16, 18, 23, 25, 30]),
            ("199710", &[2]),
        ];
        check_days(sep2, rule, &days, false);
    }
    check_days(
        "19970901T090000",
        "FREQ=WEEKLY;INTERVAL=2;UNTIL=19971223T190000;WKST=SU;BYDAY=MO,WE,FR",
        &[
            ("199709", &[1, 3, 5, 15, 17, 19, 29]),
            ("199710", &[1, 3, 13, 15, 17, 27, 29, 31]),
            ("199711", &[10, 12, 14, 24, 26, 28]),
            ("199712", &[8, 10, 12, 22]),
        ],
        false,
    );
    check_days(
        sep2,
        "FREQ=WEEKLY;INTERVAL=2;COUNT=8;WKST=SU;BYDAY=TU,TH",
        &[("199709", &[2, 4, 16, 18, 30]), ("199710", &[2, 14, 16])],
        false,
    );
    check_days(
        "19970905T090000",
        "FREQ=MONTHLY;COUNT=10;BYDAY=1FR",
        &[
            ("199709", &[5]),
            ("199710", &[3]),
            ("199711", &[7]),
            ("199712", &[5]),
            ("199801", &[2]),
            ("199802", &[6]),
            ("199803", &[6]),
            ("199804", &[3]),
            ("199805", &[1]),
            ("199806", &[5]),
        ],
        false,
    );
    check_days(
        "19970907T090000",
        "FREQ=MONTHLY;INTERVAL=2;COUNT=10;BYDAY=1SU,-1SU",
        &[
            ("199709", &[7, 28]),
            ("199711", &[2, 30]),
            ("199801", &[4, 25]),
            ("199803", &[1, 29]),
            ("199805", &[3, 31]),
        ],
        false,
    );
    check_days(
        "19970922T090000",
        "FREQ=MONTHLY;COUNT=6;BYDAY=-2MO",
        &[
            ("199709", &[22]),
            ("199710", &[20]),
            ("199711", &[17]),
            ("199712", &[22]),
            ("199801", &[19]),
            ("199802", &[16]),
        ],
        false,
    );
    check_days(
        "19970928T090000",
        "FREQ=MONTHLY;BYMONTHDAY=-3",
        &[
            ("199709", &[28]),
            ("199710", &[29]),
            ("199711", &[28]),
            ("199712", &[29]),
            ("199801", &[29]),
            ("199802", &[26]),
        ],
        true,
    );
    check_days(
        sep2,
        "FREQ=MONTHLY;COUNT=10;BYMONTHDAY=2,15",
        &[
            ("199709", &[2, 15]),
            ("199710", &[2, 15]),
            ("199711", &[2, 15]),
            ("199712", &[2, 15]),
            ("199801", &[2, 15]),
        ],
        false,
    );
    check_days(
        "19970930T090000",
        "FREQ=MONTHLY;COUNT=10;BYMONTHDAY=1,-1",
        &[
            ("199709", &[30]),
            ("199710", &[1, 31]),
            ("199711", &[1, 30]),
            ("199712", &[1, 31]),
            ("199801", &[1, 31]),
            ("199802", &[1]),
        ],
        false,
    );
    check_days(
        "19970910T090000",
        "FREQ=MONTHLY;INTERVAL=18;COUNT=10;BYMONTHDAY=10,11,12,13,14,15",
        &[
            ("199709", &[10, 11, 12, 13, 14, 15]),
            ("199903", &[10, 11, 12, 13]),
        ],
        false,
    );
    check_days(
        sep2,
        "FREQ=MONTHLY;INTERVAL=2;BYDAY=TU",
        &[
            ("199709", &[2, 9, 16, 23, 30]),
            ("199711", &[4, 11, 18, 25]),
            ("199801", &[6, 13, 20, 27]),
            ("199803", &[3, 10, 17, 24, 31]),
        ],
        true,
    );
    check_days(
        "19970610T090000",
        "FREQ=YEARLY;COUNT=10;BYMONTH=6,7",
        &[
            ("199706", &[10]),
            ("199707", &[10]),
            ("199806", &[10]),
            ("199807", &[10]),
            ("199906", &[10]),
            ("199907", &[10]),
            ("200006", &[10]),
            ("200007", &[10]),
            ("200106", &[10]),
            ("200107", &[10]),
        ],
        false,
    );
    check_days(
        "19970310T090000",
        "FREQ=YEARLY;INTERVAL=2;COUNT=10;BYMONTH=1,2,3",
        &[
            ("199703", &[10]),
            ("199901", &[10]),
            ("199902", &[10]),
            ("199903", &[10]),
            ("200101", &[10]),
            ("200102", &[10]),
            ("200103", &[10]),
            ("200301", &[10]),
            ("200302", &[10]),
            ("200303", &[10]),
        ],
        false,
    );
    check_days(
        "19970101T090000",
        "FREQ=YEARLY;INTERVAL=3;COUNT=10;BYYEARDAY=1,100,200",
        &[
            ("199701", &[1]),
            ("199704", &[10]),
            ("199707", &[19]),
            ("200001", &[1]),
            ("200004", &[9]),
            ("200007", &[18]),
            ("200301", &[1]),
            ("200304", &[10]),
            ("200307", &[19]),
            ("200601", &[1]),
        ],
        false,
    );
    check_days(
        "19970519T090000",
        "FREQ=YEARLY;BYDAY=20MO",
        &[("199705", &[19]), ("199805", &[18]), ("199905", &[17])],
        true,
    );
    check_days(
        "19970512T090000",
        "FREQ=YEARLY;BYWEEKNO=20;BYDAY=MO",
        &[("199705", &[12]), ("199805", &[11]), ("199905", &[17])],
        true,
    );
    check_days(
        "19970313T090000",
        "FREQ=YEARLY;BYMONTH=3;BYDAY=TH",
        &[
            ("199703", &[13, 20, 27]),
            ("199803", &[5, 12, 19, 26]),
            ("199903", &[4, 11, 18, 25]),
        ],
        true,
    );
    check_days(
        "19970605T090000",
        "FREQ=YEARLY;BYDAY=TH;BYMONTH=6,7,8",
        &[
            ("199706", &[5, 12, 19, 26]),
            ("199707", &[3, 10, 17, 24, 31]),
            ("199708", &[7, 14, 21, 28]),
            ("199806", &[4, 11, 18, 25]),
            ("199807", &[2, 9, 16, 23, 30]),
            ("199808", &[6, 13, 20, 27]),
        ],
        true,
    );
    // The start does not match this rule, but is an occurrence nevertheless.
    check_days(
        sep2,
        "FREQ=MONTHLY;BYDAY=FR;BYMONTHDAY=13",
        &[
            ("199709", &[2]),
            ("199802", &[13]),
            ("199803", &[13]),
            ("199811", &[13]),
            ("199908", &[13]),
            ("200010", &[13]),
        ],
        true,
    );
    check_days(
        "19970913T090000",
        "FREQ=MONTHLY;BYDAY=SA;BYMONTHDAY=7,8,9,10,11,12,13",
        &[
            ("199709", &[13]),
            ("199710", &[11]),
            ("199711", &[8]),
            ("199712", &[13]),
            ("199801", &[10]),
            ("199802", &[7]),
            ("199803", &[7]),
            ("199804", &[11]),
            ("199805", &[9]),
            ("199806", &[13]),
        ],
        true,
    );
    check_days(
        "19961105T090000",
        "FREQ=YEARLY;INTERVAL=4;BYMONTH=11;BYDAY=TU;BYMONTHDAY=2,3,4,5,6,7,8",
        &[("199611", &[5]), ("200011", &[7]), ("200411", &[2])],
        true,
    );
    check_days(
        "19970904T090000",
        "FREQ=MONTHLY;COUNT=3;BYDAY=TU,WE,TH;BYSETPOS=3",
        &[("199709", &[4]), ("199710", &[7]), ("199711", &[6])],
        false,
    );
    check_days(
        "19970929T090000",
        "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-2",
        &[
            ("199709", &[29]),
            ("199710", &[30]),
            ("199711", &[27]),
            ("199712", &[30]),
            ("199801", &[29]),
            ("199802", &[26]),
            ("199803", &[30]),
        ],
        true,
    );
    check(
        sep2,
        "FREQ=HOURLY;INTERVAL=3;UNTIL=19970902T170000",
        "19970902T090000 19970902T120000 19970902T150000",
    );
    check(
        sep2,
        "FREQ=MINUTELY;INTERVAL=15;COUNT=6",
        "19970902T090000 19970902T091500 19970902T093000 19970902T094500 19970902T100000 \
         19970902T101500",
    );
    check(
        sep2,
        "FREQ=MINUTELY;INTERVAL=90;COUNT=4",
        "19970902T090000 19970902T103000 19970902T120000 19970902T133000",
    );
    let every_20_minutes: String = ["0902", "0903"]
        .iter()
        .flat_map(|day| (9..=16).map(move |hour| (day, hour)))
        .flat_map(|(day, hour)| {
            [0, 20, 40].map(|minute| format!("1997{day}T{hour:02}{minute:02}00 "))
        })
        .collect();
    for rule in [
        "FREQ=DAILY;BYHOUR=9,10,11,12,13,14,15,16;BYMINUTE=0,20,40",
        "FREQ=MINUTELY;INTERVAL=20;BYHOUR=9,10,11,12,13,14,15,16",
    ] {
        check(sep2, rule, &format!("{every_20_minutes}..."));
    }
    check_days(
        "19970805T090000",
        "FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=MO",
        &[("199708", &[5, 10, 19, 24])],
        false,
    );
    check_days(
        "19970805T090000",
        "FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=SU",
        &[("199708", &[5, 17, 19, 31])],
        false,
    );
    check_days(
        "20070115T090000",
        "FREQ=MONTHLY;BYMONTHDAY=15,30;COUNT=5",
        &[
            ("200701", &[15, 30]),
            ("200702", &[15]),
            ("200703", &[15, 30]),
        ],
        false,
    );
}

/// Rules on which implementations are known to differ.
#[test]
fn information_missing_from_the_rule_is_taken_from_the_start() {
    // The month, which some implementations take to be every month.
    check_days(
        "20200113T000000",
        "FREQ=YEARLY;BYMONTHDAY=13",
        &[("202001", &[13]), ("202101", &[13])],
        true,
    );
    // The weekday, which some implementations take to be every weekday.
    check_days(
        "20200115T000000",
        "FREQ=YEARLY;BYWEEKNO=3",
        &[("202001", &[15]), ("202101", &[20]), ("202201", &[19])],
        true,
    );
    // Neither, since any day of the year can be selected.
    check_days(
        "20200106T000000",
        "FREQ=YEARLY;BYDAY=MO;COUNT=3",
        &[("202001", &[6, 13, 20])],
        false,
    );
    // Numbers are relative to the month if there is one, and to the year otherwise.
    check_days(
        "20071104T020000",
        "FREQ=YEARLY;BYMONTH=11;BYDAY=1SU",
        &[("200711", &[4]), ("200811", &[2]), ("200911", &[1])],
        true,
    );
    check_days(
        "20200105T000000",
        "FREQ=YEARLY;BYDAY=1SU,-1SU",
        &[
            ("202001", &[5]),
            ("202012", &[27]),
            ("202101", &[3]),
            ("202112", &[26]),
        ],
        true,
    );
    // A list which mixes numbered and plain weekdays matches either.
    check_days(
        "20260101T000000",
        "FREQ=MONTHLY;BYDAY=TH,-2SA;BYMONTHDAY=1,24,30",
        &[("202601", &[1, 24]), ("202604", &[30]), ("202607", &[30])],
        true,
    );
}

#[test]
fn starts_which_do_not_match() {
    let expand =
        |rule, includes_start| try_expand("20200101T000000", rule, 10, includes_start).unwrap();
    // The start counts towards the limit if it is included.
    let rule = "FREQ=DAILY;BYMONTHDAY=2,3,4;COUNT=2";
    assert_eq!(expand(rule, true), ["20200101T000000", "20200102T000000"]);
    assert_eq!(expand(rule, false), ["20200102T000000", "20200103T000000"]);
    // It is not repeated if it does match.
    let rule = "FREQ=DAILY;COUNT=2";
    assert_eq!(expand(rule, true), expand(rule, false));
    // It is subject to the end of the rule.
    let none: [&str; 0] = [];
    assert_eq!(expand("FREQ=DAILY;UNTIL=20191231T000000", true), none);
    assert_eq!(expand("FREQ=DAILY;COUNT=0", true), none);
}

#[test]
fn ends_are_inclusive() {
    let start = "20200101T120000";
    check(
        start,
        "FREQ=DAILY;UNTIL=20200102T120000",
        "20200101T120000 20200102T120000",
    );
    check(start, "FREQ=DAILY;UNTIL=20200102T115959", "20200101T120000");
    // The whole of the last day is included.
    check(
        start,
        "FREQ=DAILY;UNTIL=20200102",
        "20200101T120000 20200102T120000",
    );
    check(
        "20200101T120000Z",
        "FREQ=DAILY;UNTIL=20200102T120000Z",
        "20200101T120000Z 20200102T120000Z",
    );
    check("20200101", "FREQ=DAILY;UNTIL=20200102", "20200101 20200102");
}

#[test]
fn dates_have_no_times() {
    check(
        "20200101",
        "FREQ=DAILY;BYHOUR=1,2;COUNT=3",
        "20200101 20200102 20200103",
    );
    check(
        "20200131",
        "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1",
        "20200131 20200228 20200331 ...",
    );
}

/// Dates which do not exist can be replaced (RFC 7529 §4.1).
#[test]
fn missing_dates_can_be_replaced() {
    let start = "20200131";
    check(
        start,
        "FREQ=MONTHLY;COUNT=4",
        "20200131 20200331 20200531 20200731",
    );
    check(
        start,
        "RSCALE=GREGORIAN;FREQ=MONTHLY;SKIP=BACKWARD",
        "20200131 20200229 20200331 20200430 20200531 ...",
    );
    // March 1st replaces both February 30th and February 31st, but only occurs once.
    check(
        "20200130",
        "RSCALE=GREGORIAN;FREQ=MONTHLY;BYMONTHDAY=1,30,31;SKIP=FORWARD",
        "20200130 20200131 20200201 20200301 20200330 20200331 20200401 20200430 20200501 ...",
    );
    // From RFC 7529, section 4.3.4.
    check(
        "20120229",
        "RSCALE=GREGORIAN;FREQ=YEARLY;SKIP=FORWARD",
        "20120229 20130301 20140301 20150301 20160229 ...",
    );
    check("20120229", "FREQ=YEARLY", "20120229 20160229 20200229 ...");
}

/// Weeks belong to the year which contains most of their days.
#[test]
fn weeks_at_the_ends_of_years() {
    // January 1st 2021 is in the 53rd week of 2020, and December 31st 2024 in the first of 2025.
    check(
        "20201228",
        "FREQ=YEARLY;BYWEEKNO=53;BYDAY=MO,FR",
        "20201228 20210101 20261228 20270101 ...",
    );
    check(
        "20241230",
        "FREQ=YEARLY;BYWEEKNO=1;BYDAY=TU",
        "20241230 20241231 20251230 ...",
    );
    check(
        "20201228",
        "FREQ=YEARLY;BYWEEKNO=-1;BYDAY=MO",
        "20201228 20211227 20221226 ...",
    );
}

#[test]
fn rules_which_cannot_be_expanded() {
    let error = |start, rule| try_expand(start, rule, 1, true).unwrap_err();
    assert_eq!(
        error("20200101", "RSCALE=CHINESE;FREQ=YEARLY"),
        ExpansionError::UnsupportedCalendar
    );
    assert_eq!(
        error("20200101T000000", "FREQ=DAILY;UNTIL=20200102T000000Z"),
        ExpansionError::UntilRequiresTimeZone
    );
    assert_eq!(
        error("20200101", "FREQ=HOURLY"),
        ExpansionError::FrequencyRequiresTime
    );
}

/// Rules which never match, or do so only rarely, must not take long to evaluate.
#[test]
fn futile_rules_end_quickly() {
    let start = "20200101T000000";
    let clock = std::time::Instant::now();
    for rule in [
        "FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30",
        "FREQ=DAILY;BYMONTH=2;BYMONTHDAY=30",
        "FREQ=SECONDLY;BYMONTH=2;BYMONTHDAY=30",
        "FREQ=SECONDLY;INTERVAL=86401;BYMONTH=2;BYMONTHDAY=30",
        "FREQ=YEARLY;BYWEEKNO=20;BYMONTH=1;BYDAY=MO",
        "FREQ=SECONDLY;INTERVAL=2;BYSECOND=1",
        "FREQ=HOURLY;INTERVAL=24;BYHOUR=5",
        "FREQ=SECONDLY;INTERVAL=604800;BYDAY=TU",
        "FREQ=MONTHLY;BYDAY=5MO;BYSETPOS=2",
        "FREQ=SECONDLY;BYSETPOS=2",
        "FREQ=HOURLY;BYMINUTE=1,2;BYSETPOS=-3",
        // Every Monday starts with the same offset within the interval, which misses this time.
        "FREQ=SECONDLY;INTERVAL=7;BYDAY=MO;BYHOUR=0;BYMINUTE=0;BYSECOND=0",
    ] {
        assert_eq!(
            try_expand(start, rule, 1, false).unwrap(),
            [""; 0],
            "{rule}"
        );
    }
    // This is around a second without the measures against it, even with optimizations.
    assert!(clock.elapsed().as_secs() < 5);

    // February 29th only falls on a Monday every 28 years, or 40 around most centuries.
    let rule = "FREQ=DAILY;BYMONTH=2;BYMONTHDAY=29;BYDAY=MO";
    let expected = ["20440229T000000", "20720229T000000", "21120229T000000"];
    assert_eq!(try_expand(start, rule, 3, false).unwrap(), expected);
    check(
        "99991230T000000",
        "FREQ=DAILY",
        "99991230T000000 99991231T000000",
    );
}

fn numbers(range: std::ops::RangeInclusive<i16>) -> impl Strategy<Value = Option<String>> {
    let list = vec(range.prop_filter("not a position", |&n| n != 0), 1..5);
    option::weighted(
        0.3,
        list.prop_map(|numbers| {
            numbers
                .iter()
                .map(i16::to_string)
                .collect::<Vec<_>>()
                .join(",")
        }),
    )
}

prop_compose! {
    fn rules()(
        freq in select(vec!["YEARLY", "MONTHLY", "WEEKLY", "DAILY", "HOURLY", "MINUTELY", "SECONDLY"]),
        interval in 1..20u32,
        month in numbers(1..=12),
        week_no in numbers(-53..=53),
        year_day in numbers(-366..=366),
        month_day in numbers(-31..=31),
        weekdays in option::weighted(0.4, vec(select(vec!["MO", "TU", "WE", "TH", "FR", "SA", "SU"]), 1..4)),
        hour in numbers(1..=23),
        minute in numbers(1..=59),
        position in numbers(-4..=4),
        week_start in select(vec!["MO", "SU", "TH"]),
        skip in select(vec!["", ";RSCALE=GREGORIAN;SKIP=FORWARD", ";RSCALE=GREGORIAN;SKIP=BACKWARD"]),
    ) -> String {
        let is_sub_daily = matches!(freq, "HOURLY" | "MINUTELY" | "SECONDLY");
        let mut rule = format!("FREQ={freq};INTERVAL={interval};WKST={week_start}{skip}");
        for (name, value, is_permitted) in [
            ("BYMONTH", month, true),
            ("BYWEEKNO", week_no, freq == "YEARLY"),
            ("BYYEARDAY", year_day, freq == "YEARLY" || is_sub_daily),
            ("BYMONTHDAY", month_day, freq != "WEEKLY"),
            ("BYDAY", weekdays.map(|days| days.join(",")), true),
            ("BYHOUR", hour, true),
            ("BYMINUTE", minute, true),
            ("BYSETPOS", position, true),
        ] {
            if let (Some(value), true) = (value, is_permitted) {
                rule += &format!(";{name}={value}");
            }
        }
        rule
    }
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(64) })]

    #[test]
    fn occurrences_are_consistent(rule in rules(), count in 1..12usize) {
        let start = "20200115T093000";
        let all = try_expand(start, &rule, 12, true).unwrap();
        let matching = try_expand(start, &rule, 12, false).unwrap();

        // The timestamps are sortable.
        prop_assert!(all.is_sorted_by(|a, b| a < b), "{all:?}");
        prop_assert_eq!(&all[0], start);
        // The two only differ by whether the start is included.
        let rest = all.iter().filter(|dt| *dt != start || matching.first() == Some(dt));
        prop_assert!(rest.zip(&matching).all(|(a, b)| a == b), "{all:?} {matching:?}");

        // A limit by number is equivalent to one by time.
        let limited = &all[..count.min(all.len())];
        let by_count = try_expand(start, &format!("{rule};COUNT={count}"), 13, true).unwrap();
        prop_assert_eq!(&by_count, limited);
        let until = limited.last().unwrap();
        let by_time = try_expand(start, &format!("{rule};UNTIL={until}"), 13, true).unwrap();
        prop_assert_eq!(&by_time, limited);
    }
}
