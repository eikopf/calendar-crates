//! Validation of whole documents.

use std::{collections::HashSet, num::NonZeroUsize};

use crate::{
    codec,
    component::{
        self, Alarm, Calendar, ComponentKind, Daylight, Event, FreeBusy, Journal, Standard,
        TimeZone, Todo,
    },
    document::{Component, Document},
    error::ReadErrorKind,
    line::Property,
    param,
    property::{
        self, Action, Attach, Attendee, DateOrDateTime, Description, DtEnd, DtStart, Due,
        Duration as DurationProp, Method, Multiplicity, OnceIn, PropertyKind, RRule, Repeat, Rule,
        Summary, Trigger, TzId, Wire,
    },
    value::{
        AlarmAction, DateTimeOrDate, Duration, NominalDuration, Period, Sign, SignedDuration,
        TimeFormat, Token, TriggerRelation, TriggerValue, recurrence::Termination,
    },
    view::{Reading, View},
};

/// A way in which a document does not conform to the specifications.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// The name of the component in which the violation occurs.
    pub component: String,
    /// The 1-based line number of the offending property, or of the component if there is no such
    /// property. This is `None` if the property or component did not come from a source.
    pub source_line: Option<NonZeroUsize>,
    /// What the violation is.
    pub kind: ViolationKind,
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(line) = self.source_line {
            write!(f, "line {line}: ")?;
        }
        write!(f, "{}: {}", self.component, self.kind)
    }
}

impl std::error::Error for Violation {}

/// The kinds of [`Violation`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ViolationKind {
    /// A property which must always be present is not.
    #[error("{name} is missing")]
    MissingProperty {
        /// The name of the missing property.
        name: &'static str,
    },
    /// A component has none of the subcomponents of which it must have at least one.
    #[error("there must be at least one {expected}")]
    MissingComponent {
        /// A description of the expected components.
        expected: &'static str,
    },
    /// A property occurs more often than is permitted.
    #[error("{name} occurs more than once")]
    RepeatedProperty {
        /// The name of the property.
        name: &'static str,
    },
    /// A property occurs in a component for which it is not defined.
    #[error("{name} is not permitted here")]
    UnexpectedProperty {
        /// The name of the property.
        name: &'static str,
    },
    /// A component occurs within a component for which it is not defined.
    #[error("{name} is not permitted here")]
    UnexpectedComponent {
        /// The name of the subcomponent.
        name: String,
    },
    /// The value of a property cannot be read.
    #[error("invalid {name}: {kind}")]
    UnreadableProperty {
        /// The name of the property.
        name: &'static str,
        /// The reason it cannot be read.
        kind: ReadErrorKind,
    },
    /// The value of a parameter cannot be read.
    #[error("invalid {name} on {property}: {kind}")]
    UnreadableParameter {
        /// The name of the property.
        property: String,
        /// The name of the parameter.
        name: &'static str,
        /// The reason it cannot be read.
        kind: ReadErrorKind,
    },
    /// A parameter occurs more than once on the same property.
    #[error("{name} occurs more than once on {property}")]
    RepeatedParameter {
        /// The name of the property.
        property: String,
        /// The name of the parameter.
        name: String,
    },
    /// The value of a property can be read, but does not conform to its grammar.
    #[error("the value of {name} is not strictly well-formed")]
    NonconformingValue {
        /// The name of the property.
        name: &'static str,
    },
    /// The value of a parameter can be read, but does not conform to its grammar.
    #[error("the value of {name} on {property} is not strictly well-formed")]
    NonconformingParameter {
        /// The name of the property.
        property: String,
        /// The name of the parameter.
        name: &'static str,
    },
    /// The `VALUE` parameter is not consistent with the value, or is missing where it is required.
    #[error("{name} should have VALUE={actual}, but {}", match declared {
        Some(declared) => format!("has VALUE={declared}"),
        None => "has no VALUE".to_owned(),
    })]
    WrongValueType {
        /// The name of the property.
        name: &'static str,
        /// The declared value type.
        declared: Option<String>,
        /// The type of the value.
        actual: String,
    },
    /// Two properties occur together which are mutually exclusive.
    #[error("{name} cannot be combined with {other}")]
    Conflict {
        /// The name of the property.
        name: &'static str,
        /// The property with which it conflicts.
        other: &'static str,
    },
    /// Something is only permitted in combination with something else, which is missing.
    #[error("{subject} requires {required}")]
    Unsatisfied {
        /// A description of the dependent thing.
        subject: &'static str,
        /// A description of what it requires.
        required: &'static str,
    },
    /// A date or time takes a different form to the `DTSTART` of the same component, i.e. one is a
    /// date or a floating time, and the other is not.
    #[error("{name} does not take the same form as DTSTART")]
    MismatchedForm {
        /// The name of the property or rule part.
        name: &'static str,
    },
    /// An end does not occur after the start.
    #[error("{name} is not later than DTSTART")]
    NotAfterStart {
        /// The name of the property.
        name: &'static str,
    },
    /// The value of a property is not permitted in this context.
    #[error("{name} must be {expected}")]
    UnsuitableValue {
        /// The name of the property.
        name: &'static str,
        /// A description of the expected value.
        expected: &'static str,
    },
    /// The `TZID` parameter occurs on a date, on a time in UTC, or on a property which must be in UTC.
    #[error("TZID is not permitted on {property}, which is a date or must be in UTC")]
    InapplicableTimeZone {
        /// The name of the property.
        property: String,
    },
    /// The `TZID` parameter refers to a time zone which the calendar does not define.
    #[error("the time zone {tz_id:?} of {property} is not defined")]
    UndefinedTimeZone {
        /// The name of the property.
        property: String,
        /// The identifier of the time zone.
        tz_id: String,
    },
    /// A calendar defines the same time zone more than once.
    #[error("the time zone {tz_id:?} is defined more than once")]
    RepeatedTimeZone {
        /// The identifier of the time zone.
        tz_id: String,
    },
}

impl ViolationKind {
    /// Returns `true` iff this violates a guarantee of [`CheckedView`](crate::CheckedView).
    pub(crate) fn impedes_reading(&self) -> bool {
        matches!(
            self,
            Self::MissingProperty { .. } | Self::UnreadableProperty { .. }
        )
    }
}

impl Document<'_> {
    /// Checks the document against the specifications, returning every violation found.
    ///
    /// Many documents in circulation have violations, and most can be used regardless. To find out
    /// only whether a component can be read, use [`View::check`].
    ///
    /// ```
    /// use calico::Document;
    ///
    /// let source = b"BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:1\n\
    ///     DTSTAMP:20260101T000000Z\nDTSTART:20260102\nEND:VEVENT\nEND:VCALENDAR\n";
    /// let violations = Document::parse(source)?.validate();
    /// let messages: Vec<_> = violations.iter().map(ToString::to_string).collect();
    /// assert_eq!(messages, [
    ///     "line 1: VCALENDAR: PRODID is missing",
    ///     "line 6: VEVENT: DTSTART should have VALUE=DATE, but has no VALUE",
    /// ]);
    /// # Ok::<(), calico::StructureError>(())
    /// ```
    ///
    /// # Limitations
    ///
    /// The following are not checked:
    ///
    /// - recommendations, i.e. anything described as "SHOULD" rather than "MUST";
    /// - which parameters are permitted on which properties;
    /// - the requirements of particular scheduling methods (RFC 5546);
    /// - the content of recurrence sets and time zone definitions; and
    /// - properties, parameters, and components which `calico` does not define.
    ///
    /// Line endings, folding, and [skipped lines](Document::skipped) are not considered either,
    /// since they are not part of the tree.
    pub fn validate(&self) -> Vec<Violation> {
        let mut validator = Validator::default();
        for component in &self.components {
            validator.component(component, None);
            let is_misplaced = component::parents_of(component.name());
            if is_misplaced.is_some_and(|parents| !parents.is_empty()) {
                let name = component.name().to_owned();
                validator.report(component, None, ViolationKind::UnexpectedComponent { name });
            }
        }
        validator.violations
    }
}

impl Component<'_> {
    /// Like [`Document::validate`], but for a single component and its subcomponents.
    ///
    /// Rules which depend on the enclosing calendar are not checked unless this component is itself
    /// a calendar.
    pub fn validate(&self) -> Vec<Violation> {
        let mut validator = Validator::default();
        validator.component(self, None);
        validator.violations
    }
}

/// The properties of a calendar which affect its components.
struct Context {
    has_method: bool,
    time_zones: HashSet<String>,
}

#[derive(Default)]
struct Validator {
    context: Option<Context>,
    violations: Vec<Violation>,
}

/// Reads a property, ignoring errors since they are reported separately.
fn get<'t, 'a, C: ComponentKind, P: OnceIn<C>>(
    view: View<'t, 'a, C>,
) -> Option<Reading<'t, 'a, <P::Codec as property::Codec>::Value<'t>>> {
    view.get::<P>().ok().flatten()
}

fn form_of(property: &Property<'_>, value: &DateTimeOrDate) -> Form {
    match value {
        DateTimeOrDate::Date(_) => Form::Date,
        DateTimeOrDate::DateTime(date_time) => match date_time.marker {
            TimeFormat::Utc => Form::Utc,
            TimeFormat::Local => match codec::param_text(property, "TZID") {
                Some(tz_id) => Form::Zoned(tz_id.into_owned()),
                None => Form::Floating,
            },
        },
    }
}

/// The form of a date or time (RFC 5545 §3.3.5).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Form {
    Date,
    Floating,
    Utc,
    /// Relative to the time zone with this identifier.
    Zoned(String),
}

impl Form {
    /// Forms are only interchangeable if they are both dates, both floating, or both absolute.
    fn is_compatible_with(&self, other: &Self) -> bool {
        use Form::*;
        matches!(
            (self, other),
            (Date, Date) | (Floating, Floating) | (Utc | Zoned(_), Utc | Zoned(_))
        )
    }
}

impl Validator {
    fn report(
        &mut self,
        component: &Component<'_>,
        property: Option<&Property<'_>>,
        kind: ViolationKind,
    ) {
        self.violations.push(Violation {
            component: component.name().to_owned(),
            source_line: match property {
                Some(property) => property.source_line(),
                None => component.source_line(),
            },
            kind,
        });
    }

    fn component(&mut self, component: &Component<'_>, parent: Option<&Component<'_>>) {
        if let Some(calendar) = component.view::<Calendar>() {
            self.context = Some(self.calendar_context(calendar));
        }

        self.properties(component);
        if let Some(view) = component.view::<Calendar>() {
            if component.components.is_empty() {
                let expected = "component";
                self.report(
                    component,
                    None,
                    ViolationKind::MissingComponent { expected },
                );
            }
            self.positive_duration::<_, property::RefreshInterval>(view);
        } else if let Some(view) = component.view::<Event>() {
            self.event(view);
        } else if let Some(view) = component.view::<Todo>() {
            self.todo(view);
        } else if let Some(view) = component.view::<Journal>() {
            self.recurrence_ends(view.component(), get::<_, DtStart>(view), false);
        } else if let Some(view) = component.view::<FreeBusy>() {
            self.free_busy(view);
        } else if let Some(view) = component.view::<TimeZone>() {
            if view.children::<Standard>().next().is_none()
                && view.children::<Daylight>().next().is_none()
            {
                let expected = "STANDARD or DAYLIGHT";
                self.report(
                    component,
                    None,
                    ViolationKind::MissingComponent { expected },
                );
            }
        } else if let Some(view) = component.view::<Standard>() {
            self.observance(component, get::<_, DtStart>(view));
        } else if let Some(view) = component.view::<Daylight>() {
            self.observance(component, get::<_, DtStart>(view));
        } else if let Some(view) = component.view::<Alarm>() {
            self.alarm(view, parent);
        }

        let is_known = property::rules_for(component.name()).is_some();
        for child in &component.components {
            self.component(child, Some(component));
            let is_misplaced = component::parents_of(child.name())
                .is_some_and(|parents| !parents.iter().any(|p| component.is_named(p)));
            if is_known && is_misplaced {
                let name = child.name().to_owned();
                self.violations.push(Violation {
                    component: component.name().to_owned(),
                    source_line: child.source_line(),
                    kind: ViolationKind::UnexpectedComponent { name },
                });
            }
        }

        if component.view::<Calendar>().is_some() {
            self.context = None;
        }
    }

    fn calendar_context(&mut self, calendar: View<'_, '_, Calendar>) -> Context {
        let mut time_zones = HashSet::new();
        for zone in calendar.children::<TimeZone>() {
            if let Some(tz_id) = get::<_, TzId>(zone) {
                let name = tz_id.value.into_owned();
                if !time_zones.insert(name.clone()) {
                    let kind = ViolationKind::RepeatedTimeZone { tz_id: name };
                    self.report(zone.component(), Some(tz_id.property), kind);
                }
            }
        }
        Context {
            has_method: calendar.occurrences::<Method>().next().is_some(),
            time_zones,
        }
    }

    /// Checks everything which can be said of properties individually.
    fn properties(&mut self, component: &Component<'_>) {
        let rules = property::rules_for(component.name());
        for rule in rules.into_iter().flatten() {
            let mut occurrences = component
                .properties
                .iter()
                .filter(|p| p.is_named(rule.name));
            let first = occurrences.next();
            let Rule {
                name, multiplicity, ..
            } = *rule;
            if first.is_none() && multiplicity == Multiplicity::Required {
                self.report(component, None, ViolationKind::MissingProperty { name });
            }
            if multiplicity != Multiplicity::Many {
                for repeated in occurrences {
                    let kind = ViolationKind::RepeatedProperty { name };
                    self.report(component, Some(repeated), kind);
                }
            }
        }

        for property in &component.properties {
            if let Some(rules) = rules {
                if let Some(rule) = rules.iter().find(|rule| property.is_named(rule.name)) {
                    (rule.check)(property, &mut |kind| {
                        self.report(component, Some(property), kind)
                    });
                } else if let Some(name) = property::known_name(property) {
                    let kind = ViolationKind::UnexpectedProperty { name };
                    self.report(component, Some(property), kind);
                }
            }
            self.parameters(component, property);
            self.time_zone(component, property);
        }
    }

    fn parameters(&mut self, component: &Component<'_>, property: &Property<'_>) {
        for (i, parameter) in property.params().enumerate() {
            let property_name = || property.name().into_owned();
            if property
                .params()
                .take(i)
                .any(|p| p.is_named(&parameter.name()))
            {
                let kind = ViolationKind::RepeatedParameter {
                    property: property_name(),
                    name: parameter.name().into_owned(),
                };
                self.report(component, Some(property), kind);
            }
            let kind = match param::check(parameter) {
                Some((name, Err(kind))) => ViolationKind::UnreadableParameter {
                    property: property_name(),
                    name,
                    kind,
                },
                Some((name, Ok(false))) => ViolationKind::NonconformingParameter {
                    property: property_name(),
                    name,
                },
                Some((_, Ok(true))) | None => continue,
            };
            self.report(component, Some(property), kind);
        }
    }

    /// Checks that a time zone is applied to a local time, and is defined (RFC 5545 §3.2.19).
    fn time_zone(&mut self, component: &Component<'_>, property: &Property<'_>) {
        const LOCAL: [&str; 6] = [
            "DTSTART",
            "DTEND",
            "DUE",
            "RECURRENCE-ID",
            "EXDATE",
            "RDATE",
        ];
        const UTC: [&str; 5] = [
            "DTSTAMP",
            "CREATED",
            "LAST-MODIFIED",
            "COMPLETED",
            "ACKNOWLEDGED",
        ];

        let is_any = |names: &[&str]| names.iter().any(|name| property.is_named(name));
        if !is_any(&LOCAL) && !is_any(&UTC) {
            return;
        }
        let Some(tz_id) = codec::param_text(property, "TZID") else {
            return;
        };

        let name = || property.name().into_owned();
        let value = property.raw_value();
        let mut items = value.split(|&b| b == b',');
        if is_any(&UTC) || items.any(|item| item.contains(&b'Z') || !item.contains(&b'T')) {
            let kind = ViolationKind::InapplicableTimeZone { property: name() };
            self.report(component, Some(property), kind);
        } else if let Some(context) = &self.context
            // A solidus denotes a globally unique identifier.
            && !tz_id.starts_with('/')
            && !context.time_zones.contains(&*tz_id)
        {
            let kind = ViolationKind::UndefinedTimeZone {
                property: name(),
                tz_id: tz_id.into_owned(),
            };
            self.report(component, Some(property), kind);
        }
    }

    fn event(&mut self, view: View<'_, '_, Event>) {
        let start = get::<_, DtStart>(view);
        let has_start = view.occurrences::<DtStart>().next().is_some();
        if !has_start && self.context.as_ref().is_some_and(|c| !c.has_method) {
            let kind = ViolationKind::Unsatisfied {
                subject: "an event in a calendar without a METHOD",
                required: "DTSTART",
            };
            self.report(view.component(), None, kind);
        }
        self.end::<_, DtEnd>(view, start);
        self.duration(view, start);
        self.recurrence_ends(view.component(), start, false);
    }

    fn todo(&mut self, view: View<'_, '_, Todo>) {
        let start = get::<_, DtStart>(view);
        self.end::<_, Due>(view, start);
        self.duration(view, start);
        if let Some(duration) = view.occurrences::<DurationProp>().next()
            && view.occurrences::<DtStart>().next().is_none()
        {
            let kind = ViolationKind::Unsatisfied {
                subject: "DURATION",
                required: "DTSTART",
            };
            self.report(view.component(), Some(duration), kind);
        }
        self.recurrence_ends(view.component(), start, false);
    }

    /// Checks an end against a start and against any duration.
    fn end<C: ComponentKind, E: OnceIn<C, Codec = DateOrDateTime>>(
        &mut self,
        view: View<'_, '_, C>,
        start: Option<Reading<'_, '_, DateTimeOrDate>>,
    ) where
        DurationProp: OnceIn<C>,
    {
        if view.occurrences::<E>().next().is_some()
            && let Some(duration) = view.occurrences::<DurationProp>().next()
        {
            let kind = ViolationKind::Conflict {
                name: "DURATION",
                other: E::NAME,
            };
            self.report(view.component(), Some(duration), kind);
        }

        let (Some(start), Some(end)) = (start, get::<_, E>(view)) else {
            return;
        };
        let (start_form, end_form) = (
            form_of(start.property, &start.value),
            form_of(end.property, &end.value),
        );
        if !start_form.is_compatible_with(&end_form) {
            let kind = ViolationKind::MismatchedForm { name: E::NAME };
            self.report(view.component(), Some(end.property), kind);
        } else if start_form == end_form && !is_later(&end.value, &start.value) {
            // Times in different zones cannot be compared without knowing their offsets.
            let kind = ViolationKind::NotAfterStart { name: E::NAME };
            self.report(view.component(), Some(end.property), kind);
        }
    }

    fn duration<C: ComponentKind>(
        &mut self,
        view: View<'_, '_, C>,
        start: Option<Reading<'_, '_, DateTimeOrDate>>,
    ) where
        DurationProp: OnceIn<C>,
    {
        self.positive_duration::<_, DurationProp>(view);
        if let Some(duration) = get::<_, DurationProp>(view)
            && start.is_some_and(|start| start.value.is_date())
            && !matches!(
                duration.value.duration,
                Duration::Nominal(NominalDuration { exact: None, .. })
            )
        {
            let kind = ViolationKind::UnsuitableValue {
                name: "DURATION",
                expected: "a number of days or weeks, since DTSTART is a date",
            };
            self.report(view.component(), Some(duration.property), kind);
        }
    }

    fn positive_duration<C: ComponentKind, P>(&mut self, view: View<'_, '_, C>)
    where
        P: OnceIn<C, Codec = Wire<SignedDuration>>,
    {
        if let Some(duration) = get::<_, P>(view)
            && (duration.value.sign == Sign::Neg || is_zero(&duration.value.duration))
        {
            let kind = ViolationKind::UnsuitableValue {
                name: P::NAME,
                expected: "positive",
            };
            self.report(view.component(), Some(duration.property), kind);
        }
    }

    /// Checks the ends of any recurrence rules (RFC 5545 §3.3.10).
    fn recurrence_ends(
        &mut self,
        component: &Component<'_>,
        start: Option<Reading<'_, '_, DateTimeOrDate>>,
        is_observance: bool,
    ) {
        let Some(start) = start else {
            return;
        };
        let start = form_of(start.property, &start.value);
        for property in component
            .properties
            .iter()
            .filter(|p| p.is_named(RRule::NAME))
        {
            let Ok(rule) = property.read_as::<<RRule as PropertyKind>::Codec>() else {
                continue;
            };
            let Some(Termination::Until(until)) = &rule.termination else {
                continue;
            };
            let is_correct = match (until, &start) {
                (DateTimeOrDate::Date(_), start) => *start == Form::Date,
                (DateTimeOrDate::DateTime(_), Form::Date) => false,
                (DateTimeOrDate::DateTime(until), start) => {
                    let is_floating = *start == Form::Floating && !is_observance;
                    (until.marker == TimeFormat::Local) == is_floating
                }
            };
            if !is_correct {
                let kind = if is_observance {
                    ViolationKind::UnsuitableValue {
                        name: "UNTIL",
                        expected: "a time in UTC",
                    }
                } else {
                    ViolationKind::MismatchedForm { name: "UNTIL" }
                };
                self.report(component, Some(property), kind);
            }
        }
    }

    fn free_busy(&mut self, view: View<'_, '_, FreeBusy>) {
        let component = view.component();
        let (start, end) = (get::<_, DtStart>(view), get::<_, DtEnd>(view));
        for (name, reading) in [("DTSTART", start), ("DTEND", end)] {
            if let Some(reading) = reading
                && form_of(reading.property, &reading.value) != Form::Utc
            {
                let kind = ViolationKind::UnsuitableValue {
                    name,
                    expected: "a time in UTC",
                };
                self.report(component, Some(reading.property), kind);
            }
        }
        if let (Some(start), Some(end)) = (start, end)
            && !is_later(&end.value, &start.value)
        {
            let kind = ViolationKind::NotAfterStart { name: "DTEND" };
            self.report(component, Some(end.property), kind);
        }
        for periods in view.get_all::<property::FreeBusy>().flatten() {
            let is_utc = |period: &Period| match period {
                Period::Explicit { start, end } => {
                    start.marker == TimeFormat::Utc && end.marker == TimeFormat::Utc
                }
                Period::Start { start, .. } => start.marker == TimeFormat::Utc,
            };
            if !periods.value.iter().all(is_utc) {
                let kind = ViolationKind::UnsuitableValue {
                    name: "FREEBUSY",
                    expected: "in UTC",
                };
                self.report(component, Some(periods.property), kind);
            }
        }
    }

    /// Checks a `STANDARD` or `DAYLIGHT` component.
    fn observance(
        &mut self,
        component: &Component<'_>,
        start: Option<Reading<'_, '_, DateTimeOrDate>>,
    ) {
        if let Some(start) = start
            && form_of(start.property, &start.value) != Form::Floating
        {
            let kind = ViolationKind::UnsuitableValue {
                name: "DTSTART",
                expected: "a local time without a TZID",
            };
            self.report(component, Some(start.property), kind);
        }
        self.recurrence_ends(component, start, true);
    }

    fn alarm(&mut self, view: View<'_, '_, Alarm>, parent: Option<&Component<'_>>) {
        let component = view.component();
        self.positive_duration::<_, DurationProp>(view);

        let duration = view.occurrences::<DurationProp>().next();
        let repeat = view.occurrences::<Repeat>().next();
        for (present, absent, subject, required) in [
            (duration, repeat, "DURATION", "REPEAT"),
            (repeat, duration, "REPEAT", "DURATION"),
        ] {
            if present.is_some() && absent.is_none() {
                let kind = ViolationKind::Unsatisfied { subject, required };
                self.report(component, present, kind);
            }
        }

        if let Some(action) = get::<_, Action>(view) {
            let has_description = view.occurrences::<Description>().next().is_some();
            let has_summary = view.occurrences::<Summary>().next().is_some();
            let has_attendee = view.occurrences::<Attendee>().next().is_some();
            let mut require = |subject, required, is_satisfied: bool| {
                if !is_satisfied {
                    let kind = ViolationKind::Unsatisfied { subject, required };
                    self.report(component, Some(action.property), kind);
                }
            };
            match action.value {
                Token::Known(AlarmAction::Display) => {
                    require("a DISPLAY alarm", "DESCRIPTION", has_description);
                }
                Token::Known(AlarmAction::Email) => {
                    require("an EMAIL alarm", "DESCRIPTION", has_description);
                    require("an EMAIL alarm", "SUMMARY", has_summary);
                    require("an EMAIL alarm", "ATTENDEE", has_attendee);
                }
                Token::Known(AlarmAction::Audio) => {
                    for attach in view.occurrences::<Attach>().skip(1) {
                        let kind = ViolationKind::RepeatedProperty { name: "ATTACH" };
                        self.report(component, Some(attach), kind);
                    }
                }
                _ => {}
            }
        }

        if let Some(trigger) = get::<_, Trigger>(view)
            && let TriggerValue::Duration(_) = trigger.value
            && let Some(parent) = parent
        {
            let has = |name| parent.properties.iter().any(|p| p.is_named(name));
            let has_end = |name| has(name) || (has("DTSTART") && has("DURATION"));
            let is_event = parent.view::<Event>().is_some();
            let is_todo = parent.view::<Todo>().is_some();
            let relation = trigger.property.param::<param::Related>().ok().flatten();
            let unsatisfied = match relation {
                Some(TriggerRelation::End) if is_event => {
                    (!has_end("DTEND")).then_some("DTEND, or DTSTART and DURATION, in the event")
                }
                Some(TriggerRelation::End) if is_todo => {
                    (!has_end("DUE")).then_some("DUE, or DTSTART and DURATION, in the to-do")
                }
                Some(TriggerRelation::End) => None,
                _ => ((is_event || is_todo) && !has("DTSTART"))
                    .then_some("DTSTART in the enclosing component"),
            };
            if let Some(required) = unsatisfied {
                let kind = ViolationKind::Unsatisfied {
                    subject: "a relative TRIGGER",
                    required,
                };
                self.report(component, Some(trigger.property), kind);
            }
        }
    }
}

fn is_zero(duration: &Duration) -> bool {
    let exact = match duration {
        Duration::Exact(exact) => Some(exact),
        Duration::Nominal(NominalDuration {
            weeks: 0,
            days: 0,
            exact,
        }) => exact.as_ref(),
        Duration::Nominal(_) => return false,
    };
    exact.is_none_or(|exact| (exact.hours, exact.minutes, exact.seconds) == (0, 0, 0))
}

/// Compares two values which take the same form.
fn is_later(a: &DateTimeOrDate, b: &DateTimeOrDate) -> bool {
    match (a, b) {
        (DateTimeOrDate::Date(a), DateTimeOrDate::Date(b)) => a > b,
        (DateTimeOrDate::DateTime(a), DateTimeOrDate::DateTime(b)) => {
            (a.date, a.time) > (b.date, b.time)
        }
        _ => true,
    }
}
