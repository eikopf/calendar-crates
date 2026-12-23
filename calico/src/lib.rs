#![doc = include_str!("../README.md")]
#![warn(missing_docs)]

mod codec;
pub mod component;
mod document;
mod error;
mod fold;
mod line;
pub mod param;
pub mod property;
mod scheduling;
mod series;
mod storage;
mod validate;
pub mod value;
mod view;
mod zone;

pub use document::{Component, Document, SkipReason, SkippedLine};
pub use error::{
    LineError, ReadError, ReadErrorKind, ReservedNameError, StructureError, StructureErrorKind,
};
pub use line::{Param, Property};
pub use series::{Instance, InstanceTime, Instances, RecurrenceError, Recurring, Series};
pub use validate::{Level, Violation, ViolationKind};
pub use view::{CheckedView, Reading, View, ViewMut};
pub use zone::TimeZoneError;
