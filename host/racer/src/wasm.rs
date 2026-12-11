//! Browser facade: the car-july joints rig driving a track's physical
//! 3D analog, as a wasm module. The room page steps `frame()` twice per
//! rAF (120 Hz physics), evaluates the policy at each 0.1 s control
//! boundary (`frame()`'s tick flag), and reads `poses()` for rendering.
//! Everything the page needs to be faithful (obs, raster, field) comes
//! from the same code the trainer runs, not a port.
//!
//! Corridor views: `add_view` registers a specialist's masked raster +
//! field (the corridor track it trained on). Walk/crash/obs run against
//! the active view, while *physics* always runs the full track's
//! colliders. Crossing a corridor boundary is a raster crash (reset),
//! not an invisible wall, exactly matching training semantics.

use wasm_bindgen::prelude::*;

use crate::env::{build_obs, field_at, OBS};
use crate::july::{self, JulyState, JULY_CELL_M, JULY_FRAMES};
use crate::rapier::{CarState, Rapier};
use crate::sim::{Physics, Walk};
use crate::track::{grip, Track};

/// frame() return bitmask.
pub const F_CRASH: u32 = 1;
pub const F_FINISH: u32 = 2;
pub const F_FELL: u32 = 4;
/// Set on the last frame of each 0.1 s control tick. The page evaluates
/// obs → net → new controls at this boundary.
pub const F_TICK: u32 = 8;

/// A corridor's raster + field — the world a specialist thinks it's in.
struct View {
    t: Track,
    field: Vec<u32>,
}

#[wasm_bindgen]
pub struct JulySim {
    /// Physics track, the full raster builds the colliders.
    t: Track,
    /// Corridor views; `view` indexes the active one (obs/walk/crash).
    views: Vec<View>,
    view: usize,
    r: Rapier,
    start: CarState,
    s: CarState,
    /// Action in effect during the previous tick (obs channel).
    prev: [f32; 2],
    /// Action currently being applied (becomes `prev` next boundary).
    cur: [f32; 2],
    /// Last raster cell the walk accepted.
    cell: (i32, i32),
    frame_i: u32,
    /// Sticky end: 0 running, else the F_* cause that terminated it.
    end: u32,
}

fn js_ref(s: &CarState) -> &JulyState {
    match s {
        CarState::July(j) => j,
        _ => unreachable!("JulySim always holds a July state"),
    }
}

fn js_mut(s: &mut CarState) -> &mut JulyState {
    match s {
        CarState::July(j) => j,
        _ => unreachable!("JulySim always holds a July state"),
    }
}

/// The raster the semantic checks run against. The active corridor
/// view, or the full track when no view is armed.
fn vt<'a>(t: &'a Track, views: &'a [View], view: usize) -> &'a Track {
    views.get(view).map(|v| &v.t).unwrap_or(t)
}

#[wasm_bindgen]
impl JulySim {
    /// Build the track's physical world and spawn the rig on the line.
    /// `ascii` is the same grid the trainer parses (`# . @ F , b ^ _`).
    #[wasm_bindgen(constructor)]
    pub fn new(ascii: &str) -> Result<JulySim, JsValue> {
        let t = Track::parse(ascii).map_err(|e| JsValue::from_str(&e))?;
        let r = Rapier::july();
        let start = r.start(&t);
        let s = start.clone();
        let p = s.pose();
        let field = t.dist_to_finish();
        Ok(JulySim {
            views: vec![View { t: t.clone(), field }],
            view: 0,
            r,
            start,
            s,
            t,
            prev: [0.0; 2],
            cur: [0.0; 2],
            cell: (
                (p.x / JULY_CELL_M).floor() as i32,
                (p.z / JULY_CELL_M).floor() as i32,
            ),
            frame_i: 0,
            end: 0,
        })
    }

    /// Register a corridor view: `codes` are the emitted cell codes
    /// (0 wall,1 road,2 grass,3 berm,4 ramp,5 pit,6 start,7 finish),
    /// `field` the corridor's dist_to_finish (99999 = unreachable).
    /// Returns the view index for `set_view`.
    pub fn add_view(&mut self, codes: &[i32], field: &[f32]) -> Result<u32, JsValue> {
        let cells: Vec<u8> = codes
            .iter()
            .map(|&c| {
                match c {
                    0 => b'#',
                    1 => b'.',
                    2 => b',',
                    3 => b'b',
                    4 => b'^',
                    5 => b'_',
                    6 => b'S',
                    7 => b'F',
                    _ => b'#',
                }
            })
            .collect();
        if cells.len() as i32 != self.t.w * self.t.h {
            return Err(JsValue::from_str("view raster size != track"));
        }
        let t = Track::from_parts(self.t.w, self.t.h, cells, vec![], self.t.start);
        let field: Vec<u32> = field
            .iter()
            .map(|&d| if d > 1e8 { u32::MAX } else { d as u32 })
            .collect();
        self.views.push(View { t, field });
        Ok(self.views.len() as u32 - 1)
    }

    /// Arm a corridor view (0 = the full track's own raster+field).
    pub fn set_view(&mut self, i: u32) {
        self.view = i as usize;
    }

    /// Route-zone ids per cell (authored multi-corridor tracks only,
    /// `Track::parse` leaves zones empty). Feeds `telemetry`'s zone
    /// channel so the page can pick the corridor specialist.
    pub fn set_zones(&mut self, codes: &[i32]) {
        self.t.zones = codes.iter().map(|&c| c as u8).collect();
    }

    /// One 120 Hz physics frame. Call twice per 60 fps render frame for
    /// real-time. Returns F_* flags; once F_CRASH/F_FINISH/F_FELL the
    /// sim is over, call `reset()` to run again.
    pub fn frame(&mut self, steer: f32, pedal: f32) -> u32 {
        if self.end != 0 {
            return self.end;
        }
        let mut flags = 0;
        self.frame_i += 1;
        if self.frame_i % JULY_FRAMES == 0 {
            self.prev = self.cur;
            self.cur = [steer, pedal];
            flags |= F_TICK;
        }
        let t = vt(&self.t, &self.views, self.view);
        let w = july::frame(
            t,
            JULY_CELL_M,
            js_mut(&mut self.s),
            steer,
            pedal,
            &mut self.cell,
        );
        match w {
            Walk::Crash => self.end = F_CRASH,
            Walk::Finish => self.end = F_FINISH,
            Walk::Clear if self.r.fell(&self.s) => self.end = F_FELL,
            Walk::Clear => {}
        }
        flags | self.end
    }

    /// The trained 19-float observation (same `env::build_obs` the
    /// policy saw in training), computed against the armed corridor
    /// view. Re-eval the net at tick boundaries (F_TICK).
    pub fn obs(&self) -> Vec<f32> {
        let v = &self.views[self.view.min(self.views.len() - 1)];
        build_obs(&v.t, &v.field, &self.s, self.r.pos(&self.s), self.prev).to_vec()
    }

    /// Chassis + 4 wheel poses for rendering: per body
    /// [x, y, z, qx, qy, qz, qw], wheel order rear-pair then front-pair.
    pub fn poses(&self) -> Vec<f32> {
        let j = js_ref(&self.s);
        let mut out = Vec::with_capacity(35);
        let mut put = |h: rapier3d::prelude::RigidBodyHandle| {
            let b = &j.world.bodies[h];
            let p = b.translation();
            let q = b.rotation();
            out.extend_from_slice(&[p.x, p.y, p.z, q.x, q.y, q.z, q.w]);
        };
        put(j.car.body_handle);
        for &(_, wheel) in &j.car.wheel_handles {
            put(wheel);
        }
        out
    }

    /// [x, y, z, heading, speed, fwd_vel, lat_vel, yaw_rate, grip,
    /// cell_x, cell_y, remaining_dist_cells, zone]
    pub fn telemetry(&self) -> Vec<f32> {
        let p = self.s.pose();
        let (fwd, lat, yr) = self.s.motion();
        let (cx, cy) = self.r.pos(&self.s);
        let (ix, iy) = (cx.floor() as i32, cy.floor() as i32);
        let zone = *self
            .t
            .zones
            .get(self.t.idx(ix, iy))
            .unwrap_or(&0);
        vec![
            p.x,
            js_ref(&self.s).world.bodies[js_ref(&self.s).car.body_handle]
                .translation()
                .y,
            p.z,
            p.heading,
            p.speed,
            fwd,
            lat,
            yr,
            grip(self.t.at(ix, iy)),
            cx,
            cy,
            self.rem(),
            zone as f32,
        ]
    }

    /// The FULL track raster (row-major `w*h` cell codes 0-7, same
    /// encoding as `add_view`), the physical world, for the page's
    /// wall/floor rendering.
    pub fn cells(&self) -> Vec<i32> {
        self.t
            .cells()
            .iter()
            .map(|&b| {
                match b {
                    b'#' => 0,
                    b'.' => 1,
                    b',' => 2,
                    b'b' => 3,
                    b'^' => 4,
                    b'_' => 5,
                    b'S' | b'@' => 6,
                    b'F' => 7,
                    _ => 0,
                }
            })
            .collect()
    }

    /// [grid_w, grid_h, metres_per_cell]
    pub fn dims(&self) -> Vec<f32> {
        vec![self.t.w as f32, self.t.h as f32, JULY_CELL_M]
    }

    /// Remaining `dist_to_finish` under the armed view (cells).
    pub fn rem(&self) -> f32 {
        let v = &self.views[self.view.min(self.views.len() - 1)];
        let (cx, cy) = self.r.pos(&self.s);
        field_at(&v.t, &v.field, cx, cy)
    }

    /// 0 running; else the F_* flag that ended the run.
    pub fn ended(&self) -> u32 {
        self.end
    }

    /// Back on the line: same world, rig restored to spawn state.
    pub fn reset(&mut self) {
        self.s = self.start.clone();
        let p = self.s.pose();
        self.cell = (
            (p.x / JULY_CELL_M).floor() as i32,
            (p.z / JULY_CELL_M).floor() as i32,
        );
        self.prev = [0.0; 2];
        self.cur = [0.0; 2];
        self.frame_i = 0;
        self.end = 0;
    }

    pub fn obs_len(&self) -> usize {
        OBS
    }
}
