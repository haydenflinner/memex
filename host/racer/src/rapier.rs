//! Rung 2. A real rigid body: Rapier's `DynamicRayCastVehicleController`
//! (the `vehicle_controller3` example's car) on a flat slab, heading and
//! speed continuous. The grid only says where the walls are: any chassis
//! corner over a `#` cell is a crash, and the centre's cell-to-cell walk
//! decides the finish exactly like [`Vector`](crate::sim::Vector).
//!
//! The state is every Rapier set the step touches, cloned per branch;
//! the pipeline and CCD solver are workspaces and stay in `scratch`.
//! Replays are bit-identical on one build. Searches dedup on [`CarKey`],
//! a quantized pose. Hybrid A*'s cell.

use crate::july::{self, JulyState, JULY_ACCEL, JULY_TOP};
use crate::sim::{walk, Physics, Step, Walk};
use crate::track::{grip, Track, FINISH, PIT, RAMP, WALL};
use rapier3d::control::{DynamicRayCastVehicleController, WheelTuning};
use rapier3d::prelude::*;
use std::cell::RefCell;

/// Chassis half extents (m): the example's 1.2 × 0.3 × 0.6 box.
const HALF_LEN: f32 = 0.6;
const HALF_H: f32 = 0.15;
const HALF_W: f32 = 0.3;
const DENSITY: f32 = 100.0;
const DT: f32 = 1.0 / 60.0;
/// Frames of no input before tick 0. The car drops onto its springs.
const SETTLE: u32 = 60;
/// Ramp lip height (m) and pit depth (m).
const RAMP_H: f32 = 0.6;
const PIT_DEPTH: f32 = 3.0;

pub struct Rapier {
    /// Metres per grid cell.
    pub cell_m: f32,
    /// Physics frames per input tick.
    pub frames: u32,
    /// Engine force per driven (front) wheel, N.
    pub engine: f32,
    /// Brake impulse per wheel when braking.
    pub brake: f32,
    /// Front-wheel steering lock, rad.
    pub steer: f32,
    /// Chassis linear damping, the drag that sets top speed.
    pub drag: f32,
    /// Key resolution: position bin (m), heading bins per turn, speed
    /// bin (m/s).
    pub pos_q: f32,
    pub heading_bins: u32,
    pub speed_q: f32,
    /// `true` → states are [`JulyState`]: the car-july joints rig in the
    /// fork's `PhysicsWorld` instead of the raycast controller here.
    /// Every method below dispatches on the state variant.
    pub july: bool,
    scratch: RefCell<(PhysicsPipeline, CCDSolver)>,
}

impl Clone for Rapier {
    fn clone(&self) -> Self {
        Rapier {
            scratch: RefCell::new((PhysicsPipeline::new(), CCDSolver::new())),
            ..*self
        }
    }
}

impl Default for Rapier {
    fn default() -> Self {
        Rapier {
            cell_m: 1.0,
            frames: 6,
            engine: 60.0,
            brake: 1.5,
            steer: 0.5,
            drag: 0.35,
            pos_q: 0.25,
            heading_bins: 48,
            speed_q: 0.25,
            july: false,
            scratch: RefCell::new((PhysicsPipeline::new(), CCDSolver::new())),
        }
    }
}

impl Rapier {
    /// Physics with non-default integration knobs.
    pub fn tuned(frames: u32, drag: f32) -> Self {
        Rapier {
            frames,
            drag,
            ..Self::default()
        }
    }

    /// The car-july joints rig: real suspension/tire car on physical
    /// track colliders at [`july::JULY_CELL_M`] m/cell, 120 Hz steps,
    /// 0.1 s control ticks. `frames`/`drag` are unused here, the rig's
    /// own tuning (jcar) governs; the search/planner accel figures come
    /// from [`JULY_ACCEL`]/[`JULY_TOP`].
    pub fn july() -> Self {
        Rapier {
            cell_m: july::JULY_CELL_M,
            july: true,
            ..Self::default()
        }
    }
}

#[derive(Clone)]
pub struct RayState {
    islands: IslandManager,
    broad_phase: BroadPhaseBvh,
    narrow_phase: NarrowPhase,
    bodies: RigidBodySet,
    colliders: ColliderSet,
    impulse_joints: ImpulseJointSet,
    multibody_joints: MultibodyJointSet,
    soft_bodies: SoftBodySet,
    car: DynamicRayCastVehicleController,
}

/// Which vehicle rig a physics state belongs to. The raycast-controller
/// car or the car-july joints rig. Both share the raster track semantics;
/// `Rapier`'s methods dispatch on the variant.
#[derive(Clone)]
pub enum CarState {
    Ray(RayState),
    July(JulyState),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CarKey {
    x: i16,
    z: i16,
    heading: u16,
    speed: u16,
}

/// A chassis pose in plane coordinates: grid x → world x, grid y →
/// world z; `heading` is atan2 of the forward axis in that plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose2 {
    pub x: f32,
    pub z: f32,
    pub heading: f32,
    pub speed: f32,
}

impl RayState {
    fn chassis(&self) -> &RigidBody {
        &self.bodies[self.car.chassis]
    }

    /// Body-frame (forward, leftward) velocity in m/s and yaw rate in
    /// rad/s, + turning toward the leftward axis.
    fn motion(&self) -> (f32, f32, f32) {
        let b = self.chassis();
        let r = *b.rotation();
        let v = b.linvel();
        (v.dot(r * Vector::X), v.dot(r * Vector::Z), b.angvel().y)
    }

    fn pose(&self) -> Pose2 {
        let b = self.chassis();
        let p = b.translation();
        let f = *b.rotation() * Vector::X;
        Pose2 {
            x: p.x,
            z: p.z,
            heading: f.z.atan2(f.x),
            speed: b.linvel().length(),
        }
    }
}

impl CarState {
    /// Body-frame (forward, leftward) velocity in m/s and yaw rate.
    pub fn motion(&self) -> (f32, f32, f32) {
        match self {
            CarState::Ray(s) => s.motion(),
            CarState::July(s) => s.motion(),
        }
    }

    pub fn pose(&self) -> Pose2 {
        match self {
            CarState::Ray(s) => s.pose(),
            CarState::July(s) => s.pose(),
        }
    }
}

impl Rapier {
    /// Max engine acceleration (both driven wheels), m/s². For the july
    /// rig this is the drivetrain's rough figure, the bound is a
    /// heuristic either way.
    pub fn accel_mps2(&self) -> f32 {
        if self.july {
            return JULY_ACCEL;
        }
        let mass = DENSITY * 8.0 * HALF_LEN * HALF_H * HALF_W;
        2.0 * self.engine / mass
    }

    /// Terminal speed under full throttle: F = m·drag·v. With drag = 0
    /// there is no terminal, speed grows without bound. For the july
    /// rig the drive motor's overspeed target caps it (~40 m/s).
    pub fn top_speed(&self) -> f32 {
        if self.july {
            return JULY_TOP;
        }
        self.accel_mps2() / self.drag
    }

    /// Min seconds to cover `d` metres from speed `v0` under full
    /// throttle: `v0·t + ½at²` drag-free, else the exponential
    /// approach to the terminal speed (bisection).
    fn min_secs(&self, d: f32, v0: f32) -> f32 {
        let a = self.accel_mps2();
        if self.drag < 1e-6 {
            return (-v0 + (v0 * v0 + 2.0 * a * d).sqrt()) / a;
        }
        let v_inf = a / self.drag;
        let cov = |t: f32| {
            v_inf * t - (v_inf - v0) * (1.0 - (-self.drag * t).exp()) / self.drag
        };
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        while cov(hi) < d {
            hi *= 2.0;
            if hi > 1e4 {
                return hi;
            }
        }
        for _ in 0..40 {
            let m = (lo + hi) / 2.0;
            if cov(m) < d {
                lo = m;
            } else {
                hi = m;
            }
        }
        hi
    }

    fn cell_of(&self, x: f32, z: f32) -> (i32, i32) {
        (
            (x / self.cell_m).floor() as i32,
            (z / self.cell_m).floor() as i32,
        )
    }

    /// Heading the car faces at the start: down the distance field,
    /// i.e. the long way round the loop.
    fn start_heading(t: &Track) -> f32 {
        let dist = t.dist_to_finish();
        let (sx, sy) = t.start;
        let here = dist[t.idx(sx, sy)];
        let (mut ax, mut ay) = (0.0f32, 0.0f32);
        for dy in -2..=2 {
            for dx in -2..=2i32 {
                let (x, y) = (sx + dx, sy + dy);
                if matches!(t.at(x, y), WALL | FINISH) {
                    continue;
                }
                let d = dist[t.idx(x, y)];
                // local descent only: cells past the line are near 0 too
                if d < here && d + 2 >= here {
                    let w = (here - d) as f32;
                    ax += w * dx as f32;
                    ay += w * dy as f32;
                }
            }
        }
        ay.atan2(ax)
    }

    fn frame(&self, s: &mut RayState) {
        let chassis = s.car.chassis;
        let q = s.broad_phase.as_query_pipeline_mut(
            s.narrow_phase.query_dispatcher(),
            &mut s.bodies,
            &mut s.colliders,
            QueryFilter::exclude_dynamic().exclude_rigid_body(chassis),
        );
        s.car.update_vehicle(DT, q);
        let params = IntegrationParameters {
            dt: DT,
            ..IntegrationParameters::default()
        };
        let mut scratch = self.scratch.borrow_mut();
        let (pipeline, ccd) = &mut *scratch;
        pipeline.step(
            Vector::Y * -9.81,
            &params,
            &mut s.islands,
            &mut s.broad_phase,
            &mut s.narrow_phase,
            &mut s.bodies,
            &mut s.colliders,
            &mut s.impulse_joints,
            &mut s.multibody_joints,
            &mut s.soft_bodies,
            ccd,
            &(),
            &(),
        );
    }

    /// Crash check, dispatched on the rig: chassis rolled or a body
    /// corner over a wall cell.
    pub fn off_road(&self, t: &Track, s: &CarState) -> bool {
        match s {
            CarState::Ray(s) => self.off_road_ray(t, s),
            CarState::July(s) => july::off_road(t, self.cell_m, s),
        }
    }

    /// Ray-model crash check; the july rig has its own in `july.rs`
    /// (same corner-over-wall idea, its own body extents).
    fn off_road_ray(&self, t: &Track, s: &RayState) -> bool {
        let b = s.chassis();
        let r = *b.rotation();
        let p = b.translation();
        if (r * Vector::Y).y < 0.3 {
            return true;
        }
        [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)]
            .iter()
            .any(|&(a, c)| {
                let w = p + r * Vector::new(a * HALF_LEN, 0.0, c * HALF_W);
                let (x, y) = self.cell_of(w.x, w.z);
                t.at(x, y) == WALL
            })
    }
}

impl Rapier {
    /// Fixed ground: a slab per row run of ordinary cells, a tilted slab
    /// per connected ramp rising towards its pit, and a pit floor far
    /// below everything.
    fn ground(&self, t: &Track, bodies: &mut RigidBodySet, colliders: &mut ColliderSet) {
        let m = self.cell_m;
        let body = bodies.insert(RigidBodyBuilder::fixed());
        let solid = |x: i32, y: i32| !matches!(t.at(x, y), PIT | RAMP);
        for y in 0..t.h {
            let mut x = 0;
            while x < t.w {
                if !solid(x, y) {
                    x += 1;
                    continue;
                }
                let x0 = x;
                while x < t.w && solid(x, y) {
                    x += 1;
                }
                let half = (x - x0) as f32 * m / 2.0;
                colliders.insert_with_parent(
                    ColliderBuilder::cuboid(half, 0.1, m / 2.0).translation(Vector::new(
                        x0 as f32 * m + half,
                        -0.1,
                        (y as f32 + 0.5) * m,
                    )),
                    body,
                    bodies,
                );
            }
        }
        let (w, h) = (t.w as f32 * m, t.h as f32 * m);
        colliders.insert_with_parent(
            ColliderBuilder::cuboid(w / 2.0, 0.1, h / 2.0).translation(Vector::new(
                w / 2.0,
                -PIT_DEPTH,
                h / 2.0,
            )),
            body,
            bodies,
        );
        let mut seen = vec![false; (t.w * t.h) as usize];
        for y0 in 0..t.h {
            for x0 in 0..t.w {
                if t.at(x0, y0) != RAMP || seen[t.idx(x0, y0)] {
                    continue;
                }
                let (mut cells, mut stack) = (vec![], vec![(x0, y0)]);
                seen[t.idx(x0, y0)] = true;
                while let Some((x, y)) = stack.pop() {
                    cells.push((x, y));
                    for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        let (nx, ny) = (x + dx, y + dy);
                        if t.at(nx, ny) == RAMP && !seen[t.idx(nx, ny)] {
                            seen[t.idx(nx, ny)] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
                let n = cells.len() as f32;
                let c = cells.iter().fold((0.0, 0.0), |a, &(x, y)| {
                    (a.0 + x as f32 + 0.5, a.1 + y as f32 + 0.5)
                });
                let c = (c.0 / n, c.1 / n);
                let pits: Vec<(f32, f32)> = cells
                    .iter()
                    .flat_map(|&(x, y)| {
                        (-1..=1).flat_map(move |dy| (-1..=1).map(move |dx| (x + dx, y + dy)))
                    })
                    .filter(|&(x, y)| t.at(x, y) == PIT)
                    .map(|(x, y)| (x as f32 + 0.5, y as f32 + 0.5))
                    .collect();
                if pits.is_empty() {
                    continue;
                }
                let k = pits.len() as f32;
                let p = pits.iter().fold((0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
                let (dx, dy) = (p.0 / k - c.0, p.1 / k - c.1);
                let l = (dx * dx + dy * dy).sqrt();
                let (ux, uy) = (dx / l, dy / l);
                let (mut s0, mut s1, mut q0, mut q1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
                for &(x, y) in &cells {
                    for (cx, cy) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                        let (rx, ry) = (x as f32 + cx - c.0, y as f32 + cy - c.1);
                        let (s, q) = (rx * ux + ry * uy, -rx * uy + ry * ux);
                        (s0, s1, q0, q1) = (s0.min(s), s1.max(s), q0.min(q), q1.max(q));
                    }
                }
                let len = (s1 - s0) * m;
                let pitch = (RAMP_H / len).atan();
                let (mid, off) = ((s0 + s1) / 2.0, (q0 + q1) / 2.0);
                let (mx, my) = (c.0 + ux * mid - uy * off, c.1 + uy * mid + ux * off);
                let rot =
                    Rotation::from_rotation_y(-uy.atan2(ux)) * Rotation::from_rotation_z(pitch);
                colliders.insert_with_parent(
                    ColliderBuilder::cuboid(len / 2.0 / pitch.cos(), 0.1, (q1 - q0) * m / 2.0)
                        .position(Pose::from_parts(
                            Vector::new(mx * m, RAMP_H / 2.0 - 0.1 / pitch.cos(), my * m),
                            rot,
                        )),
                    body,
                    bodies,
                );
            }
        }
    }

    /// Below the ground: in a pit, and never getting out.
    pub fn fell(&self, s: &CarState) -> bool {
        match s {
            CarState::Ray(s) => s.chassis().translation().y < 0.0,
            CarState::July(s) => july::fell(s),
        }
    }

    /// One input tick in place with analog controls, each in [-1, 1]:
    /// `steer` scales the lock (+ is the example's left), `pedal` > 0 is
    /// throttle, < 0 brake.
    pub fn advance(&self, t: &Track, n: &mut CarState, steer: f32, pedal: f32) -> Walk {
        if let CarState::July(s) = n {
            return july::advance(t, self.cell_m, s, steer, pedal);
        }
        let CarState::Ray(n) = n else {
            unreachable!()
        };
        let (steer, pedal) = (steer.clamp(-1.0, 1.0), pedal.clamp(-1.0, 1.0));
        let (p, r) = {
            let b = n.chassis();
            (b.translation(), *b.rotation())
        };
        let base = WheelTuning::default().friction_slip;
        for (k, w) in n.car.wheels_mut().iter_mut().enumerate() {
            let c = p + r * w.chassis_connection_point_cs;
            let (x, y) = self.cell_of(c.x, c.z);
            w.friction_slip = base * grip(t.at(x, y));
            let front = k < 2;
            w.steering = if front { steer * self.steer } else { 0.0 };
            w.engine_force = if front {
                pedal.max(0.0) * self.engine
            } else {
                0.0
            };
            w.brake = (-pedal).max(0.0) * self.brake;
        }
        let p0 = n.pose();
        let mut cell = self.cell_of(p0.x, p0.z);
        for _ in 0..self.frames {
            self.frame(n);
            if self.off_road_ray(t, n) {
                return Walk::Crash;
            }
            let p = n.pose();
            let c = self.cell_of(p.x, p.z);
            if c != cell {
                match walk(t, cell.0, cell.1, c.0, c.1) {
                    Walk::Clear => cell = c,
                    end => return end,
                }
            }
        }
        Walk::Clear
    }
}


impl Rapier {
    /// Spawn the car mid-track at `cell` facing `heading`, the base
    /// state for junction-local probes and suffix planning.
    pub fn start_at(&self, t: &Track, cell: (i32, i32), heading: f32) -> CarState {
        if self.july {
            return CarState::July(july::start_at(t, self.cell_m, cell, heading));
        }
        let mut bodies = RigidBodySet::new();
        let mut colliders = ColliderSet::new();
        self.ground(t, &mut bodies, &mut colliders);
        let (sx, sy) = cell;
        let chassis = bodies.insert(
            RigidBodyBuilder::dynamic()
                .translation(Vector::new(
                    (sx as f32 + 0.5) * self.cell_m,
                    0.4,
                    (sy as f32 + 0.5) * self.cell_m,
                ))
                .rotation(Vector::Y * -heading)
                .linear_damping(self.drag)
                .can_sleep(false),
        );
        colliders.insert_with_parent(
            ColliderBuilder::cuboid(HALF_LEN, HALF_H, HALF_W).density(DENSITY),
            chassis,
            &mut bodies,
        );
        let tuning = WheelTuning {
            suspension_stiffness: 100.0,
            suspension_damping: 10.0,
            ..WheelTuning::default()
        };
        let mut car = DynamicRayCastVehicleController::new(chassis);
        for (x, z) in [(1.5, 1.0), (1.5, -1.0), (-1.5, 1.0), (-1.5, -1.0)] {
            car.add_wheel(
                Vector::new(x * HALF_W, -HALF_H, z * HALF_W),
                -Vector::Y,
                Vector::Z,
                HALF_H,
                HALF_H / 4.0,
                &tuning,
            );
        }
        let mut s = RayState {
            islands: IslandManager::new(),
            broad_phase: BroadPhaseBvh::default(),
            narrow_phase: NarrowPhase::new(),
            bodies,
            colliders,
            impulse_joints: ImpulseJointSet::new(),
            multibody_joints: MultibodyJointSet::new(),
            soft_bodies: SoftBodySet::default(),
            car,
        };
        for _ in 0..SETTLE {
            self.frame(&mut s);
        }
        CarState::Ray(s)
    }

}

impl Physics for Rapier {
    type State = CarState;
    type Key = CarKey;

    fn name(&self) -> &'static str {
        "rapier"
    }

    fn key(&self, s: &CarState) -> CarKey {
        let p = s.pose();
        let turn = std::f32::consts::TAU;
        let h = (p.heading.rem_euclid(turn) / turn * self.heading_bins as f32) as u32;
        CarKey {
            x: (p.x / self.pos_q).floor() as i16,
            z: (p.z / self.pos_q).floor() as i16,
            heading: (h % self.heading_bins) as u16,
            speed: (p.speed / self.speed_q) as u16,
        }
    }

    fn exact(&self) -> bool {
        false
    }

    /// Same 3×3 menu as Vector: index % 3 steers right/straight/left,
    /// index / 3 brakes/coasts/drives.
    fn inputs(&self) -> usize {
        9
    }

    fn input_char(&self, i: usize) -> char {
        (b'0' + i as u8) as char
    }

    fn input_of(&self, c: char) -> Option<usize> {
        c.to_digit(10).filter(|&d| d < 9).map(|d| d as usize)
    }

    fn start(&self, t: &Track) -> CarState {
        self.start_at(t, t.start, Self::start_heading(t))
    }


    fn step(&self, t: &Track, s: &CarState, input: usize) -> Step<CarState> {
        let mut n = s.clone();
        let steer = (input % 3) as f32 - 1.0;
        let pedal = (input / 3) as f32 - 1.0;
        match self.advance(t, &mut n, steer, pedal) {
            Walk::Clear if !self.fell(&n) => Step::Move(n),
            Walk::Clear => Step::Crash,
            Walk::Crash => Step::Crash,
            Walk::Finish => Step::Finish,
        }
    }

    fn cell(&self, s: &CarState) -> (i32, i32) {
        let p = s.pose();
        self.cell_of(p.x, p.z)
    }

    fn pos(&self, s: &CarState) -> (f32, f32) {
        let p = s.pose();
        (p.x / self.cell_m, p.z / self.cell_m)
    }

    fn cell_m(&self) -> f32 {
        self.cell_m
    }

    /// Ticks to cover `dist` Chebyshev cells under full throttle from
    /// the state's current speed, the drag-free `√(2d/a)` profile, or
    /// the drag-terminal approach when drag > 0. The 0.8 margin keeps
    /// it admissible when a downhill ramp beats the flat-ground bound.
    fn lower_bound(&self, dist: u32, s: &CarState) -> u32 {
        if dist == 0 {
            return 0;
        }
        let metres = dist.saturating_sub(1) as f32 * self.cell_m;
        let secs = self.min_secs(metres, s.pose().speed);
        (0.8 * secs / (DT * self.frames as f32)).ceil() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::{beam, hybrid, Budget, Outcome};
    use crate::sim::replay;
    use crate::track::Spec;

    #[test]
    fn jump_needs_a_run_up_and_full_throttle() {
        let row = |c: char| format!("#..{c}..............^^^___....F#");
        let wall = "#".repeat(row('.').len());
        let src = format!("{wall}\n{}\n{}\n{}\n{wall}\n", row('.'), row('@'), row('.'));
        let t = Track::parse(&src).unwrap();
        let r = Rapier::default();
        let drive = |pedal: f32| {
            let mut s = r.start(&t);
            for _ in 0..200 {
                match r.advance(&t, &mut s, 0.0, pedal) {
                    Walk::Clear if !r.fell(&s) => {}
                    w => return (w, r.fell(&s)),
                }
            }
            (Walk::Clear, false)
        };
        assert_eq!(drive(1.0), (Walk::Finish, false));
        assert!(drive(0.6).1, "lifting should drop into the pit");
    }

    #[test]
    fn settles_upright_facing_down_the_field() {
        let t = Track::generate(Spec::new(0, 7));
        let r = Rapier::default();
        let s = r.start(&t);
        let p = s.pose();
        assert!(p.speed < 0.05, "still moving after settle: {p:?}");
        assert!(!r.off_road(&t, &s));
        assert_eq!(r.cell(&s), t.start);
    }

    #[test]
    fn branches_replay_bit_identically() {
        let t = Track::generate(Spec::new(0, 7));
        let r = Rapier::default();
        let s = r.start(&t);
        let drive = |s: &CarState, tape: &[usize]| {
            let mut s = s.clone();
            for &i in tape {
                let Step::Move(n) = r.step(&t, &s, i) else {
                    panic!("tape left the road")
                };
                s = n;
            }
            s
        };
        let tape = [7, 7, 7, 8, 8, 7, 6, 4];
        let a = drive(&s, &tape).pose();
        let b = drive(&drive(&s, &tape[..3]), &tape[3..]).pose();
        assert_eq!(a, b, "a branch resumed from a clone diverged");
        assert_eq!(a, drive(&s, &tape).pose());
        assert!(a.speed > 1.0, "throttle moved the car: {a:?}");
    }

    fn assert_lap(r: &Rapier, t: &Track, run: crate::search::Run) {
        let Outcome::Solved { tape, optimal } = &run.outcome else {
            panic!("unsolved: {:?}", run.outcome)
        };
        assert!(!optimal);
        assert_eq!(replay(r, t, tape), Ok(tape.len() as u32));
    }

    const B: Budget = Budget {
        max_states: 1_000_000,
        max_ms: 300_000,
    };

    #[test]
    fn beam_drives_a_lap_that_replays() {
        let t = Track::generate(Spec::new(0, 7));
        let r = Rapier::default();
        assert_lap(&r, &t, beam(&r, &t, 64, B));
    }

    /// ~40s in release: `cargo test --release -- --ignored`.
    #[test]
    #[ignore]
    fn hybrid_drives_a_lap_that_replays() {
        let t = Track::generate(Spec::new(0, 7));
        let r = Rapier::default();
        assert_lap(&r, &t, hybrid(&r, &t, B));
    }
}
