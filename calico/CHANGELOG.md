# Changelog

## 0.6.2

### Added

- Conversions from references to `FormatType` into `Cow`.

### Changed

- Converting `&FormatTypeBuf` into `Cow` borrows the value, rather than cloning it.

### Fixed

- `dizzy` is updated to 0.3.0, since the earlier versions were yanked for being unsound. This crate did
  not use the affected features.

## 0.6.1

### Added

- `ViewMut::update` modifies the value of a property and keeps its parameters. By contrast, `set`
  replaces the entire property, so setting a `DTSTART` to its own value removes its time zone.
- `Component::of` creates a component of a known kind, e.g. `Component::of::<Event>()`.
- `Document::calendars` iterates over the calendars of a document.

## 0.6.0

This is effectively a new crate. Documents are now kept as a tree of components and uninterpreted
properties, whose values are interpreted when they are read. Code using earlier versions has to be
rewritten; the README is the best place to start.

### Added

- Every property, parameter, and component is preserved, including those which are malformed or unknown.
- Errors are confined to a single property, and have line numbers.
- `Series::instances` determines when events, to-dos, and journal entries take place. This accounts for
  recurrence rules, additional and excluded dates, and changes to individual instances.
- `View::time_zones` evaluates the time zones which a calendar defines.
- `Document::validate` finds violations of the specifications, and `View::validate_message` those of
  scheduling messages (RFC 5546).
- `View::check` checks that a component can be read, so that reading it cannot fail.
- `View::get_lenient` reads timestamps which should be in UTC, but are not.
- Recurrence rules in calendar systems other than the Gregorian (RFC 7529) can be read and written.
- The `bytes` feature, for parsing `bytes::Bytes` without copying.
- The `jiff` feature, for using the time zones of `jiff`.

### Changed

- Folded lines are read in place, so very little is copied while parsing.
- `rfc5545-types` is no longer a dependency. Its types are now found in `calico::value`.
- The minimum supported version of Rust is 1.89.

### Removed

- The previous data model, parser, and serializer, including the parsers of individual values.
- The `parse-calendar` binary, the `text!` and `utc_offset!` macros, and the `memchr` feature.

### Fixed

- `FREQ=DAILY;COUNT=` was read as a rule which repeats forever.
- Fractions of a second, and durations combining weeks with other units, were written even though
  iCalendar has no syntax for them.
