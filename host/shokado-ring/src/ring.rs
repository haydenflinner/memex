//! A kernel output: a ring of slots with fences, generations and a
//! high-water arena.
//!
//! The ring keeps the current slot (the one the draw uses) apart from the
//! slot states. A frame pins the current slot with its fence, and the slot
//! is `InFlight` until that fence completes. One frame may pin it more
//! than once, and the next frame may pin it again: the current slot keeps
//! drawing until a newer publish replaces it. A replaced slot that a frame
//! still reads stays `InFlight` (retired) and goes back to `Free` once that
//! fence completes.
//!
//! Fences are frame serials. `pin` takes the fence of the frame about to be
//! submitted, and fences only move forward. `signal` records that the GPU
//! completed every frame up to a fence. `complete` signals and then returns
//! the retired slots. A writer gets only a `Free` slot; with none the
//! request fails with [`RingError::Saturated`] and the drawn slot keeps
//! drawing.

use crate::draw::{validate_draw, DrawDesc, PublishError};
use crate::{round_up, ALIGN};
use std::fmt;

/// A slot's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotState {
    /// A writer may take it.
    Free,
    /// One job owns it.
    Writing,
    /// The slot the draw uses. No submitted frame reads it.
    Published,
    /// A submitted frame reads it: the current slot, or a retired one.
    InFlight,
}

impl SlotState {
    /// The state name the Lina kit uses.
    pub fn name(self) -> &'static str {
        match self {
            SlotState::Free => "free",
            SlotState::Writing => "writing",
            SlotState::Published => "published",
            SlotState::InFlight => "in_flight",
        }
    }
}

/// A record layout: its generation, a name, bytes per record and the named
/// buffers a publish must carry. The first buffer holds the records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RingLayout {
    pub generation: u64,
    pub name: String,
    pub stride: u64,
    pub buffers: Vec<String>,
}

impl RingLayout {
    /// A layout at generation 1.
    pub fn new(name: &str, stride: u64, buffers: &[&str]) -> RingLayout {
        RingLayout {
            generation: 1,
            name: name.to_string(),
            stride,
            buffers: buffers.iter().map(|b| b.to_string()).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub index: usize,
    pub state: SlotState,
    /// The publish serial of its content (0: never published).
    pub content_gen: u64,
    /// The layout generation of its content.
    pub layout_gen: u64,
    /// The layout generation its writer started under.
    pub job_gen: u64,
    /// The last frame fence that reads it (0: never drawn).
    pub last_read: u64,
    /// Records in its content.
    pub count: u64,
    /// The arena size. It never shrinks.
    pub alloc_bytes: u64,
    /// Bytes the last writer asked for.
    pub requested_bytes: u64,
    /// The most bytes any writer asked for.
    pub high_water_bytes: u64,
    /// Bytes its published spans cover.
    pub used_bytes: u64,
    /// Times its arena grew.
    pub grows: u64,
}

impl Slot {
    fn new(index: usize) -> Slot {
        Slot {
            index,
            state: SlotState::Free,
            content_gen: 0,
            layout_gen: 0,
            job_gen: 0,
            last_read: 0,
            count: 0,
            alloc_bytes: 0,
            requested_bytes: 0,
            high_water_bytes: 0,
            used_bytes: 0,
            grows: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RingStats {
    pub published: u64,
    /// Write requests refused because no slot was free.
    pub saturated: u64,
    /// Publishes refused (stale, invalid, or not writing).
    pub refused: u64,
    /// Publishes refused for an old layout generation.
    pub stale: u64,
    /// Layout hot swaps begun.
    pub hotswaps: u64,
    /// Publishes that changed the drawn layout generation.
    pub cutovers: u64,
    /// Times a slot arena grew.
    pub grew: u64,
    /// Retired slots returned to free.
    pub retired: u64,
    /// The most slots in flight at once.
    pub max_in_flight: usize,
}

/// Why a ring call was refused. The drawn slot keeps drawing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RingError {
    /// No slot is free: every slot is being written, drawn or read.
    Saturated {
        slots: usize,
        in_flight: usize,
    },
    NoSlot {
        slot: usize,
    },
    /// Only a free slot can be taken for writing.
    SlotBusy {
        slot: usize,
        state: SlotState,
    },
    /// Only a writing slot can be published or abandoned.
    NotWriting {
        slot: usize,
        state: SlotState,
    },
    /// Only an in-flight slot can be retired.
    NotInFlight {
        slot: usize,
        state: SlotState,
    },
    /// The current slot is drawn. A newer publish replaces it.
    RetireCurrent {
        slot: usize,
    },
    /// A frame that reads the slot has not completed.
    FenceNotReached {
        slot: usize,
        read: u64,
        completed: u64,
    },
    NothingPublished,
    /// Fences only move forward.
    FenceRegressed {
        slot: usize,
        fence: u64,
        submitted: u64,
    },
    /// That frame has already completed.
    FenceComplete {
        slot: usize,
        fence: u64,
        completed: u64,
    },
    /// The GPU cannot complete a frame no one pinned.
    FenceAhead {
        fence: u64,
        submitted: u64,
    },
    /// The writer started under an older layout generation.
    StaleGeneration {
        slot: usize,
        job: u64,
        active: u64,
    },
    /// The publish failed its checks.
    Invalid {
        slot: usize,
        error: PublishError,
    },
    /// [`Ring::check`] found a broken invariant.
    Invariant(&'static str),
}

impl RingError {
    /// The fault code that the Lina kit gives for the same call.
    pub fn code(&self) -> &'static str {
        match self {
            RingError::Saturated { .. } => "saturated",
            RingError::NoSlot { .. } => "no_slot",
            RingError::SlotBusy { .. } => "slot_busy",
            RingError::NotWriting { .. } => "not_writing",
            RingError::NotInFlight { .. } => "not_in_flight",
            RingError::RetireCurrent { .. } => "retire_current",
            RingError::FenceNotReached { .. } => "fence_not_reached",
            RingError::NothingPublished => "nothing_published",
            RingError::FenceRegressed { .. } => "fence_regressed",
            RingError::FenceComplete { .. } => "fence_complete",
            RingError::FenceAhead { .. } => "fence_ahead",
            RingError::StaleGeneration { .. } => "stale_generation",
            RingError::Invalid { error, .. } => error.code(),
            RingError::Invariant(_) => "invariant",
        }
    }
}

impl fmt::Display for RingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RingError::Saturated { slots, in_flight } => {
                write!(f, "no free slot of {} ({} in flight)", slots, in_flight)
            }
            RingError::NoSlot { slot } => write!(f, "the ring has no slot {}", slot),
            RingError::SlotBusy { slot, state } => write!(f, "slot {} is {}", slot, state.name()),
            RingError::NotWriting { slot, state } => {
                write!(f, "slot {} is {}, not writing", slot, state.name())
            }
            RingError::NotInFlight { slot, state } => {
                write!(f, "slot {} is {}, not in flight", slot, state.name())
            }
            RingError::RetireCurrent { slot } => write!(f, "slot {} is the drawn slot", slot),
            RingError::FenceNotReached {
                slot,
                read,
                completed,
            } => {
                write!(
                    f,
                    "slot {} is read by frame {}; frame {} is the last completed",
                    slot, read, completed
                )
            }
            RingError::NothingPublished => write!(f, "nothing is published yet"),
            RingError::FenceRegressed {
                fence, submitted, ..
            } => {
                write!(
                    f,
                    "fence {} is before the last pinned fence {}",
                    fence, submitted
                )
            }
            RingError::FenceComplete {
                fence, completed, ..
            } => {
                write!(
                    f,
                    "fence {} has completed (last completed {})",
                    fence, completed
                )
            }
            RingError::FenceAhead { fence, submitted } => {
                write!(
                    f,
                    "fence {} is past the last pinned fence {}",
                    fence, submitted
                )
            }
            RingError::StaleGeneration { slot, job, active } => {
                write!(
                    f,
                    "slot {} was written under layout generation {}; the ring is at {}",
                    slot, job, active
                )
            }
            RingError::Invalid { slot, error } => write!(f, "slot {}: {}", slot, error),
            RingError::Invariant(rule) => write!(f, "broken invariant: {}", rule),
        }
    }
}

impl std::error::Error for RingError {}

/// A slot a writer owns, and the layout generation it writes under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lease {
    pub slot: usize,
    pub job_gen: u64,
    pub alloc_bytes: u64,
}

/// What one frame reads: one slot, one content serial, one layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub slot: usize,
    pub content_gen: u64,
    pub layout_gen: u64,
    pub count: u64,
    pub fence: u64,
}

/// A kernel output ring (see the module docs).
#[derive(Clone, Debug)]
pub struct Ring {
    slots: Vec<Slot>,
    layout: RingLayout,
    current: Option<usize>,
    next_content: u64,
    submitted: u64,
    completed: u64,
    high_water_bytes: u64,
    stats: RingStats,
    last_error: Option<RingError>,
}

impl Ring {
    /// A ring of `slots` slots (at least 2) for records in `layout`.
    pub fn new(slots: usize, layout: RingLayout) -> Ring {
        Ring {
            slots: (0..slots.max(2)).map(Slot::new).collect(),
            layout,
            current: None,
            next_content: 1,
            submitted: 0,
            completed: 0,
            high_water_bytes: 0,
            stats: RingStats::default(),
            last_error: None,
        }
    }

    pub fn slots(&self) -> &[Slot] {
        &self.slots
    }

    pub fn slot(&self, k: usize) -> Option<&Slot> {
        self.slots.get(k)
    }

    pub fn states(&self) -> Vec<SlotState> {
        self.slots.iter().map(|s| s.state).collect()
    }

    pub fn layout(&self) -> &RingLayout {
        &self.layout
    }

    /// The slot the draw uses.
    pub fn current(&self) -> Option<usize> {
        self.current
    }

    /// The last fence a frame pinned.
    pub fn submitted(&self) -> u64 {
        self.submitted
    }

    /// The last fence the GPU completed.
    pub fn completed(&self) -> u64 {
        self.completed
    }

    /// The most bytes any writer asked for.
    pub fn high_water_bytes(&self) -> u64 {
        self.high_water_bytes
    }

    pub fn stats(&self) -> RingStats {
        self.stats
    }

    /// The last refused call (cleared by the next lease or publish).
    pub fn last_error(&self) -> Option<&RingError> {
        self.last_error.as_ref()
    }

    /// The publish serial the draw shows (0: nothing yet).
    pub fn generation(&self) -> u64 {
        self.current.map_or(0, |k| self.slots[k].content_gen)
    }

    /// The layout generation the draw shows (0: nothing yet).
    pub fn drawn_layout(&self) -> u64 {
        self.current.map_or(0, |k| self.slots[k].layout_gen)
    }

    fn count(&self, state: SlotState) -> usize {
        self.slots.iter().filter(|s| s.state == state).count()
    }

    fn fail<T>(&mut self, e: RingError) -> Result<T, RingError> {
        self.last_error = Some(e.clone());
        Err(e)
    }

    fn note_in_flight(&mut self) {
        let n = self.count(SlotState::InFlight);
        self.stats.max_in_flight = self.stats.max_in_flight.max(n);
    }

    // r[impl bento.ring.fence]
    /// Returns each in-flight slot whose last frame has completed. The
    /// current slot goes back to `Published`, a retired slot to `Free`.
    /// Gives the count of slots freed.
    pub fn collect(&mut self) -> usize {
        let mut freed = 0;
        for (k, s) in self.slots.iter_mut().enumerate() {
            if s.state == SlotState::InFlight && s.last_read <= self.completed {
                if Some(k) == self.current {
                    s.state = SlotState::Published;
                } else {
                    s.state = SlotState::Free;
                    freed += 1;
                    self.stats.retired += 1;
                }
            }
        }
        freed
    }

    /// Pins the current slot for the frame with fence `fence`. The slot is
    /// `InFlight` until that fence completes. One frame may pin it more
    /// than once. Fences only move forward.
    pub fn pin(&mut self, fence: u64) -> Result<Frame, RingError> {
        let Some(k) = self.current else {
            return self.fail(RingError::NothingPublished);
        };
        let (submitted, completed) = (self.submitted, self.completed);
        if fence < submitted {
            return self.fail(RingError::FenceRegressed {
                slot: k,
                fence,
                submitted,
            });
        }
        if fence <= completed {
            return self.fail(RingError::FenceComplete {
                slot: k,
                fence,
                completed,
            });
        }
        self.submitted = fence;
        let s = &mut self.slots[k];
        s.state = SlotState::InFlight;
        s.last_read = s.last_read.max(fence);
        let frame = Frame {
            slot: k,
            content_gen: s.content_gen,
            layout_gen: s.layout_gen,
            count: s.count,
            fence,
        };
        self.note_in_flight();
        Ok(frame)
    }

    /// The GPU signalled the fence of every frame up to `fence`. A late,
    /// smaller fence changes nothing. No slot changes state. Gives the last
    /// completed fence.
    pub fn signal(&mut self, fence: u64) -> Result<u64, RingError> {
        let submitted = self.submitted;
        if fence > submitted {
            return self.fail(RingError::FenceAhead { fence, submitted });
        }
        self.completed = self.completed.max(fence);
        Ok(self.completed)
    }

    /// Signals `fence`, then returns the retired slots whose last frame has
    /// completed. Gives the count freed.
    pub fn complete(&mut self, fence: u64) -> Result<usize, RingError> {
        self.signal(fence)?;
        Ok(self.collect())
    }

    /// No slot is in flight after its fence completed. This holds after
    /// every call but [`Ring::signal`].
    pub fn settled(&self) -> bool {
        !self
            .slots
            .iter()
            .any(|s| s.state == SlotState::InFlight && s.last_read <= self.completed)
    }

    /// Returns one retired slot to `Free` by hand.
    pub fn retire(&mut self, k: usize) -> Result<(), RingError> {
        if k >= self.slots.len() {
            return self.fail(RingError::NoSlot { slot: k });
        }
        if Some(k) == self.current {
            return self.fail(RingError::RetireCurrent { slot: k });
        }
        let (state, read, completed) =
            (self.slots[k].state, self.slots[k].last_read, self.completed);
        if state != SlotState::InFlight {
            return self.fail(RingError::NotInFlight { slot: k, state });
        }
        if read > completed {
            return self.fail(RingError::FenceNotReached {
                slot: k,
                read,
                completed,
            });
        }
        self.slots[k].state = SlotState::Free;
        self.stats.retired += 1;
        Ok(())
    }

    // r[impl bento.ring.high-water]
    /// Hands slot `k` to a writer of `bytes`. The arena grows to the ring's
    /// high-water mark in [`ALIGN`] steps and never shrinks.
    fn lease(&mut self, k: usize, bytes: u64) -> Lease {
        self.high_water_bytes = self.high_water_bytes.max(bytes);
        let want = round_up(self.high_water_bytes);
        let job_gen = self.layout.generation;
        let s = &mut self.slots[k];
        s.state = SlotState::Writing;
        s.job_gen = job_gen;
        s.used_bytes = 0;
        if want > s.alloc_bytes {
            s.alloc_bytes = want;
            s.grows += 1;
            self.stats.grew += 1;
        }
        s.requested_bytes = bytes;
        s.high_water_bytes = s.high_water_bytes.max(bytes);
        let lease = Lease {
            slot: k,
            job_gen,
            alloc_bytes: s.alloc_bytes,
        };
        self.last_error = None;
        lease
    }

    // r[impl bento.ring.lifecycle]
    // r[impl bento.ring.backpressure]
    /// Takes the least recently published free slot for a writer of
    /// `bytes`. With no free slot it fails with `Saturated`, and the drawn
    /// slot keeps drawing.
    pub fn begin_write(&mut self, bytes: u64) -> Result<Lease, RingError> {
        self.collect();
        let best = self
            .slots
            .iter()
            .filter(|s| s.state == SlotState::Free)
            .min_by_key(|s| (s.content_gen, s.index))
            .map(|s| s.index);
        match best {
            Some(k) => Ok(self.lease(k, bytes)),
            None => {
                self.stats.saturated += 1;
                let slots = self.slots.len();
                let in_flight = self.count(SlotState::InFlight);
                self.fail(RingError::Saturated { slots, in_flight })
            }
        }
    }

    /// Takes slot `k` for a writer. Only a `Free` slot can be taken. A
    /// retired slot whose fence has completed is freed first.
    pub fn begin_write_at(&mut self, k: usize, bytes: u64) -> Result<Lease, RingError> {
        if k >= self.slots.len() {
            return self.fail(RingError::NoSlot { slot: k });
        }
        self.collect();
        let state = self.slots[k].state;
        if state != SlotState::Free {
            return self.fail(RingError::SlotBusy { slot: k, state });
        }
        Ok(self.lease(k, bytes))
    }

    /// Gives a slot back unpublished (its job was cancelled or failed).
    pub fn abandon(&mut self, k: usize) -> Result<(), RingError> {
        if k >= self.slots.len() {
            return self.fail(RingError::NoSlot { slot: k });
        }
        let state = self.slots[k].state;
        if state != SlotState::Writing {
            return self.fail(RingError::NotWriting { slot: k, state });
        }
        self.slots[k].state = SlotState::Free;
        Ok(())
    }

    // r[impl bento.ring.hotswap]
    /// Starts a layout change: later writers use `next` under a new
    /// generation. The drawn slot keeps drawing until the first publish in
    /// the new generation. Gives the new generation.
    pub fn begin_hotswap(&mut self, next: RingLayout) -> u64 {
        let generation = self.layout.generation + 1;
        self.layout = RingLayout { generation, ..next };
        self.stats.hotswaps += 1;
        generation
    }

    // r[impl bento.ring.stale]
    /// Publishes the content of writing slot `k`. The checks run first: a
    /// stale generation or an invalid draw frees the slot and keeps the
    /// drawn slot. On success the slot becomes current. The old current
    /// slot stays `InFlight` while a frame reads it, else it is `Free`.
    /// Gives the new publish serial.
    pub fn publish(&mut self, k: usize, d: &DrawDesc) -> Result<u64, RingError> {
        if k >= self.slots.len() {
            return self.fail(RingError::NoSlot { slot: k });
        }
        let state = self.slots[k].state;
        if state != SlotState::Writing {
            self.stats.refused += 1;
            return self.fail(RingError::NotWriting { slot: k, state });
        }
        let job = self.slots[k].job_gen;
        let active = self.layout.generation;
        if job != active {
            self.slots[k].state = SlotState::Free;
            self.stats.stale += 1;
            self.stats.refused += 1;
            return self.fail(RingError::StaleGeneration {
                slot: k,
                job,
                active,
            });
        }
        let used = match validate_draw(&self.layout, self.slots[k].alloc_bytes, d) {
            Ok(used) => used,
            Err(error) => {
                self.slots[k].state = SlotState::Free;
                self.stats.refused += 1;
                return self.fail(RingError::Invalid { slot: k, error });
            }
        };
        self.collect();
        if let Some(old) = self.current {
            let completed = self.completed;
            let o = &mut self.slots[old];
            // A frame still reads the old slot: it stays in flight, retired.
            if !(o.state == SlotState::InFlight && o.last_read > completed) {
                o.state = SlotState::Free;
            }
            if o.layout_gen != job {
                self.stats.cutovers += 1;
            }
        }
        let content = self.next_content;
        self.next_content += 1;
        let s = &mut self.slots[k];
        s.state = SlotState::Published;
        s.content_gen = content;
        s.layout_gen = job;
        s.count = d.vertex_count;
        s.used_bytes = used;
        self.current = Some(k);
        self.stats.published += 1;
        self.note_in_flight();
        self.last_error = None;
        Ok(content)
    }

    // r[impl bento.ring.lifecycle]
    /// Checks the ring's invariants.
    pub fn check(&self) -> Result<(), RingError> {
        if self.completed > self.submitted {
            return Err(RingError::Invariant("completed after submitted"));
        }
        if let Some(c) = self.current {
            let Some(s) = self.slots.get(c) else {
                return Err(RingError::Invariant("current out of range"));
            };
            if s.state != SlotState::Published && s.state != SlotState::InFlight {
                return Err(RingError::Invariant(
                    "current is neither published nor in flight",
                ));
            }
        }
        for s in &self.slots {
            if s.state == SlotState::Published && Some(s.index) != self.current {
                return Err(RingError::Invariant("published but not current"));
            }
            if s.alloc_bytes < s.high_water_bytes {
                return Err(RingError::Invariant("arena below its high water"));
            }
            if !s.alloc_bytes.is_multiple_of(ALIGN) {
                return Err(RingError::Invariant("arena not aligned"));
            }
        }
        Ok(())
    }
}
