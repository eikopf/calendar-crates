//! Validation of whole objects.

use jscalendar::{
    Level, Object, Violation,
    object::{Event, Group, ObjectKind, v1::Task},
    property::{PropertyOf, Version},
};
use serde_json::{Value, json};

fn validate<K: ObjectKind>(value: Value) -> Vec<Violation>
where
    Version: PropertyOf<K>,
{
    Object::<K>::from_value(value).unwrap().validate()
}

/// Checks the violations caused by adding properties to a valid event.
#[track_caller]
fn check(version: &str, properties: Value, expected: &[&str]) {
    let mut event = json!({
        "@type": "Event", "version": version, "uid": "1", "updated": "2026-01-01T00:00:00Z",
        "start": "2026-01-05T12:00:00",
    });
    for (name, value) in properties.as_object().unwrap() {
        event[name] = value.clone();
    }
    let violations = validate::<Event>(event);
    let actual: Vec<_> = violations.iter().map(ToString::to_string).collect();
    assert_eq!(actual, expected, "{properties}");
}

const STRICT: &str = "the value is not strictly valid in version";

#[test]
fn examples_from_the_specifications() {
    let mut count = 0;
    for version in ["v1", "v2"] {
        let directory = format!("{}/tests/examples/{version}", env!("CARGO_MANIFEST_DIR"));
        for entry in std::fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            let value: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            let violations = match value["@type"].as_str().unwrap() {
                Event::NAME => validate::<Event>(value),
                Task::NAME => validate::<Task>(value),
                Group::NAME => validate::<Group>(value),
                kind => panic!("unexpected type: {kind}"),
            };
            assert_eq!(violations, [], "{path:?}");
            count += 1;
        }
    }
    assert_eq!(count, 20);
}

#[test]
fn mandatory_properties() {
    let missing = |value: Value| -> Vec<String> {
        let violations = match value["@type"].as_str() {
            Some("Group") => validate::<Group>(value),
            _ => validate::<Event>(value),
        };
        violations.iter().map(ToString::to_string).collect()
    };
    let expected = ["uid is missing", "updated is missing", "start is missing"];
    assert_eq!(missing(json!({"@type": "Event"})), expected);
    assert_eq!(
        missing(json!({"@type": "Event", "version": "2.0"})),
        expected
    );
    // Scheduling messages have requirements of their own.
    assert_eq!(
        missing(json!({"@type": "Event", "version": "2.0", "method": "reply"})),
        expected[..2]
    );
    assert_eq!(
        missing(json!({"@type": "Group"})),
        ["entries is missing", "uid is missing", "updated is missing"]
    );
    assert_eq!(
        missing(json!({"@type": "Group", "version": "2.0"})),
        ["entries is missing"]
    );
    check(
        "2.0",
        json!({"virtualLocations": {"a": {}}, "alerts": {"b": {"trigger": {}}}}),
        &[
            "alerts/b/trigger: offset is missing",
            "virtualLocations/a: uri is missing",
        ],
    );
}

#[test]
fn types_are_mandatory_in_version_1() {
    let link = json!({"links": {"a": {"href": "x:y"}}});
    check("2.0", link.clone(), &[]);
    check("1.0", link, &["links/a: @type is missing"]);
}

#[test]
fn properties_depend_on_the_version() {
    let rule = json!({"frequency": "daily"});
    let (old, new) = (
        json!({"recurrenceRules": [rule]}),
        json!({"recurrenceRule": rule}),
    );
    check("1.0", old.clone(), &[]);
    check("2.0", new.clone(), &[]);
    check(
        "2.0",
        old,
        &["recurrenceRules: this is not defined in version 2.0"],
    );
    check(
        "1.0",
        new.clone(),
        &["recurrenceRule: this is not defined in version 1.0"],
    );
    // Only the major version matters.
    check("2.7", new.clone(), &[]);

    let mut event = json!({
        "@type": "Event", "uid": "1", "updated": "2026-01-01T00:00:00Z",
        "start": "2026-01-05T12:00:00", "recurrenceRule": rule,
    });
    let violations = validate::<Event>(event.clone());
    assert_eq!(violations.len(), 1, "the version is 1.0 by default");
    assert_eq!(violations[0].level(), Level::Recommendation);

    // The version of an entry is that of the group.
    let group = |event: &Value| {
        validate::<Group>(json!({"@type": "Group", "version": "2.0", "entries": [event]}))
    };
    assert_eq!(group(&event), []);
    event["version"] = "2.0".into();
    assert_eq!(
        group(&event)[0].to_string(),
        "entries/0/version: this must be omitted, since it is given by the group"
    );
}

#[test]
fn values_depend_on_the_version() {
    let both = |properties: Value, v1: bool, v2: bool| {
        let name = properties
            .as_object()
            .unwrap()
            .keys()
            .next()
            .unwrap()
            .clone();
        for (version, is_valid) in [("1.0", v1), ("2.0", v2)] {
            let expected = format!("{name}: {STRICT} {version}");
            let expected = [expected.as_str()];
            check(
                version,
                properties.clone(),
                if is_valid { &[] } else { &expected },
            );
        }
    };
    both(json!({"start": "2026-01-05T12:00:00.5"}), true, false);
    both(json!({"duration": "PT1.5S"}), true, false);
    both(json!({"color": "#f80"}), true, false);
    both(json!({"color": "#ff8800"}), true, true);
    both(json!({"status": "Confirmed"}), false, false);
    both(json!({"status": "example.com:Other"}), true, true);
    both(json!({"method": "REQUEST"}), false, false);

    check("1.0", json!({"timeZone": null}), &[]);
    check(
        "2.0",
        json!({"timeZone": null}),
        &["timeZone: expected a string, not null"],
    );
    check(
        "1.0",
        json!({"title": null}),
        &["title: expected a string, not null"],
    );

    let link = |display: Value| json!({"links": {"a": {"@type": "Link", "href": "x:y", "rel": "icon", "display": display}}});
    check("1.0", link(json!("badge")), &[]);
    check("2.0", link(json!({"badge": true})), &[]);
    check(
        "2.0",
        link(json!("badge")),
        &[&format!("links/a/display: {STRICT} 2.0")],
    );
    check(
        "1.0",
        link(json!({"badge": true})),
        &[&format!("links/a/display: {STRICT} 1.0")],
    );
}

#[test]
fn names() {
    check(
        "2.0",
        json!({"future": 1, "example.com:x y": 1, "zürich.ch:é": 1, "a:b:c": 1}),
        &[],
    );
    check(
        "2.0",
        json!({"Title": "x"}),
        &["Title: this should be named title"],
    );
    for name in [
        "",
        "a b",
        "é",
        "a_b",
        ":x",
        "a:",
        "-a.com:x",
        "a..b:x",
        "a.com:x/y",
        "a.com:~",
    ] {
        let expected = match name {
            "" => "this is not a valid name".to_owned(),
            name => format!("{name}: this is not a valid name"),
        };
        check("2.0", json!({ name: 1 }), &[&expected]);
    }
}

#[test]
fn nested_objects_are_checked() {
    check(
        "2.0",
        json!({
            "participants": {"a": {"links": {"b": {"href": 1}}}},
            "recurrenceRule": {"frequency": "weekly", "byMonthDay": [1]},
        }),
        &[
            "participants/a/links/b/href: expected a string, not a number",
            "recurrenceRule/byMonthDay: not permitted in combination with the frequency of the rule",
        ],
    );
    check(
        "2.0",
        json!({"locations": {"a": 1}}),
        &["locations/a: expected an object, not a number"],
    );
}

#[test]
fn combinations_of_properties() {
    check(
        "2.0",
        json!({"endTimeZone": "Asia/Tokyo"}),
        &["endTimeZone: this requires timeZone"],
    );
    check(
        "2.0",
        json!({"recurrenceIdTimeZone": "x"}),
        &["recurrenceIdTimeZone: this requires recurrenceId"],
    );
    check(
        "2.0",
        json!({"recurrenceId": "2026-01-05T12:00:00", "recurrenceRule": {"frequency": "daily"}}),
        &["recurrenceRule: this cannot be combined with recurrenceId"],
    );
    check(
        "2.0",
        json!({"locations": {"a": {}}}),
        &["locations/a: this must be an object with at least one property"],
    );
    check(
        "2.0",
        json!({"locations": {"a": {"name": "x", "links": {}}}}),
        &["locations/a/links: this must be omitted rather than being empty"],
    );
    let link = json!({"links": {"a": {"href": "x:y", "display": {"badge": true}}}});
    check(
        "2.0",
        link,
        &["links/a/display: this requires rel to be \"icon\""],
    );
}

#[test]
fn main_locations() {
    let locations = |main: &str| json!({"locations": {"a": {"name": "x"}, "b": {"coordinates": "geo:1,2"}}, "mainLocationId": main});
    check("2.0", locations("a"), &[]);
    let expected = "mainLocationId: this must be the key of a location which has a name";
    check("2.0", locations("b"), &[expected]);
    check("2.0", locations("c"), &[expected]);
    check(
        "2.0",
        json!({"mainLocationId": "a"}),
        &["mainLocationId: this requires locations"],
    );
}

#[test]
fn scheduling() {
    let address = "mailto:a@example.com";
    let participants = json!({"a": {"calendarAddress": address, "role": "chair"}});
    check(
        "2.0",
        json!({"participants": participants, "organizerCalendarAddress": address}),
        &[],
    );
    check(
        "2.0",
        json!({ "participants": participants }),
        &["participants: this requires organizerCalendarAddress"],
    );
    check(
        "2.0",
        json!({"organizerCalendarAddress": address, "participants": {"a": {"role": "chair"}}}),
        &[
            "participants/a/role: this requires calendarAddress",
            "organizerCalendarAddress: this requires a participant with a calendarAddress",
        ],
    );
    check(
        "2.0",
        json!({"sentBy": "a@b.c"}),
        &["sentBy: this requires organizerCalendarAddress"],
    );
}

#[test]
fn alerts_are_related_to_each_other() {
    let alerts = |other: &str| {
        json!({"alerts": {
            "a": {"trigger": {"offset": "PT0S"}},
            "b": {
                "trigger": {"@type": "AbsoluteTrigger", "when": "2026-01-01T00:00:00Z"},
                "relatedTo": { other: {"relation": {"snooze": true}} },
            },
        }})
    };
    check("2.0", alerts("a"), &[]);
    check(
        "2.0",
        alerts("c"),
        &["alerts/b/relatedTo/c: this must be the key of another alert"],
    );
}

#[test]
fn overrides() {
    let changes = |changes: Value| {
        json!({
            "title": 5,
            "recurrenceRule": {"frequency": "daily"},
            "recurrenceOverrides": {"2026-01-06T12:00:00": changes},
        })
    };
    // Violations are not repeated for every occurrence.
    let known = "title: expected a string, not a number";
    let check = |value: Value, expected: &str| {
        let expected = format!("recurrenceOverrides/2026-01-06T12:00:00{expected}");
        check("2.0", changes(value), &[known, &expected]);
    };
    self::check("2.0", changes(json!({"duration": "PT5M"})), &[known]);
    self::check("2.0", changes(json!({"excluded": true})), &[known]);
    check(
        json!({"excluded": true, "duration": "PT5M"}),
        ": this must be nothing but {\"excluded\": true}, since the occurrence is excluded",
    );
    check(
        json!({"duration": 5}),
        "/duration: expected a string, not a number",
    );
    check(
        json!({"locations/a": {}}),
        "/locations/a: there is nothing with this path",
    );
    check(
        json!({"uid": "2"}),
        "/uid: this property cannot be changed for individual occurrences",
    );
    // Mandatory properties cannot be removed.
    check(json!({"updated": null}), ": updated is missing");
}
