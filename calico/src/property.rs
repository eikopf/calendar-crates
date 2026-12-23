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
    codec,
    component::{self as comp, ComponentKind},
    line::Property,
    validate::ViolationKind,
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

/// A property whose occurrences in the component `C` are verified by
/// [`View::check`](crate::View::check). This applies to every property which `calico` defines.
pub trait CheckedIn<C: ComponentKind>: PropertyKind + sealed::Sealed<C> {}

/// A property which must occur exactly once in the component `C`.
pub trait RequiredIn<C: ComponentKind>: OnceIn<C> + CheckedIn<C> {}

mod sealed {
    pub trait Sealed<C> {}
}

/// How often a property may occur in some component.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Multiplicity {
    Required,
    Once,
    Many,
}

/// What is known about a property in some component.
pub(crate) struct Rule {
    pub(crate) name: &'static str,
    pub(crate) multiplicity: Multiplicity,
    /// Reports every violation in a single occurrence.
    pub(crate) check: fn(&Property<'_>, &mut dyn FnMut(ViolationKind)),
}

impl Rule {
    const fn new<P: PropertyKind>(multiplicity: Multiplicity) -> Self {
        Self {
            name: P::NAME,
            multiplicity,
            check: check::<P>,
        }
    }
}

fn check<P: PropertyKind>(property: &Property<'_>, report: &mut dyn FnMut(ViolationKind)) {
    let name = P::NAME;
    let value = match P::Codec::read(property) {
        Ok(value) => value,
        Err(kind) => return report(ViolationKind::UnreadableProperty { name, kind }),
    };
    if !P::Codec::is_strict(property) {
        report(ViolationKind::NonconformingValue { name });
    }

    let declared = codec::param_text(property, "VALUE");
    let required = P::Codec::write(&value).value_type();
    let required = required.or(P::EXPLICIT_VALUE_TYPE.map(Into::into));
    let is_correct = match (&declared, &required) {
        (Some(declared), Some(required)) => declared.eq_ignore_ascii_case(required),
        (Some(declared), None) => {
            let mut types = P::Codec::DEFAULT_TYPES.iter();
            types.any(|ty| declared.eq_ignore_ascii_case(ty))
        }
        (None, Some(_)) => false,
        (None, None) => true,
    };
    if !is_correct {
        report(ViolationKind::WrongValueType {
            name,
            declared: declared.map(Into::into),
            actual: required.map_or(P::Codec::DEFAULT_TYPES[0].into(), Into::into),
        });
    }
}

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
    )+

        /// Returns the canonical form of a property name, or `None` if it is unknown.
        pub(crate) fn known_name(property: &Property<'_>) -> Option<&'static str> {
            [$($name),+].into_iter().find(|name| property.is_named(name))
        }
    };
}

macro_rules! contents {
    ($(
        $component:ident {
            required: $($required:ident),+;
            $(once: $($once:ident),+;)?
            $(many: $($many:ident),+;)?
        }
    )+) => {
        $(
            $(
                impl OnceIn<comp::$component> for $required {}
                impl sealed::Sealed<comp::$component> for $required {}
                impl CheckedIn<comp::$component> for $required {}
                impl RequiredIn<comp::$component> for $required {}
            )+
            $($(
                impl OnceIn<comp::$component> for $once {}
                impl sealed::Sealed<comp::$component> for $once {}
                impl CheckedIn<comp::$component> for $once {}
            )+)?
            $($(
                impl ManyIn<comp::$component> for $many {}
                impl sealed::Sealed<comp::$component> for $many {}
                impl CheckedIn<comp::$component> for $many {}
            )+)?
        )+

        /// Returns the properties of a component, or `None` if it is unknown.
        pub(crate) fn rules_for(component: &str) -> Option<&'static [Rule]> {
            $(if component.eq_ignore_ascii_case(comp::$component::NAME) {
                const RULES: &[Rule] = &[
                    $(Rule::new::<$required>(Multiplicity::Required),)+
                    $($(Rule::new::<$once>(Multiplicity::Once),)+)?
                    $($(Rule::new::<$many>(Multiplicity::Many),)+)?
                ];
                return Some(RULES);
            })+
            None
        }
    };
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
    Source = "SOURCE" as UriRef;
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
        required: ProdId, Version;
        once: CalScale, Color, LastModified, Method, RefreshInterval, Source, Uid, Url;
        many: Categories, Description, Image, Name, StructuredData;
    }
    Event {
        required: DtStamp, Uid;
        once: Class, Color, Created, Description, DtEnd, DtStart, Duration, Geo, LastModified,
            Location, Organizer, Priority, RecurrenceId, Sequence, Status, Summary, Transp, Url;
        many: Attach, Attendee, Categories, Comment, Conference, Contact, ExDate, ExRule, Image,
            RDate, RRule, RelatedTo, RequestStatus, Resources, StructuredData, StyledDescription;
    }
    Todo {
        required: DtStamp, Uid;
        once: Class, Color, Completed, Created, Description, DtStart, Due, Duration, Geo,
            LastModified, Location, Organizer, PercentComplete, Priority, RecurrenceId, Sequence,
            Status, Summary, Url;
        many: Attach, Attendee, Categories, Comment, Conference, Contact, ExDate, ExRule, Image,
            RDate, RRule, RelatedTo, RequestStatus, Resources, StructuredData, StyledDescription;
    }
    Journal {
        required: DtStamp, Uid;
        once: Class, Color, Created, DtStart, LastModified, Organizer, RecurrenceId, Sequence,
            Status, Summary, Url;
        many: Attach, Attendee, Categories, Comment, Contact, Description, ExDate, ExRule, Image,
            RDate, RRule, RelatedTo, RequestStatus, StructuredData, StyledDescription;
    }
    FreeBusy {
        required: DtStamp, Uid;
        once: Contact, DtEnd, DtStart, Organizer, Url;
        many: Attendee, Comment, FreeBusy, RequestStatus, StructuredData, StyledDescription;
    }
    TimeZone {
        required: TzId;
        once: LastModified, TzUrl;
        many: StructuredData;
    }
    Standard {
        required: DtStart, TzOffsetFrom, TzOffsetTo;
        many: Comment, ExDate, RDate, RRule, StructuredData, TzName;
    }
    Daylight {
        required: DtStart, TzOffsetFrom, TzOffsetTo;
        many: Comment, ExDate, RDate, RRule, StructuredData, TzName;
    }
    Alarm {
        required: Action, Trigger;
        once: Acknowledged, Description, Duration, Proximity, Repeat, Summary, Uid;
        many: Attach, Attendee, RelatedTo, StructuredData, StyledDescription;
    }
    Participant {
        required: ParticipantType, Uid;
        once: CalendarAddress, Created, Description, DtStamp, Geo, LastModified, Priority,
            Sequence, Status, Summary, Url;
        many: Attach, Categories, Comment, Contact, Location, RelatedTo, RequestStatus, Resources,
            StructuredData, StyledDescription;
    }
    Location {
        required: Uid;
        once: Description, Geo, LocationType, Name, Url;
        many: StructuredData;
    }
    Resource {
        required: Uid;
        once: Description, Geo, Name, ResourceType;
        many: StructuredData;
    }
}
