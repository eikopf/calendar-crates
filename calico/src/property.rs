//! Kinds of property.
//!
//! Each property is described once, by its name and the [codec](Codec) for its value. Further
//! properties can be described outside of this crate:
//!
//! ```
//! use calico::{component::Event, property::{OnceIn, PropertyKind, Text}};
//!
//! enum AltDesc {}
//!
//! impl PropertyKind for AltDesc {
//!     const NAME: &'static str = "X-ALT-DESC";
//!     type Codec = Text;
//! }
//!
//! impl OnceIn<Event> for AltDesc {}
//! ```
//!
//! If the name of a property is not known until runtime, use [`Property::new`](crate::Property::new)
//! and [`Property::read_as`](crate::Property::read_as) instead.

pub use crate::codec::{
    Codec, DateOrDateTime, ExDates, LenientCodec, RDates, RequestStatus as StatusReport,
    Structured, Styled, Text, TextList, Timestamp, TriggerTime, UidText, UriOrBinary, UriRef, Wire,
};
use crate::{
    component::{self as comp, ComponentKind},
    value::{
        self, AlarmAction, ClassValue, Css3Color, Gregorian, Integer, Percent, Period,
        ProximityValue, SignedDuration, TimeTransparency, Token, UtcOffset, recurrence,
    },
};

/// A property with a statically known name and type.
pub trait PropertyKind {
    /// The name of the property.
    const NAME: &'static str;
    /// The value type to declare when writing, for those properties which require a `VALUE`
    /// parameter in every case.
    const EXPLICIT_VALUE_TYPE: Option<&'static str> = None;
    /// The codec for its value.
    type Codec: Codec;
}

/// A property which occurs at most once in the component `C`.
pub trait OnceIn<C: ComponentKind>: PropertyKind {}

/// A property which may occur any number of times in the component `C`.
pub trait ManyIn<C: ComponentKind>: PropertyKind {}

macro_rules! properties {
    ($($kind:ident = $name:literal as $codec:ty $(, VALUE = $value_type:literal)?;)+) => {$(
        #[doc = concat!("`", $name, "`")]
        #[derive(Debug, Clone, Copy)]
        pub enum $kind {}

        impl PropertyKind for $kind {
            const NAME: &'static str = $name;
            $(const EXPLICIT_VALUE_TYPE: Option<&'static str> = Some($value_type);)?
            type Codec = $codec;
        }
    )+};
}

macro_rules! contents {
    ($(
        $component:ident { once: $($once:ident),+; $(many: $($many:ident),+;)? }
    )+) => {$(
        $(impl OnceIn<comp::$component> for $once {})+
        $($(impl ManyIn<comp::$component> for $many {})+)?
    )+};
}

type Extensible<T> = Wire<Token<T, Box<value::Name>>>;

properties! {
    // RFC 5545
    Action = "ACTION" as Extensible<AlarmAction>;
    Attach = "ATTACH" as UriOrBinary;
    Attendee = "ATTENDEE" as UriRef;
    CalScale = "CALSCALE" as Wire<Gregorian>;
    Categories = "CATEGORIES" as TextList;
    Class = "CLASS" as Extensible<ClassValue>;
    Comment = "COMMENT" as Text;
    Completed = "COMPLETED" as Timestamp;
    Contact = "CONTACT" as Text;
    Created = "CREATED" as Timestamp;
    Description = "DESCRIPTION" as Text;
    DtEnd = "DTEND" as DateOrDateTime;
    DtStamp = "DTSTAMP" as Timestamp;
    DtStart = "DTSTART" as DateOrDateTime;
    Due = "DUE" as DateOrDateTime;
    Duration = "DURATION" as Wire<SignedDuration>;
    ExDate = "EXDATE" as ExDates;
    FreeBusy = "FREEBUSY" as Wire<Vec<Period>>;
    Geo = "GEO" as Wire<value::Geo>;
    LastModified = "LAST-MODIFIED" as Timestamp;
    Location = "LOCATION" as Text;
    Method = "METHOD" as Extensible<value::Method>;
    Organizer = "ORGANIZER" as UriRef;
    PercentComplete = "PERCENT-COMPLETE" as Wire<Percent>;
    Priority = "PRIORITY" as Wire<value::Priority>;
    ProdId = "PRODID" as Text;
    RDate = "RDATE" as RDates;
    RRule = "RRULE" as Wire<recurrence::RRule>;
    RecurrenceId = "RECURRENCE-ID" as DateOrDateTime;
    RelatedTo = "RELATED-TO" as UidText;
    Repeat = "REPEAT" as Wire<Integer>;
    RequestStatus = "REQUEST-STATUS" as StatusReport;
    Resources = "RESOURCES" as TextList;
    Sequence = "SEQUENCE" as Wire<Integer>;
    Status = "STATUS" as Wire<value::Status>;
    Summary = "SUMMARY" as Text;
    Transp = "TRANSP" as Wire<TimeTransparency>;
    Trigger = "TRIGGER" as TriggerTime;
    TzId = "TZID" as Text;
    TzName = "TZNAME" as Text;
    TzOffsetFrom = "TZOFFSETFROM" as Wire<UtcOffset>;
    TzOffsetTo = "TZOFFSETTO" as Wire<UtcOffset>;
    TzUrl = "TZURL" as UriRef;
    Uid = "UID" as UidText;
    Url = "URL" as UriRef;
    Version = "VERSION" as Wire<value::Version>;
    // RFC 2445, deprecated by RFC 5545
    ExRule = "EXRULE" as Wire<recurrence::RRule>;
    // RFC 7986
    Color = "COLOR" as Wire<Css3Color>;
    Conference = "CONFERENCE" as UriRef, VALUE = "URI";
    Image = "IMAGE" as UriOrBinary, VALUE = "URI";
    Name = "NAME" as Text;
    RefreshInterval = "REFRESH-INTERVAL" as Wire<SignedDuration>, VALUE = "DURATION";
    Source = "SOURCE" as UriRef, VALUE = "URI";
    // RFC 9073
    CalendarAddress = "CALENDAR-ADDRESS" as UriRef;
    LocationType = "LOCATION-TYPE" as TextList;
    ParticipantType = "PARTICIPANT-TYPE" as Extensible<value::ParticipantType>;
    ResourceType = "RESOURCE-TYPE" as Extensible<value::ResourceType>;
    StructuredData = "STRUCTURED-DATA" as Structured;
    StyledDescription = "STYLED-DESCRIPTION" as Styled;
    // RFC 9074
    Acknowledged = "ACKNOWLEDGED" as Timestamp;
    Proximity = "PROXIMITY" as Extensible<ProximityValue>;
}

contents! {
    Calendar {
        once: CalScale, Color, LastModified, Method, ProdId, RefreshInterval, Source, Uid, Url,
            Version;
        many: Name, Categories, Description, Image;
    }
    Event {
        once: Class, Color, Created, Description, DtEnd, DtStamp, DtStart, Duration, Geo,
            LastModified, Location, Organizer, Priority, RecurrenceId, Sequence, Status, Summary,
            Transp, Uid, Url;
        many: Attach, Attendee, Categories, Comment, Conference, Contact, ExDate, ExRule, Image,
            RDate, RRule, RelatedTo, RequestStatus, Resources, StructuredData, StyledDescription;
    }
    Todo {
        once: Class, Color, Completed, Created, Description, DtStamp, DtStart, Due, Duration, Geo,
            LastModified, Location, Organizer, PercentComplete, Priority, RecurrenceId, Sequence,
            Status, Summary, Uid, Url;
        many: Attach, Attendee, Categories, Comment, Conference, Contact, ExDate, ExRule, Image,
            RDate, RRule, RelatedTo, RequestStatus, Resources, StructuredData, StyledDescription;
    }
    Journal {
        once: Class, Color, Created, DtStamp, DtStart, LastModified, Organizer, RecurrenceId,
            Sequence, Status, Summary, Uid, Url;
        many: Attach, Attendee, Categories, Comment, Contact, Description, ExDate, ExRule, Image,
            RDate, RRule, RelatedTo, RequestStatus, StructuredData, StyledDescription;
    }
    FreeBusy {
        once: Contact, DtEnd, DtStamp, DtStart, Organizer, Uid, Url;
        many: Attendee, Comment, FreeBusy, RequestStatus, StructuredData, StyledDescription;
    }
    TimeZone {
        once: LastModified, TzId, TzUrl;
    }
    Standard {
        once: DtStart, TzOffsetFrom, TzOffsetTo;
        many: Comment, RDate, RRule, TzName;
    }
    Daylight {
        once: DtStart, TzOffsetFrom, TzOffsetTo;
        many: Comment, RDate, RRule, TzName;
    }
    Alarm {
        once: Acknowledged, Action, Description, Duration, Proximity, Repeat, Summary, Trigger,
            Uid;
        many: Attach, Attendee, RelatedTo;
    }
    Participant {
        once: CalendarAddress, Created, Description, DtStamp, Geo, LastModified, ParticipantType,
            Priority, Sequence, Status, Summary, Uid, Url;
        many: Attach, Categories, Comment, Contact, Location, RelatedTo, RequestStatus, Resources,
            StructuredData, StyledDescription;
    }
    Location {
        once: Name, Description, Geo, LocationType, Uid, Url;
        many: StructuredData;
    }
    Resource {
        once: Name, Description, Geo, ResourceType, Uid;
        many: StructuredData;
    }
}
