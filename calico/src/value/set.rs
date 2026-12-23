//! Enumerated values which are specific to iCalendar.

use strum::{Display, EnumString};

// ============================================================================
// Version / Gregorian
// ============================================================================

/// The iCalendar version (RFC 5545 §3.7.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Version {
    /// iCalendar version 2.0.
    V2_0,
}

/// The single allowed value of the CALSCALE property (RFC 5545 §3.7.1).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Gregorian;

// ============================================================================
// TimeTransparency
// ============================================================================

/// The value of the TRANSP property (RFC 5545 §3.8.2.7).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive)]
pub enum TimeTransparency {
    /// The event is opaque (consumes time on the calendar).
    #[default]
    #[strum(serialize = "OPAQUE")]
    Opaque,
    /// The event is transparent (does not consume time).
    #[strum(serialize = "TRANSPARENT")]
    Transparent,
}

// ============================================================================
// CLASS property value
// ============================================================================

/// The value of the CLASS property (RFC 5545 §3.8.1.3).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive)]
pub enum ClassValue {
    /// Visible to everyone.
    #[default]
    #[strum(serialize = "PUBLIC")]
    Public,
    /// Visible only to its owner.
    #[strum(serialize = "PRIVATE")]
    Private,
    /// Visible only to some people.
    #[strum(serialize = "CONFIDENTIAL")]
    Confidential,
}

// ============================================================================
// Parameter value enums
// ============================================================================

/// The CUTYPE parameter value (RFC 5545 §3.2.3).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive)]
pub enum CalendarUserType {
    /// A person.
    #[default]
    #[strum(serialize = "INDIVIDUAL")]
    Individual,
    /// A group of people.
    #[strum(serialize = "GROUP")]
    Group,
    /// A physical resource.
    #[strum(serialize = "RESOURCE")]
    Resource,
    /// A room.
    #[strum(serialize = "ROOM")]
    Room,
    /// Something else.
    #[strum(serialize = "UNKNOWN")]
    Unknown,
}

/// The ROLE parameter value (RFC 5545 §3.2.16).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive)]
pub enum ParticipationRole {
    /// Chairs the event or to-do.
    #[strum(serialize = "CHAIR")]
    Chair,
    /// Must participate.
    #[default]
    #[strum(serialize = "REQ-PARTICIPANT")]
    ReqParticipant,
    /// May participate.
    #[strum(serialize = "OPT-PARTICIPANT")]
    OptParticipant,
    /// Is only being informed.
    #[strum(serialize = "NON-PARTICIPANT")]
    NonParticipant,
}

/// The PARTSTAT parameter value (RFC 5545 §3.2.12).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive)]
pub enum ParticipationStatus {
    /// Has not responded.
    #[default]
    #[strum(serialize = "NEEDS-ACTION")]
    NeedsAction,
    /// Has accepted.
    #[strum(serialize = "ACCEPTED")]
    Accepted,
    /// Has declined.
    #[strum(serialize = "DECLINED")]
    Declined,
    /// Has accepted tentatively.
    #[strum(serialize = "TENTATIVE")]
    Tentative,
    /// Has delegated their participation.
    #[strum(serialize = "DELEGATED")]
    Delegated,
    /// Has completed the to-do.
    #[strum(serialize = "COMPLETED")]
    Completed,
    /// Is working on the to-do.
    #[strum(serialize = "IN-PROCESS")]
    InProcess,
}

/// The FBTYPE parameter value (RFC 5545 §3.2.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive)]
pub enum FreeBusyType {
    /// Free for scheduling.
    #[strum(serialize = "FREE")]
    Free,
    /// Busy because something is scheduled.
    #[strum(serialize = "BUSY")]
    Busy,
    /// Busy, and cannot be scheduled.
    #[strum(serialize = "BUSY-UNAVAILABLE")]
    BusyUnavailable,
    /// Busy because something is scheduled tentatively.
    #[strum(serialize = "BUSY-TENTATIVE")]
    BusyTentative,
}

/// The RELTYPE parameter value (RFC 5545 §3.2.15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive)]
pub enum RelationshipType {
    /// The referenced component is superior to this one.
    #[strum(serialize = "PARENT")]
    Parent,
    /// The referenced component is subordinate to this one.
    #[strum(serialize = "CHILD")]
    Child,
    /// The referenced component is a peer of this one.
    #[strum(serialize = "SIBLING")]
    Sibling,
    /// The referenced alarm has been snoozed by this one (RFC 9074 §7.1).
    #[strum(serialize = "SNOOZE")]
    Snooze,
}

/// The ACTION property value for alarms (RFC 5545 §3.8.6.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive)]
pub enum AlarmAction {
    /// Plays a sound.
    #[strum(serialize = "AUDIO")]
    Audio,
    /// Displays some text.
    #[strum(serialize = "DISPLAY")]
    Display,
    /// Sends an email.
    #[strum(serialize = "EMAIL")]
    Email,
}

/// The RELATED parameter value for TRIGGER (RFC 5545 §3.8.6.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive)]
pub enum TriggerRelation {
    /// Relative to the start.
    #[strum(serialize = "START")]
    Start,
    /// Relative to the end.
    #[strum(serialize = "END")]
    End,
}

/// The only possible value of the RANGE parameter (RFC 5545 §3.2.13).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ThisAndFuture;

// ============================================================================
// RFC 7986 enums
// ============================================================================

/// The DISPLAY parameter value (RFC 7986 §6.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive)]
pub enum DisplayType {
    /// Shown inline with the title.
    #[strum(serialize = "BADGE")]
    Badge,
    /// Replaces the event itself.
    #[strum(serialize = "GRAPHIC")]
    Graphic,
    /// Enhances the event.
    #[strum(serialize = "FULLSIZE")]
    Fullsize,
    /// A smaller variant of [`Fullsize`](Self::Fullsize).
    #[strum(serialize = "THUMBNAIL")]
    Thumbnail,
}

/// The FEATURE parameter value (RFC 7986 §6.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive)]
pub enum FeatureType {
    /// Audio.
    #[strum(serialize = "AUDIO")]
    Audio,
    /// Chat or instant messaging.
    #[strum(serialize = "CHAT")]
    Chat,
    /// A blog or Atom feed.
    #[strum(serialize = "FEED")]
    Feed,
    /// Access for the moderator.
    #[strum(serialize = "MODERATOR")]
    Moderator,
    /// A phone conference.
    #[strum(serialize = "PHONE")]
    Phone,
    /// Screen sharing.
    #[strum(serialize = "SCREEN")]
    Screen,
    /// Video.
    #[strum(serialize = "VIDEO")]
    Video,
}

// ============================================================================
// RFC 9073 enums
// ============================================================================

/// The RESOURCE-TYPE property value (RFC 9073 §6.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive)]
pub enum ResourceType {
    /// A room.
    #[strum(serialize = "ROOM")]
    Room,
    /// A projector.
    #[strum(serialize = "PROJECTOR")]
    Projector,
    /// Audio equipment for remote conferences.
    #[strum(serialize = "REMOTE-CONFERENCE-AUDIO")]
    RemoteConferenceAudio,
    /// Video equipment for remote conferences.
    #[strum(serialize = "REMOTE-CONFERENCE-VIDEO")]
    RemoteConferenceVideo,
}

/// The PARTICIPANT-TYPE property value (RFC 9073 §6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive)]
pub enum ParticipantType {
    /// Takes an active part, e.g. as an attendee.
    #[strum(serialize = "ACTIVE")]
    Active,
    /// Takes part without being active, e.g. as a spectator.
    #[strum(serialize = "INACTIVE")]
    Inactive,
    /// Sponsors the event.
    #[strum(serialize = "SPONSOR")]
    Sponsor,
    /// Provides information about the event.
    #[strum(serialize = "CONTACT")]
    Contact,
    /// Provides information about booking.
    #[strum(serialize = "BOOKING-CONTACT")]
    BookingContact,
    /// Should be contacted in an emergency.
    #[strum(serialize = "EMERGENCY-CONTACT")]
    EmergencyContact,
    /// Provides information about publicity.
    #[strum(serialize = "PUBLICITY-CONTACT")]
    PublicityContact,
    /// Is planning the event.
    #[strum(serialize = "PLANNER-CONTACT")]
    PlannerContact,
    /// Performs.
    #[strum(serialize = "PERFORMER")]
    Performer,
    /// Speaks.
    #[strum(serialize = "SPEAKER")]
    Speaker,
}

// ============================================================================
// RFC 9074 enums
// ============================================================================

/// A proximity value (RFC 9074 §8.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive)]
pub enum ProximityValue {
    /// On arriving at the location.
    #[strum(serialize = "ARRIVE")]
    Arrive,
    /// On departing from the location.
    #[strum(serialize = "DEPART")]
    Depart,
    /// On connecting to a vehicle by Bluetooth.
    #[strum(serialize = "CONNECT")]
    Connect,
    /// On disconnecting from a vehicle by Bluetooth.
    #[strum(serialize = "DISCONNECT")]
    Disconnect,
}

// ============================================================================
// Unified status
// ============================================================================

/// A unified status value covering events, todos, and journals (RFC 5545 §3.8.1.11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EnumString, Display)]
#[non_exhaustive]
#[strum(ascii_case_insensitive)]
pub enum Status {
    /// The event is tentative.
    #[strum(serialize = "TENTATIVE")]
    Tentative,
    /// The event is definite.
    #[strum(serialize = "CONFIRMED")]
    Confirmed,
    /// The event, to-do, or journal entry has been cancelled.
    #[strum(serialize = "CANCELLED")]
    Cancelled,
    /// The to-do needs action.
    #[strum(serialize = "NEEDS-ACTION")]
    NeedsAction,
    /// The to-do is complete.
    #[strum(serialize = "COMPLETED")]
    Completed,
    /// The to-do is being worked on.
    #[strum(serialize = "IN-PROCESS")]
    InProcess,
    /// The journal entry is a draft.
    #[strum(serialize = "DRAFT")]
    Draft,
    /// The journal entry is final.
    #[strum(serialize = "FINAL")]
    Final,
}

// ============================================================================
// Alarm action markers
// ============================================================================
