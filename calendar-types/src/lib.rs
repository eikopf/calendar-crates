//! Types shared by the calendar formats iCalendar ([RFC 5545]) and JSCalendar ([RFC 8984]).
//!
//! These represent concepts which are common to both formats, independently of how either of them
//! is written. In particular, this crate does not read or write anything itself; for that, see
//! [`calico`] and [`jscalendar`].
//!
//! - [`time`]: dates, times, and offsets from UTC.
//! - [`duration`]: durations, which may be nominal (e.g. a day) or exact (e.g. 24 hours).
//! - [`rrule`]: recurrence rules, and their expansion.
//! - [`zone`]: time zones, including those defined by a calendar itself.
//! - [`request_status`]: the outcomes of scheduling requests.
//! - [`string`]: strings with some restriction on their content, such as URIs.
//! - [`set`]: enumerations, and [`Token`](set::Token) for those which can be extended.
//! - [`css`]: the names of colors.
//! - [`primitive`]: the signs of numbers.
//!
//! The types which are specific to a single format are found in the crate for that format.
//!
//! [RFC 5545]: https://www.rfc-editor.org/rfc/rfc5545
//! [RFC 8984]: https://www.rfc-editor.org/rfc/rfc8984
//! [`calico`]: https://docs.rs/calico
//! [`jscalendar`]: https://docs.rs/jscalendar

pub mod css;
pub mod duration;
pub mod primitive;
pub mod request_status;
pub mod rrule;
pub mod set;
pub mod string;
pub mod time;
pub mod zone;
