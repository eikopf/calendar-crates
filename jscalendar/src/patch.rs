//! Patches, which describe the differences between two objects (§1.5.9).

use std::fmt;

use ref_cast::{RefCastCustom, ref_cast_custom};
use serde_json::{Map, Value};

/// A set of patches to a JSON object.
///
/// Each associates a path with the value which should be found there, or `null` if there should not
/// be one. Paths are sequences of property names, map keys, and array indices, separated by `/`.
#[derive(RefCastCustom)]
#[repr(transparent)]
pub struct PatchObject {
    map: Map<String, Value>,
}

impl PatchObject {
    #[ref_cast_custom]
    pub(crate) fn cast(map: &Map<String, Value>) -> &Self;

    /// Interprets a JSON object as a set of patches.
    ///
    /// Patches are only checked when they are [applied](Self::apply), since whether they are valid
    /// depends on the object.
    pub fn from_map(map: &Map<String, Value>) -> &Self {
        Self::cast(map)
    }

    /// The underlying JSON object.
    pub fn as_map(&self) -> &Map<String, Value> {
        &self.map
    }

    /// Returns `true` iff this excludes an occurrence of a recurring object, rather than describing
    /// how it is different (§3.3.4).
    pub fn is_exclusion(&self) -> bool {
        self.map.get("excluded") == Some(&Value::Bool(true))
    }

    /// Returns the result of applying every patch to an object. If any of them are invalid, then none
    /// can be applied.
    ///
    /// ```
    /// use jscalendar::PatchObject;
    /// use serde_json::json;
    ///
    /// let object = json!({"title": "Lunch", "locations": {"a": {"name": "Zurich"}}});
    /// let patch = json!({"title": null, "locations/a/name": "Bern"});
    ///
    /// let patch = PatchObject::from_map(patch.as_object().unwrap());
    /// let patched = patch.apply(object.as_object().unwrap())?;
    /// assert_eq!(json!(patched), json!({"locations": {"a": {"name": "Bern"}}}));
    /// # Ok::<(), jscalendar::PatchError>(())
    /// ```
    pub fn apply(&self, object: &Map<String, Value>) -> Result<Map<String, Value>, PatchError> {
        let mut patches = Vec::with_capacity(self.map.len());
        for (pointer, value) in &self.map {
            let error = |kind| PatchError {
                pointer: pointer.clone(),
                kind,
            };
            let tokens = tokens(pointer).ok_or_else(|| error(PatchErrorKind::InvalidPointer))?;
            patches.push((tokens, pointer, value));
        }
        // If any pointer is a prefix of others, then the first of those directly follows it.
        patches.sort_by(|(a, ..), (b, ..)| a.cmp(b));
        for pair in patches.windows(2) {
            let [(a, prefix, _), (b, pointer, _)] = pair else {
                continue;
            };
            if b.starts_with(a) {
                return Err(PatchError {
                    pointer: (*pointer).clone(),
                    kind: PatchErrorKind::Overlap {
                        other: (*prefix).clone(),
                    },
                });
            }
        }

        let mut patched = Value::Object(object.clone());
        for (tokens, pointer, value) in patches {
            set(&mut patched, &tokens, value).map_err(|kind| PatchError {
                pointer: pointer.clone(),
                kind,
            })?;
        }
        match patched {
            Value::Object(map) => Ok(map),
            _ => unreachable!("a patch cannot replace the object itself"),
        }
    }
}

impl PartialEq for PatchObject {
    fn eq(&self, other: &Self) -> bool {
        self.map == other.map
    }
}

impl fmt::Debug for PatchObject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.map, f)
    }
}

/// Splits a JSON pointer (RFC 6901) without its leading `/`.
pub(crate) fn tokens(pointer: &str) -> Option<Vec<String>> {
    if pointer.is_empty() || pointer.starts_with('/') {
        return None;
    }
    let tokens = pointer.split('/').map(|token| {
        let mut parts = token.split('~');
        let mut decoded = parts.next().unwrap_or_default().to_owned();
        for part in parts {
            let (escaped, rest) = match part.as_bytes().first()? {
                b'0' => ('~', &part[1..]),
                b'1' => ('/', &part[1..]),
                _ => return None,
            };
            decoded.push(escaped);
            decoded.push_str(rest);
        }
        Some(decoded)
    });
    tokens.collect()
}

fn array_index(token: &str, len: usize) -> Result<usize, PatchErrorKind> {
    let is_canonical = token == "0" || !token.starts_with(['0', '+']);
    let index = token
        .parse()
        .ok()
        .filter(|&index| is_canonical && index < len);
    index.ok_or(PatchErrorKind::NotFound)
}

fn set(mut target: &mut Value, tokens: &[String], value: &Value) -> Result<(), PatchErrorKind> {
    let Some((last, parents)) = tokens.split_last() else {
        return Err(PatchErrorKind::InvalidPointer);
    };
    for token in parents {
        target = match target {
            Value::Object(map) => map.get_mut(token).ok_or(PatchErrorKind::NotFound)?,
            Value::Array(items) => {
                let index = array_index(token, items.len())?;
                &mut items[index]
            }
            _ => return Err(PatchErrorKind::NotFound),
        };
    }
    match target {
        Value::Object(map) if value.is_null() => {
            map.remove(last);
        }
        Value::Object(map) => {
            map.insert(last.clone(), value.clone());
        }
        Value::Array(_) if value.is_null() => return Err(PatchErrorKind::ArrayRemoval),
        Value::Array(items) => {
            let index = array_index(last, items.len())?;
            items[index] = value.clone();
        }
        _ => return Err(PatchErrorKind::NotFound),
    }
    Ok(())
}

/// A patch which cannot be applied to an object.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid patch for {pointer:?}: {kind}")]
pub struct PatchError {
    /// The path of the patch.
    pub pointer: String,
    /// What went wrong.
    pub kind: PatchErrorKind,
}

/// The reasons for which a patch cannot be applied.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PatchErrorKind {
    /// The path is empty, starts with `/`, or contains `~` other than as part of an escape.
    #[error("this is not a valid path")]
    InvalidPointer,
    /// The path refers to the inside of something which does not exist.
    #[error("there is nothing with this path")]
    NotFound,
    /// The patch would remove an item from an array, which is not permitted.
    #[error("items cannot be removed from an array")]
    ArrayRemoval,
    /// The path refers to the inside of something which is also patched as a whole.
    #[error("this overlaps with the patch for {other:?}")]
    Overlap {
        /// The path of the other patch.
        other: String,
    },
    /// The property cannot differ between occurrences of an object.
    #[error("this property cannot be changed for individual occurrences")]
    Forbidden,
}
