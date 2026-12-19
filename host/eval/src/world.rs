//! The 3D projection's Mimas library: a `use world` program owns the
//! room the way a `use game` program owns its canvas.
//!
//! ```lina
//! use world;
//!
//! while !world::quitting() {
//!     let inp = world::input();      // dt, player pose, peers
//!     let evs = world::events();     // contacts, sensors, grabs this frame
//!     tick(inp, evs);                // issues world::spawn/move/banner…
//!     world::yield_frame();          // hand control back to the host
//! }
//! ```
//!
//! Same contract as [`crate::game`]: the host fills [`WorldInput`]/[`Wv`]
//! fixtures, steps the interpreter until `yield_frame` flips the yielded
//! flag, then applies the [`WorldCmd`]s it drained. Only plain data
//! crosses. Commands are the entire actuator surface.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};

use lina::vm::{api::Api, Ctx, Secs};
use lina::{native, LinaEnum, LinaStruct};

use crate::game::Vec3;

/// A room peer. Another presence in the same room, fed by the host
/// each frame. `x`/`y` are their cursor's page position projected to
/// world meters (the spot on the sheet they're standing at); `z` is
/// their floor distance out from the wall.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct Peer {
    pub id: String,
    pub name: String,
    /// Cursor hue (degrees), the nametag color.
    pub hue: f64,
    /// World-space position the host projected for them.
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// Aim direction (unit vector).
    pub ax: f64,
    pub ay: f64,
    pub az: f64,
}

/// A prop's telemetry line. One entry per prop in `WorldInput::props`,
/// so a program can read where its cars (or thrown balls) actually are.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct PropPose {
    pub id: String,
    /// Position, meters.
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// Heading about +Y (rad), the direction the body faces.
    pub yaw: f64,
    /// Ground speed, m/s (the vehicle's own speed for cars, |linvel|
    /// otherwise).
    pub speed: f64,
    /// `jcar` props only: 0 running, 1 crash, 2 finish, 4 fell (wasm
    /// `JulySim` flags). 0/absent for ordinary props.
    #[serde(default)]
    pub ended: f64,
    /// `jcar` props only: `dist_to_finish` under the armed corridor view.
    #[serde(default)]
    pub rem: f64,
    /// `jcar` props only: route-zone id under the car (0 = shared).
    #[serde(default)]
    pub zone: f64,
    /// `jcar` props only: the trained policy's obs vector (built in
    /// Rust, identical to training). Empty for ordinary props.
    #[serde(default)]
    pub obs: Vec<f64>,
}

/// One gamepad / flight stick as the host remaps it. Same shape
/// `game::input().pads` carries (throttle→`rt`, twist→`rx` on sticks).
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct WorldPad {
    pub lx: f64,
    pub ly: f64,
    pub rx: f64,
    pub ry: f64,
    pub lt: f64,
    pub rt: f64,
    pub buttons: Vec<String>,
}

/// Per-frame input snapshot the host hands the world via `world::input()`.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct WorldInput {
    /// Seconds since the previous frame.
    #[lina_dim("s")]
    pub dt: f64,
    /// Player position, meters.
    pub px: f64,
    pub py: f64,
    pub pz: f64,
    /// Player aim (unit vector).
    pub ax: f64,
    pub ay: f64,
    pub az: f64,
    /// Currently-held keys, lowercased.
    pub held: Vec<String>,
    /// Prop id in the player's hand, or null.
    pub grabbed: Option<String>,
    /// `won`, a prop scored the bucket this level.
    pub won: bool,
    /// Room peers this frame.
    pub peers: Vec<Peer>,
    /// Prop telemetry, id, position, heading, ground speed.
    #[serde(default)]
    pub props: Vec<PropPose>,
    /// Connected pads this frame (empty until a stick announces itself).
    #[serde(default)]
    pub pads: Vec<WorldPad>,
}

/// Edge-triggered world events since last frame, drained by
/// `world::events()`. `a`/`b`/`id`/`sensor` are prop ids (`ball-1`,
/// `spawn-3`…), `"player"`, or a sensor name.
#[derive(Debug, Clone, PartialEq, LinaEnum, serde::Serialize, serde::Deserialize)]
pub enum Wv {
    /// Two colliders touched or separated (`started` false), from the
    /// physics EventQueue, so it covers every real collision, not just
    /// goal volumes.
    Contact { a: String, b: String, started: bool },
    /// A body entered a `world::sensor` volume.
    Enter { sensor: String, id: String },
    /// A body left a `world::sensor` volume.
    Exit { sensor: String, id: String },
    /// The player grabbed a prop (mouse or `world::grab`).
    Grab { id: String },
    /// The player released a prop.
    Drop { id: String },
    /// A prop landed in the bucket, level-complete signal.
    Bucket { id: String },
    /// A presence joined the room.
    PeerJoin { id: String },
    /// A presence left.
    PeerLeave { id: String },
    /// The player opened a zine (a click, or `e` at it). `id` is the id
    /// `world::zine` returned; the host has already opened its card.
    Open { id: String },
}

/// The actuator surface. Everything a `use world` program can ask the
/// host's three.js/Rapier room to do. Serializes tagged for the wasm
/// boundary; `world3d.ts` applies each in order.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WorldCmd {
    /// Spawn a prop at a spot. `id` is the id Mimas got back from
    /// `world::spawn`, the host names the body it.
    Spawn {
        id: String,
        prop: String,
        x: f64,
        y: f64,
        z: f64,
        r: f64,
    },
    Despawn {
        id: String,
    },
    /// Rebuild/move the goal bin.
    Bucket {
        x: f64,
        z: f64,
        w: f64,
        h: f64,
        d: f64,
    },
    /// Named trigger volume. `Enter`/`Exit` events when any collider
    /// crosses. Invisible unless the program draws it a marker.
    Sensor {
        id: String,
        x: f64,
        y: f64,
        z: f64,
        w: f64,
        h: f64,
        d: f64,
    },
    Unsensor {
        id: String,
    },
    /// Teleport a prop (platforms, doors, kinematic this frame).
    Move {
        id: String,
        x: f64,
        y: f64,
        z: f64,
    },
    /// Impulse on a prop, particle-velocity bump for soft bodies.
    Impulse {
        id: String,
        x: f64,
        y: f64,
        z: f64,
    },
    /// Grab a prop as if the player clicked it.
    Grab {
        id: String,
    },
    Release,
    /// Player camera.
    Look {
        yaw: f64,
        pitch: f64,
    },
    Tp {
        x: f64,
        y: f64,
        z: f64,
    },
    /// HUD banner (sticky = stays until the next banner).
    Banner {
        text: String,
        sticky: bool,
    },
    Status {
        text: String,
    },
    /// Ink on the page wall, same path as the 2D pen.
    Pen {
        x: f64,
        y: f64,
    },
    PenTo {
        x: f64,
        y: f64,
    },
    PenUp,
    /// Declare the level won, banner + `won` flag.
    Win {
        text: String,
    },
    /// Continuous drive controls for a `car` prop, analog steering
    /// (-1..1), throttle (-1..1, negative reverses), and brake (0..1).
    /// Repeats each physics step until `park`.
    Drive {
        id: String,
        steer: f64,
        throttle: f64,
        brake: f64,
    },
    /// Continuous flight controls for a `plane` prop, bank/pitch/yaw
    /// (-1..1) and throttle (0..1). Repeats each physics step until
    /// `park`. A player at the stick overrides these.
    Fly {
        id: String,
        bank: f64,
        pitch: f64,
        yaw: f64,
        throttle: f64,
    },
    /// Seat the player in a `car`/`plane` (same as pressing `t` next to it).
    Board {
        id: String,
    },
    /// Release a car from `drive` control (engine/steer/brake zeroed).
    Park {
        id: String,
    },
    /// Recolor a prop's mesh, ghost cars need distinct paint.
    Tint {
        id: String,
        color: String,
    },
    /// Spawn the car-july joints rig on a Rust-rapier world built from
    /// this track grid, the wasm `JulySim` owns the car's physics; the
    /// host keeps a kinematic mirror body so telemetry/tint/despawn
    /// work. (x, z) offset the whole analog's origin in the room.
    Jcar {
        id: String,
        ascii: String,
        x: f64,
        z: f64,
    },
    /// Register a corridor view on a jcar prop: masked raster (card
    /// codes) + dist_to_finish field, the world a specialist trained
    /// in. Crash/finish/obs run against the armed view.
    JcarView {
        id: String,
        codes: Vec<f64>,
        field: Vec<f64>,
    },
    /// Arm a registered corridor view (0 = the full track's own).
    JcarArm {
        id: String,
        view: u32,
    },
    /// Back on the line: jcar rig restored to spawn, flags cleared.
    JcarReset {
        id: String,
    },
    /// A freestanding bookcase: a static frame with shelves and `label`
    /// on its top board, turned `yaw` radians about y.
    Bookcase {
        id: String,
        label: String,
        x: f64,
        z: f64,
        yaw: f64,
    },
    /// A zine on a shelf: a thin cover that opens `card` on the 2D sheet
    /// when the player clicks it or presses `e` at it. `read` (0..1)
    /// fades the cover a little and `dog_ear` folds one corner. A zine
    /// shows no count.
    Zine {
        id: String,
        card: String,
        title: String,
        x: f64,
        y: f64,
        z: f64,
        yaw: f64,
        read: f64,
        dog_ear: bool,
    },
    /// The room's walls show this photo: an image card's id or media
    /// name, or "" for the page's first image card.
    Backdrop {
        media: String,
    },
}

/// Host↔world channel for one [`World`] session. The [`crate::game::GameIo`]
/// twin. `NEEDS_TRACE = false`: plain data only.
#[derive(Default)]
struct WorldIo {
    input: RefCell<WorldInput>,
    events: RefCell<VecDeque<Wv>>,
    cmds: RefCell<Vec<WorldCmd>>,
    /// `world::spawn`'s client-side id counter, deterministic, so the
    /// id Mimas holds is the id the host names the body.
    spawn_n: Cell<u32>,
    /// `world::jcar_view`'s per-prop view counter, push-order, so both
    /// sides agree on the index without a round trip. View 0 is always
    /// the full track; `jcar_view` returns 1, 2, …
    jcar_view_n: RefCell<HashMap<String, u32>>,
    yielded: Cell<bool>,
    quit: Cell<bool>,
}

fn io<'gc>(ctx: Ctx<'gc>) -> &'gc WorldIo {
    ctx.fixture::<WorldIo>()
}

fn cmd(ctx: Ctx, c: WorldCmd) {
    // The native already warned (`runtime::refuse`); outside its own
    // runtime a command has no host to apply it, so it is dropped.
    if crate::runtime::of(ctx) != crate::runtime::Runtime::World {
        return;
    }
    io(ctx).cmds.borrow_mut().push(c);
}

// ── env reads ──────────────────────────────────────────────────────────

/// `world::input()`, this frame's snapshot: `dt`, player `px/py/pz`,
/// `ax/ay/az`, `held` keys, `grabbed` prop id, `won`, `peers`.
#[native]
#[effects(doc)]
fn input<'gc>(ctx: Ctx<'gc>) -> WorldInput {
    crate::runtime::refuse(ctx, "world::input", crate::runtime::Runtime::World);
    io(ctx).input.borrow().clone()
}

/// `world::events()`. Drain the frame's event list:
/// `Wv::Contact{…}`/`Enter`/`Exit`/`Grab`/`Drop`/`Bucket`/`PeerJoin`/`PeerLeave`/`Open`.
#[native]
#[effects(doc)]
fn events<'gc>(ctx: Ctx<'gc>) -> Vec<Wv> {
    crate::runtime::refuse(ctx, "world::events", crate::runtime::Runtime::World);
    io(ctx).events.borrow_mut().drain(..).collect()
}

/// `world::dt()`. Seconds since the last frame.
#[native]
#[effects(time)]
fn dt<'gc>(ctx: Ctx<'gc>) -> Secs {
    crate::runtime::refuse(ctx, "world::dt", crate::runtime::Runtime::World);
    Secs(io(ctx).input.borrow().dt)
}

/// `world::pos()`. The player's position.
#[native]
#[effects(doc)]
fn pos<'gc>(ctx: Ctx<'gc>) -> Vec3 {
    crate::runtime::refuse(ctx, "world::pos", crate::runtime::Runtime::World);
    let i = io(ctx).input.borrow();
    Vec3 {
        x: i.px,
        y: i.py,
        z: i.pz,
    }
}

/// `world::aim()`. The player's look direction (unit vector).
#[native]
#[effects(doc)]
fn aim<'gc>(ctx: Ctx<'gc>) -> Vec3 {
    crate::runtime::refuse(ctx, "world::aim", crate::runtime::Runtime::World);
    let i = io(ctx).input.borrow();
    Vec3 {
        x: i.ax,
        y: i.ay,
        z: i.az,
    }
}

/// `world::peers()`, this frame's room peers.
#[native]
#[effects(net)]
fn peers<'gc>(ctx: Ctx<'gc>) -> Vec<Peer> {
    crate::runtime::refuse(ctx, "world::peers", crate::runtime::Runtime::World);
    io(ctx).input.borrow().peers.clone()
}

// ── actuators ──────────────────────────────────────────────────────────

/// `world::spawn("blob"|"ball"|"box"|"car"|"plane", x, y, z, r?)` → prop
/// id. The id the host will name the body, usable with `move_to`/
/// `impulse`/`despawn`/`drive`/`fly` right away. `plane` is a kinematic
/// arcade flyer; `car` is the raycast vehicle.
#[native]
#[effects(doc)]
#[must_use]
fn spawn<'gc>(ctx: Ctx<'gc>, prop: &str, x: f64, y: f64, z: f64, r: Option<f64>) -> String {
    crate::runtime::refuse(ctx, "world::spawn", crate::runtime::Runtime::World);
    let n = io(ctx).spawn_n.get() + 1;
    io(ctx).spawn_n.set(n);
    let id = format!("spawn-{n}");
    cmd(
        ctx,
        WorldCmd::Spawn {
            id: id.clone(),
            prop: prop.to_string(),
            x,
            y,
            z,
            r: r.unwrap_or(0.0),
        },
    );
    id
}

/// `world::despawn(id)`. Remove a prop from the room.
#[native]
#[effects(doc)]
fn despawn<'gc>(ctx: Ctx<'gc>, id: &str) {
    crate::runtime::refuse(ctx, "world::despawn", crate::runtime::Runtime::World);
    cmd(ctx, WorldCmd::Despawn { id: id.to_string() });
}

/// `world::jcar(ascii, x?, z?)` → prop id. Spawn the car-july joints
/// rig on a Rust-rapier world built from the track grid
/// (`# . @ F , b ^ _`), its grid origin at room (x, z). The host runs
/// no physics for it. The wasm sim owns the chassis, wheels, walls and
/// ramps; `drive`/`tint`/`despawn` work as usual, and its `props`
/// telemetry carries `obs`/`ended`/`rem`/`zone`.
#[native]
#[effects(doc)]
#[must_use]
fn jcar<'gc>(ctx: Ctx<'gc>, ascii: &str, x: Option<f64>, z: Option<f64>) -> String {
    crate::runtime::refuse(ctx, "world::jcar", crate::runtime::Runtime::World);
    let n = io(ctx).spawn_n.get() + 1;
    io(ctx).spawn_n.set(n);
    let id = format!("spawn-{n}");
    cmd(
        ctx,
        WorldCmd::Jcar {
            id: id.clone(),
            ascii: ascii.to_string(),
            x: x.unwrap_or(0.0),
            z: z.unwrap_or(0.0),
        },
    );
    id
}

/// `world::jcar_view(id, codes, field)`. Register a corridor view on a
/// jcar prop: the masked raster as card codes (0 wall … 7 finish) and
/// its dist_to_finish (99999 = unreachable). The world a corridor
/// specialist trained in. Returns the view index for `jcar_arm`.
#[native]
#[effects(doc)]
fn jcar_view<'gc>(ctx: Ctx<'gc>, id: &str, codes: Vec<f64>, field: Vec<f64>) -> f64 {
    crate::runtime::refuse(ctx, "world::jcar_view", crate::runtime::Runtime::World);
    let n = {
        let mut m = io(ctx).jcar_view_n.borrow_mut();
        let n = m.get(id).copied().unwrap_or(1);
        m.insert(id.to_string(), n + 1);
        n
    };
    cmd(
        ctx,
        WorldCmd::JcarView {
            id: id.to_string(),
            codes,
            field,
        },
    );
    n as f64
}

/// `world::jcar_arm(id, view)`. Arm corridor view `view` (registered
/// order; 0 = the full track's own raster+field) on a jcar prop.
#[native]
#[effects(doc)]
fn jcar_arm<'gc>(ctx: Ctx<'gc>, id: &str, view: f64) {
    crate::runtime::refuse(ctx, "world::jcar_arm", crate::runtime::Runtime::World);
    cmd(
        ctx,
        WorldCmd::JcarArm {
            id: id.to_string(),
            view: view as u32,
        },
    );
}

/// `world::jcar_reset(id)`. Put a jcar prop back on the start line.
#[native]
#[effects(doc)]
fn jcar_reset<'gc>(ctx: Ctx<'gc>, id: &str) {
    crate::runtime::refuse(ctx, "world::jcar_reset", crate::runtime::Runtime::World);
    cmd(ctx, WorldCmd::JcarReset { id: id.to_string() });
}

/// `world::bucket(x, z, w?, h?, d?)`. Rebuild the goal bin.
#[native]
#[effects(doc)]
fn bucket<'gc>(ctx: Ctx<'gc>, x: f64, z: f64, w: Option<f64>, h: Option<f64>, d: Option<f64>) {
    crate::runtime::refuse(ctx, "world::bucket", crate::runtime::Runtime::World);
    cmd(
        ctx,
        WorldCmd::Bucket {
            x,
            z,
            w: w.unwrap_or(2.4),
            h: h.unwrap_or(1.5),
            d: d.unwrap_or(2.4),
        },
    );
}

/// `world::sensor(id, x, y, z, w, h, d)`. A named trigger volume:
/// `Enter`/`Exit` events as bodies cross. `world::unsensor(id)` removes.
#[native]
#[effects(doc)]
fn sensor<'gc>(ctx: Ctx<'gc>, id: &str, x: f64, y: f64, z: f64, w: f64, h: f64, d: f64) {
    crate::runtime::refuse(ctx, "world::sensor", crate::runtime::Runtime::World);
    cmd(
        ctx,
        WorldCmd::Sensor {
            id: id.to_string(),
            x,
            y,
            z,
            w,
            h,
            d,
        },
    );
}

#[native]
#[effects(doc)]
fn unsensor<'gc>(ctx: Ctx<'gc>, id: &str) {
    crate::runtime::refuse(ctx, "world::unsensor", crate::runtime::Runtime::World);
    cmd(ctx, WorldCmd::Unsensor { id: id.to_string() });
}

/// `world::move_to(id, x, y, z)`, teleport a prop or sensor (platforms,
/// doors). Kinematic, it does not fling what it touches.
#[native]
#[effects(doc)]
fn move_to<'gc>(ctx: Ctx<'gc>, id: &str, x: f64, y: f64, z: f64) {
    crate::runtime::refuse(ctx, "world::move_to", crate::runtime::Runtime::World);
    cmd(
        ctx,
        WorldCmd::Move {
            id: id.to_string(),
            x,
            y,
            z,
        },
    );
}

/// `world::impulse(id, x, y, z)`. Shove a prop.
#[native]
#[effects(doc)]
fn impulse<'gc>(ctx: Ctx<'gc>, id: &str, x: f64, y: f64, z: f64) {
    crate::runtime::refuse(ctx, "world::impulse", crate::runtime::Runtime::World);
    cmd(
        ctx,
        WorldCmd::Impulse {
            id: id.to_string(),
            x,
            y,
            z,
        },
    );
}

/// `world::grab(id)`. Put a prop in the player's hand.
#[native]
#[effects(doc)]
fn grab<'gc>(ctx: Ctx<'gc>, id: &str) {
    crate::runtime::refuse(ctx, "world::grab", crate::runtime::Runtime::World);
    cmd(ctx, WorldCmd::Grab { id: id.to_string() });
}

/// `world::release()`. Drop what's held.
#[native]
#[effects(doc)]
fn release<'gc>(ctx: Ctx<'gc>) {
    crate::runtime::refuse(ctx, "world::release", crate::runtime::Runtime::World);
    cmd(ctx, WorldCmd::Release);
}

/// `world::look(yaw, pitch)`. Turn the camera.
#[native]
#[effects(doc)]
fn look<'gc>(ctx: Ctx<'gc>, yaw: f64, pitch: f64) {
    crate::runtime::refuse(ctx, "world::look", crate::runtime::Runtime::World);
    cmd(ctx, WorldCmd::Look { yaw, pitch });
}

/// `world::tp(x, y, z)`. Teleport the player.
#[native]
#[effects(doc)]
fn tp<'gc>(ctx: Ctx<'gc>, x: f64, y: f64, z: f64) {
    crate::runtime::refuse(ctx, "world::tp", crate::runtime::Runtime::World);
    cmd(ctx, WorldCmd::Tp { x, y, z });
}

/// `world::banner(text, sticky?)`. The big center-screen line.
#[native]
#[effects(doc)]
fn banner<'gc>(ctx: Ctx<'gc>, text: &str, sticky: Option<bool>) {
    crate::runtime::refuse(ctx, "world::banner", crate::runtime::Runtime::World);
    cmd(
        ctx,
        WorldCmd::Banner {
            text: text.to_string(),
            sticky: sticky.unwrap_or(false),
        },
    );
}

/// `world::status(text)`. The host status line.
#[native]
#[effects(doc)]
fn status<'gc>(ctx: Ctx<'gc>, text: &str) {
    crate::runtime::refuse(ctx, "world::status", crate::runtime::Runtime::World);
    cmd(
        ctx,
        WorldCmd::Status {
            text: text.to_string(),
        },
    );
}

/// `world::drive(id, steer, throttle, brake)`. Set a car's analog
/// controls for this and following physics steps: steer -1..1 where
/// POSITIVE steers left (the july rig's native sign), throttle -1..1
/// (negative reverses), brake 0..1. The car drives itself, no player
/// needed at the wheel.
#[native]
#[effects(doc)]
fn drive<'gc>(ctx: Ctx<'gc>, id: &str, steer: f64, throttle: f64, brake: f64) {
    crate::runtime::refuse(ctx, "world::drive", crate::runtime::Runtime::World);
    cmd(
        ctx,
        WorldCmd::Drive {
            id: id.to_string(),
            steer,
            throttle,
            brake,
        },
    );
}

/// `world::fly(id, bank, pitch, yaw, throttle)`. Set a plane's analog
/// controls for this and following physics steps. Bank/pitch/yaw are
/// −1..1 rates; throttle is 0..1 thrust. A seated player overrides.
#[native]
#[effects(doc)]
fn fly<'gc>(ctx: Ctx<'gc>, id: &str, bank: f64, pitch: f64, yaw: f64, throttle: f64) {
    crate::runtime::refuse(ctx, "world::fly", crate::runtime::Runtime::World);
    cmd(
        ctx,
        WorldCmd::Fly {
            id: id.to_string(),
            bank,
            pitch,
            yaw,
            throttle,
        },
    );
}

/// `world::board(id)`. Seat the player in a car or plane (same as `t`).
#[native]
#[effects(doc)]
fn board<'gc>(ctx: Ctx<'gc>, id: &str) {
    crate::runtime::refuse(ctx, "world::board", crate::runtime::Runtime::World);
    cmd(ctx, WorldCmd::Board { id: id.to_string() });
}

/// `world::park(id)`. Release a car/`plane` from `drive`/`fly` control.
#[native]
#[effects(doc)]
fn park<'gc>(ctx: Ctx<'gc>, id: &str) {
    crate::runtime::refuse(ctx, "world::park", crate::runtime::Runtime::World);
    cmd(ctx, WorldCmd::Park { id: id.to_string() });
}

/// `world::tint(id, color)`. Recolor a prop's mesh: any colour a drawing
/// native takes (`"#4ec9f5"`, `"4ec9f5"`, a `Color`, `[r, g, b]`).
#[native]
#[effects(doc)]
fn tint<'gc>(ctx: Ctx<'gc>, id: &str, color: crate::game::ColorArg) {
    crate::runtime::refuse(ctx, "world::tint", crate::runtime::Runtime::World);
    // any colour spelling (H4: one reader); `null` leaves the prop as it is
    let Some([r, g, b, _]) = color.0 else { return };
    cmd(
        ctx,
        WorldCmd::Tint {
            id: id.to_string(),
            color: format!("#{r:02x}{g:02x}{b:02x}"),
        },
    );
}

/// `world::bookcase(label, x, z, yaw?)` → prop id. A freestanding
/// bookcase with shelves, standing on the floor at (x, z).
#[native]
#[effects(doc)]
#[must_use]
fn bookcase<'gc>(ctx: Ctx<'gc>, label: &str, x: f64, z: f64, yaw: Option<f64>) -> String {
    crate::runtime::refuse(ctx, "world::bookcase", crate::runtime::Runtime::World);
    let n = io(ctx).spawn_n.get() + 1;
    io(ctx).spawn_n.set(n);
    let id = format!("case-{n}");
    cmd(
        ctx,
        WorldCmd::Bookcase {
            id: id.clone(),
            label: label.to_string(),
            x,
            z,
            yaw: yaw.unwrap_or(0.0),
        },
    );
    id
}

// r[impl feed.room.zines]
/// `world::zine(card, title, x, y, z, yaw?, read?, dog_ear?)` → prop id.
/// A zine cover on a shelf. A click or `e` opens `card` (a card id, or
/// the title of a card on the page) on the 2D sheet and sends
/// `Wv::Open`. `read` (0..1) fades the cover; no zine shows a count.
#[native]
#[effects(doc)]
#[must_use]
#[allow(clippy::too_many_arguments)]
fn zine<'gc>(
    ctx: Ctx<'gc>,
    card: &str,
    title: &str,
    x: f64,
    y: f64,
    z: f64,
    yaw: Option<f64>,
    read: Option<f64>,
    dog_ear: Option<bool>,
) -> String {
    crate::runtime::refuse(ctx, "world::zine", crate::runtime::Runtime::World);
    let n = io(ctx).spawn_n.get() + 1;
    io(ctx).spawn_n.set(n);
    let id = format!("zine-{n}");
    cmd(
        ctx,
        WorldCmd::Zine {
            id: id.clone(),
            card: card.to_string(),
            title: title.to_string(),
            x,
            y,
            z,
            yaw: yaw.unwrap_or(0.0),
            read: read.unwrap_or(0.0).clamp(0.0, 1.0),
            dog_ear: dog_ear.unwrap_or(false),
        },
    );
    id
}

/// `world::backdrop(media?)`. Show a photo on the room's walls: an
/// image card's id or media name. None or "" takes the page's first
/// image card, so a photo dropped on the page becomes the backdrop.
#[native]
#[effects(doc)]
fn backdrop<'gc>(ctx: Ctx<'gc>, media: Option<&str>) {
    crate::runtime::refuse(ctx, "world::backdrop", crate::runtime::Runtime::World);
    cmd(
        ctx,
        WorldCmd::Backdrop {
            media: media.unwrap_or("").to_string(),
        },
    );
}

/// `world::win(text?)`. Mark the level won and banner it.
#[native]
#[effects(doc)]
fn win<'gc>(ctx: Ctx<'gc>, text: Option<&str>) {
    crate::runtime::refuse(ctx, "world::win", crate::runtime::Runtime::World);
    cmd(
        ctx,
        WorldCmd::Win {
            text: text.unwrap_or("★ level cleared!").to_string(),
        },
    );
}

/// `world::pen(x, y)`/`pen_to`/`pen_up`. Ink on the sheet wall, page px.
#[native]
#[effects(doc)]
fn pen<'gc>(ctx: Ctx<'gc>, x: f64, y: f64) {
    crate::runtime::refuse(ctx, "world::pen", crate::runtime::Runtime::World);
    cmd(ctx, WorldCmd::Pen { x, y });
}

#[native]
#[effects(doc)]
fn pen_to<'gc>(ctx: Ctx<'gc>, x: f64, y: f64) {
    crate::runtime::refuse(ctx, "world::pen_to", crate::runtime::Runtime::World);
    cmd(ctx, WorldCmd::PenTo { x, y });
}

#[native]
#[effects(doc)]
fn pen_up<'gc>(ctx: Ctx<'gc>) {
    crate::runtime::refuse(ctx, "world::pen_up", crate::runtime::Runtime::World);
    cmd(ctx, WorldCmd::PenUp);
}

/// `world::yield_frame()`. Return control to the host until next frame.
/// `paused` stops the dispatch loop mid-batch; see `game::yield_frame`.
#[native]
#[effects(yield)]
fn yield_frame<'gc>(ctx: Ctx<'gc>) {
    if crate::runtime::refuse(ctx, "world::yield_frame", crate::runtime::Runtime::World) {
        return;
    }
    io(ctx).yielded.set(true);
    ctx.state().paused.set(true);
}

/// `world::quit()`. End the program (host keeps the room).
#[native]
#[effects(yield)]
fn quit<'gc>(ctx: Ctx<'gc>) {
    if crate::runtime::refuse(ctx, "world::quit", crate::runtime::Runtime::World) {
        return;
    }
    io(ctx).quit.set(true);
}

/// `world::quitting()`. The host asked to leave (or `world::quit` ran).
#[native]
#[effects(yield)]
fn quitting<'gc>(ctx: Ctx<'gc>) -> bool {
    if crate::runtime::refuse(ctx, "world::quitting", crate::runtime::Runtime::World) {
        return true;
    }
    io(ctx).quit.get()
}

// ── registration ───────────────────────────────────────────────────────

/// Install the `world` library, `use world` in a `world` card's source.
pub fn install<'gc>(api: &mut Api<'_, 'gc>) {
    api.add_adt::<Peer>();
    api.add_adt::<PropPose>();
    api.add_adt::<WorldPad>();
    api.add_adt::<WorldInput>();
    api.add_adt::<Wv>();
    api.add_adt::<Vec3>();
    let mut w = api.module("world");
    w.add(input);
    w.add(events);
    w.add(dt);
    w.add(pos);
    w.add(aim);
    w.add(peers);
    w.add(spawn);
    w.add(jcar);
    w.add(jcar_view);
    w.add(jcar_arm);
    w.add(jcar_reset);
    w.add(despawn);
    w.add(bucket);
    w.add(sensor);
    w.add(unsensor);
    w.add(move_to);
    w.add(impulse);
    w.add(grab);
    w.add(release);
    w.add(look);
    w.add(tp);
    w.add(drive);
    w.add(fly);
    w.add(board);
    w.add(park);
    w.add(tint);
    w.add(bookcase);
    w.add(zine);
    w.add(backdrop);
    w.add(banner);
    w.add(status);
    w.add(win);
    w.add(pen);
    w.add(pen_to);
    w.add(pen_up);
    w.add(yield_frame);
    w.add(quit);
    w.add(quitting);
}

/// A running `use world` program. The [`crate::game::Game`] twin: a
/// [`lina::Vm`] stepped until `world::yield_frame()` returns control.
pub struct World {
    vm: lina::Vm,
    /// The program finished or faulted; `frame` is a no-op afterwards.
    pub finished: bool,
    /// Total bytecode ops executed across all frames.
    pub steps: u64,
}

/// Ops one frame may run before we assume the loop forgot `yield_frame`.
const FRAME_OP_BUDGET: u64 = 1_000_000;

impl World {
    /// Compile `source` with std + the `world` library.
    pub fn compile(source: &str) -> Result<Self, String> {
        crate::runtime::check_modules(source, crate::runtime::Runtime::World)?;
        let mut vm = lina::vm::Vm::compile(source, |api| {
            crate::runtime::install(api, crate::runtime::Runtime::World);
        })
        .map_err(|e| e.to_string())?;
        crate::tiering::maybe_enable(&mut vm);
        crate::runtime::set(&vm, crate::runtime::Runtime::World);
        // main thread, next to the user's documents
        vm.set_mem_budget(crate::game_mem_budget());
        Ok(Self {
            vm,
            finished: false,
            steps: 0,
        })
    }

    /// Lint warnings this world's compile carried (they live on the Vm).
    pub fn prog_diags(&self) -> Vec<crate::diag::ProgDiag> {
        crate::diag::warnings_of(&self.vm)
    }

    /// This program's inferred effect footprint.
    pub fn fx(&self) -> Vec<&'static str> {
        crate::diag::fx_of(&self.vm)
    }

    /// Set this frame's input snapshot and append its events.
    pub fn feed(&mut self, input: WorldInput, events: Vec<Wv>) {
        let io = self.vm.fixture::<WorldIo>();
        *io.input.borrow_mut() = input;
        io.events.borrow_mut().extend(events);
        io.cmds.borrow_mut().clear();
    }

    /// Set the flag `world::quitting()` reports, the host tearing down.
    pub fn request_quit(&mut self) {
        self.vm.fixture::<WorldIo>().quit.set(true);
    }

    /// Whether `world::quit()` or `request_quit` has fired.
    pub fn quitting(&self) -> bool {
        self.vm.fixture::<WorldIo>().quit.get()
    }

    /// [`feed`] + [`frame`], the common host operation.
    pub fn feed_and_frame(
        &mut self,
        input: WorldInput,
        events: Vec<Wv>,
    ) -> Result<Vec<WorldCmd>, String> {
        self.feed(input, events);
        self.frame()
    }

    /// Step until `yield_frame`, program end, a fault, or the op budget.
    /// Returns the commands issued since the last frame.
    /// `run_frame` batches FUEL ops per dispatch; `yield_frame` pauses it
    /// mid-batch via `State::paused`, so one frame is one entry.
    pub fn frame(&mut self) -> Result<Vec<WorldCmd>, String> {
        let io = self.vm.fixture::<WorldIo>();
        io.yielded.set(false);
        self.vm.set_op_budget(FRAME_OP_BUDGET + 1);
        if !self.finished {
            match self.vm.run_frame() {
                Ok(true) => self.finished = true,
                Ok(false) => {}
                Err(e) => {
                    self.finished = true;
                    self.steps += FRAME_OP_BUDGET + 1 - self.vm.ops_left();
                    if e.downcast_ref::<lina::vm::LocatedRtErr>()
                        .is_some_and(|l| matches!(l.kind, lina::vm::RtErr::OutOfFuel))
                    {
                        return Err(format!(
                            "frame ran {FRAME_OP_BUDGET} ops without yield_frame"
                        ));
                    }
                    let at = self
                        .vm
                        .current_position()
                        .and_then(|(body, pc, loc)| {
                            self.vm.source_text(loc.file_id).map(|text| {
                                let line =
                                    text[..loc.span.start.min(text.len())].matches('\n').count()
                                        + 1;
                                let name = self.vm.chunk_name(body).unwrap_or("?");
                                format!(" (in {name}, pc {pc}, line {line})")
                            })
                        })
                        .unwrap_or_default();
                    return Err(format!("{e}{at}"));
                }
            }
            self.steps += FRAME_OP_BUDGET + 1 - self.vm.ops_left();
        }
        let out = std::mem::take(&mut *io.cmds.borrow_mut());
        Ok(out)
    }

    /// `print`/`warn` lines since the last drain, same shape as
    /// [`crate::game::Game::take_lines`].
    pub fn take_lines(&mut self) -> Vec<crate::PrintLine> {
        let mut tables = std::collections::HashMap::new();
        self.vm
            .fixture::<lina::vm::fixtures::Prints>()
            .take()
            .into_iter()
            .filter_map(|(loc, kind, text)| {
                if loc.is_synthetic() {
                    return None;
                }
                let src = self.vm.source_text(loc.file_id())?;
                // one line table per source, not a scan from byte 0 per print
                let table = tables
                    .entry(loc.file_id())
                    .or_insert_with(|| crate::LineTable::new(&src));
                let (line, col, len) = table.line_col16(&src, loc.span.start(), loc.span.len());
                Some(crate::PrintLine {
                    line,
                    col,
                    len,
                    text,
                    warn: kind == lina::vm::fixtures::PrintKind::Warn,
                })
            })
            .collect()
    }
}

/// JS boundary: `{"dt", "px"…, "peers":[…], "events":[…]}` →
/// `(WorldInput, Vec<Wv>)`. Events travel flat-tagged like the game's:
/// `{"kind":"contact","a":..,"b":..,"started":true}`.
pub fn input_from_json(v: &serde_json::Value) -> (WorldInput, Vec<Wv>) {
    let input: WorldInput = serde_json::from_value(v.clone()).unwrap_or_default();
    let events = v["events"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    let f = |k: &str| e[k].as_str().unwrap_or("").to_string();
                    match e["kind"].as_str()? {
                        "contact" => Some(Wv::Contact {
                            a: f("a"),
                            b: f("b"),
                            started: e["started"].as_bool().unwrap_or(false),
                        }),
                        "enter" => Some(Wv::Enter {
                            sensor: f("sensor"),
                            id: f("id"),
                        }),
                        "exit" => Some(Wv::Exit {
                            sensor: f("sensor"),
                            id: f("id"),
                        }),
                        "grab" => Some(Wv::Grab { id: f("id") }),
                        "drop" => Some(Wv::Drop { id: f("id") }),
                        "bucket" => Some(Wv::Bucket { id: f("id") }),
                        "peer_join" => Some(Wv::PeerJoin { id: f("id") }),
                        "peer_leave" => Some(Wv::PeerLeave { id: f("id") }),
                        "open" => Some(Wv::Open { id: f("id") }),
                        _ => None,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    (input, events)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_program_spawns_and_sees_events() {
        let src = r#"use world;
let spawned = "";
while !world::quitting() {
    let inp = world::input();
    let evs = world::events();
    if spawned == "" {
        spawned = world::spawn("blob", 2.0, 3.0, 6.0, 0.45);
        world::bucket(0.0, 11.0, 2.4, 1.5, 2.4);
    }
    for e in evs {
        match e {
            Wv::Bucket { id } => {
                if id == spawned {
                    world::banner(f"{id} scored!");
                    world::win();
                }
            },
            _ => {},
        }
    }
    world::yield_frame();
}
"#;
        let mut w = World::compile(src).unwrap();
        let cmds = w.feed_and_frame(WorldInput::default(), vec![]).unwrap();
        assert!(matches!(&cmds[0], WorldCmd::Spawn { prop, .. } if prop == "blob"));
        assert!(matches!(&cmds[1], WorldCmd::Bucket { .. }));
        let cmds = w
            .feed_and_frame(
                WorldInput::default(),
                vec![Wv::Bucket {
                    id: "spawn-1".into(),
                }],
            )
            .unwrap();
        assert!(cmds.iter().any(|c| matches!(c, WorldCmd::Banner { .. })));
        assert!(cmds.iter().any(|c| matches!(c, WorldCmd::Win { .. })));
    }

    #[test]
    fn world_drive_tint_and_props() {
        let src = r#"use world;
let booted = false;
while !world::quitting() {
    let inp = world::input();
    if !booted {
        booted = true;
        let car = world::spawn("car", 0.0, 0.7, 0.0);
        world::tint(car, "4ec9f5");
        world::drive(car, 0.3, 0.8, 0.0);
    }
    for p in inp.props {
        if p.id == "spawn-1" && p.speed > 5.0 {
            world::park(p.id);
        }
    }
    world::yield_frame();
}
"#;
        let mut w = World::compile(src).unwrap();
        let cmds = w.feed_and_frame(WorldInput::default(), vec![]).unwrap();
        assert!(
            cmds.iter().any(|c| matches!(c, WorldCmd::Drive {
            steer, throttle, ..
        } if *steer == 0.3 && *throttle == 0.8)),
            "cmds: {cmds:?}"
        );
        assert!(cmds.iter().any(|c| matches!(c, WorldCmd::Tint { .. })));
        // Props telemetry feeds back: a fast spawn-1 gets parked.
        let inp = WorldInput {
            props: vec![PropPose {
                id: "spawn-1".into(),
                speed: 6.0,
                ..PropPose::default()
            }],
            ..WorldInput::default()
        };
        let cmds = w.feed_and_frame(inp, vec![]).unwrap();
        assert!(
            cmds.iter()
                .any(|c| matches!(c, WorldCmd::Park { id } if id == "spawn-1")),
            "cmds: {cmds:?}"
        );
    }

    /// The bundled `racer3d` page's world-card source must compile,
    /// it's the `use world` program that spawns the car, the gates,
    /// and the cones and counts laps off the sensor stream.
    #[test]
    fn racer3d_world_compiles() {
        let src = include_str!("../../web/games/racer3d.lina");
        let mut w = World::compile(src).unwrap();
        // First frame: the boot block fires, one car spawn, 8 sensors,
        // a run of cone boxes, then tp/look/banner.
        let cmds = w.feed_and_frame(WorldInput::default(), vec![]).unwrap();
        assert!(
            cmds.iter()
                .any(|c| matches!(c, WorldCmd::Spawn { prop, .. } if prop == "car")),
            "cmds: {cmds:?}"
        );
        assert!(
            cmds.iter()
                .filter(|c| matches!(c, WorldCmd::Sensor { .. }))
                .count()
                == 8,
            "7 gates + finish: {cmds:?}"
        );
        // A gate Enter for the car advances the lap counter.
        let cmds = w
            .feed_and_frame(
                WorldInput::default(),
                vec![Wv::Enter {
                    sensor: "g1".into(),
                    id: "spawn-1".into(),
                }],
            )
            .unwrap();
        assert!(
            cmds.iter()
                .any(|c| matches!(c, WorldCmd::Banner { text, .. } if text.contains("gate 1/7"))),
            "cmds: {cmds:?}"
        );
    }

    /// The bundled `racerghosts` page compiles with its generated
    /// `use "racer-viz-data"` include spliced, spawns one tinted car
    /// per solver, and drives each via the autopilot the moment prop
    /// telemetry arrives.
    #[test]
    fn racerghosts_world_compiles_and_drives() {
        let src = include_str!("../../web/games/racerghosts.lina");
        let data = include_str!("../../web/games/racer-viz-data.lina");
        let src = crate::splice_includes(src, |inc| {
            (inc == "racer-viz-data").then(|| data.to_string())
        })
        .unwrap();
        let mut w = World::compile(&src).unwrap();
        let cmds = w.feed_and_frame(WorldInput::default(), vec![]).unwrap();
        let cars: Vec<String> = cmds
            .iter()
            .filter_map(|c| match c {
                WorldCmd::Spawn { id, prop, .. } if prop == "car" => Some(id.clone()),
                _ => None,
            })
            .collect();
        assert!(cars.len() >= 2, "one ghost per solver: {cmds:?}");
        assert!(cmds.iter().any(|c| matches!(c, WorldCmd::Tint { .. })));
        // Feed each car's pose as at-line-start so pursuit issues drive
        // commands on the very next control tick (100ms of dt).
        let inp = WorldInput {
            dt: 0.2,
            props: cars
                .iter()
                .map(|id| PropPose {
                    id: id.clone(),
                    ..PropPose::default()
                })
                .collect(),
            ..WorldInput::default()
        };
        let cmds = w.feed_and_frame(inp, vec![]).unwrap();
        assert!(
            cmds.iter().any(|c| matches!(c, WorldCmd::Drive { .. })),
            "ghosts should be driving: {cmds:?}"
        );
    }

    /// The bundled `racerdrive` page compiles with its generated data,
    /// spawns a car plus wall markers, and (once prop telemetry
    /// arrives) closes the loop: the in-page actor emits `Drive`
    /// commands for its own car.
    #[test]
    fn racerdrive_world_compiles_and_drives() {
        let src = include_str!("../../web/games/racerdrive.lina");
        let data = include_str!("../../web/games/racer-viz-data.lina");
        let src = crate::splice_includes(src, |inc| {
            (inc == "racer-viz-data").then(|| data.to_string())
        })
        .unwrap();
        let mut w = World::compile(&src).unwrap();
        let cmds = w.feed_and_frame(WorldInput::default(), vec![]).unwrap();
        let car = cmds
            .iter()
            .find_map(|c| match c {
                WorldCmd::Spawn { id, prop, .. } if prop == "car" => Some(id.clone()),
                _ => None,
            })
            .expect("a car spawn: {cmds:?}");
        assert!(
            cmds.iter()
                .filter(|c| matches!(c, WorldCmd::Sensor { .. }))
                .count()
                > 50,
            "wall markers should dot the corridors: {cmds:?}"
        );
        // Ticks of telemetry: the control loop needs a pose delta
        // before it trusts the velocity channels. The parked pose is
        // off the exported field, so the page may crash-reset and
        // respawn a fresh car, follow whichever id is current and
        // collect commands from every frame.
        let mut car = car;
        let mut saw_drive = false;
        for _ in 0..4 {
            let cmds = w
                .feed_and_frame(
                    WorldInput {
                        dt: 0.2,
                        props: vec![PropPose {
                            id: car.clone(),
                            ..PropPose::default()
                        }],
                        ..WorldInput::default()
                    },
                    vec![],
                )
                .unwrap();
            for c in &cmds {
                match c {
                    WorldCmd::Spawn { id, prop, .. } if prop == "car" => car = id.clone(),
                    WorldCmd::Drive { id, .. } if *id == car => saw_drive = true,
                    _ => {}
                }
            }
        }
        assert!(saw_drive, "the specialist should be driving its car");
    }

    /// The bundled `racerjuly` page compiles, spawns the joints rig via
    /// `world::jcar`, registers one corridor view per specialist, arms
    /// the first, and closes the loop on the sim's own obs/ended/rem
    /// telemetry.
    #[test]
    fn racerjuly_world_compiles_and_drives() {
        let src = include_str!("../../web/games/racerjuly.lina");
        let data = include_str!("../../web/games/racer-viz-data.lina");
        let src = crate::splice_includes(src, |inc| {
            (inc == "racer-viz-data").then(|| data.to_string())
        })
        .unwrap();
        let mut w = World::compile(&src).unwrap();
        let cmds = w.feed_and_frame(WorldInput::default(), vec![]).unwrap();
        let car = cmds
            .iter()
            .find_map(|c| match c {
                WorldCmd::Jcar { id, .. } => Some(id.clone()),
                _ => None,
            })
            .expect("a jcar spawn: {cmds:?}");
        let views = cmds
            .iter()
            .filter(|c| matches!(c, WorldCmd::JcarView { .. }))
            .count();
        assert!(views >= 3, "one corridor view per specialist: {views}");
        assert!(
            cmds.iter()
                .any(|c| matches!(c, WorldCmd::JcarArm { id, view } if *id == car && *view == 1)),
            "the first corridor should be armed: {cmds:?}"
        );
        // With a live prop in telemetry (obs + ended = running), the
        // page runs the actor and emits Drive for its car.
        let mut saw_drive = false;
        for _ in 0..3 {
            let cmds = w
                .feed_and_frame(
                    WorldInput {
                        dt: 0.016,
                        props: vec![PropPose {
                            id: car.clone(),
                            obs: vec![0.0; 19],
                            ..PropPose::default()
                        }],
                        ..WorldInput::default()
                    },
                    vec![],
                )
                .unwrap();
            saw_drive |= cmds
                .iter()
                .any(|c| matches!(c, WorldCmd::Drive { id, .. } if *id == car));
        }
        assert!(saw_drive, "the specialist should be driving the jcar");
    }

    /// The bundled `dogfight` page boards a plane, tints drones, and
    /// flies them on `world::fly`, covers spawn("plane")/board/fly/tint.
    #[test]
    fn dogfight_world_compiles_and_boards() {
        let src = include_str!("../../web/games/dogfight.lina");
        let mut w = World::compile(src).unwrap();
        let cmds = w.feed_and_frame(WorldInput::default(), vec![]).unwrap();
        let planes: Vec<_> = cmds
            .iter()
            .filter_map(|c| match c {
                WorldCmd::Spawn { id, prop, .. } if prop == "plane" => Some(id.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(planes.len(), 4, "player + 3 drones: {cmds:?}");
        assert!(
            cmds.iter()
                .any(|c| matches!(c, WorldCmd::Board { id } if *id == planes[0])),
            "player should be boarded: {cmds:?}"
        );
        assert!(
            cmds.iter().any(|c| matches!(c, WorldCmd::Fly { .. })),
            "drones should be under fly: {cmds:?}"
        );
    }

    // r[verify feed.room.layout]
    // r[verify feed.room.zines]
    /// The bundled `feed-room` page builds the reading room from
    /// feed-kit's `room()`: freestanding bookcases, zines that carry no
    /// count, the wall photo, and a greeting that says who is there.
    #[test]
    fn feed_room_world_compiles_and_greets() {
        let src = include_str!("../../web/games/feed-room.lina");
        let kit = include_str!("../../web/games/feed-kit.lina");
        let src = crate::splice_includes(src, |inc| (inc == "feed-kit").then(|| kit.to_string()))
            .unwrap();
        let mut w = World::compile(&src).unwrap();
        let cmds = w.feed_and_frame(WorldInput::default(), vec![]).unwrap();
        assert!(
            cmds.iter().any(|c| matches!(c, WorldCmd::Tp { .. })),
            "the reader should stand before the shelves: {cmds:?}"
        );
        assert!(
            cmds.iter()
                .any(|c| matches!(c, WorldCmd::Banner { sticky: true, .. })),
            "the room should show its sticky banner: {cmds:?}"
        );
        assert!(
            cmds.iter()
                .any(|c| matches!(c, WorldCmd::Status { text } if text.contains("alone"))),
            "an empty room should say so: {cmds:?}"
        );
        let cases = cmds
            .iter()
            .filter(|c| matches!(c, WorldCmd::Bookcase { .. }))
            .count();
        assert_eq!(cases, 3, "one bookcase per tag tab: {cmds:?}");
        let zines: Vec<(String, String, f64, bool)> = cmds
            .iter()
            .filter_map(|c| match c {
                WorldCmd::Zine {
                    id,
                    title,
                    read,
                    dog_ear,
                    z,
                    ..
                } => {
                    assert!(
                        *z > 1.0 && *z < 16.0,
                        "a zine stands inside the room: {c:?}"
                    );
                    Some((id.clone(), title.clone(), *read, *dog_ear))
                }
                _ => None,
            })
            .collect();
        assert_eq!(zines.len(), 5, "every shown post is a zine: {zines:?}");
        assert!(zines.iter().all(|(_, _, r, _)| (0.0..=1.0).contains(r)));
        assert!(
            zines.iter().any(|(_, _, _, d)| *d),
            "a read zine folds a corner"
        );
        assert!(
            cmds.iter().any(|c| matches!(c, WorldCmd::Backdrop { .. })),
            "the room asks for its wall photo: {cmds:?}"
        );
        // Opening a zine names it in the status line.
        let (id, title, _, _) = zines[0].clone();
        let cmds = w
            .feed_and_frame(WorldInput::default(), vec![Wv::Open { id }])
            .unwrap();
        assert!(
            cmds.iter().any(
                |c| matches!(c, WorldCmd::Status { text } if text == &format!("reading {title}"))
            ),
            "an opened zine says what is open: {cmds:?}"
        );
    }

    // r[verify feed.room.zines]
    /// The zine command crosses the wasm boundary with its card, its
    /// read fade and its folded corner, and the read fade stays in 0..1.
    #[test]
    fn zine_and_backdrop_commands_serialize() {
        let src = r#"use world;
let a = world::zine("card-1", "A zine", 0.5, 1.2, 3.0, 0.0, 4.0, true);
let b = world::bookcase("📚 Blogs", 0.0, 2.0);
world::backdrop();
world::yield_frame();
"#;
        let mut w = World::compile(src).unwrap();
        let cmds = w.feed_and_frame(WorldInput::default(), vec![]).unwrap();
        let v: Vec<serde_json::Value> = cmds
            .iter()
            .map(|c| serde_json::to_value(c).unwrap())
            .collect();
        let zine = v
            .iter()
            .find(|c| c["kind"] == "zine")
            .expect("a zine command");
        assert_eq!(zine["card"], "card-1");
        assert_eq!(zine["read"], 1.0);
        assert_eq!(zine["dog_ear"], true);
        let case = v
            .iter()
            .find(|c| c["kind"] == "bookcase")
            .expect("a bookcase command");
        assert_eq!(case["yaw"], 0.0);
        assert_ne!(zine["id"], case["id"], "every prop gets its own id");
        let back = v
            .iter()
            .find(|c| c["kind"] == "backdrop")
            .expect("a backdrop command");
        assert_eq!(
            back["media"], "",
            "no media means the page's first image card"
        );
    }
}

#[cfg(test)]
mod json_tests {
    use super::*;

    #[test]
    fn input_json_decodes_events() {
        let (_i, evs) = input_from_json(&serde_json::json!({
            "dt": 0.016,
            "events": [{"kind":"grab","id":"x-1"},{"kind":"bucket","id":"b-2"},{"kind":"enter","sensor":"gate","id":"s"}],
        }));
        assert_eq!(evs.len(), 3);
        assert!(matches!(evs[0], Wv::Grab { .. }));
    }

    #[test]
    fn input_json_decodes_open() {
        let (_i, evs) = input_from_json(&serde_json::json!({
            "events": [{"kind":"open","id":"zine-4"}],
        }));
        assert_eq!(
            evs,
            vec![Wv::Open {
                id: "zine-4".into()
            }]
        );
    }

    #[test]
    fn fed_events_reach_the_program() {
        let src = r#"use world;
let n = 0;
while !world::quitting() {
    for e in world::events() { n += 1; world::banner(f"ev {n}", false); }
    world::yield_frame();
}
"#;
        let mut w = World::compile(src).unwrap();
        w.feed_and_frame(WorldInput::default(), vec![]).unwrap();
        let cmds = w
            .feed_and_frame(WorldInput::default(), vec![Wv::Grab { id: "x".into() }])
            .unwrap();
        assert!(
            cmds.iter().any(|c| matches!(c, WorldCmd::Banner { .. })),
            "cmds: {cmds:?}"
        );
    }
}
