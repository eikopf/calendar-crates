//! The occurrences of events.

use jiff::tz;
use jscalendar::{
    InstanceTime, Object, PatchObject,
    object::Event,
    property::{RecurrenceId, Start, Title},
    value::{DateTime, Local, Utc},
};
use proptest::prelude::*;
use serde_json::{Value, json};

fn event(properties: Value) -> Object<Event> {
    let mut map = json!({"@type": "Event", "version": "2.0"});
    for (name, value) in properties.as_object().unwrap() {
        map[name] = value.clone();
    }
    Object::from_value(map).unwrap()
}

fn show(time: InstanceTime) -> String {
    let text = match time {
        InstanceTime::Floating(local) => local.to_string(),
        InstanceTime::Absolute { utc, .. } => utc.to_string(),
    };
    // Every time in these tests is in the same year.
    let text = &text["2026-".len()..];
    text.strip_suffix(":00").unwrap_or(text).to_owned()
}

/// Returns up to 10 occurrences.
fn expand(properties: Value) -> Result<Vec<String>, String> {
    let event = event(properties);
    let instances = event.instances(|id| tz::TimeZone::get(id).ok());
    let instances = instances.map_err(|error| error.to_string())?.take(10);
    let instances = instances.map(|instance| {
        let title = instance.event.get::<Title>().unwrap().unwrap_or_default();
        let (start, end) = (show(instance.start), show(instance.end));
        format!("{start} - {end} {title}").trim_end().to_owned()
    });
    Ok(instances.collect())
}

#[track_caller]
fn check(properties: Value, expected: &[&str]) {
    assert_eq!(expand(properties).unwrap(), expected);
}

const NEW_YORK: &str = "America/New_York";

#[test]
fn events_which_do_not_recur() {
    check(
        json!({"start": "2026-01-05T12:00:00"}),
        &["01-05T12:00 - 01-05T12:00"],
    );
    check(
        json!({"start": "2026-01-05T12:00:00", "duration": "P1DT1H", "timeZone": NEW_YORK}),
        &["01-05T17:00:00Z - 01-06T18:00:00Z"],
    );
}

#[test]
fn ends_can_be_in_another_time_zone() {
    let event = event(json!({
        "start": "2026-01-05T12:00:00", "duration": "PT14H",
        "timeZone": NEW_YORK, "endTimeZone": "Asia/Tokyo",
    }));
    let mut instances = event.instances(|id| tz::TimeZone::get(id).ok()).unwrap();
    let end = instances.next().unwrap().end;
    assert_eq!(end.local().to_string(), "2026-01-06T16:00:00");
    assert_eq!(end.to_utc(&Utc).to_string(), "2026-01-06T07:00:00Z");
}

/// Days are nominal, so the local time stays the same even if the clocks change. (§1.5.6)
#[test]
fn clock_changes() {
    check(
        json!({
            "start": "2026-03-07T02:30:00", "duration": "P1D", "timeZone": NEW_YORK,
            "recurrenceRule": {"frequency": "daily", "count": 3},
        }),
        &[
            "03-07T07:30:00Z - 03-08T07:30:00Z",
            // 02:30 does not exist on this day, and so becomes 03:30.
            "03-08T07:30:00Z - 03-09T07:30:00Z",
            "03-09T06:30:00Z - 03-10T06:30:00Z",
        ],
    );
}

#[test]
fn overrides() {
    check(
        json!({
            "start": "2026-01-05T12:00:00", "duration": "PT1H", "title": "a",
            "recurrenceRule": {"frequency": "daily", "count": 4},
            "recurrenceOverrides": {
                // Moved past the next occurrence.
                "2026-01-05T12:00:00": {"start": "2026-01-06T18:00:00"},
                "2026-01-06T12:00:00": {"title": "b", "duration": null},
                "2026-01-07T12:00:00": {"excluded": true},
                // An additional occurrence, which inherits everything.
                "2026-01-01T09:00:00": {},
            },
        }),
        &[
            "01-01T09:00 - 01-01T10:00 a",
            "01-06T12:00 - 01-06T12:00 b",
            "01-06T18:00 - 01-06T19:00 a",
            "01-08T12:00 - 01-08T13:00 a",
        ],
    );
}

#[test]
fn overrides_do_not_need_a_rule() {
    check(
        json!({
            "start": "2026-01-05T12:00:00",
            "recurrenceOverrides": {"2026-01-07T12:00:00": {"timeZone": "Asia/Tokyo"}},
        }),
        &[
            "01-05T12:00 - 01-05T12:00",
            "01-07T03:00:00Z - 01-07T03:00:00Z",
        ],
    );
}

#[test]
fn the_first_occurrence_can_be_excluded() {
    check(
        json!({
            "start": "2026-01-05T12:00:00",
            "recurrenceRule": {"frequency": "daily", "count": 2},
            "recurrenceOverrides": {"2026-01-05T12:00:00": {"excluded": true}},
        }),
        &["01-06T12:00 - 01-06T12:00"],
    );
}

#[test]
fn single_occurrences_do_not_recur() {
    check(
        json!({
            "start": "2026-01-05T12:00:00", "recurrenceId": "2026-01-05T12:00:00",
            "recurrenceRule": {"frequency": "daily"},
        }),
        &["01-05T12:00 - 01-05T12:00"],
    );
}

#[test]
fn rules_of_version_1() {
    check(
        json!({
            "version": "1.0",
            "start": "2026-01-05T12:00:00",
            "recurrenceRules": [
                {"frequency": "daily", "count": 5},
                {"frequency": "daily", "interval": 2, "count": 5},
            ],
            "excludedRecurrenceRules": [{"frequency": "daily", "interval": 3}],
            // This is ignored, whereas it is an error in version 2.0.
            "recurrenceOverrides": {"2026-01-06T12:00:00": {"uid": "x", "title": "b"}},
        }),
        &[
            "01-06T12:00 - 01-06T12:00 b",
            "01-07T12:00 - 01-07T12:00",
            "01-09T12:00 - 01-09T12:00",
            "01-13T12:00 - 01-13T12:00",
        ],
    );
}

#[test]
fn time_zones_of_version_1() {
    let event = event(json!({
        "version": "1.0", "start": "2026-07-01T12:00:00", "timeZone": "/custom",
        "timeZones": {
            "/custom": {
                "@type": "TimeZone", "tzId": "x",
                "standard": [{
                    "@type": "TimeZoneRule", "start": "2020-10-25T03:00:00",
                    "offsetFrom": "+02:00", "offsetTo": "+01:00",
                    "recurrenceRules": [{"frequency": "yearly", "byMonth": ["10"],
                        "byDay": [{"day": "su", "nthOfPeriod": -1}]}],
                }],
                "daylight": [{
                    "@type": "TimeZoneRule", "start": "2020-03-29T02:00:00",
                    "offsetFrom": "+01:00", "offsetTo": "+02:00",
                    "recurrenceRules": [{"frequency": "yearly", "byMonth": ["3"],
                        "byDay": [{"day": "su", "nthOfPeriod": -1}]}],
                }],
            },
            "/broken": {"@type": "TimeZone"},
        },
    }));
    let zones = event.time_zones();
    assert_eq!(zones.len(), 1);
    let mut instances = event.instances(|id| zones.get(id)).unwrap();
    assert_eq!(show(instances.next().unwrap().start), "07-01T10:00:00Z");
}

#[test]
fn errors() {
    let start = "2026-01-05T12:00:00";
    let check = |mut properties: Value, expected: &str| {
        if properties.get("start").is_none() {
            properties["start"] = start.into();
        }
        assert_eq!(expand(properties).unwrap_err(), expected);
    };
    check(json!({"start": null}), "start is missing");
    check(
        json!({"timeZone": "Mars"}),
        "the time zone \"Mars\" is not known",
    );
    check(
        json!({"recurrenceRule": {"frequency": "daily", "rscale": "hebrew"}}),
        "only recurrence rules in the Gregorian calendar can be expanded",
    );
    let changes = |changes: Value| json!({"recurrenceOverrides": { start: changes }});
    check(
        changes(json!({"a/b": 1})),
        "the override for 2026-01-05T12:00:00 is invalid: invalid patch for \"a/b\": there is \
         nothing with this path",
    );
    check(
        changes(json!({"uid": "x"})),
        "the override for 2026-01-05T12:00:00 is invalid: invalid patch for \"uid\": this property \
         cannot be changed for individual occurrences",
    );
    check(
        changes(json!({"start": 1})),
        "the override for 2026-01-05T12:00:00 is invalid: invalid start: expected a string, not a \
         number",
    );
}

#[test]
fn fixed_properties() {
    let event = event(json!({"start": "2026-01-05T12:00:00", "participants": {"a": {}}}));
    let id = event.require::<Start>().unwrap();
    let is_permitted = |pointer: &str| {
        let changes = json!({ pointer: "x" });
        event
            .occurrence(id, PatchObject::from_map(changes.as_object().unwrap()))
            .is_ok()
    };
    for pointer in [
        "@type",
        "method",
        "organizerCalendarAddress",
        "participants/a/calendarAddress",
        "privacy",
        "prodId",
        "recurrenceId",
        "recurrenceIdTimeZone",
        "sentBy",
        "uid",
        "version",
        "recurrenceOverrides",
        "recurrenceRule",
        "recurrenceRule/count",
    ] {
        assert!(!is_permitted(pointer), "{pointer}");
    }
    for pointer in [
        "title",
        "participants/a/sentBy",
        "relatedTo",
        "participants",
    ] {
        assert!(is_permitted(pointer), "{pointer}");
    }
}

#[test]
fn occurrences_are_events_of_their_own() {
    let event = event(json!({
        "start": "2026-01-05T12:00:00", "timeZone": NEW_YORK, "title": "a",
        "recurrenceRule": {"frequency": "daily"}, "recurrenceOverrides": {},
    }));
    let id = event.require::<Start>().unwrap();
    let changes = json!({"title": "b", "timeZone": "Asia/Tokyo"});
    let occurrence = event.occurrence(id, PatchObject::from_map(changes.as_object().unwrap()));
    assert_eq!(
        json!(occurrence.unwrap()),
        json!({
            "@type": "Event", "version": "2.0", "start": "2026-01-05T12:00:00", "title": "b",
            "timeZone": "Asia/Tokyo", "recurrenceId": "2026-01-05T12:00:00",
            "recurrenceIdTimeZone": NEW_YORK,
        })
    );
}

#[test]
fn malicious_events_do_not_take_forever() {
    let secondly = json!([{"frequency": "secondly"}]);
    check(
        json!({
            "version": "1.0", "start": "2026-01-05T12:00:00",
            "recurrenceRules": secondly, "excludedRecurrenceRules": secondly,
        }),
        &[],
    );
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

    /// Compares the occurrences with a much simpler definition of them.
    #[test]
    fn instances_agree_with_their_definition(
        overrides in prop::collection::btree_map(-3..25_i64, prop::option::of(-100..100_i64), 0..6),
    ) {
        let base: jiff::civil::DateTime = "2026-06-10T00:00".parse().unwrap();
        let time = |index: i64, hours: i64| {
            let time = base + jiff::Span::new().hours(5 * index + hours);
            time.strftime("%Y-%m-%dT%H:%M:%S").to_string()
        };
        let mut changes = json!({});
        let mut expected = Vec::new();
        for index in -3..25 {
            let id = time(index, 0);
            match overrides.get(&index) {
                Some(None) => changes[&id] = json!({"excluded": true}),
                Some(&Some(hours)) => {
                    let start = time(index, hours);
                    changes[&id] = json!({ "start": start });
                    expected.push((start, id));
                }
                None if (0..20).contains(&index) => expected.push((id.clone(), id)),
                None => {}
            }
        }
        expected.sort();

        let event = event(json!({
            "start": time(0, 0),
            "recurrenceRule": {"frequency": "hourly", "interval": 5, "count": 20},
            "recurrenceOverrides": changes,
        }));
        let instances = event.instances(|_| None::<Utc>).unwrap();
        let mut actual: Vec<_> = instances
            .map(|instance| {
                let id: DateTime<Local> = instance.id;
                if let Some(recurrence_id) = instance.event.get::<RecurrenceId>().unwrap() {
                    assert_eq!(recurrence_id, id);
                }
                (instance.start.local().to_string(), id.to_string())
            })
            .collect();
        prop_assert!(actual.is_sorted_by_key(|(start, _)| start.clone()));
        actual.sort();
        prop_assert_eq!(actual, expected);
    }
}
