# `jscalendar`

A data model for JSCalendar ([RFC 8984](https://www.rfc-editor.org/rfc/rfc8984)), with conversions to and
from JSON which are independent of any particular JSON library.

# Features

- `serde_json` (off by default): implements the necessary traits for `serde_json::Value`.

# Known issues

- Parts of a recurrence rule which are not permitted in combination with its frequency, such as
  `byMonthDay` in a weekly rule, are discarded without an error.
