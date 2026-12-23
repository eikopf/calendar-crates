//! Validation of whole objects (§1.7).

use serde_json::{Map, Value};

use crate::{
    codec::Codec,
    error::{ReadErrorKind, join},
    object::{Event, Group, Link, Location, Object, ObjectKind, Participant},
    patch::PatchErrorKind,
    property::{self, Presence, Property, PropertyOf, rules_for},
    value::{Id, Version},
};

/// A way in which an object does not conform to the specification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// The path of the offending value, or of the object if something is missing from it. This is a
    /// sequence of property names, map keys, and array indices, separated by `/`.
    pub path: String,
    /// What the violation is.
    pub kind: ViolationKind,
}

impl Violation {
    /// How binding the violated rule is.
    pub fn level(&self) -> Level {
        match self.kind {
            ViolationKind::NotInVersion { .. } => Level::Recommendation,
            _ => Level::Requirement,
        }
    }
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if !self.path.is_empty() {
            write!(f, "{}: ", self.path)?;
        }
        write!(f, "{}", self.kind)
    }
}

impl std::error::Error for Violation {}

/// How binding a rule is (RFC 2119).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// The rule is recommended, i.e. there may be good reasons not to follow it.
    Recommendation,
    /// The rule is mandatory.
    Requirement,
}

/// The kinds of [`Violation`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ViolationKind {
    /// A mandatory property is missing.
    #[error("{name} is missing")]
    MissingProperty {
        /// The name of the property.
        name: &'static str,
    },
    /// The value cannot be read.
    #[error(transparent)]
    Unreadable(ReadErrorKind),
    /// The value can be read, but is not strictly valid. For example, it may be in the wrong case, or
    /// only be valid in another version.
    #[error("the value is not strictly valid in version {version}")]
    Nonconforming {
        /// The version of the object.
        version: Version,
    },
    /// The name of the property is neither one which could be registered, nor one which starts with
    /// the domain name of a vendor.
    #[error("this is not a valid name")]
    InvalidName,
    /// The name of the property only differs in case from one which is defined.
    #[error("this should be named {expected}")]
    MiscasedName {
        /// The correct name.
        expected: &'static str,
    },
    /// The property is not defined in the version of the object, but is in another.
    ///
    /// This is a [recommendation](Level::Recommendation), since such properties may be reserved for
    /// extensions.
    #[error("this is not defined in version {version}")]
    NotInVersion {
        /// The version of the object.
        version: Version,
    },
    /// The property is only permitted in combination with another, which is missing.
    #[error("this requires {required}")]
    Unsatisfied {
        /// A description of what is required.
        required: &'static str,
    },
    /// The property is not permitted in combination with another.
    #[error("this cannot be combined with {other}")]
    Conflict {
        /// The name of the other property.
        other: &'static str,
    },
    /// The value is not permitted in this context.
    #[error("this must be {expected}")]
    UnsuitableValue {
        /// A description of the expected value.
        expected: &'static str,
    },
    /// The changes for an occurrence cannot be applied.
    #[error(transparent)]
    InvalidPatch(PatchErrorKind),
}

impl<K: ObjectKind> Object<K>
where
    property::Version: PropertyOf<K>,
{
    /// Checks that the object conforms to the version of JSCalendar which it declares, including
    /// every object within it.
    ///
    /// An object which does not declare a version is checked against version 1.0, i.e. RFC 8984.
    ///
    /// ```
    /// use jscalendar::{Object, object::Event};
    ///
    /// let event = Object::<Event>::parse(r#"{
    ///     "@type": "Event",
    ///     "version": "2.0",
    ///     "uid": "1",
    ///     "start": "2026-01-05T12:00:00",
    ///     "locations": {"a": {"name": 5}}
    /// }"#)?;
    /// let violations: Vec<_> = event.validate().iter().map(ToString::to_string).collect();
    /// assert_eq!(
    ///     violations,
    ///     ["updated is missing", "locations/a/name: expected a string, not a number"],
    /// );
    /// # Ok::<(), jscalendar::ParseError>(())
    /// ```
    ///
    /// # Limitations
    ///
    /// The following are not checked:
    ///
    /// - whether time zones exist;
    /// - whether unknown values, types, and properties are registered;
    /// - whether the end of a recurrence rule can be reached; and
    /// - rules about how software should behave, such as when to increment `sequence`.
    pub fn validate(&self) -> Vec<Violation> {
        let mut validator = Validator {
            version: self.version().unwrap_or(Version::V1),
            violations: Vec::new(),
        };
        validator.object("", K::NAME, self.as_map());
        validator.violations
    }
}

struct Validator {
    version: Version,
    violations: Vec<Violation>,
}

type Json = Map<String, Value>;

/// Returns `true` iff a property is present and not `null`.
fn has(map: &Json, name: &str) -> bool {
    map.get(name).is_some_and(|value| !value.is_null())
}

/// Properties which require another in the same object. The last is the first version to do so.
const REQUIREMENTS: [(&str, &str, &str, Version); 15] = {
    const P: &str = Participant::NAME;
    const E: &str = Event::NAME;
    const ADDRESS: &str = property::CalendarAddress::NAME;
    const V1: Version = Version::V1;
    const V2: Version = Version::V2;
    [
        (
            E,
            property::RecurrenceIdTimeZone::NAME,
            property::RecurrenceId::NAME,
            V1,
        ),
        (E, property::EndTimeZone::NAME, property::TimeZone::NAME, V2),
        (
            E,
            property::SentBy::NAME,
            property::OrganizerCalendarAddress::NAME,
            V2,
        ),
        (
            E,
            property::MainLocationId::NAME,
            property::Locations::NAME,
            V2,
        ),
        (
            P,
            property::DescriptionContentType::NAME,
            property::Description::NAME,
            V2,
        ),
        (P, property::Email::NAME, ADDRESS, V2),
        (P, property::Kind::NAME, ADDRESS, V2),
        (P, property::Role::NAME, ADDRESS, V2),
        (P, property::IsOwner::NAME, ADDRESS, V2),
        (P, property::ParticipationStatus::NAME, ADDRESS, V2),
        (P, property::ExpectReply::NAME, ADDRESS, V2),
        (P, property::SentBy::NAME, ADDRESS, V2),
        (P, property::DelegatedTo::NAME, ADDRESS, V2),
        (P, property::DelegatedFrom::NAME, ADDRESS, V2),
        (P, property::MemberOf::NAME, ADDRESS, V2),
    ]
};

/// Properties which must be omitted rather than being empty.
const NOT_EMPTY: [(&str, &str); 5] = [
    (Location::NAME, property::Links::NAME),
    (Participant::NAME, property::Links::NAME),
    (Participant::NAME, property::DelegatedTo::NAME),
    (Participant::NAME, property::DelegatedFrom::NAME),
    (Participant::NAME, property::MemberOf::NAME),
];

/// Returns `true` iff a name could be registered, or belongs to a vendor (§1.7.2, §1.8.1).
fn is_valid_name(name: &str) -> bool {
    let is_letter = |c: char| c.is_ascii_alphanumeric() || !c.is_ascii();
    let Some((prefix, suffix)) = name.split_once(':') else {
        return !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'@');
    };
    let mut labels = prefix.split('.');
    let is_valid = |c: char| c == '\t' || !(c.is_ascii_control() || matches!(c, '"' | '/' | '~'));
    labels.all(|label| {
        label.starts_with(is_letter)
            && label.ends_with(is_letter)
            && label.chars().all(|c| is_letter(c) || c == '-')
    }) && !suffix.is_empty()
        && suffix.chars().all(is_valid)
}

impl Validator {
    fn report(&mut self, path: String, kind: ViolationKind) {
        self.violations.push(Violation { path, kind });
    }

    fn is_v2(&self) -> bool {
        self.version >= Version::V2
    }

    fn object(&mut self, path: &str, kind: &'static str, map: &Json) {
        self.properties(path, kind, map);

        let requirements = REQUIREMENTS.iter();
        for &(_, name, required, since) in requirements.filter(|(other, ..)| *other == kind) {
            if self.version >= since && has(map, name) && !has(map, required) {
                self.report(join(path, name), ViolationKind::Unsatisfied { required });
            }
        }
        for (_, name) in NOT_EMPTY.iter().filter(|(other, _)| *other == kind) {
            if map
                .get(*name)
                .and_then(Value::as_object)
                .is_some_and(Map::is_empty)
            {
                let expected = "omitted rather than being empty";
                self.report(
                    join(path, name),
                    ViolationKind::UnsuitableValue { expected },
                );
            }
        }

        match kind {
            Event::NAME => self.event(path, map),
            Group::NAME if self.is_v2() => self.group(path, map),
            Location::NAME if map.keys().all(|name| name == "@type") => {
                let expected = "an object with at least one property";
                self.report(path.to_owned(), ViolationKind::UnsuitableValue { expected });
            }
            Link::NAME if self.is_v2() && has(map, property::Display::NAME) => {
                let rel = map.get(property::Rel::NAME).and_then(Value::as_str);
                if rel != Some("icon") {
                    let path = join(path, property::Display::NAME);
                    let required = "rel to be \"icon\"";
                    self.report(path, ViolationKind::Unsatisfied { required });
                }
            }
            _ => {}
        }
    }

    /// Checks everything which can be said of properties individually.
    fn properties(&mut self, path: &str, kind: &'static str, map: &Json) {
        let rules = rules_for(kind).unwrap_or_default();
        if !self.is_v2() && !map.contains_key("@type") {
            self.report(
                path.to_owned(),
                ViolationKind::MissingProperty { name: "@type" },
            );
        }
        for rule in rules {
            let is_mandatory = rule.presence(self.version) == Presence::Mandatory;
            if is_mandatory && !map.contains_key(rule.name) {
                let kind = ViolationKind::MissingProperty { name: rule.name };
                self.report(path.to_owned(), kind);
            }
        }

        for (name, value) in map.iter().filter(|(name, _)| *name != "@type") {
            let here = join(path, name);
            let Some(rule) = rules.iter().find(|rule| rule.name == name) else {
                let similar = rules
                    .iter()
                    .find(|rule| rule.name.eq_ignore_ascii_case(name));
                if let Some(rule) = similar {
                    let expected = rule.name;
                    self.report(here, ViolationKind::MiscasedName { expected });
                } else if !is_valid_name(name) {
                    self.report(here, ViolationKind::InvalidName);
                }
                continue;
            };
            let version = self.version;
            if rule.presence(version) == Presence::Undefined {
                // Its definition does not apply, so neither do its requirements.
                self.report(here, ViolationKind::NotInVersion { version });
                continue;
            }
            // In version 1.0, null is an explicit way to say that a time is floating.
            let zones = [
                property::TimeZone::NAME,
                property::RecurrenceIdTimeZone::NAME,
            ];
            if value.is_null() && !self.is_v2() && zones.contains(&rule.name) {
                continue;
            }
            match (rule.check)(value, version) {
                Ok(true) => {}
                Ok(false) => self.report(here.clone(), ViolationKind::Nonconforming { version }),
                Err(error) => {
                    self.report(
                        join(&here, &error.path),
                        ViolationKind::Unreadable(error.kind),
                    );
                }
            }
            (rule.visit)(value, &mut |inner, kind, map| {
                self.object(&join(&here, inner), kind, map);
            });
        }
    }

    fn group(&mut self, path: &str, map: &Json) {
        let entries = map.get(property::Entries::NAME).and_then(Value::as_array);
        for (i, entry) in entries.into_iter().flatten().enumerate() {
            if entry.get(property::Version::NAME).is_some() {
                let expected = "omitted, since it is given by the group";
                let entry = join(property::Entries::NAME, &i.to_string());
                let path = join(path, &join(&entry, property::Version::NAME));
                self.report(path, ViolationKind::UnsuitableValue { expected });
            }
        }
    }

    fn event(&mut self, path: &str, map: &Json) {
        use property::{RecurrenceId, RecurrenceOverrides, RecurrenceRule};

        if self.is_v2() {
            // This is only optional in scheduling messages, which have requirements of their own.
            let name = property::Start::NAME;
            if !map.contains_key(name) && !has(map, property::Method::NAME) {
                self.report(path.to_owned(), ViolationKind::MissingProperty { name });
            }
            self.scheduling(path, map);
            self.main_location(path, map);
            self.alerts(path, map);
        }

        let rules = property::v1::RecurrenceRules::NAME;
        for name in [RecurrenceRule::NAME, RecurrenceOverrides::NAME, rules] {
            if has(map, RecurrenceId::NAME) && has(map, name) {
                let other = RecurrenceId::NAME;
                self.report(join(path, name), ViolationKind::Conflict { other });
            }
        }
        self.overrides(path, map);
    }

    /// Checks that there is an organizer iff there is a participant who can be invited.
    fn scheduling(&mut self, path: &str, map: &Json) {
        let organizer = property::OrganizerCalendarAddress::NAME;
        let participants = map
            .get(property::Participants::NAME)
            .and_then(Value::as_object);
        let mut participants = participants.into_iter().flat_map(Map::values);
        let is_scheduled = participants.any(|participant| {
            let participant = participant.as_object();
            participant.is_some_and(|map| has(map, property::CalendarAddress::NAME))
        });
        if is_scheduled && !has(map, organizer) {
            let kind = ViolationKind::Unsatisfied {
                required: organizer,
            };
            self.report(join(path, property::Participants::NAME), kind);
        } else if !is_scheduled && has(map, organizer) {
            let required = "a participant with a calendarAddress";
            self.report(
                join(path, organizer),
                ViolationKind::Unsatisfied { required },
            );
        }
    }

    fn main_location(&mut self, path: &str, map: &Json) {
        let main = map
            .get(property::MainLocationId::NAME)
            .and_then(Value::as_str);
        let locations = map
            .get(property::Locations::NAME)
            .and_then(Value::as_object);
        if let (Some(main), Some(locations)) = (main, locations) {
            let location = locations.get(main).and_then(Value::as_object);
            if !location.is_some_and(|location| has(location, property::Name::NAME)) {
                let expected = "the key of a location which has a name";
                let path = join(path, property::MainLocationId::NAME);
                self.report(path, ViolationKind::UnsuitableValue { expected });
            }
        }
    }

    /// Checks that alerts are only related to each other.
    fn alerts(&mut self, path: &str, map: &Json) {
        let alerts = map.get(property::Alerts::NAME).and_then(Value::as_object);
        let Some(alerts) = alerts else {
            return;
        };
        for (id, alert) in alerts.iter().filter(|(id, _)| Id::new(id).is_ok()) {
            let related = alert
                .get(property::RelatedTo::NAME)
                .and_then(Value::as_object);
            for other in related.into_iter().flat_map(Map::keys) {
                if !alerts.contains_key(other) {
                    let path = join(path, &join(property::Alerts::NAME, id));
                    let path = join(&path, &join(property::RelatedTo::NAME, other));
                    let expected = "the key of another alert";
                    self.report(path, ViolationKind::UnsuitableValue { expected });
                }
            }
        }
    }

    /// Checks that the changes for each occurrence can be applied, and that the result is valid.
    fn overrides(&mut self, path: &str, map: &Json) {
        let name = property::RecurrenceOverrides::NAME;
        let Some(overrides) = map.get(name) else {
            return;
        };
        let Ok(overrides) = <property::RecurrenceOverrides as Property>::Codec::read(overrides)
        else {
            return;
        };
        let event = Object::<Event>::from_map(map);
        let validate = |event: &Object<Event>| {
            let mut validator = Validator {
                version: self.version,
                violations: Vec::new(),
            };
            validator.object("", Event::NAME, event.as_map());
            validator.violations
        };
        // Violations of the event itself have been reported already.
        let mut original = event.clone();
        original.as_map_mut().remove(name);
        let known = validate(&original);

        let mut found = Vec::new();
        for (id, changes) in overrides {
            let path = join(path, &join(name, &id.to_string()));
            if changes.is_exclusion() {
                if changes.as_map().len() > 1 {
                    let expected =
                        "nothing but {\"excluded\": true}, since the occurrence is excluded";
                    found.push((path, ViolationKind::UnsuitableValue { expected }));
                }
                continue;
            }
            match event.occurrence_in(self.version, id, changes) {
                Ok(occurrence) => {
                    let violations = validate(&occurrence).into_iter();
                    let new = violations.filter(|violation| !known.contains(violation));
                    found.extend(
                        new.map(|violation| (join(&path, &violation.path), violation.kind)),
                    );
                }
                Err(error) => {
                    let path = join(&path, &error.pointer);
                    found.push((path, ViolationKind::InvalidPatch(error.kind)));
                }
            }
        }
        for (path, kind) in found {
            self.report(path, kind);
        }
    }
}
