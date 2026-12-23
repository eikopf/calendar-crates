//! Evaluation of time zones.

use std::collections::{HashMap, hash_map::Entry};

use calendar_types::{
    time::{DateTime, DateTimeOrDate, Local, TimeFormat},
    zone::{CustomTimeZone, InvalidTimeZoneError, Observance},
};

use crate::{
    component::{Calendar, ComponentKind, Daylight, Standard, TimeZone},
    error::ReadError,
    property::{DtStart, ExDate, ManyIn, RDate, RRule, RequiredIn, TzId, TzOffsetFrom, TzOffsetTo},
    series::at_midnight,
    value::{ExDateSeq, RDateSeq},
    view::{Reading, View},
};

/// The reasons for which a `VTIMEZONE` component cannot be evaluated.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TimeZoneError {
    /// A property cannot be read.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// A required property of a `STANDARD` or `DAYLIGHT` component is missing.
    #[error("{name} is missing from a time zone definition")]
    MissingProperty {
        /// The name of the property.
        name: &'static str,
    },
    /// The value of a property is not a local time.
    #[error("{name} is not a local time")]
    NotLocal {
        /// The name of the property.
        name: &'static str,
    },
    /// The definition has no meaning as a whole.
    #[error(transparent)]
    Invalid(#[from] InvalidTimeZoneError),
}

impl<'t, 'a> View<'t, 'a, Calendar> {
    /// Evaluates every time zone which the calendar defines, by their identifiers.
    ///
    /// Definitions which cannot be evaluated are omitted. The reason can be found by evaluating them
    /// [individually](Self::time_zone).
    pub fn time_zones(self) -> HashMap<String, CustomTimeZone> {
        let mut zones = HashMap::new();
        for zone in self.children::<TimeZone>() {
            if let Ok(Some(id)) = zone.get::<TzId>()
                && let Entry::Vacant(entry) = zones.entry(id.value.into_owned())
                && let Ok(evaluated) = zone.evaluate()
            {
                entry.insert(evaluated);
            }
        }
        zones
    }
    /// Returns the definition of the time zone with the given identifier, as used in `TZID`
    /// parameters.
    pub fn time_zone(self, tz_id: &str) -> Option<View<'t, 'a, TimeZone>> {
        self.children::<TimeZone>().find(|zone| {
            let id = zone.get::<TzId>().ok().flatten();
            id.is_some_and(|id| id.value == tz_id)
        })
    }
}

impl View<'_, '_, TimeZone> {
    /// Evaluates the definition, so that it can be used to convert times to and from UTC.
    ///
    /// This only uses the definition itself. In particular, the identifier is not compared with
    /// those of the IANA time zone database.
    ///
    /// ```
    /// use calico::{Document, component::{Calendar, Event}, property::{DtStart, RRule}};
    /// use calico::value::{DateTimeOrDate, zone::TimeZone};
    ///
    /// let source = b"BEGIN:VCALENDAR
    /// BEGIN:VTIMEZONE
    /// TZID:Zurich
    /// BEGIN:DAYLIGHT
    /// DTSTART:19810329T020000
    /// RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU
    /// TZOFFSETFROM:+0100
    /// TZOFFSETTO:+0200
    /// END:DAYLIGHT
    /// BEGIN:STANDARD
    /// DTSTART:19961027T030000
    /// RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU
    /// TZOFFSETFROM:+0200
    /// TZOFFSETTO:+0100
    /// END:STANDARD
    /// END:VTIMEZONE
    /// BEGIN:VEVENT
    /// DTSTART;TZID=Zurich:20260328T090000
    /// RRULE:FREQ=DAILY;UNTIL=20260329T070000Z
    /// END:VEVENT
    /// END:VCALENDAR
    /// ";
    /// let document = Document::parse(source)?;
    /// let calendar = document.components[0].view::<Calendar>().unwrap();
    /// let event = calendar.children::<Event>().next().unwrap();
    ///
    /// let start = event.get::<DtStart>()?.unwrap();
    /// let tz_id = start.property.param::<calico::param::TzId>()?.unwrap();
    /// let zone = calendar.time_zone(&tz_id).unwrap().evaluate()?;
    ///
    /// let rule = event.get_all::<RRule>().next().unwrap()?.value;
    /// let DateTimeOrDate::DateTime(start) = start.value else { unreachable!() };
    /// let hours: Vec<_> = rule
    ///     .occurrences_in(start.to_local().unwrap(), &zone)?
    ///     .map(|occurrence| occurrence.utc.time.hour() as u8)
    ///     .collect();
    /// assert_eq!(hours, [8, 7]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn evaluate(self) -> Result<CustomTimeZone, TimeZoneError> {
        let standard = self.children::<Standard>().map(observance);
        let daylight = self.children::<Daylight>().map(observance);
        let observances = standard.chain(daylight).collect::<Result<Vec<_>, _>>()?;
        Ok(CustomTimeZone::new(observances)?)
    }
}

fn required<T>(
    name: &'static str,
    reading: Result<Option<Reading<'_, '_, T>>, ReadError>,
) -> Result<T, TimeZoneError> {
    match reading? {
        Some(reading) => Ok(reading.value),
        None => Err(TimeZoneError::MissingProperty { name }),
    }
}

fn local(
    name: &'static str,
    date_time: DateTime<TimeFormat>,
) -> Result<DateTime<Local>, TimeZoneError> {
    date_time.to_local().ok_or(TimeZoneError::NotLocal { name })
}

fn observance<C: ComponentKind>(view: View<'_, '_, C>) -> Result<Observance, TimeZoneError>
where
    DtStart: RequiredIn<C>,
    TzOffsetFrom: RequiredIn<C>,
    TzOffsetTo: RequiredIn<C>,
    RRule: ManyIn<C>,
    RDate: ManyIn<C>,
    ExDate: ManyIn<C>,
{
    let start = match required("DTSTART", view.get::<DtStart>())? {
        DateTimeOrDate::DateTime(start) => local("DTSTART", start)?,
        // This is invalid, but occurs in practice, and there is only one plausible meaning.
        DateTimeOrDate::Date(date) => at_midnight(date, Local),
    };
    let mut observance = Observance {
        start,
        offset_from: required("TZOFFSETFROM", view.get::<TzOffsetFrom>())?,
        offset_to: required("TZOFFSETTO", view.get::<TzOffsetTo>())?,
        rules: Vec::new(),
        dates: Vec::new(),
        exceptions: Vec::new(),
    };
    for rule in view.get_all::<RRule>() {
        observance.rules.push(rule?.value);
    }
    for dates in view.get_all::<RDate>() {
        let RDateSeq::DateTime(dates) = dates?.value else {
            return Err(TimeZoneError::NotLocal { name: "RDATE" });
        };
        for date in dates {
            observance.dates.push(local("RDATE", date)?);
        }
    }
    for exceptions in view.get_all::<ExDate>() {
        let ExDateSeq::DateTime(exceptions) = exceptions?.value else {
            return Err(TimeZoneError::NotLocal { name: "EXDATE" });
        };
        for exception in exceptions {
            observance.exceptions.push(local("EXDATE", exception)?);
        }
    }
    Ok(observance)
}
