//! The requirements of scheduling messages (RFC 5546).

use crate::{
    codec::Codec,
    component::{Calendar, ComponentKind, Daylight, Event, FreeBusy, Journal, Standard, Todo},
    document::Component,
    line::Property,
    param::{DelegatedFrom, DelegatedTo, ParamKind, PartStat},
    property::{self, *},
    validate::{Violation, ViolationKind},
    value::{Method as MethodValue, ParticipationStatus, Status as StatusValue, Token},
    view::View,
};

/// How many components a message may contain, not counting its time zones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Count {
    One,
    /// Any number, all of which must have the same `UID`.
    Related,
    Any,
}

/// The requirements of a component in a message, beyond those which always apply to it.
struct Message {
    component: &'static str,
    method: MethodValue,
    count: Count,
    has_alarms: bool,
    required: &'static [&'static str],
    /// Properties which may occur at most once here, but may be repeated otherwise.
    once: &'static [&'static str],
    forbidden: &'static [&'static str],
}

macro_rules! messages {
    ($(
        $component:ident, $method:ident: $count:ident $(, $alarms:ident)? {
            required: $($required:ident),*;
            $(once: $($once:ident),*;)?
            $(forbidden: $($forbidden:ident),*;)?
        }
    )*) => {
        const MESSAGES: &[Message] = &[$(Message {
            component: $component::NAME,
            method: MethodValue::$method,
            count: Count::$count,
            has_alarms: false $(|| messages!(@$alarms))?,
            required: &[$(property::$required::NAME),*],
            once: &[$($(property::$once::NAME),*)?],
            forbidden: &[$($(property::$forbidden::NAME),*)?],
        }),*];
    };
    (@WithAlarms) => { true };
}

messages! {
    // Section 3.2.1.
    Event, Publish: Any, WithAlarms {
        required: DtStart, Organizer, Summary;
        once: Contact, RRule;
        forbidden: Attendee, RequestStatus;
    }
    // Section 3.2.2.
    Event, Request: Related, WithAlarms {
        required: Attendee, DtStart, Organizer, Summary;
        once: RRule;
        forbidden: RequestStatus;
    }
    // Section 3.2.3.
    Event, Reply: Related {
        required: Attendee, Organizer;
        once: Attendee, RRule;
    }
    // Section 3.2.4.
    Event, Add: One, WithAlarms {
        required: DtStart, Organizer, Sequence, Summary;
        forbidden: ExDate, RDate, RRule, RecurrenceId, RequestStatus;
    }
    // Section 3.2.5.
    Event, Cancel: Related {
        required: Organizer, Sequence;
        once: RRule;
        forbidden: RequestStatus;
    }
    // Section 3.2.6.
    Event, Refresh: One {
        required: Attendee, Organizer;
        once: Attendee;
        forbidden: Attach, Categories, Class, Contact, Created, Description, DtEnd, DtStart,
            Duration, ExDate, Geo, LastModified, Location, Priority, RDate, RRule, RelatedTo,
            RequestStatus, Resources, Sequence, Status, Summary, Transp, Url;
    }
    // Section 3.2.7.
    Event, Counter: One, WithAlarms {
        required: DtStart, Organizer, Sequence, Summary;
        once: RRule;
    }
    // Section 3.2.8.
    Event, DeclineCounter: Related {
        required: Attendee, Organizer, Sequence;
        once: RRule;
    }
    // Section 3.3.1.
    FreeBusy, Publish: Any {
        required: DtEnd, DtStart, Organizer;
        forbidden: Attendee, RequestStatus;
    }
    // Section 3.3.2.
    FreeBusy, Request: One {
        required: Attendee, DtEnd, DtStart, Organizer;
        forbidden: FreeBusy, RequestStatus, Url;
    }
    // Section 3.3.3.
    FreeBusy, Reply: One {
        required: Attendee, DtEnd, DtStart, Organizer;
        once: Attendee;
    }
    // Section 3.4.1.
    Todo, Publish: Any, WithAlarms {
        required: DtStart, Organizer, Priority, Summary;
        once: RRule;
        forbidden: Attendee, RequestStatus;
    }
    // Section 3.4.2.
    Todo, Request: Related, WithAlarms {
        required: Attendee, DtStart, Organizer, Priority, Summary;
        once: RRule;
        forbidden: RequestStatus;
    }
    // Section 3.4.3.
    Todo, Reply: Related {
        required: Attendee, Organizer;
        once: Attendee, RRule;
    }
    // Section 3.4.4.
    Todo, Add: One, WithAlarms {
        required: Organizer, Priority, Sequence, Summary;
        forbidden: ExDate, RDate, RRule, RecurrenceId, RequestStatus;
    }
    // Section 3.4.5.
    Todo, Cancel: Any {
        required: Organizer, Sequence;
        once: RRule;
        forbidden: RequestStatus;
    }
    // Section 3.4.6.
    Todo, Refresh: One {
        required: Attendee, Organizer;
        once: Attendee;
        forbidden: Attach, Categories, Class, Comment, Completed, Contact, Created, Description,
            DtStart, Due, Duration, ExDate, Geo, LastModified, Location, PercentComplete,
            Priority, RDate, RRule, RelatedTo, RequestStatus, Resources, Sequence, Status, Url;
    }
    // Section 3.4.7.
    Todo, Counter: One, WithAlarms {
        required: Attendee, Organizer, Priority, Summary;
        once: RRule;
    }
    // Section 3.4.8.
    Todo, DeclineCounter: One {
        required: Attendee, Organizer, Sequence;
        once: RRule;
    }
    // Section 3.5.1.
    Journal, Publish: Any, WithAlarms {
        required: Description, DtStart, Organizer;
        once: Description, RRule;
        forbidden: Attendee, RequestStatus;
    }
    // Section 3.5.2.
    Journal, Add: One, WithAlarms {
        required: Description, DtStart, Organizer, Sequence;
        once: Description;
        forbidden: Attendee, ExDate, RDate, RRule, RecurrenceId, RequestStatus;
    }
    // Section 3.5.3.
    Journal, Cancel: Related {
        required: Organizer, Sequence;
        once: Description, RRule;
        forbidden: Attendee, RequestStatus;
    }
}

impl View<'_, '_, Calendar> {
    /// Checks that this is a valid scheduling message, such as an invitation or the reply to one
    /// (RFC 5546, also known as iTIP).
    ///
    /// The requirements of a message depend on its `METHOD`. They are in addition to those of every
    /// calendar, so use this together with [`Component::validate`].
    ///
    /// ```
    /// use calico::{Document, component::Calendar};
    ///
    /// let source = b"BEGIN:VCALENDAR
    /// METHOD:REPLY
    /// BEGIN:VEVENT
    /// UID:1
    /// ORGANIZER:mailto:organizer@example.com
    /// END:VEVENT
    /// END:VCALENDAR
    /// ";
    /// let document = Document::parse(source)?;
    /// let calendar = document.components[0].view::<Calendar>().unwrap();
    /// let violations = calendar.validate_message();
    /// assert_eq!(violations.len(), 1);
    /// assert_eq!(violations[0].to_string(), "line 3: VEVENT: ATTENDEE is missing");
    /// # Ok::<(), calico::StructureError>(())
    /// ```
    ///
    /// # Limitations
    ///
    /// Only the message itself is considered. Hence it is not checked whether it is consistent with
    /// earlier messages (e.g. whether `SEQUENCE` was incremented), or whether the sender is entitled
    /// to send it.
    ///
    /// Some methods permit at most one time zone, but every time zone must be defined, so this is
    /// impossible if a message uses several. Such messages are not considered to be invalid.
    pub fn validate_message(self) -> Vec<Violation> {
        let mut validator = Validator {
            violations: Vec::new(),
        };
        validator.calendar(self);
        validator.violations
    }
}

struct Validator {
    violations: Vec<Violation>,
}

fn named<'t, 'a>(
    component: &'t Component<'a>,
    name: &'static str,
) -> impl Iterator<Item = &'t Property<'a>> {
    let properties = component.properties.iter();
    properties.filter(move |property| property.is_named(name))
}

impl Validator {
    fn report(
        &mut self,
        component: &Component<'_>,
        property: Option<&Property<'_>>,
        kind: ViolationKind,
    ) {
        self.violations
            .push(Violation::new(component, property, kind));
    }

    fn calendar(&mut self, calendar: View<'_, '_, Calendar>) {
        let Some(property) = calendar.occurrences::<Method>().next() else {
            let kind = ViolationKind::MissingProperty { name: Method::NAME };
            return self.report(calendar.component(), None, kind);
        };
        // Methods which cannot be read are reported when validating the calendar as such.
        let Ok(method) = <Method as PropertyKind>::Codec::read(property) else {
            return;
        };

        const KINDS: [&str; 4] = [Event::NAME, Todo::NAME, Journal::NAME, FreeBusy::NAME];
        let subcomponents = &calendar.component().components;
        let mut components = Vec::new();
        for component in subcomponents {
            let kind = KINDS.into_iter().find(|name| component.is_named(name));
            components.extend(kind.map(|kind| (kind, component)));
        }
        let Some(&(kind, _)) = components.first() else {
            let kind = ViolationKind::MissingComponent {
                expected: "event, to-do, journal entry, or free/busy component",
            };
            return self.report(calendar.component(), None, kind);
        };

        let message = MESSAGES.iter().find(|message| {
            message.component == kind && matches!(method, Token::Known(m) if m == message.method)
        });
        let Some(message) = message else {
            let kind = ViolationKind::UnsuitableValue {
                name: Method::NAME,
                expected: match kind {
                    Journal::NAME => "PUBLISH, ADD, or CANCEL for a VJOURNAL",
                    FreeBusy::NAME => "PUBLISH, REQUEST, or REPLY for a VFREEBUSY",
                    _ => "one of the methods defined by RFC 5546",
                },
            };
            return self.report(calendar.component(), Some(property), kind);
        };

        // All components must be of the same kind.
        let (components, others): (Vec<_>, Vec<_>) = components
            .into_iter()
            .partition(|&(other, _)| other == kind);
        for (name, component) in others {
            let name = name.to_owned();
            self.report(component, None, ViolationKind::UnexpectedComponent { name });
        }
        for zone in calendar.children::<crate::component::TimeZone>() {
            self.time_zone(zone.component(), kind);
        }

        let components: Vec<_> = components
            .into_iter()
            .map(|(_, component)| component)
            .collect();
        self.relationships(message, &components);
        for component in &components {
            self.component(message, component);
        }
        self.request_statuses(&components);
    }

    fn time_zone(&mut self, zone: &Component<'_>, kind: &str) {
        if kind == FreeBusy::NAME {
            // All times must be in UTC.
            let name = zone.name().to_owned();
            return self.report(zone, None, ViolationKind::UnexpectedComponent { name });
        }
        // Erratum 3932.
        let observances = zone.components.iter();
        for observance in observances.filter(|component| {
            component.is_named(Standard::NAME) || component.is_named(Daylight::NAME)
        }) {
            if let Some(dates) = named(observance, RDate::NAME).next()
                && named(observance, RRule::NAME).next().is_some()
            {
                let kind = ViolationKind::Conflict {
                    name: RDate::NAME,
                    other: RRule::NAME,
                };
                self.report(observance, Some(dates), kind);
            }
        }
    }

    /// Checks the number of components, and whether they belong together.
    fn relationships(&mut self, message: &Message, components: &[&Component<'_>]) {
        let Some((first, others)) = components.split_first() else {
            return;
        };
        let uid = |component| {
            let property = named(component, Uid::NAME).next()?;
            let uid = property.read_as::<<Uid as PropertyKind>::Codec>().ok()?;
            Some((property, uid.as_str().to_owned()))
        };
        let expected = uid(first);
        for component in others {
            match message.count {
                Count::Any => {}
                Count::One => {
                    let name = message.component;
                    self.report(component, None, ViolationKind::RepeatedComponent { name });
                }
                Count::Related => {
                    if let (Some((_, expected)), Some((property, actual))) =
                        (&expected, uid(component))
                        && *expected != actual
                    {
                        let kind = ViolationKind::UnsuitableValue {
                            name: Uid::NAME,
                            expected: "the same for every component of a message with this METHOD",
                        };
                        self.report(component, Some(property), kind);
                    }
                }
            }
        }
    }

    fn component(&mut self, message: &Message, component: &Component<'_>) {
        for &name in message.required {
            if named(component, name).next().is_none() {
                self.report(component, None, ViolationKind::MissingProperty { name });
            }
        }
        for &name in message.forbidden {
            if let Some(property) = named(component, name).next() {
                let kind = ViolationKind::UnexpectedProperty { name };
                self.report(component, Some(property), kind);
            }
        }
        for &name in message.once {
            // Those which delegate, or have been delegated to, also mention the other party.
            let is_delegated = |property: &Property<'_>| {
                let mut params = property.params();
                params.any(|param| {
                    param.is_named(DelegatedTo::NAME) || param.is_named(DelegatedFrom::NAME)
                })
            };
            if let Some(property) = named(component, name).nth(1)
                && !(name == Attendee::NAME && named(component, name).any(is_delegated))
            {
                let kind = ViolationKind::RepeatedProperty { name };
                self.report(component, Some(property), kind);
            }
        }
        if !message.has_alarms {
            for alarm in &component.components {
                if alarm.is_named(crate::component::Alarm::NAME) {
                    let name = alarm.name().to_owned();
                    self.report(alarm, None, ViolationKind::UnexpectedComponent { name });
                }
            }
        }
        self.sequence(message, component);
        self.status(message, component);
        self.delegation(message, component);
    }

    fn sequence(&mut self, message: &Message, component: &Component<'_>) {
        if message.method == MethodValue::Add
            && let Some(property) = named(component, Sequence::NAME).next()
            && let Ok(0) = property.read_as::<<Sequence as PropertyKind>::Codec>()
        {
            let kind = ViolationKind::UnsuitableValue {
                name: Sequence::NAME,
                expected: "greater than 0",
            };
            self.report(component, Some(property), kind);
        }
    }

    fn status(&mut self, message: &Message, component: &Component<'_>) {
        let Some(property) = named(component, Status::NAME).next() else {
            return;
        };
        let Ok(status) = property.read_as::<<Status as PropertyKind>::Codec>() else {
            return;
        };
        let name = Status::NAME;
        let is_cancelled = status == StatusValue::Cancelled;
        let kind = match message.method {
            MethodValue::Cancel if !is_cancelled => ViolationKind::UnsuitableValue {
                name,
                expected: "CANCELLED if present",
            },
            // These list the statuses which the message "MAY" have, and this is not one of them.
            MethodValue::Request | MethodValue::Add | MethodValue::DeclineCounter
                if is_cancelled =>
            {
                ViolationKind::Inadvisable {
                    name,
                    advice: "not be CANCELLED, since there is a METHOD for that",
                }
            }
            _ => return,
        };
        self.report(component, Some(property), kind);
    }

    /// Checks that those who delegate their participation say to whom (RFC 5546 §3.2.2.3).
    fn delegation(&mut self, message: &Message, component: &Component<'_>) {
        if message.method != MethodValue::Reply {
            return;
        }
        for attendee in named(component, Attendee::NAME) {
            let is_delegated = matches!(
                attendee.param::<PartStat>(),
                Ok(Some(Token::Known(ParticipationStatus::Delegated)))
            );
            if is_delegated
                && !attendee
                    .params()
                    .any(|param| param.is_named(DelegatedTo::NAME))
            {
                let kind = ViolationKind::MissingParameter {
                    property: Attendee::NAME,
                    name: DelegatedTo::NAME,
                };
                self.report(component, Some(attendee), kind);
            }
        }
    }

    /// Checks that if a request failed, then it did so in its entirety (RFC 5546 §3.6).
    fn request_statuses(&mut self, components: &[&Component<'_>]) {
        let mut all = Vec::new();
        for component in components {
            let mut first = None;
            for property in named(component, RequestStatus::NAME) {
                let Ok(status) = property.read_as::<<RequestStatus as PropertyKind>::Codec>()
                else {
                    continue;
                };
                let class = status.code.class.as_u8();
                if *first.get_or_insert(class) != class {
                    let kind = ViolationKind::UnsuitableValue {
                        name: RequestStatus::NAME,
                        expected: "of the same class as every other in the component",
                    };
                    self.report(component, Some(property), kind);
                } else {
                    all.push((*component, property, class));
                }
            }
        }
        let is_any = |expected| all.iter().any(|&(_, _, class)| class == expected);
        let Some(expected) = [5, 3].into_iter().find(|&class| is_any(class)) else {
            return;
        };
        for (component, property, class) in all {
            if class != expected {
                let kind = ViolationKind::UnsuitableValue {
                    name: RequestStatus::NAME,
                    expected: "a failure, like those of other components in the message",
                };
                self.report(component, Some(property), kind);
            }
        }
    }
}
