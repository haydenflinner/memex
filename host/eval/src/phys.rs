//! `phys::`, rigid-body physics in a program, over Rapier 3D.
//!
//! ```lina
//! use game;
//! use phys;
//!
//! phys::body("floor", "fixed", 0.0, 0.0, 0.0);
//! phys::collider("floor", "box", [10.0, 0.1, 10.0]);
//! phys::body("ball", "dynamic", 0.0, 4.0, 0.0);
//! phys::collider("ball", "ball", [0.5], 0.8);
//! while !game::quitting() {
//!     phys::step(1.0 / 60.0);
//!     let p = phys::pose("ball");
//!     scene::xf("ball", p.x, p.y, p.z);
//!     game::yield_frame();
//! }
//! ```
//!
//! The world lives in the VM's [`PhysIo`] fixture: Rapier's own
//! serde-able `PhysicsWorld`, plus the program's names for its bodies.
//! Every call is synchronous, so `phys::pose` and `phys::raycast` answer
//! in the same frame, the same way in a game session, the notebook pass
//! and a headless check. `phys::snapshot()` serializes the whole world
//! (warm-start state included) to a string and `phys::restore` puts it
//! back, so a step after a restore repeats the original step bit for bit:
//! the seam a rollback session needs.
//!
//! Units are metres, seconds and kilograms; y is up (the 3D convention
//! `scene::` shares), unlike the y-down page plane.
//!
//! A 2D game uses the same world. `phys::body2d` makes a body that moves
//! only in the z = 0 plane and turns only about z (Rapier's locked axes),
//! so a `game::` page gets planar rigid bodies without a second engine;
//! `PhysPose.angle` is the turn about z. Named joints
//! (`phys::hinge`, `phys::spring`) take motors and come apart with
//! `phys::unjoin`, which is what an articulated fighter rig or a
//! spring-damped jelly needs.

use std::cell::RefCell;
use std::collections::BTreeMap;

use base64::Engine as _;
use lina::vm::{api::Api, Ctx};
use lina::{native, LinaStruct};
use rapier3d::prelude::*;

/// A body's pose and velocity, `phys::pose(id)`.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct PhysPose {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// Orientation quaternion.
    pub qx: f64,
    pub qy: f64,
    pub qz: f64,
    pub qw: f64,
    /// Linear velocity, m/s.
    pub vx: f64,
    pub vy: f64,
    pub vz: f64,
    /// Heading about +Y, radians (0 faces −Z), from the quaternion.
    pub yaw: f64,
    /// Turn about +Z, radians (0 is the body's +X along world +X): the
    /// angle of a `phys::body2d` body.
    pub angle: f64,
    /// Angular velocity, rad/s.
    pub wx: f64,
    pub wy: f64,
    pub wz: f64,
}

/// The first thing a ray hit, `phys::raycast`.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct PhysHit {
    /// The body's name, or `""` for a collider with no body.
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// The surface normal at the hit.
    pub nx: f64,
    pub ny: f64,
    pub nz: f64,
    /// Distance along the (normalized) ray.
    pub dist: f64,
}

/// Two bodies touching this step, `phys::contacts()`, names in order.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct PhysContact {
    pub a: String,
    pub b: String,
}

/// The program's world: Rapier's state and the names it gave bodies.
#[derive(serde::Serialize, serde::Deserialize)]
struct PhysState {
    world: PhysicsWorld,
    bodies: BTreeMap<String, RigidBodyHandle>,
    /// Joints the program named (`phys::hinge`, `phys::spring`).
    #[serde(default)]
    joints: BTreeMap<String, ImpulseJointHandle>,
    /// A body or collider changed since the last step or query, so the
    /// broad phase does not know it yet. `phys::raycast` and
    /// `phys::contacts` refresh collision detection first: a ray cast
    /// right after building a course meets it.
    #[serde(skip)]
    dirty: bool,
}

impl PhysState {
    /// Rapier drops a body's joints with the body: forget their names too.
    fn prune_joints(&mut self) {
        let live = &self.world.impulse_joints;
        self.joints.retain(|_, h| live.get(*h).is_some());
    }

    /// Bring collision detection up to date with edits made since the
    /// last step, without advancing time.
    fn refresh(&mut self) {
        if self.dirty {
            self.world.detect_collisions(&(), &());
            self.dirty = false;
        }
    }
}

impl Default for PhysState {
    fn default() -> Self {
        let mut world = PhysicsWorld::new();
        world.integration_parameters.dt = 1.0 / 60.0;
        PhysState { world, bodies: BTreeMap::new(), joints: BTreeMap::new(), dirty: false }
    }
}

/// Per-VM physics fixture. No `Gc` handles inside.
#[derive(Default)]
pub struct PhysIo {
    st: RefCell<PhysState>,
}

fn st<'gc>(ctx: Ctx<'gc>) -> std::cell::RefMut<'gc, PhysState> {
    ctx.fixture::<PhysIo>().st.borrow_mut()
}

fn v3(x: f64, y: f64, z: f64) -> Vector {
    Vector::new(x as Real, y as Real, z as Real)
}

fn handle(ctx: Ctx, s: &PhysState, id: &str, native: &str) -> Option<RigidBodyHandle> {
    let h = s.bodies.get(id).copied();
    if h.is_none() {
        ctx.warn(&format!("`phys::{native}`: no body named `{id}` (make it with `phys::body`)"));
    }
    h
}

fn name_of(s: &PhysState, h: Option<RigidBodyHandle>) -> String {
    let Some(h) = h else { return String::new() };
    s.bodies.iter().find(|(_, b)| **b == h).map(|(n, _)| n.clone()).unwrap_or_default()
}

/// `phys::gravity(x, y, z)`. The world starts at `0, -9.81, 0`.
#[native]
#[effects(doc)]
fn gravity<'gc>(ctx: Ctx<'gc>, x: f64, y: f64, z: f64) {
    st(ctx).world.gravity = v3(x, y, z);
}

/// `phys::body(id, kind, x, y, z, yaw?)`. A rigid body named `id`:
/// `"dynamic"` (moved by forces), `"fixed"` (never moves) or
/// `"kinematic"` (moved only by `phys::move`). Re-declaring a name
/// removes the old body and its colliders first.
// r[impl phys.body]
#[native]
#[effects(doc)]
fn body<'gc>(ctx: Ctx<'gc>, id: &str, kind: &str, x: f64, y: f64, z: f64, yaw: Option<f64>) {
    let builder = match kind {
        "fixed" | "static" => RigidBodyBuilder::fixed(),
        "kinematic" => RigidBodyBuilder::kinematic_position_based(),
        "dynamic" => RigidBodyBuilder::dynamic(),
        other => {
            ctx.warn(&format!("`phys::body`: kind `{other}` is not dynamic, fixed or kinematic"));
            return;
        }
    };
    let rot = Rotation::from_rotation_y(yaw.unwrap_or(0.0) as Real);
    let rb = builder.translation(v3(x, y, z)).rotation(rot.to_scaled_axis()).build();
    let mut s = st(ctx);
    if let Some(old) = s.bodies.remove(id) {
        s.world.remove_body(old);
    }
    let h = s.world.insert_body(rb);
    s.bodies.insert(id.to_string(), h);
    s.prune_joints();
    s.dirty = true;
}

/// `phys::body2d(id, kind, x, y, angle?)`. A body for a 2D game: it
/// moves only in the z = 0 plane and turns only about z. Shapes are the
/// same as in 3D (a `"box"` `[hx, hy]` gets a 0.5 m half depth), and
/// every other native works on it unchanged. `angle` is radians
/// counter-clockwise, y up.
// r[impl phys.body2d]
#[native]
#[effects(doc)]
fn body2d<'gc>(ctx: Ctx<'gc>, id: &str, kind: &str, x: f64, y: f64, angle: Option<f64>) {
    let builder = match kind {
        "fixed" | "static" => RigidBodyBuilder::fixed(),
        "kinematic" => RigidBodyBuilder::kinematic_position_based(),
        "dynamic" => RigidBodyBuilder::dynamic(),
        other => {
            ctx.warn(&format!("`phys::body2d`: kind `{other}` is not dynamic, fixed or kinematic"));
            return;
        }
    };
    let rot = Rotation::from_rotation_z(angle.unwrap_or(0.0) as Real);
    let rb = builder
        .translation(v3(x, y, 0.0))
        .rotation(rot.to_scaled_axis())
        .locked_axes(LockedAxes::TRANSLATION_LOCKED_Z | LockedAxes::ROTATION_LOCKED_X | LockedAxes::ROTATION_LOCKED_Y)
        .build();
    let mut s = st(ctx);
    if let Some(old) = s.bodies.remove(id) {
        s.world.remove_body(old);
    }
    let h = s.world.insert_body(rb);
    s.bodies.insert(id.to_string(), h);
    s.prune_joints();
    s.dirty = true;
}

/// `phys::collider(id, shape, dims, bounce?, friction?, density?)`.
/// Attach a shape to body `id`: `"ball"` `[r]`, `"box"` `[hx, hy, hz]`
/// (half extents), `"capsule"` `[r, half_height]` (along Y),
/// `"cylinder"` `[r, half_height]` or `"hull"` `[x0, y0, z0, x1, …]`, the
/// convex hull of points in the body's own frame (a ramp, a wedge, a
/// slab at any angle). `bounce` is restitution 0..1 (0),
/// `friction` 0.5, `density` 1 kg/m³.
// r[impl phys.collider]
#[native]
#[effects(doc)]
fn collider<'gc>(ctx: Ctx<'gc>, id: &str, shape: &str, dims: Vec<f64>, bounce: Option<f64>, friction: Option<f64>, density: Option<f64>) {
    let d = |i: usize| dims.get(i).copied().unwrap_or(0.5) as Real;
    let builder = match shape {
        "ball" | "sphere" => ColliderBuilder::ball(d(0)),
        "box" | "cuboid" => ColliderBuilder::cuboid(d(0), d(1), d(2)),
        "capsule" => ColliderBuilder::capsule_y(d(1), d(0)),
        "cylinder" => ColliderBuilder::cylinder(d(1), d(0)),
        "hull" => {
            let pts: Vec<Vector> = dims.chunks_exact(3).map(|c| v3(c[0], c[1], c[2])).collect();
            match ColliderBuilder::convex_hull(&pts) {
                Some(b) => b,
                None => {
                    ctx.warn("`phys::collider`: a hull needs at least four points that are not flat");
                    return;
                }
            }
        }
        other => {
            ctx.warn(&format!("`phys::collider`: shape `{other}` is not ball, box, capsule, cylinder or hull"));
            return;
        }
    };
    let col = builder
        .restitution(bounce.unwrap_or(0.0) as Real)
        .friction(friction.unwrap_or(0.5) as Real)
        .density(density.unwrap_or(1.0) as Real)
        .build();
    let mut s = st(ctx);
    let Some(h) = handle(ctx, &s, id, "collider") else { return };
    s.world.insert_collider(col, Some(h));
    s.dirty = true;
}

/// `phys::joint(a, b, x, y, z)`. Pin bodies `a` and `b` together with
/// a ball joint at the world point `x, y, z`: they keep that point
/// shared and swing freely about it.
// r[impl phys.joint]
#[native]
#[effects(doc)]
fn joint<'gc>(ctx: Ctx<'gc>, a: &str, b: &str, x: f64, y: f64, z: f64) {
    let mut s = st(ctx);
    let (Some(ha), Some(hb)) = (handle(ctx, &s, a, "joint"), handle(ctx, &s, b, "joint")) else { return };
    let at = v3(x, y, z);
    let la = at - s.world.bodies[ha].translation();
    let lb = at - s.world.bodies[hb].translation();
    let ra = *s.world.bodies[ha].rotation();
    let rb = *s.world.bodies[hb].rotation();
    let j = SphericalJointBuilder::new().local_anchor1(ra.inverse() * la).local_anchor2(rb.inverse() * lb);
    s.world.insert_impulse_joint(ha, hb, j);
}

/// Name a joint, replacing (and removing) an older joint of that name.
fn name_joint(s: &mut PhysState, name: &str, h: ImpulseJointHandle) {
    if let Some(old) = s.joints.insert(name.to_string(), h) {
        s.world.remove_impulse_joint(old);
    }
}

/// Join `a` and `b` with a revolute joint at `at` about the world `axis`.
#[allow(clippy::too_many_arguments)]
fn make_hinge(ctx: Ctx, native: &str, name: &str, a: &str, b: &str, at: Vector, axis: Vector, limits: Option<[f64; 2]>) {
    let mut s = st(ctx);
    let (Some(ha), Some(hb)) = (handle(ctx, &s, a, native), handle(ctx, &s, b, native)) else { return };
    if axis.length() <= 0.0 {
        ctx.warn(&format!("`phys::{native}`: the axis is zero"));
        return;
    }
    let axis = axis.normalize();
    let ra = *s.world.bodies[ha].rotation();
    let rb = *s.world.bodies[hb].rotation();
    let la = ra.inverse() * (at - s.world.bodies[ha].translation());
    let lb = rb.inverse() * (at - s.world.bodies[hb].translation());
    // Both local frames are the same world frame at join time (its X
    // along the axis), so the hinge's angle is 0 in the pose it was made.
    let frame = Rotation::from_rotation_arc(Vector::X, axis);
    let mut gj: GenericJoint = RevoluteJointBuilder::new(axis).contacts_enabled(false).build().into();
    gj.set_local_frame1(Pose::from_parts(la, ra.inverse() * frame));
    gj.set_local_frame2(Pose::from_parts(lb, rb.inverse() * frame));
    if let Some([lo, hi]) = limits {
        gj.set_limits(JointAxis::AngX, [lo.min(hi) as Real, lo.max(hi) as Real]);
    }
    let h = s.world.insert_impulse_joint(ha, hb, gj);
    name_joint(&mut s, name, h);
}

/// `phys::hinge(name, a, b, x, y, z, axis, limits?)`. A revolute joint
/// named `name` between bodies `a` and `b` at the world point `x, y, z`,
/// turning about the world `axis` `[ax, ay, az]`. `limits` `[lo, hi]`
/// bound the turn of `b` relative to `a`, in radians from the pose they
/// had when joined. The two bodies do not collide with each other.
/// `phys::motor` drives it.
// r[impl phys.hinge]
#[native]
#[effects(doc)]
#[allow(clippy::too_many_arguments)]
fn hinge<'gc>(ctx: Ctx<'gc>, name: &str, a: &str, b: &str, x: f64, y: f64, z: f64, axis: Vec<f64>, limits: Option<Vec<f64>>) {
    let ax = v3(axis.first().copied().unwrap_or(0.0), axis.get(1).copied().unwrap_or(0.0), axis.get(2).copied().unwrap_or(0.0));
    let lim = limits.filter(|l| l.len() >= 2).map(|l| [l[0], l[1]]);
    make_hinge(ctx, "hinge", name, a, b, v3(x, y, z), ax, lim);
}

/// `phys::pin(name, a, b, x, y, lo?, hi?)`. The 2D hinge: bodies `a`
/// and `b` (usually `phys::body2d` bodies) joined at `x, y` and turning
/// about z, optionally limited to `lo..hi` radians.
///
/// It locks only the shared point. A `phys::body2d` body already cannot
/// turn about x or y, so that is a hinge about z. A revolute joint
/// between two such bodies is not: once the point sits off the first
/// body's centre and the second turns faster than about 2 rad/s, Rapier
/// 0.36 puts energy into the pair and the rig flies apart in one step.
/// The joint frame is the world frame at join time, so its z angle is
/// the turn of `b` relative to `a` from the pose they were joined in.
// r[impl phys.pin]
#[native]
#[effects(doc)]
#[allow(clippy::too_many_arguments)]
fn pin<'gc>(ctx: Ctx<'gc>, name: &str, a: &str, b: &str, x: f64, y: f64, lo: Option<f64>, hi: Option<f64>) {
    let mut s = st(ctx);
    let (Some(ha), Some(hb)) = (handle(ctx, &s, a, "pin"), handle(ctx, &s, b, "pin")) else { return };
    let at = v3(x, y, 0.0);
    let ra = *s.world.bodies[ha].rotation();
    let rb = *s.world.bodies[hb].rotation();
    let la = ra.inverse() * (at - s.world.bodies[ha].translation());
    let lb = rb.inverse() * (at - s.world.bodies[hb].translation());
    let mut gj = GenericJointBuilder::new(JointAxesMask::LIN_AXES)
        .contacts_enabled(false)
        .local_frame1(Pose::from_parts(la, ra.inverse()))
        .local_frame2(Pose::from_parts(lb, rb.inverse()))
        .build();
    if let (Some(lo), Some(hi)) = (lo, hi) {
        gj.set_limits(JointAxis::AngZ, [lo.min(hi) as Real, lo.max(hi) as Real]);
    }
    let h = s.world.insert_impulse_joint(ha, hb, gj);
    name_joint(&mut s, name, h);
}

/// The axis a joint's motor turns: x for a `phys::hinge` (a revolute
/// joint, whose frame has x along its axis), z for a `phys::pin`.
fn motor_axis(j: &GenericJoint) -> JointAxis {
    if j.locked_axes.contains(JointAxesMask::ANG_Y) { JointAxis::AngX } else { JointAxis::AngZ }
}

/// `phys::spring(name, a, b, rest, stiffness, damping)`. A spring named
/// `name` between the centres of bodies `a` and `b`: it pulls them
/// toward `rest` metres apart with `stiffness` and loses energy with
/// `damping` (both per unit mass: Rapier's acceleration-based model).
/// A ring of balls on springs is a jelly that squashes and recovers.
// r[impl phys.spring]
#[native]
#[effects(doc)]
fn spring<'gc>(ctx: Ctx<'gc>, name: &str, a: &str, b: &str, rest: f64, stiffness: f64, damping: f64) {
    let mut s = st(ctx);
    let (Some(ha), Some(hb)) = (handle(ctx, &s, a, "spring"), handle(ctx, &s, b, "spring")) else { return };
    let j = SpringJointBuilder::new(rest.max(0.0) as Real, stiffness.max(0.0) as Real, damping.max(0.0) as Real)
        .spring_model(MotorModel::AccelerationBased)
        .contacts_enabled(true);
    let h = s.world.insert_impulse_joint(ha, hb, j);
    name_joint(&mut s, name, h);
}

/// `phys::motor(name, target, stiffness, damping, max?)`. Drive hinge
/// `name` toward the angle `target` (radians, relative to its pose when
/// joined) like a damped spring: a muscle. `max` caps the torque.
/// `stiffness` and `damping` of 0 make the joint limp again.
// r[impl phys.motor]
#[native]
#[effects(doc)]
fn motor<'gc>(ctx: Ctx<'gc>, name: &str, target: f64, stiffness: f64, damping: f64, max: Option<f64>) {
    let mut s = st(ctx);
    let Some(h) = s.joints.get(name).copied() else {
        ctx.warn(&format!("`phys::motor`: no joint named `{name}` (make it with `phys::hinge` or `phys::pin`)"));
        return;
    };
    let Some(j) = s.world.impulse_joints.get_mut(h, true) else { return };
    let axis = motor_axis(&j.data);
    j.data.set_motor(axis, target as Real, 0.0, stiffness.max(0.0) as Real, damping.max(0.0) as Real);
    j.data.set_motor_max_force(axis, max.map_or(Real::MAX, |m| m.max(0.0) as Real));
}

/// `phys::unjoin(name)`. Take the named joint out: the bodies come apart.
// r[impl phys.unjoin]
#[native]
#[effects(doc)]
fn unjoin<'gc>(ctx: Ctx<'gc>, name: &str) {
    let mut s = st(ctx);
    if let Some(h) = s.joints.remove(name) {
        s.world.remove_impulse_joint(h);
    }
}

/// `phys::joined(name)`. Whether the named joint still holds.
#[native]
#[effects(doc)]
fn joined<'gc>(ctx: Ctx<'gc>, name: &str) -> bool {
    let s = st(ctx);
    s.joints.get(name).is_some_and(|h| s.world.impulse_joints.get(*h).is_some())
}

/// `phys::impulse(id, x, y, z)`. Kick body `id` by an impulse (N·s).
// r[impl phys.impulse]
#[native]
#[effects(doc)]
fn impulse<'gc>(ctx: Ctx<'gc>, id: &str, x: f64, y: f64, z: f64) {
    let mut s = st(ctx);
    let Some(h) = handle(ctx, &s, id, "impulse") else { return };
    s.world.bodies[h].apply_impulse(v3(x, y, z), true);
}

/// `phys::impulse_at(id, ix, iy, iz, px, py, pz)`. Kick body `id` by an
/// impulse applied at the world point `p`, so it also turns.
// r[impl phys.impulse_at]
#[native]
#[effects(doc)]
#[allow(clippy::too_many_arguments)]
fn impulse_at<'gc>(ctx: Ctx<'gc>, id: &str, ix: f64, iy: f64, iz: f64, px: f64, py: f64, pz: f64) {
    let mut s = st(ctx);
    let Some(h) = handle(ctx, &s, id, "impulse_at") else { return };
    s.world.bodies[h].apply_impulse_at_point(v3(ix, iy, iz), v3(px, py, pz), true);
}

/// `phys::torque(id, x, y, z)`. Twist body `id` by an angular impulse
/// (N·m·s) about the world axis `x, y, z`; a 2D body turns by the z part.
// r[impl phys.torque]
#[native]
#[effects(doc)]
fn torque<'gc>(ctx: Ctx<'gc>, id: &str, x: f64, y: f64, z: f64) {
    let mut s = st(ctx);
    let Some(h) = handle(ctx, &s, id, "torque") else { return };
    s.world.bodies[h].apply_torque_impulse(v3(x, y, z), true);
}

/// `phys::spin(id, x, y, z)`. Set body `id`'s angular velocity (rad/s).
#[native]
#[effects(doc)]
fn spin<'gc>(ctx: Ctx<'gc>, id: &str, x: f64, y: f64, z: f64) {
    let mut s = st(ctx);
    let Some(h) = handle(ctx, &s, id, "spin") else { return };
    s.world.bodies[h].set_angvel(v3(x, y, z), true);
}

/// `phys::turn(id, angle)`. Set a 2D body's angle about z (radians),
/// keeping its position; on a 3D body, the same turn about world z.
#[native]
#[effects(doc)]
fn turn<'gc>(ctx: Ctx<'gc>, id: &str, angle: f64) {
    let mut s = st(ctx);
    let Some(h) = handle(ctx, &s, id, "turn") else { return };
    s.world.bodies[h].set_rotation(Rotation::from_rotation_z(angle as Real), true);
    s.dirty = true;
}

/// `phys::damping(id, linear, angular)`. How fast body `id` loses speed
/// and spin when nothing pushes it (per second; 0 is none).
#[native]
#[effects(doc)]
fn damping<'gc>(ctx: Ctx<'gc>, id: &str, linear: f64, angular: f64) {
    let mut s = st(ctx);
    let Some(h) = handle(ctx, &s, id, "damping") else { return };
    let b = &mut s.world.bodies[h];
    b.set_linear_damping(linear.max(0.0) as Real);
    b.set_angular_damping(angular.max(0.0) as Real);
}

/// `phys::groups(id, member, filter)`. Collision groups for every
/// collider of body `id`, as 32-bit masks: two colliders touch only when
/// each one's `member` bits meet the other's `filter`. A fighter's limbs
/// share a group its own filter leaves out, so they pass through each
/// other and still hit the floor and the other fighter.
// r[impl phys.groups]
#[native]
#[effects(doc)]
fn groups<'gc>(ctx: Ctx<'gc>, id: &str, member: i64, filter: i64) {
    let mut s = st(ctx);
    let Some(h) = handle(ctx, &s, id, "groups") else { return };
    let g = InteractionGroups::new(
        Group::from_bits_truncate(member as u32),
        Group::from_bits_truncate(filter as u32),
        InteractionTestMode::And,
    );
    let cols: Vec<ColliderHandle> = s.world.bodies[h].colliders().to_vec();
    for c in cols {
        if let Some(col) = s.world.colliders.get_mut(c) {
            col.set_collision_groups(g);
        }
    }
}

/// `phys::mass(id)`. Body `id`'s mass in kg (its colliders' density
/// times volume); 0 for a fixed body.
#[native]
#[effects(doc)]
fn mass<'gc>(ctx: Ctx<'gc>, id: &str) -> f64 {
    let s = st(ctx);
    let Some(h) = handle(ctx, &s, id, "mass") else { return 0.0 };
    s.world.bodies[h].mass() as f64
}

/// `phys::velocity(id, x, y, z)`. Set body `id`'s linear velocity.
#[native]
#[effects(doc)]
fn velocity<'gc>(ctx: Ctx<'gc>, id: &str, x: f64, y: f64, z: f64) {
    let mut s = st(ctx);
    let Some(h) = handle(ctx, &s, id, "velocity") else { return };
    s.world.bodies[h].set_linvel(v3(x, y, z), true);
}

/// `phys::move(id, x, y, z)`. Put body `id` at `x, y, z`: a kinematic
/// body slides there over the next step (pushing what it meets), any
/// other body teleports.
#[native]
#[effects(doc)]
fn move_to<'gc>(ctx: Ctx<'gc>, id: &str, x: f64, y: f64, z: f64) {
    let mut s = st(ctx);
    let Some(h) = handle(ctx, &s, id, "move") else { return };
    let b = &mut s.world.bodies[h];
    if b.is_kinematic() {
        b.set_next_kinematic_translation(v3(x, y, z));
    } else {
        b.set_translation(v3(x, y, z), true);
    }
    s.dirty = true;
}

/// `phys::remove(id)`. Take body `id` and its colliders out.
#[native]
#[effects(doc)]
fn remove<'gc>(ctx: Ctx<'gc>, id: &str) {
    let mut s = st(ctx);
    if let Some(h) = s.bodies.remove(id) {
        s.world.remove_body(h);
    }
    s.prune_joints();
    s.dirty = true;
}

/// `phys::step(dt)`. Advance the world by `dt` seconds in one Rapier
/// step (a `use game` frame is `1.0 / 60.0`).
// r[impl phys.step]
#[native]
#[effects(doc)]
fn step<'gc>(ctx: Ctx<'gc>, dt: f64) {
    let mut s = st(ctx);
    s.world.integration_parameters.dt = (dt.clamp(1e-4, 0.25)) as Real;
    s.world.step();
    s.dirty = false;
}

/// `phys::pose(id)`. Body `id`'s position, orientation (quaternion and
/// yaw) and velocity; all zeros (and a warning) for an unknown name.
// r[impl phys.pose]
#[native]
#[effects(doc)]
fn pose<'gc>(ctx: Ctx<'gc>, id: &str) -> PhysPose {
    let s = st(ctx);
    let Some(h) = handle(ctx, &s, id, "pose") else { return PhysPose::default() };
    let b = &s.world.bodies[h];
    let t = b.translation();
    let q = *b.rotation();
    let v = b.linvel();
    let fwd = q * Vector::new(0.0, 0.0, -1.0);
    let side = q * Vector::new(1.0, 0.0, 0.0);
    let w = b.angvel();
    PhysPose {
        x: t.x as f64,
        y: t.y as f64,
        z: t.z as f64,
        qx: q.x as f64,
        qy: q.y as f64,
        qz: q.z as f64,
        qw: q.w as f64,
        vx: v.x as f64,
        vy: v.y as f64,
        vz: v.z as f64,
        yaw: (-(fwd.x as f64)).atan2(-(fwd.z as f64)),
        angle: (side.y as f64).atan2(side.x as f64),
        wx: w.x as f64,
        wy: w.y as f64,
        wz: w.z as f64,
    }
}

/// `phys::raycast(ox, oy, oz, dx, dy, dz, max)`. The first collider the
/// ray from `o` along `d` meets within `max` metres, or `null`.
// r[impl phys.raycast]
#[native]
#[effects(doc)]
#[allow(clippy::too_many_arguments)]
fn raycast<'gc>(ctx: Ctx<'gc>, ox: f64, oy: f64, oz: f64, dx: f64, dy: f64, dz: f64, max: f64) -> Option<PhysHit> {
    let mut s = st(ctx);
    s.refresh();
    let dir = v3(dx, dy, dz);
    let len = dir.length();
    if len <= 0.0 {
        return None;
    }
    let ray = Ray::new(v3(ox, oy, oz), dir / len);
    let (ch, hit) = s.world.cast_ray_and_get_normal(&ray, max as Real, true, QueryFilter::default())?;
    let p = ray.point_at(hit.time_of_impact);
    let parent = s.world.colliders.get(ch).and_then(|c| c.parent());
    Some(PhysHit {
        id: name_of(&s, parent),
        x: p.x as f64,
        y: p.y as f64,
        z: p.z as f64,
        nx: hit.normal.x as f64,
        ny: hit.normal.y as f64,
        nz: hit.normal.z as f64,
        dist: hit.time_of_impact as f64,
    })
}

/// `phys::contacts()`. Every pair of bodies touching after the last
/// step, each pair once, names sorted, the list sorted.
// r[impl phys.contacts]
#[native]
#[effects(doc)]
fn contacts<'gc>(ctx: Ctx<'gc>) -> Vec<PhysContact> {
    let mut s = st(ctx);
    s.refresh();
    let parent = |c: ColliderHandle| s.world.colliders.get(c).and_then(|c| c.parent());
    let mut out: Vec<PhysContact> = s
        .world
        .contact_pairs()
        .filter(|p| p.has_any_active_contact())
        .map(|p| {
            let (a, b) = (name_of(&s, parent(p.collider1)), name_of(&s, parent(p.collider2)));
            if a <= b { PhysContact { a, b } } else { PhysContact { a: b, b: a } }
        })
        .collect();
    out.sort_by(|x, y| (&x.a, &x.b).cmp(&(&y.a, &y.b)));
    out.dedup();
    out
}

/// `phys::snapshot()`. The whole world as a string (base64 of Rapier's
/// own serialization), for `phys::restore`.
// r[impl phys.snapshot]
#[native]
#[effects(doc)]
fn snapshot<'gc>(ctx: Ctx<'gc>) -> String {
    let s = st(ctx);
    match bincode::serialize(&*s) {
        Ok(bytes) => base64::engine::general_purpose::STANDARD.encode(bytes),
        Err(e) => {
            ctx.warn(&format!("`phys::snapshot`: {e}"));
            String::new()
        }
    }
}

/// `phys::restore(snap)`. Put back a world `phys::snapshot` took: the
/// next step repeats exactly what the step after the snapshot did.
// r[impl phys.restore]
#[native]
#[effects(doc)]
fn restore<'gc>(ctx: Ctx<'gc>, snap: &str) {
    let parsed = base64::engine::general_purpose::STANDARD
        .decode(snap.trim())
        .map_err(|e| e.to_string())
        .and_then(|b| bincode::deserialize::<PhysState>(&b).map_err(|e| e.to_string()));
    match parsed {
        Ok(state) => *st(ctx) = state,
        Err(e) => ctx.warn(&format!("`phys::restore`: not a phys snapshot ({e})")),
    }
}

/// `phys::reset()`. An empty world with default gravity.
#[native]
#[effects(doc)]
fn reset<'gc>(ctx: Ctx<'gc>) {
    *st(ctx) = PhysState::default();
}

/// `phys::count()`. How many bodies the world holds.
#[native]
#[effects(doc)]
fn count<'gc>(ctx: Ctx<'gc>) -> i64 {
    st(ctx).bodies.len() as i64
}

/// Install `phys`.
pub fn install<'gc>(api: &mut Api<'_, 'gc>) {
    api.add_adt::<PhysPose>();
    api.add_adt::<PhysHit>();
    api.add_adt::<PhysContact>();
    let mut m = api.module("phys");
    m.add(gravity);
    m.add(body);
    m.add(body2d);
    m.add(collider);
    m.add(joint);
    m.add(hinge);
    m.add(pin);
    m.add(spring);
    m.add(motor);
    m.add(unjoin);
    m.add(joined);
    m.add(impulse);
    m.add(impulse_at);
    m.add(torque);
    m.add(spin);
    m.add(turn);
    m.add(damping);
    m.add(groups);
    m.add(mass);
    m.add(velocity);
    m.add_named("move", move_to);
    m.add(remove);
    m.add(step);
    m.add(pose);
    m.add(raycast);
    m.add(contacts);
    m.add(snapshot);
    m.add(restore);
    m.add(reset);
    m.add(count);
}

#[cfg(test)]
mod tests {
    use crate::game::{Game, Input};
    use crate::DrawPrim;

    /// The frame's text prims, in draw order.
    fn texts(g: &mut Game) -> Vec<String> {
        g.feed_and_frame(Input::default(), vec![])
            .unwrap()
            .into_iter()
            .filter_map(|p| match p {
                DrawPrim::Text { text, .. } => Some(text),
                _ => None,
            })
            .collect()
    }

    const WORLD: &str = r##"
use game;
use phys;

phys::body("floor", "fixed", 0.0, 0.0, 0.0);
phys::collider("floor", "box", [10.0, 0.5, 10.0]);
phys::body("ball", "dynamic", 0.3, 3.0, 0.0);
phys::collider("ball", "ball", [0.4], 0.7);
phys::body("crate", "dynamic", -0.2, 5.0, 0.1);
phys::collider("crate", "box", [0.3, 0.3, 0.3]);
phys::impulse("crate", 0.4, 0.0, -0.2);
let snap = "";
let f = 0;
while !game::quitting() {
    if f == 10 { snap = phys::snapshot(); }
    if f == 40 { phys::restore(snap); }
    phys::step(1.0 / 60.0);
    let a = phys::pose("ball");
    let b = phys::pose("crate");
    game::text(0.0px, 0.0px, f"{a.x} {a.y} {a.z} {b.x} {b.y} {b.z} {b.qw} {b.qx}", 12.0px, "#000000");
    f += 1;
    game::yield_frame();
}
"##;

    // r[verify phys.body] r[verify phys.collider] r[verify phys.step] r[verify phys.pose]
    #[test]
    fn bodies_fall_and_land() {
        let mut g = Game::compile(WORLD).unwrap();
        let mut ys = Vec::new();
        for _ in 0..240 {
            let row = texts(&mut g).remove(0);
            let y: f64 = row.split(' ').nth(1).unwrap().parse().unwrap();
            ys.push(y);
        }
        assert!(ys[5] < 3.0, "the ball falls under gravity: {}", ys[5]);
        // It comes to rest on the floor's top face (y 0.5) at its radius.
        let rest = ys[239];
        assert!((rest - 0.9).abs() < 0.05, "the ball rests on the floor: {rest}");
    }

    // r[verify phys.snapshot] r[verify phys.restore]
    #[test]
    fn restore_repeats_the_steps_after_the_snapshot_bit_for_bit() {
        let mut g = Game::compile(WORLD).unwrap();
        let rows: Vec<String> = (0..80).map(|_| texts(&mut g).remove(0)).collect();
        // Frame 10 snapshots before its step; frame 40 restores before its
        // step, so frame 40+k reruns frame 10+k exactly.
        for k in 0..30 {
            assert_eq!(rows[10 + k], rows[40 + k], "frame {} after restore", 40 + k);
        }
        // And the world moved in between: the rerun is not a frozen pose.
        assert_ne!(rows[10], rows[39]);
    }

    const QUERY: &str = r##"
use game;
use phys;

phys::body("floor", "fixed", 0.0, 0.0, 0.0);
phys::collider("floor", "box", [10.0, 0.5, 10.0]);
phys::body("ball", "dynamic", 2.0, 1.2, 0.0);
phys::collider("ball", "ball", [0.4]);
for i in 0..120 { phys::step(1.0 / 60.0); }
let down = phys::raycast(5.0, 10.0, 5.0, 0.0, -1.0, 0.0, 50.0);
let hit_ball = phys::raycast(2.0, 10.0, 0.0, 0.0, -2.0, 0.0, 50.0);
let miss = phys::raycast(0.0, 10.0, 0.0, 0.0, 1.0, 0.0, 50.0);
let touching = phys::contacts();
while !game::quitting() {
    if let h? = down { game::text(0.0px, 0.0px, f"{h.id} {h.y} {h.ny} {h.dist}", 12.0px, "#000000"); }
    if let h? = hit_ball { game::text(0.0px, 0.0px, f"{h.id} {h.y}", 12.0px, "#000000"); }
    if let _h? = miss { game::text(0.0px, 0.0px, "miss hit", 12.0px, "#000000"); }
    for c in touching { game::text(0.0px, 0.0px, f"{c.a}+{c.b}", 12.0px, "#000000"); }
    game::text(0.0px, 0.0px, f"n {phys::count()}", 12.0px, "#000000");
    game::yield_frame();
}
"##;

    // r[verify phys.raycast] r[verify phys.contacts]
    #[test]
    fn raycast_and_contacts_answer_in_the_same_frame() {
        let mut g = Game::compile(QUERY).unwrap();
        let t = texts(&mut g);
        assert_eq!(t[0], "floor 0.5 1.0 9.5", "{t:?}");
        let ball: Vec<&str> = t[1].split(' ').collect();
        assert_eq!(ball[0], "ball", "{t:?}");
        let top: f64 = ball[1].parse().unwrap();
        assert!((top - 1.3).abs() < 0.05, "the ray meets the ball's top: {top}");
        assert!(!t.iter().any(|s| s == "miss hit"), "an upward ray meets nothing: {t:?}");
        assert!(t.contains(&"ball+floor".to_string()), "{t:?}");
        assert_eq!(t.last().unwrap(), "n 2");
    }

    const JOINT: &str = r##"
use game;
use phys;

phys::gravity(0.0, -9.81, 0.0);
phys::body("hook", "fixed", 0.0, 5.0, 0.0);
phys::collider("hook", "ball", [0.05]);
phys::body("bob", "dynamic", 1.0, 5.0, 0.0);
phys::collider("bob", "ball", [0.1]);
phys::joint("hook", "bob", 0.0, 5.0, 0.0);
while !game::quitting() {
    phys::step(1.0 / 60.0);
    let p = phys::pose("bob");
    let r = (p.x * p.x + (p.y - 5.0) * (p.y - 5.0) + p.z * p.z).sqrt();
    game::text(0.0px, 0.0px, f"{r} {p.y}", 12.0px, "#000000");
    game::yield_frame();
}
"##;

    // r[verify phys.joint]
    #[test]
    fn a_ball_joint_keeps_the_pendulum_length() {
        let mut g = Game::compile(JOINT).unwrap();
        let mut low: f64 = 5.0;
        for _ in 0..90 {
            let row = texts(&mut g).remove(0);
            let mut it = row.split(' ');
            let r: f64 = it.next().unwrap().parse().unwrap();
            let y: f64 = it.next().unwrap().parse().unwrap();
            low = low.min(y);
            assert!((r - 1.0).abs() < 0.05, "the bob stays 1 m from the hook: {r}");
        }
        assert!(low < 4.2, "the bob swings down: {low}");
    }

    const PLANAR: &str = r##"
use game;
use phys;

phys::body2d("floor", "fixed", 0.0, 0.0);
phys::collider("floor", "box", [10.0, 0.5]);
phys::body2d("box", "dynamic", 0.0, 3.0, 0.3);
phys::collider("box", "box", [0.4, 0.2]);
phys::impulse_at("box", 0.5, 0.0, 0.7, 0.0, 3.2, 0.0);
phys::torque("box", 0.0, 0.0, 0.4);
let top = 0.0;
for i in 0..240 {
    phys::step(1.0 / 60.0);
    top = top.max(phys::pose("box").angle.abs());
}
let p = phys::pose("box");
while !game::quitting() {
    game::text(0.0px, 0.0px, f"{p.z} {p.y} {top} {p.angle} {phys::mass("box")}", 12.0px, "#000000");
    game::yield_frame();
}
"##;

    // r[verify phys.body2d] r[verify phys.impulse_at] r[verify phys.torque]
    #[test]
    fn a_2d_body_stays_in_its_plane_and_turns_about_z() {
        let mut g = Game::compile(PLANAR).unwrap();
        let row = texts(&mut g).remove(0);
        let v: Vec<f64> = row.split(' ').map(|x| x.parse().unwrap()).collect();
        assert_eq!(v[0], 0.0, "a z impulse does not move a 2D body off its plane: {row}");
        assert!((v[1] - 0.7).abs() < 0.05, "the box rests on the floor on a long side: {row}");
        assert!(v[2] > 0.3, "the off-centre kick and the torque turned it: {row}");
        // Resting on a long side, its angle is a multiple of pi.
        let k = (v[3] / std::f64::consts::PI).round();
        assert!((v[3] - k * std::f64::consts::PI).abs() < 0.05, "{row}");
        // 0.8 x 0.4 x 1.0 m of density 1.
        assert!((v[4] - 0.32).abs() < 1e-3, "{row}");
    }

    const RIG: &str = r##"
use game;
use phys;

phys::gravity(0.0, 0.0, 0.0);
phys::body2d("base", "fixed", 0.0, 0.0);
phys::collider("base", "ball", [0.1]);
phys::body2d("arm", "dynamic", 0.5, 0.0);
phys::collider("arm", "box", [0.5, 0.05]);
phys::pin("elbow", "base", "arm", 0.0, 0.0, -1.0, 1.0);
phys::motor("elbow", 0.8, 200.0, 30.0);
for i in 0..120 { phys::step(1.0 / 60.0); }
let held = phys::pose("arm");
let snap = phys::snapshot();
phys::motor("elbow", -1.5, 200.0, 30.0);
for i in 0..120 { phys::step(1.0 / 60.0); }
let limited = phys::pose("arm");
phys::restore(snap);
let back = phys::joined("elbow");
phys::motor("elbow", 0.0, 200.0, 30.0);
for i in 0..120 { phys::step(1.0 / 60.0); }
let zeroed = phys::pose("arm");
phys::unjoin("elbow");
let gone = phys::joined("elbow");
phys::body2d("a", "dynamic", -3.0, 0.0);
phys::collider("a", "ball", [0.2]);
phys::body2d("b", "dynamic", -1.0, 0.0);
phys::collider("b", "ball", [0.2]);
phys::spring("s", "a", "b", 0.5, 40.0, 4.0);
for i in 0..300 { phys::step(1.0 / 60.0); }
let gap = phys::pose("b").x - phys::pose("a").x;
while !game::quitting() {
    game::text(0.0px, 0.0px, f"{held.angle} {limited.angle} {back} {zeroed.angle} {gone} {gap}", 12.0px, "#000000");
    game::yield_frame();
}
"##;

    // r[verify phys.hinge] r[verify phys.motor] r[verify phys.unjoin] r[verify phys.spring]
    #[test]
    fn a_motored_hinge_holds_its_angle_and_a_spring_finds_its_rest() {
        let mut g = Game::compile(RIG).unwrap();
        let row = texts(&mut g).remove(0);
        let v: Vec<&str> = row.split(' ').collect();
        let f = |i: usize| v[i].parse::<f64>().unwrap();
        assert!((f(0) - 0.8).abs() < 0.1, "the motor turns the arm to 0.8 rad: {row}");
        assert!(f(1) > -1.1 && f(1) < -0.9, "the limit stops it at -1 rad: {row}");
        assert_eq!(v[2], "true", "the joint's name survives a restore: {row}");
        assert!(f(3).abs() < 0.05, "after the restore the motor still drives it: {row}");
        assert_eq!(v[4], "false", "{row}");
        assert!((f(5) - 0.5).abs() < 0.05, "the spring settles at its rest length: {row}");
    }

    const SHOULDER: &str = r##"
use game;
use phys;

phys::gravity(0.0, 0.0, 0.0);
phys::body2d("t", "dynamic", 0.0, 0.6);
phys::collider("t", "capsule", [0.2, 0.35], 0.0, 1.0, 500.0);
phys::body2d("a", "dynamic", 0.0, 0.595);
phys::collider("a", "capsule", [0.06, 0.19], 0.0, 0.5, 300.0);
phys::pin("sh", "t", "a", 0.0, 0.845);
let fastest = 0.0;
for i in 0..120 {
    phys::spin("a", 0.0, 0.0, 4.0);
    phys::step(1.0 / 60.0);
    let t = phys::pose("t");
    fastest = fastest.max((t.vx * t.vx + t.vy * t.vy).sqrt());
}
let t = phys::pose("t");
let a = phys::pose("a");
let sx = a.x - (0.25 * a.angle.sin());
let sy = a.y + (0.25 * a.angle.cos());
let wx = t.x - (0.245 * t.angle.sin());
let wy = t.y + (0.245 * t.angle.cos());
let gap = ((sx - wx) * (sx - wx) + (sy - wy) * (sy - wy)).sqrt();
while !game::quitting() {
    game::text(0.0px, 0.0px, f"{fastest} {gap}", 12.0px, "#000000");
    game::yield_frame();
}
"##;

    // r[verify phys.pin]
    #[test]
    fn a_pin_off_the_centre_holds_a_fast_limb_without_flinging_the_body() {
        let mut g = Game::compile(SHOULDER).unwrap();
        let row = texts(&mut g).remove(0);
        let v: Vec<f64> = row.split(' ').map(|x| x.parse().unwrap()).collect();
        assert!(v[0] < 2.0, "a limb spun at 4 rad/s moves the torso slowly: {row}");
        assert!(v[1] < 0.02, "the shoulder points stay together: {row}");
    }

    const GROUPS: &str = r##"
use game;
use phys;

phys::gravity(0.0, 0.0, 0.0);
phys::body2d("p", "dynamic", 0.0, 0.0);
phys::collider("p", "ball", [0.5]);
phys::body2d("q", "dynamic", 0.3, 0.0);
phys::collider("q", "ball", [0.5]);
phys::body2d("r", "dynamic", 5.0, 0.0);
phys::collider("r", "ball", [0.5]);
phys::body2d("s", "dynamic", 5.3, 0.0);
phys::collider("s", "ball", [0.5]);
// p and q are one fighter: members of group 2, filtering group 2 out.
phys::groups("p", 2, 1);
phys::groups("q", 2, 1);
phys::step(1.0 / 60.0);
let n = phys::contacts().len();
let first = phys::contacts()[0];
while !game::quitting() {
    game::text(0.0px, 0.0px, f"{n} {first.a}+{first.b}", 12.0px, "#000000");
    game::yield_frame();
}
"##;

    // r[verify phys.groups]
    #[test]
    fn collision_groups_keep_one_rigs_parts_apart() {
        let mut g = Game::compile(GROUPS).unwrap();
        assert_eq!(texts(&mut g).remove(0), "1 r+s");
    }

    const HULL: &str = r##"
use game;
use phys;

// a ramp: a wedge rising along +x, as the hull of six corners
phys::body("ramp", "fixed", 0.0, 0.0, 0.0);
phys::collider("ramp", "hull", [0.0, 0.0, -1.0, 4.0, 0.0, -1.0, 4.0, 2.0, -1.0, 0.0, 0.0, 1.0, 4.0, 0.0, 1.0, 4.0, 2.0, 1.0]);
let h = phys::raycast(2.0, 10.0, 0.0, 0.0, -1.0, 0.0, 50.0);
while !game::quitting() {
    if let p? = h { game::text(0.0px, 0.0px, f"{p.id} {p.y}", 12.0px, "#000000"); }
    game::yield_frame();
}
"##;

    #[test]
    fn a_hull_collider_is_the_shape_its_points_span() {
        let mut g = Game::compile(HULL).unwrap();
        let row = texts(&mut g).remove(0);
        let v: Vec<&str> = row.split(' ').collect();
        assert_eq!(v[0], "ramp", "{row}");
        let y: f64 = v[1].parse().unwrap();
        assert!((y - 1.0).abs() < 0.01, "the ramp's top is 1 m high at its middle: {row}");
    }
}
