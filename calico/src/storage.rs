//! Storage for the bytes of a line.

use std::{borrow::Cow, ops::Deref};

#[cfg(feature = "bytes")]
use bytes::Bytes;

use crate::fold::Folded;

/// The bytes of a line, which are only copied when they are modified.
#[derive(Debug, Clone)]
pub(crate) enum Storage<'a> {
    /// Part of a borrowed source.
    Borrowed(&'a [u8]),
    /// Part of a reference-counted source.
    #[cfg(feature = "bytes")]
    Shared(Bytes),
    /// Independent of any source.
    Owned(Vec<u8>),
}

impl Deref for Storage<'_> {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &[u8] {
        match self {
            Self::Borrowed(bytes) => bytes,
            #[cfg(feature = "bytes")]
            Self::Shared(bytes) => bytes,
            Self::Owned(bytes) => bytes,
        }
    }
}

impl<'a> Storage<'a> {
    /// Removes all folds, copying unless the bytes are borrowed and contain none.
    pub(crate) fn unfold(self) -> Cow<'a, [u8]> {
        match self {
            Self::Borrowed(bytes) => Folded(bytes).unfold(),
            bytes => Cow::Owned(Folded(&bytes).unfold().into_owned()),
        }
    }

    /// Detaches these bytes from a borrowed source. Shared bytes are already independent of any
    /// lifetime, so they are not copied.
    pub(crate) fn into_owned(self) -> Storage<'static> {
        match self {
            Self::Borrowed(bytes) => Storage::Owned(bytes.to_vec()),
            #[cfg(feature = "bytes")]
            Self::Shared(bytes) => Storage::Shared(bytes),
            Self::Owned(bytes) => Storage::Owned(bytes),
        }
    }
}
