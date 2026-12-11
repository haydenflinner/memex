//! The joints-based car rig, shared by the driving demo (`vehicle_joints3`) and the
//! track editor (`track_editor3`, so you can test-drive a track while building it).
//!
//! Strongly inspired by https://github.com/h3r2tic/cornell-mcray/blob/main/src/car.rs
//! (MIT/Apache license).

use rapier3d::prelude::*;

/// Default per-car collision group, for the player's car specifically. Every car
/// needs its *own* group (passed into [`spawn`] as `car_group`) rather than
/// sharing one: a car's own parts must not collide with each other (suspension
/// geometry overlaps by design), but different cars must collide with *each
/// other* -- which membership/filter bitmasks can only express by giving every
/// car a distinct bit (see `spawn`'s doc comment).
pub const CAR_GROUP: Group = Group::GROUP_1;

/// Wheel attachment points in car space, X/Z only (chassis geometry -- track width
/// and wheelbase -- independent of wheel size); Y (axle height) is filled in by
/// [`wheel_params`] from whatever wheel radius the car was spawned with.
const WHEEL_X: [Real; 4] = [0.6874, -0.6874, 0.64, -0.64];
const WHEEL_Z: [Real; 4] = [-0.7802, -0.7802, 1.0254, 1.0254];
/// `pub(crate)` so `telemetry.rs` can draw a reference line at this value on the
/// `suspension_travel` plot -- the suspension joint's hard travel limit.
pub(crate) const SUSPENSION_HEIGHT: Real = 0.12;
/// Default suspension ride frequency (Hz) -- see [`CarSpawnTuning::suspension_freq_hz`].
/// Reproduces this rig's old fixed `SUSPENSION_STIFFNESS = 1.0e4` constant exactly
/// at the old fixed body mass (112.32kg, [`BODY_MASS_DEFAULT_KG`]), so nothing
/// changes until the "Suspension frequency" slider or "Body weight" slider move.
pub const SUSPENSION_FREQ_DEFAULT_HZ: Real = 3.0;
/// Default suspension damping ratio -- see
/// [`CarSpawnTuning::suspension_damping_ratio`]. Reproduces the old fixed
/// `SUSPENSION_DAMPING = 1.0e3` constant exactly at the defaults above -- quite
/// firm/controlled (real street cars are usually `0.2`-`0.4`) but that's what this
/// rig already felt like, kept as the default so nothing changes unprompted.
pub const SUSPENSION_DAMPING_RATIO_DEFAULT: Real = 0.9436;
/// Must match `physics::FIXED_HZ` (and rapier's own `IntegrationParameters::dt`,
/// see `physics.rs`). `apply_controls`/`apply_tire_forces` now run in
/// `FixedUpdate` themselves (see `editor::drive_controls`'s doc comment) at
/// exactly this rate, but `ContactPair`'s impulses are each accumulated over
/// exactly one *physics* step regardless -- kept as an explicit named constant
/// (rather than assuming "the schedule I'm in" always equals "the physics step
/// duration") since that assumption silently broke once before: this used to
/// divide by a render-frame `Update` `dt` by mistake, before `drive_controls`
/// moved to `FixedUpdate`, which made the computed load scale with monitor
/// refresh rate and jitter every frame with render-time noise.
const PHYSICS_STEP_DT: Real = 1.0 / 120.0;
const MAX_STEERING_ANGLE_DEG: Real = 35.0;
/// Default wheel radius -- about 10% bigger than this rig's original tuning, which
/// also helps the car clear bumps/ruts without high-centering. The live "Wheel
/// size" slider in the editor overrides this at spawn time.
pub const WHEEL_RADIUS_DEFAULT: Real = 0.28 * 1.1;

/// Pounds to kilograms, for the editor's "Axle mass" slider (a real-world unit
/// is more legible there than raw kg) -- everything in `car.rs` itself stays
/// in kg like every other mass/force quantity here.
pub const LB_TO_KG: Real = 0.453_592;
/// Default *per-wheel-corner* axle mass (kg) at spawn -- this rig gives each
/// wheel its own independent axle body (see [`spawn`]'s loop), unlike a real
/// solid axle, which is one beam shared by both wheels on that end of the
/// car. A real Dana 60's quoted weight (~500lb front, ~300lb rear -- ~400lb
/// average) is for that *whole shared beam*, so matching it here means
/// splitting by 2, not applying it per corner: `(500 + 300) / 2 corners each
/// = 200lb` per corner, `800lb` total across all four -- not `1600lb` (4 ×
/// 400lb) had this just reused the quoted number directly. See
/// [`axle_mass_properties`] for why mass alone isn't the whole story -- the
/// live "Axle mass" slider in the editor overrides this at spawn time.
pub const AXLE_MASS_DEFAULT_KG: Real = 200.0 * LB_TO_KG;
/// Radius of the thin cylinder [`axle_mass_properties`] shapes the axle's
/// rotational inertia after -- a real axle shaft, not a wheel; deliberately
/// unrelated to `wheel_radius`.
const AXLE_SHAFT_RADIUS: Real = 0.04;
/// Half-length of that same cylinder (so 30cm total) -- long enough to read as
/// a shaft rather than a puck, short enough that its own "tip over" inertia
/// (see [`axle_mass_properties`]) doesn't get needlessly huge.
const AXLE_SHAFT_HALF_LENGTH: Real = 0.15;

/// Default chassis body mass (kg) -- matches what the body's collider massed
/// out to under its old fixed `density(100.0)` (before mass became directly,
/// independently tunable, see [`CarSpawnTuning::body_mass_kg`]), so nothing
/// changes until the "Body weight" slider moves. ~248lb -- light for a real
/// car (golf-cart/kit-car scale before the axles' own weight is added on top).
pub const BODY_MASS_DEFAULT_KG: Real = 112.32;
const BODY_POSITION_IN_CAR_SPACE: Vector = Vector::new(0.0, 0.4739, 0.0);
/// Body collider half-extents (X, Y, Z) at its *original* position (before the
/// ground-clearance raise below shifts its bottom face up) -- also used to place
/// the roof dome flush with the unchanged top face. See [`spawn`].
pub const BODY_HALF_EXTENTS: Vector = Vector::new(0.65, 0.3, 0.9);
/// How much to raise the body collider/mesh's *bottom* face (top face and the
/// body's own rigid-body origin/suspension attachments are unaffected), so the
/// chassis clears bumps that would otherwise catch on its belly instead of the
/// wheels ("high-centering").
pub const BODY_CLEARANCE_RAISE: Real = 0.12;
/// Radius of the rounded dome collider/mesh added on top of the body (centered
/// on the body's unchanged top face, so it pokes up like a bubble roof) -- gives
/// the car a curved high point instead of a flat roof/sharp roof edge, so a
/// flipped car has a chance to keep rolling instead of coming to rest flat on
/// its roof or balanced on a roof edge.
pub const ROOF_RADIUS: Real = 0.35;

/// Wheel attachment points (in car space) for a car built with the given wheel
/// radius: X/Z (chassis geometry) are fixed, Y is set to `wheel_radius` so the
/// wheel's bottom sits right at car-space Y=0 regardless of its size.
fn wheel_params(wheel_radius: Real) -> [Vector; 4] {
    std::array::from_fn(|i| Vector::new(WHEEL_X[i], wheel_radius, WHEEL_Z[i]))
}

/// Rolling collider friction: kept low, not zero, since both cornering *and*
/// now longitudinal grip are supplied by the explicit tire model below rather
/// than rapier's own contact friction (letting both provide full-strength
/// grip on top of each other would double-count and make the car feel like
/// it's glued to the road -- see the "feels grippier" regression this fixed:
/// the explicit model originally only covered lateral, so this was only
/// double-counting on one axis; once `apply_tire_forces` grew a longitudinal
/// channel too, it was double-counting on both, without ever having been
/// lowered further to match). Not lowered all the way to `0.0` though --
/// this is the *only* grip a wheel has below `TIRE_MODEL_MIN_SPEED` (the
/// explicit model skips itself entirely there, see that constant's doc
/// comment, specifically so this can "handle that case, e.g. while parked");
/// zero would mean a parked car has no resistance to sliding down even a
/// gentle slope.
const WHEEL_FRICTION: Real = 0.05;
/// `FrictionModel::Stribeck` stiction peak for the wheels: a bit above
/// `WHEEL_FRICTION`, so there's some extra "stick" right at zero slip (helps
/// starting from rest / holding a line at very low speed) that decays away as the
/// wheel starts sliding, instead of a flat Coulomb coefficient throughout.
const WHEEL_STRIBECK_STICTION: Real = 0.15;
const WHEEL_STRIBECK_VELOCITY: Real = 0.6;
/// Contact-generation padding (m) around the wheel's collider -- keeps the
/// narrow-phase's contact manifold alive slightly before/through minor
/// geometric separation, instead of dropping it. Aimed at the flickering
/// `contact_load` telemetry showed (`WheelTelemetry::contact_load`'s doc
/// comment): a small, fast-moving rigid sphere against a faceted terrain
/// mesh loses/regains its single contact point over fine-scale roughness
/// even while genuinely resting under load. A real pneumatic tire doesn't
/// have this problem because it deforms into a contact *patch* that bridges
/// small gaps like this on its own; full deformable-body simulation isn't
/// something this rigid-body pipeline does, but `contact_skin` gets a
/// similar practical effect for cheap -- it only widens *when* a contact is
/// generated, adds no spring/restitution behavior of its own, so it doesn't
/// risk the actual bounciness a truly soft collider could introduce.
const WHEEL_CONTACT_SKIN: Real = 0.02;
/// Upstream's default `stribeck_velocity` (from the fork's
/// `ColliderMaterial::default`). A collider that doesn't opt into
/// Stribeck still contributes this term to the pair's characteristic
/// velocity, and `july`/`derby` floors ride on it.
const STRIBECK_VELOCITY_DEFAULT: Real = 0.01;

/// Stribeck friction as a physics hook. The replacement for the
/// car-july fork's `FrictionModel::Stribeck`, which doesn't exist in
/// upstream rapier 0.36. The fork evaluated the steady-state curve
/// `μ(v) = Fc + (Fs − Fc)·exp(−(v/vs)²)` once per timestep inside its
/// solver's Coulomb path; here the same curve rewrites the manifold's
/// combined `friction` in `modify_solver_contacts`, which runs at
/// exactly the same point (after narrow phase, before the solve).
///
/// Wire-up has two halves, mirroring the fork's per-collider material
/// fields: a wheel's collider carries `ActiveHooks::MODIFY_SOLVER_CONTACTS`
/// (fires the hook for its pairs, no other collider sets it, so only
/// wheel contacts are touched) plus its stiction/velocity pair packed in
/// `user_data` (the fork's `stribeck_stiction_coefficient` /
/// `stribeck_velocity` builder calls). The pair combine below is the
/// fork's own: stiction defaults to each collider's plain `friction`
/// (so non-wheel pairs degenerate to plain Coulomb, unchanged), combined
/// via the friction combine rules; the velocity is the pair mean.
///
/// `v` is the fork's measure too. The contact-normal-tangential part of
/// the bodies' relative *center-of-mass* linear velocity, not the
/// pointwise slip speed. Pass this to `PhysicsWorld::step_with_events`
/// as the hooks argument wherever a rig world steps.
pub struct StribeckFriction;

/// Packs a wheel's `(stiction_coefficient, stribeck_velocity)` into
/// `Collider::user_data`. The slot the fork's collider material fields
/// occupied. `0` means "no Stribeck params" (a packed value can't be 0:
/// the stiction bits of any real coefficient are nonzero).
fn stribeck_user_data(stiction: Real, velocity: Real) -> u128 {
    ((stiction.to_bits() as u128) << 32) | velocity.to_bits() as u128
}

/// The inverse: `Some((stiction, velocity))` when the collider carries
/// Stribeck params, `None` otherwise.
fn stribeck_params(co: &Collider) -> Option<(Real, Real)> {
    if co.user_data == 0 {
        return None;
    }
    Some((
        Real::from_bits((co.user_data >> 32) as u32),
        Real::from_bits(co.user_data as u32),
    ))
}

impl PhysicsHooks for StribeckFriction {
    fn modify_solver_contacts(&self, ctx: &mut ContactModificationContext) {
        let co1 = &ctx.colliders[ctx.collider1];
        let co2 = &ctx.colliders[ctx.collider2];
        let (s1, v1) =
            stribeck_params(co1).unwrap_or((co1.friction(), STRIBECK_VELOCITY_DEFAULT));
        let (s2, v2) =
            stribeck_params(co2).unwrap_or((co2.friction(), STRIBECK_VELOCITY_DEFAULT));
        let stiction = CoefficientCombineRule::combine(
            s1,
            s2,
            co1.friction_combine_rule(),
            co2.friction_combine_rule(),
        );
        let vs = ((v1 + v2) / 2.0).max(1.0e-4);

        let linvel = |h: Option<RigidBodyHandle>| {
            h.map(|h| ctx.bodies[h].linvel()).unwrap_or(Vector::ZERO)
        };
        let rel = linvel(ctx.rigid_body1) - linvel(ctx.rigid_body2);
        let Some(m) = ctx.rigid_mut() else { return };
        let vt = rel - *m.normal * m.normal.dot(rel);
        let decay = (-vt.dot(vt) / (vs * vs)).exp();
        *m.friction += (stiction - *m.friction) * decay;
    }
}

/// Integration parameters matching the fork's 0.34 defaults, where the
/// rig's handling was tuned. Upstream 0.36 re-tuned several (`allowed
/// error` 0.001→0.005, `max corrective velocity` 10→3, `prediction
/// distance` 0.002→0.02) which measurably changed the drive. World
/// constructors (`july::new_world`, `derby-sim::world`) start from this.
pub fn rig_integration_parameters() -> IntegrationParameters {
    IntegrationParameters {
        dt: 1.0 / 60.0,
        normalized_allowed_linear_error: 0.001,
        normalized_max_corrective_velocity: 10.0,
        normalized_prediction_distance: 0.002,
        // Fork-parity for params that didn't exist upstream in 0.34:
        // every contact used `contact_softness` = 30 Hz ζ5 (upstream
        // re-tuned it to ζ10 and added a separate, stiffer static
        // variant), friction solved in the bias pass like the rest of
        // the constraint, and manifolds neither clustered nor recycled.
        contact_softness: SpringCoefficients::new(30.0, 5.0),
        static_contact_softness: SpringCoefficients::new(30.0, 5.0),
        contact_clustering: false,
        contact_recycling: false,
        friction_in_bias_pass: true,
        ..Default::default()
    }
}

/// Default cap on the drive motor's *total vehicle* torque (N·m) at
/// `REFERENCE_DRIVE_STRENGTH` -- see [`PowerDeliveryParams`], which this only
/// seeds the starting value of; the live value (adjustable from the "Power
/// Delivery" telemetry panel) is what `apply_controls` actually uses.
/// Divided across however many wheels `setup.drivetrain` actually powers
/// (see `Drivetrain::driven_wheel_count`) to get each wheel's own share, so
/// AWD's advantage is traction distribution (each wheel needs to put down
/// less force for the same total push), not double the straight-line power
/// FWD/RWD get. Sized for a ~3.0–4.5s 0–60 mph launch (NFS Underground 2
/// fully-upgraded dyno range) on this rig's ~524 kg total (body + axles +
/// wheels): `F ≈ τ / r` at `WHEEL_RADIUS_DEFAULT` is ~4545 N, ~0.88 g, so
/// 0–60 is still in the constant-torque region below
/// [`DEFAULT_DRIVE_MAX_POWER`]'s corner. The previous 500 N·m (~0.32 g)
/// couldn't reliably break wheel stiction from a dead stop on flat ground,
/// which left CPU cars stranded at spawn.
const DEFAULT_DRIVE_MAX_TORQUE: Real = 1400.0;
/// Default peak *total vehicle* drive power (W) at `REFERENCE_DRIVE_STRENGTH`
/// -- see [`PowerDeliveryParams`]. Same per-driven-wheel division as
/// `DEFAULT_DRIVE_MAX_TORQUE`. Caps available torque as wheel speed
/// increases (`power / wheel_angular_speed`, never above
/// `DEFAULT_DRIVE_MAX_TORQUE`'s own per-wheel share), the way a real engine
/// or EV motor's torque tapers off at higher RPM/speed once its power
/// ceiling is reached, instead of holding flat torque all the way out to an
/// asymptotic drag-limited top speed. Constant force fighting quadratic drag
/// (`DRAG_COEFFICIENT`) is a `tanh` curve -- most of the speed gain happens
/// fast, then a long, fast-decaying tail -- which read as "hits top speed
/// early, hangs there"; capping power (not just torque) keeps the car
/// pulling noticeably harder for longer as speed climbs, matching how an EV
/// (no gears, but still current-limited-then-power-limited) actually
/// behaves, not just an unrealistically flat torque plateau. Corner is at
/// `DEFAULT_DRIVE_MAX_POWER / DEFAULT_DRIVE_MAX_TORQUE` ≈ 129 rad/s (~40 m/s
/// / 89 mph at `WHEEL_RADIUS_DEFAULT` -- `driven_wheel_count` cancels out
/// of this corner speed since it divides both torque and power equally, so
/// it's the same regardless of drivetrain): 0–60 stays torque-limited, then
/// the pull tapers toward a ~230 mph drag equilibrium. Paired with
/// [`DRIVE_MOTOR_OVERSPEED`] so the velocity motor never arrives first and
/// zeros torque at ~60 mph the way `-30.0 * thrust` used to.
const DEFAULT_DRIVE_MAX_POWER: Real = 180_000.0;
/// Requested wheel *surface* speed (m/s) for the drive motor at any non-zero
/// throttle -- divided by the live wheel radius to get the joint's angular
/// target. Deliberately well above the drag-limited top speed
/// (~230 mph / 103 m/s under [`DEFAULT_DRIVE_MAX_POWER`] +
/// [`DRAG_COEFFICIENT`]) so the motor is always "trying to go faster" and
/// [`PowerDeliveryParams`] plus drag are what actually set Vmax. The old
/// `-30.0 * thrust` target (90 rad/s at `REFERENCE_DRIVE_STRENGTH`, ~62 mph
/// at `WHEEL_RADIUS_DEFAULT`) arrived first, which is why a car that finally
/// got rolling snapped to top speed almost immediately.
const DRIVE_MOTOR_OVERSPEED: Real = 120.0;
/// Default speed (m/s) up to which available torque ramps in linearly from
/// `DEFAULT_LAUNCH_RAMP_MIN_FRACTION` to full -- see [`PowerDeliveryParams`].
/// Once `TIRE_MODEL_MIN_SPEED`'s longitudinal-channel gate was split off from
/// the lateral one (so slip ratio -- and therefore real grip -- engages from
/// a dead stop instead of only rapier's own weak contact friction), a wheel
/// that starts spinning at all saturates its slip ratio almost immediately,
/// which combined with full available torque at zero speed made every launch
/// instantaneous -- more like flipping a switch than building up to a launch.
/// ~5mph -- confirmed by feel via the live "Power Delivery" panel slider (and
/// baked into `car_settings.json`'s `launch_ramp_speed_mph`).
const DEFAULT_LAUNCH_RAMP_SPEED: Real = 2.235;
/// Default torque fraction available at literally zero speed, before the
/// ramp starts building toward `1.0` -- see [`PowerDeliveryParams`]. Not
/// `0.0`, so the car still visibly *responds* the instant throttle is
/// pressed rather than needing to already be moving before anything happens.
/// Raised from `0.35` once `LONGITUDINAL_SLIP_DENOM_FLOOR` stopped grip
/// collapsing to its floor on every launch (see that constant's doc
/// comment): before that fix, torque wasn't the bottleneck on a launch (grip
/// was), so this fraction barely mattered; after it, torque became the
/// binding constraint, and `0.35` alone made launches feel gutless again for
/// a different reason than before. `0.98` confirmed by feel via the live
/// "Power Delivery" panel slider (and baked into `car_settings.json`'s
/// `launch_ramp_min_fraction`).
const DEFAULT_LAUNCH_RAMP_MIN_FRACTION: Real = 0.98;

/// Live-tunable drive-motor torque/power curve -- see `apply_controls`'s
/// `power` parameter. Threaded through from `TireTelemetryHistory`'s own
/// fields for the same reason `TireCurveParams` is (see that struct's doc
/// comment): it's already a parameter of every system that needs to read or
/// expose it, so this needed zero new resource-touching system parameters.
#[derive(Clone, Copy, Debug)]
pub struct PowerDeliveryParams {
    /// N·m, total vehicle -- see `DEFAULT_DRIVE_MAX_TORQUE`.
    pub max_torque_total: Real,
    /// W, total vehicle -- see `DEFAULT_DRIVE_MAX_POWER`.
    pub max_power_total: Real,
    /// m/s -- see `DEFAULT_LAUNCH_RAMP_SPEED`.
    pub launch_ramp_speed: Real,
    /// `[0, 1]` -- see `DEFAULT_LAUNCH_RAMP_MIN_FRACTION`.
    pub launch_ramp_min_fraction: Real,
}

impl Default for PowerDeliveryParams {
    fn default() -> Self {
        Self {
            max_torque_total: DEFAULT_DRIVE_MAX_TORQUE,
            max_power_total: DEFAULT_DRIVE_MAX_POWER,
            launch_ramp_speed: DEFAULT_LAUNCH_RAMP_SPEED,
            launch_ramp_min_fraction: DEFAULT_LAUNCH_RAMP_MIN_FRACTION,
        }
    }
}

impl PowerDeliveryParams {
    /// Total-vehicle available torque (N·m) at the given driven-wheel
    /// angular speed (rad/s), before dividing across `driven_wheel_count`
    /// wheels or applying the launch ramp -- the pure curve
    /// `draw_power_delivery_plot` plots as a reference line. See
    /// `apply_controls`'s per-wheel version (`power_limited_torque`) for the
    /// full picture including those two factors.
    pub fn total_torque_at(&self, wheel_angular_speed: Real) -> Real {
        (self.max_power_total / wheel_angular_speed.max(1.0e-3)).min(self.max_torque_total)
    }

    /// `[launch_ramp_min_fraction, 1.0]` ramp factor at the given body
    /// speed (m/s) -- see `DEFAULT_LAUNCH_RAMP_SPEED`'s doc comment.
    pub fn launch_ramp_at(&self, body_speed: Real) -> Real {
        self.launch_ramp_min_fraction
            + (1.0 - self.launch_ramp_min_fraction)
                * (body_speed / self.launch_ramp_speed).clamp(0.0, 1.0)
    }
}
/// `EditorSelection::drive_strength`/`DRIVE_STRENGTH`'s default value -- the
/// drive-torque setting at which `PowerDeliveryParams::max_torque_total` applies unscaled. Moving the
/// "Drive torque" slider away from this scales the actually-applied torque
/// proportionally (see `apply_controls`).
const REFERENCE_DRIVE_STRENGTH: Real = 3.0;

/// How fast the ramped steering value (see `Car::current_steering`) can move
/// toward its target, in full-lock fractions per second -- e.g. 4.0 means center to
/// full lock takes ~0.25s. Digital keyboard/AI steering input is a step function
/// (0 or +-1 instantly, never a graduated in-between); without this ramp, that step
/// gets applied to the wheels in a single physics step, which at speed is exactly
/// what makes the car twitchy/hard to hold straight -- a human (or the AI) can only
/// ever *ask* for full lock or nothing, so the ramp is what actually supplies the
/// small graduated correction an analog input would give for free.
const STEERING_RAMP_RATE: Real = 4.0;
/// Below this forward speed (m/s), steering gets the full `max_steering_angle`.
const STEERING_SPEED_SENSITIVITY_START: Real = 8.0;
/// At/above this forward speed (m/s), steering is scaled down to
/// `STEERING_MIN_ANGLE_FACTOR` of full lock.
const STEERING_SPEED_SENSITIVITY_END: Real = 40.0;
/// Fraction of full steering lock retained at/above `STEERING_SPEED_SENSITIVITY_END`.
/// Real cars don't need (or want) full steering-rack deflection at speed -- the same
/// wheel angle that's a comfortable low-speed turn would be a violent, spin-inducing
/// yaw impulse at highway speed. Scaling this down with speed is near-universal in
/// arcade/simcade racers for exactly that reason.
const STEERING_MIN_ANGLE_FACTOR: Real = 0.25;

// --- Slip-angle/slip-ratio tire model, named after the GTA
// `handling.dat`/`handling.meta` parameters it's modeled on (tractionCurveMax/
// Min, tractionBiasFront/Rear, downforceModifier). This is deliberately still a
// simplification (each channel's grip is the same hand-fit peak/floor/falloff
// curve reused at two different peak locations, not two independently-tuned
// curves, and there's a single friction-circle clamp rather than a true
// Pacejka/Magic-Formula combined-slip ellipse) -- but it's what actually gives
// each wheel cornering stiffness, a front/rear grip bias, and (via the
// friction circle in `apply_tire_forces`) a real tradeoff between cornering
// and braking/accelerating grip, which the old isotropic-contact-friction
// model had none of. That's the direct cause of the "spins out at speed"
// behavior the lateral half of this fixed: nothing was resisting lateral slip
// harder at low slip angles than at high ones, and there was no bias keeping
// the rear from breaking loose before the front.
/// Default slip angle (radians) at which lateral grip peaks -- see
/// [`TireCurveParams`], which this only seeds the starting value of; the
/// live value (adjustable from the Tire Telemetry panel) is what
/// `apply_tire_forces` actually uses. Tuned by feel (real tires peak around
/// 6-10 degrees, but this isn't going for real-tire accuracy) via the
/// Tire Telemetry sliders, then baked back in here as the new default.
const DEFAULT_TIRE_PEAK_SLIP_ANGLE: Real = 16.0 * 0.0174533; // 16 degrees, in radians
/// Default grip coefficient at the peak of the slip-angle curve
/// (`tractionCurveMax`) -- see [`TireCurveParams`].
const DEFAULT_TRACTION_CURVE_MAX: Real = 4.0;
/// Default grip coefficient floor once slip angle is well past the peak
/// (`tractionCurveMin`). Grip doesn't collapse to zero as slip increases, it
/// settles at a "sliding" floor, same as a real tire's (and GTA's)
/// descending curve tail. See [`TireCurveParams`].
const DEFAULT_TRACTION_CURVE_MIN: Real = 1.8;
/// Default extra slip angle (beyond the peak) over which grip falls from max
/// to min (`tractionCurveLateral`-ish: shapes how sharply the curve falls
/// off). See [`TireCurveParams`]. Tuned independently of
/// `DEFAULT_TIRE_PEAK_SLIP_ANGLE` now (33°, not derived as a multiple of it).
const DEFAULT_TRACTION_CURVE_FALLOFF: Real = 33.0 * 0.0174533; // 33 degrees, in radians

/// Live-tunable shape of `Car::tire_grip_curve` -- the peak/floor/falloff
/// curve both the lateral (slip angle) and longitudinal (slip ratio,
/// rescaled onto this same peak -- see `LONGITUDINAL_PEAK_SLIP_RATIO`)
/// channels share. Threaded through from `TireTelemetryHistory`'s own
/// (degrees-displayed) fields -- see that struct's doc comment for why it,
/// not a new resource, is what actually owns the live values: it's already a
/// parameter of every system (`drive_controls`, `telemetry_ui`) that needs to
/// either read or expose these, so putting them here needed zero new
/// resource-touching system parameters (see the `EguiPrimaryContextPass`
/// regression earlier this session for exactly why that matters).
#[derive(Clone, Copy, Debug)]
pub struct TireCurveParams {
    /// Radians -- see `DEFAULT_TIRE_PEAK_SLIP_ANGLE`.
    pub peak_slip_angle: Real,
    pub grip_max: Real,
    pub grip_min: Real,
    /// Radians -- see `DEFAULT_TRACTION_CURVE_FALLOFF`.
    pub falloff: Real,
}

impl Default for TireCurveParams {
    fn default() -> Self {
        Self {
            peak_slip_angle: DEFAULT_TIRE_PEAK_SLIP_ANGLE,
            grip_max: DEFAULT_TRACTION_CURVE_MAX,
            grip_min: DEFAULT_TRACTION_CURVE_MIN,
            falloff: DEFAULT_TRACTION_CURVE_FALLOFF,
        }
    }
}
/// Slip ratio ((wheel surface speed - ground speed) / ground speed,
/// dimensionless) at which longitudinal grip peaks -- the longitudinal twin of
/// `TIRE_PEAK_SLIP_ANGLE`, reusing the exact same peak/floor/falloff curve
/// shape (`Car::tire_grip_curve`) rescaled onto this axis's own peak, rather
/// than a second independently-tuned curve. Real tires peak in roughly this
/// range too (~10-20%). This, plus the friction-circle clamp in
/// `apply_tire_forces`, replaces the old `TRACTION_LOSS_MULT` constant, which
/// was a crude "wheelspin eats cornering grip" stand-in for exactly this
/// combined-slip tradeoff, driven off raw throttle input rather than actual
/// wheel slip.
const LONGITUDINAL_PEAK_SLIP_RATIO: Real = 0.12;
/// Below this planar speed (m/s) the *lateral* (slip-angle) channel is skipped
/// and rapier's own contact friction handles cornering resistance instead,
/// avoids a jittery/undefined slip angle from `atan2` near zero velocity (e.g.
/// while parked). The *longitudinal* (slip-ratio) channel is never gated off
/// by this constant. See `LONGITUDINAL_SLIP_DENOM_FLOOR`, which used to reuse
/// this same value for its own, unrelated purpose (a division-by-zero guard)
/// until that coupling turned out to make launches gutless. See that
/// constant's doc comment.
const TIRE_MODEL_MIN_SPEED: Real = 0.3;
/// Floor (m/s) under slip ratio's denominator (`v_long.abs().max(...)`),
/// keeps the ratio finite down to a dead stop, same reason
/// `TIRE_MODEL_MIN_SPEED` exists for the lateral channel, but tuned as its own
/// constant instead of reusing that one: peak grip (`LONGITUDINAL_PEAK_SLIP_RATIO`)
/// is reached once `wheel_surface_speed` differs from `v_long` by
/// `LONGITUDINAL_PEAK_SLIP_RATIO * floor`, and the floor grip
/// (`TireCurveParams::grip_min`) by roughly `3.07 * LONGITUDINAL_PEAK_SLIP_RATIO
/// * floor` (the `peak_slip_angle`/`falloff` rescaling `tire_grip_curve` applies,
/// see `slip_ratio_equivalent` below). At the old value (reusing
/// `TIRE_MODEL_MIN_SPEED` = 0.3), that's a 0.036-0.11 m/s window: any real
/// launch torque puts the wheel's surface speed through that whole window in
/// well under one physics tick, so grip collapsed from its peak to its
/// (~45%-of-peak) sliding floor essentially instantly on every launch, right
/// when peak grip was needed most. The mechanism behind "car struggles to
/// get moving from a stop" despite the tire model supposedly covering
/// longitudinal grip down to a dead stop. `3.0` widens that same window to
/// ~0.36-1.1 m/s of wheel-vs-ground surface speed difference: enough real
/// wheelspin has to build up before grip starts falling off that a launch can
/// actually sit near peak grip for a while, instead of only ever touching it
/// for a single tick on the way past.
const LONGITUDINAL_SLIP_DENOM_FLOOR: Real = 3.0;
/// Low-pass time constant (seconds) applied to `v_long`/`v_lat` before
/// `slip_angle` is computed from them -- see `Car::filtered_wheel_vel`'s doc
/// comment for why. ~20ms: short enough that real cornering slip still feels
/// immediate (a car actually sliding has `v_long`/`v_lat` an order of
/// magnitude past the noise this is filtering), long enough to average out
/// several physics ticks' (`PHYSICS_STEP_DT`, 1/120s) worth of tick-to-tick
/// contact/suspension noise that was otherwise turning into wild,
/// essentially-random slip angles for a wheel hovering near
/// `TIRE_MODEL_MIN_SPEED` with no real sustained motion (e.g. rocking gently
/// in place).
const SLIP_VELOCITY_FILTER_TAU: Real = 0.02;
/// Below this per-wheel normal load (N), a wheel is treated as unloaded for grip
/// purposes (see `effective_load` in `apply_tire_forces`) -- small enough to still
/// register a car resting under its own weight, large enough to actually zero out
/// once genuinely airborne.
const LOAD_EPSILON: Real = 5.0;
/// How many consecutive physics ticks (at `PHYSICS_STEP_DT`, 1/120s -- so 6
/// ticks is 50ms) a wheel is still treated as "grounded" after its last real
/// `contact_load` reading, before `apply_tire_forces`'s airborne gate kicks
/// in. Exists purely to bridge `contact_load`'s known flicker (see its own
/// doc comment: it can read exactly `0` for a few consecutive steps even
/// while genuinely resting under load, on fine-scale terrain roughness) --
/// *not* to smooth over a real jump, which easily lasts many multiples of
/// this. This is why the gate can't just fall back to `suspension_load`
/// (what it did before): a suspension loaded at takeoff keeps oscillating at
/// its own natural frequency for the whole flight regardless of free-fall
/// (gravity pulls the body and axle equally, cancelling out of their
/// *relative* motion -- it doesn't damp the spring), so that fallback kept
/// wheels reading "loaded" -- and the tire model producing real grip -- for
/// seconds after actually leaving the ground.
const GROUNDED_GRACE_TICKS: u32 = 6;
/// Ceiling on `grip_load` (the per-wheel normal-load value that scales tire
/// grip force), as a multiple of the nominal static per-wheel share of the
/// car's weight (`legacy_reference_normal_force`, computed unconditionally
/// regardless of `CarSetup::use_legacy_static_load` for exactly this).
/// Without this, a hard landing's single-tick contact impulse
/// (`contact_load = impulse / PHYSICS_STEP_DT` -- a real but very brief
/// instantaneous-force estimate, see that field's doc comment) could read
/// into the hundreds of thousands of newtons for one tick -- confirmed via
/// the "Net force/torque" telemetry plot -- and with nothing capping it, the
/// tire model multiplied that straight into an equally enormous one-tick
/// grip force, producing a real launch at touchdown. A real suspension
/// spring would smooth a landing impulse out over its compression stroke
/// instead of transmitting it as a single-tick spike; this is a blunter
/// stand-in for that until the underlying load signal itself is smoothed.
/// `8.0`x is generous enough for real hard-braking/cornering weight
/// transfer, nowhere near what an uncapped impact spike reads.
const MAX_GRIP_LOAD_MULTIPLE: Real = 8.0;
/// Simple speed²-proportional downforce (`downforceModifier` in GTA V), not a
/// real aero simulation, just a scalar that presses the car into the road harder
/// the faster it goes, directly helping high-speed stability.
const DOWNFORCE_COEFFICIENT: Real = 1.4;
/// Aerodynamic drag coefficient (speed²-proportional, opposing the body's planar
/// velocity -- see `apply_tire_forces`). Originally `0.8`, sized to reach a
/// drive-force-vs-drag equilibrium (top speed) around 45-64 m/s under the old
/// flat-torque-no-power-cap motor -- with `PowerDeliveryParams::max_power_total` now tapering
/// available force as speed climbs (see that constant's doc comment), the
/// same drag was pinning top speed lower than felt good, so this came down to
/// half that. Now `0.166` so `P = c v³` at [`DEFAULT_DRIVE_MAX_POWER`]
/// equilibrates near 230 mph (103 m/s), the NFS Underground 2 fully-upgraded
/// race-top-speed range (210–230+ mph) rather than the old ~120 mph / 60 kW
/// / `0.4` curve that, combined with the velocity motor arriving at ~62 mph,
/// read as "already at top speed a moment after getting rolling."
const DRAG_COEFFICIENT: Real = 0.166;
/// Only used by `CarSetup::use_legacy_static_load`'s fallback formula.
const LEGACY_GRAVITY: Real = 9.81;
/// Rear-wheel drive-motor braking torque (N·m) while the handbrake is held --
/// deliberately much stronger than `PowerDeliveryParams::max_torque_total` so the rear wheels lock
/// down fast rather than just decelerating like engine braking would.
const HANDBRAKE_BRAKE_TORQUE: Real = 3000.0;
/// Rear lateral-grip multiplier while the handbrake is held -- this, not the
/// motor braking above, is what actually kicks the rear out: this tire model's
/// grip is computed purely from the wheel body's velocity direction (see
/// `apply_tire_forces`), not from wheel spin/slip ratio, so locking the wheel's
/// rotation alone wouldn't reduce its cornering grip at all without this.
const HANDBRAKE_TRACTION_MULT: Real = 0.35;

/// Which wheels receive engine power. Purely a per-frame scale applied in
/// [`Car::apply_controls`] (every wheel's axle-wheel joint is always wired as a
/// potential drive joint at spawn -- see [`spawn`] -- regardless of this setting),
/// not something baked into the rig's structure, so it can be switched live (e.g.
/// from an editor UI control) with no rebuild and no physics discontinuity.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Drivetrain {
    Fwd,
    Rwd,
    Awd,
}

impl Drivetrain {
    /// Per-wheel drive scale (`0.0` or `1.0`) for a wheel on the given axle.
    fn scale(self, is_front: bool) -> Real {
        match (self, is_front) {
            (Drivetrain::Awd, _) => 1.0,
            (Drivetrain::Fwd, true) | (Drivetrain::Rwd, false) => 1.0,
            (Drivetrain::Fwd, false) | (Drivetrain::Rwd, true) => 0.0,
        }
    }

    /// How many wheels this drivetrain actually powers -- `apply_controls`
    /// divides `PowerDeliveryParams::max_torque_total`/`max_power_total` by this so they read as
    /// *total vehicle* output (one engine, split across however many wheels
    /// get it -- a real differential's job), not a per-wheel figure that
    /// happens to double for AWD just because it reaches twice as many
    /// wheels. AWD's advantage is then purely about traction distribution
    /// (each wheel needs to put down less force, so less wheelspin for the
    /// same total push), not raw straight-line power.
    fn driven_wheel_count(self) -> Real {
        match self {
            Drivetrain::Awd => 4.0,
            Drivetrain::Fwd | Drivetrain::Rwd => 2.0,
        }
    }
}

/// Live-tunable vehicle setup. Unlike `CarTuning::wheel_radius` (which changes
/// physical geometry and needs the whole rig rebuilt to apply), every field here is
/// read fresh by [`Car::apply_controls`] each frame, so it can be changed live (e.g.
/// from an editor UI panel) with no rebuild and no discontinuity.
#[derive(Clone, Copy, Debug)]
pub struct CarSetup {
    pub drivetrain: Drivetrain,
    /// Front-vs-rear grip bias: front gets `1.0 + traction_bias`, rear gets
    /// `1.0 - traction_bias` (see `apply_tire_forces`'s `axle_bias`). Positive
    /// values push toward understeer (grippier front), negative toward oversteer
    /// (grippier rear).
    pub traction_bias: Real,
    /// Overall multiplier on the whole tire grip curve, on top of the front/rear
    /// bias above -- lower values make the *whole* car slide more readily at the
    /// same slip angle, independent of which end.
    pub traction_multiplier: Real,
    /// Replaces the old fixed `DOWNFORCE_COEFFICIENT` constant -- speed²-
    /// proportional downward force, live-tunable.
    pub downforce_coefficient: Real,
    /// Artificial torque (N·m per rad/s of yaw rate) opposing rotation about
    /// world-up -- a "stability control"-style simcade assist independent of the
    /// tire model's own grip (see `apply_tire_forces`), rather than something
    /// `traction_bias`/`traction_multiplier` should have to provide by themselves.
    /// `0.0` disables it entirely.
    pub yaw_stabilization: Real,
    /// Debug/comparison escape hatch: when `true`, `apply_tire_forces` scales
    /// grip by the old static `body_mass * GRAVITY / 4.0` per-wheel share instead
    /// of the live contact-force-based `contact_load` (see `WheelTelemetry`'s
    /// doc comments) -- an equal, constant share of the car's weight regardless
    /// of which wheel is actually loaded or whether it's touching the ground at
    /// all. `contact_load`/`suspension_load` telemetry keep recording the live
    /// values either way, so you can compare against what the dynamic model
    /// would have done. Off by default.
    pub use_legacy_static_load: bool,
}

impl Default for CarSetup {
    fn default() -> Self {
        Self {
            drivetrain: Drivetrain::Awd,
            // Rear-loose by default (grippier rear than front -- see the field's
            // own doc comment on the sign convention), tuned by feel after the
            // contact-load/yaw-stabilization fixes above landed.
            traction_bias: -0.10,
            traction_multiplier: 1.0,
            downforce_coefficient: DOWNFORCE_COEFFICIENT,
            // Off by default -- with `effective_load`'s suspension-load fallback
            // and the `any_wheel_loaded` airborne gate above, the tire model's own
            // grip no longer needs an artificial damping assist to feel
            // controllable. Still fully live-tunable via the editor's "Yaw
            // stabilization" slider if a particular setup wants some back.
            yaw_stabilization: 0.0,
            use_legacy_static_load: false,
        }
    }
}

/// Cuboid heading (degrees from the last Options / O reset) below which
/// [`GyroAssistSetup::yaw_command`] reports zero -- a DualSense sitting
/// nearly still, or a small Mahony yaw leftover, must not add a yaw force
/// on top of the stick.
const CUBOID_YAW_DEADZONE_DEG: Real = 4.0;
/// Cuboid bank vs the horizon (degrees) below which roll assist is off --
/// a level-ish controller (or one on the table) leaves the car to its
/// suspension instead of fighting the terrain.
const CUBOID_BANK_DEADZONE_DEG: Real = 5.0;
/// Cuboid bank that maps to full one-side suspension compression (and the
/// airborne roll-torque command). Larger physical tilts clamp here.
const CUBOID_MAX_BANK_DEG: Real = 25.0;
/// Cuboid pitch vs the horizon below which heave is off.
const CUBOID_PITCH_DEADZONE_DEG: Real = 5.0;
/// Cuboid nose-down pitch that maps to full all-corner compression (lowest
/// ride). Nose-up is full extension -- whip down-then-up is the jump.
const CUBOID_MAX_PITCH_DEG: Real = 25.0;
/// Max rate (m/s) the cuboid roll/compress suspension target may move --
/// same "don't snap a stiff spring" bound the old gyro-lean used.
const MAX_CUBOID_SUSPENSION_RATE: Real = SUSPENSION_HEIGHT / 0.15;
/// Pitch-up *extends* much faster than compress, so a down-then-up whip
/// can unload into a jump instead of easing off the preload.
const CUBOID_RAISE_EXTEND_RATE: Real = SUSPENSION_HEIGHT / 0.04;
/// Keep this fraction of normal damper on a pitch-up raise -- critically
/// damped springs soak the unload and never jump.
const CUBOID_RAISE_DAMPING_SCALE: Real = 0.25;
/// Extra world-up acceleration (in g's) at `hop_strength = 1` and full
/// nose-up, applied to the chassis while any tire still has contact this
/// tick. Aiming the LinY motor past 0 cannot launch: the extension limit
/// and the motor are both internal to body↔axle, so they cancel and the
/// COM never gets a velocity. This force is the hop; once the tires leave,
/// it stops and leftover momentum coasts against gravity.
const CUBOID_HOP_G: Real = 2.5;
/// Hard clamp on the live slider so a leftover save of 10000 stays
/// huge-but-finite instead of NaN/orbit. The slider itself goes this high.
const CUBOID_HOP_STRENGTH_MAX: Real = 100.0;
/// Air-home / air-follow while this many wheels or fewer still have contact
/// (at least two tires have left the ground). Roof-on-dirt is 0 planted,
/// so it uses the same relative cuboid tracking.
const AIR_HOME_MAX_PLANTED_WHEELS: usize = 2;
/// Air-follow PD: N·m per kg per radian of cuboid-delta error, and per
/// (rad/s) of angular velocity. Scaled by body mass so a heavier slider
/// still tracks. The car tries to match controller motion since takeoff,
/// not a world-locked pose.
const CUBOID_AIR_FOLLOW_KP: Real = 18.0;
const CUBOID_AIR_FOLLOW_KD: Real = 2.5;
/// Caps air-follow torque as a multiple of `m g (half-track)` so a 180°
/// error can't spike an unbounded impulse, but a flip is still possible.
const CUBOID_AIR_FOLLOW_TORQUE_CAP_FRAC: Real = 4.0;

fn default_hop_strength() -> Real {
    1.0
}

/// Live-tunable cuboid-to-car mapping. Yaw is extra *steering* (the tires
/// produce the force -- that's the arcade "I am the car" path, and why it
/// still works in a straight line). Roll is a held pose: grounded it shifts
/// suspension rest lengths so the chassis actually banks. Pitch heaves the
/// whole car on the springs (nose down = lower). Nose-up hops with a
/// chassis lift while the tires are planted -- not by commanding the
/// motors past the bump stop, which the joint limit cancels internally.
/// Once two wheels leave the ground, the cuboid pose at that instant is
/// air-home: further cuboid motion is a delta the car tries to match,
/// including on its roof.
#[derive(Clone, Copy, Debug)]
pub struct GyroAssistSetup {
    /// Degrees of cuboid heading that map to a yaw command of `1`. Larger =
    /// less sensitive. `0` disables cuboid yaw.
    pub yaw_force_deg: Real,
    /// How much of that yaw command is added to steering, `[-1, 1]` after
    /// clamp. `1` = `yaw_force_deg` of twist is full lock. Arcade default is
    /// a fraction so cuboid is a modifier, not a replacement for the stick.
    pub yaw_steer_strength: Real,
    /// How much cuboid bank/pitch moves the body (suspension when upright).
    /// `1` = full travel at the max cuboid angles.
    pub roll_strength: Real,
    /// Multiplier on pitch-up hop. `1` = 2.5 g extra world-up acceleration
    /// while the tires are planted. `0` = no hop. Live-tunable.
    pub hop_strength: Real,
}

impl Default for GyroAssistSetup {
    fn default() -> Self {
        Self {
            yaw_force_deg: 60.0,
            yaw_steer_strength: 0.45,
            roll_strength: 1.0,
            hop_strength: default_hop_strength(),
        }
    }
}

impl GyroAssistSetup {
    /// Cuboid world-heading mapped to `[-1, 1]`, deadzoned.
    pub fn yaw_command(&self, cuboid: Rotation) -> Real {
        if self.yaw_force_deg <= 1.0e-3 {
            return 0.0;
        }
        let yaw_deg = heading_y(cuboid).to_degrees();
        if yaw_deg.abs() < CUBOID_YAW_DEADZONE_DEG {
            return 0.0;
        }
        let signed = yaw_deg - CUBOID_YAW_DEADZONE_DEG * yaw_deg.signum();
        (signed / self.yaw_force_deg).clamp(-1.0, 1.0)
    }
}

/// This-frame cuboid roll numbers from [`Car::apply_gyro_assist`]. Yaw-as-steering
/// is applied by the caller and recorded on [`YawTelemetry`].
#[derive(Clone, Copy, Debug, Default)]
pub struct CuboidAssistTelemetry {
    pub cuboid_bank_deg: Real,
    pub car_bank_deg: Real,
    pub cuboid_pitch_deg: Real,
    pub roll_torque: Real,
    pub roll_susp: Real,
    pub heave: Real,
    pub yaw_torque: Real,
    pub air_follow: bool,
}

/// Deadzoned cuboid axis in `[-1, 1]`, scaled by `strength`. Zero when the
/// slider is off or the pose is inside the deadzone.
fn cuboid_axis_cmd(angle: Real, deadzone_deg: Real, max_deg: Real, strength: Real) -> Real {
    if strength <= 1.0e-4 || angle.abs().to_degrees() < deadzone_deg {
        0.0
    } else {
        (angle / max_deg.to_radians()).clamp(-1.0, 1.0) * strength
    }
}

fn heading_y(rot: Rotation) -> Real {
    let forward = rot * Vector::Z;
    let flat = Vector::new(forward.x, 0.0, forward.z);
    if flat.length_squared() < 1.0e-8 {
        0.0
    } else {
        flat.x.atan2(flat.z)
    }
}

/// Bank vs the horizon around the body's horizontal forward. Independent of
/// heading: a 20° left bank is 20° left of gravity whether the body faces
/// +Z or +X. Positive = left side down (up vector tilting toward world-right
/// of heading) -- "bank left of horizon."
fn horizon_bank(rot: Rotation) -> Real {
    let forward = rot * Vector::Z;
    let mut fwd_h = Vector::new(forward.x, 0.0, forward.z);
    if fwd_h.length_squared() < 1.0e-8 {
        return 0.0;
    }
    fwd_h = fwd_h.normalize();
    let right_h = Vector::Y.cross(fwd_h);
    if right_h.length_squared() < 1.0e-8 {
        return 0.0;
    }
    let right_h = right_h.normalize();
    let up = rot * Vector::Y;
    up.dot(right_h).atan2(up.dot(Vector::Y))
}

/// Pitch vs the horizon. Positive = nose down (controller tilt that lowers
/// the car). Independent of heading, same idea as [`horizon_bank`].
fn horizon_pitch(rot: Rotation) -> Real {
    let forward = rot * Vector::Z;
    let horiz = Vector::new(forward.x, 0.0, forward.z).length();
    if horiz < 1.0e-8 && forward.y.abs() < 1.0e-8 {
        0.0
    } else {
        (-forward.y).atan2(horiz)
    }
}

/// Cuboid / car poses frozen the tick at least two wheels left the ground.
/// Air-follow applies `car_home * (cuboid_home^{-1} * cuboid_now)` so a roll
/// of the controller is a roll of the car around *its* takeoff axes, not
/// world axes -- same mapping on its wheels or on its roof.
#[derive(Clone, Copy)]
struct AirHome {
    cuboid: Rotation,
    car: Rotation,
}

/// Live-tunable *spawn-time* car physicals -- unlike `CarSetup` (read fresh
/// every frame with no rebuild needed), changing any of these requires
/// rebuilding the whole rig (see `editor::regenerate_car_on_tuning_change`).
/// Bundled into one struct, rather than adding to [`spawn`]'s own parameter
/// list, because `body_mass_kg` and `suspension_freq_hz`/
/// `suspension_damping_ratio` are coupled: the spring/damper constants a
/// target ride frequency implies depend on the sprung mass they're
/// supporting, so [`spawn`] needs all three together (see
/// [`suspension_spring_damper`]) -- changing body weight and having the
/// suspension "autotune" to match, rather than suddenly feeling stiffer or
/// softer for a reason unrelated to the suspension settings themselves, is
/// the whole point of expressing stiffness as a frequency instead of a raw
/// spring constant.
#[derive(Clone, Copy, Debug)]
pub struct CarSpawnTuning {
    pub wheel_radius: Real,
    /// Each axle's mass, kg -- see [`axle_mass_properties`]. This rig gives
    /// each wheel its own independent axle body, unlike a real solid axle
    /// shared by both wheels on that end of the car -- see
    /// [`AXLE_MASS_DEFAULT_KG`]'s doc comment for converting a real axle's
    /// quoted weight into this rig's per-corner unit.
    pub axle_mass_kg: Real,
    /// The chassis body's mass, kg -- previously a fixed, implicit
    /// `density(100.0)` on its collider; now direct and independently
    /// tunable (the collider's density is derived backward from this at
    /// spawn time instead, see [`spawn`]), so total car weight can be set
    /// without also having to fight the tire/suspension model's other
    /// mass-derived numbers.
    pub body_mass_kg: Real,
    /// Target natural frequency (Hz) of each corner's suspension bouncing
    /// the *body* up and down against it -- standard quarter-car model, each
    /// corner supports `body_mass_kg / 4` as its sprung mass (the axle/wheel
    /// hanging below the spring are unsprung, and don't factor into this).
    /// The actual joint spring stiffness (`GenericJoint::motor_position`'s
    /// stiffness arg) is derived from this and the current `body_mass_kg` at
    /// spawn time, not a fixed constant that goes stiff/soft-feeling any
    /// time `body_mass_kg` changes. Real street cars are usually ~1-1.5Hz,
    /// race cars ~2-3Hz.
    pub suspension_freq_hz: Real,
    /// Damping ratio (dimensionless -- `1.0` is critically damped, returns
    /// to rest with no overshoot at all; `0.0` is undamped and oscillates
    /// forever) applied on top of `suspension_freq_hz`'s stiffness to get
    /// the joint's damping constant (see [`suspension_spring_damper`]). Real
    /// street cars usually run `0.2`-`0.4` (comfort-biased).
    pub suspension_damping_ratio: Real,
}

impl Default for CarSpawnTuning {
    fn default() -> Self {
        Self {
            wheel_radius: WHEEL_RADIUS_DEFAULT,
            axle_mass_kg: AXLE_MASS_DEFAULT_KG,
            body_mass_kg: BODY_MASS_DEFAULT_KG,
            suspension_freq_hz: SUSPENSION_FREQ_DEFAULT_HZ,
            suspension_damping_ratio: SUSPENSION_DAMPING_RATIO_DEFAULT,
        }
    }
}

/// Suspension spring stiffness/damping (`GenericJoint::motor_position`'s
/// stiffness/damping args, and also reused in `apply_tire_forces` to
/// independently re-derive the same joint's implied spring force, as a
/// second per-wheel normal-load estimate) implied by a target ride
/// `freq_hz`/`damping_ratio`, given the sprung mass one corner of suspension
/// actually supports. Standard mass-spring-damper relations: natural
/// frequency `omega_n = sqrt(k / m)`, so `k = m * omega_n^2`; damping ratio
/// `zeta = c / (2 * sqrt(k * m))`, so `c = 2 * zeta * sqrt(k * m)`.
fn suspension_spring_damper(body_mass_kg: Real, freq_hz: Real, damping_ratio: Real) -> (Real, Real) {
    let corner_sprung_mass = body_mass_kg / 4.0;
    let omega_n = 2.0 * std::f32::consts::PI * freq_hz;
    let stiffness = corner_sprung_mass * omega_n * omega_n;
    let damping = 2.0 * damping_ratio * (stiffness * corner_sprung_mass).sqrt();
    (stiffness, damping)
}

/// How far above the car to start the downward ray `flip_upright` uses to find the
/// ground/track beneath it.
const FLIP_UPRIGHT_RAY_HEIGHT: Real = 10.0;

/// One wheel's slip-angle tire-model state for a single frame, exposed by
/// [`Car::apply_controls`] for telemetry/tuning (see `car_game`'s tire-telemetry
/// plot). Otherwise these values would just be computed and discarded inside
/// `apply_tire_forces`.
#[derive(Clone, Copy, Debug, Default)]
pub struct WheelTelemetry {
    pub is_front: bool,
    /// Slip angle in radians (see `TIRE_PEAK_SLIP_ANGLE`).
    pub slip_angle: Real,
    /// The tire curve's grip coefficient at this slip angle (before axle
    /// bias/traction-loss/normal-load scaling are applied).
    pub grip_coefficient: Real,
    /// Longitudinal (rolling-direction) wheel speed, m/s.
    pub v_long: Real,
    /// Lateral (sideways) wheel speed, m/s.
    pub v_lat: Real,
    /// Slip ratio (dimensionless: `(wheel surface speed - ground speed) /
    /// ground speed`) -- the longitudinal twin of `slip_angle`. Positive
    /// means the wheel is spinning faster than the car is moving (under
    /// power, wheelspin); negative means slower (braking, up to lockup).
    pub slip_ratio: Real,
    /// The tire curve's grip coefficient at this slip ratio (before axle
    /// bias/normal-load scaling and the friction-circle clamp) -- the
    /// longitudinal twin of `grip_coefficient`.
    pub longitudinal_grip_coefficient: Real,
    /// Magnitude of the lateral force actually applied to the wheel this
    /// frame, N, after the friction-circle clamp (see `apply_tire_forces`).
    pub lateral_force: Real,
    /// Magnitude of the longitudinal force actually applied to the wheel this
    /// frame, N -- the longitudinal twin of `lateral_force`, same clamp.
    pub longitudinal_force: Real,
    /// This frame's total tire force actually applied to the wheel --
    /// lateral + longitudinal combined, post friction-circle clamp -- as
    /// signed components in the *body's* local frame (X = right, Z =
    /// forward) rather than either world space (which rotates with the body
    /// -- not useful for a car-relative diagram) or each wheel's own steered
    /// axle frame (which differs per front wheel by the current steering
    /// angle -- not comparable wheel-to-wheel). This is what `car_game`'s
    /// top-down force-vector diagram plots directly.
    pub applied_force_local_x: Real,
    /// See `applied_force_local_x`.
    pub applied_force_local_z: Real,
    /// Per-wheel normal load (N) read from Rapier's actual narrow-phase contact
    /// impulses on this wheel this step (`ContactPair::total_impulse_magnitude`
    /// divided by `dt`) -- what the tire model's grip is actually scaled by.
    /// Naturally zero whenever nothing is touching (airborne, or between
    /// contacts), unlike the old static `mass * gravity / 4` constant this
    /// replaced.
    pub contact_load: Real,
    /// The *same* per-wheel normal load, independently re-derived from the
    /// suspension joint's own spring/damper terms (`SUSPENSION_STIFFNESS`/
    /// `SUSPENSION_DAMPING`) and the axle's current position/velocity relative to
    /// its body-space anchor, instead of Rapier's contact impulses. Not used to
    /// drive the tire model -- kept purely so telemetry can flag if the two
    /// disagree (e.g. a bouncy/noisy contact vs. a settled spring reading).
    pub suspension_load: Real,
    /// The suspension joint's current *signed* travel along its free (LinY)
    /// axis, meters -- `0.0` at the spring's target/rest position, clamped by
    /// the joint's own limits to `[0.0, SUSPENSION_HEIGHT]` (`0.12`). Watch
    /// this pin at (or very near) `SUSPENSION_HEIGHT` for an extended stretch
    /// while airborne -- that's the suspension hitting its hard travel limit,
    /// a likely source of unexpected pitch/roll torque on the body (see
    /// `YawTelemetry::downforce`'s doc comment for why: downforce keeps
    /// pulling the body down relative to the wheels/axles, which don't get it,
    /// and once the sprung travel runs out the reaction has nowhere to go but
    /// into the body as a hard-limit impulse).
    pub suspension_travel: Real,
}

/// Body-level state for a single frame, exposed by [`Car::apply_controls`]
/// alongside [`WheelTelemetry`] for telemetry -- distinct from per-wheel state,
/// this is one-per-car (one yaw rate, one downforce value, not four). Despite
/// the name (kept for now -- originally just yaw-related fields), also covers
/// the vertical/airborne forces (`downforce`/`drag`/`forward_speed`) needed to
/// diagnose why the car's flight path bends away from a simple ballistic arc
/// while airborne -- see those fields' doc comments.
#[derive(Clone, Copy, Debug, Default)]
pub struct YawTelemetry {
    /// Ramped steering value (see `Car::current_steering`'s doc comment), `[-1,
    /// 1]` -- what actually drives `steering_angle` below, not the raw
    /// (possibly step-function) input.
    pub current_steering: Real,
    /// The front steering joints' actual motor target this frame (radians),
    /// after both the ramp and the speed-sensitivity scale-down
    /// (`STEERING_SPEED_SENSITIVITY_START`/`END`) are applied.
    pub steering_angle: Real,
    /// Body angular velocity about world-up (rad/s) -- positive/negative sign
    /// matches whichever way `add_torque(-Vector::Y * yaw_rate * ..., ...)`
    /// below defines as "opposing".
    pub yaw_rate: Real,
    /// The artificial "stability control" torque (N·m) actually applied this
    /// frame -- `0.0` whenever `CarSetup::yaw_stabilization` is `0.0` or no
    /// wheel has real load (`any_wheel_loaded`, see `apply_tire_forces`), not
    /// just `-yaw_rate * yaw_stabilization` unconditionally.
    pub yaw_stabilization_torque: Real,
    /// Net yaw torque (N·m) from every wheel's tire-model lateral force this
    /// frame, i.e. `sum((axle_position - body_position) x lateral_force).y` --
    /// the actual torque steering the car, to compare directly against
    /// `yaw_stabilization_torque` above (which opposes it).
    pub net_tire_yaw_torque: Real,
    /// Downforce magnitude (N) applied to the body this frame (`-Vector::Y *
    /// downforce`, always straight down in world space regardless of the car's
    /// orientation) -- `downforce_coefficient * forward_speed²`, see
    /// `forward_speed` below. `0.0` unless a wheel's had real contact within
    /// `GROUNDED_GRACE_TICKS` -- applied to the body *only*, never the axles/
    /// wheels, so leaving it on while genuinely airborne used to pull the body
    /// down against axles that get none of it, repeatedly slamming the
    /// suspension into its hard travel limit for the whole flight (see
    /// `apply_tire_forces`'s `was_recently_grounded`) -- that, not a lack of
    /// damping, was what pumped `WheelTelemetry::suspension_load` into a
    /// runaway growth while airborne.
    pub downforce: Real,
    /// Aerodynamic drag magnitude (N) applied to the body this frame, opposing
    /// its planar (horizontal) velocity. Also body-only, like `downforce`, but
    /// goes through the suspension's *locked* (not sprung) horizontal axes, so
    /// it can't build up the same kind of differential against the wheels that
    /// `downforce` can through the sprung vertical one.
    pub drag: Real,
    /// The body's velocity component along its *own current forward axis*
    /// (`body.linvel().dot(body.rotation() * Vector::Z)`) -- what `downforce`
    /// is actually computed from. Watch this one closely while airborne: as
    /// the car's nose rotates away from its actual direction of travel (e.g.
    /// from an unexpected pitch/roll kick), this collapses or even flips sign,
    /// which changes `downforce` even though nothing about the car's actual
    /// trajectory did -- a likely source of the "why does orientation change
    /// what it does in the air" behavior.
    pub forward_speed: Real,
    /// Body linear velocity's vertical (world Y) component, m/s.
    pub body_linvel_y: Real,
    /// Magnitude of the body's angular velocity *excluding* yaw (world Y) --
    /// `sqrt(angvel.x² + angvel.z²)` -- i.e. how fast it's pitching/rolling,
    /// regardless of which way is currently "pitch" vs "roll" for its current
    /// orientation. High and sustained while airborne is the "plane-like
    /// tumbling" symptom.
    pub tumble_rate: Real,
    /// Whether any wheel had real load this frame (`any_wheel_loaded`, see
    /// `apply_tire_forces`) -- marks the grounded/airborne stretches on the
    /// same timeline as everything else here.
    pub grounded: bool,
    /// This frame's raw `thrust` argument to [`Car::apply_controls`], `[-1, 1]`
    /// (scaled by whatever drive-strength the caller applied) -- negative =
    /// throttle/forward, positive = reverse/brake, matching `thrust`'s sign
    /// convention documented on `apply_controls`. The same value as
    /// [`Car::last_thrust`], just threaded through telemetry alongside
    /// `current_steering` instead of needing separate plumbing.
    pub thrust: Real,
    /// Sum of both front wheels' `WheelTelemetry::lateral_force` this frame
    /// (N) -- the front-axle share of the tire model's total cornering
    /// contribution, e.g. for watching load shift onto the front end under
    /// braking/lift-off show up as this rising relative to
    /// `rear_lateral_force`. See that field's doc comment for the fuller
    /// picture.
    pub front_lateral_force: Real,
    /// Same as `front_lateral_force`, rear axle.
    pub rear_lateral_force: Real,
    /// Cuboid yaw command `[-1, 1]` this frame (0 if disconnected / deadzone).
    pub cuboid_yaw_cmd: Real,
    /// That command times `yaw_steer_strength`, added to stick steering.
    pub cuboid_steer_add: Real,
    /// Cuboid bank vs horizon, degrees (positive = left down).
    pub cuboid_bank_deg: Real,
    /// Car bank vs horizon, degrees.
    pub car_bank_deg: Real,
    /// Airborne / inverted roll torque applied this frame (N·m); 0 when the
    /// car is upright and on its wheels (lean is springs then).
    pub cuboid_roll_torque: Real,
    /// Suspension lean command `[-1, 1]` (positive = left down / left compressed).
    pub cuboid_roll_susp: Real,
    /// Cuboid pitch vs horizon, degrees (positive = nose down).
    pub cuboid_pitch_deg: Real,
    /// Uniform heave command: positive = compress / lower, negative = raise.
    pub cuboid_heave: Real,
    /// Airborne cuboid yaw torque (N·m) this frame; 0 when grounded (yaw is
    /// extra steering through the tires then).
    pub cuboid_yaw_torque: Real,
    /// True while air-home follow is driving the body (two or more wheels off).
    pub cuboid_air_follow: bool,
}

/// Handles making up a spawned car rig.
#[derive(Clone)]
pub struct Car {
    pub body_handle: RigidBodyHandle,
    /// One (axle, wheel) body-handle pair per wheel, in `WHEEL_PARAMS` order (rear
    /// pair first, then front pair).
    pub wheel_handles: Vec<(RigidBodyHandle, RigidBodyHandle)>,
    steering_joints: Vec<ImpulseJointHandle>,
    /// Every wheel's body-axle suspension joint (all four, unlike
    /// `steering_joints` above which is the front subset), same order as
    /// `wheel_handles` -- [`Car::apply_gyro_assist`] writes LinY targets here
    /// so cuboid roll actually banks the chassis on its springs.
    suspension_joints: Vec<ImpulseJointHandle>,
    motor_joints: Vec<ImpulseJointHandle>,
    max_steering_angle: Real,
    /// Ramped steering value (see `STEERING_RAMP_RATE`), in `[-1, 1]` -- the actual
    /// steering-joint target each frame is this (not the raw input) times the
    /// speed-scaled effective max angle. Persisted across frames so a digital
    /// (instant 0/+-1) input still produces a graduated turn-in.
    current_steering: Real,
    /// This frame's raw `thrust` argument to [`Car::apply_controls`], persisted so
    /// callers that need "is the driver on the throttle right now" (e.g. the
    /// wheel-speed-based engine sound, to duck volume while coasting) don't need
    /// their own separate plumbing for it.
    pub last_thrust: Real,
    /// The wheel radius this car was spawned with (see [`wheel_params`]) --
    /// remembered so instance methods like [`Car::reposition_on_surface`] can
    /// compute the right ride height without it being passed in again.
    wheel_radius: Real,
    /// Every rig body's exact pose as spawned, captured once in [`spawn`], used by
    /// [`Car::reset_to_spawn`].
    spawn_poses: Vec<(RigidBodyHandle, Vector, Rotation)>,
    /// Each wheel's suspension-joint `local_anchor1` (body-space), i.e. the same
    /// `suspension_attachment_in_body_space` computed in [`spawn`] -- kept so
    /// `apply_tire_forces` can re-derive the joint's current LinY travel without
    /// re-deriving chassis geometry from `wheel_params` again. Same order as
    /// `wheel_handles`.
    suspension_anchors: Vec<Vector>,
    /// The suspension joint's actual spring stiffness/damping, as computed
    /// from [`CarSpawnTuning::suspension_freq_hz`]/`suspension_damping_ratio`
    /// at spawn time (see [`suspension_spring_damper`]) -- kept so
    /// `apply_tire_forces`'s independent re-derivation of the same joint's
    /// implied spring force (`suspension_load`) uses the values this car was
    /// *actually* built with, not a stale global constant.
    suspension_stiffness: Real,
    suspension_damping: Real,
    /// Low-pass-filtered `(v_long, v_lat)` per wheel (same order as
    /// `wheel_handles`), persisted across frames -- see `apply_tire_forces`'s
    /// use of it (and [`SLIP_VELOCITY_FILTER_TAU`]'s doc comment) for why:
    /// `slip_angle`'s raw `v_lat.atan2(v_long.abs())` is fine at real driving
    /// speed, but for a wheel whose *true* velocity is near zero (e.g.
    /// rocking in place), `atan2`'s sensitivity to its inputs scales with
    /// `1 / (v_long² + v_lat²)` -- the closer to the origin, the more a tiny
    /// bit of tick-to-tick contact/suspension noise in either component
    /// swings the resulting angle, all the way up to nearly ±90° for
    /// physically negligible motion. That's not a bug in `atan2` (a
    /// near-zero vector's direction is *genuinely* not well-defined, with or
    /// without floating point involved) -- the fix is not feeding it
    /// noise-dominated velocity in the first place, the same way a real
    /// tire/suspension's own mechanical compliance would smooth out
    /// millisecond-scale jitter before it ever became a lateral force.
    filtered_wheel_vel: Vec<(Real, Real)>,
    /// Low-pass-filtered slip ratio per wheel (same order/reasoning as
    /// `filtered_wheel_vel`, just for the longitudinal channel -- see
    /// `apply_tire_forces`'s slip-ratio computation).
    filtered_slip_ratio: Vec<Real>,
    /// Physics ticks since this wheel last had a real `contact_load` reading
    /// (per wheel, same order as `wheel_handles`) -- see
    /// `GROUNDED_GRACE_TICKS`'s doc comment for why this, not
    /// `suspension_load`, is what actually decides "is this wheel touching
    /// anything" for `apply_tire_forces`'s airborne gate.
    ticks_since_contact: Vec<u32>,
    /// Ramped per-corner cuboid-roll suspension target (m), same order as
    /// `suspension_joints`.
    gyro_suspension_target: [Real; 4],
    /// Cuboid and car poses at takeoff, while at least two wheels are off.
    /// `None` when planted enough to use grounded lean/heave/steer.
    air_home: Option<AirHome>,
    /// Set once we've had 3+ wheels planted since spawn/reset, so a car
    /// that hasn't touched down yet doesn't air-follow on the way to the
    /// ground.
    gyro_air_armed: bool,
    /// Nose-up hop is one-shot: armed when the cuboid is not pitched up,
    /// spent when this gesture leaves the ground. Holding nose-up through
    /// a landing must not hop again.
    hop_armed: bool,
}

impl Car {
    /// The height above `ground_pos` a car built with `wheel_radius` should sit at
    /// when spawned on flat ground at `ground_pos` (i.e.
    /// `ground_pos + Vector::Y * Car::ride_height(wheel_radius)` is a good
    /// `car_position` to pass to [`spawn`]).
    pub fn ride_height(wheel_radius: Real) -> Real {
        wheel_radius + SUSPENSION_HEIGHT
    }

    /// Every rigid-body handle in the rig (body + axles + wheels), e.g. for
    /// excluding the whole car from a scene raycast while dragging it.
    pub fn all_body_handles(&self) -> Vec<RigidBodyHandle> {
        let mut handles = vec![self.body_handle];
        for (axle, wheel) in &self.wheel_handles {
            handles.push(*axle);
            handles.push(*wheel);
        }
        handles
    }

    /// Applies one frame of driver input. `thrust` and `steering` are expected in
    /// `[-1, 1]` (scale `thrust` by a drive-strength constant before calling if you
    /// want a configurable *acceleration*; top speed is drag/power-limited -- see
    /// `DRAG_COEFFICIENT` / [`PowerDeliveryParams`]); `boost` multiplies the drive
    /// motor's requested overspeed (pass `1.0` for none). `handbrake`, while `true`,
    /// cuts rear-wheel drive and locks them
    /// toward zero angular velocity (see `HANDBRAKE_BRAKE_TORQUE`), and heavily cuts
    /// rear lateral grip (`HANDBRAKE_TRACTION_MULT`, in `apply_tire_forces`) -- the
    /// classic "kick the rear loose" drift assist, regardless of drivetrain (a real
    /// handbrake is rear-only no matter what drives the car). `dt` is this frame's
    /// elapsed time (e.g. `Time::delta_secs()`), used to rate-limit how fast
    /// `steering` (raw, possibly a digital-input step function) can move the actual
    /// steering-joint target -- see `STEERING_RAMP_RATE`. `setup` is this frame's
    /// live vehicle setup (drivetrain, traction bias/multiplier, downforce -- see
    /// [`CarSetup`]). Returns each wheel's tire-model state this frame plus this
    /// frame's yaw-level state (see [`WheelTelemetry`]/[`YawTelemetry`]), for
    /// telemetry.
    pub fn apply_controls(
        &mut self,
        world: &mut PhysicsWorld,
        thrust: Real,
        steering: Real,
        boost: Real,
        handbrake: bool,
        dt: Real,
        setup: CarSetup,
        tire_curve: TireCurveParams,
        power: PowerDeliveryParams,
    ) -> ([WheelTelemetry; 4], YawTelemetry) {
        self.last_thrust = thrust;
        let should_wake_up =
            thrust != 0.0 || steering != 0.0 || self.current_steering.abs() > 1.0e-4;

        let max_delta = STEERING_RAMP_RATE * dt;
        self.current_steering += (steering - self.current_steering).clamp(-max_delta, max_delta);

        // Scale down the *effective* max steering angle as speed rises -- see
        // STEERING_SPEED_SENSITIVITY_START/END/STEERING_MIN_ANGLE_FACTOR.
        let forward_speed = {
            let body = &world.bodies[self.body_handle];
            (*body.rotation() * Vector::Z).dot(body.linvel()).abs()
        };
        let speed_t = ((forward_speed - STEERING_SPEED_SENSITIVITY_START)
            / (STEERING_SPEED_SENSITIVITY_END - STEERING_SPEED_SENSITIVITY_START))
            .clamp(0.0, 1.0);
        let effective_max_angle =
            self.max_steering_angle * (1.0 - speed_t * (1.0 - STEERING_MIN_ANGLE_FACTOR));
        let steering_angle = effective_max_angle * self.current_steering;

        for steering_handle in &self.steering_joints {
            let steering_joint = world
                .impulse_joints
                .get_mut(*steering_handle, should_wake_up)
                .unwrap();
            steering_joint.data.set_motor_position(JointAxis::AngY, steering_angle, 1.0e4, 1.0e3);
        }

        // Pseudo-differential adjusting speed of engines depending on steering arc.
        // Higher values result in more drifty behavior.
        let differential_strength = 0.5;
        let sideways_shift = steering_angle.sin() * differential_strength;
        let speed_diff = if sideways_shift > 0.0 {
            f32::hypot(1.0, sideways_shift)
        } else {
            1.0 / f32::hypot(1.0, sideways_shift)
        };

        // `thrust` already carries the caller's drive-torque setting (e.g.
        // `EditorSelection::drive_strength`) as its magnitude when pressed, so
        // reuse it directly to scale the *available* torque, not just the
        // requested target velocity -- see `PowerDeliveryParams`'s doc comment. Zero
        // while coasting (not pressing forward/back) means no engine-braking
        // torque either, which is fine now that drag (see `DRAG_COEFFICIENT`)
        // provides real speed-dependent deceleration on its own.
        // Divided across however many wheels this drivetrain actually powers
        // -- see `Drivetrain::driven_wheel_count`'s doc comment for why: these
        // two constants are *total vehicle* torque/power, not a per-wheel
        // figure AWD would otherwise just get more of by reaching more wheels.
        let driven_wheel_count = setup.drivetrain.driven_wheel_count();
        let max_torque_base =
            power.max_torque_total * (thrust.abs() / REFERENCE_DRIVE_STRENGTH) / driven_wheel_count;
        let max_power =
            power.max_power_total * (thrust.abs() / REFERENCE_DRIVE_STRENGTH) / driven_wheel_count;
        // See `PowerDeliveryParams::launch_ramp_at`'s doc comment. Body speed
        // (not per-wheel), so all four wheels ramp in together rather than
        // whichever one spun up first getting an advantage.
        let launch_ramp = power.launch_ramp_at(world.bodies[self.body_handle].linvel().length());
        // Sign of throttle only -- magnitude belongs on torque/power above, not
        // on the velocity target. A target that scaled with `|thrust|` (the old
        // `-30.0 * thrust`) arrived at ~62 mph and dropped motor torque to
        // zero, which is what "hits top speed the moment it's rolling" was.
        let motor_target_angvel = DRIVE_MOTOR_OVERSPEED / self.wheel_radius * thrust.signum();

        // `ms` is indexed by side (right/left, matching how each axle's pair was
        // pushed into `motor_joints` in `spawn`), not by axle -- `idx % 2` recovers
        // it below regardless of how many axles are actually driven.
        let ms = [1.0 / speed_diff, speed_diff];
        for (idx, motor_handle) in self.motor_joints.iter().copied().enumerate() {
            let is_front = idx >= 2;
            let drive_scale = setup.drivetrain.scale(is_front);
            // This wheel's *own* current spin -- each wheel gets its own power
            // limit rather than one shared across the axle/car, same as a real
            // in-wheel motor (or, for a shared engine, roughly approximates
            // what a differential would do: a wheel already spinning fast
            // gets less torque headroom than one still spinning slowly, e.g.
            // the inside wheel mid-corner).
            let wheel_angular_speed = world.bodies[self.wheel_handles[idx].1].angvel().length();
            // See `PowerDeliveryParams`'s doc comment. `.max(1.0e-3)` avoids a
            // literal `0.0 / 0.0` the instant both `thrust` and wheel speed
            // are zero (parked, not pressing anything) -- the `.min` below
            // would resolve that fine on its own via IEEE NaN-propagation
            // semantics, but this is more obviously correct at a glance.
            let power_limited_torque =
                (max_power / wheel_angular_speed.max(1.0e-3)).min(max_torque_base) * launch_ramp;
            let motor_joint = world
                .impulse_joints
                .get_mut(motor_handle, should_wake_up)
                .unwrap();
            if handbrake && !is_front {
                // Lock the rear wheels toward a dead stop instead of driving
                // them -- a real handbrake only ever acts on the rear axle,
                // regardless of `setup.drivetrain`.
                motor_joint
                    .data
                    .set_motor_max_force(JointAxis::AngX, HANDBRAKE_BRAKE_TORQUE);
                motor_joint
                    .data
                    .set_motor_velocity(JointAxis::AngX, 0.0, 1.0e2);
            } else {
                motor_joint
                    .data
                    .set_motor_max_force(JointAxis::AngX, power_limited_torque * drive_scale);
                motor_joint.data.set_motor_velocity(
                    JointAxis::AngX,
                    -motor_target_angvel * ms[idx % 2] * boost * drive_scale,
                    1.0e2,
                );
            }
        }

        let (telemetry, mut yaw) = self.apply_tire_forces(world, handbrake, setup, tire_curve);
        yaw.current_steering = self.current_steering;
        yaw.steering_angle = steering_angle;
        yaw.thrust = thrust;
        (telemetry, yaw)
    }

    /// Pedal-style braking on all four wheels, added for the racer crate,
    /// which maps `pedal < 0` to a brake (the game only ever uses the
    /// rear-only handbrake). `amount` in `[0, 1]` scales the lock torque;
    /// call after [`apply_controls`] (it rewrites the motor targets every
    /// frame). Motor-lock-to-zero is also how a moving car brakes here:
    /// with thrust already zeroed the drive motors haul the wheels toward
    /// a stop and hold them there.
    pub fn apply_brakes(&self, world: &mut PhysicsWorld, amount: Real) {
        let force = amount.clamp(0.0, 1.0) * HANDBRAKE_BRAKE_TORQUE;
        for &motor_handle in &self.motor_joints {
            if let Some(motor_joint) = world.impulse_joints.get_mut(motor_handle, true) {
                motor_joint.data.set_motor_max_force(JointAxis::AngX, force);
                motor_joint
                    .data
                    .set_motor_velocity(JointAxis::AngX, 0.0, 1.0e2);
            }
        }
    }

    /// Applies cuboid roll/pitch/yaw on top of [`Car::apply_controls`].
    /// Grounded: yaw is extra steering (the caller adds it); roll leans on
    /// the springs; pitch heaves / hops. Airborne (two or more wheels off,
    /// including on the roof): the cuboid pose at takeoff is air-home, and
    /// the car PD-tracks the cuboid's *delta* from that pose.
    pub fn apply_gyro_assist(
        &mut self,
        world: &mut PhysicsWorld,
        cuboid: Rotation,
        setup: GyroAssistSetup,
        gyro_cancel: bool,
    ) -> CuboidAssistTelemetry {
        let cuboid_bank = horizon_bank(cuboid);
        let cuboid_pitch = horizon_pitch(cuboid);
        let car_rot = *world.bodies[self.body_handle].rotation();
        let car_bank = horizon_bank(car_rot);
        let mut telem = CuboidAssistTelemetry {
            cuboid_bank_deg: cuboid_bank.to_degrees(),
            cuboid_pitch_deg: cuboid_pitch.to_degrees(),
            car_bank_deg: car_bank.to_degrees(),
            ..Default::default()
        };

        let bank_cmd = cuboid_axis_cmd(
            cuboid_bank,
            CUBOID_BANK_DEADZONE_DEG,
            CUBOID_MAX_BANK_DEG,
            setup.roll_strength,
        );
        let pitch_cmd = cuboid_axis_cmd(
            cuboid_pitch,
            CUBOID_PITCH_DEADZONE_DEG,
            CUBOID_MAX_PITCH_DEG,
            setup.roll_strength,
        );
        // Nose down compresses all four; nose up unloads toward rest and
        // adds a chassis lift while the tires are still planted.
        let heave = pitch_cmd.max(0.0);
        let raise = (-pitch_cmd).max(0.0);
        telem.roll_susp = bank_cmd;
        telem.heave = pitch_cmd;

        let planted = self
            .ticks_since_contact
            .iter()
            .filter(|&&t| t <= GROUNDED_GRACE_TICKS)
            .count();
        let two_wheels_off = planted <= AIR_HOME_MAX_PLANTED_WHEELS;
        if !two_wheels_off {
            self.air_home = None;
            self.gyro_air_armed = true;
        } else if self.gyro_air_armed && (gyro_cancel || self.air_home.is_none()) {
            self.air_home = Some(AirHome {
                cuboid,
                car: car_rot,
            });
        }
        let in_air_follow = self.air_home.is_some();
        telem.air_follow = in_air_follow;

        let hop = setup.hop_strength.clamp(0.0, CUBOID_HOP_STRENGTH_MAX);
        let max_compress = MAX_CUBOID_SUSPENSION_RATE * PHYSICS_STEP_DT;
        let max_extend = CUBOID_RAISE_EXTEND_RATE * PHYSICS_STEP_DT;
        let raise_damping = self.suspension_damping
            * (1.0 - raise * (1.0 - CUBOID_RAISE_DAMPING_SCALE));
        for (idx, handle) in self.suspension_joints.iter().enumerate() {
            let is_right = idx % 2 == 0;
            // Air-follow: springs back to rest -- they can't bank a car that
            // isn't on them. Grounded: heave + roll. Raise unloads toward
            // LinY 0; we do *not* command past the bump stop (that force is
            // cancelled by the limit -- see CUBOID_HOP_G).
            let desired = if in_air_follow {
                0.0
            } else {
                // Grounded roll is inverted vs the cuboid / air-follow: the
                // low side of the controller must be the low side of the car.
                let side = if is_right { bank_cmd } else { -bank_cmd };
                let compress = (heave + side.max(0.0)) * SUSPENSION_HEIGHT;
                compress.clamp(0.0, SUSPENSION_HEIGHT)
            };
            let toward_extend = desired < self.gyro_suspension_target[idx];
            let max_delta = if toward_extend { max_extend } else { max_compress };
            self.gyro_suspension_target[idx] +=
                (desired - self.gyro_suspension_target[idx]).clamp(-max_delta, max_delta);
            if let Some(joint) = world.impulse_joints.get_mut(*handle, true) {
                joint.data.set_motor_position(
                    JointAxis::LinY,
                    self.gyro_suspension_target[idx],
                    self.suspension_stiffness,
                    if in_air_follow {
                        self.suspension_damping
                    } else {
                        raise_damping
                    },
                );
            }
        }

        // Hop is one-shot per nose-up gesture. Re-arm only when the cuboid
        // is no longer pitched up (tilt down / level). Holding nose-up
        // through a landing must not fire again.
        if raise <= 1.0e-4 {
            self.hop_armed = true;
        }
        let any_contact = self.ticks_since_contact.iter().any(|&t| t == 0);
        if self.hop_armed && !in_air_follow && any_contact && raise > 1.0e-4 && hop > 1.0e-4 {
            let body = &mut world.bodies[self.body_handle];
            let lift = body.mass() * LEGACY_GRAVITY * CUBOID_HOP_G * hop * raise;
            body.add_force(Vector::Y * lift, true);
        }
        if raise > 1.0e-4 && (in_air_follow || !any_contact) {
            self.hop_armed = false;
        }

        if let Some(home) = self.air_home {
            let delta = home.cuboid.inverse() * cuboid;
            let desired = home.car * delta;
            let body = &mut world.bodies[self.body_handle];
            let current = *body.rotation();
            let q_err = current.inverse() * desired;
            let err_body = q_err.to_scaled_axis();
            let err_world = current * err_body;
            let mass = body.mass();
            let mut torque = mass
                * (CUBOID_AIR_FOLLOW_KP * err_world
                    - CUBOID_AIR_FOLLOW_KD * body.angvel());
            let cap = mass
                * LEGACY_GRAVITY
                * WHEEL_X[0].abs()
                * CUBOID_AIR_FOLLOW_TORQUE_CAP_FRAC;
            if cap > 1.0e-3 {
                let mag = torque.length();
                if mag > cap {
                    torque *= cap / mag;
                }
            }
            body.add_torque(torque, true);
            telem.roll_torque = torque.length();
            telem.yaw_torque = torque.y;
        }

        telem
    }

    /// Average angular speed of the currently-*driven* wheels (per `drivetrain`),
    /// converted to an equivalent surface speed (`angular_speed * wheel_radius`, in
    /// m/s) so it's directly comparable to a body-speed reading. Unlike body speed,
    /// this can run away past actual ground speed during wheelspin (driven wheels
    /// spinning faster than the car is actually moving) -- e.g. for an engine sound
    /// that should audibly rev out under wheelspin, not just track ground speed.
    pub fn driven_wheel_speed(&self, world: &PhysicsWorld, drivetrain: Drivetrain) -> Real {
        let mut sum = 0.0;
        let mut count = 0;
        for (idx, (_, wheel_handle)) in self.wheel_handles.iter().enumerate() {
            let is_front = idx >= 2;
            if drivetrain.scale(is_front) <= 0.0 {
                continue;
            }
            if let Some(wheel) = world.bodies.get(*wheel_handle) {
                sum += wheel.angvel().length() * self.wheel_radius;
                count += 1;
            }
        }
        if count == 0 { 0.0 } else { sum / count as Real }
    }

    /// Evaluates the tire model's grip-coefficient curve at `slip_angle` (radians)
    /// in isolation, e.g. for plotting a reference curve alongside live telemetry
    /// (the same formula `apply_tire_forces` uses internally).
    pub fn tire_grip_curve(slip_angle: Real, params: TireCurveParams) -> Real {
        let slip_ratio = slip_angle.abs() / params.peak_slip_angle;
        if slip_ratio <= 1.0 {
            params.grip_max * slip_ratio
        } else {
            let excess = ((slip_angle.abs() - params.peak_slip_angle) / params.falloff).min(1.0);
            params.grip_max + (params.grip_min - params.grip_max) * excess
        }
    }

    /// Applies the slip-angle tire model's lateral grip force to every wheel, plus
    /// a simple speed²-proportional downforce on the body. See the tuning
    /// constants above (named after their GTA `handling.dat`/`.meta` analogues)
    /// for what each part does. Returns per-wheel telemetry plus a `YawTelemetry`
    /// with everything but `current_steering`/`steering_angle` filled in (left at
    /// their `Default`, `0.0` -- `apply_controls` fills those in itself, since it's
    /// the one that actually computes them).
    ///
    /// `add_force` accumulates and persists across steps until cleared, so each
    /// affected body's forces are reset before adding this frame's fresh value,
    /// otherwise the (re-computed-every-frame) force would keep piling up.
    fn apply_tire_forces(
        &mut self,
        world: &mut PhysicsWorld,
        handbrake: bool,
        setup: CarSetup,
        tire_curve: TireCurveParams,
    ) -> ([WheelTelemetry; 4], YawTelemetry) {
        let mut telemetry = [WheelTelemetry::default(); 4];
        // Only used when `setup.use_legacy_static_load` -- see `CarSetup`'s doc
        // comment.
        let legacy_reference_normal_force =
            world.bodies[self.body_handle].mass() * LEGACY_GRAVITY / 4.0;

        // Downforce: proportional to forward speed², pressing the body into the
        // road. Body-only (never the axles/wheels) -- see `YawTelemetry::
        // downforce`'s doc comment for why that matters while airborne: gated
        // on recent ground contact (one-tick-stale `ticks_since_contact`, read
        // *before* this tick's own contact pass below updates it -- fine for a
        // force this smooth) rather than applied unconditionally. It used to
        // apply the whole time a car was airborne, continuously pulling the
        // body down against axles that get none of that force -- for a fast
        // jump (this scales with speed²) that meant slamming the suspension
        // into its hard `SUSPENSION_HEIGHT` limit for the entire flight
        // instead of just the moment of landing, which is what was actually
        // pumping the growing-every-hit energy into `suspension_load` (a
        // *0.94* damping ratio -- see `SUSPENSION_DAMPING_RATIO_DEFAULT` --
        // can't spontaneously grow in amplitude on its own; something external
        // has to keep re-feeding it, and this was it) until it blew up.
        //
        // TODO: consider reverting this gate in favor of applying downforce
        // directly to the wheels/axles instead of the body -- that would fix
        // the same oscillation a different way (no more body-vs-axle
        // differential for it to create in the first place), and would also
        // let travel-limit "straps" on the suspension (a max-length hard stop
        // independent of the spring, i.e. what `SUSPENSION_HEIGHT`'s limit
        // already sort of is) do their intended job of bounding the
        // consequence rather than needing the force itself gated off.
        let was_recently_grounded =
            self.ticks_since_contact.iter().any(|&t| t <= GROUNDED_GRACE_TICKS);
        let body = &mut world.bodies[self.body_handle];
        let forward = *body.rotation() * Vector::Z;
        let forward_speed = body.linvel().dot(forward);
        let body_linvel_y = body.linvel().y;
        let downforce = if was_recently_grounded {
            setup.downforce_coefficient * forward_speed * forward_speed
        } else {
            0.0
        };
        body.reset_forces(false);
        // `reset_forces` only clears *linear* force (`user_force`) --
        // `add_torque` accumulates into a completely separate
        // `user_torque`, which Rapier does *not* clear automatically either
        // ("once added, a torque keeps being applied at every physics step
        // until you change it or clear it" -- its own doc comment). Yaw
        // stabilization below is the remaining torque contributor; cuboid
        // lean is a PID velocity correction, not a torque, so it does not
        // need this reset. One reset here so this tick's yaw-stab torque
        // does not pile on every previous tick's leftovers.
        body.reset_torques(false);
        body.add_force(-Vector::Y * downforce, true);

        // Aerodynamic drag: opposes the body's actual (planar) velocity vector with
        // a speed² force, same as downforce above but resisting motion instead of
        // pressing down. Without this there is *no* force anywhere in the
        // simulation that grows with speed, so the car has no natural top speed --
        // it just keeps slowly accelerating forever, capped only by
        // `PowerDeliveryParams::max_torque_total` (unrelated to how far you've already gone). Drag gives
        // a genuine equilibrium (drag == available drive force) for "max speed" to
        // mean something.
        let planar_vel = Vector::new(body.linvel().x, 0.0, body.linvel().z);
        let planar_speed = planar_vel.length();
        let drag_magnitude = DRAG_COEFFICIENT * planar_speed * planar_speed;
        if planar_speed > 1.0e-3 {
            let drag = -planar_vel.normalize() * drag_magnitude;
            body.add_force(drag, true);
        }

        // Whether *any* wheel currently has meaningful load -- gates yaw
        // stabilization below (applied after the loop, once this is known), so a
        // genuinely airborne car (a jump, a trick) doesn't get an artificial
        // "stability control" torque fighting its rotation with literally no
        // wheels on the ground to justify it.
        let mut any_wheel_loaded = false;
        // Net yaw torque (N·m) actually produced by every wheel's lateral tire
        // force this frame -- accumulated below, for `YawTelemetry` (see
        // `apply_controls`'s doc comment) so it can be compared directly against
        // the opposing `yaw_stabilization_torque`.
        let mut net_tire_yaw_torque = 0.0;
        let body_translation = world.bodies[self.body_handle].translation();
        // For expressing each wheel's lateral force in *body*-local X/Z (right/
        // forward) instead of world space -- see `WheelTelemetry::lateral_force_local_x`
        // /`_z`'s doc comments -- so a top-down force diagram drawn in car-relative
        // space doesn't need to re-derive or track the body's current orientation
        // itself.
        let body_rotation = *world.bodies[self.body_handle].rotation();

        for (idx, (axle_handle, wheel_handle)) in self.wheel_handles.iter().enumerate() {
            let is_front = idx >= 2;

            // Per-wheel normal load -- this is what used to be a static
            // `body_mass * GRAVITY / 4.0` share of the car's weight, applied
            // identically whether or not the wheel was actually touching anything.
            // Now read from two independent sources instead, computed *before* any
            // mutable borrow of `world.bodies` below (both need `&world`):
            //
            //  - `contact_load`: Rapier's own narrow-phase contact impulses on this
            //    wheel's collider this step (`ContactPair::total_impulse_magnitude`,
            //    divided by the physics step's duration to turn an impulse into a
            //    force) -- ground truth from the solver, but genuinely flickers to
            //    exactly zero for a few consecutive physics steps at a time even
            //    while the wheel is resting on the ground under load (confirmed by
            //    a live debug print: `suspension_load` stays in the hundreds of N
            //    the whole time `contact_load` reads 0), most likely fine-scale
            //    terrain roughness losing/regaining solver contact under a small,
            //    fast-moving rigid-ball wheel -- not a genuine full-airborne state.
            //  - `suspension_load`: the suspension joint's own spring/damper
            //    force (`SUSPENSION_STIFFNESS`/`SUSPENSION_DAMPING`, matching what
            //    `spawn`'s `motor_position` uses internally), re-derived here from
            //    the axle's current position/velocity relative to its body-space
            //    anchor. Doesn't depend on the narrow-phase's per-step contact
            //    resolution at all, so it doesn't share `contact_load`'s dropout.
            //
            // `effective_load` below prefers `contact_load` (the more direct
            // ground-truth reading) but falls back to `suspension_load` whenever
            // `contact_load` reads ~0 -- covering exactly the gap above without
            // losing the genuine "actually airborne" case (a real jump lets
            // *both* readings settle toward 0, since the suspension spring stops
            // being stretched once body and axle are both just free-falling
            // together).
            let mut contact_load = 0.0;
            for &collider in world.bodies[*wheel_handle].colliders() {
                for pair in world.contact_pairs_with(collider) {
                    if pair.has_any_active_contact() {
                        contact_load += pair.total_impulse_magnitude() / PHYSICS_STEP_DT;
                    }
                }
            }

            let suspension_travel = {
                let body = &world.bodies[self.body_handle];
                let axle = &world.bodies[*axle_handle];
                let axis = *body.rotation() * Vector::Y;
                let anchor = body.translation() + *body.rotation() * self.suspension_anchors[idx];
                (axle.translation() - anchor).dot(axis)
            };
            let suspension_load = {
                let body = &world.bodies[self.body_handle];
                let axle = &world.bodies[*axle_handle];
                let axis = *body.rotation() * Vector::Y;
                let closing_rate = (axle.linvel() - body.linvel()).dot(axis);
                (self.suspension_stiffness * suspension_travel
                    + self.suspension_damping * closing_rate)
                    .abs()
            };

            let effective_load = if contact_load > LOAD_EPSILON {
                contact_load
            } else {
                suspension_load
            };
            // Contact-recency, not `effective_load`, decides grounded/airborne
            // -- see `GROUNDED_GRACE_TICKS`'s doc comment for why
            // `suspension_load` (which `effective_load` falls back to) can't
            // be trusted for this specific decision, only as a load-magnitude
            // estimate once a wheel's already known to be grounded.
            if contact_load > LOAD_EPSILON {
                self.ticks_since_contact[idx] = 0;
            } else {
                self.ticks_since_contact[idx] = self.ticks_since_contact[idx].saturating_add(1);
            }
            let recently_grounded = self.ticks_since_contact[idx] <= GROUNDED_GRACE_TICKS;
            if recently_grounded {
                any_wheel_loaded = true;
            }

            // The axle's current orientation already reflects the steering angle
            // for front wheels (it's what the steering motor actually turns), so
            // deriving each wheel's forward/right axes from it (rather than the
            // car body's) is what gives a steered front wheel its own slip angle.
            let axle_rotation = *world.bodies[*axle_handle].rotation();
            let axle_translation = world.bodies[*axle_handle].translation();
            let wheel_forward = axle_rotation * Vector::Z;
            let wheel_right = axle_rotation * Vector::X;

            // Strip the wheel's angular velocity down to just its spin (rolling
            // axis, `wheel_right`) component, discarding whatever the steering
            // motor forced onto the other two axes through the wheel-axle
            // revolute joint (`RevoluteJointBuilder::new(Vector::X)` in `spawn` --
            // only *relative* rotation about the spin axis is free, so Y/Z must
            // otherwise match the axle exactly). Without this, a fast-spinning
            // wheel's angular momentum resists having its spin axis reoriented by
            // the steering motor -- real gyroscopic precession, confirmed via a
            // debug trace: the body's yaw rate tracked the steering *rate*
            // (accelerating/decelerating, not the angle itself) almost 1:1,
            // flipping sign in lockstep with it and scaling with wheel spin rate
            // (i.e. with speed) -- dwarfing the intended slip-angle tire
            // response. That produces large, speed-dependent, erratic yaw kicks
            // on any steering change, and specifically an opposite-direction one
            // on release (the angle decelerating back toward center is a rate
            // with the opposite sign from turn-in's accelerating rate). Real cars
            // don't have this because a wheel/tire's actual mass distribution,
            // suspension geometry, and steering-system compliance damp it out;
            // this rig doesn't model any of that, so it's suppressed directly
            // instead.
            //
            // Only while `effective_load` says the wheel is actually grounded,
            // though -- while airborne, the wheel-axle revolute joint's own
            // constraint (Y/Z must match the axle) is the *only* thing that
            // should be setting the wheel's non-spin angular velocity. Forcibly
            // zeroing it here every frame regardless fights that constraint
            // continuously if the whole car is genuinely tumbling in midair (the
            // axle's Y/Z angular velocity, following the body's real rotation, is
            // nonzero, and this reset kept overwriting the wheel back to zero on
            // it) -- the solver has to keep re-correcting a violation this code
            // re-introduces every single step, with nothing airborne to damp the
            // fight, which pumped energy into the car's rotation and showed up
            // as it rolling on its own in the air. Grounded, the equivalent
            // fight is much smaller (the axle isn't tumbling) and tire grip
            // damps it anyway, so it's fine to keep suppressing there.
            // Captured at this outer scope (not just inside the `if`) so the
            // slip-ratio computation below can reuse it -- see there.
            let mut wheel_spin = 0.0;
            if recently_grounded {
                let wheel_body = &mut world.bodies[*wheel_handle];
                wheel_spin = wheel_body.angvel().dot(wheel_right);
                wheel_body.set_angvel(wheel_right * wheel_spin, true);
            }

            let wheel_body = &mut world.bodies[*wheel_handle];
            let wheel_vel = wheel_body.linvel();

            if !recently_grounded {
                // Airborne -- clear any leftover force/torque from a moment ago
                // and skip both channels entirely. "Too slow" used to live in
                // this same check, gating the longitudinal channel along
                // with the lateral one -- see `lateral_active` below for why
                // that's now lateral-only. Torques too: the contact-patch
                // reaction added on the grounded path would otherwise keep
                // spinning an airborne wheel from the last grounded tick.
                wheel_body.reset_forces(false);
                wheel_body.reset_torques(false);
                telemetry[idx] = WheelTelemetry {
                    is_front,
                    contact_load,
                    suspension_load,
                    suspension_travel,
                    ..Default::default()
                };
                continue;
            }

            let v_long = wheel_vel.dot(wheel_forward);
            let v_lat = wheel_vel.dot(wheel_right);
            let filter_alpha = PHYSICS_STEP_DT / (SLIP_VELOCITY_FILTER_TAU + PHYSICS_STEP_DT);
            // Slip *angle* only means something once the wheel has real
            // translational speed: `atan2`'s sensitivity to its inputs scales
            // with `1 / (v_long² + v_lat²)`, so near-zero velocity turns tiny
            // tick-to-tick contact/suspension noise into wildly swinging
            // angles (up to nearly ±90° for physically negligible motion) --
            // see `Car::filtered_wheel_vel`'s doc comment, which is why this
            // gate exists at all. Slip *ratio* (below) doesn't have this
            // problem -- its denominator is floored at `TIRE_MODEL_MIN_SPEED`,
            // never reaching zero, so it's numerically fine all the way down
            // to a dead stop -- which is exactly why it used to be wrong for
            // this same gate to also skip the *longitudinal* channel: that
            // left rapier's own (deliberately weak, see `WHEEL_FRICTION`'s
            // doc comment) contact friction as the *only* grip available
            // below this speed, making it nearly impossible to get moving
            // from a stop once that friction was lowered to stop
            // double-counting against this tire model at real driving speed.
            let lateral_active =
                wheel_vel.length_squared() >= TIRE_MODEL_MIN_SPEED * TIRE_MODEL_MIN_SPEED;
            let (grip_coefficient, slip_angle) = if lateral_active {
                // Low-pass the velocity *before* deriving an angle from it,
                // not after -- a single wild reading would just get smoothed
                // into a differently-wild sequence of readings instead of not
                // happening. Frozen (not updated) while `!lateral_active`, so
                // resuming above the threshold doesn't start from a stale
                // value that's had noise accumulate into it while unused.
                let (filtered_v_long, filtered_v_lat) = &mut self.filtered_wheel_vel[idx];
                *filtered_v_long += (v_long - *filtered_v_long) * filter_alpha;
                *filtered_v_lat += (v_lat - *filtered_v_lat) * filter_alpha;
                let slip_angle = filtered_v_lat.atan2(filtered_v_long.abs());
                (Self::tire_grip_curve(slip_angle, tire_curve), slip_angle)
            } else {
                (0.0, 0.0)
            };

            // Longitudinal twin of the above: how much faster/slower the
            // wheel's own surface speed (spin * radius) is moving than the
            // ground beneath it, normalized by ground speed -- same
            // low-pass-before-deriving-a-ratio reasoning as `slip_angle` (a
            // wheel near zero speed would otherwise produce wild ratios from
            // the same near-zero-denominator sensitivity). Floored at
            // `LONGITUDINAL_SLIP_DENOM_FLOOR`, not `TIRE_MODEL_MIN_SPEED` --
            // see that constant's doc comment for why the two used to be (and
            // no longer are) the same value.
            let wheel_surface_speed = wheel_spin * self.wheel_radius;
            let raw_slip_ratio = (wheel_surface_speed - v_long)
                / v_long.abs().max(LONGITUDINAL_SLIP_DENOM_FLOOR);
            let filtered_slip_ratio = &mut self.filtered_slip_ratio[idx];
            *filtered_slip_ratio += (raw_slip_ratio - *filtered_slip_ratio) * filter_alpha;
            // Reuses `tire_grip_curve`'s exact peak/floor/falloff shape by
            // expressing slip ratio in the same units the curve was written
            // for (radians past `tire_curve.peak_slip_angle`), rescaled by
            // this axis's own peak location instead.
            let slip_ratio_equivalent =
                *filtered_slip_ratio * (tire_curve.peak_slip_angle / LONGITUDINAL_PEAK_SLIP_RATIO);
            let longitudinal_grip_coefficient = Self::tire_grip_curve(slip_ratio_equivalent, tire_curve);

            let axle_bias = if is_front {
                1.0 + setup.traction_bias
            } else {
                1.0 - setup.traction_bias
            };
            let grip_load = if setup.use_legacy_static_load {
                legacy_reference_normal_force
            } else {
                effective_load.min(MAX_GRIP_LOAD_MULTIPLE * legacy_reference_normal_force)
            };
            let handbrake_mult = if handbrake && !is_front {
                HANDBRAKE_TRACTION_MULT
            } else {
                1.0
            };
            let shared_scale = grip_load * axle_bias * setup.traction_multiplier * handbrake_mult;
            let lateral_force_mag_raw = grip_coefficient * shared_scale;
            let longitudinal_force_mag_raw = longitudinal_grip_coefficient * shared_scale;

            // Friction circle: the two channels above were each computed as
            // if they had the whole tire to themselves, but a real tire can't
            // deliver full cornering *and* full braking/accelerating grip at
            // once -- clamp their combined magnitude to the same peak
            // envelope either axis alone could reach on its own
            // (`TRACTION_CURVE_MAX * shared_scale`), scaling both down
            // proportionally when exceeded. This is what actually produces
            // trail-braking / throttle-induced-understeer behavior; the old
            // `TRACTION_LOSS_MULT` constant used to fake a sliver of this off
            // raw throttle input alone, which is why it's gone now that this
            // does the real thing.
            let circle_radius = tire_curve.grip_max * shared_scale;
            let combined_mag_raw = (lateral_force_mag_raw * lateral_force_mag_raw
                + longitudinal_force_mag_raw * longitudinal_force_mag_raw)
                .sqrt();
            let circle_scale = if combined_mag_raw > circle_radius && combined_mag_raw > 1.0e-6 {
                circle_radius / combined_mag_raw
            } else {
                1.0
            };
            let lateral_force_mag = lateral_force_mag_raw * circle_scale;
            let longitudinal_force_mag = longitudinal_force_mag_raw * circle_scale;

            let lateral_force = -wheel_right * v_lat.signum() * lateral_force_mag;
            // Positive slip ratio (wheel outrunning the ground, i.e. under
            // power) pushes the car forward to "catch up" to the wheel;
            // negative (wheel lagging the ground, braking/lockup) pulls it
            // back -- same "force acts to close the slip" logic as the
            // lateral channel's `-v_lat.signum()`.
            let longitudinal_force =
                wheel_forward * filtered_slip_ratio.signum() * longitudinal_force_mag;
            let applied_force = lateral_force + longitudinal_force;

            wheel_body.reset_forces(false);
            wheel_body.reset_torques(false);
            wheel_body.add_force(applied_force, true);
            // Contact-patch reaction: a real ground force at the bottom of the
            // wheel both pushes the car *and* torques the wheel against its
            // spin. `add_force` is at the wheel COM, so it only does the first
            // half -- without this, the tire model's longitudinal force
            // launched the chassis independently of motor torque (the power
            // curve only governed how fast the wheels spun up to
            // [`DRIVE_MOTOR_OVERSPEED`]). The reaction is what makes launch
            // torque-limited and the high-speed pull power-limited, the way
            // `PowerDeliveryParams` claims. Sign: forward force at a contact
            // below the COM produces a torque *against* +X (wheel_right),
            // opposing the motor when driving forward.
            let long_force_along_forward = longitudinal_force.dot(wheel_forward);
            wheel_body.add_torque(
                -wheel_right * long_force_along_forward * self.wheel_radius,
                true,
            );

            let offset = axle_translation - body_translation;
            net_tire_yaw_torque += offset.cross(applied_force).y;

            // Body-local X/Z (not each wheel's own steered axle frame, and not
            // world space, which rotates with the body) -- see
            // `WheelTelemetry::applied_force_local_x`'s doc comment.
            let applied_force_local = body_rotation.inverse() * applied_force;

            telemetry[idx] = WheelTelemetry {
                is_front,
                slip_angle,
                grip_coefficient,
                v_long,
                v_lat,
                slip_ratio: *filtered_slip_ratio,
                longitudinal_grip_coefficient,
                lateral_force: lateral_force_mag,
                longitudinal_force: longitudinal_force_mag,
                applied_force_local_x: applied_force_local.x,
                applied_force_local_z: applied_force_local.z,
                contact_load,
                suspension_load,
                suspension_travel,
            };
        }

        // Yaw-rate stabilization ("stability control"): an artificial torque
        // opposing rotation about world-up, proportional to the current yaw rate.
        // Not physically real -- a deliberate, independently-tunable simcade assist
        // layered on top of the tire model's own grip (see
        // `CarSetup::yaw_stabilization`'s doc comment), rather than something the
        // tire's traction bias/multiplier should have to provide on its own. Only
        // applied when at least one wheel has real load (`any_wheel_loaded`,
        // computed in the loop above) -- a genuinely airborne car (a jump, a
        // trick) shouldn't get a ground-based "stability control" torque fighting
        // its rotation with no wheels down to justify it.
        let angvel = world.bodies[self.body_handle].angvel();
        let yaw_rate = angvel.y;
        let tumble_rate = (angvel.x * angvel.x + angvel.z * angvel.z).sqrt();
        let yaw_stabilization_torque = if setup.yaw_stabilization > 0.0 && any_wheel_loaded {
            let torque = -yaw_rate * setup.yaw_stabilization;
            world.bodies[self.body_handle].add_torque(Vector::Y * torque, true);
            torque
        } else {
            0.0
        };

        // Front-vs-rear split of the same `lateral_force` each `WheelTelemetry`
        // above already carries (magnitude, not the signed per-wheel vector) --
        // summed here rather than accumulated in the loop since `telemetry` was
        // already being filled in there regardless, and this is the more
        // "vehicle-level" home for it (`net_tire_yaw_torque` above is the
        // *rotational* view of the same underlying per-wheel forces; this is
        // the *braking/throttle weight-transfer* view -- e.g. lifting off the
        // gas shifts load onto the front wheels, which raises their grip
        // ceiling and should show up here as `front_lateral_force` rising
        // relative to `rear_lateral_force`, before the driver's even turned
        // the wheel).
        let front_lateral_force: Real = telemetry
            .iter()
            .filter(|t| t.is_front)
            .map(|t| t.lateral_force)
            .sum();
        let rear_lateral_force: Real = telemetry
            .iter()
            .filter(|t| !t.is_front)
            .map(|t| t.lateral_force)
            .sum();

        (
            telemetry,
            YawTelemetry {
                yaw_rate,
                yaw_stabilization_torque,
                net_tire_yaw_torque,
                downforce,
                drag: drag_magnitude,
                forward_speed,
                body_linvel_y,
                tumble_rate,
                grounded: any_wheel_loaded,
                front_lateral_force,
                rear_lateral_force,
                ..Default::default()
            },
        )
    }

    /// This car's body position (world space) at the moment it was spawned --
    /// e.g. for a "how far have I fallen from where I started" check.
    pub fn spawn_position(&self) -> Vector {
        self.spawn_poses
            .iter()
            .find(|(handle, _, _)| *handle == self.body_handle)
            .map(|(_, pos, _)| *pos)
            .unwrap_or(Vector::ZERO)
    }

    /// Teleports the whole rig back to exactly the pose it was spawned at (and
    /// zeroes every body's velocity), the "R" reset-to-spawn key.
    ///
    /// Also resets every piece of state `apply_tire_forces`/`apply_gyro_assist`
    /// persist across frames (see [`Car`]'s own fields) but that live on `Car`
    /// itself, not on any rigid body -- without this, the rig's *pose* reset
    /// perfectly, but the very first ticks after a reset were still reacting to
    /// whatever slip/lean/steering state was left over from *however the
    /// previous attempt happened to end* (a slide, a hard brake, mid-turn,
    /// mid-gyro-lean, ...), making otherwise-identical "hold throttle from
    /// spawn" runs diverge for reasons that have nothing to do with engine
    /// determinism -- see the "each run from spawn is different" investigation
    /// this fixed.
    pub fn reset_to_spawn(&mut self, world: &mut PhysicsWorld) {
        for (handle, pos, rot) in &self.spawn_poses {
            if let Some(body) = world.bodies.get_mut(*handle) {
                body.set_position(Pose::from_parts(*pos, *rot), true);
                body.set_linvel(Vector::ZERO, true);
                body.set_angvel(Vector::ZERO, true);
            }
        }

        self.current_steering = 0.0;
        self.last_thrust = 0.0;
        self.filtered_wheel_vel.fill((0.0, 0.0));
        self.filtered_slip_ratio.fill(0.0);
        // Same reasoning as the freshly-spawned default (see `spawn`): "long
        // ago", not `0`, so the first tick after a reset doesn't briefly read
        // as grounded before physics has run even once.
        self.ticks_since_contact.fill(u32::MAX);
        self.gyro_suspension_target.fill(0.0);
        self.air_home = None;
        self.gyro_air_armed = false;
        self.hop_armed = true;
    }

    /// This car's current world-space forward direction (local `+Z`).
    pub fn forward(&self, world: &PhysicsWorld) -> Vector {
        *world.bodies[self.body_handle].rotation() * Vector::Z
    }

    /// Moves the whole car rig so it rests just above `surface_point`, offset
    /// upward along `surface_normal` by the car's ride height, rather than at the
    /// raw point, which would embed it in the ground/track, and re-orients it so
    /// its up axis matches the surface normal (sitting flush on slopes) while
    /// facing as close to `desired_forward` as that surface allows (pass
    /// `self.forward(world)` to keep whatever heading it already had, e.g.
    /// `flip_upright`'s use). Every body is moved/rotated by the same rigid
    /// transform, so the rig's internal suspension geometry stays intact instead
    /// of letting joints snap to a moved body.
    pub fn reposition_on_surface(
        &self,
        world: &mut PhysicsWorld,
        surface_point: Vector,
        surface_normal: Vector,
        desired_forward: Vector,
    ) {
        let up = surface_normal.normalize();
        let old_position = world.bodies[self.body_handle].translation();
        let old_rotation = *world.bodies[self.body_handle].rotation();

        // Project the desired forward direction onto the plane perpendicular to
        // the new up vector.
        let mut forward = desired_forward - up * desired_forward.dot(up);
        if forward.length_squared() < 1.0e-6 {
            // Desired forward is (nearly) parallel to the new up -- fall back to a
            // reference direction.
            let fallback = if up.x.abs() < 0.9 {
                Vector::X
            } else {
                Vector::Z
            };
            forward = fallback - up * fallback.dot(up);
        }
        forward = forward.normalize();
        let right = up.cross(forward).normalize();
        let forward = right.cross(up);

        let new_rotation = Rotation::from_mat3(&Mat3::from_cols(right, up, forward));
        let new_body_position = surface_point + up * Self::ride_height(self.wheel_radius);
        let delta_rotation = new_rotation * old_rotation.inverse();

        for handle in self.all_body_handles() {
            let body = &mut world.bodies[handle];
            let relative_pos = body.translation() - old_position;
            let new_pos = new_body_position + delta_rotation * relative_pos;
            let new_rot = delta_rotation * *body.rotation();
            body.set_position(Pose::from_parts(new_pos, new_rot), true);
            body.set_linvel(Vector::ZERO, true);
            body.set_angvel(Vector::ZERO, true);
        }
    }

    /// Rights the car in place: casts a ray straight down from above its current
    /// position to find the ground/track beneath it, then calls
    /// [`Car::reposition_on_surface`] with that hit, the "E" flip-upright key.
    /// Returns `false` (and does nothing) if no surface was found below.
    pub fn flip_upright(&mut self, world: &mut PhysicsWorld) -> bool {
        let body_pos = world.bodies[self.body_handle].translation();
        let ray = Ray::new(body_pos + Vector::Y * FLIP_UPRIGHT_RAY_HEIGHT, -Vector::Y);
        let exclude_handles = self.all_body_handles();
        let predicate = |_: ColliderHandle, c: &Collider| {
            c.parent().is_none_or(|p| !exclude_handles.contains(&p))
        };
        let filter = QueryFilter::default().predicate(&predicate);

        let query_pipeline = world.broad_phase.as_query_pipeline(
            world.narrow_phase.query_dispatcher(),
            &world.bodies,
            &world.colliders,
            filter,
        );
        let Some((_, hit)) =
            query_pipeline.cast_ray_and_get_normal(&ray, FLIP_UPRIGHT_RAY_HEIGHT * 2.0, true)
        else {
            return false;
        };
        let surface_point = ray.origin + ray.dir * hit.time_of_impact;
        let current_forward = self.forward(world);

        self.reposition_on_surface(world, surface_point, hit.normal, current_forward);
        // Don't keep chasing the pre-flip air-home (e.g. roof takeoff).
        self.air_home = None;
        true
    }
}

/// Spawns the car rig with its body centered at `car_position` (typically
/// `ground_pos + Vector::Y * Car::ride_height(wheel_radius)`), with wheels of the
/// given radius, facing world-space `facing` (projected onto the flat XZ plane;
/// pass `Vector::Z` for the rig's own local-`+Z` default).
///
/// `car_group` must be a bit unique to *this* car (unshared with any other car
/// simultaneously in the world -- see [`CAR_GROUP`]'s doc comment): every
/// collider on the rig gets `memberships: car_group, filter: !car_group`, which
/// excludes only this car's own parts from each other while still colliding with
/// everything else, including *other* cars (whose own `car_group` bit differs).
///
/// `tuning` bundles every other spawn-time physical parameter (wheel size,
/// axle/body mass, suspension frequency/damping) -- see [`CarSpawnTuning`];
/// pass `CarSpawnTuning::default()` if none of that needs overriding.
/// Mass properties for the axle body: a thin steel-shaft-like cylinder
/// ([`AXLE_SHAFT_RADIUS`]/[`AXLE_SHAFT_HALF_LENGTH`]) aligned along the
/// wheel's spin axis -- local X, matching the wheel-axle revolute joint's
/// free axis (`RevoluteJointBuilder::new(Vector::X)` below) -- rather than
/// [`MassProperties::from_ball`]'s wheel-sized sphere.
///
/// This is the fix for the airborne over-tumbling diagnosed via telemetry
/// (see the git history around that): the axle isn't a second wheel, it's a
/// suspension/steering link, but it was carrying a full wheel-sized
/// rotational inertia anyway, which let the steering motor's reorientation of
/// it react into the chassis far harder than a real axle would. A thin
/// cylinder separates the two things a solid ball couldn't: `mass` (any
/// value -- contributes to suspension load/handling like any other mass, and
/// can be genuinely heavy, like a real solid axle) vs. rotational inertia
/// *about the spin axis specifically* (kept tiny by the shaft's small radius,
/// same reason a spinning pencil is easy to twirl along its own length even
/// though it's not light). The other two axes -- resisting being *tipped*,
/// e.g. by the steering motor -- still get a real, non-negligible inertia
/// from the shaft's length, unlike just deleting the axle's mass entirely
/// would.
fn axle_mass_properties(mass: Real) -> MassProperties {
    let r2 = AXLE_SHAFT_RADIUS * AXLE_SHAFT_RADIUS;
    let height = AXLE_SHAFT_HALF_LENGTH * 2.0;
    // Same formulas `MassProperties::from_cylinder`'s doc comment gives for a
    // Y-aligned cylinder (spin = r²/2, tip = (3r² + height²)/12) -- just
    // assigned to X instead of Y, since this rig's spin axis is X, rather
    // than building Y-aligned and rotating the result afterward.
    let spin_unit = r2 / 2.0;
    let tip_unit = (3.0 * r2 + height * height) / 12.0;
    let principal_inertia = AngVector::new(spin_unit, tip_unit, tip_unit) * mass;
    MassProperties::with_principal_inertia_frame(
        Vector::ZERO,
        mass,
        principal_inertia,
        Rotation::IDENTITY,
    )
}

pub fn spawn(
    world: &mut PhysicsWorld,
    car_position: Vector,
    facing: Vector,
    car_group: Group,
    tuning: CarSpawnTuning,
) -> Car {
    let wheel_radius = tuning.wheel_radius;
    let max_steering_angle = MAX_STEERING_ANGLE_DEG.to_radians();
    let body_position = car_position + BODY_POSITION_IN_CAR_SPACE;

    // Raise the collider's bottom face (see `BODY_CLEARANCE_RAISE`) by shrinking
    // its half-height and shifting it up by half that shrinkage, which keeps the
    // *top* face at exactly the original `BODY_HALF_EXTENTS.y` -- so the roof dome
    // below still sits flush regardless of how much clearance is added here.
    let body_half_height = BODY_HALF_EXTENTS.y - BODY_CLEARANCE_RAISE / 2.0;
    // Density derived backward from the target mass instead of a fixed
    // `100.0`, so `tuning.body_mass_kg` is the actual mass (a uniform density
    // scale keeps the cuboid's usual, shape-correct inertia ratios, just
    // scaled to the new mass -- unlike the axle, the body doesn't need an
    // anisotropic shape trick, just overall tunable weight).
    let body_volume = BODY_HALF_EXTENTS.x * body_half_height * BODY_HALF_EXTENTS.z * 8.0;
    let body_density = tuning.body_mass_kg / body_volume;
    let body_co =
        ColliderBuilder::cuboid(BODY_HALF_EXTENTS.x, body_half_height, BODY_HALF_EXTENTS.z)
            .translation(Vector::new(0.0, BODY_CLEARANCE_RAISE / 2.0, 0.0))
            .density(body_density)
            .collision_groups(InteractionGroups::new(
                car_group,
                !car_group,
                InteractionTestMode::And,
            ));
    // Rounded dome on the roof: no mass of its own (density 0), just a curved high
    // point so a flipped car has a chance to keep rolling instead of resting flat.
    let roof_co = ColliderBuilder::ball(ROOF_RADIUS)
        .translation(Vector::new(0.0, BODY_HALF_EXTENTS.y, 0.0))
        .density(0.0)
        .collision_groups(InteractionGroups::new(
            car_group,
            !car_group,
            InteractionTestMode::And,
        ));
    let body_rb = RigidBodyBuilder::dynamic()
        .translation(body_position)
        .build();
    let (body_handle, _) = world.insert(body_rb, body_co);
    world.insert_collider(roof_co, Some(body_handle));

    let mut wheel_handles = vec![];
    let mut suspension_anchors = vec![];
    let mut steering_joints = vec![];
    let mut suspension_joints = vec![];
    let mut motor_joints = vec![];

    let (suspension_stiffness, suspension_damping) = suspension_spring_damper(
        tuning.body_mass_kg,
        tuning.suspension_freq_hz,
        tuning.suspension_damping_ratio,
    );

    for (wheel_id, wheel_pos_in_car_space) in wheel_params(wheel_radius).into_iter().enumerate() {
        let is_front = wheel_id >= 2;
        let wheel_center: Vector = car_position + wheel_pos_in_car_space;

        let axle_rb = RigidBodyBuilder::dynamic()
            .translation(wheel_center)
            .additional_mass_properties(axle_mass_properties(tuning.axle_mass_kg));
        let axle_handle = world.insert_body(axle_rb);

        // This is a fake cylinder collider that we add only because our testbed can
        // only render colliders. Setting it as sensor makes it show up semi-transparent.
        let wheel_fake_co = ColliderBuilder::cylinder(wheel_radius / 2.0, wheel_radius)
            .rotation(Vector::Z * std::f32::consts::FRAC_PI_2)
            .sensor(true)
            .density(0.0)
            .collision_groups(InteractionGroups::none());

        // The actual wheel collider. Simulating the wheel as a ball is interesting as it
        // is mathematically simpler than a cylinder and cheaper to compute for collision-detection.
        let wheel_co = ColliderBuilder::ball(wheel_radius)
            .density(100.0)
            .collision_groups(InteractionGroups::new(
                car_group,
                !car_group,
                InteractionTestMode::And,
            ))
            .friction(WHEEL_FRICTION)
            // Stribeck params ride in `user_data` + the hook (see
            // `StribeckFriction`), upstream 0.36 dropped the fork's
            // material fields.
            .active_hooks(ActiveHooks::MODIFY_SOLVER_CONTACTS)
            .user_data(stribeck_user_data(WHEEL_STRIBECK_STICTION, WHEEL_STRIBECK_VELOCITY))
            .contact_skin(WHEEL_CONTACT_SKIN);
        let wheel_rb = RigidBodyBuilder::dynamic().translation(wheel_center);
        let (wheel_handle, _) = world.insert(wheel_rb, wheel_co);
        world.insert_collider(wheel_fake_co, Some(wheel_handle));
        wheel_handles.push((axle_handle, wheel_handle));

        let suspension_attachment_in_body_space =
            wheel_pos_in_car_space - BODY_POSITION_IN_CAR_SPACE;
        suspension_anchors.push(suspension_attachment_in_body_space);

        // Suspension between the body and the axle.
        let mut locked_axes = JointAxesMask::LIN_X
            | JointAxesMask::LIN_Z
            | JointAxesMask::ANG_X
            | JointAxesMask::ANG_Z;
        if !is_front {
            locked_axes |= JointAxesMask::ANG_Y;
        }

        let mut suspension_joint = GenericJointBuilder::new(locked_axes)
            .limits(JointAxis::LinY, [0.0, SUSPENSION_HEIGHT])
            .motor_position(JointAxis::LinY, 0.0, suspension_stiffness, suspension_damping)
            .local_anchor1(suspension_attachment_in_body_space);

        if is_front {
            suspension_joint =
                suspension_joint.limits(JointAxis::AngY, [-max_steering_angle, max_steering_angle]);
        }

        let body_axle_joint_handle =
            world.insert_impulse_joint(body_handle, axle_handle, suspension_joint);
        // All four, unlike `steering_joints` below (front-only). Cuboid lean
        // no longer writes LinY targets here; the handles still describe the
        // rig.
        suspension_joints.push(body_axle_joint_handle);

        // Joint between the axle and the wheel.
        let wheel_joint =
            RevoluteJointBuilder::new(Vector::X).motor_max_force(DEFAULT_DRIVE_MAX_TORQUE);
        let wheel_joint_handle = world.insert_impulse_joint(axle_handle, wheel_handle, wheel_joint);

        if is_front {
            steering_joints.push(body_axle_joint_handle);
        }
        // Every wheel's axle-wheel joint is wired as a potential drive joint
        // regardless of `is_front` -- which ones actually receive power is a live,
        // per-frame decision (`CarSetup::drivetrain`, see `apply_controls`), not
        // something baked into the rig here. `motor_joints` is therefore always
        // exactly 4 entries, in the same order as `wheel_handles` (rear pair, then
        // front pair), which `apply_controls` relies on to recover each entry's
        // axle/side from its index alone.
        motor_joints.push(wheel_joint_handle);
    }

    let car = Car {
        body_handle,
        wheel_handles,
        steering_joints,
        suspension_joints,
        motor_joints,
        max_steering_angle,
        current_steering: 0.0,
        last_thrust: 0.0,
        wheel_radius,
        spawn_poses: Vec::new(),
        suspension_anchors,
        suspension_stiffness,
        suspension_damping,
        filtered_wheel_vel: vec![(0.0, 0.0); 4],
        filtered_slip_ratio: vec![0.0; 4],
        // Starts "long ago", not `0` -- a freshly-spawned car shouldn't read
        // as grounded before physics has run even once.
        ticks_since_contact: vec![u32::MAX; 4],
        gyro_suspension_target: [0.0; 4],
        air_home: None,
        gyro_air_armed: false,
        hop_armed: true,
    };

    // Everything above was built facing local `+Z` (identity rotation). If a
    // different `facing` was requested, rotate the whole rig about `car_position`
    // now -- before `spawn_poses` is captured below, so "reset to spawn" (the "R"
    // key) restores this facing rather than the default one.
    let up = Vector::Y;
    let mut forward = facing - up * facing.dot(up);
    if forward.length_squared() < 1.0e-6 {
        forward = Vector::Z;
    }
    forward = forward.normalize();
    let right = up.cross(forward).normalize();
    let forward = right.cross(up);
    let rotation = Rotation::from_mat3(&Mat3::from_cols(right, up, forward));
    for handle in car.all_body_handles() {
        let body = &mut world.bodies[handle];
        let relative_pos = body.translation() - car_position;
        let new_pos = car_position + rotation * relative_pos;
        body.set_position(Pose::from_parts(new_pos, rotation), true);
    }

    let spawn_poses = car
        .all_body_handles()
        .into_iter()
        .map(|handle| {
            let body = &world.bodies[handle];
            (handle, body.translation(), *body.rotation())
        })
        .collect();

    Car { spawn_poses, ..car }
}

