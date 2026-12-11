//! `use squish`. Rapier 2D soft bodies inside a `use game` session.
//!
//! ```lina
//! use game;
//! use squish;
//!
//! let ship = squish::body([[0.0px, -20.0px], [14.0px, 16.0px], [-14.0px, 16.0px]], 8.0px);
//! while !game::quitting() {
//!     let inp = game::input();
//!     if inp.held.contains(Key::W) { squish::kick(ship, squish::dir(ship) * 4.0); }
//!     squish::step();
//!     squish::draw("ship", ship);
//!     game::yield_frame();
//! }
//! ```
//!
//! The world lives in the VM's [`SquishIo`] fixture. Plain Rust data like
//! `GameIo`, lazily created, zero gravity until `squish::gravity` says
//! otherwise, and serialized into `GameSnap` checkpoints by `snapshot`/
//! `restore`. Bodies are `i64` ids over `SoftBodyHandle`s so a torn-off
//! piece is just a new id the script tracks itself; `squish::draw` turns a
//! body's live triangle mesh into a `squish` opaque prim the host renders
//! with the named sprite's baked bitmap stretched over it. User-drawn
//! art deforms with the body.
//!
//! The vendored crate is the car-july `deps/rapier` fork (the same tree
//! the `rapier_wasm2d` bindings build from) with `fem` for the
//! implicit-Euler solver and `serde-serialize` for the checkpoints.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;

use lina::{native, LinaStruct};
use lina::vm::conversion::Raisable;
use lina::vm::{api::Api, Ctx, Px};
use rapier2d::prelude::*;

use crate::game::Vec2;
use crate::DrawPrim;

/// Per-VM physics fixture. Same lazy, type-keyed slot `GameIo` uses.
/// `NEEDS_TRACE = false` falls out of the blanket impl: no `Gc` handles
/// inside.
#[derive(Default)]
pub(crate) struct SquishIo {
    world: RefCell<PhysicsWorld>,
    bodies: RefCell<HashMap<i64, BodyRec>>,
    /// Static colliders from `squish::wall`, same id space as bodies.
    walls: RefCell<HashMap<i64, ColliderHandle>>,
    next: Cell<i64>,
    armed: Cell<bool>,
    /// The rigid layer: `squish::disc`/`block` bodies, grips, and the
    /// contact bookkeeping `squish::hits` drains.
    rigid: RefCell<RigidLayer>,
    /// The tanks the program is not in now, by id. The fields above are
    /// the tank it is in. Ids of bodies come from the one `next`
    /// counter, so an id from another tank names nothing here.
    parked: RefCell<BTreeMap<i64, Tank>>,
    /// The tank the program is in. 0 is the one it starts in.
    tank: Cell<i64>,
    /// The last tank id handed out.
    last_tank: Cell<i64>,
}

/// A physics world of its own, with its bodies, walls and rigid layer.
/// Bodies in one tank never meet bodies in another.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Tank {
    world: PhysicsWorld,
    bodies: HashMap<i64, BodyRec>,
    walls: HashMap<i64, ColliderHandle>,
    rigid: RigidLayer,
    armed: bool,
}

/// A body's spawn-time frame. Everything the sprite uv mapping needs
/// that survives a cut. Pieces inherit their parent's.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct BodyRec {
    handle: SoftBodyHandle,
    /// `[min_x, min_y, max_x, max_y]` of the rest particle cloud, the
    /// uv domain `squish::draw` normalizes against.
    rest_box: [f64; 4],
    /// Rest centroid, `initial_rest_position` is relative to it.
    com0: [f64; 2],
    /// Index of the rest-farthest particle, `squish::dir`'s nose.
    nose: u32,
    /// The nose's com-relative rest direction, unit length: `squish::dir`
    /// rotates it by the body's fitted rotation so a dented tip particle
    /// can't drag the heading. Absent in old snapshots. `[0,0]` reads
    /// as "unset" and `dir` falls back to tracking the particle.
    #[serde(default)]
    nose_dir: [f64; 2],
}

/// Serialized fixture. `Game::snapshot`/`restore` round-trips it as a
/// `(world, bodies, walls, next)` tuple: `PhysicsWorld` isn't `Clone`,
/// so the payload is the world itself rather than a cloned snapshot
/// struct. The walls map re-keys the world's `ColliderHandle`s to ids.
type SquishSnap = (
    PhysicsWorld,
    HashMap<i64, BodyRec>,
    HashMap<i64, ColliderHandle>,
    i64,
    RigidLayer,
    BTreeMap<i64, Tank>,
    (i64, i64, bool),
);

fn sio<'gc>(ctx: Ctx<'gc>) -> &'gc SquishIo {
    ctx.fixture::<SquishIo>()
}

// r[impl squish.speed]
/// The fastest any body moves, px/s. See `world`.
const MAX_SPEED: Real = 3000.0;

/// The default world the fixture arms on first touch: zero gravity, a
/// fixed 1/60 step (a `use game` frame), substeps the soft solver likes.
fn world<'gc>(ctx: Ctx<'gc>) -> std::cell::RefMut<'gc, PhysicsWorld> {
    let io = sio(ctx);
    if !io.armed.replace(true) {
        let mut w = io.world.borrow_mut();
        w.gravity = Vector::new(0.0, 0.0);
        w.integration_parameters.dt = 1.0 / 60.0;
        w.integration_parameters.num_solver_iterations = 4;
        // Rapier caps speed at 400 length units a second, sized for a
        // world in metres. This world is in px: 400 px/s is slower than
        // a ball falls in half a second, and a thrown or carried body
        // hit the cap. 3000 px/s is 50 px a frame.
        w.integration_parameters.normalized_max_linear_velocity = MAX_SPEED;
        return w;
    }
    io.world.borrow_mut()
}

/// A live body's handle; `None` after `squish::drop` (or for an id the
/// program never spawned). Queries treat that as "not there" rather
/// than faulting the frame.
fn handle_of(ctx: Ctx, id: i64) -> Option<SoftBodyHandle> {
    sio(ctx).bodies.borrow().get(&id).map(|r| r.handle)
}

fn rec_of(ctx: Ctx, id: i64) -> Option<BodyRec> {
    sio(ctx).bodies.borrow().get(&id).cloned()
}

/// Volumetric-fill an outline: `pts` are the boundary loop in world
/// coords, `cell` the target element size parry's Delaunay refinement
/// aims for. `young` overrides the material's Young's modulus. The
/// squish dial (defaults ship-firm; low reads as jelly).
fn spawn(
    ctx: Ctx,
    pts: Vec<Vector>,
    cell: Real,
    young: Option<f64>,
    nose_pt: Option<Vector>,
) -> Result<i64, String> {
    if pts.len() < 3 {
        return Err(format!(
            "squish: a body needs ≥3 outline points (got {})",
            pts.len()
        ));
    }
    let n = pts.len() as u32;
    let loop_idx: Vec<[u32; 2]> = (0..n).map(|i| [i, (i + 1) % n]).collect();
    let mut builder = SoftBodyBuilder::volumetric(&pts, &loop_idx, cell)
        .ok_or_else(|| "squish: outline could not be filled".to_string())?;
    let mut material = builder.material;
    if let Some(y) = young {
        material.young_modulus = y as Real;
    }
    builder.material = material;
    builder.volume_preservation = true;
    builder.self_contacts = true;
    builder.solver = SoftBodySolver::Fem;
    builder.cell_model = SoftBodyCellModel::NeoHookean;
    let mut w = world(ctx);
    let handle = w.insert_soft_body(builder);
    let sb = &w.soft_bodies[handle];
    let rec = rec_for(sb, handle, nose_pt);
    let io = sio(ctx);
    let id = io.next.replace(io.next.get() + 1) + 1;
    io.bodies.borrow_mut().insert(id, rec);
    Ok(id)
}

fn rec_for(sb: &SoftBody, handle: SoftBodyHandle, nose_pt: Option<Vector>) -> BodyRec {
    let n = sb.num_particles();
    let mut com = Vector::new(0.0, 0.0);
    for i in 0..n {
        com += sb.particle_position(i);
    }
    com /= n.max(1) as Real;
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    let mut nose = 0usize;
    // `Some(tip)` candidates are negated distances, a `0.0` seed would
    // let nothing beat it and pin the nose on particle 0.
    let mut nose_d = f64::NEG_INFINITY;
    for i in 0..n {
        let p = sb.particle_position(i);
        b[0] = b[0].min(p.x as f64);
        b[1] = b[1].min(p.y as f64);
        b[2] = b[2].max(p.x as f64);
        b[3] = b[3].max(p.y as f64);
        let d = match nose_pt {
            // Nearest particle to the marked outline point, particle
            // order isn't the outline's, so identity goes by position.
            Some(tip) => -(p - tip).length() as f64,
            // Default: the rest-farthest vertex reads as the nose.
            None => (p - com).length() as f64,
        };
        if d > nose_d {
            nose_d = d;
            nose = i;
        }
    }
    // The rest positions live in their own canonical frame, the nose
    // direction must too, or `dir`'s fitted rotation lands on the wrong
    // basis.
    let mut rest_com = Vector::new(0.0, 0.0);
    for p in sb.particles() {
        rest_com += p.initial_rest_position();
    }
    rest_com /= n.max(1) as Real;
    let nd = sb.particles()[nose].initial_rest_position() - rest_com;
    let nl = (nd.length() as f64).max(1e-6) as Real;
    BodyRec {
        handle,
        rest_box: b,
        com0: [com.x as f64, com.y as f64],
        nose: nose as u32,
        nose_dir: [(nd.x / nl) as f64, (nd.y / nl) as f64],
    }
}

/// `squish::gravity(x, y)`. The world starts weightless; call once to
/// weigh it. Units are field px/s² like the rest of `use game`.
#[native]
#[effects(doc)]
fn gravity<'gc>(ctx: Ctx<'gc>, x: f64, y: f64) {
    world(ctx).gravity = Vector::new(x as Real, y as Real);
}

/// `squish::body(pts, cell, young?, nose?)` → body id. Volumetric soft
/// body filled inside the `pts` loop (world px). `cell` is the element
/// size (px): smaller is denser, bendier and pricier, 6–12 px reads
/// well at game scale. `young` is the stiffness dial in Pa, default
/// 1e4; jelly is ~1e2. `nose` picks the outline vertex `squish::dir`
/// tracks (default: the rest-farthest point).
#[native]
#[effects(doc)]
#[must_use]
fn body<'gc>(
    ctx: Ctx<'gc>,
    pts: Vec<Vec2>,
    cell: Px,
    young: Option<f64>,
    nose: Option<f64>,
) -> Raisable<i64> {
    let pts: Vec<Vector> = pts
        .into_iter()
        .map(|p| Vector::new(p.x as Real, p.y as Real))
        .collect();
    let nose_pt = nose.and_then(|i| pts.get(i as usize).copied());
    match spawn(ctx, pts, cell.0 as Real, young, nose_pt) {
        Ok(id) => Raisable::Ok(id),
        Err(e) => Raisable::Raised(e),
    }
}

/// `squish::ball(cx, cy, r, segs, cell, young?)` → body id. The disc
/// special case of `squish::body`: an `segs`-sided blob centered at
/// (cx, cy).
#[native]
#[effects(doc)]
#[must_use]
fn ball<'gc>(
    ctx: Ctx<'gc>,
    cx: Px,
    cy: Px,
    r: Px,
    segs: f64,
    cell: Px,
    young: Option<f64>,
) -> Raisable<i64> {
    let n = (segs as usize).max(3);
    let pts = (0..n)
        .map(|i| {
            let a = i as Real / n as Real * std::f32::consts::TAU;
            Vector::new(
                (cx.0 + a.cos() as f64 * r.0) as Real,
                (cy.0 + a.sin() as f64 * r.0) as Real,
            )
        })
        .collect();
    match spawn(ctx, pts, cell.0 as Real, young, None) {
        Ok(id) => Raisable::Ok(id),
        Err(e) => Raisable::Raised(e),
    }
}

/// `squish::drop(id)`. Remove a body. Pieces torn off it live on as
/// their own ids.
#[native]
#[effects(doc)]
#[consumes(id)]
fn drop<'gc>(ctx: Ctx<'gc>, id: i64) {
    let io = sio(ctx);
    if let Some(rec) = io.bodies.borrow_mut().remove(&(id)) {
        io.world.borrow_mut().remove_soft_body(rec.handle);
    }
    let mut rg = io.rigid.borrow_mut();
    if let Some(h) = rg.rigids.remove(&(id)) {
        io.world.borrow_mut().remove_body(h);
    }
    // A grip on a dropped body has nothing left to pull.
    rg.grips.retain(|_, h| h.body != id);
}

/// `squish::wall(pts, friction?, bounce?)` → wall id. A fixed polyline
/// collider through `pts` (world px): level geometry a soft body can
/// land on, slide along or get funneled by. `friction` is the surface
/// grip (rapier's default is 0.5), `bounce` its restitution. Draw the
/// path yourself with `game::path` or an ink trace; the wall is
/// collision, not paint.
#[native]
#[effects(doc)]
#[must_use]
fn wall<'gc>(
    ctx: Ctx<'gc>,
    pts: Vec<Vec2>,
    friction: Option<f64>,
    bounce: Option<f64>,
) -> Raisable<i64> {
    if pts.len() < 2 {
        return Raisable::Raised(format!(
            "squish: a wall needs ≥2 points (got {})",
            pts.len()
        ));
    }
    let verts: Vec<Vector> = pts
        .into_iter()
        .map(|p| Vector::new(p.x as Real, p.y as Real))
        .collect();
    let mut b = ColliderBuilder::polyline(verts, None);
    if let Some(f) = friction {
        b = b.friction(f as Real);
    }
    if let Some(r) = bounce {
        b = b.restitution(r as Real);
    }
    let mut w = world(ctx);
    let h = w.insert_collider(b, None);
    let io = sio(ctx);
    let id = io.next.replace(io.next.get() + 1) + 1;
    io.walls.borrow_mut().insert(id, h);
    Raisable::Ok(id)
}

/// `squish::unwall(id)`. Remove a wall collider.
#[native]
#[effects(doc)]
#[consumes(id)]
fn unwall<'gc>(ctx: Ctx<'gc>, id: i64) {
    if let Some(h) = sio(ctx).walls.borrow_mut().remove(&(id)) {
        sio(ctx).world.borrow_mut().remove_collider(h);
    }
}

/// `squish::touch(id, x, y, r)`. Whether any of the body's particles
/// sits within `r` px of the point. A point sensor: port sockets, goal
/// regions and "did the value reach the throat" are this query, not a
/// collider pair.
#[native]
#[effects(doc)]
#[must_use]
fn touch<'gc>(ctx: Ctx<'gc>, id: i64, x: Px, y: Px, r: Px) -> bool {
    let Some(h) = handle_of(ctx, id) else {
        return false;
    };
    let w = world(ctx);
    let sb = &w.soft_bodies[h];
    let q = Vector::new(x.0 as Real, y.0 as Real);
    let r2 = (r.0 * r.0) as Real;
    for i in 0..sb.num_particles() {
        if (sb.particle_position(i) - q).length_squared() <= r2 {
            return true;
        }
    }
    false
}

/// `squish::step()`. Advance the world one 1/60s frame.
#[native]
#[effects(doc)]
fn step<'gc>(ctx: Ctx<'gc>) {
    let io = sio(ctx);
    let mut w = world(ctx);
    let mut rg = io.rigid.borrow_mut();
    let bodies = io.bodies.borrow();
    apply_grips(&mut w, &bodies, &rg);
    let sink = HitSink::default();
    w.step_with_events(&(), &sink);
    collect_hits(&w, &bodies, &io.walls.borrow(), &mut rg, sink);
}

/// `squish::pos(id)`. Center of mass; `(0, 0)` for a dead id.
#[native]
#[effects(doc)]
fn pos<'gc>(ctx: Ctx<'gc>, id: i64) -> Vec2 {
    if let Some(h) = rigid_of(ctx, id) {
        let t = world(ctx).bodies[h].translation();
        return Vec2 {
            x: t.x as f64,
            y: t.y as f64,
        };
    }
    let Some(h) = handle_of(ctx, id) else {
        return Vec2::default();
    };
    let w = world(ctx);
    let c = w.soft_bodies[h].center_of_mass();
    Vec2 {
        x: c.x as f64,
        y: c.y as f64,
    }
}

/// `squish::vel(id)` (mean particle velocity (the drift the body is
/// carrying) deformation wiggle is averaged out).
#[native]
#[effects(doc)]
fn vel<'gc>(ctx: Ctx<'gc>, id: i64) -> Vec2 {
    if let Some(h) = rigid_of(ctx, id) {
        let v = world(ctx).bodies[h].linvel();
        return Vec2 {
            x: v.x as f64,
            y: v.y as f64,
        };
    }
    let Some(h) = handle_of(ctx, id) else {
        return Vec2::default();
    };
    let w = world(ctx);
    let sb = &w.soft_bodies[h];
    let mut v = Vector::new(0.0, 0.0);
    let n = sb.num_particles();
    for i in 0..n {
        v += sb.particle_velocity(i);
    }
    v /= n.max(1) as Real;
    Vec2 {
        x: v.x as f64,
        y: v.y as f64,
    }
}

/// `squish::push(id, vx, vy)`. Set the drift velocity outright (adds
/// the uniform Δv that brings the mean to (vx, vy)).
#[native]
#[effects(doc)]
fn push<'gc>(ctx: Ctx<'gc>, id: i64, vx: f64, vy: f64) {
    if let Some(h) = rigid_of(ctx, id) {
        world(ctx).bodies[h].set_linvel(Vector::new(vx as Real, vy as Real), true);
        return;
    }
    let Some(h) = handle_of(ctx, id) else {
        return;
    };
    let mut w = world(ctx);
    let sb = &mut w.soft_bodies[h];
    let n = sb.num_particles();
    let mut v = Vector::new(0.0, 0.0);
    for i in 0..n {
        v += sb.particle_velocity(i);
    }
    v /= n.max(1) as Real;
    let dv = Vector::new(vx as Real, vy as Real) - v;
    sb.apply_impulse(dv, true);
}

/// `squish::kick(id, ix, iy)`. A uniform velocity bump at the body's
/// center (impulse as Δv per particle).
#[native]
#[effects(doc)]
fn kick<'gc>(ctx: Ctx<'gc>, id: i64, ix: f64, iy: f64) {
    if let Some(h) = rigid_of(ctx, id) {
        // Velocity space like the soft path: Δv, not a mass-scaled impulse.
        let mut w = world(ctx);
        let rb = &mut w.bodies[h];
        let v = rb.linvel() + Vector::new(ix as Real, iy as Real);
        rb.set_linvel(v, true);
        return;
    }
    let Some(h) = handle_of(ctx, id) else {
        return;
    };
    let mut w = world(ctx);
    w.soft_bodies[h].apply_impulse(Vector::new(ix as Real, iy as Real), true);
}

/// `squish::kick_at(id, px, py, ix, iy, r)`. A velocity bump centered
/// on a world point, falling off to zero over `r` px: a hit that dents
/// the near side more than it shoves the whole. Velocity-space like
/// `squish::kick`, not mass-scaled.
#[native]
#[effects(doc)]
fn kick_at<'gc>(ctx: Ctx<'gc>, id: i64, px: Px, py: Px, ix: f64, iy: f64, r: Px) {
    let Some(h) = handle_of(ctx, id) else {
        return;
    };
    let mut w = world(ctx);
    let sb = &mut w.soft_bodies[h];
    let point = Vector::new(px.0 as Real, py.0 as Real);
    let r = (r.0 as Real).max(1e-6);
    let dv = Vector::new(ix as Real, iy as Real);
    let n = sb.num_particles();
    for i in 0..n {
        let d = (sb.particle_position(i) - point).length();
        if d < r {
            let v = sb.particle_velocity(i);
            sb.set_particle_velocity(i, v + dv * (1.0 - d / r));
        }
    }
    sb.wake_up();
}

/// `squish::twist(id, w)`. Add angular velocity `w` (rad/s) about the
/// center of mass. How a ship turns.
#[native]
#[effects(doc)]
fn twist<'gc>(ctx: Ctx<'gc>, id: i64, wv: f64) {
    if let Some(h) = rigid_of(ctx, id) {
        let mut w = world(ctx);
        let rb = &mut w.bodies[h];
        let a = rb.angvel() + wv as Real;
        rb.set_angvel(a, true);
        return;
    }
    let Some(h) = handle_of(ctx, id) else {
        return;
    };
    let mut w = world(ctx);
    let sb = &mut w.soft_bodies[h];
    let c = sb.center_of_mass();
    let n = sb.num_particles();
    for i in 0..n {
        let r = sb.particle_position(i) - c;
        let dv = Vector::new(-wv as Real * r.y, wv as Real * r.x);
        let v = sb.particle_velocity(i);
        sb.set_particle_velocity(i, v + dv);
    }
    sb.wake_up();
}

/// `squish::spin(id)` (mean angular velocity about the center of
/// mass (rad/s)) what steering torques feed back on.
#[native]
#[effects(doc)]
fn spin<'gc>(ctx: Ctx<'gc>, id: i64) -> f64 {
    if let Some(h) = rigid_of(ctx, id) {
        return world(ctx).bodies[h].angvel() as f64;
    }
    let Some(h) = handle_of(ctx, id) else {
        return 0.0;
    };
    let w = world(ctx);
    let sb = &w.soft_bodies[h];
    let c = sb.center_of_mass();
    let mut num = 0.0f64;
    let mut den = 0.0f64;
    for i in 0..sb.num_particles() {
        let r = sb.particle_position(i) - c;
        let v = sb.particle_velocity(i);
        num += (r.x * v.y - r.y * v.x) as f64;
        den += (r.x * r.x + r.y * r.y) as f64;
    }
    if den < 1e-9 {
        0.0
    } else {
        num / den
    }
}

/// `squish::reset()`. Empty the world and the id table: a game
/// restart respawns from scratch instead of dropping bodies one by one.
#[native]
#[effects(doc)]
fn reset<'gc>(ctx: Ctx<'gc>) {
    let io = sio(ctx);
    *io.world.borrow_mut() = PhysicsWorld::new();
    io.bodies.borrow_mut().clear();
    io.walls.borrow_mut().clear();
    *io.rigid.borrow_mut() = RigidLayer::default();
    io.next.set(0);
    io.armed.set(false);
    io.parked.borrow_mut().clear();
    io.tank.set(0);
    io.last_tank.set(0);
}

/// `squish::tank()` → tank id. Make a new, empty tank: a physics world
/// of its own. The program stays in the tank it is in. A game starts
/// in tank 0. A new tank has no gravity until `squish::gravity` is
/// called in it.
// r[impl squish.tank]
#[native]
#[effects(doc)]
#[must_use]
fn tank<'gc>(ctx: Ctx<'gc>) -> i64 {
    let io = sio(ctx);
    let id = io.last_tank.get() + 1;
    io.last_tank.set(id);
    io.parked.borrow_mut().insert(id, Tank::default());
    id
}

/// `squish::enter(tank)`. Go into a tank. Every `squish` call after
/// this acts on that tank: its bodies, its walls, its gravity, its
/// `step` and its `hits`. The tank the program left keeps its state
/// and does not move until the program comes back and steps it. An
/// id that names no tank changes nothing.
// r[impl squish.tank]
#[native]
#[effects(doc)]
fn enter<'gc>(ctx: Ctx<'gc>, tank: i64) {
    let io = sio(ctx);
    let to = tank;
    let from = io.tank.get();
    if to == from {
        return;
    }
    let mut parked = io.parked.borrow_mut();
    let Some(mut t) = parked.remove(&to) else {
        return;
    };
    std::mem::swap(&mut *io.world.borrow_mut(), &mut t.world);
    std::mem::swap(&mut *io.bodies.borrow_mut(), &mut t.bodies);
    std::mem::swap(&mut *io.walls.borrow_mut(), &mut t.walls);
    std::mem::swap(&mut *io.rigid.borrow_mut(), &mut t.rigid);
    t.armed = io.armed.replace(t.armed);
    parked.insert(from, t);
    io.tank.set(to);
}

/// `squish::scrap(tank)`. Throw a tank away with everything in it.
/// The tank the program is in stays.
// r[impl squish.tank]
#[native]
#[effects(doc)]
fn scrap<'gc>(ctx: Ctx<'gc>, tank: i64) {
    let io = sio(ctx);
    if tank != io.tank.get() {
        io.parked.borrow_mut().remove(&(tank));
    }
}

/// `squish::shift(id, dx, dy)`. Teleport the body by a delta: screen
/// wrap without the wrap popping the shape.
#[native]
#[effects(doc)]
fn shift<'gc>(ctx: Ctx<'gc>, id: i64, dx: Px, dy: Px) {
    if let Some(h) = rigid_of(ctx, id) {
        let mut w = world(ctx);
        let rb = &mut w.bodies[h];
        let t = rb.translation() + Vector::new(dx.0 as Real, dy.0 as Real);
        rb.set_translation(t, true);
        return;
    }
    let Some(h) = handle_of(ctx, id) else {
        return;
    };
    let mut w = world(ctx);
    let sb = &mut w.soft_bodies[h];
    let d = Vector::new(dx.0 as Real, dy.0 as Real);
    let n = sb.num_particles();
    for i in 0..n {
        sb.set_particle_position(i, sb.particle_position(i) + d);
    }
}

/// Best-fit rigid rotation rest → current over the particle cloud
/// (Procrustes): θ = atan2(Σ q×p, Σ q·p), q the com-relative rest
/// offset, p the current one. Then a second pass refits without the
/// particles whose residual beats 2× rms, so a dented vertex can't
/// drag the answer. `None` on a degenerate cloud.
fn fit_rotation(sb: &SoftBody, com: Vector) -> Option<(f64, Vector)> {
    // q's live in the body's canonical rest frame, center them so the
    // fit stays correct on a cut piece whose particles aren't mean-zero.
    let n = sb.num_particles();
    let mut rest_com = Vector::new(0.0, 0.0);
    for p in sb.particles() {
        rest_com += p.initial_rest_position();
    }
    rest_com /= n.max(1) as Real;
    let fit = |keep: Option<&[bool]>| {
        let (mut cross, mut dot) = (0.0f64, 0.0f64);
        for (i, p) in sb.particles().iter().enumerate() {
            if keep.is_some_and(|k| !k[i]) {
                continue;
            }
            let cur = p.position() - com;
            let q = p.initial_rest_position() - rest_com;
            cross += (q.x * cur.y - q.y * cur.x) as f64;
            dot += (q.x * cur.x + q.y * cur.y) as f64;
        }
        // |Σ q·p̂|, a symmetric or collapsed cloud has no preferred θ.
        (cross.hypot(dot) > 1e-9).then(|| cross.atan2(dot))
    };
    let th = fit(None)?;
    let (s, co) = th.sin_cos();
    let mut r2 = Vec::with_capacity(n);
    for p in sb.particles() {
        let cur = p.position() - com;
        let q = p.initial_rest_position() - rest_com;
        let dx = cur.x as f64 - (co * q.x as f64 - s * q.y as f64);
        let dy = cur.y as f64 - (s * q.x as f64 + co * q.y as f64);
        r2.push(dx * dx + dy * dy);
    }
    let sum: f64 = r2.iter().sum();
    let lim = 4.0 * sum / (r2.len().max(1) as f64);
    let keep: Vec<bool> = r2.iter().map(|&r| r <= lim).collect();
    fit(Some(&keep))
        .map(|t| (t, rest_com))
        .or(Some((th, rest_com)))
}

/// `squish::dir(id)`. The nose's direction, live: the body's fitted
/// rigid rotation applied to its rest heading. A particle cloud fits
/// where a single vertex can dent off-axis, so thrust and steering
/// stay aligned with what the hull looks like.
#[native]
#[effects(doc)]
fn dir<'gc>(ctx: Ctx<'gc>, id: i64) -> Vec2 {
    let Some(rec) = rec_of(ctx, id) else {
        return Vec2::default();
    };
    let w = world(ctx);
    let sb = &w.soft_bodies[rec.handle];
    let c = sb.center_of_mass();
    if rec.nose_dir != [0.0, 0.0] {
        if let Some((th, _)) = fit_rotation(sb, c) {
            let (s, co) = th.sin_cos();
            let [nx, ny] = rec.nose_dir;
            return Vec2 {
                x: co * nx - s * ny,
                y: s * nx + co * ny,
            };
        }
    }
    let i = (rec.nose as usize).min(sb.num_particles().saturating_sub(1));
    let d = sb.particle_position(i) - c;
    let l = d.length().max(1e-6) as f64;
    Vec2 {
        x: d.x as f64 / l,
        y: d.y as f64 / l,
    }
}

/// `squish::squish(id)`, how far the body is from its rest shape, as a
/// fraction of its size: 0 is factory-fresh, ~0.3 is a hard squeeze.
/// The measure is best-fit rigid (Procrustes). Translation and
/// rotation are factored out, so a tumbling rock reads 0 until it
/// actually dents.
#[native]
#[effects(doc)]
fn squish<'gc>(ctx: Ctx<'gc>, id: i64) -> f64 {
    let Some(h) = handle_of(ctx, id) else {
        return 0.0;
    };
    let w = world(ctx);
    let sb = &w.soft_bodies[h];
    let n = sb.num_particles();
    if n == 0 {
        return 0.0;
    }
    let c = sb.center_of_mass();
    let Some((th, rest_com)) = fit_rotation(sb, c) else {
        return 0.0;
    };
    let mut rr = 0.0f64;
    for p in sb.particles() {
        let rest = p.initial_rest_position() - rest_com;
        rr += (rest.x * rest.x + rest.y * rest.y) as f64;
    }
    if rr < 1e-9 {
        return 0.0;
    }
    let (s, co) = th.sin_cos();
    let mut err = 0.0f64;
    for p in sb.particles() {
        let rest = p.initial_rest_position() - rest_com;
        let cur = p.position() - c;
        let rx = co * rest.x as f64 - s * rest.y as f64;
        let ry = s * rest.x as f64 + co * rest.y as f64;
        let dx = cur.x as f64 - rx;
        let dy = cur.y as f64 - ry;
        err += dx * dx + dy * dy;
    }
    (err / rr).sqrt().min(4.0)
}

/// `squish::vol(id)`. Area as a fraction of rest: < 1 means compressed.
/// Bodies with volume preservation stay near 1 even when very bent,
/// `squish::squish` is the honest dent measure.
#[native]
#[effects(doc)]
fn vol<'gc>(ctx: Ctx<'gc>, id: i64) -> f64 {
    let Some(h) = handle_of(ctx, id) else {
        return 1.0;
    };
    let w = world(ctx);
    let sb = &w.soft_bodies[h];
    let rv = sb.rest_volume() as f64;
    if rv > 1e-9 {
        sb.volume() as f64 / rv
    } else {
        1.0
    }
}

/// `squish::radius(id)`. The body's current bounding radius from its
/// center of mass, for gameplay culls.
#[native]
#[effects(doc)]
fn radius<'gc>(ctx: Ctx<'gc>, id: i64) -> f64 {
    let Some(h) = handle_of(ctx, id) else {
        return 0.0;
    };
    let w = world(ctx);
    let sb = &w.soft_bodies[h];
    let c = sb.center_of_mass();
    let mut r = 0.0f64;
    for p in sb.particles() {
        r = r.max((p.position() - c).length() as f64);
    }
    r
}

/// `squish::pts(id)`. Every particle position, mesh order.
#[native]
#[effects(doc)]
fn pts<'gc>(ctx: Ctx<'gc>, id: i64) -> Vec<Vec2> {
    let Some(h) = handle_of(ctx, id) else {
        return Vec::new();
    };
    let w = world(ctx);
    let sb = &w.soft_bodies[h];
    sb.particles()
        .iter()
        .map(|p| {
            let v = p.position();
            Vec2 {
                x: v.x as f64,
                y: v.y as f64,
            }
        })
        .collect()
}

/// `squish::pt(id, i)`. One particle's position.
#[native]
#[effects(doc)]
fn pt<'gc>(ctx: Ctx<'gc>, id: i64, i: i64) -> Vec2 {
    let Some(h) = handle_of(ctx, id) else {
        return Vec2::default();
    };
    let w = world(ctx);
    let sb = &w.soft_bodies[h];
    let i = (i as usize).min(sb.num_particles().saturating_sub(1));
    let v = sb.particle_position(i);
    Vec2 {
        x: v.x as f64,
        y: v.y as f64,
    }
}

/// `squish::stiff(id, young)`. Retune the body's Young's modulus.
#[native]
#[effects(doc)]
fn stiff<'gc>(ctx: Ctx<'gc>, id: i64, young: f64) {
    let Some(h) = handle_of(ctx, id) else {
        return;
    };
    let mut w = world(ctx);
    let mut m = *w.soft_bodies[h].material();
    m.young_modulus = young as Real;
    w.soft_bodies[h].set_material(m);
}

/// `squish::cut(id, x1, y1, x2, y2)` → `[id]`. Slash the body along the
/// blade segment; material is conserved (the cut splits particles, it
/// doesn't delete them). Returns the ids of the pieces that split off,
/// the parent keeps its id as the largest remaining share. Draws a
/// sword through a rock.
#[native]
#[effects(doc)]
fn cut<'gc>(ctx: Ctx<'gc>, id: i64, x1: Px, y1: Px, x2: Px, y2: Px) -> Vec<i64> {
    let Some(rec) = rec_of(ctx, id) else {
        return Vec::new();
    };
    let mut w = world(ctx);
    let blade = [
        Vector::new(x1.0 as Real, y1.0 as Real),
        Vector::new(x2.0 as Real, y2.0 as Real),
    ];
    let Some(ev) = w.cut_soft_body(rec.handle, &blade) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let io = sio(ctx);
    let mut bodies = io.bodies.borrow_mut();
    for h in ev.bodies().skip(1) {
        let piece_id = io.next.replace(io.next.get() + 1) + 1;
        let mut prec = rec.clone();
        prec.handle = h;
        prec.nose = 0;
        bodies.insert(piece_id, prec);
        out.push(piece_id);
    }
    // The keeper's particle order shifted under the cut, re-find its
    // nose.
    if let Some(keeper) = bodies.get_mut(&(id)) {
        let sb = &w.soft_bodies[keeper.handle];
        let c = sb.center_of_mass();
        let mut best = 0usize;
        let mut bd = 0.0f64;
        for i in 0..sb.num_particles() {
            let d = (sb.particle_position(i) - c).length() as f64;
            if d > bd {
                bd = d;
                best = i;
            }
        }
        keeper.nose = best as u32;
    }
    out
}

/// `squish::draw(name, id)`. Draw the named sprite stretched over the
/// body's live triangle mesh. Emits a `squish` opaque prim carrying the
/// deformed vertices and each particle's uv in the sprite's rest box;
/// the host rasterizes the bitmap through the triangles, so art the
/// user inked into the sprite frame bends with the physics.
#[native]
#[effects(doc)]
fn draw<'gc>(ctx: Ctx<'gc>, name: &str, id: i64) {
    let Some(rec) = rec_of(ctx, id) else {
        return;
    };
    let w = world(ctx);
    let sb = &w.soft_bodies[rec.handle];
    let [x0, y0, x1, y1] = rec.rest_box;
    let sx = (x1 - x0).max(1e-6);
    let sy = (y1 - y0).max(1e-6);
    let mut pts = Vec::with_capacity(sb.num_particles() * 2);
    let mut uv = Vec::with_capacity(sb.num_particles() * 2);
    for p in sb.particles() {
        let cur = p.position();
        let rest = p.initial_rest_position();
        pts.push(cur.x as f64);
        pts.push(cur.y as f64);
        // `initial_rest_position` is com-relative, shift it back
        // into the spawn-time frame before the bbox normalize.
        uv.push(((rec.com0[0] + rest.x as f64) - x0) / sx);
        uv.push(((rec.com0[1] + rest.y as f64) - y0) / sy);
    }
    let tris: Vec<u32> = sb.cells().iter().flat_map(|c| c.vertices).collect();
    crate::game::push_prim(
        ctx,
        DrawPrim::Opaque {
            kind: "squish".to_string(),
            text: serde_json::json!({
                "name": name,
                "uv": uv,
                "pts": pts,
                "tris": tris,
            })
            .to_string(),
        },
    );
}

/// `squish::count()`. Live body count, debug meter.
#[native]
#[effects(doc)]
fn count<'gc>(ctx: Ctx<'gc>) -> i64 {
    (sio(ctx).bodies.borrow().len() + sio(ctx).rigid.borrow().rigids.len()) as i64
}

/// `squish::npts(id)`. The body's particle count.
#[native]
#[effects(doc)]
fn npts<'gc>(ctx: Ctx<'gc>, id: i64) -> i64 {
    let Some(h) = handle_of(ctx, id) else {
        return 0;
    };
    let w = world(ctx);
    w.soft_bodies[h].num_particles() as i64
}

// ── rigid layer ───────────────────────────────────────────────────────
//
// Rigid bodies beside the soft ones, in the same rapier world and the
// same id space: machines, ports and sensors are rigid, values stay
// soft. `squish::hits()` reports what began or stopped touching in the
// last step, so a game rule reads events and does not poll a probe per
// pair per frame (docs/eval-world-port.md, H1).

/// One begin or end of touch between two ids, `a < b`. The ids are
/// bodies (soft or rigid) and walls.
// r[impl squish.hits]
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct Hit {
    pub a: i64,
    pub b: i64,
    pub began: bool,
}

/// A spring pull from a point on a body toward a moving target: the
/// cursor's grip. `local` is the grab point in the body's own frame
/// (rigid) or its offset from the center of mass (soft).
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Grip {
    body: i64,
    local: [f64; 2],
    target: [f64; 2],
    pull: f64,
}

/// Everything the rigid layer adds to the fixture. Ordered maps: the
/// step walks them, and replay needs one order on every machine.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct RigidLayer {
    rigids: BTreeMap<i64, RigidBodyHandle>,
    grips: BTreeMap<i64, Grip>,
    /// Soft-versus-collider pairs that overlapped after the last step.
    overlaps: BTreeSet<(i64, i64)>,
    /// Events not yet drained by `squish::hits`.
    hits: Vec<Hit>,
}

fn rigid_of(ctx: Ctx, id: i64) -> Option<RigidBodyHandle> {
    sio(ctx).rigid.borrow().rigids.get(&id).copied()
}

/// How close (px) a soft particle must come to a collider to count as
/// touching it, beyond the body's own contact skin. The solver holds a
/// soft body off a surface by that skin (its particle spacing), so a
/// ball at rest on a block never comes nearer than it.
const TOUCH_MARGIN: Real = 3.0;
/// The share of the velocity error a grip corrects each step. Below 1
/// so a grip is a spring, not a weld.
const GRIP_BLEND: Real = 0.5;

/// Collects rapier's collider-pair events during one step.
#[derive(Default)]
struct HitSink(Mutex<Vec<(ColliderHandle, ColliderHandle, bool)>>);

impl EventHandler for HitSink {
    fn handle_collision_event(
        &self,
        _bodies: &RigidBodySet,
        _colliders: &ColliderSet,
        event: CollisionEvent,
        _pair: Option<&ContactPair>,
    ) {
        let (a, b, began) = match event {
            CollisionEvent::Started(a, b, _) => (a, b, true),
            CollisionEvent::Stopped(a, b, _) => (a, b, false),
        };
        if let Ok(mut v) = self.0.lock() {
            v.push((a, b, began));
        }
    }
    fn handle_contact_force_event(
        &self,
        _dt: Real,
        _bodies: &RigidBodySet,
        _colliders: &ColliderSet,
        _pair: &ContactPair,
        _total: Real,
    ) {
    }
    fn handle_soft_body_tear_event(&self, _soft: &SoftBodySet, _event: &SoftBodyTearEvent) {}
}

/// Pull every held body toward its target, before the step integrates.
/// The correction is in velocity space and scaled by mass, so one
/// `pull` feels the same on a light value and a heavy machine.
fn apply_grips(w: &mut PhysicsWorld, bodies: &HashMap<i64, BodyRec>, rg: &RigidLayer) {
    for h in rg.grips.values() {
        let target = Vector::new(h.target[0] as Real, h.target[1] as Real);
        let local = Vector::new(h.local[0] as Real, h.local[1] as Real);
        if let Some(&rh) = rg.rigids.get(&h.body) {
            let rb = &mut w.bodies[rh];
            if !rb.is_dynamic() {
                continue;
            }
            let anchor = rb.position().transform_point(local);
            let want = (target - anchor) * h.pull as Real;
            let dv = (want - rb.velocity_at_point(anchor)) * GRIP_BLEND;
            let m = rb.mass();
            rb.apply_impulse_at_point(dv * m, anchor, true);
        } else if let Some(rec) = bodies.get(&h.body) {
            let sb = &mut w.soft_bodies[rec.handle];
            let n = sb.num_particles();
            let mut v = Vector::new(0.0, 0.0);
            for i in 0..n {
                v += sb.particle_velocity(i);
            }
            v /= n.max(1) as Real;
            let anchor = sb.center_of_mass() + local;
            let want = (target - anchor) * h.pull as Real;
            sb.apply_impulse((want - v) * GRIP_BLEND, true);
        }
    }
}

/// Turn one step's contacts into `Hit`s. Rigid pairs come from rapier's
/// events. A soft body raises no collider event, so its pairs come from
/// a geometric test (any particle within `TOUCH_MARGIN` of the shape,
/// plus the body's contact skin) diffed against the last step's set.
fn collect_hits(
    w: &PhysicsWorld,
    bodies: &HashMap<i64, BodyRec>,
    walls: &HashMap<i64, ColliderHandle>,
    rg: &mut RigidLayer,
    sink: HitSink,
) {
    let mut cols: Vec<(i64, ColliderHandle)> = Vec::new();
    for (&id, &rh) in &rg.rigids {
        if let Some(rb) = w.bodies.get(rh) {
            cols.extend(rb.colliders().iter().map(|&c| (id, c)));
        }
    }
    cols.extend(walls.iter().map(|(&id, &c)| (id, c)));
    cols.sort_by_key(|&(id, _)| id);
    let id_of: HashMap<ColliderHandle, i64> = cols.iter().map(|&(id, c)| (c, id)).collect();

    let mut out = Vec::new();
    for (a, b, began) in sink.0.into_inner().unwrap_or_default() {
        if let (Some(&ia), Some(&ib)) = (id_of.get(&a), id_of.get(&b)) {
            out.push(Hit {
                a: ia.min(ib),
                b: ia.max(ib),
                began,
            });
        }
    }

    let mut soft: Vec<(i64, SoftBodyHandle)> = bodies.iter().map(|(&id, r)| (id, r.handle)).collect();
    soft.sort_by_key(|&(id, _)| id);
    let mut now = BTreeSet::new();
    for (sid, sh) in soft {
        let sb = &w.soft_bodies[sh];
        let n = sb.num_particles();
        if n == 0 {
            continue;
        }
        let reach = sb.particle_radius() + TOUCH_MARGIN;
        let mut lo = sb.particle_position(0);
        let mut hi = lo;
        for i in 1..n {
            let p = sb.particle_position(i);
            lo = lo.min(p);
            hi = hi.max(p);
        }
        for &(cid, ch) in &cols {
            let Some(co) = w.colliders.get(ch) else {
                continue;
            };
            let bb = co.compute_aabb();
            if bb.mins.x - reach > hi.x
                || bb.maxs.x + reach < lo.x
                || bb.mins.y - reach > hi.y
                || bb.maxs.y + reach < lo.y
            {
                continue;
            }
            let near = (0..n).any(|i| {
                co.shape()
                    .distance_to_point(co.position(), sb.particle_position(i), true)
                    <= reach
            });
            if near {
                now.insert((sid.min(cid), sid.max(cid)));
            }
        }
    }
    for &(a, b) in now.difference(&rg.overlaps) {
        out.push(Hit {
            a,
            b,
            began: true,
        });
    }
    for &(a, b) in rg.overlaps.difference(&now) {
        out.push(Hit {
            a,
            b,
            began: false,
        });
    }
    rg.overlaps = now;
    rg.hits.extend(out);
}

fn add_rigid(ctx: Ctx, x: Px, y: Px, shape: ColliderBuilder) -> i64 {
    let io = sio(ctx);
    let mut w = world(ctx);
    // CCD on: a thrown machine must not pass through a thin wall.
    let rb = RigidBodyBuilder::dynamic()
        .translation(Vector::new(x.0 as Real, y.0 as Real))
        .ccd_enabled(true);
    let h = w.insert_body(rb);
    let co = shape
        .friction(0.5)
        .restitution(0.2)
        .active_events(ActiveEvents::COLLISION_EVENTS);
    w.insert_collider(co, Some(h));
    let id = io.next.replace(io.next.get() + 1) + 1;
    io.rigid.borrow_mut().rigids.insert(id, h);
    id
}

/// `squish::disc(cx, cy, r)` → body id. A rigid circle that moves:
/// falls, rolls, gets pushed by soft bodies and pushes them back.
/// `squish::anchor` makes it stay put, `squish::sense` makes it a
/// trigger region.
// r[impl squish.rigid]
#[native]
#[effects(doc)]
#[must_use]
fn disc<'gc>(ctx: Ctx<'gc>, cx: Px, cy: Px, r: Px) -> i64 {
    add_rigid(ctx, cx, cy, ColliderBuilder::ball((r.0 as Real).max(0.5)))
}

/// `squish::block(cx, cy, w, h)` → body id. A rigid box, `w` by `h`
/// px around its center.
// r[impl squish.rigid]
#[native]
#[effects(doc)]
#[must_use]
fn block<'gc>(ctx: Ctx<'gc>, cx: Px, cy: Px, w: Px, h: Px) -> i64 {
    let hx = (w.0 as Real * 0.5).max(0.5);
    let hy = (h.0 as Real * 0.5).max(0.5);
    add_rigid(ctx, cx, cy, ColliderBuilder::cuboid(hx, hy))
}

/// `squish::anchor(id, on)`. An anchored rigid body does not move: gravity,
/// pushes and grips leave it where it is. Lift the anchor and it falls again.
// r[impl squish.anchor]
#[native]
#[effects(doc)]
fn anchor<'gc>(ctx: Ctx<'gc>, id: i64, on: bool) {
    let Some(h) = rigid_of(ctx, id) else {
        return;
    };
    let kind = if on {
        RigidBodyType::Fixed
    } else {
        RigidBodyType::Dynamic
    };
    world(ctx).bodies[h].set_body_type(kind, true);
}

/// `squish::sense(id, on)`. A sensing rigid body touches without
/// pushing: bodies pass through it, and `squish::hits` still reports
/// each one that enters and leaves. A port is an anchored sensor.
// r[impl squish.sense]
#[native]
#[effects(doc)]
fn sense<'gc>(ctx: Ctx<'gc>, id: i64, on: bool) {
    let Some(h) = rigid_of(ctx, id) else {
        return;
    };
    let mut w = world(ctx);
    let cols: Vec<ColliderHandle> = w.bodies[h].colliders().to_vec();
    for c in cols {
        if let Some(co) = w.colliders.get_mut(c) {
            co.set_sensor(on);
        }
    }
}

/// `squish::upright(id, on)`. Lock a rigid body's rotation: a machine
/// that slides and falls and never tips over.
#[native]
#[effects(doc)]
fn upright<'gc>(ctx: Ctx<'gc>, id: i64, on: bool) {
    let Some(h) = rigid_of(ctx, id) else {
        return;
    };
    world(ctx).bodies[h].lock_rotations(on, true);
}

/// `squish::damp(id, lin, ang)`. Drag on a rigid body's motion and
/// spin, per second. `0` coasts for ever; a held body wants about 6 so
/// it settles on the cursor.
#[native]
#[effects(doc)]
fn damp<'gc>(ctx: Ctx<'gc>, id: i64, lin: f64, ang: f64) {
    let Some(h) = rigid_of(ctx, id) else {
        return;
    };
    let mut w = world(ctx);
    let rb = &mut w.bodies[h];
    rb.set_linear_damping(lin.max(0.0) as Real);
    rb.set_angular_damping(ang.max(0.0) as Real);
}

/// `squish::place(id, x, y)`. Move a body's center to a point. Its
/// velocity stays as it was.
#[native]
#[effects(doc)]
fn place<'gc>(ctx: Ctx<'gc>, id: i64, x: Px, y: Px) {
    let to = Vector::new(x.0 as Real, y.0 as Real);
    if let Some(h) = rigid_of(ctx, id) {
        world(ctx).bodies[h].set_translation(to, true);
        return;
    }
    let Some(h) = handle_of(ctx, id) else {
        return;
    };
    let mut w = world(ctx);
    let sb = &mut w.soft_bodies[h];
    let d = to - sb.center_of_mass();
    for i in 0..sb.num_particles() {
        sb.set_particle_position(i, sb.particle_position(i) + d);
    }
}

/// `squish::turn(id)`. A rigid body's angle in radians, anticlockwise
/// from how it spawned. `0` for a soft body: read `squish::dir`.
#[native]
#[effects(doc)]
fn turn<'gc>(ctx: Ctx<'gc>, id: i64) -> f64 {
    let Some(h) = rigid_of(ctx, id) else {
        return 0.0;
    };
    world(ctx).bodies[h].rotation().angle() as f64
}

/// `squish::drive(id, vx, vy, spin)`. Make a rigid body move by
/// itself: `vx`, `vy` px a second and `spin` radians a second,
/// anticlockwise. A driven body keeps that motion whatever it meets.
/// It pushes the bodies in its way, and gravity, pushes and grips do
/// not change it. Call it again to change the motion. `squish::anchor`
/// stops it. A paddle of a wheel and a moving platform are driven
/// bodies.
// r[impl squish.drive]
#[native]
#[effects(doc)]
fn drive<'gc>(ctx: Ctx<'gc>, id: i64, vx: f64, vy: f64, spin: f64) {
    let Some(h) = rigid_of(ctx, id) else {
        return;
    };
    let mut w = world(ctx);
    let rb = &mut w.bodies[h];
    if rb.body_type() != RigidBodyType::KinematicVelocityBased {
        rb.set_body_type(RigidBodyType::KinematicVelocityBased, true);
    }
    rb.set_linvel(Vector::new(vx as Real, vy as Real), true);
    rb.set_angvel(spin as Real, true);
}

/// `squish::tilt(id, angle)`. Set a rigid body's angle, in radians
/// anticlockwise from how it spawned. Its spin stays as it was.
// r[impl squish.drive]
#[native]
#[effects(doc)]
fn tilt<'gc>(ctx: Ctx<'gc>, id: i64, angle: f64) {
    let Some(h) = rigid_of(ctx, id) else {
        return;
    };
    world(ctx).bodies[h].set_rotation(Rotation::new(angle as Real), true);
}

/// `squish::hits()`. Every touch that began or stopped since the last
/// call, oldest first, then forgotten. Call it once a frame after
/// `squish::step`. Pairs: rigid with rigid, rigid with wall, soft with
/// rigid, soft with wall. Two soft bodies do not report.
// r[impl squish.hits]
#[native]
#[effects(doc)]
#[must_use]
fn hits<'gc>(ctx: Ctx<'gc>) -> Vec<Hit> {
    std::mem::take(&mut sio(ctx).rigid.borrow_mut().hits)
}

/// `squish::touching(a, b)`. Whether a soft body and a rigid body or
/// wall overlapped after the last step. The standing form of a
/// `squish::hits` pair.
#[native]
#[effects(doc)]
#[must_use]
fn touching<'gc>(ctx: Ctx<'gc>, a: i64, b: i64) -> bool {
    let (a, b) = (a, b);
    sio(ctx)
        .rigid
        .borrow()
        .overlaps
        .contains(&(a.min(b), a.max(b)))
}

/// `squish::grip(id, x, y, pull?)` → grip id. Grip a body at a world
/// point. Each step the grip pulls that point toward the grip's target
/// (which starts at the same point); `squish::aim` moves the target,
/// `squish::release` lets go, and the body keeps the velocity it had:
/// a throw. `pull` is the spring rate per second, default 12; higher
/// follows the cursor more tightly.
// r[impl squish.grip]
#[native]
#[effects(doc)]
#[must_use]
fn grip<'gc>(ctx: Ctx<'gc>, id: i64, x: Px, y: Px, pull: Option<f64>) -> i64 {
    let io = sio(ctx);
    let at = Vector::new(x.0 as Real, y.0 as Real);
    let local = {
        let w = world(ctx);
        if let Some(h) = rigid_of(ctx, id) {
            w.bodies[h].position().inverse_transform_point(at)
        } else if let Some(h) = handle_of(ctx, id) {
            at - w.soft_bodies[h].center_of_mass()
        } else {
            return 0;
        }
    };
    let hid = io.next.replace(io.next.get() + 1) + 1;
    io.rigid.borrow_mut().grips.insert(
        hid,
        Grip {
            body: id,
            local: [local.x as f64, local.y as f64],
            target: [x.0, y.0],
            pull: pull.unwrap_or(12.0).clamp(0.0, 60.0),
        },
    );
    hid
}

/// `squish::aim(grip, x, y)`. Move a grip's target.
#[native]
#[effects(doc)]
fn aim<'gc>(ctx: Ctx<'gc>, grip: i64, x: Px, y: Px) {
    if let Some(h) = sio(ctx).rigid.borrow_mut().grips.get_mut(&(grip)) {
        h.target = [x.0, y.0];
    }
}

/// `squish::release(grip)`. Let go. The body flies on with the
/// velocity the grip gave it. The id is not consumed: a game keeps its
/// grip in world state, and `aim` or `release` on a dead grip does
/// nothing.
#[native]
#[effects(doc)]
fn release<'gc>(ctx: Ctx<'gc>, grip: i64) {
    sio(ctx).rigid.borrow_mut().grips.remove(&(grip));
}

/// `squish::at(x, y)` → body ids under a point, nearest center first.
/// Rigid bodies by their shape, soft bodies by their particle cloud.
/// Walls do not count. This is what a click asks: "what did I grab?"
// r[impl squish.at]
#[native]
#[effects(doc)]
#[must_use]
fn at<'gc>(ctx: Ctx<'gc>, x: Px, y: Px) -> Vec<i64> {
    let io = sio(ctx);
    let w = world(ctx);
    let p = Vector::new(x.0 as Real, y.0 as Real);
    let mut found: Vec<(Real, i64)> = Vec::new();
    for (&id, &rh) in &io.rigid.borrow().rigids {
        let Some(rb) = w.bodies.get(rh) else {
            continue;
        };
        let inside = rb.colliders().iter().any(|&c| {
            w.colliders
                .get(c)
                .is_some_and(|co| co.shape().contains_point(co.position(), p))
        });
        if inside {
            found.push(((rb.translation() - p).length(), id));
        }
    }
    for (&id, rec) in io.bodies.borrow().iter() {
        let sb = &w.soft_bodies[rec.handle];
        let c = sb.center_of_mass();
        let mut reach: Real = 0.0;
        for i in 0..sb.num_particles() {
            reach = reach.max((sb.particle_position(i) - c).length());
        }
        let d = (c - p).length();
        if d <= reach {
            found.push((d, id));
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    found.into_iter().map(|(_, id)| id).collect()
}

// ── snapshot ──────────────────────────────────────────────────────────

/// Serialize the fixture for `Game::snapshot`. `None` when the program
/// never touched squish.
pub(crate) fn snap(vm: &lina::Vm) -> Option<Vec<u8>> {
    let io = vm.fixture::<SquishIo>();
    if io.bodies.borrow().is_empty()
        && io.walls.borrow().is_empty()
        && io.next.get() == 0
        && io.parked.borrow().is_empty()
    {
        return None;
    }
    let world = io.world.borrow();
    let bodies = io.bodies.borrow();
    let walls = io.walls.borrow();
    let rigid = io.rigid.borrow();
    let parked = io.parked.borrow();
    let at = (io.tank.get(), io.last_tank.get(), io.armed.get());
    bincode::serialize(&(&*world, &*bodies, &*walls, io.next.get(), &*rigid, &*parked, at)).ok()
}

/// Write a `snap()` payload back. `Game::restore` on a squish program.
pub(crate) fn unsnap(vm: &lina::Vm, bytes: &[u8]) -> Result<(), String> {
    let (world_, bodies, walls, next, rigid, parked, (tank, last_tank, armed)): SquishSnap =
        bincode::deserialize(bytes).map_err(|e| e.to_string())?;
    let io = vm.fixture::<SquishIo>();
    *io.world.borrow_mut() = world_;
    *io.bodies.borrow_mut() = bodies;
    *io.walls.borrow_mut() = walls;
    *io.rigid.borrow_mut() = rigid;
    *io.parked.borrow_mut() = parked;
    io.next.set(next);
    io.tank.set(tank);
    io.last_tank.set(last_tank);
    io.armed.set(armed);
    Ok(())
}

// ── registration ──────────────────────────────────────────────────────

/// Install the `squish` library, `use squish` in a `use game` program.
/// Registered from `game::install` so every eval-path compile sees it.
pub fn install<'gc>(api: &mut Api<'_, 'gc>) {
    api.add_adt::<Hit>();
    let mut m = api.module("squish");
    m.add(gravity);
    m.add(body);
    m.add(ball);
    m.add(drop);
    m.add(step);
    m.add(pos);
    m.add(vel);
    m.add(push);
    m.add(kick);
    m.add(kick_at);
    m.add(twist);
    m.add(spin);
    m.add(reset);
    m.add(shift);
    m.add(dir);
    m.add(squish);
    m.add(vol);
    m.add(radius);
    m.add(pts);
    m.add(pt);
    m.add(stiff);
    m.add(cut);
    m.add(draw);
    m.add(count);
    m.add(npts);
    m.add(wall);
    m.add(unwall);
    m.add(touch);
    m.add(disc);
    m.add(block);
    m.add(anchor);
    m.add(sense);
    m.add(upright);
    m.add(drive);
    m.add(tank);
    m.add(enter);
    m.add(scrap);
    m.add(tilt);
    m.add(damp);
    m.add(place);
    m.add(turn);
    m.add(hits);
    m.add(touching);
    m.add(grip);
    m.add(aim);
    m.add(release);
    m.add(at);
}

#[cfg(test)]
mod tests {
    use crate::game::{Game, Input};
    use crate::DrawPrim;

    /// A ball that kicks across the field, gets stomped at frame 40,
    /// then cut at frame 60, reports every probe through text prims.
    const SRC: &str = r##"
use game;
use squish;

let b = squish::ball(500.0px, 360.0px, 40.0px, 14.0, 10.0px)!;
let f = 0;
while !game::quitting() {
    if f == 10 { squish::kick(b, 300.0, 0.0); }
    let p = squish::pos(b);
    if f >= 40 && f < 60 { squish::kick_at(b, p.x, p.y - 30.0px, 0.0, 120.0, 30.0px); }
    squish::step();
    game::text(10.0px, 10.0px, f"{p.x} {p.y} {squish::squish(b)}", 12.0px, "#000000");
    squish::draw("rock", b);
    f += 1;
    game::yield_frame();
}
"##;

    fn run(src: &str, frames: usize) -> Vec<String> {
        let mut g = Game::compile(src).unwrap();
        let mut texts = Vec::new();
        for _ in 0..frames {
            let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
            for p in &prims {
                if let DrawPrim::Text { text, .. } = p {
                    texts.push(text.clone());
                }
            }
        }
        texts
    }

    fn numbers(texts: &[String]) -> Vec<(f64, f64, f64)> {
        texts
            .iter()
            .map(|t| {
                let v: Vec<f64> = t.split(' ').map(|s| s.parse().unwrap()).collect();
                (v[0], v[1], v[2])
            })
            .collect()
    }

    #[test]
    fn drift_is_not_strain() {
        let texts = run(SRC, 40);
        let v = numbers(&texts);
        // kicked at frame 10, by frame 39 it has moved well right of 500.
        assert!(v[39].0 > 520.0, "ball didn't drift: {v:?}");
        // translation alone must not register as squish.
        assert!(v[39].2 < 0.02, "drift read as strain: {}", v[39].2);
    }

    #[test]
    fn stomp_registers_as_strain() {
        let texts = run(SRC, 70);
        let v = numbers(&texts);
        // a sustained press on the top edge folds the ball in.
        let peak = v.iter().map(|t| t.2).fold(0.0f64, f64::max);
        assert!(peak > 0.05, "a sustained press didn't dent: peak {peak}");
        // and it springs back, the metric lives on the same axis.
        assert!(v[69].2 < peak, "never recovered: {}", v[69].2);
    }

    #[test]
    fn draw_emits_squish_mesh() {
        let mut g = Game::compile(SRC).unwrap();
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        let Some(DrawPrim::Opaque { kind: _, text }) = prims
            .iter()
            .find(|p| matches!(p, DrawPrim::Opaque { kind, .. } if kind == "squish"))
        else {
            panic!("no squish prim in {prims:?}")
        };
        let j: serde_json::Value = serde_json::from_str(text).unwrap();
        assert_eq!(j["name"], "rock");
        assert!(j["pts"].as_array().unwrap().len() >= 6);
        assert_eq!(
            j["pts"].as_array().unwrap().len(),
            j["uv"].as_array().unwrap().len()
        );
        assert!(j["tris"].as_array().unwrap().len() >= 9);
    }

    const CUT: &str = r##"
use game;
use squish;

let b = squish::ball(500.0px, 360.0px, 40.0px, 14.0, 10.0px)!;
let f = 0;
while !game::quitting() {
    squish::step();
    if f == 10 {
        let pieces = squish::cut(b, 400.0px, 360.0px, 600.0px, 360.0px);
        game::text(10.0px, 10.0px, f"pieces {pieces.len()} count {squish::count()}", 12.0px, "#000000");
    }
    f += 1;
    game::yield_frame();
}
"##;

    #[test]
    fn cut_splits_into_pieces() {
        let texts = run(CUT, 12);
        let last = texts.last().unwrap();
        assert!(last.starts_with("pieces 1 count 2"), "{last}");
    }

    /// A ball dropped (this test keeps y up: gravity pulls −y) onto a horizontal wall
    /// segment should come to rest above it, and `touch` at the wall
    /// surface should fire.
    const WALL: &str = r##"
use game;
use squish;

squish::gravity(0.0, -600.0);
squish::wall([Vec2 { x = 400.0px, y = 200.0px }, Vec2 { x = 600.0px, y = 200.0px }])!;
let b = squish::ball(500.0px, 400.0px, 40.0px, 14.0, 10.0px)!;
let f = 0;
while !game::quitting() {
    squish::step();
    let p = squish::pos(b);
    game::text(10.0px, 10.0px, f"{p.y} {squish::touch(b, 500.0px, 200.0px, 50.0px)}", 12.0px, "#000000");
    f += 1;
    game::yield_frame();
}
"##;

    #[test]
    fn ball_rests_on_wall() {
        let texts = run(WALL, 120);
        let (y, t) = texts
            .last()
            .unwrap()
            .split_once(' ')
            .map(|(a, b)| (a.parse::<f64>().unwrap(), b.to_string()))
            .unwrap();
        assert!(y > 200.0 && y < 300.0, "ball didn't settle on the wall: {y}");
        assert_eq!(t, "true", "touch didn't fire at the wall surface");
    }

    /// A trapezoid catch-cup: two sloped sides on a flat bottom. A ball
    /// dropped into it must seat inside, not tunnel through a wall or a
    /// segment joint, and a gentle port-magnet kick must not eject it.
    const CUP: &str = r##"
use game;
use squish;

squish::gravity(0.0, -900.0);
squish::wall([Vec2 { x = 80.0px, y = 545.0px }, Vec2 { x = 140.0px, y = 455.0px }], 0.9, 0.0)!;
squish::wall([Vec2 { x = 140.0px, y = 455.0px }, Vec2 { x = 200.0px, y = 455.0px }], 0.9, 0.0)!;
squish::wall([Vec2 { x = 200.0px, y = 455.0px }, Vec2 { x = 260.0px, y = 545.0px }], 0.9, 0.0)!;
squish::wall([Vec2 { x = 40.0px, y = 60.0px }, Vec2 { x = 960.0px, y = 60.0px }], 0.8, 0.2)!;
let b = squish::ball(170.0px, 570.0px, 26.0px, 14.0, 8.0px)!;
let f = 0;
while !game::quitting() {
    squish::step();
    let p = squish::pos(b);
    let vel = squish::vel(b);
    let mdx = 170.0 - p.x;
    let mdy = 490.0 - p.y;
    if mdx * mdx + mdy * mdy < 12100.0 {
        squish::kick(b, mdx * 0.10 - vel.x * 0.12, mdy * 0.10 - vel.y * 0.12);
    }
    game::text(10.0px, 10.0px, f"{p.x} {p.y} {squish::touch(b, 170.0px, 490.0px, 45.0px)}", 12.0px, "#000000");
    f += 1;
    game::yield_frame();
}
"##;

    #[test]
    fn ball_seats_in_cup() {
        let texts = run(CUP, 240);
        let last = texts.last().unwrap();
        let mut it = last.split(' ');
        let x: f64 = it.next().unwrap().parse().unwrap();
        let y: f64 = it.next().unwrap().parse().unwrap();
        assert!(x > 120.0 && x < 220.0, "ball escaped the cup: x={x}");
        assert!(y > 440.0, "ball fell through the cup bottom: y={y}");
    }

    /// A dart pinned nose-first: steering cancels spin, then a hit
    /// yanks the tip vertex sideways, a dent, not a turn. `dir` fits
    /// the whole cloud's rotation, so the heading must stay ~+x while
    /// `squish` still reports the dent.
    const DENT: &str = r##"
use game;
use squish;

let b = squish::body([
    Vec2 { x = 580.0px, y = 360.0px },
    Vec2 { x = 450.0px, y = 330.0px },
    Vec2 { x = 485.0px, y = 360.0px },
    Vec2 { x = 450.0px, y = 390.0px },
], 10.0px, 2.0e4, 0.0)!;
let f = 0;
while !game::quitting() {
    squish::twist(b, -squish::spin(b) * 0.8);
    if f == 5 {
        // a shear across the hull, tip and tail yanked opposite ways,
        // net torque ~0: the shape dents, it doesn't rotate
        squish::kick_at(b, 578.0px, 360.0px, 0.0, -500.0, 18.0px);
        squish::kick_at(b, 452.0px, 360.0px, 0.0, 500.0, 18.0px);
    }
    squish::step();
    let d = squish::dir(b);
    game::text(10.0px, 10.0px, f"{d.x} {d.y} {squish::squish(b)}", 12.0px, "#000000");
    f += 1;
    game::yield_frame();
}
"##;

    #[test]
    fn dir_ignores_a_dented_nose() {
        let texts = run(DENT, 80);
        let v = numbers(&texts);
        let (dx, dy, strain) = v[79];
        // the dent registered, the tip really did move off-axis
        assert!(strain > 0.02, "no dent: strain {strain}");
        // but the heading still reads +x, a single dented vertex can't
        // pull the fitted rotation. The old single-particle read swings
        // ~15-30° on this dent.
        assert!(
            dx > 0.98 && dy.abs() < 0.2,
            "heading dragged by the dent: ({dx}, {dy})"
        );
    }

    /// A driven block under a soft ball: the block goes up at 120 px
    /// a second and turns, and gravity does not stop it. The ball on
    /// it goes up with it.
    const LIFT: &str = r##"
use game;
use squish;

squish::gravity(0.0, -900.0);
let lift = squish::block(500.0px, 300.0px, 200.0px, 20.0px);
let side = squish::block(800.0px, 300.0px, 20.0px, 20.0px);
squish::tilt(side, 1.0);
let b = squish::ball(500.0px, 340.0px, 20.0px, 14.0, 8.0px)!;
while !game::quitting() {
    squish::drive(lift, 0.0, 120.0, 0.0);
    squish::drive(side, 0.0, 0.0, 2.0);
    squish::step();
    let p = squish::pos(b);
    game::text(10.0px, 10.0px, f"{squish::pos(lift).y} {p.y} {squish::turn(side)}", 12.0px, "#000000");
    game::yield_frame();
}
"##;

    // r[verify squish.drive]
    #[test]
    fn a_driven_body_keeps_its_motion_and_lifts_a_ball() {
        let texts = run(LIFT, 60);
        let (lift_y, ball_y, turn) = numbers(&texts)[59];
        // one second at 120 px a second
        assert!((lift_y - 420.0).abs() < 4.0, "the block is at {lift_y}");
        assert!(ball_y > lift_y + 10.0 && ball_y < lift_y + 60.0, "ball {ball_y}, block {lift_y}");
        // `tilt` set 1 radian, then one second at 2 radians a second
        assert!((turn - 3.0).abs() < 0.05, "the side block is turned {turn}, not 3");
    }

    /// Two tanks. Tank 0 has no gravity and a ball that stays. The new
    /// tank has gravity and a ball in the same place, which falls. The
    /// program steps the new tank ten times for each frame.
    const TANKS: &str = r##"
use game;
use squish;

let a = squish::ball(500.0px, 360.0px, 20.0px, 14.0, 8.0px)!;
let side = squish::tank();
squish::enter(side);
squish::gravity(0.0, -900.0);
let b = squish::ball(500.0px, 360.0px, 20.0px, 14.0, 8.0px)!;
squish::enter(0);
while !game::quitting() {
    squish::step();
    let pa = squish::pos(a);
    let gone = squish::pos(b);
    squish::enter(side);
    for _i in 0 .. 10 { squish::step(); }
    let pb = squish::pos(b);
    let n = squish::count();
    squish::enter(0);
    game::text(10.0px, 10.0px, f"{pa.y} {pb.y} {gone.y + n * 1.0px}", 12.0px, "#000000");
    game::yield_frame();
}
"##;

    // r[verify squish.tank]
    #[test]
    fn a_tank_is_a_world_of_its_own() {
        let mut g = Game::compile(TANKS).unwrap();
        let row = |g: &mut Game| -> (f64, f64, f64) {
            let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
            let DrawPrim::Text { text, .. } = &prims[0] else {
                panic!()
            };
            let v: Vec<f64> = text.split(' ').map(|s| s.parse().unwrap()).collect();
            (v[0], v[1], v[2])
        };
        let mut first = Vec::new();
        for _ in 0..6 {
            first.push(row(&mut g));
        }
        let (a, b, other) = first[5];
        // The ball in tank 0 has not moved. A body of the other tank is
        // not there (its `pos` is 0), and that tank holds one body.
        assert!((a - 360.0).abs() < 1.0, "the ball in tank 0 moved to {a}");
        assert_eq!(other, 1.0, "tank 0 sees the other tank's ball");
        // Sixty steps of gravity: the ball in the other tank is far down.
        assert!(b < 0.0, "the ball in the new tank is at {b}");
        // A snapshot holds every tank, and which one the program is in.
        let snap = g.snapshot().unwrap();
        let mut after = Vec::new();
        for _ in 0..4 {
            after.push(row(&mut g));
        }
        g.restore(&snap).unwrap();
        let mut again = Vec::new();
        for _ in 0..4 {
            again.push(row(&mut g));
        }
        assert_eq!(after, again);
    }

    const SNAP: &str = r##"
use game;
use squish;

let b = squish::ball(500.0px, 360.0px, 40.0px, 14.0, 10.0px)!;
while !game::quitting() {
    squish::kick(b, 60.0, 0.0);
    squish::step();
    let p = squish::pos(b);
    game::text(10.0px, 10.0px, f"{p.x}", 12.0px, "#000000");
    game::yield_frame();
}
"##;

    #[test]
    fn snapshot_restores_physics() {
        let mut g = Game::compile(SNAP).unwrap();
        let x_of = |g: &mut Game| -> f64 {
            let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
            let DrawPrim::Text { text, .. } = &prims[0] else {
                panic!()
            };
            text.parse().unwrap()
        };
        let mut first = Vec::new();
        for _ in 0..10 {
            first.push(x_of(&mut g));
        }
        let snap = g.snapshot().unwrap();
        for _ in 0..8 {
            first.push(x_of(&mut g));
        }
        g.restore(&snap).unwrap();
        // The rerun must land back on the checkpoint's trajectory,
        // the world serializes whole (warm-start state and all), so
        // restored frames reproduce the originals exactly.
        for i in 10..18 {
            let redo = x_of(&mut g);
            assert_eq!(redo, first[i], "restored frame {i} diverged");
        }
    }

    /// A soft ball falls through a pinned sensor block, then lands on a
    /// pinned solid block; a rigid disc lands beside it. Each frame
    /// prints "y_soft y_disc began ended" from `squish::hits`.
    const RIGID: &str = r##"
use game;
use squish;

squish::gravity(0.0, -900.0);
let ball = squish::ball(300.0px, 500.0px, 20.0px, 12.0, 10.0px)!;
let port = squish::block(300.0px, 380.0px, 120.0px, 30.0px);
squish::anchor(port, true);
squish::sense(port, true);
let floor = squish::block(400.0px, 200.0px, 600.0px, 40.0px);
squish::anchor(floor, true);
let rock = squish::disc(500.0px, 500.0px, 20.0px);
let began = 0;
let ended = 0;
let port_in = 0;
let rock_floor = 0;
while !game::quitting() {
    squish::step();
    for h in squish::hits() {
        if h.began { began += 1; } else { ended += 1; }
        if h.began && h.a == ball && h.b == port { port_in += 1; }
        if h.began && h.a == floor && h.b == rock { rock_floor += 1; }
    }
    let p = squish::pos(ball);
    let q = squish::pos(rock);
    game::text(10.0px, 10.0px, f"{p.y} {q.y} {began} {ended} {port_in} {rock_floor}", 12.0px, "#000000");
    game::yield_frame();
}
"##;

    fn last_row(src: &str, frames: usize) -> Vec<f64> {
        let texts = run(src, frames);
        texts
            .last()
            .unwrap()
            .split(' ')
            .map(|s| s.parse().unwrap())
            .collect()
    }

    // r[verify squish.rigid]
    // r[verify squish.sense]
    // r[verify squish.hits]
    #[test]
    fn soft_ball_passes_a_sensor_and_rests_on_a_block() {
        let v = last_row(RIGID, 180);
        // The ball fell through the port (y 380) and came to rest on
        // the floor block, whose top is at y 220.
        assert!(v[0] < 300.0 && v[0] > 215.0, "ball y {}", v[0]);
        // The rigid disc rests on the same floor.
        assert!(v[1] < 300.0 && v[1] > 215.0, "disc y {}", v[1]);
        // The port saw the soft ball enter once, and leave.
        assert_eq!(v[4], 1.0, "port entries: {v:?}");
        assert!(v[3] >= 1.0, "nothing ever stopped touching: {v:?}");
        // Rapier's own event reported the rigid disc on the floor.
        assert!(v[5] >= 1.0, "disc never hit the floor: {v:?}");
    }

    const GRIP: &str = r##"
use game;
use squish;

squish::gravity(0.0, -900.0);
let rock = squish::disc(200.0px, 300.0px, 20.0px);
let ball = squish::ball(200.0px, 500.0px, 20.0px, 12.0, 10.0px)!;
let g1 = squish::grip(rock, 200.0px, 300.0px);
let g2 = squish::grip(ball, 200.0px, 500.0px);
let f = 0;
let under = 0;
while !game::quitting() {
    if f < 60 {
        squish::aim(g1, 600.0px, 300.0px);
        squish::aim(g2, 600.0px, 500.0px);
    }
    if f == 60 { squish::release(g1); squish::release(g2); }
    squish::step();
    let a = squish::pos(rock);
    let b = squish::pos(ball);
    if f == 59 { under = squish::at(a.x, a.y).len(); }
    game::text(10.0px, 10.0px, f"{a.x} {a.y} {b.x} {b.y} {under}", 12.0px, "#000000");
    f += 1;
    game::yield_frame();
}
"##;

    // r[verify squish.grip]
    // r[verify squish.at]
    #[test]
    fn grip_carries_both_kinds_and_release_lets_them_fall() {
        let held = last_row(GRIP, 60);
        // One second of pull brings both bodies to the target and grips
        // them up against gravity.
        assert!((held[0] - 600.0).abs() < 25.0, "rigid x {}", held[0]);
        assert!((held[1] - 300.0).abs() < 40.0, "rigid sagged to {}", held[1]);
        assert!((held[2] - 600.0).abs() < 25.0, "soft x {}", held[2]);
        assert!((held[3] - 500.0).abs() < 40.0, "soft sagged to {}", held[3]);
        assert_eq!(held[4], 1.0, "squish::at missed the held disc");
        let free = last_row(GRIP, 100);
        assert!(free[1] < held[1] - 100.0, "rigid didn't fall: {}", free[1]);
        assert!(free[3] < held[3] - 100.0, "soft didn't fall: {}", free[3]);
    }

    const FAST: &str = r##"
use game;
use squish;

let ball = squish::ball(100.0px, 300.0px, 20.0px, 12.0, 8.0px)!;
let rock = squish::disc(100.0px, 500.0px, 20.0px);
squish::push(ball, 1500.0, 0.0);
squish::push(rock, 1500.0, 0.0);
while !game::quitting() {
    squish::step();
    game::text(10.0px, 10.0px, f"{squish::pos(ball).x} {squish::pos(rock).x}", 12.0px, "#000000");
    game::yield_frame();
}
"##;

    const REST: &str = r##"
use game;
use squish;

squish::gravity(0.0, -900.0);
let floor = squish::block(300.0px, 200.0px, 400.0px, 40.0px);
squish::anchor(floor, true);
let small = squish::ball(220.0px, 300.0px, 16.0px, 14.0, 8.0px)!;
let big = squish::ball(380.0px, 320.0px, 34.0px, 14.0, 8.0px)!;
while !game::quitting() {
    squish::step();
    let a = if squish::touching(small, floor) { 1 } else { 0 };
    let b = if squish::touching(big, floor) { 1 } else { 0 };
    game::text(10.0px, 10.0px, f"{a} {b}", 12.0px, "#000000");
    game::yield_frame();
}
"##;

    // r[verify squish.hits]
    #[test]
    fn a_ball_at_rest_on_a_block_touches_it_whatever_its_size() {
        let v = last_row(REST, 150);
        assert_eq!(v[0], 1.0, "the small ball at rest does not touch");
        assert_eq!(v[1], 1.0, "the big ball at rest does not touch");
    }

    // r[verify squish.speed]
    #[test]
    fn a_body_can_move_faster_than_400_px_a_second() {
        // Half a second at 1500 px/s is 750 px. Under rapier's default
        // cap both bodies stopped at 200.
        let v = last_row(FAST, 30);
        assert!(v[0] > 100.0 + 600.0, "soft ball only reached {}", v[0]);
        assert!(v[1] > 100.0 + 600.0, "rigid disc only reached {}", v[1]);
    }

    // r[verify squish.rigid]
    #[test]
    fn snapshot_restores_rigid_layer() {
        let mut g = Game::compile(GRIP).unwrap();
        let row = |g: &mut Game| -> String {
            let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
            let DrawPrim::Text { text, .. } = &prims[0] else {
                panic!()
            };
            text.clone()
        };
        let mut first = Vec::new();
        for _ in 0..30 {
            first.push(row(&mut g));
        }
        let snap = g.snapshot().unwrap();
        for _ in 0..50 {
            first.push(row(&mut g));
        }
        g.restore(&snap).unwrap();
        // Holds, targets and rigid bodies all ride the snapshot: the
        // rerun crosses the release at frame 60 and stays identical.
        for i in 30..80 {
            assert_eq!(row(&mut g), first[i], "restored frame {i} diverged");
        }
    }
}
