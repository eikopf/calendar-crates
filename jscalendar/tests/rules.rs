//! The representation of recurrence rules.

use jscalendar::{
    Object,
    object::Event,
    property::{RecurrenceRule, v1::RecurrenceRules},
};
use proptest::prelude::*;
use serde_json::{Value, json};

fn event(rule: Value) -> Object<Event> {
    Object::from_value(json!({"@type": "Event", "recurrenceRule": rule})).unwrap()
}

/// Checks that a rule can be read, and is written in the same way.
#[track_caller]
fn check(mut rule: Value) {
    let mut other = Object::<Event>::new();
    other.set::<RecurrenceRule>(
        event(rule.clone())
            .get::<RecurrenceRule>()
            .unwrap()
            .unwrap(),
    );
    rule["@type"] = "RecurrenceRule".into();
    assert_eq!(other.as_map()["recurrenceRule"], rule);
}

#[test]
fn every_part_is_preserved() {
    check(json!({"frequency": "secondly"}));
    check(json!({"frequency": "weekly", "interval": 2, "count": 5, "firstDayOfWeek": "su"}));
    check(json!({"frequency": "daily", "until": "2026-01-31T12:00:00"}));
    check(json!({
        "frequency": "yearly",
        "bySecond": [0, 60],
        "byMinute": [0, 59],
        "byHour": [0, 23],
        "byDay": [
            {"@type": "NDay", "day": "su"},
            {"@type": "NDay", "day": "tu", "nthOfPeriod": -53},
            {"@type": "NDay", "day": "mo", "nthOfPeriod": 1},
        ],
        "byMonthDay": [1, 31, -1, -31],
        "byYearDay": [-366, -1, 1, 366],
        "byWeekNo": [1, 53, -1, -53],
        "byMonth": ["1", "12"],
        "bySetPosition": [-1, 1],
    }));
    check(json!({
        "frequency": "monthly", "rscale": "hebrew", "skip": "forward", "byMonth": ["5L", "13"],
    }));
}

#[test]
fn a_calendar_system_is_only_written_if_there_is_one() {
    let mut other = Object::<Event>::new();
    let rule = json!({"frequency": "monthly", "skip": "backward"});
    other.set::<RecurrenceRule>(event(rule).get::<RecurrenceRule>().unwrap().unwrap());
    assert_eq!(
        other.as_map()["recurrenceRule"],
        json!({
            "@type": "RecurrenceRule",
            "frequency": "monthly",
            "rscale": "gregorian",
            "skip": "backward",
        })
    );
}

#[test]
fn errors() {
    let check = |rule: Value, expected: &str| {
        let error = event(rule).get::<RecurrenceRule>().unwrap_err();
        assert_eq!(
            error
                .to_string()
                .strip_prefix("invalid recurrenceRule")
                .unwrap_or(&error.to_string()),
            expected
        );
    };
    check(json!([]), ": expected an object, not an array");
    check(json!({}), "recurrenceRule/frequency is missing");
    check(
        json!({"@type": "X", "frequency": "daily"}),
        ": expected an object of type RecurrenceRule, not X",
    );
    check(
        json!({"frequency": "often"}),
        "/frequency: expected a frequency such as \"daily\"",
    );
    let daily = |name: &str, value: Value| json!({"frequency": "yearly", name: value});
    check(
        daily("interval", json!(0)),
        "/interval: expected a positive integer",
    );
    check(
        daily("count", json!(-1)),
        "/count: expected a non-negative integer",
    );
    check(
        daily("until", json!("2026-01-01")),
        "/until: expected a date and time such as \"2026-01-31T12:00:00\"",
    );
    check(
        daily("byHour", json!([])),
        "/byHour: expected at least one item",
    );
    check(
        daily("byHour", json!([0, 24])),
        "/byHour/1: expected an integer from 0 to 23",
    );
    check(
        daily("byMonthDay", json!([0])),
        "/byMonthDay/0: expected an integer from 1 to 31 or from -31 to -1",
    );
    check(
        daily("byYearDay", json!([367])),
        "/byYearDay/0: expected an integer from 1 to 366 or from -366 to -1",
    );
    check(
        daily("byMonth", json!([1])),
        "/byMonth/0: expected a string, not a number",
    );
    for month in ["0", "14", "01", "+1", "5l", "L", ""] {
        check(
            daily("byMonth", json!([month])),
            "/byMonth/0: expected a month such as \"1\" or \"5L\"",
        );
    }
    check(
        daily("byDay", json!([{}])),
        "recurrenceRule/byDay/0/day is missing",
    );
    check(
        daily("byDay", json!([{"day": "xx"}])),
        "/byDay/0/day: expected a day of the week such as \"mo\"",
    );
    check(
        json!({"frequency": "daily", "count": 1, "until": "2026-01-01T00:00:00"}),
        "/until: expected either count or until, but not both",
    );
}

/// Version 0.2.0 of this crate discarded these parts.
#[test]
fn parts_which_do_not_apply_are_errors() {
    let day = json!([1]);
    let check = |frequency: &str, name: &str, is_valid: bool| {
        let event = event(json!({"frequency": frequency, name: day}));
        match event.get::<RecurrenceRule>() {
            Ok(_) => assert!(is_valid, "{frequency} {name}"),
            Err(error) => {
                assert!(!is_valid, "{frequency} {name}");
                let expected = format!(
                    "invalid recurrenceRule/{name}: not permitted in combination with the \
                     frequency of the rule"
                );
                assert_eq!(error.to_string(), expected);
            }
        }
    };
    for frequency in [
        "secondly", "minutely", "hourly", "daily", "weekly", "monthly", "yearly",
    ] {
        check(frequency, "byMonthDay", frequency != "weekly");
        check(
            frequency,
            "byYearDay",
            !["daily", "weekly", "monthly"].contains(&frequency),
        );
        check(frequency, "byWeekNo", frequency == "yearly");
        check(frequency, "byHour", true);
    }
}

#[test]
fn errors_in_lists_have_an_index() {
    let event = Object::<Event>::from_value(json!({
        "@type": "Event",
        "recurrenceRules": [{"frequency": "daily"}, {"frequency": 1}],
    }));
    assert_eq!(
        event
            .unwrap()
            .get::<RecurrenceRules>()
            .unwrap_err()
            .to_string(),
        "invalid recurrenceRules/1/frequency: expected a string, not a number"
    );
}

proptest! {
    /// Writing a rule does not change its meaning.
    #[test]
    fn rules_round_trip(
        frequency in prop::sample::select(vec!["hourly", "yearly", "secondly"]),
        interval in prop::option::of(1..1000_u64),
        hours in prop::collection::btree_set(0..24, 1..5),
        days in prop::collection::btree_set((1..=31_i64).prop_flat_map(|d: i64| prop_oneof![Just(d), Just(-d)]), 1..5),
        months in prop::collection::btree_set(1..=13, 1..5),
    ) {
        let months: Vec<_> = months.iter().map(ToString::to_string).collect();
        let mut rule = json!({
            "frequency": frequency, "byHour": hours, "byMonthDay": days, "byMonth": months,
        });
        if let Some(interval) = interval {
            rule["interval"] = interval.into();
        }
        let first = event(rule).get::<RecurrenceRule>().unwrap().unwrap();
        let mut other = Object::<Event>::new();
        other.set::<RecurrenceRule>(first.clone());
        prop_assert_eq!(other.get::<RecurrenceRule>().unwrap().unwrap(), first);
        prop_assert_eq!(&other.as_map()["recurrenceRule"]["byHour"], &json!(hours));
    }
}
