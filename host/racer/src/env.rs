//! The Rapier car as an RL environment: analog (steer, pedal) in,
//! a lidar-style observation and a progress reward out. Progress is the
//! drop in [`Track::dist_to_finish`] interpolated at the car's position,
//! so the return of a lap is its length in cells and a faster lap wins
//! only by being faster (γ < 1 pays earlier progress more).

use crate::rapier::{CarState, Rapier};
use crate::sim::{Physics, Walk};
use crate::track::{grip, Track, WALL};

pub const RAYS: usize = 11;
pub const OBS: usize = 3 + 2 + RAYS + 2 + 1;
const RAY_MAX: f32 = 12.0;
const CRASH: f32 = -5.0;
const FINISH: f32 = 5.0;

/// Bilinear `dist_to_finish` sample at (x, y) in cell units. The four
/// nearest cell centres that sit on the same side of any jump in the
/// field (walls, and the start line where "long way round" meets 0).
/// Shared by [`Env`] and the wasm driver's obs builder.
pub fn field_at(t: &Track, field: &[u32], x: f32, y: f32) -> f32 {
    let (cx, cy) = (x.floor() as i32, y.floor() as i32);
    let own = field[t.idx(cx, cy)];
    if own == u32::MAX {
        return f32::MAX;
    }
    let (fx, fy) = (x - 0.5, y - 0.5);
    let (x0, y0) = (fx.floor() as i32, fy.floor() as i32);
    let (ax, ay) = (fx - x0 as f32, fy - y0 as f32);
    let (mut sum, mut wsum) = (0.0f32, 0.0f32);
    for (dx, dy, w) in [
        (0, 0, (1.0 - ax) * (1.0 - ay)),
        (1, 0, ax * (1.0 - ay)),
        (0, 1, (1.0 - ax) * ay),
        (1, 1, ax * ay),
    ] {
        let v = field[t.idx(x0 + dx, y0 + dy)];
        if v != u32::MAX && v.abs_diff(own) <= 2 {
            sum += w * v as f32;
            wsum += w;
        }
    }
    if wsum > 1e-6 {
        sum / wsum
    } else {
        own as f32
    }
}

/// Raster lidar: metres (in cells) of clear road along `ang` from (x, y),
/// capped at `RAY_MAX`. Same march the wasm driver uses. Keep in sync.
pub fn ray_dist(t: &Track, x: f32, y: f32, ang: f32) -> f32 {
    let (dx, dy) = (ang.cos(), ang.sin());
    let mut r = 0.0;
    while r < RAY_MAX {
        r += 0.1;
        if t.at((x + dx * r).floor() as i32, (y + dy * r).floor() as i32) == WALL {
            break;
        }
    }
    r.min(RAY_MAX)
}

/// The 19-float policy observation for a car at `s`: body-frame
/// velocities + yaw rate, downhill-field direction as (sin, cos), the
/// lidar fan, previous action, surface grip. Shared by [`Env::obs`] and
/// the wasm driver's `JulySim::obs`.
pub fn build_obs(
    t: &Track,
    field: &[u32],
    s: &CarState,
    pos: (f32, f32),
    prev: [f32; 2],
) -> [f32; OBS] {
    let p = s.pose();
    let (x, y) = pos;
    let (fwd, lat, yaw) = s.motion();
    let h = 0.3;
    let gx = field_at(t, field, x + h, y) - field_at(t, field, x - h, y);
    let gy = field_at(t, field, x, y + h) - field_at(t, field, x, y - h);
    let rel = if gx.is_finite() && gy.is_finite() && gx.abs() + gy.abs() < 10.0 {
        (-gy).atan2(-gx) - p.heading
    } else {
        0.0
    };
    let mut o = [0.0; OBS];
    o[0] = fwd / 10.0;
    o[1] = lat / 5.0;
    o[2] = yaw / 3.0;
    o[3] = rel.sin();
    o[4] = rel.cos();
    for k in 0..RAYS {
        let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * k as f32 / (RAYS - 1) as f32;
        o[5 + k] = ray_dist(t, x, y, p.heading + a) / RAY_MAX;
    }
    o[5 + RAYS] = prev[0];
    o[6 + RAYS] = prev[1];
    o[7 + RAYS] = grip(t.at(x.floor() as i32, y.floor() as i32));
    o
}

pub struct Env {
    pub r: Rapier,
    pub t: Track,
    start: CarState,
    /// Current car state (pub for backplay checkpoints).
    pub s: CarState,
    field: Vec<u32>,
    d: f32,
    pub ticks: u32,
    pub max_ticks: u32,
    pub prev: [f32; 2],
    /// Controls at t-2 and t-3, for the higher differences.
    hist: [[f32; 2]; 2],
    /// Penalties on the squared 1st/2nd/3rd differences of the controls
    /// per tick. The pedal is an acceleration command, so these are
    /// jerk, snap and crackle of the demanded motion.
    pub smooth: [f32; 3],
    pub tick_cost: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    Crash,
    Finish,
    Timeout,
    /// In a pit: no crash penalty, just no more progress ever.
    Stuck,
}

impl Clone for Env {
    fn clone(&self) -> Self {
        Env {
            r: self.r.clone(),
            t: self.t.clone(),
            start: self.start.clone(),
            s: self.s.clone(),
            field: self.field.clone(),
            d: self.d,
            ticks: self.ticks,
            max_ticks: self.max_ticks,
            prev: self.prev,
            hist: self.hist,
            smooth: self.smooth,
            tick_cost: self.tick_cost,
        }
    }
}

impl Env {
    pub fn new(t: Track, max_ticks: u32) -> Self {
        Self::with_physics(Rapier::default(), t, max_ticks)
    }

    /// An env on caller-tuned physics (drag, frames-per-tick, engine).
    pub fn with_physics(r: Rapier, t: Track, max_ticks: u32) -> Self {
        let start = r.start(&t);
        let field = t.dist_to_finish();
        let s = start.clone();
        let mut e = Env {
            r,
            t,
            start,
            s,
            field,
            d: 0.0,
            ticks: 0,
            max_ticks,
            prev: [0.0; 2],
            hist: [[0.0; 2]; 2],
            smooth: [0.0; 3],
            tick_cost: 0.0,
        };
        e.d = e.progress_dist();
        e
    }

    /// The state an episode starts from (settled, on the line).
    pub fn start_state(&self) -> &CarState {
        &self.start
    }

    pub fn reset(&mut self) -> [f32; OBS] {
        self.s = self.start.clone();
        self.ticks = 0;
        self.prev = [0.0; 2];
        self.hist = [[0.0; 2]; 2];
        self.d = self.progress_dist();
        self.obs()
    }

    /// Spawn mid-episode from a saved state (backplay curriculum).
    pub fn reset_at(&mut self, s: CarState) -> [f32; OBS] {
        self.s = s;
        self.ticks = 0;
        self.prev = [0.0; 2];
        self.hist = [[0.0; 2]; 2];
        self.d = self.progress_dist();
        self.obs()
    }

    /// Distance-to-finish (cells) at the car — [`field_at`] at the
    /// physics-reported position.
    fn progress_dist(&self) -> f32 {
        let (x, y) = self.r.pos(&self.s);
        field_at(&self.t, &self.field, x, y)
    }

    pub fn obs(&self) -> [f32; OBS] {
        build_obs(&self.t, &self.field, &self.s, self.r.pos(&self.s), self.prev)
    }

    /// Observation as if the car were in `s` with zeroed control
    /// history, for value queries outside the env loop (vbeam).
    pub fn obs_of(&mut self, s: CarState) -> [f32; OBS] {
        self.s = s;
        self.prev = [0.0; 2];
        self.hist = [[0.0; 2]; 2];
        self.obs()
    }

    /// Returns (obs, reward, end).
    pub fn step(&mut self, steer: f32, pedal: f32) -> ([f32; OBS], f32, Option<End>) {
        let a = [steer.clamp(-1.0, 1.0), pedal.clamp(-1.0, 1.0)];
        let [u1, u2] = [self.prev, self.hist[0]];
        let u3 = self.hist[1];
        let mut rough = 0.0;
        for k in 0..2 {
            let d1 = a[k] - u1[k];
            let d2 = d1 - (u1[k] - u2[k]);
            let d3 = d2 - ((u1[k] - u2[k]) - (u2[k] - u3[k]));
            rough += self.smooth[0] * d1 * d1 + self.smooth[1] * d2 * d2 + self.smooth[2] * d3 * d3;
        }
        self.hist = [u1, u2];
        self.prev = a;
        self.ticks += 1;
        let w = self.r.advance(&self.t, &mut self.s, a[0], a[1]);
        let (r, end) = match w {
            Walk::Crash | Walk::Clear if self.r.fell(&self.s) => (0.0, Some(End::Stuck)),
            Walk::Crash => (CRASH, Some(End::Crash)),
            Walk::Finish => (self.d + FINISH, Some(End::Finish)),
            Walk::Clear => {
                let d = self.progress_dist();
                let r = self.d - d;
                self.d = d;
                let end = (self.ticks >= self.max_ticks).then_some(End::Timeout);
                (r, end)
            }
        };
        (self.obs(), r - rough - self.tick_cost, end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::Spec;

    #[test]
    fn throttle_earns_progress_and_replays() {
        let t = Track::generate(Spec::new(0, 7));
        let run = || {
            let mut e = Env::new(t.clone(), 100);
            e.reset();
            let mut total = 0.0;
            for _ in 0..8 {
                let (_, r, end) = e.step(0.0, 1.0);
                assert!(end.is_none());
                total += r;
            }
            (total, e.obs())
        };
        let (a, oa) = run();
        let (b, ob) = run();
        assert!(a > 1.0, "8 ticks of throttle made {a} cells");
        assert_eq!((a, oa), (b, ob));
    }
}
