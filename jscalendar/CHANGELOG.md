# Changelog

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
