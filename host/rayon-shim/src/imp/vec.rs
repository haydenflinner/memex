//! `rayon::vec` type aliases.

use crate::imp::iter::ParIter;

pub type IntoIter<T> = ParIter<std::vec::IntoIter<T>>;
pub type Drain<'data, T> = ParIter<std::vec::Drain<'data, T>>;
