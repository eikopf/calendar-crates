//! Error types.

use std::{borrow::Cow, num::NonZeroUsize, str::Utf8Error};

/// The reason a line is not a property.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LineError {
    /// The line starts with something that cannot be a name.
    #[error("line does not start with a property name")]
    InvalidName,
    /// The line has a name but no value.
    #[error("line has no ':' separating its name from its value")]
    MissingColon,
}

/// A property was given the name `BEGIN` or `END`, which delimit components.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("BEGIN and END are not properties")]
pub struct ReservedNameError;

/// An error in the nesting of components.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("line {source_line}: {kind}")]
pub struct StructureError {
    /// The 1-based line number in the source.
    pub source_line: NonZeroUsize,
    /// What went wrong.
    pub kind: StructureErrorKind,
}

/// The ways in which components can be improperly nested.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StructureErrorKind {
    /// An `END` occurred outside of any component.
    #[error("END:{found} has no matching BEGIN")]
    UnexpectedEnd {
        /// The name given by the `END`.
        found: String,
    },
    /// An `END` did not match the innermost `BEGIN`.
    #[error("expected END:{expected}, found END:{found}")]
    MismatchedEnd {
        /// The name of the innermost component.
        expected: String,
        /// The name given by the `END`.
        found: String,
    },
    /// The source ended within a component. The line number is that of its `BEGIN`.
    #[error("BEGIN:{name} has no matching END")]
    Unterminated {
        /// The name of the component.
        name: String,
    },
    /// Components are nested more deeply than any legitimate document requires.
    #[error("components are nested too deeply")]
    TooDeep,
}

/// An error reading the value of a single property or parameter.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}invalid {name}: {kind}", self.location())]
pub struct ReadError {
    /// The name of the property or parameter.
    pub name: Cow<'static, str>,
    /// The 1-based line number of the property, if it came from a source.
    pub source_line: Option<NonZeroUsize>,
    /// What went wrong.
    #[source]
    pub kind: ReadErrorKind,
}

impl ReadError {
    fn location(&self) -> String {
        match self.source_line {
            Some(line) => format!("line {line}: "),
            None => String::new(),
        }
    }
}

/// The ways in which a value can be unreadable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ReadErrorKind {
    /// The value does not have the expected form.
    #[error("unexpected input at byte {offset} of the value")]
    Syntax {
        /// Where the value ceases to have the expected form, in bytes of the unfolded value.
        offset: usize,
    },
    /// The value has the expected form, but denotes something impossible or contradictory, such as
    /// February 30th.
    #[error("value is well-formed but impossible")]
    Impossible,
    /// The value is not valid UTF-8.
    #[error("value is not valid UTF-8")]
    Encoding(#[from] Utf8Error),
}
