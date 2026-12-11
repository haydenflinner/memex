//! Sequential mirror of `rayon::slice`.

use std::cmp::Ordering;
use std::slice;

use crate::imp::iter::ParIter;

pub type Iter<'data, T> = ParIter<slice::Iter<'data, T>>;
pub type IterMut<'data, T> = ParIter<slice::IterMut<'data, T>>;
pub type Chunks<'data, T> = ParIter<slice::Chunks<'data, T>>;
pub type ChunksExact<'data, T> = ParIter<slice::ChunksExact<'data, T>>;
pub type RChunks<'data, T> = ParIter<slice::RChunks<'data, T>>;
pub type RChunksExact<'data, T> = ParIter<slice::RChunksExact<'data, T>>;
pub type Windows<'data, T> = ParIter<slice::Windows<'data, T>>;
pub type ChunksMut<'data, T> = ParIter<slice::ChunksMut<'data, T>>;
pub type ChunksExactMut<'data, T> = ParIter<slice::ChunksExactMut<'data, T>>;
pub type RChunksMut<'data, T> = ParIter<slice::RChunksMut<'data, T>>;
pub type RChunksExactMut<'data, T> = ParIter<slice::RChunksExactMut<'data, T>>;
pub type Splits<'data, T, P> = ParIter<slice::Split<'data, T, P>>;
pub type SplitsMut<'data, T, P> = ParIter<slice::SplitMut<'data, T, P>>;
pub type SplitInclusive<'data, T, P> = ParIter<slice::SplitInclusive<'data, T, P>>;
pub type SplitInclusiveMut<'data, T, P> = ParIter<slice::SplitInclusiveMut<'data, T, P>>;

pub trait ParallelSlice<T: Sync> {
    fn as_parallel_slice(&self) -> &[T];

    fn par_chunks(&self, chunk_size: usize) -> Chunks<'_, T> {
        ParIter(self.as_parallel_slice().chunks(chunk_size.max(1)))
    }

    fn par_chunks_exact(&self, chunk_size: usize) -> ChunksExact<'_, T> {
        ParIter(self.as_parallel_slice().chunks_exact(chunk_size.max(1)))
    }

    fn par_rchunks(&self, chunk_size: usize) -> RChunks<'_, T> {
        ParIter(self.as_parallel_slice().rchunks(chunk_size.max(1)))
    }

    fn par_rchunks_exact(&self, chunk_size: usize) -> RChunksExact<'_, T> {
        ParIter(self.as_parallel_slice().rchunks_exact(chunk_size.max(1)))
    }

    fn par_windows(&self, window_size: usize) -> Windows<'_, T> {
        ParIter(self.as_parallel_slice().windows(window_size.max(1)))
    }

    fn par_split<P>(&self, split_op: P) -> Splits<'_, T, P>
    where
        P: Fn(&T) -> bool + Sync + Send,
    {
        ParIter(self.as_parallel_slice().split(split_op))
    }

    fn par_split_inclusive<P>(&self, split_op: P) -> SplitInclusive<'_, T, P>
    where
        P: Fn(&T) -> bool + Sync + Send,
    {
        ParIter(self.as_parallel_slice().split_inclusive(split_op))
    }
}

impl<T: Sync> ParallelSlice<T> for [T] {
    fn as_parallel_slice(&self) -> &[T] {
        self
    }
}

pub trait ParallelSliceMut<T: Send> {
    fn as_parallel_slice_mut(&mut self) -> &mut [T];

    fn par_chunks_mut(&mut self, chunk_size: usize) -> ChunksMut<'_, T> {
        ParIter(self.as_parallel_slice_mut().chunks_mut(chunk_size.max(1)))
    }

    fn par_chunks_exact_mut(&mut self, chunk_size: usize) -> ChunksExactMut<'_, T> {
        ParIter(
            self.as_parallel_slice_mut()
                .chunks_exact_mut(chunk_size.max(1)),
        )
    }

    fn par_rchunks_mut(&mut self, chunk_size: usize) -> RChunksMut<'_, T> {
        ParIter(self.as_parallel_slice_mut().rchunks_mut(chunk_size.max(1)))
    }

    fn par_rchunks_exact_mut(&mut self, chunk_size: usize) -> RChunksExactMut<'_, T> {
        ParIter(
            self.as_parallel_slice_mut()
                .rchunks_exact_mut(chunk_size.max(1)),
        )
    }

    fn par_split_mut<P>(&mut self, split_op: P) -> SplitsMut<'_, T, P>
    where
        P: FnMut(&T) -> bool + Sync + Send,
    {
        ParIter(self.as_parallel_slice_mut().split_mut(split_op))
    }

    fn par_split_inclusive_mut<P>(&mut self, split_op: P) -> SplitInclusiveMut<'_, T, P>
    where
        P: FnMut(&T) -> bool + Sync + Send,
    {
        ParIter(self.as_parallel_slice_mut().split_inclusive_mut(split_op))
    }

    fn par_sort(&mut self)
    where
        T: Ord,
    {
        self.as_parallel_slice_mut().sort()
    }

    fn par_sort_unstable(&mut self)
    where
        T: Ord,
    {
        self.as_parallel_slice_mut().sort_unstable()
    }

    fn par_sort_by<F>(&mut self, compare: F)
    where
        F: Fn(&T, &T) -> Ordering + Sync,
    {
        self.as_parallel_slice_mut().sort_by(compare)
    }

    fn par_sort_by_cached_key<K, F>(&mut self, f: F)
    where
        K: Ord + Send,
        F: Fn(&T) -> K + Sync,
    {
        self.as_parallel_slice_mut().sort_by_cached_key(f)
    }

    fn par_sort_by_key<K, F>(&mut self, f: F)
    where
        K: Ord,
        F: Fn(&T) -> K + Sync,
    {
        self.as_parallel_slice_mut().sort_by_key(f)
    }

    fn par_sort_unstable_by<F>(&mut self, compare: F)
    where
        F: Fn(&T, &T) -> Ordering + Sync,
    {
        self.as_parallel_slice_mut().sort_unstable_by(compare)
    }

    fn par_sort_unstable_by_key<K, F>(&mut self, f: F)
    where
        K: Ord,
        F: Fn(&T) -> K + Sync,
    {
        self.as_parallel_slice_mut().sort_unstable_by_key(f)
    }
}

impl<T: Send> ParallelSliceMut<T> for [T] {
    fn as_parallel_slice_mut(&mut self) -> &mut [T] {
        self
    }
}
