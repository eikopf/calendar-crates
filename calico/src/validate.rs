//! Validation of whole documents.

use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    num::NonZeroUsize,
};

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
        Summary, Trigger, TzId, TzOffsetFrom, TzOffsetTo, Wire,
    },
    value::{
        AlarmAction, DateTime, DateTimeOrDate, Duration, NominalDuration, ParticipationStatus,
        Period, Sign, SignedDuration, Status, TimeFormat, Token, TriggerRelation, TriggerValue,
        Utc,
        recurrence::{FreqByRules, Termination},
        zone::{CustomTimeZone, TimeZone as _, Transition},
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

impl Violation {
    pub(crate) fn new(
        component: &Component<'_>,
        property: Option<&Property<'_>>,
        kind: ViolationKind,
    ) -> Self {
        Self {
            component: component.name().to_owned(),
            source_line: match property {
                Some(property) => property.source_line(),
                None => component.source_line(),
            },
            kind,
        }
    }

    /// How binding the violated rule is.
    pub fn level(&self) -> Level {
        self.kind.level()
    }
}

/// How binding a rule is (RFC 2119).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// The rule is recommended, i.e. there may be good reasons not to follow it.
    Recommendation,
    /// The rule is mandatory.
    Requirement,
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
    /// A component occurs more often than is permitted.
    #[error("{name} occurs more than once")]
    RepeatedComponent {
        /// The name of the component.
        name: &'static str,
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
    /// A parameter is required on a property, but is missing.
    #[error("{name} is missing on {property}")]
    MissingParameter {
        /// The name of the property.
        property: &'static str,
        /// The name of the parameter.
        name: &'static str,
    },
    /// The value of a parameter is not permitted in this context.
    #[error("{name} on {property} must {expected}")]
    UnsuitableParameter {
        /// The name of the property.
        property: &'static str,
        /// The name of the parameter.
        name: &'static str,
        /// A description of what is expected.
        expected: &'static str,
    },
    /// A parameter occurs on a property for which it is not defined.
    ///
    /// This is a [recommendation](Level::Recommendation), because the grammar permits any registered
    /// parameter on any property, even though the parameter has no meaning there.
    #[error("{name} is not defined for {property}")]
    UndefinedParameter {
        /// The name of the property.
        property: &'static str,
        /// The name of the parameter.
        name: &'static str,
    },
    /// A property does not follow a recommendation.
    #[error("{name} should {advice}")]
    Inadvisable {
        /// The name of the property.
        name: &'static str,
        /// A description of what is recommended.
        advice: &'static str,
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
    #[error("TZID cannot be used with {property}, which is or must be a date or a time in UTC")]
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
    /// A time precedes the first `STANDARD` or `DAYLIGHT` component of its time zone, which therefore does
    /// not define the offset at that time.
    #[error("the time zone {tz_id:?} is not defined at the time of {property}")]
    IncompleteTimeZone {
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
    /// How binding the violated rule is.
    pub fn level(&self) -> Level {
        match self {
            Self::UndefinedParameter { .. } | Self::Inadvisable { .. } => Level::Recommendation,
            _ => Level::Requirement,
        }
    }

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
    /// This includes [recommendations](Level::Recommendation) as well as requirements. Many documents
    /// in circulation have violations of both, and most can be used regardless. To find out only
    /// whether a component can be read, use [`View::check`].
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
    /// - the requirements of scheduling messages, for which there is
    ///   [another method](crate::View::validate_message);
    /// - whether time zones agree with others of the same name, such as those of the IANA database;
    /// - recommendations which concern judgement or the behaviour of software, such as when to use
    ///   floating times, or how to generate a `UID`; and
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

/// The properties which are always in UTC.
const UTC: [&str; 5] = [
    "DTSTAMP",
    "CREATED",
    "LAST-MODIFIED",
    "COMPLETED",
    "ACKNOWLEDGED",
];

/// The properties of a calendar which affect its components.
struct Context {
    has_method: bool,
    /// The time zones by their identifiers. Those which cannot be evaluated have no value.
    time_zones: HashMap<String, Option<CustomTimeZone>>,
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
        self.violations
            .push(Violation::new(component, property, kind));
    }

    fn component(&mut self, component: &Component<'_>, parent: Option<&Component<'_>>) {
        if let Some(calendar) = component.view::<Calendar>() {
            self.context = Some(self.calendar_context(calendar));
        }

        self.properties(component);
        self.repetitions(component);
        self.recurrence_parts(component);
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
            let permitted = [Status::Draft, Status::Final, Status::Cancelled];
            self.status(view, &permitted, "one of DRAFT, FINAL, and CANCELLED");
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
            if let Some(url) = get::<_, property::TzUrl>(view)
                && has_scheme(url.value.as_str(), "file")
            {
                let kind = ViolationKind::Inadvisable {
                    name: "TZURL",
                    advice: "be accessible to others, rather than being a file",
                };
                self.report(component, Some(url.property), kind);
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
        let mut time_zones = HashMap::new();
        for zone in calendar.children::<TimeZone>() {
            if let Some(tz_id) = get::<_, TzId>(zone) {
                let name = tz_id.value.into_owned();
                if let Entry::Vacant(entry) = time_zones.entry(name.clone()) {
                    // The causes of errors are reported separately.
                    let evaluated = zone.evaluate().ok();
                    if let Some(evaluated) = &evaluated {
                        self.offsets(zone, evaluated);
                    }
                    entry.insert(evaluated);
                } else {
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

    /// Checks that each change to the offset of a time zone starts with the offset which is in effect
    /// (RFC 5545 §3.8.3.3).
    fn offsets(&mut self, view: View<'_, '_, TimeZone>, zone: &CustomTimeZone) {
        // Inconsistencies are due to changes in the rules, or to the lack of a rule. This suffices for
        // the entire history of every zone of the IANA database.
        const MAX: usize = 500;

        let mut previous: Option<Transition> = None;
        let mut inconsistent = Vec::new();
        for transition in zone.transitions().take(MAX) {
            let offsets = (transition.offset_from, transition.offset_to);
            if previous.is_some_and(|previous| {
                // It is common for a rule to repeat while it has no effect, and this is harmless.
                previous.offset_to != transition.offset_from
                    && previous.offset_to != transition.offset_to
            }) && !inconsistent.contains(&offsets)
            {
                inconsistent.push(offsets);
            }
            previous = Some(transition);
        }
        for component in &view.component().components {
            let offsets = if let Some(view) = component.view::<Standard>() {
                (get::<_, TzOffsetFrom>(view), get::<_, TzOffsetTo>(view))
            } else if let Some(view) = component.view::<Daylight>() {
                (get::<_, TzOffsetFrom>(view), get::<_, TzOffsetTo>(view))
            } else {
                continue;
            };
            if let (Some(from), Some(to)) = offsets
                && inconsistent.contains(&(from.value, to.value))
            {
                let kind = ViolationKind::Inadvisable {
                    name: "TZOFFSETFROM",
                    advice: "always be the offset which was previously in effect",
                };
                self.report(component, Some(from.property), kind);
            }
        }
    }

    /// Converts a time to UTC, if it refers to a time zone which is known.
    fn to_utc(&self, form: &Form, value: &DateTimeOrDate) -> Option<DateTime<Utc>> {
        let DateTimeOrDate::DateTime(date_time) = value else {
            return None;
        };
        match form {
            Form::Utc => date_time.to_utc(),
            Form::Zoned(tz_id) => {
                let zone = self.context.as_ref()?.time_zones.get(tz_id)?.as_ref()?;
                Some(zone.to_utc(date_time.to_local()?))
            }
            Form::Date | Form::Floating => None,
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
                    self.context_of_parameters(component, property, rule);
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
            let Some(checked) = param::check(parameter) else {
                continue;
            };
            let name = checked.name;
            match checked.conforms {
                Ok(true) => {}
                Ok(false) => {
                    let property_name = property_name();
                    let kind = ViolationKind::NonconformingParameter {
                        property: property_name,
                        name,
                    };
                    self.report(component, Some(property), kind);
                }
                Err(kind) => {
                    let kind = ViolationKind::UnreadableParameter {
                        property: property_name(),
                        name,
                        kind,
                    };
                    self.report(component, Some(property), kind);
                }
            }

            // A misapplied time zone is prohibited explicitly, and so is reported separately.
            let is_reported = name == "TZID" && UTC.iter().any(|name| property.is_named(name));
            if let Some(property_name) = property::known_name(property)
                && let Some(properties) = checked.properties
                && !properties.contains(&property_name)
                && !is_reported
            {
                let kind = ViolationKind::UndefinedParameter {
                    property: property_name,
                    name,
                };
                self.report(component, Some(property), kind);
            }
        }
    }

    /// Checks the parameters of a known property which depend on its value or component.
    fn context_of_parameters(
        &mut self,
        component: &Component<'_>,
        property: &Property<'_>,
        rule: &Rule,
    ) {
        let name = rule.name;
        let mut report = |kind| self.report(component, Some(property), kind);
        let has = |name| property.params().any(|param| param.is_named(name));
        let missing = |parameter| ViolationKind::MissingParameter {
            property: name,
            name: parameter,
        };
        let unsuitable = |parameter, expected| ViolationKind::UnsuitableParameter {
            property: name,
            name: parameter,
            expected,
        };

        let value_type = codec::param_text(property, "VALUE");
        let is_type = |ty| {
            let value_type = value_type.as_ref();
            value_type.is_some_and(|value_type| value_type.eq_ignore_ascii_case(ty))
        };
        if is_type("BINARY") && !has("ENCODING") {
            report(missing("ENCODING"));
        }
        if matches!(name, "ATTACH" | "IMAGE") && codec::is_binary(property) {
            let advice = "refer to a URI rather than containing the data itself";
            report(ViolationKind::Inadvisable { name, advice });
            if !has("FMTTYPE") {
                let advice = "have a FMTTYPE, since it contains data";
                report(ViolationKind::Inadvisable { name, advice });
            }
        }
        if name == "STRUCTURED-DATA" {
            // Text is the default as far as reading is concerned.
            let is_uri = is_type("URI");
            if !is_uri && !has("FMTTYPE") {
                report(missing("FMTTYPE"));
            }
            if !has("SCHEMA") {
                report(match is_uri {
                    false => missing("SCHEMA"),
                    true => ViolationKind::Inadvisable {
                        name,
                        advice: "have a SCHEMA",
                    },
                });
            }
        }

        if has("ORDER") && rule.multiplicity != Multiplicity::Many {
            report(unsuitable(
                "ORDER",
                "not occur, since the property cannot be repeated",
            ));
        }
        if name == "TRIGGER" && has("RELATED") && is_type("DATE-TIME") {
            report(ViolationKind::UndefinedParameter {
                property: "TRIGGER with an absolute time",
                name: "RELATED",
            });
        }
        if let Ok(Some(uri)) = property.param::<param::SentBy>()
            && !has_scheme(uri.as_str(), "mailto")
        {
            report(unsuitable("SENT-BY", "be a mailto URI"));
        }
        if let Ok(Some(email)) = property.param::<param::Email>()
            && let Ok(address) = property.read_as::<property::UriRef>()
            && let Some((scheme, address)) = address.as_str().split_once(':')
            && scheme.eq_ignore_ascii_case("mailto")
            && address.eq_ignore_ascii_case(&email)
        {
            let advice = "not have an EMAIL which is the same as its value";
            report(ViolationKind::Inadvisable { name, advice });
        }
        if let Ok(Some(Token::Known(status))) = property.param::<param::PartStat>() {
            use ParticipationStatus::*;
            // To-dos permit every known status, and other components do not restrict them.
            if component.is_named(Event::NAME) && matches!(status, Completed | InProcess) {
                report(unsuitable(
                    "PARTSTAT",
                    "be a status which applies to events",
                ));
            }
            let is_journal = component.is_named(Journal::NAME);
            if is_journal && !matches!(status, NeedsAction | Accepted | Declined) {
                report(unsuitable(
                    "PARTSTAT",
                    "be a status which applies to journals",
                ));
            }
        }
    }

    /// Checks a status, the possible values of which depend on the component.
    fn status<C: ComponentKind>(
        &mut self,
        view: View<'_, '_, C>,
        permitted: &[Status],
        expected: &'static str,
    ) where
        property::Status: OnceIn<C>,
    {
        if let Some(status) = get::<_, property::Status>(view)
            && !permitted.contains(&status.value)
        {
            let kind = ViolationKind::UnsuitableValue {
                name: "STATUS",
                expected,
            };
            self.report(view.component(), Some(status.property), kind);
        }
    }

    /// Checks relationships between occurrences of the same property.
    fn repetitions(&mut self, component: &Component<'_>) {
        let named = |name| {
            component
                .properties
                .iter()
                .filter(move |p| p.is_named(name))
        };
        for rule in named("RRULE").skip(1) {
            let kind = ViolationKind::Inadvisable {
                name: "RRULE",
                advice: "not occur more than once",
            };
            self.report(component, Some(rule), kind);
        }

        // Unless there is only one, exactly one description must not be derived from the others.
        if named("STYLED-DESCRIPTION").nth(1).is_some() {
            let is_derived = |property: &&Property<'_>| {
                matches!(property.param::<param::Derived>(), Ok(Some(true)))
            };
            let originals = named("STYLED-DESCRIPTION").filter(|p| !is_derived(p));
            let kind = ViolationKind::UnsuitableParameter {
                property: "STYLED-DESCRIPTION",
                name: "DERIVED",
                expected: "be TRUE on all but one occurrence",
            };
            if originals.clone().next().is_none() {
                self.report(component, None, kind.clone());
            }
            for original in originals.skip(1) {
                self.report(component, Some(original), kind.clone());
            }
        }

        if component.is_named(Calendar::NAME) {
            for name in ["NAME", "DESCRIPTION"] {
                let mut languages = HashSet::new();
                for property in named(name) {
                    let language = codec::param_text(property, "LANGUAGE").unwrap_or_default();
                    if !languages.insert(language.to_ascii_lowercase()) {
                        let kind = ViolationKind::UnsuitableValue {
                            name,
                            expected: "in a different language each time it occurs",
                        };
                        self.report(component, Some(property), kind);
                    }
                }
            }
        }
    }

    /// Checks that a time zone is applied to a local time, and is defined (RFC 5545 §3.2.19).
    fn time_zone(&mut self, component: &Component<'_>, property: &Property<'_>) {
        let is_any = |names: &[&str]| names.iter().any(|name| property.is_named(name));
        if !is_any(&param::ZONED) && !is_any(&UTC) {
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
            && !context.time_zones.contains_key(&*tz_id)
        {
            let kind = ViolationKind::UndefinedTimeZone {
                property: name(),
                tz_id: tz_id.into_owned(),
            };
            self.report(component, Some(property), kind);
        } else if let Some(context) = &self.context
            && let Some(Some(zone)) = context.time_zones.get(&*tz_id)
            // Lists of times are not considered.
            && let Ok(DateTimeOrDate::DateTime(time)) = property.read_as::<DateOrDateTime>()
            && let Some(time) = time.to_local()
            && !zone.covers(zone.to_utc(time))
        {
            let kind = ViolationKind::IncompleteTimeZone {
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
        let permitted = [Status::Tentative, Status::Confirmed, Status::Cancelled];
        self.status(
            view,
            &permitted,
            "one of TENTATIVE, CONFIRMED, and CANCELLED",
        );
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
        let permitted = [
            Status::NeedsAction,
            Status::Completed,
            Status::InProcess,
            Status::Cancelled,
        ];
        let expected = "one of NEEDS-ACTION, COMPLETED, IN-PROCESS, and CANCELLED";
        self.status(view, &permitted, expected);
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
            return;
        }
        let start_and_end = (
            self.to_utc(&start_form, &start.value),
            self.to_utc(&end_form, &end.value),
        );
        let is_later = match start_and_end {
            (Some(start), Some(end)) => (end.date, end.time) > (start.date, start.time),
            // Times in different zones cannot be compared without knowing their offsets.
            _ => start_form != end_form || is_later(&end.value, &start.value),
        };
        if !is_later {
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

    /// Checks restrictions on how the parts of a recurrence rule may be combined (RFC 5545 §3.3.10).
    fn recurrence_parts(&mut self, component: &Component<'_>) {
        let starts_with_date = component.properties.iter().any(|property| {
            property.is_named(DtStart::NAME)
                && property
                    .read_as::<DateOrDateTime>()
                    .is_ok_and(|start| start.is_date())
        });
        for property in &component.properties {
            let is_rule = property.is_named("RRULE") || property.is_named("EXRULE");
            if !is_rule {
                continue;
            }
            let Ok(rule) = property.read_as::<<RRule as PropertyKind>::Codec>() else {
                continue;
            };
            let by = &rule.core_by_rules;
            let (by_month_day, by_year_day, by_week_no) = match &rule.freq {
                FreqByRules::Secondly(by) | FreqByRules::Minutely(by) | FreqByRules::Hourly(by) => {
                    (by.by_month_day.is_some(), by.by_year_day.is_some(), false)
                }
                FreqByRules::Daily(by) | FreqByRules::Monthly(by) => {
                    (by.by_month_day.is_some(), false, false)
                }
                FreqByRules::Weekly => (false, false, false),
                FreqByRules::Yearly(by) => (
                    by.by_month_day.is_some(),
                    by.by_year_day.is_some(),
                    by.by_week_no.is_some(),
                ),
            };
            let has_time = by.by_hour.is_some() || by.by_minute.is_some() || by.by_second.is_some();
            let has_date = by.by_month.is_some()
                || by.by_day.is_some()
                || by_month_day
                || by_year_day
                || by_week_no;

            let is_numbered = by
                .by_day
                .iter()
                .flat_map(|days| days.iter())
                .any(|day| day.ordinal.is_some());
            let may_be_numbered = match rule.freq {
                FreqByRules::Monthly(_) => true,
                FreqByRules::Yearly(_) => !by_week_no,
                _ => false,
            };
            if is_numbered && !may_be_numbered {
                let kind = ViolationKind::UnsuitableValue {
                    name: "BYDAY",
                    expected: "without numbers, unless FREQ is MONTHLY, or is YEARLY without BYWEEKNO",
                };
                self.report(component, Some(property), kind);
            }
            if by.by_set_pos.is_some() && !has_time && !has_date {
                let kind = ViolationKind::Unsatisfied {
                    subject: "BYSETPOS",
                    required: "another BY part",
                };
                self.report(component, Some(property), kind);
            }
            if has_time && starts_with_date {
                let kind = ViolationKind::Conflict {
                    name: "BYHOUR, BYMINUTE, or BYSECOND",
                    other: "a DTSTART which is a date",
                };
                self.report(component, Some(property), kind);
            }
        }
    }

    /// Checks that the start is an occurrence of the recurrence rule. Otherwise, the recurrence set is
    /// undefined (RFC 5545 §3.8.5.3).
    fn recurrence_start(
        &mut self,
        component: &Component<'_>,
        start: Option<Reading<'_, '_, DateTimeOrDate>>,
    ) {
        let Some(start) = start else {
            return;
        };
        for property in component
            .properties
            .iter()
            .filter(|p| p.is_named(RRule::NAME))
        {
            let Ok(mut rule) = property.read_as::<<RRule as PropertyKind>::Codec>() else {
                continue;
            };
            // The end is irrelevant to the first occurrence, and may be relative to a time zone.
            rule.termination = None;
            let first = match start.value {
                DateTimeOrDate::DateTime(start) => rule
                    .matches(start)
                    .map(|mut occurrences| occurrences.next().map(DateTimeOrDate::DateTime)),
                DateTimeOrDate::Date(start) => rule
                    .matching_dates(start)
                    .map(|mut dates| dates.next().map(DateTimeOrDate::Date)),
            };
            let advice = match first {
                Ok(Some(first)) if first == start.value => continue,
                Ok(Some(_)) => "be an occurrence of the RRULE",
                Ok(None) => "be an occurrence of the RRULE, which has none",
                // Nothing can be said about rules which cannot be expanded.
                Err(_) => continue,
            };
            let kind = ViolationKind::Inadvisable {
                name: "DTSTART",
                advice,
            };
            self.report(component, Some(property), kind);
        }
    }

    /// Checks the ends of any recurrence rules (RFC 5545 §3.3.10).
    fn recurrence_ends(
        &mut self,
        component: &Component<'_>,
        start: Option<Reading<'_, '_, DateTimeOrDate>>,
        is_observance: bool,
    ) {
        self.recurrence_start(component, start);
        let Some(start) = start else {
            return;
        };
        let start = form_of(start.property, &start.value);

        let rules = component.properties.iter();
        for property in rules.filter(|p| p.is_named(RRule::NAME) || p.is_named("EXRULE")) {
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
        let mut has_periods = false;
        for property in &component.properties {
            has_periods |= property.is_named("FREEBUSY");
            for name in ["DTSTART", "DTEND"] {
                if has_periods && property.is_named(name) {
                    let advice = "precede every FREEBUSY";
                    let kind = ViolationKind::Inadvisable { name, advice };
                    self.report(component, Some(property), kind);
                }
            }
        }

        let mut last_period = None;
        for periods in view.get_all::<property::FreeBusy>().flatten() {
            // Ends given as durations are not resolved, so that order is only checked by start.
            let starts = periods.value.iter().map(|period| match period {
                Period::Explicit { start, .. } | Period::Start { start, .. } => {
                    (start.date, start.time)
                }
            });
            for start in starts {
                if last_period.is_some_and(|last| start < last) {
                    let kind = ViolationKind::Inadvisable {
                        name: "FREEBUSY",
                        advice: "be sorted in ascending order",
                    };
                    self.report(component, Some(periods.property), kind);
                    break;
                }
                last_period = Some(start);
            }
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

fn has_scheme(uri: &str, scheme: &str) -> bool {
    uri.split_once(':')
        .is_some_and(|(s, _)| s.eq_ignore_ascii_case(scheme))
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
