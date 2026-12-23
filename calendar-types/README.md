# `calendar-types`

Types shared by the calendar formats iCalendar ([RFC 5545](https://www.rfc-editor.org/rfc/rfc5545)) and
JSCalendar ([RFC 8984](https://www.rfc-editor.org/rfc/rfc8984)), independently of how they are written
in either format:

- dates, times, durations, and offsets from UTC;
- recurrence rules, and their expansion into dates and times;
- time zones, including those which are defined by a calendar itself; and
- enumerations and restricted strings.

This crate does not read or write anything. For that, see [`calico`](https://docs.rs/calico) and
[`jscalendar`](https://docs.rs/jscalendar).

# Features

- `jiff` (off by default): allows the time zones of [`jiff`](https://docs.rs/jiff) to be used.
