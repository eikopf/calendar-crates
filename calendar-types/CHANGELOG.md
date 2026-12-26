# Changelog

## 0.2.1

### Added

- Conversions from references to `Uid` and `Uri` into `Cow`.

### Changed

- Converting `&UidBuf` and `&UriBuf` into `Cow` borrows the value, rather than cloning it.

### Fixed

- `dizzy` is updated to 0.3.0, since the earlier versions were yanked for being unsound. This crate did
  not use the affected features.

## 0.2.0

This release takes over from `rfc5545-types`, which is deprecated.

### Added

- `rrule`: recurrence rules, formerly in `rfc5545-types`. They now use the types of `time` for hours,
  minutes, seconds, and days, and can be in calendar systems other than the Gregorian (RFC 7529).
- Expansion of recurrence rules into dates and times with `RRule::occurrences` and `RRule::dates`, or in
  a time zone with `RRule::occurrences_in`. Only rules in the Gregorian calendar can be expanded.
- `zone`: the `TimeZone` trait, and `CustomTimeZone` for those which are defined by a calendar.
- The `jiff` feature, which implements `TimeZone` for the time zones of `jiff`.
- `request_status`, `UtcOffset`, `DateTimeOrDate`, `Method`, `Percent`, and `Priority`, formerly in
  `rfc5545-types`.
- `string::Name`, for the names of components, properties, and extensions.
- Arithmetic with `DateTime::add_seconds` and `DateTime::seconds_since`, and `Date::weekday`.

### Changed

- The minimum supported version of Rust is 1.89.
