//! Conversions between local times and UTC, and the expansion of recurrence rules in time zones.

use calico::{
    Document, TimeZoneError,
    component::{self, Calendar, Event},
    property::{DtStart, RRule},
    value::{
        Date, DateTime, DateTimeOrDate, Day, Hour, Local, Minute, Month, Second, Time, Utc,
        UtcOffset, Year,
        zone::{CustomTimeZone, Observance, TimeZone},
    },
};
use jiff::{Timestamp, civil, tz};
use proptest::prelude::*;

/// The definition given as an example by RFC 5545, section 3.6.5.
const NEW_YORK: &str = "\
BEGIN:DAYLIGHT
DTSTART:19670430T020000
RRULE:FREQ=YEARLY;BYMONTH=4;BYDAY=-1SU;UNTIL=19730429T070000Z
TZOFFSETFROM:-0500
TZOFFSETTO:-0400
END:DAYLIGHT
BEGIN:STANDARD
DTSTART:19671029T020000
RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU;UNTIL=20061029T060000Z
TZOFFSETFROM:-0400
TZOFFSETTO:-0500
END:STANDARD
BEGIN:DAYLIGHT
DTSTART:19740106T020000
RDATE:19750223T020000
TZOFFSETFROM:-0500
TZOFFSETTO:-0400
END:DAYLIGHT
BEGIN:DAYLIGHT
DTSTART:19760425T020000
RRULE:FREQ=YEARLY;BYMONTH=4;BYDAY=-1SU;UNTIL=19860427T070000Z
TZOFFSETFROM:-0500
TZOFFSETTO:-0400
END:DAYLIGHT
BEGIN:DAYLIGHT
DTSTART:19870405T020000
RRULE:FREQ=YEARLY;BYMONTH=4;BYDAY=1SU;UNTIL=20060402T070000Z
TZOFFSETFROM:-0500
TZOFFSETTO:-0400
END:DAYLIGHT
BEGIN:DAYLIGHT
DTSTART:20070311T020000
RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=2SU
TZOFFSETFROM:-0500
TZOFFSETTO:-0400
END:DAYLIGHT
BEGIN:STANDARD
DTSTART:20071104T020000
RRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=1SU
TZOFFSETFROM:-0400
TZOFFSETTO:-0500
END:STANDARD";

fn evaluate(definition: &str) -> Result<CustomTimeZone, TimeZoneError> {
    let source = format!("BEGIN:VTIMEZONE\nTZID:x\n{definition}\nEND:VTIMEZONE\n");
    let document = Document::parse(source.as_bytes()).unwrap();
    let zone = document.components[0].view::<component::TimeZone>();
    zone.unwrap().evaluate()
}

/// Reads a time of the form `20200101T000000`, or the same followed by `Z`.
fn time(text: &str) -> DateTime<calico::value::TimeFormat> {
    let source = format!("BEGIN:VEVENT\nDTSTART:{text}\nEND:VEVENT\n");
    let document = Document::parse(source.as_bytes()).unwrap();
    let start = document.components[0]
        .view::<Event>()
        .unwrap()
        .get::<DtStart>();
    match start.unwrap().unwrap().value {
        DateTimeOrDate::DateTime(time) => time,
        DateTimeOrDate::Date(_) => panic!("{text} is a date"),
    }
}

fn local(text: &str) -> DateTime<Local> {
    time(text).to_local().unwrap()
}

fn utc(text: &str) -> DateTime<Utc> {
    time(text).to_utc().unwrap()
}

fn rule(text: &str) -> calico::value::recurrence::RRule {
    let source = format!("BEGIN:VEVENT\nRRULE:{text}\nEND:VEVENT\n");
    let document = Document::parse(source.as_bytes()).unwrap();
    let event = document.components[0].view::<Event>().unwrap();
    event.get_all::<RRule>().next().unwrap().unwrap().value
}

fn show<M>(time: DateTime<M>) -> String {
    let (date, time) = (time.date, time.time);
    format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}",
        date.year().get(),
        date.month().number(),
        date.day() as u8,
        time.hour() as u8,
        time.minute() as u8,
        time.second() as u8
    )
}

fn from_civil<M>(time: civil::DateTime, marker: M) -> DateTime<M> {
    let date = Date::new(
        Year::new(time.year() as u16).unwrap(),
        Month::iter().nth(time.month() as usize - 1).unwrap(),
        Day::new(time.day() as u8).unwrap(),
    );
    let time = Time::new(
        Hour::new(time.hour() as u8).unwrap(),
        Minute::new(time.minute() as u8).unwrap(),
        Second::new(time.second() as u8).unwrap(),
        None,
    );
    DateTime {
        date: date.unwrap(),
        time: time.unwrap(),
        marker,
    }
}

/// Defines a time zone in terms of the transitions of another, during the given years.
fn copy_of(zone: &tz::TimeZone, years: std::ops::Range<i16>) -> Option<CustomTimeZone> {
    let start = civil::date(years.start, 1, 1).at(0, 0, 0, 0);
    let start = tz::TimeZone::UTC.to_timestamp(start).unwrap();
    let mut previous = zone.to_offset(start);
    let mut observances = Vec::new();
    for transition in zone.following(start) {
        let at = transition.timestamp();
        if tz::TimeZone::UTC.to_datetime(at).year() >= years.end {
            break;
        }
        let offset = transition.offset();
        observances.push(Observance {
            start: from_civil(previous.to_datetime(at), Local),
            offset_from: to_offset(previous),
            offset_to: to_offset(offset),
            rules: Vec::new(),
            dates: Vec::new(),
            exceptions: Vec::new(),
        });
        previous = offset;
    }
    CustomTimeZone::new(observances).ok()
}

fn to_offset(offset: tz::Offset) -> UtcOffset {
    let text = format!(
        "{}{:02}{:02}{:02}",
        if offset.seconds() < 0 { '-' } else { '+' },
        offset.seconds().abs() / 3600,
        offset.seconds().abs() / 60 % 60,
        offset.seconds().abs() % 60
    );
    let source = format!("BEGIN:STANDARD\nTZOFFSETTO:{text}\nEND:STANDARD\n");
    let document = Document::parse(source.as_bytes()).unwrap();
    let view = document.components[0]
        .view::<component::Standard>()
        .unwrap();
    let offset = view.get::<calico::property::TzOffsetTo>().unwrap();
    offset.unwrap().value
}

/// Checks that two time zones agree about the given moment, both in UTC and as a local time.
fn assert_agree(name: &str, ours: &CustomTimeZone, theirs: &tz::TimeZone, at: Timestamp) {
    let as_civil = tz::TimeZone::UTC.to_datetime(at);
    let as_utc = from_civil(as_civil, Utc);
    let as_local = from_civil(as_civil, Local);
    let (local, expected) = (
        ours.to_local(as_utc),
        from_civil(theirs.to_datetime(at), Local),
    );
    assert_eq!(local, expected, "{name}: {as_civil} as UTC");

    // This is the disambiguation which RFC 5545 requires.
    let expected = theirs.to_ambiguous_timestamp(as_civil).compatible();
    let expected = from_civil(tz::TimeZone::UTC.to_datetime(expected.unwrap()), Utc);
    let actual = ours.to_utc(as_local);
    assert_eq!(
        show(actual),
        show(expected),
        "{name}: {as_civil} as local time"
    );

    // The integration with jiff should be equivalent to using it directly.
    assert_eq!(
        show(theirs.to_utc(as_local)),
        show(expected),
        "{name}: {as_civil}"
    );
    assert_eq!(theirs.to_local(as_utc), local, "{name}: {as_civil}");
}

/// The times of interest around a transition: every quarter of an hour for a little more than the
/// greatest difference between UTC and local time, and the seconds on either side.
fn times_around(at: Timestamp) -> impl Iterator<Item = Timestamp> {
    let quarters = (-27 * 4..=27 * 4).map(|quarter| quarter * 900);
    quarters.flat_map(move |offset| {
        [-1, 0].map(|second| Timestamp::new(at.as_second() + offset + second, 0).unwrap())
    })
}

#[test]
fn definitions_with_rules_agree_with_the_iana_database() {
    let ours = evaluate(NEW_YORK).unwrap();
    let theirs = tz::TimeZone::get("America/New_York").unwrap();
    let start = "1967-05-01T00:00:00Z".parse().unwrap();
    let transitions: Vec<_> = theirs.following(start).take(140).collect();
    assert_eq!(transitions.len(), 140);
    for transition in transitions {
        for at in times_around(transition.timestamp()).step_by(5) {
            assert_agree("America/New_York", &ours, &theirs, at);
        }
    }
}

/// This includes changes of less than an hour, negative daylight saving time, and entire days which
/// were skipped.
#[test]
fn every_time_zone_of_the_iana_database_can_be_defined() {
    let mut count = 0;
    for name in tz::db().available() {
        let theirs = tz::TimeZone::get(name.as_str()).unwrap();
        let Some(ours) = copy_of(&theirs, 1970..2030) else {
            continue;
        };
        count += 1;
        let start = "1970-01-03T00:00:00Z".parse().unwrap();
        let end: Timestamp = "2029-12-28T00:00:00Z".parse().unwrap();
        let transitions = theirs
            .following(start)
            .map(|transition| transition.timestamp());
        // Nothing is unusual about most transitions, so do not test all of them for every zone.
        for (index, at) in transitions.take_while(|&at| at < end).enumerate() {
            for at in times_around(at).skip(index % 41).step_by(41) {
                assert_agree(name.as_str(), &ours, &theirs, at);
            }
        }
    }
    assert!(count > 300, "only {count} time zones were tested");
}

#[test]
fn skipped_and_repeated_times() {
    let zone = evaluate(NEW_YORK).unwrap();
    let check = |time: &str, expected: &str| assert_eq!(show(zone.to_utc(local(time))), expected);
    // RFC 5545, section 3.3.5.
    check("20071104T013000", "20071104T053000");
    check("20070311T023000", "20070311T073000");
    // Either side of the gap.
    check("20070311T015959", "20070311T065959");
    check("20070311T030000", "20070311T070000");
}

#[test]
fn times_before_the_first_observance_use_the_previous_offset() {
    let zone = evaluate(NEW_YORK).unwrap();
    assert_eq!(
        show(zone.to_utc(local("19000101T000000"))),
        "19000101T050000"
    );
    assert!(!zone.covers(utc("19670430T065959Z")));
    assert!(zone.covers(utc("19670430T070000Z")));
}

#[test]
fn dates_refer_to_midnight() {
    let zone = evaluate(
        "BEGIN:STANDARD\nDTSTART;VALUE=DATE:20200101\nTZOFFSETFROM:+0400\nTZOFFSETTO:+0300\n\
         END:STANDARD",
    );
    let transition = zone.unwrap().transitions().next().unwrap();
    assert_eq!(show(transition.at()), "20191231T200000");
}

#[test]
fn exceptions_are_omitted() {
    let zone = evaluate(
        "BEGIN:DAYLIGHT\nDTSTART:20200301T000000\nRDATE:20210301T000000,20220301T000000\n\
         EXDATE:20210301T000000\nTZOFFSETFROM:+0000\nTZOFFSETTO:+0100\nEND:DAYLIGHT",
    );
    let zone = zone.unwrap();
    let transitions: Vec<_> = zone.transitions().map(|t| show(t.at())).collect();
    assert_eq!(transitions, ["20200301T000000", "20220301T000000"]);
}

#[test]
fn ends_of_observances_are_inclusive() {
    // The end is exactly the last onset, whose local time is later than its time in UTC.
    let zone = evaluate(
        "BEGIN:STANDARD\nDTSTART:20201025T030000\n\
         RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU;UNTIL=20221030T010000Z\nTZOFFSETFROM:+0200\n\
         TZOFFSETTO:+0100\nEND:STANDARD",
    );
    let zone = zone.unwrap();
    let transitions: Vec<_> = zone.transitions().map(|t| show(t.at())).collect();
    assert_eq!(
        transitions,
        ["20201025T010000", "20211031T010000", "20221030T010000"]
    );
}

#[test]
fn invalid_definitions() {
    let check = |definition: &str, expected: &str| {
        assert_eq!(evaluate(definition).unwrap_err().to_string(), expected);
    };
    let standard = |lines: &str| format!("BEGIN:STANDARD\n{lines}\nEND:STANDARD");
    check("COMMENT:x", "a time zone must have at least one observance");
    check(
        &standard("TZOFFSETTO:+0000"),
        "DTSTART is missing from a time zone definition",
    );
    check(
        &standard("DTSTART:20200101T000000\nTZOFFSETTO:+0000"),
        "TZOFFSETFROM is missing from a time zone definition",
    );
    check(
        &standard("DTSTART:20200101T000000Z"),
        "DTSTART is not a local time",
    );
}

#[test]
fn definitions_with_excessive_transitions_are_bounded() {
    let zone = evaluate(
        "BEGIN:STANDARD\nDTSTART:20200101T000000\nRRULE:FREQ=SECONDLY\nTZOFFSETFROM:+0000\n\
         TZOFFSETTO:+0100\nEND:STANDARD",
    );
    let zone = zone.unwrap();
    assert_eq!(
        show(zone.to_local(utc("90000101T000000Z"))),
        "90000101T010000"
    );
    assert_eq!(zone.transitions().count(), 20_000);
}

#[test]
fn extreme_times_are_clamped() {
    let zone = evaluate(NEW_YORK).unwrap();
    assert_eq!(
        show(zone.to_local(utc("00000101T000000Z"))),
        "00000101T000000"
    );
    assert_eq!(
        show(zone.to_utc(local("99991231T235959"))),
        "99991231T235959"
    );
}

/// Checks the occurrences of a rule in New York, which are given in UTC.
#[track_caller]
fn check(start: &str, text: &str, expected: &[&str]) {
    let zone = evaluate(NEW_YORK).unwrap();
    let occurrences = rule(text).occurrences_in(local(start), &zone).unwrap();
    let actual: Vec<_> = occurrences.take(20).map(|o| show(o.utc)).collect();
    assert_eq!(actual, expected);
}

#[test]
fn ends_in_utc_are_inclusive() {
    // This is an example from RFC 5545, as corrected by erratum 3883.
    check(
        "19970902T090000",
        "FREQ=HOURLY;INTERVAL=3;UNTIL=19970902T210000Z",
        &["19970902T130000", "19970902T160000", "19970902T190000"],
    );
    let days = ["19970902T130000", "19970903T130000"];
    check(
        "19970902T090000",
        "FREQ=DAILY;UNTIL=19970903T130000Z",
        &days,
    );
    check(
        "19970902T090000",
        "FREQ=DAILY;UNTIL=19970904T125959Z",
        &days,
    );
}

#[test]
fn occurrences_at_skipped_times_are_moved() {
    let expected = ["20260307T073000", "20260308T073000", "20260309T063000"];
    check("20260307T023000", "FREQ=DAILY;COUNT=3", &expected);
}

#[test]
fn occurrences_at_the_same_moment_are_counted_once() {
    // 02:30 is moved to 03:30, which is itself an occurrence.
    let expected = ["20260308T063000", "20260308T073000", "20260308T083000"];
    check("20260308T013000", "FREQ=HOURLY;COUNT=3", &expected);

    // The local time is preferably one which exists.
    let zone = evaluate(NEW_YORK).unwrap();
    let occurrences = rule("FREQ=HOURLY").occurrences_in(local("20260308T013000"), &zone);
    let second = occurrences.unwrap().nth(1).unwrap();
    assert_eq!(show(second.local), "20260308T033000");
}

#[test]
fn moved_occurrences_are_in_order() {
    // 02:45 is moved to 03:45, which is after 03:15.
    let expected = [
        "20260308T064500",
        "20260308T071500",
        "20260308T074500",
        "20260308T081500",
    ];
    check(
        "20260308T014500",
        "FREQ=DAILY;BYHOUR=1,2,3,4;BYMINUTE=15,45;COUNT=4",
        &expected,
    );
}

#[test]
fn time_zones_are_found_by_identifier() {
    let source = b"BEGIN:VCALENDAR\nBEGIN:VTIMEZONE\nTZID:a\nEND:VTIMEZONE\n\
        BEGIN:VTIMEZONE\nTZID:b\nCOMMENT:x\nEND:VTIMEZONE\nEND:VCALENDAR\n";
    let document = Document::parse(source).unwrap();
    let calendar = document.components[0].view::<Calendar>().unwrap();
    let zone = calendar.time_zone("b").unwrap();
    assert_eq!(zone.component().properties.len(), 2);
    assert!(calendar.time_zone("c").is_none());
}

prop_compose! {
    /// A rule which often has occurrences near the changes of clocks in New York.
    fn rules()(
        frequency in prop::sample::select(vec![
            "HOURLY", "MINUTELY;INTERVAL=7", "MINUTELY;INTERVAL=25", "HOURLY;BYMINUTE=0,20,59",
            "DAILY;BYHOUR=1,2,3;BYMINUTE=0,30", "DAILY", "HOURLY;INTERVAL=5",
        ]),
    ) -> String { format!("FREQ={frequency}") }
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(64) })]

    /// Occurrences in a time zone are exactly the set of moments at which the local ones take place.
    #[test]
    fn occurrences_are_a_sorted_set(
        text in rules(),
        date in prop::sample::select(vec!["20260307", "20260308", "20261031", "20261101"]),
        (hour, minute) in (0..24, 0..60),
    ) {
        let zone = evaluate(NEW_YORK).unwrap();
        let start = local(&format!("{date}T{hour:02}{minute:02}00"));
        let rule = rule(&text);
        let mut expected: Vec<_> = rule
            .occurrences(start)
            .unwrap()
            .take(600)
            .map(|occurrence| show(zone.to_utc(occurrence)))
            .collect();
        expected.sort();
        expected.dedup();
        let actual = rule.occurrences_in(start, &zone).unwrap().take(500);
        let actual: Vec<_> = actual.map(|occurrence| show(occurrence.utc)).collect();
        prop_assert_eq!(&actual[..], &expected[..500]);
    }
}
