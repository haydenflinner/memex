//! Car physics. Each rung of the ladder is a [`Physics`]: a state, a
//! fixed menu of inputs, and a deterministic `step`. Searches only see
//! this trait, so a new rung is a new impl.

use crate::track::{Track, FINISH, START, WALL};
use std::fmt::Debug;
use std::hash::Hash;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step<S> {
    Crash,
    Move(S),
    Finish,
}

pub trait Physics {
    type State: Clone;
    /// What searches dedup on. For the grid rungs it is the state
    /// itself; continuous rungs quantize (Hybrid A*'s cells).
    type Key: Copy + Eq + Hash + Debug;
    fn name(&self) -> &'static str;
    fn key(&self, s: &Self::State) -> Self::Key;
    /// `key` is injective: equal keys mean equal futures, so the
    /// exact searches' answers are proofs.
    fn exact(&self) -> bool {
        true
    }
    fn inputs(&self) -> usize;
    /// One tape character per input index.
    fn input_char(&self, i: usize) -> char;
    fn input_of(&self, c: char) -> Option<usize>;
    fn start(&self, t: &Track) -> Self::State;
    fn step(&self, t: &Track, s: &Self::State, input: usize) -> Step<Self::State>;
    fn cell(&self, s: &Self::State) -> (i32, i32);
    /// Position in cell units; continuous rungs report sub-cell detail.
    fn pos(&self, s: &Self::State) -> (f32, f32) {
        let (x, y) = self.cell(s);
        (x as f32 + 0.5, y as f32 + 0.5)
    }
    /// Meters per track cell, grid rungs are 1:1, so the default.
    /// Ghost exporters scale `pos` by it to emit meters like
    /// `plan::trace` does.
    fn cell_m(&self) -> f32 {
        1.0
    }
    /// Admissible ticks-to-finish given `dist`, the cell's
    /// [`Track::dist_to_finish`]. Never more than the true optimum.
    fn lower_bound(&self, dist: u32, s: &Self::State) -> u32;
}

/// Rung 0. Pac-Man: one cell per tick in one of four directions. The
/// optimal lap is the 4-connected shortest path.
pub struct Pac;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PacState {
    pub x: i32,
    pub y: i32,
}

const PAC_DIRS: [(i32, i32, char); 4] = [(1, 0, 'R'), (0, 1, 'D'), (-1, 0, 'L'), (0, -1, 'U')];

impl Physics for Pac {
    type State = PacState;
    type Key = PacState;
    fn key(&self, s: &PacState) -> PacState {
        *s
    }
    fn name(&self) -> &'static str {
        "pac"
    }
    fn inputs(&self) -> usize {
        4
    }
    fn input_char(&self, i: usize) -> char {
        PAC_DIRS[i].2
    }
    fn input_of(&self, c: char) -> Option<usize> {
        PAC_DIRS.iter().position(|d| d.2 == c)
    }
    fn start(&self, t: &Track) -> PacState {
        PacState {
            x: t.start.0,
            y: t.start.1,
        }
    }
    fn step(&self, t: &Track, s: &PacState, input: usize) -> Step<PacState> {
        let (dx, dy, _) = PAC_DIRS[input];
        let (x, y) = (s.x + dx, s.y + dy);
        match t.at(x, y) {
            WALL => Step::Crash,
            FINISH if t.at(s.x, s.y) == START => Step::Crash,
            FINISH => Step::Finish,
            _ => Step::Move(PacState { x, y }),
        }
    }
    fn cell(&self, s: &PacState) -> (i32, i32) {
        (s.x, s.y)
    }
    fn lower_bound(&self, dist: u32, _s: &PacState) -> u32 {
        dist
    }
}

/// Rung 1. Paper-and-pencil Racetrack (vector racer): integer position
/// and velocity, the input nudges velocity by -1/0/+1 per axis, then the
/// car jumps by its velocity. Every cell the jump's segment touches must
/// be road. Momentum makes corners a braking problem.
pub struct Vector;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VecState {
    pub x: i16,
    pub y: i16,
    pub vx: i8,
    pub vy: i8,
}

impl Hash for VecState {
    #[inline]
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        h.write_u64(
            (self.x as u16 as u64)
                | (self.y as u16 as u64) << 16
                | (self.vx as u8 as u64) << 32
                | (self.vy as u8 as u64) << 40,
        );
    }
}

/// What a straight segment between two cell centres runs into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Walk {
    Clear,
    Crash,
    Finish,
}

/// Walk the supercover of the segment (x0,y0)→(x1,y1): every cell the
/// segment touches, in order. An exact corner touches both side cells.
/// Integer-only, so the Mimas replay is bit-identical.
pub fn walk(t: &Track, x0: i32, y0: i32, x1: i32, y1: i32) -> Walk {
    let (dx, dy) = (x1 - x0, y1 - y0);
    let (nx, ny) = (dx.abs(), dy.abs());
    let (sx, sy) = (dx.signum(), dy.signum());
    let (mut x, mut y) = (x0, y0);
    let mut prev = t.at(x, y);
    let enter = |c: u8, from: u8| -> Option<Walk> {
        match c {
            WALL => Some(Walk::Crash),
            FINISH if from == START => Some(Walk::Crash),
            FINISH => Some(Walk::Finish),
            _ => None,
        }
    };
    let (mut ix, mut iy) = (0, 0);
    while ix < nx || iy < ny {
        let dec = (1 + 2 * ix) * ny - (1 + 2 * iy) * nx;
        if dec == 0 {
            if let Some(w) = enter(t.at(x + sx, y), prev) {
                return w;
            }
            if let Some(w) = enter(t.at(x, y + sy), prev) {
                return w;
            }
            x += sx;
            y += sy;
            ix += 1;
            iy += 1;
        } else if dec < 0 {
            x += sx;
            ix += 1;
        } else {
            y += sy;
            iy += 1;
        }
        let c = t.at(x, y);
        if let Some(w) = enter(c, prev) {
            return w;
        }
        prev = c;
    }
    Walk::Clear
}

/// Fewest ticks to cover `dist` Chebyshev cells starting at speed `v`
/// when speed can grow by at most 1 per tick: min t with
/// t·v + t(t+1)/2 ≥ dist.
pub fn accel_ticks(dist: u32, v: u32) -> u32 {
    if dist == 0 {
        return 0;
    }
    let (d, b) = (dist as f64, 2.0 * v as f64 + 1.0);
    let mut t = ((-b + (b * b + 8.0 * d).sqrt()) / 2.0).ceil().max(1.0) as u32;
    let reach = |t: u32| t as u64 * v as u64 + (t as u64 * (t as u64 + 1)) / 2;
    while t > 1 && reach(t - 1) >= dist as u64 {
        t -= 1;
    }
    while reach(t) < dist as u64 {
        t += 1;
    }
    t
}

impl Physics for Vector {
    type State = VecState;
    type Key = VecState;
    fn key(&self, s: &VecState) -> VecState {
        *s
    }
    fn name(&self) -> &'static str {
        "vector"
    }
    fn inputs(&self) -> usize {
        9
    }
    fn input_char(&self, i: usize) -> char {
        (b'0' + i as u8) as char
    }
    fn input_of(&self, c: char) -> Option<usize> {
        c.to_digit(10).filter(|&d| d < 9).map(|d| d as usize)
    }
    fn start(&self, t: &Track) -> VecState {
        VecState {
            x: t.start.0 as i16,
            y: t.start.1 as i16,
            vx: 0,
            vy: 0,
        }
    }
    fn step(&self, t: &Track, s: &VecState, input: usize) -> Step<VecState> {
        let (ax, ay) = (input as i8 % 3 - 1, input as i8 / 3 - 1);
        let (vx, vy) = (s.vx + ax, s.vy + ay);
        let (x, y) = (s.x as i32 + vx as i32, s.y as i32 + vy as i32);
        match walk(t, s.x as i32, s.y as i32, x, y) {
            Walk::Crash => Step::Crash,
            Walk::Finish => Step::Finish,
            Walk::Clear => Step::Move(VecState {
                x: x as i16,
                y: y as i16,
                vx,
                vy,
            }),
        }
    }
    fn cell(&self, s: &VecState) -> (i32, i32) {
        (s.x as i32, s.y as i32)
    }
    fn lower_bound(&self, dist: u32, s: &VecState) -> u32 {
        accel_ticks(dist, s.vx.unsigned_abs().max(s.vy.unsigned_abs()) as u32)
    }
}

/// Run a tape; `Ok(ticks)` when it finishes exactly on its last input.
pub fn replay<P: Physics>(p: &P, t: &Track, tape: &[usize]) -> Result<u32, String> {
    let mut s = p.start(t);
    for (i, &inp) in tape.iter().enumerate() {
        match p.step(t, &s, inp) {
            Step::Crash => return Err(format!("crash at tick {}", i + 1)),
            Step::Finish if i + 1 == tape.len() => return Ok(tape.len() as u32),
            Step::Finish => return Err(format!("finished early at tick {}", i + 1)),
            Step::Move(n) => s = n,
        }
    }
    Err(format!("never finished ({} ticks)", tape.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accel_ticks_is_tight() {
        for v in 0..10u32 {
            for d in 0..200u32 {
                let t = accel_ticks(d, v);
                let reach = |t: u32| t * v + t * (t + 1) / 2;
                assert!(reach(t) >= d, "v{v} d{d}");
                assert!(t == 0 || reach(t - 1) < d, "v{v} d{d} t{t}");
            }
        }
    }

    #[test]
    fn walk_blocks_corner_cuts_and_wrong_way() {
        let t = Track::parse(
            "######\n\
             #....#\n\
             #.##.#\n\
             #F@..#\n\
             ######\n",
        )
        .unwrap();
        // diagonal through the wall block's corner
        assert_eq!(walk(&t, 1, 1, 4, 3), Walk::Crash);
        // straight back over the line
        assert_eq!(walk(&t, 2, 3, 1, 3), Walk::Crash);
        assert_eq!(walk(&t, 1, 1, 1, 3), Walk::Finish);
        assert_eq!(walk(&t, 2, 3, 4, 3), Walk::Clear);
    }
}
