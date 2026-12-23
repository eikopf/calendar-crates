//! The recurrence sets of events, to-dos, and journal entries.

use std::{
    borrow::Cow,
    cmp::{Ordering, Reverse},
    collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap},
    iter::Peekable,
    vec,
};

use calendar_types::{
    duration::SignedDuration,
    primitive::Sign,
    rrule::{Dates, ExpansionError},
    time::{Date, DateTime, DateTimeOrDate, Hour, Local, Minute, Second, Time, Utc},
    zone::{TimeZone, ZonedOccurrences},
};

use crate::{
    codec::{self, Codec, LenientCodec},
    component::{Calendar, ChildOf, ComponentKind, Event, Journal, Todo},
    error::ReadError,
    line::Property,
    param::Range,
    property::{
        DateOrDateTime, DtStamp, DtStart, Duration as DurationProp, ExDate, ExRule, PropertyKind,
        RDate, RRule, RecurrenceId, Sequence, Uid,
    },
    value::{self, ExDateSeq, Period, RDateSeq},
    view::{Reading, View, read},
};

mod sealed {
    pub trait Sealed {
        /// The property which gives the end, and whether there is an end even if nothing gives one.
        const END: Option<(&'static str, bool)>;
    }
}

/// A component which may recur.
pub trait Recurring: ChildOf<Calendar> + sealed::Sealed {}

impl Recurring for Event {}
impl sealed::Sealed for Event {
    const END: Option<(&'static str, bool)> = Some(("DTEND", true));
}

impl Recurring for Todo {}
impl sealed::Sealed for Todo {
    const END: Option<(&'static str, bool)> = Some(("DUE", false));
}

impl Recurring for Journal {}
impl sealed::Sealed for Journal {
    const END: Option<(&'static str, bool)> = None;
}

/// All components of a calendar with the same `UID`, which together describe something which may
/// recur.
///
/// Such components are distinguished by their `RECURRENCE-ID`. If two components have the same one,
/// or both have none, then only the latest revision is used. This is determined by their `SEQUENCE`
/// and `DTSTAMP`, and otherwise by which is last.
#[derive(Debug)]
pub struct Series<'t, 'a, C> {
    /// The component without a `RECURRENCE-ID`, which describes every instance that is not described
    /// by another component.
    ///
    /// This may be missing, e.g. because the calendar only concerns a particular instance.
    pub main: Option<View<'t, 'a, C>>,
    /// The components with a `RECURRENCE-ID`, which describe particular instances.
    pub overrides: Vec<View<'t, 'a, C>>,
}

impl<C> Clone for Series<'_, '_, C> {
    fn clone(&self) -> Self {
        Self {
            main: self.main,
            overrides: self.overrides.clone(),
        }
    }
}

/// The reasons for which the instances of a [`Series`] cannot be determined.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum RecurrenceError {
    /// A property cannot be read.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// The main component has no `DTSTART`.
    #[error("DTSTART is missing")]
    MissingStart,
    /// The time zone of a property is not known.
    #[error("the time zone {tz_id:?} of {property} is not known")]
    UnknownTimeZone {
        /// The name of the property.
        property: String,
        /// The identifier of the time zone.
        tz_id: String,
    },
    /// The time of a property is relative to UTC or a time zone, but `DTSTART` is not, so the two
    /// cannot be compared.
    #[error("{property} is relative to a time zone, but DTSTART is not")]
    MismatchedForm {
        /// The name of the property.
        property: String,
    },
    /// A recurrence rule cannot be expanded.
    #[error(transparent)]
    Expansion(#[from] ExpansionError),
}

/// The start or end of an [`Instance`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceTime {
    /// An entire day, wherever the observer is. The end of an instance is exclusive, i.e. it is the
    /// day after the last.
    Date(Date),
    /// A local time, wherever the observer is.
    Floating(DateTime<Local>),
    /// A particular moment.
    Absolute {
        /// The local time in the time zone given by the calendar, or UTC if it does not give one.
        local: DateTime<Local>,
        /// The time in UTC.
        utc: DateTime<Utc>,
    },
}

impl InstanceTime {
    /// Returns the moment at which this occurs for an observer in the given time zone. Dates are
    /// taken to refer to midnight.
    pub fn to_utc(self, observer: &impl TimeZone) -> DateTime<Utc> {
        match self {
            Self::Date(date) => observer.to_utc(at_midnight(date, Local)),
            Self::Floating(local) => observer.to_utc(local),
            Self::Absolute { utc, .. } => utc,
        }
    }
}

/// A single instance of a [`Series`].
#[derive(Debug)]
pub struct Instance<'t, 'a, C> {
    /// When the instance would have started according to the main component, which identifies it.
    /// This is the value of the `RECURRENCE-ID` of any component which refers to the instance.
    pub id: InstanceTime,
    /// When the instance starts.
    pub start: InstanceTime,
    /// When the instance ends, if it does. For a to-do, this is when it is due.
    pub end: Option<InstanceTime>,
    /// The component which describes the instance.
    ///
    /// The instance may have been cancelled, as indicated by the `STATUS` of the component.
    pub component: View<'t, 'a, C>,
}

impl<C> Clone for Instance<'_, '_, C> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<C> Copy for Instance<'_, '_, C> {}

impl<'t, 'a> View<'t, 'a, Calendar> {
    /// Groups the subcomponents of kind `C` by their `UID`, in the order they first occur.
    ///
    /// Components without a `UID`, or with an empty one, are not grouped.
    ///
    /// ```
    /// use calico::{Document, component::{Calendar, Event}, property::Summary};
    ///
    /// let source = b"BEGIN:VCALENDAR
    /// BEGIN:VEVENT
    /// UID:1
    /// SUMMARY:Lunch
    /// DTSTART:20260105T120000Z
    /// DURATION:PT1H
    /// RRULE:FREQ=DAILY;COUNT=4
    /// EXDATE:20260106T120000Z
    /// END:VEVENT
    /// BEGIN:VEVENT
    /// UID:1
    /// SUMMARY:Late lunch
    /// RECURRENCE-ID:20260107T120000Z
    /// DTSTART:20260107T140000Z
    /// END:VEVENT
    /// END:VCALENDAR
    /// ";
    /// let document = Document::parse(source)?;
    /// let calendar = document.components[0].view::<Calendar>().unwrap();
    /// let zones = calendar.time_zones();
    ///
    /// for series in calendar.series::<Event>() {
    ///     let instances = series.instances(|tz_id| zones.get(tz_id))?;
    ///     let summaries: Vec<_> = instances
    ///         .map(|instance| instance.component.get::<Summary>().unwrap().unwrap().value)
    ///         .collect();
    ///     assert_eq!(summaries, ["Lunch", "Late lunch", "Lunch"]);
    /// }
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn series<C: Recurring>(self) -> Vec<Series<'t, 'a, C>> {
        let mut all: Vec<Series<'t, 'a, C>> = Vec::new();
        let mut indices: HashMap<Cow<'t, value::Uid>, usize> = HashMap::new();
        for component in self.children::<C>() {
            let new = all.len();
            let index = match first::<Uid, _>(component) {
                Ok(Some(uid)) if !uid.value.as_str().is_empty() => {
                    *indices.entry(uid.value).or_insert(new)
                }
                _ => new,
            };
            if index == new {
                all.push(Series {
                    main: None,
                    overrides: Vec::new(),
                });
            }
            let series = &mut all[index];
            if component.occurrences::<RecurrenceId>().next().is_some() {
                series.overrides.push(component);
            } else if series
                .main
                .is_none_or(|main| revision(main) <= revision(component))
            {
                series.main = Some(component);
            }
        }
        all
    }
}

/// Reads the first occurrence of a property.
#[allow(clippy::type_complexity)]
fn first<'t, 'a, P: PropertyKind, C: ComponentKind>(
    view: View<'t, 'a, C>,
) -> Result<Option<Reading<'t, 'a, <P::Codec as Codec>::Value<'t>>>, ReadError> {
    let property = view.occurrences::<P>().next();
    property
        .map(|property| read::<P, _>(property, P::Codec::read))
        .transpose()
}

/// Returns a value which is greater for later revisions of a component.
fn revision<C: ComponentKind>(view: View<'_, '_, C>) -> impl Ord + use<C> {
    let sequence = first::<Sequence, _>(view).ok().flatten();
    let stamp = view.occurrences::<DtStamp>().next();
    let stamp = stamp.and_then(|stamp| <DtStamp as PropertyKind>::Codec::read_lenient(stamp).ok());
    (
        sequence.map(|sequence| sequence.value),
        stamp.map(|stamp| (stamp.date, stamp.time)),
    )
}

fn midnight() -> Time {
    let midnight = Time::new(Hour::H00, Minute::M00, Second::S00, None);
    midnight.expect("midnight is a valid time")
}

pub(crate) fn at_midnight<M>(date: Date, marker: M) -> DateTime<M> {
    DateTime {
        date,
        time: midnight(),
        marker,
    }
}

/// The way in which times are given.
///
/// Within this module, all times are represented in UTC. Those which are not relative to a time zone
/// are treated as though they were in UTC, and dates as though they were midnight.
#[derive(Debug, Clone)]
enum Frame<Z> {
    Date,
    Floating,
    Utc,
    Zoned(Z),
}

impl<Z: TimeZone> TimeZone for Frame<Z> {
    fn to_local(&self, utc: DateTime<Utc>) -> DateTime<Local> {
        match self {
            Self::Zoned(zone) => zone.to_local(utc),
            _ => Utc.to_local(utc),
        }
    }

    fn to_utc(&self, local: DateTime<Local>) -> DateTime<Utc> {
        match self {
            Self::Zoned(zone) => zone.to_utc(local),
            _ => Utc.to_utc(local),
        }
    }
}

impl<Z: TimeZone + Clone> Frame<Z> {
    fn is_absolute(&self) -> bool {
        matches!(self, Self::Utc | Self::Zoned(_))
    }

    fn present(&self, time: DateTime<Utc>) -> InstanceTime {
        let local = self.to_local(time);
        match self {
            Self::Date => InstanceTime::Date(local.date),
            Self::Floating => InstanceTime::Floating(local),
            Self::Utc | Self::Zoned(_) => InstanceTime::Absolute { local, utc: time },
        }
    }

    /// Reads a time on its own terms.
    fn of(
        property: &Property<'_>,
        value: DateTimeOrDate,
        zones: &impl Fn(&str) -> Option<Z>,
    ) -> Result<(Self, DateTime<Utc>), RecurrenceError> {
        let time = match value {
            DateTimeOrDate::Date(date) => return Ok((Self::Date, at_midnight(date, Utc))),
            DateTimeOrDate::DateTime(time) => time,
        };
        let Some(local) = time.to_local() else {
            let utc = DateTime {
                date: time.date,
                time: time.time,
                marker: Utc,
            };
            return Ok((Self::Utc, utc));
        };
        let frame = match codec::param_text(property, "TZID") {
            None => Self::Floating,
            Some(tz_id) => match zones(&tz_id) {
                Some(zone) => Self::Zoned(zone),
                None => {
                    return Err(RecurrenceError::UnknownTimeZone {
                        property: property.name().into_owned(),
                        tz_id: tz_id.into_owned(),
                    });
                }
            },
        };
        let utc = frame.to_utc(local);
        Ok((frame, utc))
    }

    /// Reads a time which should take this same form.
    ///
    /// Times which do not are common in practice, so they are interpreted if there is an obvious way
    /// to do so. Dates are combined with the given time of day.
    fn read(
        &self,
        property: &Property<'_>,
        value: DateTimeOrDate,
        time_of_day: Time,
        zones: &impl Fn(&str) -> Option<Z>,
    ) -> Result<(Self, DateTime<Utc>), RecurrenceError> {
        if let (Self::Date, DateTimeOrDate::DateTime(time)) = (self, value) {
            return Ok((Self::Date, at_midnight(time.date, Utc)));
        }
        let (frame, time) = Self::of(property, value, zones)?;
        match frame {
            Self::Date if !matches!(self, Self::Date) => {
                let time = DateTime {
                    time: time_of_day,
                    ..Utc.to_local(time)
                };
                Ok((self.clone(), self.to_utc(time)))
            }
            Self::Floating => Ok((self.clone(), self.to_utc(Utc.to_local(time)))),
            Self::Utc | Self::Zoned(_) if !self.is_absolute() => {
                Err(RecurrenceError::MismatchedForm {
                    property: property.name().into_owned(),
                })
            }
            _ => Ok((frame, time)),
        }
    }
}

/// How long an instance lasts.
#[derive(Debug, Clone)]
enum Length<Z> {
    /// A number of seconds, after which the end is given in a particular way.
    Exact(i64, Frame<Z>),
    Nominal(SignedDuration),
}

impl<Z: TimeZone + Clone> Length<Z> {
    fn end(&self, start: DateTime<Utc>, frame: &Frame<Z>) -> InstanceTime {
        match self {
            Self::Exact(seconds, frame) => frame.present(start.add_seconds(*seconds)),
            Self::Nominal(duration) => frame.present(frame.add(start, *duration)),
        }
    }

    /// Determines the length of the instances of a component, given its start.
    fn of<C: Recurring>(
        view: View<'_, '_, C>,
        frame: &Frame<Z>,
        start: DateTime<Utc>,
        zones: &impl Fn(&str) -> Option<Z>,
    ) -> Result<Option<Self>, RecurrenceError> {
        let Some((end, is_implied)) = C::END else {
            return Ok(None);
        };
        let mut properties = view.component().properties.iter();
        if let Some(property) = properties.find(|property| property.is_named(end)) {
            let value = property.read_as::<DateOrDateTime>()?;

            let (frame, end) = frame.read(property, value, midnight(), zones)?;
            return Ok(Some(Self::Exact(end.seconds_since(start), frame)));
        }
        if let Some(duration) = first::<DurationProp, _>(view)? {
            return Ok(Some(Self::Nominal(duration.value)));
        }
        Ok(is_implied.then(|| match frame {
            Frame::Date => Self::Exact(24 * 60 * 60, Frame::Date),
            _ => Self::Exact(0, frame.clone()),
        }))
    }
}

/// When the instances described by a component take place.
#[derive(Debug, Clone)]
struct Timing<Z> {
    frame: Frame<Z>,
    /// The start of the first of them.
    start: DateTime<Utc>,
    length: Option<Length<Z>>,
}

impl<Z: TimeZone + Clone> Timing<Z> {
    /// Reads the timing of a component. If it has no start, then the given one is used.
    fn of<C: Recurring>(
        view: View<'_, '_, C>,
        default: Option<(Frame<Z>, DateTime<Utc>)>,
        zones: &impl Fn(&str) -> Option<Z>,
    ) -> Result<Self, RecurrenceError> {
        let (frame, start) = match first::<DtStart, _>(view)? {
            Some(start) => Frame::of(start.property, start.value, zones)?,
            None => default.ok_or(RecurrenceError::MissingStart)?,
        };
        let length = Length::of(view, &frame, start, zones)?;
        Ok(Self {
            frame,
            start,
            length,
        })
    }
}

/// A sequence of times in ascending order, some of which may specify a length.
#[derive(Debug, Clone)]
enum Times<Z> {
    Dates(Box<Dates>),
    Rule(Box<ZonedOccurrences<Frame<Z>>>),
    List(vec::IntoIter<(DateTime<Utc>, Option<Length<Z>>)>),
}

impl<Z: TimeZone> Iterator for Times<Z> {
    type Item = (DateTime<Utc>, Option<Length<Z>>);

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Dates(dates) => dates.next().map(|date| (at_midnight(date, Utc), None)),
            Self::Rule(rule) => rule.next().map(|occurrence| (occurrence.utc, None)),
            Self::List(list) => list.next(),
        }
    }
}

impl<Z: TimeZone + Clone> Timing<Z> {
    /// Expands a rule relative to this start. The start itself is only included regardless of
    /// whether it matches the rule if `include_start` is set.
    fn expand(
        &self,
        rule: &value::recurrence::RRule,
        include_start: bool,
    ) -> Result<Times<Z>, ExpansionError> {
        let start = self.frame.to_local(self.start);
        let zone = self.frame.clone();
        Ok(match (&self.frame, include_start) {
            (Frame::Date, true) => Times::Dates(Box::new(rule.dates(start.date)?)),
            (Frame::Date, false) => Times::Dates(Box::new(rule.matching_dates(start.date)?)),
            (_, true) => Times::Rule(Box::new(rule.occurrences_in(start, zone)?)),
            (_, false) => Times::Rule(Box::new(rule.matches_in(start, zone)?)),
        })
    }
}

/// The original starts of the instances described by a main component, excluding exceptions.
#[derive(Debug, Clone)]
struct Originals<Z: TimeZone> {
    included: Vec<Peekable<Times<Z>>>,
    excluded: Exceptions<Z>,
}

#[derive(Debug, Clone)]
struct Exceptions<Z: TimeZone> {
    frame: Frame<Z>,
    times: BTreeSet<DateTime<Utc>>,
    /// Entire days, which are only used if the start is not a date.
    days: BTreeSet<Date>,
    rules: Vec<Peekable<Times<Z>>>,
}

impl<Z: TimeZone> Exceptions<Z> {
    /// Returns whether a time is excluded. Times must be given in ascending order.
    fn contains(&mut self, time: DateTime<Utc>) -> bool {
        self.times.contains(&time)
            || (!self.days.is_empty() && self.days.contains(&self.frame.to_local(time).date))
            || self.rules.iter_mut().any(|rule| {
                while rule.next_if(|(excluded, _)| *excluded < time).is_some() {}
                rule.peek().is_some_and(|(excluded, _)| *excluded == time)
            })
    }
}

impl<Z: TimeZone + Clone> Originals<Z> {
    fn new<C: Recurring>(
        view: View<'_, '_, C>,
        timing: &Timing<Z>,
        zones: &impl Fn(&str) -> Option<Z>,
    ) -> Result<Self, RecurrenceError> {
        let Timing { frame, start, .. } = timing;
        let time_of_day = frame.to_local(*start).time;

        let mut included = Vec::new();
        for rule in view.occurrences::<RRule>() {
            let rule = read::<RRule, _>(rule, <RRule as PropertyKind>::Codec::read)?.value;
            included.push(timing.expand(&rule, true)?.peekable());
        }
        let mut list = vec![(*start, None)];
        for property in view.occurrences::<RDate>() {
            let read_time = |value| {
                let (_, time) = frame.read(property, value, time_of_day, zones)?;
                Ok::<_, RecurrenceError>(time)
            };
            match read::<RDate, _>(property, <RDate as PropertyKind>::Codec::read)?.value {
                RDateSeq::Date(dates) => {
                    for date in dates {
                        list.push((read_time(DateTimeOrDate::Date(date))?, None));
                    }
                }
                RDateSeq::DateTime(times) => {
                    for time in times {
                        list.push((read_time(DateTimeOrDate::DateTime(time))?, None));
                    }
                }
                RDateSeq::Period(periods) => {
                    for period in periods {
                        let (Period::Explicit { start, .. } | Period::Start { start, .. }) = period;
                        let start = read_time(DateTimeOrDate::DateTime(start))?;
                        let length = match period {
                            Period::Explicit { end, .. } => {
                                let end = read_time(DateTimeOrDate::DateTime(end))?;
                                Length::Exact(end.seconds_since(start), frame.clone())
                            }
                            Period::Start { duration, .. } => Length::Nominal(SignedDuration {
                                sign: Sign::Pos,
                                duration,
                            }),
                        };
                        list.push((start, Some(length)));
                    }
                }
            }
        }
        list.sort_by_key(|(time, _)| *time);
        included.push(Times::List(list.into_iter()).peekable());

        let mut excluded = Exceptions {
            frame: frame.clone(),
            times: BTreeSet::new(),
            days: BTreeSet::new(),
            rules: Vec::new(),
        };
        for rule in view.occurrences::<ExRule>() {
            let rule = read::<ExRule, _>(rule, <ExRule as PropertyKind>::Codec::read)?.value;
            excluded.rules.push(timing.expand(&rule, false)?.peekable());
        }
        for property in view.occurrences::<ExDate>() {
            match read::<ExDate, _>(property, <ExDate as PropertyKind>::Codec::read)?.value {
                ExDateSeq::Date(dates) => match frame {
                    Frame::Date => {
                        let times = dates.into_iter().map(|date| at_midnight(date, Utc));
                        excluded.times.extend(times);
                    }
                    _ => excluded.days.extend(dates),
                },
                ExDateSeq::DateTime(times) => {
                    for time in times {
                        let time = DateTimeOrDate::DateTime(time);
                        let (_, time) = frame.read(property, time, time_of_day, zones)?;
                        excluded.times.insert(time);
                    }
                }
            }
        }
        Ok(Self { included, excluded })
    }
}

impl<Z: TimeZone> Iterator for Originals<Z> {
    type Item = (DateTime<Utc>, Option<Length<Z>>);

    fn next(&mut self) -> Option<Self::Item> {
        // A rule and an equal exception would otherwise take practically forever.
        const MAX_EXCLUDED: usize = 100_000;

        for _ in 0..MAX_EXCLUDED {
            let next = self.included.iter_mut().filter_map(Peekable::peek);
            let time = next.map(|(time, _)| *time).min()?;
            // Of several at the same time, any which specifies a length has precedence.
            let mut length = None;
            for times in &mut self.included {
                while let Some((_, other)) = times.next_if(|(other, _)| *other == time) {
                    length = other.or(length);
                }
            }
            if !self.excluded.contains(time) {
                return Some((time, length));
            }
        }
        self.included.clear();
        None
    }
}

/// A component which describes an instance and all of those after it.
#[derive(Debug)]
struct Successor<'t, 'a, C, Z> {
    view: View<'t, 'a, C>,
    timing: Timing<Z>,
    /// The number of seconds by which the local time of each start differs from the original.
    delta: i64,
}

impl<C, Z: Clone> Clone for Successor<'_, '_, C, Z> {
    fn clone(&self) -> Self {
        Self {
            view: self.view,
            timing: self.timing.clone(),
            delta: self.delta,
        }
    }
}

/// Returns the local time of the original start of an instance, in terms of how the start of a
/// component which describes it is given.
fn local_original<Z: TimeZone + Clone>(
    id: DateTime<Utc>,
    original: &Frame<Z>,
    new: &Frame<Z>,
) -> DateTime<Local> {
    match original.is_absolute() && new.is_absolute() {
        true => new.to_local(id),
        false => original.to_local(id),
    }
}

/// An instance which is ordered by its start.
#[derive(Debug)]
struct Pending<'t, 'a, C> {
    start: DateTime<Utc>,
    id: DateTime<Utc>,
    instance: Instance<'t, 'a, C>,
}

impl<C> Clone for Pending<'_, '_, C> {
    fn clone(&self) -> Self {
        Self { ..*self }
    }
}

impl<C> PartialEq for Pending<'_, '_, C> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl<C> Eq for Pending<'_, '_, C> {}

impl<C> PartialOrd for Pending<'_, '_, C> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<C> Ord for Pending<'_, '_, C> {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.start, self.id).cmp(&(other.start, other.id))
    }
}

/// The instances of a [`Series`].
#[derive(Debug)]
pub struct Instances<'t, 'a, C, Z: TimeZone> {
    main: Option<Main<'t, 'a, C, Z>>,
    /// Instances which have been determined already.
    pending: BinaryHeap<Reverse<Pending<'t, 'a, C>>>,
}

/// The state related to the main component of a series.
#[derive(Debug)]
struct Main<'t, 'a, C, Z: TimeZone> {
    view: View<'t, 'a, C>,
    timing: Timing<Z>,
    originals: Peekable<Originals<Z>>,
    /// The original starts of instances which are described by components of their own.
    overridden: BTreeSet<DateTime<Utc>>,
    successors: BTreeMap<DateTime<Utc>, Successor<'t, 'a, C, Z>>,
    /// The number of seconds by which any instance may precede its original start.
    lead: i64,
}

impl<'t, 'a, C: Recurring> Series<'t, 'a, C> {
    /// Iterates over the instances in ascending order of when they start.
    ///
    /// The iterator is practically infinite if a recurrence rule has no end.
    ///
    /// Time zones are provided by a function of their identifiers. Usually, these are the ones which
    /// the [calendar defines](View::time_zones), but not every calendar defines those which it uses,
    /// and some definitions are wrong. For example, it is a common mistake to omit the rules by which
    /// daylight saving time recurs, so that it appears to have ended for good in some past year.
    /// If this matters more to you than following the calendar exactly, then prefer the time zones of
    /// another source, such as the `jiff` feature provides:
    ///
    /// ```
    /// # #[cfg(feature = "jiff")] {
    /// use std::{collections::HashMap, sync::Arc};
    /// use calico::value::zone::{CustomTimeZone, TimeZone};
    ///
    /// fn find(id: &str, defined: &HashMap<String, Arc<CustomTimeZone>>) -> Option<Arc<dyn TimeZone>> {
    ///     match jiff::tz::TimeZone::get(id) {
    ///         Ok(zone) => Some(Arc::new(zone)),
    ///         Err(_) => Some(defined.get(id)?.clone()),
    ///     }
    /// }
    /// # assert!(find("Europe/Zurich", &HashMap::new()).is_some());
    /// # }
    /// ```
    ///
    /// # Interpretation
    ///
    /// The instances are those given by `DTSTART`, `RRULE`, and `RDATE`, except for those given by
    /// `EXDATE` (and the deprecated `EXRULE`). Any which are described by another component take
    /// their start and end from there. If that component has the parameter `RANGE=THISANDFUTURE`,
    /// then so do later instances, whose starts are moved by the same amount of local time. An
    /// instance is included even if it is only given by a `RECURRENCE-ID`.
    ///
    /// Some mistakes are common, and so are given a meaning:
    ///
    /// - If `DTSTART` is relative to a time zone but another property is not, then it is taken to be
    ///   relative to the same one.
    /// - If `DTSTART` has a time but another property is only a date, then it is taken to have the
    ///   same time, except that `EXDATE` excludes the entire day and `DTEND` is at midnight.
    /// - If `DTSTART` is a date but another property has a time, then the time is ignored.
    ///
    /// When comparing starts, those which are not relative to a time zone are treated as though they
    /// were in UTC.
    ///
    /// # Limits
    ///
    /// Calendars may be malicious, so the iterator ends if 100,000 consecutive instances are
    /// excluded. The order is not guaranteed if more than 65,536 instances would have to be moved
    /// past each other.
    pub fn instances<Z: TimeZone + Clone>(
        &self,
        zones: impl Fn(&str) -> Option<Z>,
    ) -> Result<Instances<'t, 'a, C, Z>, RecurrenceError> {
        let mut main = None;
        let mut exceptions = None;
        if let Some(view) = self.main {
            let timing = Timing::of(view, None, &zones)?;
            let originals = Originals::new(view, &timing, &zones)?;
            exceptions = Some(originals.excluded.clone());
            main = Some(Main {
                view,
                timing,
                originals: originals.peekable(),
                overridden: BTreeSet::new(),
                successors: BTreeMap::new(),
                lead: 0,
            });
        }

        // Later revisions replace earlier ones.
        let mut overrides = self.overrides.clone();
        overrides.sort_by_cached_key(|view| revision(*view));
        let mut described = BTreeMap::new();
        for view in overrides {
            let Some(id) = first::<RecurrenceId, _>(view)? else {
                continue;
            };
            let has_successors = id.property.param::<Range>()?.is_some();
            let (frame, id) = match &main {
                Some(Main { timing, .. }) => {
                    let time_of_day = timing.frame.to_local(timing.start).time;
                    let frame = &timing.frame;
                    let (_, id) = frame.read(id.property, id.value, time_of_day, &zones)?;
                    (frame.clone(), id)
                }
                None => Frame::of(id.property, id.value, &zones)?,
            };
            let timing = Timing::of(view, Some((frame.clone(), id)), &zones)?;
            if let Some(main) = &mut main
                && has_successors
            {
                let original = local_original(id, &frame, &timing.frame);
                let start = timing.frame.to_local(timing.start);
                let successor = Successor {
                    view,
                    delta: start.seconds_since(original),
                    timing: timing.clone(),
                };
                main.successors.insert(id, successor);
            }
            // A component which only describes one instance has precedence.
            if !has_successors || described.get(&id).is_none_or(|&(_, _, _, others)| others) {
                described.insert(id, (view, frame, timing, has_successors));
            }
        }

        let mut pending = BinaryHeap::new();
        for (id, (view, frame, timing, _)) in described {
            if let Some(main) = &mut main {
                main.overridden.insert(id);
            }
            if exceptions
                .as_mut()
                .is_some_and(|exceptions| exceptions.contains(id))
            {
                continue;
            }
            pending.push(Reverse(Pending {
                start: timing.start,
                id,
                instance: Instance {
                    id: frame.present(id),
                    start: timing.frame.present(timing.start),
                    end: timing
                        .length
                        .map(|length| length.end(timing.start, &timing.frame)),
                    component: view,
                },
            }));
        }
        if let Some(main) = &mut main {
            let deltas = main.successors.values().map(|successor| successor.delta);
            // Local times differ from UTC by at most a day, both before and after being moved.
            main.lead = deltas
                .min()
                .map_or(0, |delta| 2 * 24 * 60 * 60 - delta.min(0));
        }
        Ok(Instances { main, pending })
    }
}

impl<'t, 'a, C: Recurring, Z: TimeZone + Clone> Main<'t, 'a, C, Z> {
    /// Determines the next instance which is not described by a component of its own.
    fn next(&mut self) -> Option<Pending<'t, 'a, C>> {
        let (id, own_length) = loop {
            let next = self.originals.next()?;
            if !self.overridden.contains(&next.0) {
                break next;
            }
        };
        let (view, timing, length, start) = match self.successors.range(..=id).next_back() {
            None => {
                let length = own_length.as_ref().or(self.timing.length.as_ref());
                (self.view, &self.timing, length, id)
            }
            Some((
                _,
                Successor {
                    view,
                    timing,
                    delta,
                },
            )) => {
                let original = local_original(id, &self.timing.frame, &timing.frame);
                let start = original.add_seconds(*delta);
                let start = match timing.frame {
                    Frame::Date => at_midnight(start.date, Local),
                    _ => start,
                };
                let start = timing.frame.to_utc(start);
                (*view, timing, timing.length.as_ref(), start)
            }
        };

        Some(Pending {
            start,
            id,
            instance: Instance {
                id: self.timing.frame.present(id),
                start: timing.frame.present(start),
                end: length.map(|length| length.end(start, &timing.frame)),
                component: view,
            },
        })
    }
}

impl<'t, 'a, C: Recurring, Z: TimeZone + Clone> Iterator for Instances<'t, 'a, C, Z> {
    type Item = Instance<'t, 'a, C>;

    fn next(&mut self) -> Option<Self::Item> {
        const MAX_PENDING: usize = 1 << 16;

        while let Some(main) = &mut self.main
            && self.pending.len() < MAX_PENDING
        {
            // The earliest time at which any instance yet to be determined could start.
            let Some((next, _)) = main.originals.peek() else {
                self.main = None;
                break;
            };
            let earliest = next.add_seconds(-main.lead);
            if let Some(Reverse(first)) = self.pending.peek()
                && first.start < earliest
            {
                break;
            }
            self.pending.extend(main.next().map(Reverse));
        }
        self.pending.pop().map(|Reverse(pending)| pending.instance)
    }
}
