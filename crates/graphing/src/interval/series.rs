//! A truncated Taylor series.

use super::dec::DecInterval;
use std::iter::{self, Chain, Once};
use std::ops::{Index, IndexMut};
use std::{fmt, slice};

/// A truncated Taylor series with interval coefficients. The first, all that
/// an enclosure is, takes no memory of its own: a plot asks for thousands.
#[derive(Clone, PartialEq)]
pub struct Series {
    first: DecInterval,
    rest: Vec<DecInterval>,
}

impl Series {
    /// The first of `len` coefficients.
    pub(super) fn start(first: DecInterval, len: usize) -> Series {
        let rest = Vec::with_capacity(len - 1);
        Series { first, rest }
    }

    /// `first`, and `other` for the `n` after it.
    pub(super) fn filled(first: DecInterval, other: DecInterval, n: usize) -> Series {
        let rest = vec![other; n];
        Series { first, rest }
    }

    pub(super) fn push(&mut self, c: DecInterval) {
        self.rest.push(c);
    }

    pub(super) fn truncate(&mut self, len: usize) {
        self.rest.truncate(len - 1);
    }

    /// The number of coefficients, one more than the order.
    #[expect(clippy::len_without_is_empty, reason = "it has a first one")]
    pub fn len(&self) -> usize {
        1 + self.rest.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = &DecInterval> {
        self.into_iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut DecInterval> {
        iter::once(&mut self.first).chain(&mut self.rest)
    }
}

impl<'a> IntoIterator for &'a Series {
    type Item = &'a DecInterval;
    type IntoIter = Chain<Once<&'a DecInterval>, slice::Iter<'a, DecInterval>>;

    fn into_iter(self) -> Self::IntoIter {
        iter::once(&self.first).chain(&self.rest)
    }
}

impl Index<usize> for Series {
    type Output = DecInterval;

    fn index(&self, k: usize) -> &DecInterval {
        match k {
            0 => &self.first,
            _ => &self.rest[k - 1],
        }
    }
}

impl IndexMut<usize> for Series {
    fn index_mut(&mut self, k: usize) -> &mut DecInterval {
        match k {
            0 => &mut self.first,
            _ => &mut self.rest[k - 1],
        }
    }
}

impl fmt::Debug for Series {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}
