//! The occurrences of events.

use std::{borrow::Cow, collections::BTreeSet, iter::Peekable, vec};

use calendar_types::{
    duration::SignedDuration,
    primitive::Sign,
    rrule::{ExpansionError, RRule},
    time::{DateTime, Local, Utc},
    zone::{TimeZone, ZonedOccurrences},
};
use serde_json::{Map, Value};

use crate::{
    error::ReadError,
    object::{Event, Object},
    patch::{PatchError, PatchErrorKind, PatchObject, tokens},
    property::{self, Property},
    value::Version,
};

/// The start or end of an [`Instance`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceTime {
    /// A local time, wherever the observer is.
    Floating(DateTime<Local>),
    /// A particular moment.
    Absolute {
        /// The local time in the time zone of the event.
        local: DateTime<Local>,
        /// The time in UTC.
        utc: DateTime<Utc>,
    },
}

impl InstanceTime {
    /// Returns the moment at which this occurs for an observer in the given time zone.
    pub fn to_utc(self, observer: &impl TimeZone) -> DateTime<Utc> {
        match self {
            Self::Floating(local) => observer.to_utc(local),
            Self::Absolute { utc, .. } => utc,
        }
    }

    /// The local time, in the time zone of the event if there is one.
    pub fn local(self) -> DateTime<Local> {
        match self {
            Self::Floating(local) | Self::Absolute { local, .. } => local,
        }
    }
}

/// A single occurrence of an event.
#[derive(Debug, Clone)]
pub struct Instance<'t> {
    /// When the occurrence would have started according to the recurrence rule, which identifies it.
    /// This is a key of `recurrenceOverrides`.
    pub id: DateTime<Local>,
    /// When the occurrence starts.
    pub start: InstanceTime,
    /// When the occurrence ends.
    pub end: InstanceTime,
    /// The event with any changes for this occurrence. Unless there are any, this is the event itself,
    /// so its `start` is not that of the occurrence.
    pub event: Cow<'t, Object<Event>>,
}

/// The reasons for which the occurrences of an event cannot be determined.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum InstanceError {
    /// A property cannot be read.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// A time zone is not known.
    #[error("the time zone {0:?} is not known")]
    UnknownTimeZone(String),
    /// A recurrence rule cannot be expanded.
    #[error(transparent)]
    Expansion(#[from] ExpansionError),
    /// The changes for an occurrence are invalid.
    #[error("the override for {id} is invalid: {error}")]
    Patch {
        /// The occurrence.
        id: DateTime<Local>,
        /// What is wrong.
        error: PatchError,
    },
    /// The changes for an occurrence have an invalid result.
    #[error("the override for {id} is invalid: {error}")]
    Override {
        /// The occurrence.
        id: DateTime<Local>,
        /// What is wrong.
        error: Box<InstanceError>,
    },
}

/// The time zone of an event. Times without one are treated as though they were in UTC.
#[derive(Debug, Clone)]
enum Zone<Z> {
    Floating,
    Zoned(Z),
}

impl<Z: TimeZone> TimeZone for Zone<Z> {
    fn to_local(&self, utc: DateTime<Utc>) -> DateTime<Local> {
        match self {
            Self::Floating => Utc.to_local(utc),
            Self::Zoned(zone) => zone.to_local(utc),
        }
    }

    fn to_utc(&self, local: DateTime<Local>) -> DateTime<Utc> {
        match self {
            Self::Floating => Utc.to_utc(local),
            Self::Zoned(zone) => zone.to_utc(local),
        }
    }
}

impl<Z: TimeZone> Zone<Z> {
    fn find(id: Option<&str>, zones: &impl Fn(&str) -> Option<Z>) -> Result<Self, InstanceError> {
        let Some(id) = id else {
            return Ok(Self::Floating);
        };
        let zone = zones(id).map(Self::Zoned);
        zone.ok_or_else(|| InstanceError::UnknownTimeZone(id.to_owned()))
    }

    fn present(&self, utc: DateTime<Utc>) -> InstanceTime {
        let local = self.to_local(utc);
        match self {
            Self::Floating => InstanceTime::Floating(local),
            Self::Zoned(_) => InstanceTime::Absolute { local, utc },
        }
    }
}

/// When the occurrences described by an event take place.
#[derive(Debug, Clone)]
struct Timing<Z> {
    start: DateTime<Local>,
    zone: Zone<Z>,
    end_zone: Option<Zone<Z>>,
    duration: Option<SignedDuration>,
}

impl<Z: TimeZone> Timing<Z> {
    fn of(
        event: &Object<Event>,
        zones: &impl Fn(&str) -> Option<Z>,
    ) -> Result<Self, InstanceError> {
        let zone = Zone::find(event.get::<property::TimeZone>()?, zones)?;
        let end_zone = event.get::<property::EndTimeZone>()?;
        Ok(Self {
            start: event.require::<property::Start>()?,
            // An end cannot have a time zone if the start does not.
            end_zone: match (&zone, end_zone) {
                (Zone::Zoned(_), Some(id)) => Some(Zone::find(Some(id), zones)?),
                _ => None,
            },
            zone,
            duration: event
                .get::<property::Duration>()?
                .map(|duration| SignedDuration {
                    sign: Sign::Pos,
                    duration,
                }),
        })
    }

    fn instance<'t>(
        &self,
        id: DateTime<Local>,
        start: DateTime<Utc>,
        event: Cow<'t, Object<Event>>,
    ) -> Instance<'t> {
        let end = match self.duration {
            Some(duration) => self.zone.add(start, duration),
            None => start,
        };
        Instance {
            id,
            start: self.zone.present(start),
            end: self.end_zone.as_ref().unwrap_or(&self.zone).present(end),
            event,
        }
    }
}

type Occurrences<Z> = Peekable<ZonedOccurrences<Zone<Z>>>;

/// The occurrences given by the rules of an event, in the order they start.
#[derive(Debug, Clone)]
struct Originals<Z: TimeZone> {
    /// The start of the event, which is always its first occurrence.
    start: Option<DateTime<Local>>,
    zone: Zone<Z>,
    rules: Vec<Occurrences<Z>>,
    excluded_rules: Vec<Occurrences<Z>>,
    /// Occurrences which are excluded, or described by an override.
    ids: BTreeSet<DateTime<Local>>,
}

impl<Z: TimeZone> Iterator for Originals<Z> {
    /// The time given by the rule, and the moment to which it refers.
    type Item = (DateTime<Local>, DateTime<Utc>);

    fn next(&mut self) -> Option<Self::Item> {
        // Rules which exclude each other would otherwise take practically forever.
        const MAX_EXCLUDED: usize = 100_000;

        for _ in 0..MAX_EXCLUDED {
            let start = self.start.map(|start| (start, self.zone.to_utc(start)));
            let rules = self.rules.iter_mut().filter_map(|rule| {
                let next = rule.peek()?;
                Some((next.local, next.utc))
            });
            let (local, utc) = rules.chain(start).min_by_key(|&(_, utc)| utc)?;
            self.start
                .take_if(|_| start.is_some_and(|(_, start)| start == utc));
            for rule in &mut self.rules {
                while rule.next_if(|other| other.utc <= utc).is_some() {}
            }
            let is_excluded = self.excluded_rules.iter_mut().any(|rule| {
                while rule.next_if(|other| other.utc < utc).is_some() {}
                rule.peek().is_some_and(|other| other.utc == utc)
            });
            if !is_excluded && !self.ids.contains(&local) {
                return Some((local, utc));
            }
        }
        self.rules.clear();
        None
    }
}

/// The occurrences of an event.
#[derive(Debug, Clone)]
pub struct Instances<'t, Z: TimeZone> {
    event: &'t Object<Event>,
    timing: Timing<Z>,
    originals: Peekable<Originals<Z>>,
    /// Occurrences with changes, in the order they start.
    overrides: Peekable<vec::IntoIter<Instance<'t>>>,
}

/// The properties which cannot differ between occurrences. In version 2.0 these make an override
/// invalid, and in version 1.0 they are ignored.
const FIXED: [&str; 8] = [
    "@type",
    "method",
    "privacy",
    "prodId",
    "recurrenceId",
    "recurrenceIdTimeZone",
    "sentBy",
    "uid",
];
const FIXED_IN_V1: [&str; 6] = [
    "excludedRecurrenceRules",
    "recurrenceOverrides",
    "recurrenceRules",
    "relatedTo",
    "replyTo",
    "timeZones",
];

/// Returns `true` iff a pointer refers to something which cannot differ between occurrences.
fn is_fixed(pointer: &str, version: Version) -> bool {
    let tokens = tokens(pointer).unwrap_or_default();
    let tokens: Vec<_> = tokens.iter().map(String::as_str).collect();
    let Some(&first) = tokens.first() else {
        return false;
    };
    if version < Version::V2 {
        return FIXED.contains(&first) || FIXED_IN_V1.contains(&first);
    }
    match tokens[..] {
        ["recurrenceOverrides" | "recurrenceRule", ..] => true,
        ["participants", _, "calendarAddress"] => true,
        ["organizerCalendarAddress" | "version"] => true,
        [name] => FIXED.contains(&name),
        _ => false,
    }
}

impl Object<Event> {
    /// Returns the event as it is for a single occurrence, with its changes applied.
    ///
    /// The result has the `recurrenceId` of the occurrence, and describes nothing but that. It is not
    /// checked whether there is in fact such an occurrence, nor whether the result is valid.
    ///
    /// Some properties cannot be changed for an occurrence. In version 2.0 this is an error, whereas in
    /// version 1.0 such changes are ignored. Note that the entries of a group do not declare their own
    /// version, and so are treated as version 1.0 in this regard.
    pub fn occurrence(
        &self,
        id: DateTime<Local>,
        changes: &PatchObject,
    ) -> Result<Self, PatchError> {
        let version = self.version().unwrap_or(Version::V1);
        self.occurrence_in(version, id, changes)
    }

    /// Like [`occurrence`](Self::occurrence), but the version may have been given by a group.
    pub(crate) fn occurrence_in(
        &self,
        version: Version,
        id: DateTime<Local>,
        changes: &PatchObject,
    ) -> Result<Self, PatchError> {
        let mut patches = Map::new();
        for (pointer, value) in changes.as_map() {
            match is_fixed(pointer, version) {
                false => {
                    patches.insert(pointer.clone(), value.clone());
                }
                true if version < Version::V2 => {}
                true => {
                    return Err(PatchError {
                        pointer: pointer.clone(),
                        kind: PatchErrorKind::Forbidden,
                    });
                }
            }
        }

        let mut event = self.clone();
        event.set::<property::Start>(id);
        let map = PatchObject::from_map(&patches).apply(event.as_map())?;
        *event.as_map_mut() = map;
        for name in [
            property::RecurrenceRule::NAME,
            property::RecurrenceOverrides::NAME,
            property::v1::RecurrenceRules::NAME,
            property::v1::ExcludedRecurrenceRules::NAME,
        ] {
            event.as_map_mut().remove(name);
        }
        event.set::<property::RecurrenceId>(id);
        let zone = self.as_map().get(property::TimeZone::NAME).cloned();
        if let Some(zone @ Value::String(_)) = zone {
            let name = property::RecurrenceIdTimeZone::NAME.to_owned();
            event.as_map_mut().insert(name, zone);
        }
        Ok(event)
    }

    /// Iterates over the occurrences in ascending order of when they start.
    ///
    /// The iterator is practically infinite if a recurrence rule has no end. It ends if 100,000
    /// consecutive occurrences are excluded, since events may be malicious.
    ///
    /// Time zones are provided by a function of their identifiers. In version 2.0, these are always
    /// those of the IANA time zone database, for which the `jiff` feature is useful:
    ///
    /// ```
    /// # #[cfg(feature = "jiff")] {
    /// use jscalendar::{Object, object::Event, property::Title};
    ///
    /// let event = Object::<Event>::parse(r#"{
    ///     "@type": "Event",
    ///     "title": "Lunch",
    ///     "start": "2026-01-05T12:00:00",
    ///     "timeZone": "Europe/Zurich",
    ///     "duration": "PT1H",
    ///     "recurrenceRule": {"frequency": "daily", "count": 3},
    ///     "recurrenceOverrides": {
    ///         "2026-01-06T12:00:00": {"title": "Late lunch", "start": "2026-01-06T14:00:00"},
    ///         "2026-01-07T12:00:00": {"excluded": true}
    ///     }
    /// }"#).unwrap();
    ///
    /// let instances = event.instances(|id| jiff::tz::TimeZone::get(id).ok()).unwrap();
    /// let instances: Vec<_> = instances
    ///     .map(|instance| {
    ///         let title = instance.event.get::<Title>().unwrap().unwrap_or_default();
    ///         format!("{} {title}", instance.start.local())
    ///     })
    ///     .collect();
    /// assert_eq!(instances, ["2026-01-05T12:00:00 Lunch", "2026-01-06T14:00:00 Late lunch"]);
    /// # }
    /// ```
    ///
    /// Version 1.0 also allows an event to define its own time zones, which are evaluated by
    /// [`Object::time_zones`].
    pub fn instances<Z: TimeZone + Clone>(
        &self,
        zones: impl Fn(&str) -> Option<Z>,
    ) -> Result<Instances<'_, Z>, InstanceError> {
        let timing = Timing::of(self, &zones)?;
        let is_occurrence = self.get::<property::RecurrenceId>()?.is_some();

        let expand = |rule: RRule| rule.occurrences_in(timing.start, timing.zone.clone());
        let mut rules = Vec::new();
        let mut excluded_rules = Vec::new();
        let mut ids = BTreeSet::new();
        let mut overrides = Vec::new();
        if !is_occurrence {
            let rule = self.get::<property::RecurrenceRule>()?;
            let others = self
                .get::<property::v1::RecurrenceRules>()?
                .unwrap_or_default();
            for rule in rule.into_iter().chain(others) {
                rules.push(expand(rule)?.peekable());
            }
            let excluded = self.get::<property::v1::ExcludedRecurrenceRules>()?;
            for rule in excluded.into_iter().flatten() {
                let rule = rule.matches_in(timing.start, timing.zone.clone())?;
                excluded_rules.push(rule.peekable());
            }
            let changes = self.get::<property::RecurrenceOverrides>()?;
            for (id, changes) in changes.into_iter().flatten() {
                ids.insert(id);
                if changes.is_exclusion() {
                    continue;
                }
                let event = self.occurrence(id, changes);
                let event = event.map_err(|error| InstanceError::Patch { id, error })?;
                let timing = Timing::of(&event, &zones).map_err(|error| {
                    let error = Box::new(error);
                    InstanceError::Override { id, error }
                })?;
                let start = timing.zone.to_utc(timing.start);
                overrides.push((start, timing.instance(id, start, Cow::Owned(event))));
            }
        }
        overrides.sort_by_key(|&(start, _)| start);
        let overrides: Vec<_> = overrides
            .into_iter()
            .map(|(_, instance)| instance)
            .collect();

        Ok(Instances {
            event: self,
            originals: Originals {
                start: Some(timing.start),
                zone: timing.zone.clone(),
                rules,
                excluded_rules,
                ids,
            }
            .peekable(),
            timing,
            overrides: overrides.into_iter().peekable(),
        })
    }
}

impl<'t, Z: TimeZone> Iterator for Instances<'t, Z> {
    type Item = Instance<'t>;

    fn next(&mut self) -> Option<Instance<'t>> {
        let original = self.originals.peek().map(|&(_, utc)| utc);
        let changed = self
            .overrides
            .peek()
            .map(|instance| instance.start.to_utc(&Utc));
        match (original, changed) {
            (Some(original), Some(changed)) if changed <= original => self.overrides.next(),
            (None, _) => self.overrides.next(),
            _ => {
                let (id, start) = self.originals.next()?;
                Some(self.timing.instance(id, start, Cow::Borrowed(self.event)))
            }
        }
    }
}
