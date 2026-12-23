//! Spans of source text containing line folds (RFC 5545 §3.1).

use std::{borrow::Cow, str::Utf8Error};

use winnow::{
    ascii::Caseless,
    error::Needed,
    stream::{Checkpoint, Compare, CompareResult, Offset, Stream, StreamIsPartial},
};

/// A span of bytes in which line folds are invisible.
///
/// As a [`Stream`] it yields only the bytes between folds, so parsers need not be aware of folds,
/// nor does the source have to be copied in order to remove them. All offsets are in terms of the
/// underlying bytes, i.e. they do count folds.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Folded<'a>(pub(crate) &'a [u8]);

impl<'a> Folded<'a> {
    /// Returns `true` iff there is nothing in this span except for folds.
    pub(crate) fn is_empty(self) -> bool {
        self.peek_token().is_none()
    }

    /// Iterates over the bytes between folds together with their offsets.
    pub(crate) fn tokens(self) -> Tokens<'a> {
        Tokens {
            offset: 0,
            source: self.0,
        }
    }

    /// The length of this span after unfolding.
    pub(crate) fn unfolded_len(self) -> usize {
        self.tokens().count()
    }

    /// Removes all folds, copying only if there are any.
    pub(crate) fn unfold(self) -> Cow<'a, [u8]> {
        let (_, rest) = split_fold_prefix(self.0);
        if !rest.contains(&b'\n') {
            return Cow::Borrowed(rest);
        }
        let mut unfolded = Vec::with_capacity(rest.len());
        unfolded.extend(Folded(rest).tokens().map(|(_, b)| b));
        Cow::Owned(unfolded)
    }

    /// Like [`Folded::unfold`], but requires the result to be UTF-8. Note that a fold may fall
    /// within a character, in which case the span itself is not.
    pub(crate) fn to_str(self) -> Result<Cow<'a, str>, Utf8Error> {
        match self.unfold() {
            Cow::Borrowed(bytes) => str::from_utf8(bytes).map(Cow::Borrowed),
            Cow::Owned(bytes) => String::from_utf8(bytes)
                .map(Cow::Owned)
                .map_err(|e| e.utf8_error()),
        }
    }

    fn compare_with(self, expected: &[u8], eq: impl Fn(&u8, &u8) -> bool) -> CompareResult {
        let mut tokens = self.tokens();
        let mut end = 0;
        for b in expected {
            match tokens.next() {
                Some((offset, token)) if eq(&token, b) => end = offset + 1,
                Some(_) => return CompareResult::Error,
                None => return CompareResult::Incomplete,
            }
        }
        CompareResult::Ok(end)
    }
}

impl std::fmt::Debug for Folded<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        winnow::BStr::new(self.0).fmt(f)
    }
}

impl<'a> Offset<Checkpoint<&'a [u8], &'a [u8]>> for Folded<'a> {
    fn offset_from(&self, other: &Checkpoint<&'a [u8], &'a [u8]>) -> usize {
        self.checkpoint().offset_from(other)
    }
}

impl<'a> Stream for Folded<'a> {
    type Token = u8;
    type Slice = Self;
    type IterOffsets = Tokens<'a>;
    type Checkpoint = Checkpoint<&'a [u8], &'a [u8]>;

    #[inline]
    fn iter_offsets(&self) -> Self::IterOffsets {
        self.tokens()
    }

    #[inline]
    fn eof_offset(&self) -> usize {
        // Trailing folds have no content, so they must not count as remaining input.
        if self.is_empty() { 0 } else { self.0.len() }
    }

    #[inline]
    fn next_token(&mut self) -> Option<Self::Token> {
        let (_, rest) = split_fold_prefix(self.0);
        let (token, rest) = match rest {
            [token, rest @ ..] => (Some(*token), rest),
            [] => (None, rest),
        };
        self.0 = rest;
        token
    }

    #[inline]
    fn peek_token(&self) -> Option<Self::Token> {
        split_fold_prefix(self.0).1.first().copied()
    }

    #[inline]
    fn offset_for<P: Fn(Self::Token) -> bool>(&self, predicate: P) -> Option<usize> {
        self.tokens()
            .find(|&(_, token)| predicate(token))
            .map(|(offset, _)| offset)
    }

    #[inline]
    fn offset_at(&self, tokens: usize) -> Result<usize, Needed> {
        match tokens.checked_sub(1) {
            None => Ok(0),
            Some(last) => match self.tokens().nth(last) {
                Some((offset, _)) => Ok(offset + 1),
                None => Err(Needed::Unknown),
            },
        }
    }

    #[inline]
    fn next_slice(&mut self, offset: usize) -> Self::Slice {
        let (head, tail) = self.0.split_at(offset);
        self.0 = tail;
        Folded(head)
    }

    #[inline]
    fn peek_slice(&self, offset: usize) -> Self::Slice {
        Folded(&self.0[..offset])
    }

    #[inline]
    fn checkpoint(&self) -> Self::Checkpoint {
        self.0.checkpoint()
    }

    #[inline]
    fn reset(&mut self, checkpoint: &Self::Checkpoint) {
        self.0.reset(checkpoint)
    }

    #[inline]
    fn raw(&self) -> &dyn std::fmt::Debug {
        self
    }
}

impl StreamIsPartial for Folded<'_> {
    type PartialState = ();

    fn complete(&mut self) -> Self::PartialState {}

    fn restore_partial(&mut self, _state: Self::PartialState) {}

    fn is_partial_supported() -> bool {
        false
    }
}

impl Compare<char> for Folded<'_> {
    fn compare(&self, expected: char) -> CompareResult {
        self.compare_with(expected.encode_utf8(&mut [0; 4]).as_bytes(), u8::eq)
    }
}

impl Compare<Caseless<&str>> for Folded<'_> {
    fn compare(&self, Caseless(expected): Caseless<&str>) -> CompareResult {
        self.compare_with(expected.as_bytes(), u8::eq_ignore_ascii_case)
    }
}

/// The iterator returned by [`Folded::tokens`].
#[derive(Debug, Clone)]
pub struct Tokens<'a> {
    offset: usize,
    source: &'a [u8],
}

impl Iterator for Tokens<'_> {
    type Item = (usize, u8);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let (folds, rest) = split_fold_prefix(&self.source[self.offset..]);
        let token = *rest.first()?;
        let offset = self.offset + folds.len();
        self.offset = offset + 1;
        Some((offset, token))
    }
}

/// Splits off the longest prefix consisting only of folds.
///
/// A fold is a line break followed by a space or a tab. Although the line break should be CRLF, a
/// bare LF is common in practice.
#[inline]
fn split_fold_prefix(source: &[u8]) -> (&[u8], &[u8]) {
    let mut rest = source;
    while let [b'\r', b'\n', b' ' | b'\t', tail @ ..] | [b'\n', b' ' | b'\t', tail @ ..] = rest {
        rest = tail;
    }
    source.split_at(source.len() - rest.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::{collection::vec, prelude::*, sample::select};

    /// Removes folds in the most obvious way.
    fn unfold_naively(source: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < source.len() {
            let fold = ["\r\n ", "\r\n\t", "\n ", "\n\t"]
                .into_iter()
                .find(|fold| source[i..].starts_with(fold.as_bytes()));
            match fold {
                Some(fold) => i += fold.len(),
                None => {
                    out.push(source[i]);
                    i += 1;
                }
            }
        }
        out
    }

    fn source() -> impl Strategy<Value = Vec<u8>> {
        vec(select(b"ab \t\r\n\r\n ".to_vec()), 0..40)
    }

    proptest! {
        #[test]
        fn folds_are_invisible(source in source()) {
            let expected = unfold_naively(&source);
            let folded = Folded(&source);
            prop_assert_eq!(&*folded.unfold(), &expected[..]);
            prop_assert_eq!(folded.unfolded_len(), expected.len());
            prop_assert_eq!(folded.is_empty(), expected.is_empty());
            prop_assert_eq!(folded.eof_offset() == 0, expected.is_empty());

            let mut stream = folded;
            let streamed: Vec<_> = std::iter::from_fn(|| stream.next_token()).collect();
            prop_assert_eq!(streamed, expected);
        }

        /// Slicing at the offset of a token splits the content at that token.
        #[test]
        fn slices_split_between_tokens(source in source(), n in 0..40usize) {
            let expected = unfold_naively(&source);
            let mut stream = Folded(&source);
            match stream.offset_at(n) {
                Ok(offset) => {
                    prop_assert_eq!(&*stream.peek_slice(offset).unfold(), &expected[..n]);
                    prop_assert_eq!(&*stream.next_slice(offset).unfold(), &expected[..n]);
                    prop_assert_eq!(&*stream.unfold(), &expected[n..]);
                }
                Err(_) => prop_assert!(n > expected.len()),
            }
        }
    }

    #[test]
    fn unfolding_copies_only_if_there_are_folds() {
        assert!(matches!(Folded(b"abc").unfold(), Cow::Borrowed(b"abc")));
        assert!(matches!(
            Folded(b"\r\n abc").unfold(),
            Cow::Borrowed(b"abc")
        ));
        assert!(matches!(Folded(b"a\r\n bc").unfold(), Cow::Owned(_)));
    }

    #[test]
    fn folds_may_fall_within_characters() {
        assert_eq!(Folded(b"\xCE\r\n\t\xBB").to_str().unwrap(), "λ");
        assert!(Folded(b"\xCE\r\n").to_str().is_err());
    }

    #[test]
    fn comparison_ignores_folds() {
        let span = Folded(b"\r\n Ab\n\tc");
        assert_eq!(span.compare(Caseless("aB")), CompareResult::Ok(5));
        assert_eq!(span.compare(Caseless("abc")), CompareResult::Ok(8));
        assert_eq!(span.compare(Caseless("abcd")), CompareResult::Incomplete);
        assert_eq!(span.compare(Caseless("ac")), CompareResult::Error);
        assert_eq!(span.compare('A'), CompareResult::Ok(4));
        assert_eq!(span.compare('a'), CompareResult::Error);
    }
}
