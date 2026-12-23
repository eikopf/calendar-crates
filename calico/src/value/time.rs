//! Date and time values which are specific to iCalendar.

use super::{Date, DateTime, Duration, SignedDuration, TimeFormat, Utc};

/// A period of time (RFC 5545 §3.3.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period<M = TimeFormat> {
    /// A period defined by explicit start and end datetimes.
    Explicit {
        /// The start of the period.
        start: DateTime<M>,
        /// The end of the period.
        end: DateTime<M>,
    },
    /// A period defined by a start datetime and a duration.
    Start {
        /// The start of the period.
        start: DateTime<M>,
        /// The duration of the period.
        duration: Duration,
    },
}

/// A homogeneous sequence of RDATE values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RDateSeq<M = TimeFormat> {
    /// Dates with times.
    DateTime(Vec<DateTime<M>>),
    /// Dates.
    Date(Vec<Date>),
    /// Periods.
    Period(Vec<Period<M>>),
}

/// A homogeneous sequence of EXDATE values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExDateSeq<M = TimeFormat> {
    /// Dates with times.
    DateTime(Vec<DateTime<M>>),
    /// Dates.
    Date(Vec<Date>),
}

/// The value of a TRIGGER property (RFC 5545 §3.8.6.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerValue {
    /// A duration offset relative to the event start or end.
    Duration(SignedDuration),
    /// An absolute UTC datetime.
    DateTime(DateTime<Utc>),
}
