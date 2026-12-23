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

A data model for JSCalendar 2.0 and 1.0 (RFC 8984), built on `serde_json`. Like `calico`, it only interprets values when they are read, and never discards data that it does not understand.

## Development

The development environment is provided by [devenv](https://devenv.sh). It includes the Rust toolchain, and is entered with `devenv shell`, or automatically if you use [direnv](https://direnv.net) and have run `direnv allow`.

- `just test` runs the tests.
- `just ics-corpus-test` downloads a collection of real calendars, and runs the tests which use them.
