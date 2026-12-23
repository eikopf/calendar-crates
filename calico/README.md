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
let calendar = document.components[0].view::<Calendar>().unwrap();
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
repeated. Both properties and parameters can be defined outside of this crate, and those whose names are only
known at runtime can be created with `Property::new` and read with `Property::read_as`.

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

# What is preserved

Every property keeps its name, parameters, and value byte for byte, and its position relative to its
siblings. Physical layout is not kept: output always uses CRLF and folds lines at 75 octets, blank
lines are dropped, and the properties of a component precede its subcomponents. Lines which cannot
be placed in any component are reported in `Document::skipped`.

# Features

- `bytes` (off by default): adds `Document::parse_bytes`, which parses a `bytes::Bytes` without copying
  it. The resulting document shares ownership of the source, and so has no lifetime.

# Scope

`calico` does not check that a document is valid as a whole, e.g. that required properties are
present. Nor does it expand recurrence rules or resolve time zones.

Typed access is provided for the components and properties of

- [RFC 5545](https://www.rfc-editor.org/rfc/rfc5545) (iCalendar),
- [RFC 7986](https://www.rfc-editor.org/rfc/rfc7986) (new properties),
- [RFC 9073](https://www.rfc-editor.org/rfc/rfc9073) (event publishing extensions), and
- [RFC 9074](https://www.rfc-editor.org/rfc/rfc9074) (alarm extensions).

[RFC 6868](https://www.rfc-editor.org/rfc/rfc6868) (parameter value encoding) is supported
throughout. Data from other extensions is preserved, and can be accessed by defining the relevant
properties.
