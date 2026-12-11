//! `scene::`, a thin 3D view a `use game` program draws next to its 2D
//! prims.
//!
//! ```lina
//! use game;
//! use scene;
//!
//! scene::material("red", "#d03030", 0.6, 0.1);
//! scene::mesh("ball", "sphere", [0.5], "red");
//! while !game::quitting() {
//!     scene::xf("ball", 0.0, 1.0 + game::input().dt.to(1s), -4.0);
//!     scene::camera(0.0, 1.6, 0.0, 0.0, 0.0);
//!     game::text(10.0px, 24.0px, "the HUD is ordinary game draws", 16.0px, "#ffffff");
//!     game::yield_frame();
//! }
//! ```
//!
//! The contract is the 2D one: a native records a [`SceneCmd`] in the
//! VM's [`SceneIo`] fixture, the frame drains them, and the host applies
//! them to its Three.js scene in call order. The view is retained: a
//! mesh stays until `scene::despawn`, so a program uploads a voxel chunk
//! once and moves a body with `scene::xf` each frame. A program may also
//! re-declare everything every frame: [`SceneIo`] keeps the hash of the
//! last command it sent per object and drops a repeat, so only changes
//! cross the wire (the per-frame diff the 2D prims get from the host).
//! The first drain of a session leads with [`SceneCmd::Reset`], so a
//! recompile starts from an empty view.
//!
//! `game::` draws are the HUD: while a scene is live the host clears the
//! 2D layer to transparent and paints it over the 3D canvas.
//! `scene::hud(false)` hides that layer.

use std::cell::{Cell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use lina::native;
use lina::vm::{api::Api, Ctx};

use crate::world::Peer;
use crate::GameOut;

/// One change to the host's 3D view. Serializes tagged (`kind`) for
/// the wasm boundary; `scene3d.lina` applies each in order.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SceneCmd {
    /// Drop every object, material and light: a new session.
    Reset,
    /// A primitive mesh: `geom` is `box` (`dims` w h d), `sphere`
    /// (r), `plane` (w d), `capsule` (r len) or `cylinder` (r h).
    Mesh { id: String, geom: String, dims: Vec<f64>, mat: String },
    /// A raw indexed triangle mesh: `pos`/`norm`/`col` are flat xyz /
    /// rgb lists, `idx` triangle corners. `norm` may be empty (the host
    /// computes vertex normals), `col` empty (no vertex colors).
    Buffer { id: String, pos: Vec<f64>, norm: Vec<f64>, col: Vec<f64>, idx: Vec<i64>, mat: String },
    /// A named material any mesh can name. `opacity < 1` turns on
    /// blending; `vertex_colors` reads a buffer's `col`.
    Material {
        id: String,
        color: String,
        rough: f64,
        metal: f64,
        emissive: String,
        vertex_colors: bool,
        opacity: f64,
        wire: bool,
    },
    /// Place an object: position, Euler angles (yaw about +Y, then
    /// pitch about +X, then roll about +Z, radians) and a uniform scale.
    Xf { id: String, x: f64, y: f64, z: f64, yaw: f64, pitch: f64, roll: f64, s: f64 },
    /// The camera: eye position, yaw/pitch (radians; yaw 0 looks down
    /// −Z, pitch up positive) and vertical field of view in degrees.
    Camera { x: f64, y: f64, z: f64, yaw: f64, pitch: f64, fov: f64 },
    /// A light: `sun` (directional, from `x,y,z` toward the origin),
    /// `hemi` (sky `color`, ground `ground`), `point` (at `x,y,z`) or
    /// `ambient`.
    Light { id: String, light: String, color: String, ground: String, intensity: f64, x: f64, y: f64, z: f64 },
    /// Linear fog from `near` to `far` metres.
    Fog { color: String, near: f64, far: f64 },
    /// The clear color behind everything.
    Sky { color: String },
    /// A post pass over the frame: `none`, `halftone` or `comic`.
    /// `amount` is the dot size in px (0 = the preset's own).
    Post { preset: String, amount: f64 },
    /// Show or hide the 2D `game::` layer over the view.
    Hud { on: bool },
    /// Remove an object, a light, or a material by id.
    Despawn { id: String },
}

impl SceneCmd {
    /// The dedupe slot: a later command for the same slot replaces the
    /// earlier one, so an identical repeat can be dropped.
    fn slot(&self) -> Option<String> {
        Some(match self {
            SceneCmd::Reset | SceneCmd::Despawn { .. } => return None,
            SceneCmd::Mesh { id, .. } | SceneCmd::Buffer { id, .. } => format!("g:{id}"),
            SceneCmd::Material { id, .. } => format!("m:{id}"),
            SceneCmd::Xf { id, .. } => format!("x:{id}"),
            SceneCmd::Light { id, .. } => format!("l:{id}"),
            SceneCmd::Camera { .. } => "camera".into(),
            SceneCmd::Fog { .. } => "fog".into(),
            SceneCmd::Sky { .. } => "sky".into(),
            SceneCmd::Post { .. } => "post".into(),
            SceneCmd::Hud { .. } => "hud".into(),
        })
    }
}

/// Host↔scene channel for one session. Plain data: `NEEDS_TRACE` false.
#[derive(Default)]
pub struct SceneIo {
    cmds: RefCell<Vec<SceneCmd>>,
    /// Hash of the last command sent per slot, see [`SceneCmd::slot`].
    sent: RefCell<HashMap<String, u64>>,
    /// The session has drained once: `Reset` was already sent.
    started: Cell<bool>,
    /// The page's other readers this frame (`scene::peers`), fed by the
    /// host from its presence channel.
    peers: RefCell<Vec<Peer>>,
}

fn io<'gc>(ctx: Ctx<'gc>) -> &'gc SceneIo {
    ctx.fixture::<SceneIo>()
}

fn hash_of(c: &SceneCmd) -> u64 {
    let mut h = DefaultHasher::new();
    serde_json::to_string(c).unwrap_or_default().hash(&mut h);
    h.finish()
}

// r[impl scene.retained]
fn push(ctx: Ctx, c: SceneCmd) {
    let io = io(ctx);
    match c.slot() {
        Some(slot) => {
            let h = hash_of(&c);
            if io.sent.borrow().get(&slot) == Some(&h) {
                return;
            }
            io.sent.borrow_mut().insert(slot, h);
        }
        None => {
            if let SceneCmd::Despawn { id } = &c {
                let mut sent = io.sent.borrow_mut();
                for p in ["g:", "m:", "x:", "l:"] {
                    sent.remove(&format!("{p}{id}"));
                }
            }
        }
    }
    io.cmds.borrow_mut().push(c);
}

/// The frame's commands, in call order, and clear them. The first drain
/// of a session leads with `Reset`.
// r[impl scene.reset]
pub fn take_cmds(vm: &lina::Vm) -> Vec<SceneCmd> {
    let io = vm.fixture::<SceneIo>();
    let mut cmds = std::mem::take(&mut *io.cmds.borrow_mut());
    if !io.started.get() && !cmds.is_empty() {
        io.started.set(true);
        cmds.insert(0, SceneCmd::Reset);
    }
    cmds
}

/// Feed this frame's peers (`scenePeers` in the frame input JSON: `id`,
/// `name`, `hue` and a `pose` list `[x, y, z, yaw, pitch]`).
// r[impl scene.peers]
pub fn feed_json(vm: &lina::Vm, v: &serde_json::Value) {
    let Some(list) = v["scenePeers"].as_array() else { return };
    let peers = list
        .iter()
        .map(|p| {
            let pose: Vec<f64> = p["pose"]
                .as_array()
                .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect())
                .unwrap_or_default();
            let at = |i: usize| pose.get(i).copied().unwrap_or(0.0);
            let (yaw, pitch) = (at(3), at(4));
            Peer {
                id: p["id"].as_str().unwrap_or("").to_string(),
                name: p["name"].as_str().unwrap_or("").to_string(),
                hue: p["hue"].as_f64().unwrap_or(0.0),
                x: at(0),
                y: at(1),
                z: at(2),
                ax: -yaw.sin() * pitch.cos(),
                ay: pitch.sin(),
                az: -yaw.cos() * pitch.cos(),
            }
        })
        .collect();
    *vm.fixture::<SceneIo>().peers.borrow_mut() = peers;
}

fn round4(v: &[f64]) -> Vec<f64> {
    v.iter().map(|x| (x * 1e4).round() / 1e4).collect()
}

// ── natives ────────────────────────────────────────────────────────────

/// `scene::mesh(id, geom, dims, mat?)`. A primitive mesh named `id`:
/// `"box"` `[w, h, d]`, `"sphere"` `[r]`, `"plane"` `[w, d]` (lying
/// flat, facing up), `"capsule"` `[r, len]` or `"cylinder"` `[r, h]`,
/// in metres, painted with material `mat` (`scene::material`).
/// Re-declaring the same mesh is free; a new shape replaces it.
#[native]
#[effects(doc)]
fn mesh<'gc>(ctx: Ctx<'gc>, id: &str, geom: &str, dims: Vec<f64>, mat: Option<String>) {
    push(ctx, SceneCmd::Mesh { id: id.into(), geom: geom.into(), dims, mat: mat.unwrap_or_default() });
}

/// `scene::buffer(id, pos, norm, col, idx, mat?)`. A raw indexed mesh
/// (a voxel chunk): `pos` flat `x, y, z` corners, `norm` one normal per
/// corner (or `[]` to let the host compute them), `col` one `r, g, b`
/// (0..1) per corner (or `[]`), `idx` three corner indices per
/// triangle. An empty `pos` removes the mesh's geometry.
#[native]
#[effects(doc)]
fn buffer<'gc>(ctx: Ctx<'gc>, id: &str, pos: Vec<f64>, norm: Vec<f64>, col: Vec<f64>, idx: Vec<i64>, mat: Option<String>) {
    push(
        ctx,
        SceneCmd::Buffer {
            id: id.into(),
            pos: round4(&pos),
            norm: round4(&norm),
            col: round4(&col),
            idx,
            mat: mat.unwrap_or_default(),
        },
    );
}

/// `scene::material(id, color, rough?, metal?, emissive?, vertex_colors?,
/// opacity?, wire?)`. A named physically based material: `color` and
/// `emissive` are hex (`"#d03030"`), `rough`/`metal` 0..1 (0.8 and 0),
/// `vertex_colors` reads a buffer's `col`, `opacity` below 1 blends,
/// `wire` draws edges only.
#[native]
#[effects(doc)]
fn material<'gc>(
    ctx: Ctx<'gc>,
    id: &str,
    color: &str,
    rough: Option<f64>,
    metal: Option<f64>,
    emissive: Option<String>,
    vertex_colors: Option<bool>,
    opacity: Option<f64>,
    wire: Option<bool>,
) {
    push(
        ctx,
        SceneCmd::Material {
            id: id.into(),
            color: color.into(),
            rough: rough.unwrap_or(0.8),
            metal: metal.unwrap_or(0.0),
            emissive: emissive.unwrap_or_else(|| "#000000".into()),
            vertex_colors: vertex_colors.unwrap_or(false),
            opacity: opacity.unwrap_or(1.0),
            wire: wire.unwrap_or(false),
        },
    );
}

/// `scene::xf(id, x, y, z, yaw?, pitch?, roll?, s?)`. Place object `id`
/// without re-uploading its geometry: position in metres (y up), Euler
/// angles in radians, uniform scale `s` (1).
#[native]
#[effects(doc)]
#[allow(clippy::too_many_arguments)]
fn xf<'gc>(ctx: Ctx<'gc>, id: &str, x: f64, y: f64, z: f64, yaw: Option<f64>, pitch: Option<f64>, roll: Option<f64>, s: Option<f64>) {
    push(
        ctx,
        SceneCmd::Xf {
            id: id.into(),
            x,
            y,
            z,
            yaw: yaw.unwrap_or(0.0),
            pitch: pitch.unwrap_or(0.0),
            roll: roll.unwrap_or(0.0),
            s: s.unwrap_or(1.0),
        },
    );
}

/// `scene::camera(x, y, z, yaw, pitch, fov?)`. The eye: yaw 0 looks
/// down −Z, positive yaw turns left, positive pitch looks up; `fov` is
/// the vertical field of view in degrees (70).
#[native]
#[effects(doc)]
fn camera<'gc>(ctx: Ctx<'gc>, x: f64, y: f64, z: f64, yaw: f64, pitch: f64, fov: Option<f64>) {
    push(ctx, SceneCmd::Camera { x, y, z, yaw, pitch, fov: fov.unwrap_or(70.0) });
}

/// `scene::look_at(x, y, z, tx, ty, tz, fov?)`. The eye at `x, y, z`
/// looking at the target point `tx, ty, tz`.
#[native]
#[effects(doc)]
#[allow(clippy::too_many_arguments)]
fn look_at<'gc>(ctx: Ctx<'gc>, x: f64, y: f64, z: f64, tx: f64, ty: f64, tz: f64, fov: Option<f64>) {
    let (yaw, pitch) = aim(tx - x, ty - y, tz - z);
    push(ctx, SceneCmd::Camera { x, y, z, yaw, pitch, fov: fov.unwrap_or(70.0) });
}

/// Yaw and pitch of a direction, in `scene::camera`'s convention.
pub fn aim(dx: f64, dy: f64, dz: f64) -> (f64, f64) {
    let flat = (dx * dx + dz * dz).sqrt();
    ((-dx).atan2(-dz), dy.atan2(flat))
}

/// `scene::light(id, kind, color, intensity?, x?, y?, z?, ground?)`. A
/// light named `id`: `"sun"` shines from `x, y, z` toward the origin,
/// `"hemi"` is sky `color` over `ground`, `"point"` sits at `x, y, z`,
/// `"ambient"` lights everything evenly.
#[native]
#[effects(doc)]
#[allow(clippy::too_many_arguments)]
fn light<'gc>(
    ctx: Ctx<'gc>,
    id: &str,
    kind: &str,
    color: &str,
    intensity: Option<f64>,
    x: Option<f64>,
    y: Option<f64>,
    z: Option<f64>,
    ground: Option<String>,
) {
    push(
        ctx,
        SceneCmd::Light {
            id: id.into(),
            light: kind.into(),
            color: color.into(),
            ground: ground.unwrap_or_else(|| "#444444".into()),
            intensity: intensity.unwrap_or(1.0),
            x: x.unwrap_or(10.0),
            y: y.unwrap_or(20.0),
            z: z.unwrap_or(10.0),
        },
    );
}

/// `scene::fog(color, near, far)`. Linear fog, metres from the eye.
#[native]
#[effects(doc)]
fn fog<'gc>(ctx: Ctx<'gc>, color: &str, near: f64, far: f64) {
    push(ctx, SceneCmd::Fog { color: color.into(), near, far });
}

/// `scene::sky(color)`. The clear color behind every mesh.
#[native]
#[effects(doc)]
fn sky<'gc>(ctx: Ctx<'gc>, color: &str) {
    push(ctx, SceneCmd::Sky { color: color.into() });
}

/// `scene::post(preset, amount?)`. A post pass over the whole view:
/// `"none"`, `"halftone"` (ink dots on paper) or `"comic"` (posterized
/// color, inked edges, dots). `amount` is the dot size in px.
#[native]
#[effects(doc)]
fn post<'gc>(ctx: Ctx<'gc>, preset: &str, amount: Option<f64>) {
    push(ctx, SceneCmd::Post { preset: preset.into(), amount: amount.unwrap_or(0.0) });
}

/// `scene::hud(on)`. Show (the default) or hide the 2D layer: every
/// `game::` draw is the HUD, painted over the 3D view.
#[native]
#[effects(doc)]
fn hud<'gc>(ctx: Ctx<'gc>, on: bool) {
    push(ctx, SceneCmd::Hud { on });
}

/// `scene::despawn(id)`. Remove the object, light or material `id`.
#[native]
#[effects(doc)]
fn despawn<'gc>(ctx: Ctx<'gc>, id: &str) {
    push(ctx, SceneCmd::Despawn { id: id.into() });
}

/// `scene::clear()`. Empty the view, as at the start of a session.
#[native]
#[effects(doc)]
fn clear<'gc>(ctx: Ctx<'gc>) {
    io(ctx).sent.borrow_mut().clear();
    io(ctx).cmds.borrow_mut().push(SceneCmd::Reset);
}

/// `scene::peers()`. The page's other readers this frame: `id`, `name`,
/// `hue` and the pose each last sent with `scene::pose` (`x, y, z`
/// position, `ax, ay, az` aim). Ephemeral presence, never stored.
// r[impl scene.peers]
#[native]
#[effects(net)]
fn peers<'gc>(ctx: Ctx<'gc>) -> Vec<Peer> {
    io(ctx).peers.borrow().clone()
}

/// `scene::pose(x, y, z, yaw, pitch)`. Publish the local player's pose
/// to the page's presence, so peers see it in their `scene::peers()`.
#[native]
#[effects(net)]
fn pose<'gc>(ctx: Ctx<'gc>, x: f64, y: f64, z: f64, yaw: f64, pitch: f64) {
    crate::game::emit_out(ctx, GameOut::ScenePose { pose: vec![x, y, z, yaw, pitch] });
}

/// Install `scene`. After `world::install`: `scene::peers` returns the
/// world's `Peer` type.
pub fn install<'gc>(api: &mut Api<'_, 'gc>) {
    let mut m = api.module("scene");
    m.add(mesh);
    m.add(buffer);
    m.add(material);
    m.add(xf);
    m.add(camera);
    m.add(look_at);
    m.add(light);
    m.add(fog);
    m.add(sky);
    m.add(post);
    m.add(hud);
    m.add(despawn);
    m.add(clear);
    m.add(peers);
    m.add(pose);
}

#[cfg(test)]
mod tests {
    use super::SceneCmd;
    use crate::game::{input_from_json, Game, Input};

    const SRC: &str = r##"
use game;
use scene;

scene::material("red", "#d03030", 0.6, 0.1);
scene::mesh("ball", "sphere", [0.5], "red");
scene::buffer("tri", [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0], [], [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], [0, 1, 2], "red");
let f = 0;
while !game::quitting() {
    // Re-declared every frame on purpose: only changes cross the wire.
    scene::material("red", "#d03030", 0.6, 0.1);
    scene::sky("#87b5e0");
    scene::xf("ball", 0.0, if f < 2 { 1.0 } else { 2.0 }, -4.0);
    scene::camera(0.0, 1.6, 0.0, 0.0, 0.0);
    if f == 3 { scene::despawn("ball"); }
    if f == 4 { scene::xf("ball", 0.0, 2.0, -4.0); }
    for p in scene::peers() { scene::xf(f"peer-{p.id}", p.x, p.y, p.z); }
    scene::pose(1.0, 2.0, 3.0, 0.5, 0.0);
    f += 1;
    game::yield_frame();
}
"##;

    fn kinds(cmds: &[SceneCmd]) -> Vec<String> {
        cmds.iter()
            .map(|c| serde_json::to_value(c).unwrap()["kind"].as_str().unwrap().to_string())
            .collect()
    }

    // r[verify scene.retained] r[verify scene.reset] r[verify scene.wire]
    #[test]
    fn the_first_frame_resets_and_repeats_are_dropped() {
        let mut g = Game::compile(SRC).unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        let first = g.take_scene();
        assert_eq!(kinds(&first), ["reset", "material", "mesh", "buffer", "sky", "xf", "camera"]);
        let SceneCmd::Buffer { idx, col, .. } = &first[3] else { panic!("{first:?}") };
        assert_eq!(idx, &[0, 1, 2]);
        assert_eq!(col.len(), 9);
        // Frame 2 re-declares everything identically: nothing to send.
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert!(g.take_scene().is_empty());
        // Frame 3 moves the ball: one transform.
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        let moved = g.take_scene();
        assert_eq!(moved, vec![SceneCmd::Xf { id: "ball".into(), x: 0.0, y: 2.0, z: -4.0, yaw: 0.0, pitch: 0.0, roll: 0.0, s: 1.0 }]);
        // Frame 4 despawns it; frame 5's identical transform is sent again,
        // because the despawn forgot what the host had.
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert_eq!(kinds(&g.take_scene()), ["despawn"]);
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert_eq!(kinds(&g.take_scene()), ["xf"]);
        // `scene::pose` is a one-shot effect for the host's presence.
        let outs = g.take_out();
        assert!(outs.iter().any(|o| matches!(o, crate::GameOut::ScenePose { pose } if pose == &vec![1.0, 2.0, 3.0, 0.5, 0.0])));
    }

    // r[verify scene.peers]
    #[test]
    fn peers_come_from_the_frame_input() {
        let mut g = Game::compile(SRC).unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        g.take_scene();
        let v = serde_json::json!({"dt": "0.016s", "scenePeers": [{"id": "ana", "name": "Ana", "hue": 30, "pose": [4.0, 5.0, 6.0, 0.0, 0.0]}]});
        g.scene_feed(&v);
        let (input, evs) = input_from_json(&v);
        g.feed_and_frame(input, evs).unwrap();
        let cmds = g.take_scene();
        assert!(cmds.contains(&SceneCmd::Xf { id: "peer-ana".into(), x: 4.0, y: 5.0, z: 6.0, yaw: 0.0, pitch: 0.0, roll: 0.0, s: 1.0 }), "{cmds:?}");
    }

    // r[verify game.input.pointer-lock]
    #[test]
    fn pointer_motion_and_lock_reach_game_input() {
        let src = r##"
use game;
game::pointer_lock(true);
while !game::quitting() {
    let i = game::input();
    game::text(0.0px, 0.0px, f"{i.dx} {i.dy} {i.locked}", 12.0px, "#000000");
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap();
        let (input, evs) = input_from_json(&serde_json::json!({"mouseDX": 12.5, "mouseDY": -3.0, "pointerLocked": true}));
        let prims = g.feed_and_frame(input, evs).unwrap();
        let crate::DrawPrim::Text { text, .. } = &prims[0] else { panic!() };
        assert_eq!(text, "12.5 -3.0 true");
        assert!(g.take_out().contains(&crate::GameOut::PointerLock { on: true }));
    }

    #[test]
    fn look_at_aims_down_minus_z_at_zero() {
        let (yaw, pitch) = super::aim(0.0, 0.0, -1.0);
        assert!(yaw.abs() < 1e-12 && pitch.abs() < 1e-12);
        let (yaw, _) = super::aim(-1.0, 0.0, 0.0);
        assert!((yaw - std::f64::consts::FRAC_PI_2).abs() < 1e-12, "left is +yaw: {yaw}");
    }
}
