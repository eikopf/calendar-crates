//! The instances of recurring components.

use std::{collections::BTreeMap, fmt::Write};

use calico::{
    Document, InstanceTime, RecurrenceError, Recurring,
    component::{Calendar, Event, Journal, Todo},
    property::Summary,
    value::DateTime,
};
use proptest::{collection::vec, prelude::*};

/// Daylight saving time starts at 02:00 on March 8th 2026, and ends at 02:00 on November 1st.
const NEW_YORK: &str = "\
BEGIN:VTIMEZONE
TZID:NY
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
END:STANDARD
END:VTIMEZONE
BEGIN:VTIMEZONE
TZID:Tokyo
BEGIN:STANDARD
DTSTART:19510101T000000
TZOFFSETFROM:+0900
TZOFFSETTO:+0900
END:STANDARD
END:VTIMEZONE";

fn show_time<M>(time: &DateTime<M>) -> String {
    let (date, time) = (time.date, time.time);
    let (month, day) = (date.month().number(), date.day() as u8);
    let (hour, minute) = (time.hour() as u8, time.minute() as u8);
    format!("{month:02}{day:02}T{hour:02}{minute:02}")
}

fn show(time: &InstanceTime) -> String {
    match time {
        InstanceTime::Date(date) => {
            format!("{:02}{:02}", date.month().number(), date.day() as u8)
        }
        InstanceTime::Floating(local) => show_time(local),
        InstanceTime::Absolute { utc, .. } => format!("{}Z", show_time(utc)),
    }
}

/// Returns up to 20 instances of each series, as the start, end, and summary if there is one.
fn expand<C: Recurring>(components: &[&str]) -> Result<Vec<String>, RecurrenceError> {
    let mut source = format!("BEGIN:VCALENDAR\n{NEW_YORK}\n");
    for component in components {
        let name = C::NAME;
        writeln!(source, "BEGIN:{name}\n{component}\nEND:{name}").unwrap();
    }
    source.push_str("END:VCALENDAR\n");
    let document = Document::parse(source.as_bytes()).unwrap();
    let calendar = document.components[0].view::<Calendar>().unwrap();
    let zones = calendar.time_zones();

    let mut instances = Vec::new();
    for series in calendar.series::<C>() {
        for instance in series.instances(|id| zones.get(id))?.take(20) {
            let mut text = show(&instance.start);
            if let Some(end) = &instance.end {
                write!(text, "-{}", show(end)).unwrap();
            }
            let mut properties = instance.component.component().properties.iter();
            if let Some(summary) = properties.find(|property| property.is_named("SUMMARY")) {
                let summary =
                    summary.read_as::<<Summary as calico::property::PropertyKind>::Codec>();
                write!(text, " {}", summary.unwrap()).unwrap();
            }
            instances.push(text);
        }
    }
    Ok(instances)
}

#[track_caller]
fn check(events: &[&str], expected: &[&str]) {
    assert_eq!(expand::<Event>(events).unwrap(), expected);
}

const DAILY: &str = "UID:1\nDTSTART:20260105T120000\nDURATION:PT1H\nRRULE:FREQ=DAILY;COUNT=4";

#[test]
fn ends_are_implied() {
    check(&["DTSTART;VALUE=DATE:20260131"], &["0131-0201"]);
    check(&["DTSTART:20260131T120000"], &["0131T1200-0131T1200"]);
    assert_eq!(
        expand::<Todo>(&["DTSTART:20260131T120000"]).unwrap(),
        ["0131T1200"]
    );
    assert_eq!(
        expand::<Journal>(&["DTSTART;VALUE=DATE:20260131"]).unwrap(),
        ["0131"]
    );
}

#[test]
fn dates_have_dates_as_ends() {
    check(
        &["DTSTART;VALUE=DATE:20260130\nDTEND;VALUE=DATE:20260202\nRRULE:FREQ=WEEKLY;COUNT=2"],
        &["0130-0202", "0206-0209"],
    );
    check(
        &["DTSTART;VALUE=DATE:20260130\nDURATION:P1W"],
        &["0130-0206"],
    );
}

#[test]
fn todos_end_when_they_are_due() {
    let todo = "DTSTART:20260105T120000Z\nDUE:20260106T120000Z\nRRULE:FREQ=WEEKLY;COUNT=2";
    let expected = ["0105T1200Z-0106T1200Z", "0112T1200Z-0113T1200Z"];
    assert_eq!(expand::<Todo>(&[todo]).unwrap(), expected);
}

/// RFC 5545, section 3.8.5.3.
#[test]
fn ends_are_exact_but_durations_are_nominal() {
    let start = "DTSTART;TZID=NY:20260306T120000\nRRULE:FREQ=DAILY;COUNT=3";
    check(
        &[&format!("{start}\nDTEND;TZID=NY:20260307T120000")],
        &[
            "0306T1700Z-0307T1700Z",
            "0307T1700Z-0308T1700Z",
            "0308T1600Z-0309T1600Z",
        ],
    );
    check(
        &[&format!("{start}\nDURATION:P1D")],
        &[
            "0306T1700Z-0307T1700Z",
            "0307T1700Z-0308T1600Z",
            "0308T1600Z-0309T1600Z",
        ],
    );
}

#[test]
fn starts_and_ends_can_be_in_different_time_zones() {
    let event = "DTSTART;TZID=NY:20260105T120000\nDTEND;TZID=Tokyo:20260106T160000";
    check(&[event], &["0105T1700Z-0106T0700Z"]);

    let source =
        format!("BEGIN:VCALENDAR\n{NEW_YORK}\nBEGIN:VEVENT\n{event}\nEND:VEVENT\nEND:VCALENDAR\n");
    let document = Document::parse(source.as_bytes()).unwrap();
    let calendar = document.components[0].view::<Calendar>().unwrap();
    let zones = calendar.time_zones();
    let series = calendar.series::<Event>().remove(0);
    let instance = series
        .instances(|id| zones.get(id))
        .unwrap()
        .next()
        .unwrap();
    let Some(InstanceTime::Absolute { local, .. }) = instance.end else {
        panic!("the end is not absolute");
    };
    assert_eq!(show_time(&local), "0106T1600");
}

#[test]
fn dates_and_rules_are_combined() {
    check(
        &[&format!(
            "{DAILY}\nRDATE:20260107T120000,20260106T180000\nEXDATE:20260108T120000"
        )],
        &[
            "0105T1200-0105T1300",
            "0106T1200-0106T1300",
            "0106T1800-0106T1900",
            "0107T1200-0107T1300",
        ],
    );
    // The start can be excluded, but still counts towards the end of the rule.
    check(
        &["DTSTART;VALUE=DATE:20260105\nRRULE:FREQ=DAILY;COUNT=2\nEXDATE;VALUE=DATE:20260105"],
        &["0106-0107"],
    );
    let rules =
        "DTSTART;VALUE=DATE:20260105\nRRULE:FREQ=DAILY;COUNT=4\nEXRULE:FREQ=DAILY;INTERVAL=2";
    check(&[rules], &["0106-0107", "0108-0109"]);
}

#[test]
fn periods_specify_their_own_ends() {
    check(
        &[
            "DTSTART:20260105T120000Z\nDURATION:PT1H\nRRULE:FREQ=DAILY;COUNT=2\n\
           RDATE;VALUE=PERIOD:20260106T120000Z/20260106T150000Z,20260107T120000Z/PT5M",
        ],
        &[
            "0105T1200Z-0105T1300Z",
            "0106T1200Z-0106T1500Z",
            "0107T1200Z-0107T1205Z",
        ],
    );
}

#[test]
fn overrides_replace_instances() {
    check(
        &[
            DAILY,
            "UID:1\nRECURRENCE-ID:20260106T120000\nDTSTART:20260106T150000\nSUMMARY:late",
            // Nothing is inherited from the main component other than the start.
            "UID:1\nRECURRENCE-ID:20260107T120000\nSUMMARY:short",
            "UID:2\nDTSTART;VALUE=DATE:20260106",
        ],
        &[
            "0105T1200-0105T1300",
            "0106T1500-0106T1500 late",
            "0107T1200-0107T1200 short",
            "0108T1200-0108T1300",
            "0106-0107",
        ],
    );
}

#[test]
fn instances_are_ordered_by_when_they_actually_start() {
    check(
        &[
            DAILY,
            "UID:1\nRECURRENCE-ID:20260105T120000\nDTSTART:20260107T090000\nSUMMARY:later",
            "UID:1\nRECURRENCE-ID:20260108T120000\nDTSTART:20260101T090000\nSUMMARY:earlier",
        ],
        &[
            "0101T0900-0101T0900 earlier",
            "0106T1200-0106T1300",
            "0107T0900-0107T0900 later",
            "0107T1200-0107T1300",
        ],
    );
}

#[test]
fn overrides_may_be_additional_or_excluded() {
    let extra = "UID:1\nRECURRENCE-ID:20260201T120000\nDTSTART:20260201T130000";
    let expected = "0201T1300-0201T1300";
    let once = "UID:1\nDTSTART:20260105T120000";
    check(&[once, extra], &["0105T1200-0105T1200", expected]);
    check(&[extra], &[expected]);
    check(
        &[&format!("{once}\nEXDATE:20260201T120000"), extra],
        &["0105T1200-0105T1200"],
    );
}

#[test]
fn overrides_can_apply_to_later_instances() {
    check(
        &[
            DAILY,
            "UID:1\nRECURRENCE-ID;RANGE=THISANDFUTURE:20260106T120000\nDTSTART:20260106T140000\n\
             DTEND:20260106T143000\nSUMMARY:new",
            // This one is unaffected, since it has its own component.
            "UID:1\nRECURRENCE-ID:20260107T120000\nDTSTART:20260107T120000\nSUMMARY:old",
        ],
        &[
            "0105T1200-0105T1300",
            "0106T1400-0106T1430 new",
            "0107T1200-0107T1200 old",
            "0108T1400-0108T1430 new",
        ],
    );
}

#[test]
fn later_instances_are_moved_by_local_time() {
    check(
        &[
            "UID:1\nDTSTART;TZID=NY:20260306T120000\nRRULE:FREQ=DAILY",
            "UID:1\nRECURRENCE-ID;TZID=NY;RANGE=THISANDFUTURE:20260307T120000\n\
             DTSTART;TZID=NY:20260307T130000\nDURATION:P1D",
        ][..],
        &[
            "0306T1700Z-0306T1700Z",
            "0307T1800Z-0308T1700Z",
            "0308T1700Z-0309T1700Z",
            "0309T1700Z-0310T1700Z",
            "0310T1700Z-0311T1700Z",
            "0311T1700Z-0312T1700Z",
            "0312T1700Z-0313T1700Z",
            "0313T1700Z-0314T1700Z",
            "0314T1700Z-0315T1700Z",
            "0315T1700Z-0316T1700Z",
            "0316T1700Z-0317T1700Z",
            "0317T1700Z-0318T1700Z",
            "0318T1700Z-0319T1700Z",
            "0319T1700Z-0320T1700Z",
            "0320T1700Z-0321T1700Z",
            "0321T1700Z-0322T1700Z",
            "0322T1700Z-0323T1700Z",
            "0323T1700Z-0324T1700Z",
            "0324T1700Z-0325T1700Z",
            "0325T1700Z-0326T1700Z",
        ],
    );
}

#[test]
fn later_instances_can_change_time_zone() {
    // Noon in New York is 02:00 in Tokyo, and 01:00 during daylight saving time. One hour is added.
    check(
        &[
            "UID:1\nDTSTART;TZID=NY:20260306T120000\nRRULE:FREQ=DAILY;COUNT=3",
            "UID:1\nRECURRENCE-ID;TZID=NY;RANGE=THISANDFUTURE:20260307T120000\n\
             DTSTART;TZID=Tokyo:20260308T030000",
        ],
        &[
            "0306T1700Z-0306T1700Z",
            "0307T1800Z-0307T1800Z",
            "0308T1700Z-0308T1700Z",
        ],
    );
}

#[test]
fn later_instances_can_become_dates() {
    check(
        &[
            DAILY,
            "UID:1\nRECURRENCE-ID;RANGE=THISANDFUTURE:20260107T120000\n\
             DTSTART;VALUE=DATE:20260108",
        ],
        &[
            "0105T1200-0105T1300",
            "0106T1200-0106T1300",
            "0108-0109",
            "0109-0110",
        ],
    );
}

#[test]
fn the_latest_revision_is_used() {
    let start = "UID:1\nDTSTART:20260105T120000";
    check(
        &[
            &format!("{start}\nSEQUENCE:2\nSUMMARY:new"),
            &format!("{start}\nSEQUENCE:1\nSUMMARY:old"),
        ],
        &["0105T1200-0105T1200 new"],
    );
    let id = "UID:1\nRECURRENCE-ID:20260105T120000";
    check(
        &[
            start,
            &format!("{id}\nDTSTAMP:20260102T000000Z\nSUMMARY:new"),
            &format!("{id}\nDTSTAMP:20260101T000000Z\nSUMMARY:old"),
        ],
        &["0105T1200-0105T1200 new"],
    );
}

#[test]
fn components_without_a_uid_are_unrelated() {
    let event = "DTSTART:20260105T120000";
    let expected = ["0105T1200-0105T1200"; 2];
    check(&[event, event], &expected);
    let event = "UID:\nDTSTART:20260105T120000";
    check(&[event, event], &expected);
}

#[test]
fn common_mistakes_are_interpreted() {
    let start = "UID:1\nDTSTART;TZID=NY:20260105T120000\nRRULE:FREQ=DAILY;COUNT=3";
    let expected = ["0105T1700Z-0105T1700Z", "0107T1700Z-0107T1700Z"];
    // Relative to no time zone, or only a date.
    check(&[&format!("{start}\nEXDATE:20260106T120000")], &expected);
    check(
        &[&format!("{start}\nEXDATE;VALUE=DATE:20260106")],
        &expected,
    );
    let id = "UID:1\nRECURRENCE-ID;VALUE=DATE:20260106\nDTSTART;VALUE=DATE:20260120";
    check(&[start, id], &[&expected[..], &["0120-0121"]].concat());
    // A time where there should be a date.
    check(
        &["DTSTART;VALUE=DATE:20260105\nRRULE:FREQ=DAILY;COUNT=2\nEXDATE:20260105T000000Z"],
        &["0106-0107"],
    );
}

#[test]
fn errors() {
    let check = |event: &str, expected: &str| {
        assert_eq!(expand::<Event>(&[event]).unwrap_err().to_string(), expected);
    };
    check("SUMMARY:x", "DTSTART is missing");
    check(
        "DTSTART;TZID=Mars:20260105T120000",
        "the time zone \"Mars\" of DTSTART is not known",
    );
    check(
        "DTSTART:20260105T120000\nEXDATE:20260105T120000Z",
        "EXDATE is relative to a time zone, but DTSTART is not",
    );
    check(
        "DTSTART:20260105T120000\nRRULE:FREQ=DAILY;RSCALE=HEBREW",
        "only recurrence rules in the Gregorian calendar can be expanded",
    );
    let error = expand::<Event>(&["DTSTART:20260105T120000\nRDATE:x"]).unwrap_err();
    assert!(matches!(error, RecurrenceError::Read(_)));
}

#[test]
fn malicious_calendars_do_not_take_forever() {
    let start = "UID:1\nDTSTART:20260105T120000\nRRULE:FREQ=SECONDLY";
    check(&[&format!("{start}\nEXRULE:FREQ=SECONDLY")], &[]);
    // Every instance after the first is moved by centuries, so that none can be returned until all of
    // those in between have been considered.
    let distant =
        "UID:1\nRECURRENCE-ID;RANGE=THISANDFUTURE:20260105T130000\nDTSTART:10000101T000000";
    assert_eq!(expand::<Event>(&[start, distant]).unwrap().len(), 20);
}

#[derive(Debug, Clone)]
struct Override {
    index: usize,
    hours: i64,
    minutes: i64,
    has_successors: bool,
}

prop_compose! {
    fn overrides()(
        index in 0..30usize,
        hours in -100..100i64,
        minutes in 0..100i64,
        has_successors: bool,
    ) -> Override {
        Override { index, hours, minutes, has_successors }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

    /// Compares the instances of an event every five hours with a much simpler definition of them,
    /// which determines all instances and then sorts them.
    #[test]
    fn instances_agree_with_their_definition(
        overrides in vec(overrides(), 0..5),
        excluded in vec(0..30usize, 0..5),
    ) {
        let base: jiff::civil::DateTime = "2026-01-10T00:00".parse().unwrap();
        let original = |index: usize| base + jiff::Span::new().hours(5 * index as i64);
        let write = |time: jiff::civil::DateTime| time.strftime("%Y%m%dT%H%M%S").to_string();

        let mut source = format!(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:1\nDTSTART:{}\nDURATION:PT7M\n\
             RRULE:FREQ=HOURLY;INTERVAL=5;COUNT=30\n",
            write(base)
        );
        for &index in &excluded {
            writeln!(source, "EXDATE:{}", write(original(index))).unwrap();
        }
        source.push_str("END:VEVENT\n");
        let (mut single, mut ranges) = (BTreeMap::new(), BTreeMap::new());
        for (sequence, o) in overrides.iter().enumerate() {
            let start = original(o.index) + jiff::Span::new().hours(o.hours);
            let range = if o.has_successors { ";RANGE=THISANDFUTURE" } else { "" };
            writeln!(
                source,
                "BEGIN:VEVENT\nUID:1\nSEQUENCE:{sequence}\nRECURRENCE-ID{range}:{}\nDTSTART:{}\n\
                 DURATION:PT{}M\nEND:VEVENT",
                write(original(o.index)), write(start), o.minutes
            ).unwrap();
            if o.has_successors { &mut ranges } else { &mut single }.insert(o.index, o.clone());
        }
        source.push_str("END:VCALENDAR\n");

        let mut expected = Vec::new();
        for index in (0..30).filter(|index| !excluded.contains(index)) {
            let range = ranges.range(..=index).next_back().map(|(_, o)| o);
            let (hours, minutes) = match single.get(&index).or(range) {
                Some(o) => (o.hours, o.minutes),
                None => (0, 7),
            };
            let start = original(index) + jiff::Span::new().hours(hours);
            let end = start + jiff::Span::new().minutes(minutes);
            expected.push((write(start), write(original(index)), write(end)));
        }
        expected.sort();

        let document = Document::parse(source.as_bytes()).unwrap();
        let calendar = document.components[0].view::<Calendar>().unwrap();
        let series = calendar.series::<Event>();
        prop_assert_eq!(series.len(), 1);
        let instances = series[0].instances(|_| None::<calico::value::Utc>).unwrap();
        let actual: Vec<_> = instances
            .map(|instance| {
                let show = |time| match time {
                    InstanceTime::Floating(time) => format!("2026{}00", show_time(&time)),
                    other => panic!("{other:?} is not a local time"),
                };
                (show(instance.start), show(instance.id), show(instance.end.unwrap()))
            })
            .collect();
        prop_assert_eq!(actual, expected);
    }
}
