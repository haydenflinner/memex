//! Go-Explore over analog input tapes: an archive of tapes, one per
//! track cell reached, and a mutator that splices a short burst of
//! AR(1) noise into a random donor tape. Biased to the ticks where its
//! controls move fastest, a cheap stand-in for `sense`'s measured
//! sensitivity. Whatever reaches a new cell or a shorter lap is kept.
//! Nothing here is car-specific: it needs a deterministic step, a cell
//! for deduplication, and a way to splice tapes.

use crate::ppo::Rng;
use crate::rapier::Rapier;
use crate::sim::{Physics, Walk};
use crate::track::Track;
use rustc_hash::FxHashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Out {
    Clear,
    Crash,
    Finish,
    Stuck,
}

struct Entry {
    tape: Vec<[f32; 2]>,
    visits: u32,
}

pub struct Fuzz<'a> {
    r: &'a Rapier,
    t: &'a Track,
    cells: FxHashMap<(i32, i32), usize>,
    entries: Vec<Entry>,
    rng: Rng,
    pub best: Option<(u32, Vec<[f32; 2]>)>,
    pub played: u64,
    pub ticks: u64,
}

impl<'a> Fuzz<'a> {
    pub fn new(r: &'a Rapier, t: &'a Track, seed: u64) -> Self {
        Fuzz {
            r,
            t,
            cells: FxHashMap::default(),
            entries: vec![],
            rng: Rng::new(seed),
            best: None,
            played: 0,
            ticks: 0,
        }
    }

    /// Replay a tape; the cell after every tick and how it ended.
    fn play(&mut self, tape: &[[f32; 2]], cap: u32) -> (Vec<(i32, i32)>, Out) {
        let mut s = self.r.start(self.t);
        let mut cells = vec![];
        self.played += 1;
        for (k, a) in tape.iter().enumerate() {
            if k as u32 >= cap {
                return (cells, Out::Clear);
            }
            self.ticks += 1;
            match self.r.advance(self.t, &mut s, a[0], a[1]) {
                Walk::Finish => return (cells, Out::Finish),
                Walk::Crash => return (cells, Out::Crash),
                Walk::Clear => {
                    if self.r.fell(&s) {
                        return (cells, Out::Stuck);
                    }
                    cells.push(self.r.cell(&s));
                }
            }
        }
        (cells, Out::Clear)
    }

    /// Add a tape to the archive: every cell it newly reaches stores the
    /// shortest prefix that got there; a finish updates the best lap.
    fn ingest(&mut self, tape: &[[f32; 2]]) {
        let (cells, out) = self.play(tape, u32::MAX);
        for (k, &c) in cells.iter().enumerate() {
            if !self.cells.contains_key(&c) {
                self.cells.insert(c, self.entries.len());
                self.entries.push(Entry {
                    tape: tape[..=k].to_vec(),
                    visits: 0,
                });
            }
        }
        if out == Out::Finish
            && self
                .best
                .as_ref()
                .is_none_or(|(n, _)| tape.len() < *n as usize)
        {
            self.best = Some((tape.len() as u32, tape.to_vec()));
        }
    }

    /// Splice noise into a donor tape where its controls already move
    /// fast, then replay the result.
    fn mutate(&mut self, tape: &[[f32; 2]]) -> Vec<[f32; 2]> {
        let mut tape = tape.to_vec();
        if tape.is_empty() {
            return tape;
        }
        // weight tick t by how much the tape's controls change there;
        // the baseline keeps every tick possible
        let mut w = Vec::with_capacity(tape.len());
        for (k, a) in tape.iter().enumerate() {
            let p = if k == 0 { &[0.0, 0.0] } else { &tape[k - 1] };
            w.push((a[0] - p[0]).abs() + (a[1] - p[1]).abs() + 0.05);
        }
        let total: f32 = w.iter().sum();
        let mut u = self.rng.unit() * total;
        let mut k = 0;
        while k + 1 < tape.len() && u > w[k] {
            u -= w[k];
            k += 1;
        }
        let span = 1 + (self.rng.unit() * 8.0) as usize;
        let sigma = 0.15 + 0.4 * self.rng.unit();
        let (mut n0, mut n1) = (0.0f32, 0.0f32);
        for a in tape.iter_mut().skip(k).take(span) {
            n0 = 0.7 * n0 + 0.7 * self.rng.normal();
            n1 = 0.7 * n1 + 0.7 * self.rng.normal();
            a[0] = (a[0] + sigma * n0).clamp(-1.0, 1.0);
            a[1] = (a[1] + sigma * n1).clamp(-1.0, 1.0);
        }
        // occasionally drop the tail and let a fresh suffix grow
        if self.rng.unit() < 0.15 && tape.len() > 8 {
            let cut = k.min(tape.len() - 4);
            tape.truncate(cut);
        }
        tape
    }

    pub fn seed(&mut self, tape: &[[f32; 2]]) {
        self.ingest(tape);
    }

    /// Go-Explore pass: pick an archive tape (novelty-leaning), mutate,
    /// re-ingest. Returns (archive cells, best lap ticks).
    pub fn step(&mut self) -> (usize, Option<u32>) {
        if self.entries.is_empty() {
            return (0, self.best.as_ref().map(|b| b.0));
        }
        // uniform cell pick, retries weighted against heavy cells
        let mut pick = (self.rng.u64() as usize) % self.entries.len();
        for _ in 0..4 {
            let alt = (self.rng.u64() as usize) % self.entries.len();
            if self.entries[alt].visits < self.entries[pick].visits {
                pick = alt;
            }
        }
        self.entries[pick].visits += 1;
        let donor = self.entries[pick].tape.clone();
        let tape = self.mutate(&donor);
        self.ingest(&tape);
        (self.cells.len(), self.best.as_ref().map(|b| b.0))
    }

    pub fn cells(&self) -> usize {
        self.cells.len()
    }
}

/// Convert a discrete-search tape (steer = i%3-1, pedal = i/3-1) into
/// analog controls to seed the corpus.
pub fn analog(tape: &[usize]) -> Vec<[f32; 2]> {
    tape.iter()
        .map(|&i| [(i % 3) as f32 - 1.0, (i / 3) as f32 - 1.0])
        .collect()
}
