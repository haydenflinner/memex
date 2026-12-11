//! Sequential mirror of `rayon::str`. `ParallelString` on `str`.
//!
//! Like rayon, `Pattern` is a crate-local trait implemented for `char`,
//! char arrays/slices, and `Fn(char) -> bool`. `&str` separators are
//! not part of the surface.

use std::marker::PhantomData;
use std::str::{self, EncodeUtf16};

use crate::imp::iter::{ParIter, Tagged};

/// Character matcher for the `par_split*`/`par_matches*` methods.
/// Mirrors rayon's private `Pattern` trait: `char`, `&[char]`,
/// `[char; N]`, `&[char; N]`, and `F: Fn(char) -> bool + Sync + Send`.
pub trait Pattern: Sync + Send {
    fn is_match(&self, c: char) -> bool;
}

impl Pattern for char {
    fn is_match(&self, c: char) -> bool {
        *self == c
    }
}

impl Pattern for &[char] {
    fn is_match(&self, c: char) -> bool {
        self.contains(&c)
    }
}

impl<const N: usize> Pattern for [char; N] {
    fn is_match(&self, c: char) -> bool {
        self.contains(&c)
    }
}

impl<const N: usize> Pattern for &[char; N] {
    fn is_match(&self, c: char) -> bool {
        self.as_slice().contains(&c)
    }
}

impl<F> Pattern for F
where
    F: Fn(char) -> bool + Sync + Send,
{
    fn is_match(&self, c: char) -> bool {
        self(c)
    }
}

fn split_vec<'a, P: Pattern>(
    s: &'a str,
    sep: P,
) -> ParIter<Tagged<std::vec::IntoIter<&'a str>, P>> {
    let parts: Vec<&'a str> = s.split(|c| sep.is_match(c)).collect();
    ParIter(Tagged(parts.into_iter(), PhantomData))
}

pub type Chars<'a> = ParIter<str::Chars<'a>>;
pub type CharIndices<'a> = ParIter<str::CharIndices<'a>>;
pub type Bytes<'a> = ParIter<str::Bytes<'a>>;
pub type CharsUtf16<'a> = ParIter<EncodeUtf16<'a>>;
pub type Split<'a, P> = ParIter<Tagged<std::vec::IntoIter<&'a str>, P>>;
pub type SplitInclusive<'a, P> = ParIter<Tagged<std::vec::IntoIter<&'a str>, P>>;
pub type SplitTerminator<'a, P> = ParIter<Tagged<std::vec::IntoIter<&'a str>, P>>;
pub type Lines<'a> = ParIter<str::Lines<'a>>;
pub type SplitWhitespace<'a> = ParIter<str::SplitWhitespace<'a>>;
pub type SplitAsciiWhitespace<'a> = ParIter<str::SplitAsciiWhitespace<'a>>;
pub type Matches<'a, P> = ParIter<Tagged<std::vec::IntoIter<&'a str>, P>>;
pub type MatchIndices<'a, P> = ParIter<Tagged<std::vec::IntoIter<(usize, &'a str)>, P>>;

pub trait ParallelString {
    fn as_parallel_string(&self) -> &str;

    fn par_chars(&self) -> Chars<'_> {
        ParIter(self.as_parallel_string().chars())
    }

    fn par_char_indices(&self) -> CharIndices<'_> {
        ParIter(self.as_parallel_string().char_indices())
    }

    fn par_bytes(&self) -> Bytes<'_> {
        ParIter(self.as_parallel_string().bytes())
    }

    fn par_encode_utf16(&self) -> CharsUtf16<'_> {
        ParIter(self.as_parallel_string().encode_utf16())
    }

    fn par_split<P: Pattern>(&self, separator: P) -> Split<'_, P> {
        split_vec(self.as_parallel_string(), separator)
    }

    fn par_split_inclusive<P: Pattern>(&self, separator: P) -> SplitInclusive<'_, P> {
        let s = self.as_parallel_string();
        let parts: Vec<&str> = s.split_inclusive(|c| separator.is_match(c)).collect();
        ParIter(Tagged(parts.into_iter(), PhantomData))
    }

    fn par_split_terminator<P: Pattern>(&self, terminator: P) -> SplitTerminator<'_, P> {
        let s = self.as_parallel_string();
        let parts: Vec<&str> = s.split_terminator(|c| terminator.is_match(c)).collect();
        ParIter(Tagged(parts.into_iter(), PhantomData))
    }

    fn par_lines(&self) -> Lines<'_> {
        ParIter(self.as_parallel_string().lines())
    }

    fn par_split_whitespace(&self) -> SplitWhitespace<'_> {
        ParIter(self.as_parallel_string().split_whitespace())
    }

    fn par_split_ascii_whitespace(&self) -> SplitAsciiWhitespace<'_> {
        ParIter(self.as_parallel_string().split_ascii_whitespace())
    }

    fn par_matches<P: Pattern>(&self, pattern: P) -> Matches<'_, P> {
        let s = self.as_parallel_string();
        let parts: Vec<&str> = s.matches(|c| pattern.is_match(c)).collect();
        ParIter(Tagged(parts.into_iter(), PhantomData))
    }

    fn par_match_indices<P: Pattern>(&self, pattern: P) -> MatchIndices<'_, P> {
        let s = self.as_parallel_string();
        let parts: Vec<(usize, &str)> = s.match_indices(|c| pattern.is_match(c)).collect();
        ParIter(Tagged(parts.into_iter(), PhantomData))
    }
}

impl ParallelString for str {
    fn as_parallel_string(&self) -> &str {
        self
    }
}
