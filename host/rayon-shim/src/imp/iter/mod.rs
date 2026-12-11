//! Sequential mirror of `rayon::iter`. One concrete iterator type
//! (`ParIter`, a newtype over any `Iterator`) implements the parallel
//! traits; every provided combinator materializes through `__vec` and
//! re-wraps, so foreign `ParallelIterator` impls (hashbrown, ndarray)
//! inherit them unchanged.

use std::collections::{
    btree_map, btree_set, hash_map, hash_set, linked_list, BTreeMap, BTreeSet, BinaryHeap, HashMap,
    HashSet, LinkedList, VecDeque,
};
use std::hash::{BuildHasher, Hash};
use std::iter;
use std::marker::PhantomData;
use std::ops::ControlFlow::{self, Break, Continue};
use std::ops::{Range, RangeBounds};

use crate::imp::iter::plumbing::{
    Consumer, Folder, Producer, ProducerCallback, Reducer, UnindexedConsumer,
};

pub mod plumbing;

mod private {
    use super::*;
    use std::convert::Infallible;

    /// Clone of `std::ops::Try`, at the same path rayon keeps it so
    /// `R: Try` bounds in `try_*` methods resolve identically.
    pub trait Try {
        type Output;
        type Residual;

        fn from_output(output: Self::Output) -> Self;
        fn from_residual(residual: Self::Residual) -> Self;
        fn branch(self) -> ControlFlow<Self::Residual, Self::Output>;
    }

    impl<B, C> Try for ControlFlow<B, C> {
        type Output = C;
        type Residual = ControlFlow<B, Infallible>;

        fn from_output(output: Self::Output) -> Self {
            Continue(output)
        }
        fn from_residual(residual: Self::Residual) -> Self {
            match residual {
                Break(b) => Break(b),
                #[allow(unreachable_patterns)]
                Continue(_) => unreachable!(),
            }
        }
        fn branch(self) -> ControlFlow<Self::Residual, Self::Output> {
            match self {
                Continue(c) => Continue(c),
                Break(b) => Break(Break(b)),
            }
        }
    }

    impl<T> Try for Option<T> {
        type Output = T;
        type Residual = Option<Infallible>;

        fn from_output(output: Self::Output) -> Self {
            Some(output)
        }
        fn from_residual(residual: Self::Residual) -> Self {
            match residual {
                None => None,
                #[allow(unreachable_patterns)]
                Some(_) => unreachable!(),
            }
        }
        fn branch(self) -> ControlFlow<Self::Residual, Self::Output> {
            match self {
                Some(c) => Continue(c),
                None => Break(None),
            }
        }
    }

    impl<T, E> Try for Result<T, E> {
        type Output = T;
        type Residual = Result<Infallible, E>;

        fn from_output(output: Self::Output) -> Self {
            Ok(output)
        }
        fn from_residual(residual: Self::Residual) -> Self {
            match residual {
                Err(e) => Err(e),
                #[allow(unreachable_patterns)]
                Ok(_) => unreachable!(),
            }
        }
        fn branch(self) -> ControlFlow<Self::Residual, Self::Output> {
            match self {
                Ok(c) => Continue(c),
                Err(e) => Break(Err(e)),
            }
        }
    }
}

use private::Try;

// -- The one concrete iterator ---------------------------------------------

#[derive(Clone)]
pub struct ParIter<I>(pub(crate) I);

/// Delegating iterator that carries `X` in its type only, lets the
/// combinator aliases keep rayon's parameter lists (`Fold<P, T, ID,
/// F>`) even where the materialized shape doesn't name them.
#[doc(hidden)]
pub struct Tagged<J, X>(pub(crate) J, pub(crate) PhantomData<fn() -> X>);

impl<J: Clone, X> Clone for Tagged<J, X> {
    fn clone(&self) -> Self {
        Tagged(self.0.clone(), PhantomData)
    }
}

impl<J: Iterator, X> Iterator for Tagged<J, X> {
    type Item = J::Item;

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}

/// Extracts the wrapped `Iterator` type. Used by the combinator type
/// aliases (`rayon::iter::Map<P, F>` and friends) so consumer-written
/// signatures keep resolving.
#[doc(hidden)]
pub trait StdIter {
    type Std: Iterator;
}

impl<I: Iterator> StdIter for ParIter<I> {
    type Std = I;
}

/// `Vec<Item>`-backed producer for `with_producer`/`drive` calls: a
/// `with_producer` callback takes any `P: Producer`, so a vec works
/// wherever the real rayon would hand out a split-capable cursor.
struct VecProducer<T> {
    vec: Vec<T>,
}

impl<T: Send> Producer for VecProducer<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;

    fn into_iter(self) -> Self::IntoIter {
        self.vec.into_iter()
    }

    fn split_at(mut self, index: usize) -> (Self, Self) {
        let right = self.vec.split_off(index.min(self.vec.len()));
        (self, VecProducer { vec: right })
    }

    fn fold_with<F>(self, mut folder: F) -> F
    where
        F: Folder<Self::Item>,
    {
        for item in self.vec {
            folder = folder.consume(item);
            if folder.full() {
                break;
            }
        }
        folder
    }
}

// `ParallelIterator::__vec` runs `drive_unindexed` through this consumer.
struct VecCollector<T>(PhantomData<T>);

struct VecFolder<T> {
    vec: Vec<T>,
}

struct VecReducer<T>(PhantomData<T>);

impl<T> Reducer<Vec<T>> for VecReducer<T> {
    fn reduce(self, mut left: Vec<T>, right: Vec<T>) -> Vec<T> {
        left.extend(right);
        left
    }
}

impl<T: Send> Folder<T> for VecFolder<T> {
    type Result = Vec<T>;

    fn consume(mut self, item: T) -> Self {
        self.vec.push(item);
        self
    }

    fn consume_iter<I>(mut self, iter: I) -> Self
    where
        I: IntoIterator<Item = T>,
    {
        self.vec.extend(iter);
        self
    }

    fn complete(self) -> Self::Result {
        self.vec
    }

    fn full(&self) -> bool {
        false
    }
}

impl<T: Send> Consumer<T> for VecCollector<T> {
    type Folder = VecFolder<T>;
    type Reducer = VecReducer<T>;
    type Result = Vec<T>;

    fn split_at(self, _index: usize) -> (Self, Self, Self::Reducer) {
        (
            VecCollector(PhantomData),
            VecCollector(PhantomData),
            VecReducer(PhantomData),
        )
    }

    fn into_folder(self) -> Self::Folder {
        VecFolder { vec: Vec::new() }
    }

    fn full(&self) -> bool {
        false
    }
}

impl<T: Send> UnindexedConsumer<T> for VecCollector<T> {
    fn split_off_left(&self) -> Self {
        VecCollector(PhantomData)
    }

    fn to_reducer(&self) -> Self::Reducer {
        VecReducer(PhantomData)
    }
}

// -- Combinator type aliases -------------------------------------------------
// Rayon names these in consumer signatures (`rayon::iter::Zip<..>` etc).
// Aliases must expand to exactly what the provided method bodies return:
// the materialized `ParIter<..>` shapes below. Combinators whose output
// `Item` can't be named through `P`/`F` alone return `impl` instead and
// have no alias.

pub type Map<P, F> = ParIter<iter::Map<std::vec::IntoIter<<P as ParallelIterator>::Item>, F>>;
pub type Inspect<P, F> =
    ParIter<iter::Inspect<std::vec::IntoIter<<P as ParallelIterator>::Item>, F>>;
pub type Update<P, F> = ParIter<Tagged<std::vec::IntoIter<<P as ParallelIterator>::Item>, (P, F)>>;
pub type Filter<P, F> = ParIter<iter::Filter<std::vec::IntoIter<<P as ParallelIterator>::Item>, F>>;
pub type FilterMap<P, F> =
    ParIter<iter::FilterMap<std::vec::IntoIter<<P as ParallelIterator>::Item>, F>>;
pub type Cloned<P> = ParIter<iter::Cloned<std::vec::IntoIter<<P as ParallelIterator>::Item>>>;
pub type Copied<P> = ParIter<iter::Copied<std::vec::IntoIter<<P as ParallelIterator>::Item>>>;
pub type Chain<A, B> = ParIter<
    iter::Chain<
        std::vec::IntoIter<<A as ParallelIterator>::Item>,
        std::vec::IntoIter<<B as ParallelIterator>::Item>,
    >,
>;
pub type Enumerate<P> = ParIter<iter::Enumerate<std::vec::IntoIter<<P as ParallelIterator>::Item>>>;
pub type Rev<P> = ParIter<iter::Rev<std::vec::IntoIter<<P as ParallelIterator>::Item>>>;
pub type Skip<P> = ParIter<iter::Skip<std::vec::IntoIter<<P as ParallelIterator>::Item>>>;
pub type Take<P> = ParIter<iter::Take<std::vec::IntoIter<<P as ParallelIterator>::Item>>>;
pub type StepBy<P> = ParIter<iter::StepBy<std::vec::IntoIter<<P as ParallelIterator>::Item>>>;
pub type TakeAny<P> = ParIter<iter::Take<std::vec::IntoIter<<P as ParallelIterator>::Item>>>;
pub type SkipAny<P> = ParIter<iter::Skip<std::vec::IntoIter<<P as ParallelIterator>::Item>>>;
pub type TakeAnyWhile<P, F> =
    ParIter<iter::TakeWhile<std::vec::IntoIter<<P as ParallelIterator>::Item>, F>>;
pub type SkipAnyWhile<P, F> =
    ParIter<iter::SkipWhile<std::vec::IntoIter<<P as ParallelIterator>::Item>, F>>;
pub type Zip<A, B> = ParIter<
    iter::Zip<
        std::vec::IntoIter<<A as ParallelIterator>::Item>,
        std::vec::IntoIter<<B as ParallelIterator>::Item>,
    >,
>;
pub type Fold<P, T, ID, F> = ParIter<Tagged<iter::Once<T>, (P, ID, F)>>;
pub type FoldWith<P, T, F> = ParIter<Tagged<iter::Once<T>, (P, F)>>;
pub type TryFold<P, R, ID, F> = ParIter<Tagged<iter::Once<R>, (P, ID, F)>>;
pub type TryFoldWith<P, R, F> = ParIter<Tagged<iter::Once<R>, (P, F)>>;
pub type Split<P, F> = ParIter<
    Tagged<std::vec::IntoIter<ParIter<std::vec::IntoIter<<P as ParallelIterator>::Item>>>, (P, F)>,
>;
pub type Positions<P, F> = ParIter<Tagged<std::vec::IntoIter<usize>, (P, F)>>;
pub type Chunks<P> = ParIter<std::vec::IntoIter<Vec<<P as ParallelIterator>::Item>>>;
pub type FoldChunks<P, T, ID, F> = ParIter<Tagged<std::vec::IntoIter<T>, (P, ID, F)>>;
pub type FoldChunksWith<P, T, F> = ParIter<Tagged<std::vec::IntoIter<T>, (P, F)>>;
pub type Intersperse<P> = ParIter<std::vec::IntoIter<<P as ParallelIterator>::Item>>;
pub type Interleave<A, B> = ParIter<Tagged<std::vec::IntoIter<<A as ParallelIterator>::Item>, B>>;
pub type InterleaveShortest<A, B> =
    ParIter<Tagged<std::vec::IntoIter<<A as ParallelIterator>::Item>, B>>;
pub type ZipEq<A, B> = Zip<A, B>;
pub type MinLen<P> = P;
pub type MaxLen<P> = P;
pub type PanicFuse<P> = P;
pub type UniformBlocks<P> = P;
pub type ExponentialBlocks<P> = P;
pub type IterBridge<I> = ParIter<I>;
pub type Empty<T> = ParIter<iter::Empty<T>>;
pub type Once<T> = ParIter<iter::Once<T>>;
pub type RepeatN<T> = ParIter<iter::RepeatN<T>>;

pub fn empty<T: Send>() -> Empty<T> {
    ParIter(iter::empty())
}

pub fn once<T: Send>(item: T) -> Once<T> {
    ParIter(iter::once(item))
}

pub fn repeatn<T: Clone + Send>(item: T, n: usize) -> RepeatN<T> {
    ParIter(iter::repeat_n(item, n))
}

// -- ParallelIterator --------------------------------------------------------

pub trait ParallelIterator: Sized + Send {
    type Item: Send;

    fn drive_unindexed<C>(self, consumer: C) -> C::Result
    where
        C: UnindexedConsumer<Self::Item>;

    fn opt_len(&self) -> Option<usize> {
        None
    }

    /// Sequential fallback: drains `self` into a `Vec` through the
    /// unindexed-consumer path, which every `ParallelIterator`
    /// implementor already provides. All combinator defaults below
    /// materialize through it.
    #[doc(hidden)]
    fn __vec(self) -> Vec<Self::Item> {
        self.drive_unindexed(VecCollector(PhantomData))
    }

    // -- consumers

    fn for_each<OP>(self, op: OP)
    where
        OP: Fn(Self::Item) + Sync + Send,
    {
        self.__vec().into_iter().for_each(op)
    }

    fn for_each_with<OP, T>(self, init: T, op: OP)
    where
        OP: Fn(&mut T, Self::Item) + Sync + Send,
        T: Send + Clone,
    {
        let mut state = init;
        self.__vec().into_iter().for_each(|x| op(&mut state, x))
    }

    fn for_each_init<OP, INIT, T>(self, init: INIT, op: OP)
    where
        OP: Fn(&mut T, Self::Item) + Sync + Send,
        INIT: Fn() -> T + Sync + Send,
        T: Send,
    {
        let mut state = init();
        self.__vec().into_iter().for_each(|x| op(&mut state, x))
    }

    fn try_for_each<OP, R>(self, op: OP) -> R
    where
        OP: Fn(Self::Item) -> R + Sync + Send,
        R: Try<Output = ()> + Send,
    {
        let mut out = None;
        for item in self.__vec() {
            if let Break(res) = op(item).branch() {
                out = Some(R::from_residual(res));
                break;
            }
        }
        out.unwrap_or_else(|| R::from_output(()))
    }

    fn try_for_each_with<OP, T, R>(self, init: T, op: OP) -> R
    where
        OP: Fn(&mut T, Self::Item) -> R + Sync + Send,
        T: Send + Clone,
        R: Try<Output = ()> + Send,
    {
        let mut state = init;
        let mut out = None;
        for item in self.__vec() {
            if let Break(res) = op(&mut state, item).branch() {
                out = Some(R::from_residual(res));
                break;
            }
        }
        out.unwrap_or_else(|| R::from_output(()))
    }

    fn try_for_each_init<OP, INIT, T, R>(self, init: INIT, op: OP) -> R
    where
        OP: Fn(&mut T, Self::Item) -> R + Sync + Send,
        INIT: Fn() -> T + Sync + Send,
        T: Send,
        R: Try<Output = ()> + Send,
    {
        let mut state = init();
        let mut out = None;
        for item in self.__vec() {
            if let Break(res) = op(&mut state, item).branch() {
                out = Some(R::from_residual(res));
                break;
            }
        }
        out.unwrap_or_else(|| R::from_output(()))
    }

    fn count(self) -> usize {
        self.__vec().len()
    }

    fn sum<S>(self) -> S
    where
        S: std::iter::Sum<Self::Item> + Send,
    {
        self.__vec().into_iter().sum()
    }

    fn product<P>(self) -> P
    where
        P: std::iter::Product<Self::Item> + Send,
    {
        self.__vec().into_iter().product()
    }

    fn min(self) -> Option<Self::Item>
    where
        Self::Item: Ord,
    {
        self.__vec().into_iter().min()
    }

    fn max(self) -> Option<Self::Item>
    where
        Self::Item: Ord,
    {
        self.__vec().into_iter().max()
    }

    fn min_by<F>(self, compare: F) -> Option<Self::Item>
    where
        F: Fn(&Self::Item, &Self::Item) -> std::cmp::Ordering + Sync + Send,
    {
        self.__vec().into_iter().min_by(compare)
    }

    fn max_by<F>(self, compare: F) -> Option<Self::Item>
    where
        F: Fn(&Self::Item, &Self::Item) -> std::cmp::Ordering + Sync + Send,
    {
        self.__vec().into_iter().max_by(compare)
    }

    fn min_by_key<K, F>(self, key: F) -> Option<Self::Item>
    where
        F: Fn(&Self::Item) -> K + Sync + Send,
        K: Ord + Send,
    {
        self.__vec().into_iter().min_by_key(key)
    }

    fn max_by_key<K, F>(self, key: F) -> Option<Self::Item>
    where
        F: Fn(&Self::Item) -> K + Sync + Send,
        K: Ord + Send,
    {
        self.__vec().into_iter().max_by_key(key)
    }

    fn cmp<I>(self, other: I) -> std::cmp::Ordering
    where
        I: IntoParallelIterator<Item = Self::Item>,
        Self::Item: Ord,
    {
        self.__vec().cmp(&other.into_par_iter().__vec())
    }

    fn partial_cmp<I>(self, other: I) -> Option<std::cmp::Ordering>
    where
        I: IntoParallelIterator<Item = Self::Item>,
        Self::Item: PartialOrd,
    {
        self.__vec().partial_cmp(&other.into_par_iter().__vec())
    }

    fn eq<I>(self, other: I) -> bool
    where
        I: IntoParallelIterator<Item = Self::Item>,
        Self::Item: PartialEq,
    {
        self.__vec().eq(&other.into_par_iter().__vec())
    }

    fn ne<I>(self, other: I) -> bool
    where
        I: IntoParallelIterator<Item = Self::Item>,
        Self::Item: PartialEq,
    {
        self.__vec().ne(&other.into_par_iter().__vec())
    }

    fn lt<I>(self, other: I) -> bool
    where
        I: IntoParallelIterator<Item = Self::Item>,
        Self::Item: PartialOrd,
    {
        self.__vec().lt(&other.into_par_iter().__vec())
    }

    fn le<I>(self, other: I) -> bool
    where
        I: IntoParallelIterator<Item = Self::Item>,
        Self::Item: PartialOrd,
    {
        self.__vec().le(&other.into_par_iter().__vec())
    }

    fn gt<I>(self, other: I) -> bool
    where
        I: IntoParallelIterator<Item = Self::Item>,
        Self::Item: PartialOrd,
    {
        self.__vec().gt(&other.into_par_iter().__vec())
    }

    fn ge<I>(self, other: I) -> bool
    where
        I: IntoParallelIterator<Item = Self::Item>,
        Self::Item: PartialOrd,
    {
        self.__vec().ge(&other.into_par_iter().__vec())
    }

    fn fold<T, ID, F>(self, identity: ID, fold_op: F) -> Fold<Self, T, ID, F>
    where
        F: Fn(T, Self::Item) -> T + Sync + Send,
        ID: Fn() -> T + Sync + Send,
        T: Send,
    {
        ParIter(Tagged(
            iter::once(self.__vec().into_iter().fold(identity(), fold_op)),
            PhantomData,
        ))
    }

    fn fold_with<T, F>(self, base: T, fold_op: F) -> FoldWith<Self, T, F>
    where
        F: Fn(T, Self::Item) -> T + Sync + Send,
        T: Send,
    {
        ParIter(Tagged(
            iter::once(self.__vec().into_iter().fold(base, fold_op)),
            PhantomData,
        ))
    }

    fn try_fold<T, R, ID, F>(self, identity: ID, fold_op: F) -> TryFold<Self, R, ID, F>
    where
        F: Fn(T, Self::Item) -> R + Sync + Send,
        ID: Fn() -> T + Sync + Send,
        R: Try<Output = T> + Send,
    {
        let mut acc = identity();
        let r = 'fold: {
            for item in self.__vec() {
                match fold_op(acc, item).branch() {
                    Continue(t) => acc = t,
                    Break(res) => break 'fold R::from_residual(res),
                }
            }
            R::from_output(acc)
        };
        ParIter(Tagged(iter::once(r), PhantomData))
    }

    fn try_fold_with<F, T, R>(self, init: T, fold_op: F) -> TryFoldWith<Self, R, F>
    where
        F: Fn(T, Self::Item) -> R + Sync + Send,
        R: Try<Output = T> + Send,
        T: Clone + Send,
    {
        let mut acc = init;
        let r = 'fold: {
            for item in self.__vec() {
                match fold_op(acc, item).branch() {
                    Continue(t) => acc = t,
                    Break(res) => break 'fold R::from_residual(res),
                }
            }
            R::from_output(acc)
        };
        ParIter(Tagged(iter::once(r), PhantomData))
    }

    fn reduce<ID, OP>(self, identity: ID, op: OP) -> Self::Item
    where
        OP: Fn(Self::Item, Self::Item) -> Self::Item + Sync + Send,
        ID: Fn() -> Self::Item + Sync + Send,
    {
        self.__vec().into_iter().fold(identity(), op)
    }

    fn reduce_with<OP>(self, op: OP) -> Option<Self::Item>
    where
        OP: Fn(Self::Item, Self::Item) -> Self::Item + Sync + Send,
    {
        self.__vec().into_iter().reduce(op)
    }

    fn try_reduce<T, OP, ID>(self, identity: ID, op: OP) -> Self::Item
    where
        OP: Fn(T, T) -> Self::Item + Sync + Send,
        ID: Fn() -> T + Sync + Send,
        Self::Item: Try<Output = T>,
    {
        let mut acc = identity();
        for item in self.__vec() {
            let t = match item.branch() {
                Continue(t) => t,
                Break(res) => return <Self::Item as Try>::from_residual(res),
            };
            match op(acc, t).branch() {
                Continue(t2) => acc = t2,
                Break(res) => return <Self::Item as Try>::from_residual(res),
            }
        }
        <Self::Item as Try>::from_output(acc)
    }

    fn try_reduce_with<T, OP>(self, op: OP) -> Option<Self::Item>
    where
        OP: Fn(T, T) -> Self::Item + Sync + Send,
        Self::Item: Try<Output = T>,
    {
        let mut it = self.__vec().into_iter();
        it.next().map(|first| {
            it.fold(first, |acc: Self::Item, item: Self::Item| {
                match (acc.branch(), item.branch()) {
                    (Continue(a), Continue(b)) => op(a, b),
                    (Break(res), _) => <Self::Item as Try>::from_residual(res),
                    (_, Break(res)) => <Self::Item as Try>::from_residual(res),
                }
            })
        })
    }

    // -- producers

    fn map<F, R>(self, map_op: F) -> Map<Self, F>
    where
        F: Fn(Self::Item) -> R + Sync + Send,
        R: Send,
    {
        ParIter(self.__vec().into_iter().map(map_op))
    }

    fn map_with<F, T, R>(self, init: T, map_op: F) -> impl ParallelIterator<Item = R>
    where
        F: Fn(&mut T, Self::Item) -> R + Sync + Send,
        T: Clone + Send,
        R: Send,
    {
        let mut state = init;
        ParIter(self.__vec().into_iter().map(move |x| map_op(&mut state, x)))
    }

    fn map_init<F, INIT, T, R>(self, init: INIT, map_op: F) -> impl ParallelIterator<Item = R>
    where
        F: Fn(&mut T, Self::Item) -> R + Sync + Send,
        INIT: Fn() -> T + Sync + Send,
        R: Send,
    {
        // Real rayon asks no `T: Send` here: each worker builds its own
        // state, so the state never crosses threads (fidget-raster's
        // per-tile renderer state is not `Send`). A lazy map would carry
        // `T` inside the `Send` iterator, so map now and hand on the `R`s.
        let mut state = init();
        let out: Vec<R> = self.__vec().into_iter().map(|x| map_op(&mut state, x)).collect();
        ParIter(out.into_iter())
    }

    fn inspect<F>(self, inspect_op: F) -> Inspect<Self, F>
    where
        F: Fn(&Self::Item) + Sync + Send,
    {
        ParIter(self.__vec().into_iter().inspect(inspect_op))
    }

    fn update<F>(self, update_op: F) -> Update<Self, F>
    where
        F: Fn(&mut Self::Item) + Sync + Send,
    {
        let mut v = self.__vec();
        v.iter_mut().for_each(|x| update_op(x));
        ParIter(Tagged(v.into_iter(), PhantomData))
    }

    fn cloned<'a, T>(self) -> Cloned<Self>
    where
        T: 'a + Clone + Send,
        Self: ParallelIterator<Item = &'a T>,
    {
        ParIter(self.__vec().into_iter().cloned())
    }

    fn copied<'a, T>(self) -> Copied<Self>
    where
        T: 'a + Copy + Send,
        Self: ParallelIterator<Item = &'a T>,
    {
        ParIter(self.__vec().into_iter().copied())
    }

    fn filter<F>(self, filter_op: F) -> Filter<Self, F>
    where
        F: Fn(&Self::Item) -> bool + Sync + Send,
    {
        ParIter(self.__vec().into_iter().filter(filter_op))
    }

    fn filter_map<F, R>(self, filter_op: F) -> FilterMap<Self, F>
    where
        F: Fn(Self::Item) -> Option<R> + Sync + Send,
        R: Send,
    {
        ParIter(self.__vec().into_iter().filter_map(filter_op))
    }

    fn flat_map<F, SI>(self, flat_map_op: F) -> impl ParallelIterator<Item = SI::Item>
    where
        F: Fn(Self::Item) -> SI + Sync + Send,
        SI: IntoParallelIterator,
    {
        ParIter(
            self.__vec()
                .into_iter()
                .flat_map(move |x| flat_map_op(x).into_par_iter().__vec()),
        )
    }

    fn flat_map_iter<F, SI>(self, flat_map_op: F) -> impl ParallelIterator<Item = SI::Item>
    where
        F: Fn(Self::Item) -> SI + Sync + Send,
        SI: IntoIterator,
        SI::Item: Send,
    {
        let v: Vec<SI::Item> = self.__vec().into_iter().flat_map(flat_map_op).collect();
        ParIter(v.into_iter())
    }

    fn flatten(self) -> impl ParallelIterator<Item = <Self::Item as IntoParallelIterator>::Item>
    where
        Self::Item: IntoParallelIterator,
    {
        ParIter(
            self.__vec()
                .into_iter()
                .flat_map(|x| x.into_par_iter().__vec()),
        )
    }

    fn flatten_iter(self) -> impl ParallelIterator<Item = <Self::Item as IntoIterator>::Item>
    where
        Self::Item: IntoIterator,
        <Self::Item as IntoIterator>::Item: Send,
    {
        let v: Vec<<Self::Item as IntoIterator>::Item> =
            self.__vec().into_iter().flatten().collect();
        ParIter(v.into_iter())
    }

    fn chain<C>(self, chain: C) -> Chain<Self, C::Iter>
    where
        C: IntoParallelIterator<Item = Self::Item>,
    {
        ParIter(
            self.__vec()
                .into_iter()
                .chain(chain.into_par_iter().__vec()),
        )
    }

    fn all<P>(self, predicate: P) -> bool
    where
        P: Fn(Self::Item) -> bool + Sync + Send,
    {
        self.__vec().into_iter().all(predicate)
    }

    fn any<P>(self, predicate: P) -> bool
    where
        P: Fn(Self::Item) -> bool + Sync + Send,
    {
        self.__vec().into_iter().any(predicate)
    }

    fn find_any<P>(self, predicate: P) -> Option<Self::Item>
    where
        P: Fn(&Self::Item) -> bool + Sync + Send,
    {
        self.__vec().into_iter().find(|x| predicate(x))
    }

    fn find_first<P>(self, predicate: P) -> Option<Self::Item>
    where
        P: Fn(&Self::Item) -> bool + Sync + Send,
    {
        self.find_any(predicate)
    }

    fn find_last<P>(self, predicate: P) -> Option<Self::Item>
    where
        P: Fn(&Self::Item) -> bool + Sync + Send,
    {
        self.__vec().into_iter().rev().find(|x| predicate(x))
    }

    fn find_map_any<P, R>(self, predicate: P) -> Option<R>
    where
        P: Fn(Self::Item) -> Option<R> + Sync + Send,
        R: Send,
    {
        self.__vec().into_iter().find_map(predicate)
    }

    fn find_map_first<P, R>(self, predicate: P) -> Option<R>
    where
        P: Fn(Self::Item) -> Option<R> + Sync + Send,
        R: Send,
    {
        self.__vec().into_iter().find_map(predicate)
    }

    fn find_map_last<P, R>(self, predicate: P) -> Option<R>
    where
        P: Fn(Self::Item) -> Option<R> + Sync + Send,
        R: Send,
    {
        self.__vec().into_iter().rev().find_map(predicate)
    }

    fn find<P>(self, predicate: P) -> Option<Self::Item>
    where
        P: Fn(&Self::Item) -> bool + Sync + Send,
    {
        self.find_any(predicate)
    }

    fn position_any<P>(self, predicate: P) -> Option<usize>
    where
        P: Fn(Self::Item) -> bool + Sync + Send,
    {
        self.__vec().into_iter().position(predicate)
    }

    fn positions<P>(self, predicate: P) -> Positions<Self, P>
    where
        P: Fn(Self::Item) -> bool + Sync + Send,
    {
        let mut out = Vec::new();
        for (i, x) in self.__vec().into_iter().enumerate() {
            if predicate(x) {
                out.push(i);
            }
        }
        ParIter(Tagged(out.into_iter(), PhantomData))
    }

    fn collect<C>(self) -> C
    where
        C: FromParallelIterator<Self::Item>,
    {
        C::from_par_iter(self.__vec())
    }

    fn collect_vec_list(self) -> LinkedList<Vec<Self::Item>> {
        let mut list = LinkedList::new();
        list.push_back(self.__vec());
        list
    }

    fn unzip<A, B, FromA, FromB>(self) -> (FromA, FromB)
    where
        Self: ParallelIterator<Item = (A, B)>,
        A: Send,
        B: Send,
        FromA: Default + ParallelExtend<A>,
        FromB: Default + ParallelExtend<B>,
    {
        let (a, b): (Vec<A>, Vec<B>) = self.__vec().into_iter().unzip();
        let mut from_a = FromA::default();
        from_a.par_extend(a);
        let mut from_b = FromB::default();
        from_b.par_extend(b);
        (from_a, from_b)
    }

    fn partition<A, B, P>(self, predicate: P) -> (A, B)
    where
        P: Fn(&Self::Item) -> bool + Sync + Send,
        A: Default + ParallelExtend<Self::Item>,
        B: Default + ParallelExtend<Self::Item>,
    {
        let (a, b): (Vec<Self::Item>, Vec<Self::Item>) =
            self.__vec().into_iter().partition(|x| predicate(&x));
        let mut out_a = A::default();
        out_a.par_extend(a);
        let mut out_b = B::default();
        out_b.par_extend(b);
        (out_a, out_b)
    }

    fn partition_map<A, B, P, L, R>(self, predicate: P) -> (A, B)
    where
        P: Fn(Self::Item) -> either::Either<L, R> + Sync + Send,
        A: Default + ParallelExtend<L>,
        B: Default + ParallelExtend<R>,
        L: Send,
        R: Send,
    {
        let (left, right): (Vec<L>, Vec<R>) =
            self.__vec()
                .into_iter()
                .fold((Vec::new(), Vec::new()), |(mut l, mut r), x| {
                    match predicate(x) {
                        either::Either::Left(v) => l.push(v),
                        either::Either::Right(v) => r.push(v),
                    }
                    (l, r)
                });
        let (mut a, mut b) = (A::default(), B::default());
        a.par_extend(left);
        b.par_extend(right);
        (a, b)
    }

    fn split<F>(self, splitter: F) -> Split<Self, F>
    where
        F: Fn(&Self::Item) -> bool + Sync + Send,
    {
        let mut out: Vec<ParIter<std::vec::IntoIter<Self::Item>>> = Vec::new();
        let mut cur: Vec<Self::Item> = Vec::new();
        for x in self.__vec() {
            if splitter(&x) {
                out.push(ParIter(std::mem::take(&mut cur).into_iter()));
            } else {
                cur.push(x);
            }
        }
        out.push(ParIter(cur.into_iter()));
        ParIter(Tagged(out.into_iter(), PhantomData))
    }

    fn intersperse(self, element: Self::Item) -> Intersperse<Self>
    where
        Self::Item: Clone,
    {
        let v = self.__vec();
        let mut out = Vec::with_capacity(v.len().saturating_mul(2));
        for (i, x) in v.into_iter().enumerate() {
            if i > 0 {
                out.push(element.clone());
            }
            out.push(x);
        }
        ParIter(out.into_iter())
    }

    fn interleave<I>(self, other: I) -> Interleave<Self, I::Iter>
    where
        I: IntoParallelIterator<Item = Self::Item>,
    {
        let mut a = self.__vec().into_iter();
        let mut b = other.into_par_iter().__vec().into_iter();
        let mut out = Vec::new();
        loop {
            match (a.next(), b.next()) {
                (None, None) => break,
                (Some(x), y) => {
                    out.push(x);
                    if let Some(y) = y {
                        out.push(y);
                    }
                }
                (None, Some(y)) => {
                    out.push(y);
                    out.extend(b);
                    break;
                }
            }
        }
        ParIter(Tagged(out.into_iter(), PhantomData))
    }

    fn interleave_shortest<I>(self, other: I) -> InterleaveShortest<Self, I::Iter>
    where
        I: IntoParallelIterator<Item = Self::Item>,
        I::Iter: IndexedParallelIterator,
    {
        let a = self.__vec();
        let b = other.into_par_iter().__vec();
        let n = a.len().min(b.len());
        let mut out = Vec::with_capacity(2 * n);
        let mut ai = a.into_iter();
        let mut bi = b.into_iter();
        for _ in 0..n {
            if let Some(x) = ai.next() {
                out.push(x);
            }
            if let Some(y) = bi.next() {
                out.push(y);
            }
        }
        ParIter(Tagged(out.into_iter(), PhantomData))
    }

    fn take_any(self, n: usize) -> TakeAny<Self> {
        ParIter(self.__vec().into_iter().take(n))
    }

    fn skip_any(self, n: usize) -> SkipAny<Self> {
        ParIter(self.__vec().into_iter().skip(n))
    }

    fn take_any_while<P>(self, predicate: P) -> TakeAnyWhile<Self, P>
    where
        P: Fn(&Self::Item) -> bool + Sync + Send,
    {
        ParIter(self.__vec().into_iter().take_while(predicate))
    }

    fn skip_any_while<P>(self, predicate: P) -> SkipAnyWhile<Self, P>
    where
        P: Fn(&Self::Item) -> bool + Sync + Send,
    {
        ParIter(self.__vec().into_iter().skip_while(predicate))
    }

    fn while_some<T>(self) -> impl ParallelIterator<Item = T>
    where
        T: Send,
        Self::Item: Into<Option<T>>,
    {
        let v: Vec<T> = self.__vec().into_iter().map_while(|x| x.into()).collect();
        ParIter(v.into_iter())
    }

    fn panic_fuse(self) -> PanicFuse<Self> {
        self
    }

    fn exponential_blocks(self) -> ExponentialBlocks<Self> {
        self
    }

    fn by_exponential_blocks(self) -> ExponentialBlocks<Self> {
        self
    }

    fn uniform_blocks(self) -> UniformBlocks<Self> {
        self
    }

    fn by_uniform_blocks(self, _block_size: usize) -> UniformBlocks<Self> {
        self
    }
}

// -- IndexedParallelIterator --------------------------------------------------

pub trait IndexedParallelIterator: ParallelIterator {
    fn drive<C>(self, consumer: C) -> C::Result
    where
        C: Consumer<Self::Item>;

    fn with_producer<CB>(self, callback: CB) -> CB::Output
    where
        CB: ProducerCallback<Self::Item>;

    fn len(&self) -> usize;

    fn opt_len(&self) -> Option<usize> {
        Some(self.len())
    }

    fn enumerate(self) -> Enumerate<Self> {
        ParIter(self.__vec().into_iter().enumerate())
    }

    fn zip<Z>(self, zip_op: Z) -> Zip<Self, Z::Iter>
    where
        Z: IntoParallelIterator,
        Z::Iter: IndexedParallelIterator,
    {
        ParIter(self.__vec().into_iter().zip(zip_op.into_par_iter().__vec()))
    }

    fn rev(self) -> Rev<Self> {
        ParIter(self.__vec().into_iter().rev())
    }

    fn take(self, n: usize) -> Take<Self> {
        ParIter(self.__vec().into_iter().take(n))
    }

    fn skip(self, n: usize) -> Skip<Self> {
        ParIter(self.__vec().into_iter().skip(n))
    }

    fn step_by(self, step: usize) -> StepBy<Self> {
        ParIter(self.__vec().into_iter().step_by(step))
    }

    fn chunks(self, chunk_size: usize) -> Chunks<Self> {
        let mut v = self.__vec();
        let mut out = Vec::new();
        while !v.is_empty() {
            let n = chunk_size.max(1).min(v.len());
            out.push(v.drain(..n).collect::<Vec<Self::Item>>());
        }
        ParIter(out.into_iter())
    }

    fn fold_chunks<T, ID, F>(
        self,
        chunk_size: usize,
        identity: ID,
        fold_op: F,
    ) -> FoldChunks<Self, T, ID, F>
    where
        T: Send,
        ID: Fn() -> T + Sync + Send,
        F: Fn(T, Self::Item) -> T + Sync + Send,
    {
        let mut v = self.__vec();
        let mut out = Vec::new();
        while !v.is_empty() {
            let n = chunk_size.max(1).min(v.len());
            out.push(v.drain(..n).fold(identity(), &fold_op));
        }
        ParIter(Tagged(out.into_iter(), PhantomData))
    }

    fn fold_chunks_with<T, F>(
        self,
        chunk_size: usize,
        base: T,
        fold_op: F,
    ) -> FoldChunksWith<Self, T, F>
    where
        T: Send + Clone,
        F: Fn(T, Self::Item) -> T + Sync + Send,
    {
        let mut v = self.__vec();
        let mut out = Vec::new();
        while !v.is_empty() {
            let n = chunk_size.max(1).min(v.len());
            out.push(v.drain(..n).fold(base.clone(), &fold_op));
        }
        ParIter(Tagged(out.into_iter(), PhantomData))
    }

    fn with_max_len(self, _upper_bound: usize) -> MinLen<Self> {
        self
    }

    fn with_min_len(self, _lower_bound: usize) -> MaxLen<Self> {
        self
    }

    fn collect_into_vec(self, target: &mut Vec<Self::Item>) {
        let v = self.__vec();
        target.reserve(v.len());
        target.extend(v);
    }

    fn unzip_into_vecs<A, B>(self, left: &mut Vec<A>, right: &mut Vec<B>)
    where
        A: Send,
        B: Send,
        Self: IndexedParallelIterator<Item = (A, B)>,
    {
        let (l, r): (Vec<A>, Vec<B>) = self.__vec().into_iter().unzip();
        left.extend(l);
        right.extend(r);
    }

    fn zip_eq<Z>(self, zip_op: Z) -> ZipEq<Self, Z::Iter>
    where
        Z: IntoParallelIterator,
        Z::Iter: IndexedParallelIterator,
    {
        let a = self.__vec();
        let b = zip_op.into_par_iter().__vec();
        assert_eq!(a.len(), b.len(), "zip_eq: lengths differ");
        ParIter(a.into_iter().zip(b))
    }

    fn position_first<P>(self, predicate: P) -> Option<usize>
    where
        P: Fn(Self::Item) -> bool + Sync + Send,
    {
        self.__vec().into_iter().position(predicate)
    }

    fn position_last<P>(self, predicate: P) -> Option<usize>
    where
        P: Fn(Self::Item) -> bool + Sync + Send,
    {
        let v = self.__vec();
        let n = v.len();
        v.into_iter().rev().position(predicate).map(|i| n - 1 - i)
    }
}

// -- ParIter impls ------------------------------------------------------------

impl<I> ParallelIterator for ParIter<I>
where
    I: Iterator + Send,
    I::Item: Send,
{
    type Item = I::Item;

    fn drive_unindexed<C>(self, consumer: C) -> C::Result
    where
        C: UnindexedConsumer<Self::Item>,
    {
        consumer.into_folder().consume_iter(self.0).complete()
    }

    fn opt_len(&self) -> Option<usize> {
        match self.0.size_hint() {
            (lo, Some(hi)) if lo == hi => Some(lo),
            _ => None,
        }
    }

    fn __vec(self) -> Vec<Self::Item> {
        self.0.collect()
    }
}

impl<I> IndexedParallelIterator for ParIter<I>
where
    I: Iterator + Send,
    I::Item: Send,
{
    fn drive<C>(self, consumer: C) -> C::Result
    where
        C: Consumer<Self::Item>,
    {
        consumer.into_folder().consume_iter(self.0).complete()
    }

    fn with_producer<CB>(self, callback: CB) -> CB::Output
    where
        CB: ProducerCallback<Self::Item>,
    {
        callback.callback(VecProducer { vec: self.__vec() })
    }

    fn len(&self) -> usize {
        ParallelIterator::opt_len(self)
            .expect("IndexedParallelIterator::len: iterator is not exact-size")
    }
}

// -- IntoParallelIterator -----------------------------------------------------

pub trait IntoParallelIterator {
    type Iter: ParallelIterator<Item = Self::Item>;
    type Item: Send;

    fn into_par_iter(self) -> Self::Iter;
}

/// Mirrors rayon's blanket impl: every `ParallelIterator` is its own
/// `IntoParallelIterator`. Concrete collection impls below don't
/// overlap because they never implement `ParallelIterator` themselves.
impl<I: ParallelIterator> IntoParallelIterator for I {
    type Iter = I;
    type Item = I::Item;

    fn into_par_iter(self) -> Self::Iter {
        self
    }
}

macro_rules! range_impl {
    ($t:ty) => {
        impl IntoParallelIterator for Range<$t> {
            type Item = $t;
            type Iter = ParIter<Range<$t>>;

            fn into_par_iter(self) -> Self::Iter {
                ParIter(self)
            }
        }
    };
}

range_impl!(u8);
range_impl!(u16);
range_impl!(u32);
range_impl!(u64);
range_impl!(usize);
range_impl!(i8);
range_impl!(i16);
range_impl!(i32);
range_impl!(i64);
range_impl!(isize);
range_impl!(char);

impl<T: Send> IntoParallelIterator for Vec<T> {
    type Item = T;
    type Iter = crate::imp::vec::IntoIter<T>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(Vec::into_iter(self))
    }
}

impl<T: Send> IntoParallelIterator for VecDeque<T> {
    type Item = T;
    type Iter = ParIter<std::collections::vec_deque::IntoIter<T>>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(VecDeque::into_iter(self))
    }
}

impl<T: Send> IntoParallelIterator for LinkedList<T> {
    type Item = T;
    type Iter = ParIter<linked_list::IntoIter<T>>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(LinkedList::into_iter(self))
    }
}

impl<T: Send + Ord> IntoParallelIterator for BinaryHeap<T> {
    type Item = T;
    type Iter = ParIter<std::collections::binary_heap::IntoIter<T>>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(BinaryHeap::into_iter(self))
    }
}

impl<K, V, S> IntoParallelIterator for HashMap<K, V, S>
where
    K: Send,
    V: Send,
    S: BuildHasher,
{
    type Item = (K, V);
    type Iter = ParIter<hash_map::IntoIter<K, V>>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(HashMap::into_iter(self))
    }
}

impl<T, S> IntoParallelIterator for HashSet<T, S>
where
    T: Send,
    S: BuildHasher,
{
    type Item = T;
    type Iter = ParIter<hash_set::IntoIter<T>>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(HashSet::into_iter(self))
    }
}

impl<K, V> IntoParallelIterator for BTreeMap<K, V>
where
    K: Send + Ord,
    V: Send,
{
    type Item = (K, V);
    type Iter = ParIter<btree_map::IntoIter<K, V>>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(BTreeMap::into_iter(self))
    }
}

impl<T: Send + Ord> IntoParallelIterator for BTreeSet<T> {
    type Item = T;
    type Iter = ParIter<btree_set::IntoIter<T>>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(BTreeSet::into_iter(self))
    }
}

impl<T: Send, const N: usize> IntoParallelIterator for [T; N] {
    type Item = T;
    type Iter = ParIter<std::array::IntoIter<T, N>>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(IntoIterator::into_iter(self))
    }
}

impl<T: Send> IntoParallelIterator for Option<T> {
    type Item = T;
    type Iter = ParIter<std::option::IntoIter<T>>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(Option::into_iter(self))
    }
}

impl<'data, T: Sync + 'data> IntoParallelIterator for &'data [T] {
    type Item = &'data T;
    type Iter = crate::imp::slice::Iter<'data, T>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(<[T]>::iter(self))
    }
}

impl<'data, T: Send + 'data> IntoParallelIterator for &'data mut [T] {
    type Item = &'data mut T;
    type Iter = crate::imp::slice::IterMut<'data, T>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(<[T]>::iter_mut(self))
    }
}

impl<'data, T: Sync + 'data> IntoParallelIterator for &'data Vec<T> {
    type Item = &'data T;
    type Iter = crate::imp::slice::Iter<'data, T>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(self.as_slice().iter())
    }
}

impl<'data, T: Send + 'data> IntoParallelIterator for &'data mut Vec<T> {
    type Item = &'data mut T;
    type Iter = crate::imp::slice::IterMut<'data, T>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(self.as_mut_slice().iter_mut())
    }
}

impl<'data, T: Sync + 'data> IntoParallelIterator for &'data VecDeque<T> {
    type Item = &'data T;
    type Iter = ParIter<std::collections::vec_deque::Iter<'data, T>>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(VecDeque::iter(self))
    }
}

impl<'data, T: Send + 'data> IntoParallelIterator for &'data mut VecDeque<T> {
    type Item = &'data mut T;
    type Iter = ParIter<std::collections::vec_deque::IterMut<'data, T>>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(VecDeque::iter_mut(self))
    }
}

impl<'data, K, V, S> IntoParallelIterator for &'data HashMap<K, V, S>
where
    K: Sync + 'data,
    V: Sync + 'data,
    S: BuildHasher,
{
    type Item = (&'data K, &'data V);
    type Iter = ParIter<hash_map::Iter<'data, K, V>>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(HashMap::iter(self))
    }
}

impl<'data, K, V, S> IntoParallelIterator for &'data mut HashMap<K, V, S>
where
    K: Sync + Send + 'data,
    V: Send + 'data,
    S: BuildHasher,
{
    type Item = (&'data K, &'data mut V);
    type Iter = ParIter<hash_map::IterMut<'data, K, V>>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(HashMap::iter_mut(self))
    }
}

impl<'data, T, S> IntoParallelIterator for &'data HashSet<T, S>
where
    T: Sync + 'data,
    S: BuildHasher,
{
    type Item = &'data T;
    type Iter = ParIter<hash_set::Iter<'data, T>>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(HashSet::iter(self))
    }
}

impl<'data, K, V> IntoParallelIterator for &'data BTreeMap<K, V>
where
    K: Sync + Ord + 'data,
    V: Sync + 'data,
{
    type Item = (&'data K, &'data V);
    type Iter = ParIter<btree_map::Iter<'data, K, V>>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(BTreeMap::iter(self))
    }
}

impl<'data, K, V> IntoParallelIterator for &'data mut BTreeMap<K, V>
where
    K: Sync + Send + Ord + 'data,
    V: Send + 'data,
{
    type Item = (&'data K, &'data mut V);
    type Iter = ParIter<btree_map::IterMut<'data, K, V>>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(BTreeMap::iter_mut(self))
    }
}

impl<'data, T> IntoParallelIterator for &'data BTreeSet<T>
where
    T: Sync + Ord + 'data,
{
    type Item = &'data T;
    type Iter = ParIter<btree_set::Iter<'data, T>>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(BTreeSet::iter(self))
    }
}

impl<'data, T: Sync + 'data> IntoParallelIterator for &'data Option<T> {
    type Item = &'data T;
    type Iter = ParIter<std::option::Iter<'data, T>>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(self.iter())
    }
}

impl<'data, T: Send + 'data> IntoParallelIterator for &'data mut Option<T> {
    type Item = &'data mut T;
    type Iter = ParIter<std::option::IterMut<'data, T>>;

    fn into_par_iter(self) -> Self::Iter {
        ParIter(self.iter_mut())
    }
}

// -- IntoParallelRefIterator --------------------------------------------------

pub trait IntoParallelRefIterator<'data> {
    type Iter: ParallelIterator<Item = Self::Item>;
    type Item: Send + 'data;

    fn par_iter(&'data self) -> Self::Iter;
}

impl<'data, I: 'data + ?Sized> IntoParallelRefIterator<'data> for I
where
    &'data I: IntoParallelIterator,
{
    type Item = <&'data I as IntoParallelIterator>::Item;
    type Iter = <&'data I as IntoParallelIterator>::Iter;

    fn par_iter(&'data self) -> Self::Iter {
        self.into_par_iter()
    }
}

// -- IntoParallelRefMutIterator -------------------------------------------------

pub trait IntoParallelRefMutIterator<'data> {
    type Iter: ParallelIterator<Item = Self::Item>;
    type Item: Send + 'data;

    fn par_iter_mut(&'data mut self) -> Self::Iter;
}

impl<'data, I: 'data + ?Sized> IntoParallelRefMutIterator<'data> for I
where
    &'data mut I: IntoParallelIterator,
{
    type Item = <&'data mut I as IntoParallelIterator>::Item;
    type Iter = <&'data mut I as IntoParallelIterator>::Iter;

    fn par_iter_mut(&'data mut self) -> Self::Iter {
        self.into_par_iter()
    }
}

// -- ParallelExtend -------------------------------------------------------------

pub trait ParallelExtend<T>
where
    T: Send,
{
    fn par_extend<I>(&mut self, par_iter: I)
    where
        I: IntoParallelIterator<Item = T>;
}

impl<T: Send> ParallelExtend<T> for Vec<T> {
    fn par_extend<I>(&mut self, par_iter: I)
    where
        I: IntoParallelIterator<Item = T>,
    {
        self.extend(par_iter.into_par_iter().__vec());
    }
}

impl<T: Send> ParallelExtend<T> for VecDeque<T> {
    fn par_extend<I>(&mut self, par_iter: I)
    where
        I: IntoParallelIterator<Item = T>,
    {
        self.extend(par_iter.into_par_iter().__vec());
    }
}

impl<T: Send> ParallelExtend<T> for LinkedList<T> {
    fn par_extend<I>(&mut self, par_iter: I)
    where
        I: IntoParallelIterator<Item = T>,
    {
        self.extend(par_iter.into_par_iter().__vec());
    }
}

impl<T: Send + Ord> ParallelExtend<T> for BinaryHeap<T> {
    fn par_extend<I>(&mut self, par_iter: I)
    where
        I: IntoParallelIterator<Item = T>,
    {
        self.extend(par_iter.into_par_iter().__vec());
    }
}

impl<K, V, S> ParallelExtend<(K, V)> for HashMap<K, V, S>
where
    K: Eq + Hash + Send,
    V: Send,
    S: BuildHasher,
{
    fn par_extend<I>(&mut self, par_iter: I)
    where
        I: IntoParallelIterator<Item = (K, V)>,
    {
        self.extend(par_iter.into_par_iter().__vec());
    }
}

impl<'a, K, V, S> ParallelExtend<(&'a K, &'a V)> for HashMap<K, V, S>
where
    K: Copy + Eq + Hash + Sync + 'a,
    V: Copy + Sync + 'a,
    S: BuildHasher,
{
    fn par_extend<I>(&mut self, par_iter: I)
    where
        I: IntoParallelIterator<Item = (&'a K, &'a V)>,
    {
        let pairs = par_iter
            .into_par_iter()
            .__vec()
            .into_iter()
            .map(|(&k, &v)| (k, v));
        self.extend(pairs);
    }
}

impl<T, S> ParallelExtend<T> for HashSet<T, S>
where
    T: Eq + Hash + Send,
    S: BuildHasher,
{
    fn par_extend<I>(&mut self, par_iter: I)
    where
        I: IntoParallelIterator<Item = T>,
    {
        self.extend(par_iter.into_par_iter().__vec());
    }
}

impl<'a, T, S> ParallelExtend<&'a T> for HashSet<T, S>
where
    T: Copy + Eq + Hash + Sync + 'a,
    S: BuildHasher,
{
    fn par_extend<I>(&mut self, par_iter: I)
    where
        I: IntoParallelIterator<Item = &'a T>,
    {
        self.extend(par_iter.into_par_iter().__vec().into_iter().copied());
    }
}

impl<K, V> ParallelExtend<(K, V)> for BTreeMap<K, V>
where
    K: Ord + Send,
    V: Send,
{
    fn par_extend<I>(&mut self, par_iter: I)
    where
        I: IntoParallelIterator<Item = (K, V)>,
    {
        self.extend(par_iter.into_par_iter().__vec());
    }
}

impl<T> ParallelExtend<T> for BTreeSet<T>
where
    T: Ord + Send,
{
    fn par_extend<I>(&mut self, par_iter: I)
    where
        I: IntoParallelIterator<Item = T>,
    {
        self.extend(par_iter.into_par_iter().__vec());
    }
}

impl ParallelExtend<char> for String {
    fn par_extend<I>(&mut self, par_iter: I)
    where
        I: IntoParallelIterator<Item = char>,
    {
        self.extend(par_iter.into_par_iter().__vec());
    }
}

impl<'a> ParallelExtend<&'a char> for String {
    fn par_extend<I>(&mut self, par_iter: I)
    where
        I: IntoParallelIterator<Item = &'a char>,
    {
        self.extend(par_iter.into_par_iter().copied().__vec());
    }
}

// -- FromParallelIterator --------------------------------------------------------

pub trait FromParallelIterator<T>
where
    T: Send,
{
    fn from_par_iter<I>(par_iter: I) -> Self
    where
        I: IntoParallelIterator<Item = T>;
}

impl<T: Send> FromParallelIterator<T> for Vec<T> {
    fn from_par_iter<I>(par_iter: I) -> Self
    where
        I: IntoParallelIterator<Item = T>,
    {
        par_iter.into_par_iter().__vec()
    }
}

impl<T: Send> FromParallelIterator<T> for VecDeque<T> {
    fn from_par_iter<I>(par_iter: I) -> Self
    where
        I: IntoParallelIterator<Item = T>,
    {
        par_iter.into_par_iter().__vec().into_iter().collect()
    }
}

impl<T: Send> FromParallelIterator<T> for LinkedList<T> {
    fn from_par_iter<I>(par_iter: I) -> Self
    where
        I: IntoParallelIterator<Item = T>,
    {
        par_iter.into_par_iter().__vec().into_iter().collect()
    }
}

impl<T: Send + Ord> FromParallelIterator<T> for BinaryHeap<T> {
    fn from_par_iter<I>(par_iter: I) -> Self
    where
        I: IntoParallelIterator<Item = T>,
    {
        par_iter.into_par_iter().__vec().into_iter().collect()
    }
}

impl<K, V> FromParallelIterator<(K, V)> for HashMap<K, V>
where
    K: Eq + Hash + Send,
    V: Send,
{
    fn from_par_iter<I>(par_iter: I) -> Self
    where
        I: IntoParallelIterator<Item = (K, V)>,
    {
        par_iter.into_par_iter().__vec().into_iter().collect()
    }
}

impl<T> FromParallelIterator<T> for HashSet<T>
where
    T: Eq + Hash + Send,
{
    fn from_par_iter<I>(par_iter: I) -> Self
    where
        I: IntoParallelIterator<Item = T>,
    {
        par_iter.into_par_iter().__vec().into_iter().collect()
    }
}

impl<K, V> FromParallelIterator<(K, V)> for BTreeMap<K, V>
where
    K: Ord + Send,
    V: Send,
{
    fn from_par_iter<I>(par_iter: I) -> Self
    where
        I: IntoParallelIterator<Item = (K, V)>,
    {
        par_iter.into_par_iter().__vec().into_iter().collect()
    }
}

impl<T> FromParallelIterator<T> for BTreeSet<T>
where
    T: Ord + Send,
{
    fn from_par_iter<I>(par_iter: I) -> Self
    where
        I: IntoParallelIterator<Item = T>,
    {
        par_iter.into_par_iter().__vec().into_iter().collect()
    }
}

impl FromParallelIterator<char> for String {
    fn from_par_iter<I>(par_iter: I) -> Self
    where
        I: IntoParallelIterator<Item = char>,
    {
        par_iter.into_par_iter().__vec().into_iter().collect()
    }
}

impl<'a> FromParallelIterator<&'a char> for String {
    fn from_par_iter<I>(par_iter: I) -> Self
    where
        I: IntoParallelIterator<Item = &'a char>,
    {
        par_iter
            .into_par_iter()
            .copied()
            .__vec()
            .into_iter()
            .collect()
    }
}

impl FromParallelIterator<()> for () {
    fn from_par_iter<I>(_par_iter: I) -> Self
    where
        I: IntoParallelIterator<Item = ()>,
    {
    }
}

impl<T, C, E> FromParallelIterator<Result<T, E>> for Result<C, E>
where
    C: FromParallelIterator<T>,
    T: Send,
    E: Send,
{
    fn from_par_iter<I>(par_iter: I) -> Self
    where
        I: IntoParallelIterator<Item = Result<T, E>>,
    {
        let collected: Result<Vec<T>, E> = par_iter.into_par_iter().__vec().into_iter().collect();
        collected.map(C::from_par_iter)
    }
}

// -- ParallelDrainFull / ParallelDrainRange -----------------------------------

pub trait ParallelDrainFull {
    type Iter: ParallelIterator<Item = Self::Item>;
    type Item;

    fn par_drain(self) -> Self::Iter;
}

/// Same shape as real rayon's: generic over the range, implemented on
/// `&mut` collections (indexmap's rayon impls depend on both).
pub trait ParallelDrainRange<Idx = usize> {
    type Iter: ParallelIterator<Item = Self::Item>;
    type Item: Send;

    fn par_drain<R: RangeBounds<Idx>>(self, range: R) -> Self::Iter;
}

impl<T: Send> ParallelDrainFull for Vec<T> {
    type Iter = crate::imp::vec::IntoIter<T>;
    type Item = T;

    fn par_drain(self) -> Self::Iter {
        ParIter(self.into_iter())
    }
}

impl<'data, T: Send> ParallelDrainRange<usize> for &'data mut Vec<T> {
    type Iter = crate::imp::vec::Drain<'data, T>;
    type Item = T;

    fn par_drain<R: RangeBounds<usize>>(self, range: R) -> Self::Iter {
        ParIter(self.drain(range))
    }
}

impl<T: Send> ParallelDrainFull for VecDeque<T> {
    type Iter = ParIter<std::collections::vec_deque::IntoIter<T>>;
    type Item = T;

    fn par_drain(self) -> Self::Iter {
        ParIter(self.into_iter())
    }
}

impl<'data, T: Send> ParallelDrainRange<usize> for &'data mut VecDeque<T> {
    type Iter = ParIter<std::collections::vec_deque::Drain<'data, T>>;
    type Item = T;

    fn par_drain<R: RangeBounds<usize>>(self, range: R) -> Self::Iter {
        ParIter(self.drain(range))
    }
}

impl<'data> ParallelDrainRange<usize> for &'data mut String {
    type Iter = ParIter<std::string::Drain<'data>>;
    type Item = char;

    fn par_drain<R: RangeBounds<usize>>(self, range: R) -> Self::Iter {
        ParIter(self.drain(range))
    }
}

impl<K, V, S> ParallelDrainFull for HashMap<K, V, S>
where
    K: Send,
    V: Send,
    S: BuildHasher,
{
    type Iter = ParIter<hash_map::IntoIter<K, V>>;
    type Item = (K, V);

    fn par_drain(self) -> Self::Iter {
        ParIter(self.into_iter())
    }
}

impl<T, S> ParallelDrainFull for HashSet<T, S>
where
    T: Send,
    S: BuildHasher,
{
    type Iter = ParIter<hash_set::IntoIter<T>>;
    type Item = T;

    fn par_drain(self) -> Self::Iter {
        ParIter(self.into_iter())
    }
}

impl<K, V> ParallelDrainFull for BTreeMap<K, V>
where
    K: Send + Ord,
    V: Send,
{
    type Iter = ParIter<btree_map::IntoIter<K, V>>;
    type Item = (K, V);

    fn par_drain(self) -> Self::Iter {
        ParIter(self.into_iter())
    }
}

impl<T: Send + Ord> ParallelDrainFull for BTreeSet<T> {
    type Iter = ParIter<btree_set::IntoIter<T>>;
    type Item = T;

    fn par_drain(self) -> Self::Iter {
        ParIter(self.into_iter())
    }
}

impl<T: Send + Ord> ParallelDrainFull for BinaryHeap<T> {
    type Iter = ParIter<std::collections::binary_heap::IntoIter<T>>;
    type Item = T;

    fn par_drain(self) -> Self::Iter {
        ParIter(self.into_iter())
    }
}

impl<T: Send> ParallelDrainFull for LinkedList<T> {
    type Iter = ParIter<linked_list::IntoIter<T>>;
    type Item = T;

    fn par_drain(self) -> Self::Iter {
        ParIter(self.into_iter())
    }
}

// -- ParallelBridge --------------------------------------------------------------

pub trait ParallelBridge: Sized {
    fn par_bridge(self) -> IterBridge<Self>;
}

impl<I: Iterator + Send> ParallelBridge for I {
    fn par_bridge(self) -> IterBridge<Self> {
        ParIter(self)
    }
}
