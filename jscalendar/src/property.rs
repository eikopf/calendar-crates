//! Properties, and the objects in which they occur.
//!
//! Each property is a type, which is used to access it with methods such as
//! [`Object::get`](crate::Object::get). Properties which are not defined here can be described by
//! implementing [`Property`] and [`PropertyOf`]:
//!
//! ```
//! use jscalendar::{Object, object::Event, property::{Property, PropertyOf, UnsignedInt}};
//!
//! enum Rating {}
//!
//! impl Property for Rating {
//!     const NAME: &'static str = "example.com:rating";
//!     type Codec = UnsignedInt;
//! }
//!
//! impl PropertyOf<Event> for Rating {}
//!
//! let mut event = Object::<Event>::new();
//! event.set::<Rating>(5);
//! assert_eq!(event.get::<Rating>()?, Some(5));
//! # Ok::<(), jscalendar::ReadError>(())
//! ```
//!
//! Names outside of the specification must start with a domain name under your control (§1.8.1).

use serde_json::Value as Json;

use crate::{
    codec::Visitor,
    error::ReadError,
    object::{self as obj, ObjectKind},
    value::{self, DateTime, Local, Token, Utc, Version as VersionNumber},
};

pub use crate::codec::{
    AnyTrigger, Boolean, Codec, Entries as EntryCodec, Entry, Integer, List, LowercaseMethod,
    MapOf, Nested, ParticipantReference, Patches, Purposes, Rule as RuleCodec, Set, Single, Table,
    Text, TextFormat, Triggers, UnsignedInt,
};

/// A property with a statically known name and type.
pub trait Property {
    /// The name of the property.
    const NAME: &'static str;
    /// The conversion between JSON and the typed value.
    type Codec: Codec;
}

/// A property which may occur in objects of kind `K`.
pub trait PropertyOf<K>: Property {}

/// A property which must occur in objects of kind `K`.
pub trait MandatoryIn<K>: PropertyOf<K> {}

macro_rules! properties {
    ($($kind:ident = $name:literal as $codec:ty;)+) => {$(
        #[doc = concat!("The `", $name, "` property.")]
        #[derive(Debug, Clone, Copy)]
        pub enum $kind {}

        impl Property for $kind {
            const NAME: &'static str = $name;
            type Codec = $codec;
        }
    )+};
}

type Zone = Text<str>;
type Timestamp = Text<DateTime<Utc>>;
type LocalTime = Text<DateTime<Local>>;
type Enumeration<T> = Text<Token<T>>;

properties! {
    // Metadata (§3.1)
    Uid = "uid" as Text<value::Uid>;
    Version = "version" as Text<VersionNumber>;
    RelatedTo = "relatedTo" as MapOf<obj::Relation, str>;
    ProdId = "prodId" as Text<str>;
    Created = "created" as Timestamp;
    Updated = "updated" as Timestamp;
    Sequence = "sequence" as UnsignedInt;
    Method = "method" as Text<LowercaseMethod>;
    // What and where (§3.2)
    Title = "title" as Text<str>;
    Description = "description" as Text<str>;
    DescriptionContentType = "descriptionContentType" as Text<value::MediaType>;
    ShowWithoutTime = "showWithoutTime" as Boolean;
    Locations = "locations" as MapOf<obj::Location>;
    MainLocationId = "mainLocationId" as Text<value::Id>;
    VirtualLocations = "virtualLocations" as MapOf<obj::VirtualLocation>;
    Links = "links" as MapOf<obj::Link>;
    Locale = "locale" as Text<value::LanguageTag>;
    Keywords = "keywords" as Set<str>;
    Categories = "categories" as Set<value::Uri>;
    Color = "color" as Text<value::Color>;
    // Recurrence (§3.3)
    RecurrenceId = "recurrenceId" as LocalTime;
    RecurrenceIdTimeZone = "recurrenceIdTimeZone" as Zone;
    RecurrenceRule = "recurrenceRule" as RuleCodec;
    RecurrenceOverrides = "recurrenceOverrides" as Patches<DateTime<Local>>;
    // Sharing and scheduling (§3.4)
    Priority = "priority" as Integer<value::Priority>;
    FreeBusyStatus = "freeBusyStatus" as Enumeration<value::FreeBusyStatus>;
    Privacy = "privacy" as Enumeration<value::Privacy>;
    OrganizerCalendarAddress = "organizerCalendarAddress" as Text<value::Uri>;
    SentBy = "sentBy" as Text<value::EmailAddress>;
    Participants = "participants" as MapOf<obj::Participant>;
    // Alerts, dates, and times (§3.5, §3.6)
    Alerts = "alerts" as MapOf<obj::Alert>;
    Start = "start" as LocalTime;
    TimeZone = "timeZone" as Zone;
    // Events and groups (§4)
    Duration = "duration" as Text<value::Duration>;
    EndTimeZone = "endTimeZone" as Zone;
    Status = "status" as Enumeration<value::EventStatus>;
    Entries = "entries" as List<EntryCodec>;
    Source = "source" as Text<value::Uri>;
    // Locations (§3.2.5, §3.2.7)
    Name = "name" as Text<str>;
    LocationTypes = "locationTypes" as Set<Token<value::LocationType>>;
    Coordinates = "coordinates" as Text<value::GeoUri>;
    Uri = "uri" as Text<value::Uri>;
    Features = "features" as Set<Token<value::VirtualLocationFeature>>;
    // Links and relations (§1.5.10, §1.5.11)
    Href = "href" as Text<value::Uri>;
    ContentType = "contentType" as Text<value::MediaType>;
    Size = "size" as UnsignedInt;
    Rel = "rel" as Enumeration<value::LinkRelation>;
    Display = "display" as Purposes;
    Relation = "relation" as Set<Token<value::RelationValue>>;
    // Participants (§3.4.6)
    Email = "email" as Text<value::EmailAddress>;
    CalendarAddress = "calendarAddress" as Text<value::Uri>;
    Kind = "kind" as Enumeration<value::ParticipantKind>;
    Role = "role" as Enumeration<value::ParticipantRole>;
    IsOwner = "isOwner" as Boolean;
    ParticipationStatus = "participationStatus" as Enumeration<value::ParticipationStatus>;
    ExpectReply = "expectReply" as Boolean;
    DelegatedTo = "delegatedTo" as Set<ParticipantReference>;
    DelegatedFrom = "delegatedFrom" as Set<ParticipantReference>;
    MemberOf = "memberOf" as Set<ParticipantReference>;
    // Alerts (§3.5.1)
    Trigger = "trigger" as Triggers;
    Acknowledged = "acknowledged" as Timestamp;
    Action = "action" as Enumeration<value::AlertAction>;
    Offset = "offset" as Text<value::SignedDuration>;
    RelativeTo = "relativeTo" as Enumeration<value::AlertRelativeTo>;
    When = "when" as Timestamp;
}

/// Properties which only exist in version 1.0, i.e. RFC 8984.
///
/// In version 2.0 these are either obsolete, or reserved for extensions such as JMAP for Calendars.
pub mod v1 {
    use super::*;

    properties! {
        // Objects of any type
        RecurrenceRules = "recurrenceRules" as List<RuleCodec>;
        ExcludedRecurrenceRules = "excludedRecurrenceRules" as List<RuleCodec>;
        Excluded = "excluded" as Boolean;
        ReplyTo = "replyTo" as Table<value::Uri>;
        RequestStatus = "requestStatus" as Text<str>;
        UseDefaultAlerts = "useDefaultAlerts" as Boolean;
        Localizations = "localizations" as Patches<value::LanguageTag>;
        TimeZones = "timeZones" as MapOf<obj::v1::TimeZone, str>;
        // Links
        Cid = "cid" as Text<str>;
        // Participants
        SendTo = "sendTo" as Table<value::Uri>;
        Roles = "roles" as Set<Token<value::ParticipantRole>>;
        LocationId = "locationId" as Text<value::Id>;
        Language = "language" as Text<value::LanguageTag>;
        ParticipationComment = "participationComment" as Text<str>;
        ScheduleAgent = "scheduleAgent" as Enumeration<value::ScheduleAgent>;
        ScheduleForceSend = "scheduleForceSend" as Boolean;
        ScheduleSequence = "scheduleSequence" as UnsignedInt;
        ScheduleStatus = "scheduleStatus" as List<Text<str>>;
        ScheduleUpdated = "scheduleUpdated" as Timestamp;
        InvitedBy = "invitedBy" as Text<value::Id>;
        // Tasks
        Due = "due" as LocalTime;
        EstimatedDuration = "estimatedDuration" as Text<value::Duration>;
        PercentComplete = "percentComplete" as Integer<value::Percent>;
        Progress = "progress" as Enumeration<value::TaskProgress>;
        ProgressUpdated = "progressUpdated" as Timestamp;
        // Time zones
        TzId = "tzId" as Text<str>;
        Url = "url" as Text<value::Uri>;
        ValidUntil = "validUntil" as Timestamp;
        Aliases = "aliases" as Set<str>;
        Standard = "standard" as List<Single<obj::v1::TimeZoneRule>>;
        Daylight = "daylight" as List<Single<obj::v1::TimeZoneRule>>;
        OffsetFrom = "offsetFrom" as Text<value::UtcOffset>;
        OffsetTo = "offsetTo" as Text<value::UtcOffset>;
        Names = "names" as Set<str>;
        Comments = "comments" as List<Text<str>>;
    }
}

/// Whether a property occurs in an object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Presence {
    Undefined,
    Optional,
    Mandatory,
}

/// What is known about a property in some object.
pub(crate) struct Rule {
    pub(crate) name: &'static str,
    pub(crate) v1: Presence,
    pub(crate) v2: Presence,
    /// Reads the value, returning whether it conforms to the version.
    pub(crate) check: fn(&Json, VersionNumber) -> Result<bool, ReadError>,
    pub(crate) visit: for<'t> fn(&'t Json, Visitor<'_, 't>),
}

impl Rule {
    const fn new<P: Property>(v1: Presence, v2: Presence) -> Self {
        fn check<C: Codec>(value: &Json, version: VersionNumber) -> Result<bool, ReadError> {
            C::read(value)?;
            Ok(C::is_strict(value, version))
        }

        Self {
            name: P::NAME,
            v1,
            v2,
            check: check::<P::Codec>,
            visit: P::Codec::visit,
        }
    }

    pub(crate) fn presence(&self, version: VersionNumber) -> Presence {
        if version < VersionNumber::V2 {
            self.v1
        } else {
            self.v2
        }
    }
}

macro_rules! contents {
    ($($object:ty {
        $(mandatory: $($mandatory:ty),+;)?
        $(mandatory_in_v1: $($mandatory_in_v1:ty),+;)?
        $(optional: $($optional:ty),+;)?
        $(only_v1_mandatory: $($v1_mandatory:ty),+;)?
        $(only_v1: $($v1:ty),+;)?
        $(only_v2: $($v2:ty),+;)?
    })+) => {
        $(
            $($(
                impl PropertyOf<$object> for $mandatory {}
                impl MandatoryIn<$object> for $mandatory {}
            )+)?
            $($(impl PropertyOf<$object> for $mandatory_in_v1 {})+)?
            $($(impl PropertyOf<$object> for $optional {})+)?
            $($(impl PropertyOf<$object> for $v1_mandatory {})+)?
            $($(impl PropertyOf<$object> for $v1 {})+)?
            $($(impl PropertyOf<$object> for $v2 {})+)?
        )+

        /// Returns the properties of an object with the given type.
        pub(crate) fn rules_for(kind: &str) -> Option<&'static [Rule]> {
            use Presence::*;

            $(if kind == <$object>::NAME {
                const RULES: &[Rule] = &[
                    $($(Rule::new::<$mandatory>(Mandatory, Mandatory),)+)?
                    $($(Rule::new::<$mandatory_in_v1>(Mandatory, Optional),)+)?
                    $($(Rule::new::<$optional>(Optional, Optional),)+)?
                    $($(Rule::new::<$v1_mandatory>(Mandatory, Undefined),)+)?
                    $($(Rule::new::<$v1>(Optional, Undefined),)+)?
                    $($(Rule::new::<$v2>(Undefined, Optional),)+)?
                ];
                return Some(RULES);
            })+
            None
        }
    };
}

contents! {
    obj::Event {
        mandatory: Uid, Updated;
        // In version 2.0, this may be missing from scheduling messages.
        mandatory_in_v1: Start;
        optional: Alerts, Categories, Color, Created, Description, DescriptionContentType, Duration,
            FreeBusyStatus, Keywords, Links, Locale, Locations, Method, Participants, Priority,
            Privacy, ProdId, RecurrenceId, RecurrenceIdTimeZone, RecurrenceOverrides, RelatedTo,
            SentBy, Sequence, ShowWithoutTime, Status, TimeZone, Title, Version, VirtualLocations;
        only_v1: v1::Excluded, v1::ExcludedRecurrenceRules, v1::Localizations, v1::RecurrenceRules,
            v1::ReplyTo, v1::RequestStatus, v1::TimeZones, v1::UseDefaultAlerts;
        only_v2: EndTimeZone, MainLocationId, OrganizerCalendarAddress, RecurrenceRule;
    }
    obj::v1::Task {
        mandatory: Uid, Updated;
        optional: Alerts, Categories, Color, Created, Description, DescriptionContentType,
            FreeBusyStatus, Keywords, Links, Locale, Locations, Method, Participants, Priority,
            Privacy, ProdId, RecurrenceId, RecurrenceIdTimeZone, RecurrenceOverrides, RelatedTo,
            SentBy, Sequence, ShowWithoutTime, Start, TimeZone, Title, Version, VirtualLocations;
        only_v1: v1::Due, v1::EstimatedDuration, v1::Excluded, v1::ExcludedRecurrenceRules,
            v1::Localizations, v1::PercentComplete, v1::Progress, v1::ProgressUpdated,
            v1::RecurrenceRules, v1::ReplyTo, v1::RequestStatus, v1::TimeZones,
            v1::UseDefaultAlerts;
    }
    obj::Group {
        mandatory: Entries;
        mandatory_in_v1: Uid, Updated;
        optional: Categories, Color, Created, Description, DescriptionContentType, Keywords, Links,
            Locale, ProdId, Source, Title, Version;
        only_v1: v1::TimeZones;
    }
    obj::Location {
        optional: Coordinates, Links, LocationTypes, Name;
        only_v1: Description, RelativeTo, TimeZone;
    }
    obj::VirtualLocation {
        mandatory: Uri;
        optional: Features, Name;
        only_v1: Description;
    }
    obj::Link {
        mandatory: Href;
        optional: ContentType, Display, Rel, Size, Title;
        only_v1: v1::Cid;
    }
    obj::Relation {
        optional: Relation;
    }
    obj::Participant {
        optional: DelegatedFrom, DelegatedTo, Description, Email, ExpectReply, Kind, Links, MemberOf,
            Name, ParticipationStatus, SentBy;
        only_v1_mandatory: v1::Roles;
        only_v1: v1::InvitedBy, v1::Language, v1::LocationId, v1::ParticipationComment,
            v1::PercentComplete, v1::Progress, v1::ProgressUpdated, v1::ScheduleAgent,
            v1::ScheduleForceSend, v1::ScheduleSequence, v1::ScheduleStatus, v1::ScheduleUpdated,
            v1::SendTo;
        only_v2: CalendarAddress, DescriptionContentType, IsOwner, Role;
    }
    obj::Alert {
        mandatory: Trigger;
        optional: Acknowledged, Action, RelatedTo;
    }
    obj::OffsetTrigger {
        mandatory: Offset;
        optional: RelativeTo;
    }
    obj::AbsoluteTrigger {
        mandatory: When;
    }
    obj::v1::TimeZone {
        mandatory: v1::TzId;
        optional: Updated, v1::Aliases, v1::Daylight, v1::Standard, v1::Url, v1::ValidUntil;
    }
    obj::v1::TimeZoneRule {
        mandatory: Start, v1::OffsetFrom, v1::OffsetTo;
        optional: RecurrenceOverrides, v1::Comments, v1::Names, v1::RecurrenceRules;
    }
}

impl MandatoryIn<obj::Event> for Start {}
