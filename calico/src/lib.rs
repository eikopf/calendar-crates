#![doc = include_str!("../README.md")]

mod codec;
pub mod component;
mod document;
mod error;
mod fold;
mod line;
pub mod param;
pub mod property;
pub mod model;
pub mod parser;
pub mod serializer;
pub mod value;
mod view;

pub use document::{Component, Document, SkipReason, SkippedLine};
pub use error::{LineError, ReadError, ReadErrorKind, StructureError, StructureErrorKind};
pub use line::{Param, Property};
pub use view::{Reading, View, ViewMut};
