//! The types of property and parameter values.
//!
//! Those which are shared with other calendar formats are re-exported from `calendar-types`.
//!
//! A few of the shared types can represent more than iCalendar can. In particular, there is no
//! syntax for fractions of a second, so they are discarded on writing.

mod object;
mod rrule;
mod set;
mod time;
mod wire;

use std::{borrow::Cow, num::NonZero};

use dizzy::DstNewtype;

pub use calendar_types::{
    css::Css3Color,
    duration::{Duration, ExactDuration, NominalDuration, SignedDuration},
    primitive::Sign,
    request_status::{Class as StatusClass, RequestStatus, StatusCode},
    set::{Method, Percent, Priority, PriorityClass, Token},
    string::{InvalidNameError, LanguageTag, Name},
    time::{
        Date, DateTime, DateTimeOrDate, Day, Hour, IsoWeek, Local, Minute, Month, NonLeapSecond,
        Second, Time, TimeFormat, Utc, UtcOffset, Weekday, Year,
    },
};
pub use object::{FormatType, FormatTypeBuf, Geo, InvalidFormatTypeError};
pub use set::{
    AlarmAction, CalendarUserType, ClassValue, DisplayType, FeatureType, FreeBusyType, Gregorian,
    ParticipantType, ParticipationRole, ParticipationStatus, ProximityValue, RelationshipType,
    ResourceType, Status, ThisAndFuture, TimeTransparency, TriggerRelation, Version,
};
pub use time::{ExDateSeq, Period, RDateSeq, TriggerValue};

/// An integer (RFC 5545 §3.3.8).
pub type Integer = i32;

/// A positive integer.
pub type PositiveInteger = NonZero<u32>;

pub use calendar_types::zone;

/// Recurrence rules (RFC 5545 §3.3.10).
pub mod recurrence {
    pub use calendar_types::rrule::{weekday_num_set::*, *};
}

pub(crate) use wire::{WireValue, comma_separated, date, date_time, parse_all, period};

/// A URI (RFC 5545 §3.3.13) or calendar user address (RFC 5545 §3.3.3).
///
/// The syntax is not checked, since things which are not URIs commonly occur in their place. For
/// example, alarms written by Apple software refer to sounds by a bare name such as `Basso`.
#[derive(PartialEq, Eq, PartialOrd, Ord, Hash, DstNewtype)]
#[dizzy(invariant = dizzy::trivial, error = std::convert::Infallible)]
#[dizzy(constructor = new_infallible)]
#[dizzy(getter = const as_inner)]
#[dizzy(derive(Debug, CloneBoxed, IntoBoxed))]
#[repr(transparent)]
pub struct Uri(str);

/// A unique identifier (RFC 5545 §3.8.4.7).
#[derive(PartialEq, Eq, PartialOrd, Ord, Hash, DstNewtype)]
#[dizzy(invariant = dizzy::trivial, error = std::convert::Infallible)]
#[dizzy(constructor = new_infallible)]
#[dizzy(getter = const as_inner)]
#[dizzy(derive(Debug, CloneBoxed, IntoBoxed))]
#[repr(transparent)]
pub struct Uid(str);

macro_rules! impl_str_newtype {
    ($($ty:ident),+) => {$(
        impl $ty {
            /// Wraps a string.
            pub fn new(s: &str) -> &Self {
                match Self::new_infallible(s) {
                    Ok(value) => value,
                    Err(error) => match error {},
                }
            }

            /// Returns the underlying string.
            pub const fn as_str(&self) -> &str {
                self.as_inner()
            }

            pub(crate) fn from_cow(s: Cow<'_, str>) -> Cow<'_, Self> {
                match s {
                    Cow::Borrowed(s) => Cow::Borrowed(Self::new(s)),
                    Cow::Owned(s) => Cow::Owned(Self::new(&s).into()),
                }
            }
        }

        impl ToOwned for $ty {
            type Owned = Box<Self>;

            fn to_owned(&self) -> Self::Owned {
                self.into()
            }
        }

        impl std::fmt::Display for $ty {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    )+};
}

impl_str_newtype!(Uri, Uid);

/// A URI or inline binary data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attachment<'t> {
    /// A reference to the content.
    Uri(Cow<'t, Uri>),
    /// The content itself.
    Binary(Vec<u8>),
}

/// The value of `STRUCTURED-DATA` (RFC 9073 §6.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StructuredData<'t> {
    /// Inline textual data.
    Text(Cow<'t, str>),
    /// Inline binary data.
    Binary(Vec<u8>),
    /// A reference to the data.
    Uri(Cow<'t, Uri>),
}

/// The value of `STYLED-DESCRIPTION` (RFC 9073 §6.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StyledDescription<'t> {
    /// An inline description.
    Text(Cow<'t, str>),
    /// A reference to the description.
    Uri(Cow<'t, Uri>),
    /// A description of some other type.
    Other {
        /// The value type.
        value_type: Cow<'t, str>,
        /// The description, interpreted as text.
        value: Cow<'t, str>,
    },
}

/// Constructs a [`Date`] from input of the form `yyyy;MM;dd`. Panics if the date is invalid.
#[macro_export]
macro_rules! date {
    ($year:expr; $month:expr; $day:expr) => {
        $crate::value::Date::new(
            $crate::value::Year::new($year).unwrap(),
            $crate::value::Month::new($month).unwrap(),
            $crate::value::Day::new($day).unwrap(),
        )
        .unwrap()
    };
}

/// Constructs a [`Time`] from input of the form `hh;mm;ss`. Panics if the time is invalid.
#[macro_export]
macro_rules! time {
    ($hour:expr; $minute:expr; $second:expr) => {
        $crate::value::Time::new(
            $crate::value::Hour::new($hour).unwrap(),
            $crate::value::Minute::new($minute).unwrap(),
            $crate::value::Second::new($second).unwrap(),
            None,
        )
        .unwrap()
    };
}
