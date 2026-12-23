//! Evaluation of the time zones defined by version 1.0.

use calendar_types::zone::{CustomTimeZone, InvalidTimeZoneError, Observance};

use crate::{
    error::ReadError,
    object::{
        Object,
        v1::{TimeZone, TimeZoneRule},
    },
    property::{RecurrenceOverrides, Start, v1},
};

/// The reasons for which the definition of a time zone cannot be evaluated.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TimeZoneError {
    /// A property cannot be read.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// The definition has no meaning as a whole.
    #[error(transparent)]
    Invalid(#[from] InvalidTimeZoneError),
}

impl Object<TimeZone> {
    /// Evaluates the definition, so that it can be used to convert times to and from UTC.
    pub fn evaluate(&self) -> Result<CustomTimeZone, TimeZoneError> {
        let standard = self.get::<v1::Standard>()?.unwrap_or_default();
        let daylight = self.get::<v1::Daylight>()?.unwrap_or_default();
        let observances = standard.into_iter().chain(daylight).map(observance);
        Ok(CustomTimeZone::new(
            observances.collect::<Result<Vec<_>, _>>()?,
        )?)
    }
}

fn observance(rule: &Object<TimeZoneRule>) -> Result<Observance, ReadError> {
    let overrides = rule.get::<RecurrenceOverrides>()?.unwrap_or_default();
    let (exceptions, dates): (Vec<_>, Vec<_>) = overrides
        .into_iter()
        .partition(|(_, changes)| changes.is_exclusion());
    Ok(Observance {
        start: rule.require::<Start>()?,
        offset_from: rule.require::<v1::OffsetFrom>()?,
        offset_to: rule.require::<v1::OffsetTo>()?,
        rules: rule.get::<v1::RecurrenceRules>()?.unwrap_or_default(),
        dates: dates.into_iter().map(|(date, _)| date).collect(),
        exceptions: exceptions.into_iter().map(|(date, _)| date).collect(),
    })
}
