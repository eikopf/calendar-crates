A collection of crates for working with calendar data formats, primarily iCalendar (RFC 5545) and JSCalendar (RFC 8984).

## Crates

### `calendar-types`

Types shared by the other crates, independently of how they are written in either format. These include

- Dates, times, durations, and offsets from UTC.
- Recurrence rules, with efficient sets for their parts.
- Strings with some restriction on their content (e.g. URIs and language tags).
- Extensible enumerations.

### `calico`

A parser, printer, and data model for iCalendar (RFC 5545), including RFC 7986, RFC 9073, and RFC 9074. Strongly typed, but tolerant of real-world calendars, and never discards data that it does not understand.

### `jscalendar`

A parser-agnostic implementation of JSCalendar (RFC 8984) with optional serde_json support.
