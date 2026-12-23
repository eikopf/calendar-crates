//! Error types.

/// A property which cannot be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.message())]
pub struct ReadError {
    /// Where the error is, relative to the object which was read. This is a sequence of property
    /// names, map keys, and array indices, separated by `/`.
    pub path: String,
    /// What went wrong.
    pub kind: ReadErrorKind,
}

impl ReadError {
    pub(crate) fn new(kind: ReadErrorKind) -> Self {
        Self {
            path: String::new(),
            kind,
        }
    }

    pub(crate) fn invalid(expected: &'static str) -> Self {
        Self::new(ReadErrorKind::Invalid { expected })
    }

    pub(crate) fn missing(name: &str) -> Self {
        Self::new(ReadErrorKind::Missing).within(name)
    }

    /// Adds the name of the thing within which the error occurred to the path.
    pub(crate) fn within(mut self, segment: &str) -> Self {
        self.path = join(segment, &self.path);
        self
    }

    fn message(&self) -> String {
        match &self.kind {
            ReadErrorKind::Missing => format!("{} is missing", self.path),
            kind => format!("invalid {}: {kind}", self.path),
        }
    }
}

/// Joins two paths.
pub(crate) fn join(a: &str, b: &str) -> String {
    match (a.is_empty(), b.is_empty()) {
        (true, _) => b.to_owned(),
        (_, true) => a.to_owned(),
        _ => format!("{a}/{b}"),
    }
}

/// The ways in which a property can be unreadable.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ReadErrorKind {
    /// A mandatory property is missing.
    #[error("the property is missing")]
    Missing,
    /// The value has the wrong JSON type.
    #[error("expected {expected}, not {actual}")]
    WrongType {
        /// The expected JSON type.
        expected: &'static str,
        /// The actual JSON type.
        actual: &'static str,
    },
    /// The value has the right JSON type, but is not valid.
    #[error("expected {expected}")]
    Invalid {
        /// A description of the expected value.
        expected: &'static str,
    },
    /// The value is an object of a different type, as given by its `@type` property.
    #[error("expected an object of type {expected}, not {actual}")]
    WrongObject {
        /// The name of the expected type.
        expected: &'static str,
        /// The name of the actual type.
        actual: String,
    },
    /// Part of a recurrence rule has no meaning in combination with its frequency.
    #[error("not permitted in combination with the frequency of the rule")]
    Inapplicable,
}

/// A JSON value is not an object of the expected type.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KindError {
    /// The value is not a JSON object.
    #[error("expected an object of type {expected}, not {actual}")]
    NotAnObject {
        /// The name of the expected type.
        expected: &'static str,
        /// The actual JSON type.
        actual: &'static str,
    },
    /// The object has no `@type` property.
    #[error("expected an object of type {expected}, but it has no @type")]
    Untyped {
        /// The name of the expected type.
        expected: &'static str,
    },
    /// The object is of a different type.
    #[error("expected an object of type {expected}, not {actual}")]
    Mismatch {
        /// The name of the expected type.
        expected: &'static str,
        /// The value of the `@type` property.
        actual: String,
    },
}

/// The reasons for which a source cannot be parsed.
#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    /// The source is not valid JSON.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// The source is not an object of the expected type.
    #[error(transparent)]
    Kind(#[from] KindError),
}
