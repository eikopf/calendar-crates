#![doc = include_str!("../README.md")]
#![warn(missing_docs)]

mod codec;
mod error;
mod instance;
pub mod object;
mod patch;
pub mod property;
mod rule;
mod text;
mod validate;
pub mod value;
mod zone;

pub use error::{KindError, ParseError, ReadError, ReadErrorKind};
pub use instance::{Instance, InstanceError, InstanceTime, Instances};
pub use object::{Object, ObjectMap};
pub use patch::{PatchError, PatchErrorKind, PatchObject};
pub use validate::{Level, Violation, ViolationKind};
pub use zone::TimeZoneError;
