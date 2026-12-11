//! Rung 2b. The car-july rig as the training physics. Same grid as
//! [`crate::rapier`], but the vehicle is the real joints-based car from
//! `~/code/car-july` (ported forward to upstream rapier 0.36 in
//! [`crate::jcar`]): sprung wheel
//! bodies on suspension/steering/motor joints, a slip-angle tire model,
//! power-limited AWD drivetrain. The physics the deployment target runs,
//! not a 2D-plane approximation of it.
//!
//! The track raster builds real colliders: row-run slabs per surface for
//! the floor, boxes on every wall cell (so corridor walls stop the chassis
//! instead of being a courtesy raster check), tilted slabs for ramps, a
//! pit floor far below. Grid semantics (`cell_of`/`walk`/`off_road` over
//! the raster) are unchanged. The corridor is still the truth, the walls
//! just physically enforce it now.
//!
//! The world is 2 m/cell ([`JULY_CELL_M`]): the rig is ~1.8 m long, so
//! doubling the crate's 1 m cells restores the corridor/car size ratio
//! the policies were shaped around. A control tick is 12 frames at the
//! rig's native 120 Hz. The same 0.1 s tick the ray model runs.

use crate::jcar::{self, Car};
use crate::rapier::Pose2;
use crate::sim::{walk, Walk};
use crate::track::{grip, Track, PIT, RAMP, WALL};
#[cfg(test)]
use crate::track::FINISH;
use rapier3d::prelude::*;

/// Metres per grid cell. Wider corridors for the full-size rig.
pub const JULY_CELL_M: f32 = 2.0;
/// Rig's native step (matches `jcar::PHYSICS_STEP_DT`).
pub const JULY_DT: f32 = 1.0 / 120.0;
/// Physics frames per 0.1 s control tick.
pub const JULY_FRAMES: u32 = 12;
/// Settle frames after spawn. The car drops onto its springs.
const SETTLE: u32 = 60;
/// Physical wall height (m). Enough that a launched car can't skim over.
const WALL_H: f32 = 1.6;
/// Ramp lip height and pit depth, scaled to the cell size.
const RAMP_H: f32 = 1.2;
const PIT_DEPTH: f32 = 6.0;
/// Throttle scale, `jcar`'s reference drive strength.
const DRIVE_STRENGTH: f32 = 3.0;
/// Rough straight-line figures for the planner bound (engine torque /
/// wheel radius / rig mass ≈ 9.5 m/s²; motor overspeed caps ~40 m/s).
pub const JULY_ACCEL: f32 = 9.5;
pub const JULY_TOP: f32 = 40.0;

/// A cloned physics world holding the car rig. The analog of the ray
/// model's cloned `RigidBodySet` bundle. `PhysicsWorld` has no `Clone`
/// impl upstream, but every set inside it has one, so this is a
/// field-wise clone.
pub struct JulyState {
    pub world: PhysicsWorld,
    pub car: Car,
}

impl Clone for JulyState {
    fn clone(&self) -> Self {
        let w = &self.world;
        JulyState {
            world: PhysicsWorld {
                gravity: w.gravity,
                integration_parameters: w.integration_parameters,
                // Not Clone: they're config + perf counters only, so
                // fresh ones step identically.
                physics_pipeline: PhysicsPipeline::new(),
                collision_pipeline: CollisionPipeline::new(),
                islands: w.islands.clone(),
                broad_phase: w.broad_phase.clone(),
                narrow_phase: w.narrow_phase.clone(),
                bodies: w.bodies.clone(),
                colliders: w.colliders.clone(),
                impulse_joints: w.impulse_joints.clone(),
                multibody_joints: w.multibody_joints.clone(),
                // No soft bodies on the july track, the set's empty; a
                // clone keeps the field honest anyway.
                soft_bodies: w.soft_bodies.clone(),
                ccd_solver: w.ccd_solver.clone(),
            },
            car: self.car.clone(),
        }
    }
}

fn new_world() -> PhysicsWorld {
    let mut world = PhysicsWorld::new();
    // Wheel tire force comes from `jcar`'s slip model; the Stribeck
    // stiction peak is reapplied per-pair by `jcar::StribeckFriction`
    // (see `step` calls), upstream 0.36 has no `FrictionModel::Stribeck`.
    // Coulomb picks the same one-constraint-per-contact solve the fork's
    // Stribeck branch used; the other params are pinned to the fork's
    // 0.34-era values the rig was tuned on.
    world.integration_parameters = jcar::rig_integration_parameters();
    world.integration_parameters.friction_model = FrictionModel::Coulomb;
    world.integration_parameters.dt = JULY_DT;
    world
}

/// Track geometry as real colliders: a floor slab per row-run of one
/// surface value (per-cell friction = `grip` of that surface), a pit
/// floor below everything, tilted slabs for ramps, and wall boxes on
/// `#` cells. The corridor physically contains the car now.
fn ground(t: &Track, m: f32, world: &mut PhysicsWorld) {
    let solid = |x: i32, y: i32| !matches!(t.at(x, y), PIT | RAMP);
    for y in 0..t.h {
        let mut x = 0;
        while x < t.w {
            if !solid(x, y) {
                x += 1;
                continue;
            }
            let x0 = x;
            while x < t.w && solid(x, y) && t.at(x, y) == t.at(x0, y) {
                x += 1;
            }
            let half = (x - x0) as f32 * m / 2.0;
            world.insert_collider(
                ColliderBuilder::cuboid(half, 0.1, m / 2.0)
                    .translation(Vector::new(
                        x0 as f32 * m + half,
                        -0.1,
                        (y as f32 + 0.5) * m,
                    ))
                    .friction(grip(t.at(x0, y))),
                None,
            );
        }
    }
    // Wall boxes: one cuboid per contiguous wall run, sitting on the slab.
    for y in 0..t.h {
        let mut x = 0;
        while x < t.w {
            if t.at(x, y) != WALL {
                x += 1;
                continue;
            }
            let x0 = x;
            while x < t.w && t.at(x, y) == WALL {
                x += 1;
            }
            let half = (x - x0) as f32 * m / 2.0;
            world.insert_collider(
                ColliderBuilder::cuboid(half, WALL_H / 2.0, m / 2.0)
                    .translation(Vector::new(x0 as f32 * m + half, WALL_H / 2.0, (y as f32 + 0.5) * m))
                    .friction(0.3),
                None,
            );
        }
    }
    let (w, h) = (t.w as f32 * m, t.h as f32 * m);
    world.insert_collider(
        ColliderBuilder::cuboid(w / 2.0, 0.1, h / 2.0)
            .translation(Vector::new(w / 2.0, -PIT_DEPTH, h / 2.0)),
        None,
    );
    // Ramps: connected component of RAMP cells → one tilted slab per
    // component, pitched toward the mean direction of adjacent PIT cells
    // (same construction as the ray model's `ground`).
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
            let (mut s0, mut s1, mut q0, mut q1) =
                (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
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
            world.insert_collider(
                ColliderBuilder::cuboid(len / 2.0 / pitch.cos(), 0.1, (q1 - q0) * m / 2.0)
                    .position(Pose::from_parts(
                        Vector::new(mx * m, RAMP_H / 2.0 - 0.1 / pitch.cos(), my * m),
                        rot,
                    )),
                None,
            );
        }
    }
}

impl JulyState {
    fn chassis(&self) -> &RigidBody {
        &self.world.bodies[self.car.body_handle]
    }

    /// Chassis pose in the plane convention: grid x → world x, grid y →
    /// world z, `heading` = atan2 of the rig's forward axis in that plane.
    pub fn pose(&self) -> Pose2 {
        let b = self.chassis();
        let p = b.translation();
        let f = self.car.forward(&self.world);
        Pose2 {
            x: p.x,
            z: p.z,
            heading: f.z.atan2(f.x),
            speed: b.linvel().length(),
        }
    }

    /// Body-frame (forward, lateral) velocity and yaw rate, same
    /// convention as the ray model (`v·forward`, `v·side`, `angvel.y`).
    /// The rig's body axes are Z = forward, X = side.
    pub fn motion(&self) -> (f32, f32, f32) {
        let b = self.chassis();
        let r = *b.rotation();
        let v = b.linvel();
        (v.dot(r * Vector::Z), v.dot(r * Vector::X), b.angvel().y)
    }
}

/// Spawn the rig mid-track at `cell` facing `heading`, on a freshly built
/// world. The analog of `Rapier::start_at`.
pub fn start_at(t: &Track, m: f32, cell: (i32, i32), heading: f32) -> JulyState {
    let mut world = new_world();
    ground(t, m, &mut world);
    let (sx, sy) = cell;
    let pos = Vector::new(
        (sx as f32 + 0.5) * m,
        Car::ride_height(jcar::WHEEL_RADIUS_DEFAULT) + 0.1,
        (sy as f32 + 0.5) * m,
    );
    let facing = Vector::new(heading.cos(), 0.0, heading.sin());
    let car = jcar::spawn(
        &mut world,
        pos,
        facing,
        jcar::CAR_GROUP,
        jcar::CarSpawnTuning::default(),
    );
    let mut s = JulyState { world, car };
    for _ in 0..SETTLE {
        s.world.step_with_events(&jcar::StribeckFriction, &());
    }
    s
}

/// Below the ground: over a pit, upside-down is caught by `off_road`'s
/// roll check, this is "fell off the slab / into the pit".
pub fn fell(s: &JulyState) -> bool {
    s.chassis().translation().y < -0.2
}

/// Crash check, same idea as the ray model: chassis rolled over, or a
/// body corner over a wall cell (the physical wall is the stopper; this
/// catches a straddle the box would let overhang).
pub fn off_road(t: &Track, m: f32, s: &JulyState) -> bool {
    let b = s.chassis();
    let r = *b.rotation();
    let p = b.translation();
    if (r * Vector::Y).y < 0.3 {
        return true;
    }
    // Rig axes: X = half-width, Z = half-length (forward).
    const HX: f32 = 0.65;
    const HZ: f32 = 0.9;
    [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)]
        .iter()
        .any(|&(a, c)| {
            let w = p + r * Vector::new(a * HX, 0.0, c * HZ);
            let (x, y) = cell_of(m, w.x, w.z);
            t.at(x, y) == WALL
        })
}

fn cell_of(m: f32, x: f32, z: f32) -> (i32, i32) {
    ((x / m).floor() as i32, (z / m).floor() as i32)
}

/// One 120 Hz physics frame: apply controls at the rig's own rate
/// (its steering ramp and tire filters assume it), step, then run the
/// same raster walk/crash semantics the ray model uses. `pedal` > 0
/// throttles, < 0 brakes/reverses. The rig's `thrust` is negative-forward
/// (the game maps ArrowUp → thrust −1, ArrowDown → +1: down brakes a
/// moving car and reverses a stopped one, so `-pedal` IS the pedal).
/// `cell` is the caller's last-known raster cell. The walk needs the
/// segment endpoints, and the wasm driver steps one frame at a time.
pub fn frame(
    t: &Track,
    m: f32,
    s: &mut JulyState,
    steer: f32,
    pedal: f32,
    cell: &mut (i32, i32),
) -> Walk {
    s.car.apply_controls(
        &mut s.world,
        -pedal.clamp(-1.0, 1.0) * DRIVE_STRENGTH,
        steer.clamp(-1.0, 1.0),
        1.0,
        false,
        JULY_DT,
        jcar::CarSetup::default(),
        jcar::TireCurveParams::default(),
        jcar::PowerDeliveryParams::default(),
    );
    s.world.step_with_events(&jcar::StribeckFriction, &());
    if off_road(t, m, s) {
        return Walk::Crash;
    }
    let p = s.pose();
    let c = cell_of(m, p.x, p.z);
    if c != *cell {
        match walk(t, cell.0, cell.1, c.0, c.1) {
            Walk::Clear => *cell = c,
            end => return end,
        }
    }
    Walk::Clear
}

/// One 0.1 s input tick: [`JULY_FRAMES`] 120 Hz frames with the controls
/// held. The same control cadence the ray model's tick uses.
pub fn advance(t: &Track, m: f32, s: &mut JulyState, steer: f32, pedal: f32) -> Walk {
    let mut cell = {
        let p = s.pose();
        cell_of(m, p.x, p.z)
    };
    for _ in 0..JULY_FRAMES {
        match frame(t, m, s, steer, pedal, &mut cell) {
            Walk::Clear => {}
            end => return end,
        }
    }
    Walk::Clear
}

/// Position in grid cells (Env uses this for field/lidar lookup).
pub fn pos(m: f32, s: &JulyState) -> (f32, f32) {
    let p = s.pose();
    (p.x / m, p.z / m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::Track;

    /// Flat open slab: spawn, throttle for 1.5 s, expect real progress
    /// and no crash, the "does the vendored rig even run" spike.
    #[test]
    fn drives_forward() {
        let w = "#".repeat(62);
        let road = format!("#{}#", ".".repeat(60));
        let t = Track::parse(&format!(
            "{w}\n{road}\n#....@{road_dots}#\n{road}\n{road}\n{w}",
            road_dots = ".".repeat(54)
        ))
        .unwrap();
        let mut s = start_at(&t, JULY_CELL_M, (5, 2), 0.0);
        for _ in 0..20 {
            advance(&t, JULY_CELL_M, &mut s, 0.0, 1.0);
        }
        let p = s.pose();
        let (fwd, _lat, _yrate) = s.motion();
        assert!(p.x > 22.0, "car should have driven +x, got {:?}", p);
        assert!(fwd > 8.0, "should be moving forward, got {}", fwd);
        assert!(!fell(&s));
    }

    /// steer=+0.5 while driving forward, pins the sign: steer+ turns
    /// toward the rig's +X side, which is the lat axis `motion` reports
    /// (v·R·X), matching the ray model's "steer+ goes toward +lat".
    /// In heading terms that's h decreasing, verified −0.47 rad.
    #[test]
    fn steering_direction() {
        let w = "#".repeat(62);
        let road = format!("#{}#", ".".repeat(60));
        let t = Track::parse(&format!(
            "{w}\n{road}\n{road}\n{road}\n#....@{road_dots}#\n{road}\n{road}\n{road}\n{w}",
            road_dots = ".".repeat(54)
        ))
        .unwrap();
        let mut s = start_at(&t, JULY_CELL_M, (5, 4), 0.0);
        for _ in 0..10 {
            advance(&t, JULY_CELL_M, &mut s, 0.5, 0.8);
        }
        let h = s.pose().heading;
        assert!(h < -0.05, "steer+ should veer toward +X side (h−), got {}", h);
    }

    /// Greedy field-follower: steer toward the lowest-dist neighbor,
    /// throttle on straights, lift in turns. Not fast, the point is
    /// that the generated 3D world is *drivable end to end*: physical
    /// walls contain the car, the walk detects the finish, ramps/pits
    /// are real geometry.
    fn follow(t: &Track, s: &mut JulyState, ticks: usize) -> (Walk, u32) {
        let dist = t.dist_to_finish();
        let m = JULY_CELL_M;
        let mut best_rem = u32::MAX;
        // Raster ray-march: metres of clear road ahead at `h + a`.
        let probe = |x: f32, z: f32, h: f32| -> f32 {
            let (dx, dz) = (h.cos(), h.sin());
            let mut d = 0.0;
            while d < 12.0 {
                d += 0.5;
                let (cx, cy) = cell_of(m, x + dx * d, z + dz * d);
                if matches!(t.at(cx, cy), WALL | PIT) {
                    break;
                }
            }
            d
        };
        let mut last = Walk::Clear;
        let mut pinned = 0;
        let mut unpin = 0;
        for _i in 0..ticks {
            let p = s.pose();
            let (cx, cy) = cell_of(m, p.x, p.z);
            if t.at(cx, cy) != WALL {
                best_rem = best_rem.min(dist[t.idx(cx, cy)]);
            }
            // Aim ~2 cells ahead along the descent: the best non-wall
            // cell in the ring at Chebyshev distance 2-3, aiming at the
            // immediate neighbor cuts every corner into the wall.
            let mut best = (u32::MAX, cx, cy);
            for dy in -3..=3i32 {
                for dx in -3..=3i32 {
                    if dx.abs().max(dy.abs()) < 2 {
                        continue;
                    }
                    let (x, y) = (cx + dx, cy + dy);
                    let c = t.at(x, y);
                    if c == WALL || c == PIT {
                        continue;
                    }
                    let d = dist[t.idx(x, y)];
                    if d < best.0 {
                        best = (d, x, y);
                    }
                }
            }
            let want = (best.2 as f32 + 0.5 - p.z / m)
                .atan2(best.1 as f32 + 0.5 - p.x / m);
            let mut err = want - p.heading;
            while err > std::f32::consts::PI {
                err -= std::f32::consts::TAU;
            }
            while err < -std::f32::consts::PI {
                err += std::f32::consts::TAU;
            }
            // Wall probes: room at ±40° and dead ahead. steer+ veers
            // toward the −h side, so more room at +h means steer −.
            let dl = probe(p.x, p.z, p.heading + 0.7);
            let dc = probe(p.x, p.z, p.heading);
            let dr = probe(p.x, p.z, p.heading - 0.7);
            let mut steer = (-(err / 0.7) - 0.18 * (dl - dr) / 12.0).clamp(-1.0, 1.0);
            let sp = s.motion().0;
            if sp.abs() < 0.6 && dc < 3.5 {
                pinned += 1;
            } else if pinned > 0 && unpin <= 0 {
                pinned = 0;
            }
            if pinned > 4 && unpin <= 0 {
                unpin = 16;
                pinned = 0;
            }
            // Nose into a wall at a dead stop: reverse out for a fixed
            // stretch, steering the *opposite* way, backing flips the
            // steering's effect on the nose, which swings it off the wall.
            let pedal = if unpin > 0 {
                unpin -= 1;
                steer = (err / 0.7).clamp(-1.0, 1.0);
                -1.0
            } else if sp < 1.0 {
                1.0
            } else if dc < 4.0 || (err.abs() > 1.0 && sp > 4.0) {
                -0.8
            } else if err.abs() > 0.3 || dc < 9.0 || sp > 6.0 {
                0.3
            } else {
                0.8
            };
            last = advance(t, JULY_CELL_M, s, steer, pedal);
            if std::env::var("TRACE").is_ok() && _i % 10 == 0 {
                eprintln!(
                    "t{} cell({},{}) p({:.1},{:.1},{:.2}) h{:.2} sp{:.1} st{:.2} pd{:.1} dc{:.0}",
                    _i, cx, cy, p.x, p.z,
                    s.chassis().translation().y, p.heading, s.motion().0, steer, pedal, dc
                );
            }
            if last != Walk::Clear || fell(s) {
                break;
            }
        }
        (last, best_rem)
    }

    /// End-to-end on a generated analog: a hand-painted rectangular ring
    /// (walls → physical colliders), start at one end of the ring, finish
    /// at the other, the follower must run the corridor and cross `F`.
    #[test]
    fn laps_a_simple_ring() {
        // 24×14 ring, corridor ~4 cells: east leg north→south on x=20-22,
        // west leg south→north on x=1-4, top y=1-3, bottom y=10-12.
        // Start south end of west leg; F caps the north end of it.
        let w = 24;
        let h = 14;
        let mut cells = vec![WALL; w * h];
        for y in 1..4 {
            for x in 1..23 {
                cells[y * w + x] = crate::track::ROAD;
            }
        }
        for y in 10..13 {
            for x in 1..23 {
                cells[y * w + x] = crate::track::ROAD;
            }
        }
        for y in 4..10 {
            for x in 1..5 {
                cells[y * w + x] = crate::track::ROAD;
            }
            for x in 19..23 {
                cells[y * w + x] = crate::track::ROAD;
            }
        }
        // Finish caps the north end of the EAST leg, from the west
        // leg's south end the follower must run north, turn east along
        // the top corridor, then turn south and cross F.
        cells[4 * w + 20] = FINISH;
        cells[4 * w + 21] = FINISH;
        let t = Track::from_parts(w as i32, h as i32, cells, vec![], (3, 11));
        let mut s = start_at(&t, JULY_CELL_M, t.start, -std::f32::consts::FRAC_PI_2);
        let (w, _) = follow(&t, &mut s, 600);
        assert_eq!(w, Walk::Finish, "field-follower should lap the ring: {w:?}");
    }

    /// The real trained track builds + drives on the rig: spawn on
    /// `apron`, run the field follower, assert it makes real progress
    /// around the course (a crude follower needn't finish, but the
    /// analog must be drivable and the walls must contain it).
    #[test]
    fn apron_world_drives() {
        let t = crate::course::build_named("apron").unwrap().unwrap();
        let dist = t.dist_to_finish();
        let mut s = start_at(&t, JULY_CELL_M, t.start, 0.0);
        let d0 = {
            let p = s.pose();
            let (cx, cy) = cell_of(JULY_CELL_M, p.x, p.z);
            dist[t.idx(cx, cy)]
        };
        let (w, best_rem) = follow(&t, &mut s, 600);
        assert!(
            w == Walk::Finish || best_rem < d0.saturating_sub(20),
            "follower should progress around apron: walked {w:?}, rem {best_rem} from {d0}"
        );
    }
}
