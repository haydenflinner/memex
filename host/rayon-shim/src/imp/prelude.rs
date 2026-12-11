//! `rayon::prelude`. The trait bag consumers glob-import.

pub use crate::imp::iter::{
    FromParallelIterator, IndexedParallelIterator, IntoParallelIterator, IntoParallelRefIterator,
    IntoParallelRefMutIterator, ParallelBridge, ParallelDrainFull, ParallelDrainRange,
    ParallelExtend, ParallelIterator,
};
pub use crate::imp::slice::{ParallelSlice, ParallelSliceMut};
pub use crate::imp::str::ParallelString;
