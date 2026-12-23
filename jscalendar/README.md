# `jscalendar`

`jscalendar` is a data model for JSCalendar, a representation of calendar data in JSON. It supports

- [version 2.0](https://datatracker.ietf.org/doc/draft-ietf-calext-jscalendarbis/), which is about to
  be published as an RFC; and
- version 1.0, i.e. [RFC 8984](https://www.rfc-editor.org/rfc/rfc8984).

An `Object<Event>` is a JSON object as provided by [`serde_json`](https://docs.rs/serde_json), whose
properties are only interpreted when they are read. Hence

- a malformed property affects nothing but itself, and can be handled or ignored as you see fit; and
- properties which are unknown or malformed are preserved.

# Usage

```rust
use jscalendar::{
    Object,
    object::{Event, Location},
    property::{Locations, Name, Start, Title, Updated},
    value::Id,
};

let mut event = Object::<Event>::parse(r#"{
    "@type": "Event",
    "version": "2.0",
    "uid": "1",
    "updated": "yesterday",
    "title": "Lunch",
    "start": "2026-01-05T12:00:00",
    "timeZone": "Europe/Zurich",
    "locations": {"a": {"name": "Zurich"}},
    "example.com:rating": 5
}"#)?;

assert_eq!(event.get::<Title>()?, Some("Lunch"));
for location in event.get::<Locations>()?.unwrap().values() {
    assert_eq!(location.get::<Name>()?, Some("Zurich"));
}

// Mandatory properties can be read without having to consider their absence.
assert_eq!(event.require::<Start>()?.to_string(), "2026-01-05T12:00:00");

// Errors are confined to a single property.
let error = event.require::<Updated>().unwrap_err();
assert_eq!(
    error.to_string(),
    r#"invalid updated: expected a date and time in UTC such as "2026-01-31T12:00:00Z""#,
);

// Only what is modified changes.
event.set::<Title>("Dinner");
event.update::<Start>(|start| *start = start.add_seconds(7 * 60 * 60))?;

let mut location = Object::<Location>::new();
location.set::<Name>("Bern");
event.get_or_insert::<Locations>()?.insert(Id::new("b")?, location);

assert_eq!(event.as_map()["start"], "2026-01-05T19:00:00");
assert_eq!(event.as_map()["updated"], "yesterday");
assert_eq!(event.as_map()["example.com:rating"], 5);
# Ok::<(), Box<dyn std::error::Error>>(())
```

Which properties may be read from which objects is checked at compile time. Properties can also be
defined outside of this crate; see the documentation of `property`.

# When events take place

`Object::instances` iterates over the occurrences of an event. This accounts for recurrence rules, and
for changes to individual occurrences.

```rust
use jscalendar::{Object, object::Event, property::Title, value::Utc};

let event = Object::<Event>::parse(r#"{
    "@type": "Event",
    "version": "2.0",
    "title": "Lunch",
    "start": "2026-01-05T12:00:00",
    "recurrenceRule": {"frequency": "daily", "count": 3},
    "recurrenceOverrides": {
        "2026-01-06T12:00:00": {"excluded": true},
        "2026-01-07T12:00:00": {"title": "Late lunch", "start": "2026-01-07T14:00:00"}
    }
}"#)?;

// This event is not relative to a time zone, so there is no need to provide any.
let mut occurrences = Vec::new();
for instance in event.instances(|_| None::<Utc>)? {
    // This is the event with any changes applied.
    let title = instance.event.get::<Title>()?.unwrap_or_default();
    occurrences.push(format!("{} {title}", instance.start.local()));
}
assert_eq!(occurrences, ["2026-01-05T12:00:00 Lunch", "2026-01-07T14:00:00 Late lunch"]);
# Ok::<(), Box<dyn std::error::Error>>(())
```

# Validation

`Object::validate` returns every way in which an object does not conform to the version of JSCalendar
which it declares, including those of nested objects.

```rust
use jscalendar::{Object, object::Event};

let event = Object::<Event>::parse(r#"{
    "@type": "Event",
    "version": "2.0",
    "uid": "1",
    "updated": "2026-01-01T00:00:00Z",
    "start": "2026-01-05T12:00:00",
    "endTimeZone": "Asia/Tokyo",
    "participants": {"a": {"name": 5}}
}"#)?;

let violations: Vec<_> = event.validate().iter().map(ToString::to_string).collect();
assert_eq!(violations, [
    "participants/a/name: expected a string, not a number",
    "endTimeZone: this requires timeZone",
]);
# Ok::<(), Box<dyn std::error::Error>>(())
```

# Versions

An object which does not declare a `version` conforms to version 1.0. The same types are used for both
versions, and the properties which only exist in version 1.0 are found in `property::v1`. This is also
where to find those which version 2.0 reserves for extensions, such as JMAP for Calendars.

Where the versions differ in how a value is written, both can be read, and version 2.0 is written.
Objects are not converted between versions.

# Features

- `jiff` (off by default): allows the time zones of [`jiff`](https://docs.rs/jiff) to be used.

# Scope

Recurrence rules can be read and written in any calendar system, but only be expanded in the Gregorian
calendar. The occurrences of tasks are not determined.

This crate does not convert to or from iCalendar. For iCalendar itself, see
[`calico`](https://docs.rs/calico).
