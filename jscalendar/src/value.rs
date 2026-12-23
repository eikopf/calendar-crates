//! The types of property values.
//!
//! Those which are shared with other calendar formats are re-exported from `calendar-types`.

use std::{fmt, str::FromStr};

use ref_cast::{RefCastCustom, ref_cast_custom};
use strum::{Display, EnumString};

pub use calendar_types::{
    css::Css3Color,
    duration::{Duration, ExactDuration, NominalDuration, SignedDuration},
    primitive::Sign,
    rrule,
    set::{LinkRelation, LocationType, Method, Percent, Priority},
    string::{LanguageTag, Uid, Uri},
    time::{
        Date, DateTime, Day, Hour, Local, Minute, Month, Second, Time, Utc, UtcOffset, Weekday,
        Year,
    },
    zone,
};

/// A value which is usually one of a few which are known, but may be any other string.
///
/// Vendors may define their own values, which start with a domain name and a colon.
pub type Token<T> = calendar_types::set::Token<T, Box<str>>;

macro_rules! string_types {
    ($(
        $(#[$meta:meta])*
        $name:ident($check:expr), $error:ident($expected:literal);
    )+) => {$(
        $(#[$meta])*
        #[derive(PartialEq, Eq, PartialOrd, Ord, Hash, RefCastCustom)]
        #[repr(transparent)]
        pub struct $name(str);

        #[doc = concat!("A string is not a valid [`", stringify!($name), "`].")]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
        #[error("expected {}", $expected)]
        pub struct $error;

        impl $name {
            pub(crate) const EXPECTED: &'static str = $expected;

            #[ref_cast_custom]
            fn cast(text: &str) -> &Self;

            /// Converts a string, checking that it is valid.
            pub fn new(text: &str) -> Result<&Self, $error> {
                let is_valid: fn(&str) -> bool = $check;
                is_valid(text).then(|| Self::cast(text)).ok_or($error)
            }

            /// The underlying string.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Debug::fmt(&self.0, f)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    )+};
}

string_types! {
    /// An identifier which is unique within some map (§1.5.1).
    Id(|text| {
        let is_valid = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
        (1..=255).contains(&text.len()) && text.bytes().all(is_valid)
    }), InvalidIdError("between 1 and 255 letters, digits, hyphens, or underscores");
    /// An email address (§1.6.3).
    ///
    /// This only checks that there is a local part and a domain, and that there is no whitespace
    /// outside of quotes.
    EmailAddress(|text| {
        let Some((local, domain)) = text.rsplit_once('@') else {
            return false;
        };
        let is_quoted = local.len() > 2 && local.starts_with('"') && local.ends_with('"');
        let is_plain = |part: &str| !part.is_empty() && !part.contains(['@', ' ', '\t', '<', '>']);
        (is_quoted || is_plain(local)) && is_plain(domain)
    }), InvalidEmailAddressError("an email address");
    /// A media type, which may have parameters (RFC 6838).
    MediaType(|text| {
        let essence = text.split(';').next().unwrap_or_default().trim_end();
        let is_name = |part: &str| {
            let is_valid = |b: u8| b.is_ascii_alphanumeric() || b"!#$&-^_.+".contains(&b);
            !part.is_empty() && part.bytes().all(is_valid)
        };
        essence.split_once('/').is_some_and(|(a, b)| is_name(a) && is_name(b))
    }), InvalidMediaTypeError("a media type such as \"text/plain\"");
    /// A `geo:` URI, which describes a physical location (RFC 5870).
    GeoUri(|text| {
        let Some((scheme, rest)) = text.split_once(':') else {
            return false;
        };
        let coordinates = rest.split(';').next().unwrap_or_default().split(',');
        let coordinates: Option<Vec<f64>> = coordinates.map(|number| number.parse().ok()).collect();
        scheme.eq_ignore_ascii_case("geo")
            && coordinates.is_some_and(|numbers| (2..=3).contains(&numbers.len()))
    }), InvalidGeoUriError("a URI such as \"geo:47.37,8.54\"");
}

impl GeoUri {
    /// The latitude and longitude.
    pub fn coordinates(&self) -> (f64, f64) {
        let coordinates = self.0.split([':', ';']).nth(1).unwrap_or_default();
        let mut numbers = coordinates
            .split(',')
            .map(|number| number.parse().unwrap_or_default());
        let mut next = || numbers.next().unwrap_or_default();
        (next(), next())
    }
}

/// A version of JSCalendar (§1.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    /// This differs between versions which are not compatible.
    pub major: u32,
    /// This increases when a version is extended.
    pub minor: u32,
}

impl Version {
    /// Version 1.0, i.e. RFC 8984.
    pub const V1: Self = Self { major: 1, minor: 0 };
    /// Version 2.0.
    pub const V2: Self = Self { major: 2, minor: 0 };
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// A color, which is either named or given by its components.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Color {
    /// A color with a name.
    Css(Css3Color),
    /// The red, green, and blue components of a color.
    Rgb(u8, u8, u8),
}

/// A string is not a valid [`Color`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("expected the name of a color, or its components such as \"#ff8000\"")]
pub struct InvalidColorError;

impl FromStr for Color {
    type Err = InvalidColorError;

    /// Names are not case-sensitive. Colors with three digits, such as `#f80`, are only valid in
    /// version 1.0.
    fn from_str(text: &str) -> Result<Self, InvalidColorError> {
        let Some(digits) = text.strip_prefix('#') else {
            let name = text.parse().map_err(|_| InvalidColorError)?;
            return Ok(Self::Css(name));
        };
        let digits: Option<Vec<u8>> = digits
            .chars()
            .map(|c| c.to_digit(16).map(|digit| digit as u8))
            .collect();
        match digits.as_deref() {
            Some(&[r, g, b]) => Ok(Self::Rgb(17 * r, 17 * g, 17 * b)),
            Some(&[a, b, c, d, e, f]) => Ok(Self::Rgb(16 * a + b, 16 * c + d, 16 * e + f)),
            _ => Err(InvalidColorError),
        }
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Css(name) => fmt::Display::fmt(name, f),
            Self::Rgb(r, g, b) => write!(f, "#{r:02x}{g:02x}{b:02x}"),
        }
    }
}

/// A value which may appear in the `relation` field of a `Relation` object (§1.5.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive, serialize_all = "lowercase")]
pub enum RelationValue {
    /// The first object in a series.
    First,
    /// The next object in a series.
    Next,
    /// A child of the referencing object.
    Child,
    /// A parent of the referencing object.
    Parent,
    /// An alert which is snoozed by the referencing alert. This only exists in version 2.0.
    Snooze,
}

/// The intended purpose of a link to an image (§1.5.11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive, serialize_all = "lowercase")]
pub enum DisplayPurpose {
    /// A small icon or badge.
    Badge,
    /// A banner or header graphic.
    Graphic,
    /// The full-size image.
    FullSize,
    /// A reduced-size preview.
    Thumbnail,
}

/// A free/busy status (§3.4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive, serialize_all = "lowercase")]
pub enum FreeBusyStatus {
    /// The user is available during this time.
    Free,
    /// The user is not available during this time.
    Busy,
}

/// A privacy level (§3.4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive, serialize_all = "lowercase")]
pub enum Privacy {
    /// The object is fully visible.
    Public,
    /// Only time and basic metadata are visible.
    Private,
    /// The object is completely hidden.
    Secret,
}

/// An event status (§4.1.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive, serialize_all = "lowercase")]
pub enum EventStatus {
    /// The event is definite.
    Confirmed,
    /// The event has been cancelled.
    Cancelled,
    /// The event is tentative.
    Tentative,
}

/// A task progress status (RFC 8984 §5.2.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive, serialize_all = "lowercase")]
pub enum TaskProgress {
    /// The task has not been started.
    #[strum(serialize = "needs-action")]
    NeedsAction,
    /// The task is in progress.
    #[strum(serialize = "in-process")]
    InProcess,
    /// The task is finished.
    Completed,
    /// The task has been cancelled.
    Cancelled,
}

/// A feature supported by a virtual location (§3.2.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive, serialize_all = "lowercase")]
pub enum VirtualLocationFeature {
    /// Audio conferencing.
    Audio,
    /// Text chat.
    Chat,
    /// A data feed (e.g. webinar).
    Feed,
    /// Moderator access.
    Moderator,
    /// Phone conferencing.
    Phone,
    /// Screen sharing.
    Screen,
    /// Video conferencing.
    Video,
}

/// The kind of a participant (§3.4.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive, serialize_all = "lowercase")]
pub enum ParticipantKind {
    /// A single person.
    Individual,
    /// A group of people.
    Group,
    /// A physical location.
    Location,
    /// A schedulable resource (e.g. a projector).
    Resource,
}

/// The role of a participant (§3.4.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive, serialize_all = "lowercase")]
pub enum ParticipantRole {
    /// The participant is in charge of the object when it occurs.
    Chair,
    /// The participation of the participant is required. This only exists in version 2.0.
    Required,
    /// The participation of the participant is optional.
    Optional,
    /// The participant is not expected to participate.
    Informational,
    /// The participant is an owner of the object. This only exists in version 1.0, and is replaced by
    /// [`IsOwner`](crate::property::IsOwner).
    Owner,
    /// The participant is expected to attend. This only exists in version 1.0.
    Attendee,
    /// The participant can be contacted for information. This only exists in version 1.0.
    Contact,
}

/// The status of a participant (§3.4.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive, serialize_all = "lowercase")]
pub enum ParticipationStatus {
    /// No response yet.
    #[strum(serialize = "needs-action")]
    NeedsAction,
    /// The participant has accepted.
    Accepted,
    /// The participant has declined.
    Declined,
    /// The participant has tentatively accepted.
    Tentative,
    /// The participant has delegated attendance.
    Delegated,
}

/// The agent responsible for sending scheduling messages to a participant (RFC 8984 §4.4.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive, serialize_all = "lowercase")]
pub enum ScheduleAgent {
    /// The server sends scheduling messages.
    Server,
    /// The client sends scheduling messages.
    Client,
    /// No scheduling messages are sent.
    None,
}

/// The time property that an alert is relative to (§3.5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive, serialize_all = "lowercase")]
pub enum AlertRelativeTo {
    /// Relative to the start of the calendar object.
    Start,
    /// Relative to the end of the calendar object.
    End,
}

/// The action by which an alert is conveyed (§3.5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive, serialize_all = "lowercase")]
pub enum AlertAction {
    /// Display an on-screen alert.
    Display,
    /// Send an email notification.
    Email,
}
