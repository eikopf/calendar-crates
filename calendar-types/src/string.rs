//! String data model types.

use std::{num::NonZero, str::FromStr};

use dizzy::DstNewtype;
use thiserror::Error;

/// Re-export of the error type from the `language-tags` crate.
pub use language_tags::ParseError as LanguageTagParseError;

/// A BCP 47 language tag (RFC 5646).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LanguageTag(language_tags::LanguageTag);

impl LanguageTag {
    /// Parses a language tag from a string.
    pub fn parse(s: &str) -> Result<Self, language_tags::ParseError> {
        language_tags::LanguageTag::parse(s).map(LanguageTag)
    }

    /// Returns the language tag as a string.
    #[inline]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// Returns the primary language subtag.
    #[inline]
    pub fn primary_language(&self) -> &str {
        self.0.primary_language()
    }
}

impl FromStr for LanguageTag {
    type Err = language_tags::ParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl std::fmt::Display for LanguageTag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.0, f)
    }
}

/// An error indicating that a string is not a valid UID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum InvalidUidError {
    #[error("expected at least one character")]
    EmptyString,
}

/// A globally unique identifier.
///
/// This type is used by both JSCalendar (RFC 8984 §4.1.1) and iCalendar (RFC 5545 §3.8.4.7).
/// The value is an arbitrary non-empty string with no particular format required.
/// Uniqueness is a semantic property and is not enforced by this type.
#[derive(PartialEq, Eq, PartialOrd, Ord, Hash, DstNewtype)]
#[dizzy(invariant = Uid::str_is_uid, error = InvalidUidError)]
#[dizzy(constructor = pub new)]
#[dizzy(getter = pub const as_str)]
#[dizzy(derive(Debug, CloneBoxed, IntoBoxed))]
#[dizzy(owned = pub UidBuf(String))]
#[dizzy(derive_owned(Debug, IntoBoxed))]
#[repr(transparent)]
pub struct Uid(str);

impl std::fmt::Display for Uid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Uid {
    fn str_is_uid(s: &str) -> Result<(), InvalidUidError> {
        if s.is_empty() {
            return Err(InvalidUidError::EmptyString);
        }
        Ok(())
    }
}

/// An error indicating that a string is not a valid URI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum InvalidUriError {
    /// The string is empty.
    #[error("expected at least one character")]
    EmptyString,
    /// The string has no colon, which must follow the scheme.
    #[error("missing colon after scheme")]
    MissingColon,
    /// The scheme does not start with a letter.
    #[error("scheme must start with a letter")]
    SchemeStartsWithNonLetter,
    /// The scheme contains a character which is not permitted.
    #[error("invalid character in scheme: {c}")]
    InvalidSchemeChar {
        /// The position of the character in bytes.
        index: usize,
        /// The character.
        c: char,
    },
}

/// A URI string (RFC 3986).
///
/// # Invariants
/// 1. The underlying string is not empty.
/// 2. The string contains a colon separating the scheme from the rest.
/// 3. The scheme starts with a letter and contains only letters, digits, `+`, `-`, or `.`.
#[derive(PartialEq, Eq, PartialOrd, Ord, Hash, DstNewtype)]
#[dizzy(invariant = Uri::str_is_uri, error = InvalidUriError)]
#[dizzy(constructor = pub new)]
#[dizzy(getter = pub const as_str)]
#[dizzy(derive(Debug, CloneBoxed, IntoBoxed))]
#[dizzy(owned = pub UriBuf(String))]
#[dizzy(derive_owned(Debug, IntoBoxed))]
#[repr(transparent)]
pub struct Uri(str);

impl std::fmt::Display for Uri {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Uri {
    fn str_is_uri(s: &str) -> Result<(), InvalidUriError> {
        let (scheme, _rest) = s.split_once(':').ok_or(if s.is_empty() {
            InvalidUriError::EmptyString
        } else {
            InvalidUriError::MissingColon
        })?;

        let mut chars = scheme.chars().enumerate();

        match chars.next() {
            None => return Err(InvalidUriError::MissingColon),
            Some((_, c)) if !c.is_ascii_alphabetic() => {
                return Err(InvalidUriError::SchemeStartsWithNonLetter);
            }
            Some(_) => {}
        }

        for (index, c) in chars {
            if !c.is_ascii_alphanumeric() && c != '+' && c != '-' && c != '.' {
                return Err(InvalidUriError::InvalidSchemeChar { index, c });
            }
        }

        Ok(())
    }

    /// Returns the scheme portion of the URI (before the first colon).
    #[inline(always)]
    pub fn scheme(&self) -> &str {
        self.as_str()
            .split_once(':')
            .expect("a Uri must contain a colon")
            .0
    }
}

/// An error indicating that a string is not a valid iCalendar name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum InvalidNameError {
    /// The string was empty.
    #[error("name must not be empty")]
    EmptyString,
    /// A character that is not alphanumeric or hyphen was found.
    #[error("invalid character {c:?} at byte index {index}")]
    InvalidChar {
        /// The byte index of the invalid character.
        index: usize,
        /// The invalid character.
        c: char,
    },
}

/// A name in a content line (RFC 5545 §3.1), or any value satisfying the `iana-token` grammar.
///
/// The values of this type are non-empty strings whose characters are ASCII alphanumeric or
/// hyphen (U+002D).
#[derive(PartialEq, Eq, PartialOrd, Ord, Hash, DstNewtype)]
#[dizzy(invariant = Name::str_is_name, error = InvalidNameError)]
#[dizzy(constructor = pub new)]
#[dizzy(getter = pub const as_str)]
#[dizzy(derive(Debug, CloneBoxed, IntoBoxed))]
#[repr(transparent)]
pub struct Name(str);

impl Name {
    fn str_is_name(s: &str) -> Result<(), InvalidNameError> {
        if s.is_empty() {
            return Err(InvalidNameError::EmptyString);
        }
        for (index, c) in s.char_indices() {
            if !c.is_ascii_alphanumeric() && c != '-' {
                return Err(InvalidNameError::InvalidChar { index, c });
            }
        }
        Ok(())
    }

    /// Returns the length of this name.
    pub fn len(&self) -> NonZero<usize> {
        // SAFETY: Name invariant guarantees non-empty
        unsafe { NonZero::new_unchecked(self.0.len()) }
    }
}

impl std::fmt::Display for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}
