# Changelog

## 0.3.0

This is effectively a new crate, which supports version 2.0 of JSCalendar as well as version 1.0
(RFC 8984). Objects are now kept as JSON, and their properties are interpreted when they are read. Code
using earlier versions has to be rewritten; the README is the best place to start.

### Added

- Every property is preserved, including those which are malformed or unknown.
- Errors are confined to a single property, and have a path.
- `Object::instances` determines when events take place.
- `PatchObject::apply` applies patches, and `Object::occurrence` those for a single occurrence.
- `Object::validate` finds violations of the specification.
- `Object::time_zones` evaluates the time zones defined by objects of version 1.0.
- Objects can be used with `serde`.
- The `jiff` feature, for using the time zones of `jiff`.

### Changed

- `serde_json` is always used to represent JSON, and is part of the public API. The `serde_json` feature
  has been removed.

### Removed

- The previous data model, the traits which abstracted over JSON libraries, and the parsers of dates and
  durations.

### Fixed

- Parts of a recurrence rule which are not permitted in combination with its frequency, such as
  `byMonthDay` in a weekly rule, were discarded. They are now errors.

## 0.2.0

### Changed

- The `byMonth` property of recurrence rules is read and written as strings, as RFC 8984 requires.
  Previously, only numbers were accepted, so JSON written by version 0.1.0 which contains `byMonth`
  cannot be read.
- Recurrence rules use the types of `calendar-types` for hours, minutes, seconds, and days, and
  `rfc5545-types` is no longer a dependency.
- The minimum supported version of Rust is 1.89.

### Fixed

- The `rscale` and `skip` properties of recurrence rules were ignored, so that rules in other calendar
  systems were treated as Gregorian.

### Known issues

- Parts of a recurrence rule which are not permitted in combination with its frequency, such as
  `byMonthDay` in a weekly rule, are discarded without an error.
