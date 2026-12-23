#![cfg(feature = "serde_json")]
//! Tests for recurrence rules (RFC 8984 §4.3.3).

use jscalendar::{
    json::{IntoJson, TryFromJson},
    model::rrule::{MonthNum, RRule, Skip},
};
use serde_json::{Value, json};

fn parse(rule: Value) -> Option<RRule> {
    RRule::try_from_json(rule).ok()
}

/// Checks that a rule can be read, and that it is written back unchanged.
#[track_caller]
fn round_trip(rule: Value) -> RRule {
    let parsed = parse(rule.clone()).unwrap();
    let written: Value = parsed.clone().into_json();
    assert_eq!(written, rule);
    parsed
}

#[test]
fn months_are_strings() {
    let rule = round_trip(json!({
        "@type": "RecurrenceRule",
        "frequency": "yearly",
        "byMonth": ["3", "12"],
    }));
    let months: Vec<_> = rule.core_by_rules.by_month.unwrap().iter().collect();
    assert_eq!(
        months,
        [
            MonthNum::regular(3).unwrap(),
            MonthNum::regular(12).unwrap()
        ]
    );

    for months in [
        json!([3]),
        json!(["0"]),
        json!(["14"]),
        json!(["3l"]),
        json!(["L"]),
        json!([""]),
    ] {
        let rule = json!({ "frequency": "yearly", "byMonth": months });
        assert_eq!(parse(rule.clone()), None, "{rule}");
    }
}

#[test]
fn other_calendar_systems_are_preserved() {
    // From RFC 7529, section 4.3.3.
    let rule = round_trip(json!({
        "@type": "RecurrenceRule",
        "rscale": "hebrew",
        "skip": "forward",
        "frequency": "yearly",
        "byMonth": ["5L"],
        "byMonthDay": [8],
    }));
    let rscale = rule.rscale.unwrap();
    assert!(!rscale.is_gregorian());
    assert_eq!(rscale.skip, Skip::Forward);
}

#[test]
fn skipping_does_not_require_a_calendar_system() {
    let rule = parse(json!({ "frequency": "monthly", "skip": "backward" })).unwrap();
    let rscale = rule.rscale.unwrap();
    assert!(rscale.is_gregorian());
    assert_eq!(rscale.skip, Skip::Backward);

    assert_eq!(
        parse(json!({ "frequency": "monthly" })).unwrap().rscale,
        None
    );
    assert_eq!(
        parse(json!({ "frequency": "monthly", "skip": "sideways" })),
        None
    );
}
