//! Producer/consumer plumbing, shape-compatible with
//! `rayon::iter::plumbing`. Crates that implement their own parallel
//! iterators (hashbrown's rayon integration, ndarray's `parallel`
//! feature) implement these traits, so the signatures match real
//! rayon even though the bodies all run inline.

/// Receives a producer from [`super::IndexedParallelIterator::with_producer`].
pub trait ProducerCallback<T> {
    type Output;

    fn callback<P>(self, producer: P) -> Self::Output
    where
        P: Producer<Item = T>;
}

/// A `Producer` is effectively a splittable `IntoIterator`.
pub trait Producer: Send + Sized {
    /// The type of item that will be produced by this producer once
    /// it is converted into an iterator.
    type Item;

    /// The type of iterator we will become.
    type IntoIter: Iterator<Item = Self::Item> + DoubleEndedIterator + ExactSizeIterator;

    /// Convert `self` into an iterator; at this point, no more parallel splits
    /// are possible.
    fn into_iter(self) -> Self::IntoIter;

    fn min_len(&self) -> usize {
        1
    }

    fn max_len(&self) -> usize {
        usize::MAX
    }

    /// Split into two producers; one produces items `0..index`, the
    /// other `index..N`.
    fn split_at(self, index: usize) -> (Self, Self);

    /// Iterate the producer, feeding each element to `folder`, and
    /// stop when the folder is full (or all elements have been consumed).
    fn fold_with<F>(self, folder: F) -> F
    where
        F: Folder<Self::Item>,
    {
        folder.consume_iter(self.into_iter())
    }
}

/// A consumer can be split into two consumers plus a reducer.
pub trait Consumer<Item>: Send + Sized {
    type Folder: Folder<Item, Result = Self::Result>;
    type Reducer: Reducer<Self::Result>;
    type Result: Send;

    fn split_at(self, index: usize) -> (Self, Self, Self::Reducer);
    fn into_folder(self) -> Self::Folder;
    fn full(&self) -> bool;
}

/// Accumulates items; the sequential half of a reduction.
pub trait Folder<Item>: Sized {
    type Result;

    fn consume(self, item: Item) -> Self;

    fn consume_iter<I>(mut self, iter: I) -> Self
    where
        I: IntoIterator<Item = Item>,
    {
        for item in iter {
            self = self.consume(item);
            if self.full() {
                break;
            }
        }
        self
    }

    fn complete(self) -> Self::Result;

    fn full(&self) -> bool;
}

/// Combines two reduced results.
pub trait Reducer<Result> {
    fn reduce(self, left: Result, right: Result) -> Result;
}

/// A stateless consumer that splits at arbitrary points.
pub trait UnindexedConsumer<I>: Consumer<I> {
    /// Splits off a "left" consumer and returns it; `self` continues
    /// as the "right" consumer.
    fn split_off_left(&self) -> Self;

    fn to_reducer(&self) -> Self::Reducer;
}

/// A `Producer` that cannot split at a precise index.
pub trait UnindexedProducer: Send + Sized {
    type Item;

    /// Split midway into a new producer if possible, otherwise return `None`.
    fn split(self) -> (Self, Option<Self>);

    /// Iterate the producer, feeding each element to `folder`.
    fn fold_with<F>(self, folder: F) -> F
    where
        F: Folder<Self::Item>;
}

/// Indexed bridge: pulls a producer from `par_iter` and feeds it
/// through `consumer`'s folder inline.
pub fn bridge<PI, C>(par_iter: PI, consumer: C) -> C::Result
where
    PI: crate::imp::iter::IndexedParallelIterator,
    C: Consumer<PI::Item>,
{
    struct BridgeCallback<C>(C);

    impl<T, C> ProducerCallback<T> for BridgeCallback<C>
    where
        C: Consumer<T>,
    {
        type Output = C::Result;

        fn callback<P>(self, producer: P) -> Self::Output
        where
            P: Producer<Item = T>,
        {
            bridge_producer_consumer(producer, self.0)
        }
    }

    par_iter.with_producer(BridgeCallback(consumer))
}

pub fn bridge_producer_consumer<P, C>(producer: P, consumer: C) -> C::Result
where
    P: Producer,
    C: Consumer<P::Item>,
{
    producer.fold_with(consumer.into_folder()).complete()
}

/// Unindexed bridge.
pub fn bridge_unindexed<PI, C>(producer: PI, consumer: C) -> C::Result
where
    PI: UnindexedProducer,
    C: UnindexedConsumer<PI::Item>,
{
    producer.fold_with(consumer.into_folder()).complete()
}

pub fn bridge_unindexed_producer<P, C>(producer: P, consumer: C) -> C::Result
where
    P: UnindexedProducer,
    C: UnindexedConsumer<P::Item>,
{
    bridge_unindexed(producer, consumer)
}

/// Used by `UnindexedProducer` implementations that delegate splitting
/// to a length bound (`par_extend`'s reducer path, hashbrown's drains).
/// Sequential mode never splits: the whole producer is returned on the
/// left with no right half.
pub fn split_producer<P>(producer: P) -> (P, Option<P>)
where
    P: Producer,
{
    (producer, None)
}
