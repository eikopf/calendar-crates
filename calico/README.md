# `calico`

`calico` is a parser, printer, and data model for iCalendar.

It is strongly typed, but designed for calendars as they occur in practice. A document is kept as a
tree of components and uninterpreted properties, and values are only interpreted when they are
read. Hence

- a malformed property affects nothing but itself, and can be handled or ignored as you see fit;
- unknown components, properties, and parameters are preserved, as are malformed ones; and
- very little is copied, since properties borrow from the source until they are modified.

# Usage

```rust
use calico::{
    Document,
    component::{Calendar, Event},
    param::TzId,
    property::{DtStamp, DtStart, Summary},
    value::DateTimeOrDate,
};

let source = b"BEGIN:VCALENDAR\r\n\
    VERSION:2.0\r\n\
    PRODID:-//Example//EN\r\n\
    BEGIN:VEVENT\r\n\
    UID:1\r\n\
    DTSTAMP:yesterday\r\n\
    DTSTART;TZID=Europe/Zurich:20260101T090000\r\n\
    SUMMARY:New Year\r\n\
    END:VEVENT\r\n\
    END:VCALENDAR\r\n";

let mut document = Document::parse(source)?;
let calendar = document.calendars().next().unwrap();
let event = calendar.children::<Event>().next().unwrap();

assert_eq!(event.get::<Summary>()?.unwrap().value, "New Year");

// Parameters are read from the property that a value came from.
let start = event.get::<DtStart>()?.unwrap();
assert_eq!(start.property.param::<TzId>()?.unwrap(), "Europe/Zurich");

// Errors are confined to a single property.
let error = event.get::<DtStamp>().unwrap_err();
assert_eq!(
    error.to_string(),
    "line 6: invalid DTSTAMP: unexpected input at byte 0 of the value",
);

// Only what is modified changes.
let event = &mut document.components[0].components[0];
event
    .view_mut::<Event>()
    .unwrap()
    .set::<DtStart>(&DateTimeOrDate::Date(calico::date!(2026; 1; 2)));

let output = String::from_utf8(document.to_bytes())?;
assert!(output.contains("DTSTAMP:yesterday\r\nDTSTART;VALUE=DATE:20260102\r\n"));
# Ok::<(), Box<dyn std::error::Error>>(())
```

Which properties may be read from which components is checked at compile time: `event.get::<P>()`
requires `P` to occur at most once in a `VEVENT`, and `event.get_all::<P>()` requires that it may be
repeated. Both properties and parameters can be defined outside of this crate, and those whose names
are only known at runtime can be created with `Property::new` and read with `Property::read_as`.

`set` replaces an entire property, including its parameters. To modify a value but keep the likes of
`TZID` and `LANGUAGE`, use `event.update::<P>(|value| …)` instead.

# When events take place

`View::series` groups the components which describe the same event, and `Series::instances` iterates
over the times at which it takes place. This accounts for recurrence rules, additional and excluded
dates, and instances which have been changed individually.

```rust
use calico::{Document, InstanceTime, component::{Calendar, Event}};

let source = b"BEGIN:VCALENDAR
BEGIN:VEVENT
UID:1
DTSTART:20260105T090000Z
DURATION:PT1H
RRULE:FREQ=WEEKLY;COUNT=3
EXDATE:20260112T090000Z
END:VEVENT
END:VCALENDAR
";
let document = Document::parse(source)?;
let calendar = document.calendars().next().unwrap();
let zones = calendar.time_zones();

for series in calendar.series::<Event>() {
    let mut days = Vec::new();
    for instance in series.instances(|tz_id| zones.get(tz_id))? {
        // Times can also be entire days, or relative to the time zone of the observer.
        if let InstanceTime::Absolute { utc, .. } = instance.start {
            days.push(utc.date.to_string());
        }
    }
    assert_eq!(days, ["2026-01-05", "2026-01-19"]);
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

See `examples/agenda.rs` for a complete program.

# Leniency

Reading accepts a non-conforming value where it still has exactly one plausible meaning:

- The form of a date or date-time decides its type, whatever `VALUE` claims.
- Unescaped semicolons and commas in text stand for themselves, as do unknown escapes.
- Commas in a parameter which is not a list need not be quoted.
- `ENCODING=BASE64` implies `VALUE=BINARY`.
- Recurrence rules may end with a semicolon.
- The parts of a duration may be combined freely, as in `P1W2D` or `PT1H30S`.
- URIs are not checked, so for instance `ATTACH;VALUE=URI:Basso` can be read.
- Lines may end with a bare LF, and folds may occur anywhere, even within a character.

Anything that would require a guess is an error on that property. The most common case is a
timestamp such as `DTSTAMP` which is not marked as UTC. These can be read with
`View::get_lenient`, which returns a type that distinguishes UTC from local times.

What `calico` writes is always strict, although it does not alter properties which you have not.

# Validation

Parsing succeeds for many documents which do not conform to the specifications. There are three ways
to find out more:

- `Document::validate` returns every violation that it finds, with line numbers. This includes missing
  properties, unreadable or nonconforming values, and contradictions such as an event which ends
  before it starts. Rules which are merely recommended ("SHOULD") are distinguished from those which
  are mandatory ("MUST") by `Violation::level`.
- `View::validate_message` does the same for the additional requirements of scheduling messages, such as
  invitations and replies ([RFC 5546](https://www.rfc-editor.org/rfc/rfc5546)).
- `View::check` only determines whether a component can be read, i.e. whether its required properties
  are present and every property known to `calico` has a readable value. If so, it returns a
  `CheckedView`, which is read in the same way but without the possibility of failure.

```rust
use calico::{Document, component::Event, property::{Location, Uid}};

let document = Document::parse(b"BEGIN:VEVENT\nUID:1\nDTSTAMP:20260101T000000Z\n\
    LOCATION:Zurich, Switzerland\nEND:VEVENT\n")?;
let event = document.components[0].view::<Event>().unwrap();

// The comma should have been escaped, but this does not prevent the event from being read.
assert_eq!(document.components[0].validate().len(), 1);
let event = event.check().unwrap();
assert_eq!(event.require::<Uid>().value.as_str(), "1");
assert_eq!(event.get::<Location>().unwrap().value, "Zurich, Switzerland");
# Ok::<(), Box<dyn std::error::Error>>(())
```

# What is preserved

Every property keeps its name, parameters, and value byte for byte, and its position relative to its
siblings. Physical layout is not kept: output always uses CRLF and folds lines at 75 octets, blank
lines are dropped, and the properties of a component precede its subcomponents. Lines which cannot
be placed in any component are reported in `Document::skipped`.

# Features

- `bytes` (off by default): adds `Document::parse_bytes`, which parses a `bytes::Bytes` without copying
  it. The resulting document shares ownership of the source, and so has no lifetime.
- `jiff` (off by default): allows the time zones of `jiff` to be used in place of those defined by a
  calendar.

# Scope

Time zones are provided by the caller, and are usually obtained by evaluating the `VTIMEZONE`
components of the calendar with `View::time_zones`. Those of [`jiff`](https://docs.rs/jiff) can be
used instead if the `jiff` feature is enabled. `calico` does not decide between the two, i.e. it never
compares a `TZID` with the names of the IANA time zone database.

Recurrence rules can be read and written in any calendar system, but only be expanded in the
Gregorian calendar.

`calico` can check scheduling messages, but does not act on them, e.g. by applying a reply to the
event it refers to.

Typed access is provided for the components and properties of

- [RFC 5545](https://www.rfc-editor.org/rfc/rfc5545) (iCalendar),
- [RFC 7986](https://www.rfc-editor.org/rfc/rfc7986) (new properties),
- [RFC 9073](https://www.rfc-editor.org/rfc/rfc9073) (event publishing extensions), and
- [RFC 9074](https://www.rfc-editor.org/rfc/rfc9074) (alarm extensions).

[RFC 6868](https://www.rfc-editor.org/rfc/rfc6868) (parameter value encoding) is supported
throughout, as are the calendar systems of recurrence rules from
[RFC 7529](https://www.rfc-editor.org/rfc/rfc7529). Data from other extensions is preserved, and can be
accessed by defining the relevant properties.
