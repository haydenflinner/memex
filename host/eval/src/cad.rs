//! `use cad` — the cadcore B-Rep kernel as a Mimas library.
//!
//! ```lina
//! use cad;
//!
//! let base = cad::rbox(40mm, 30mm, 6mm, 2mm);
//! let handle = cad::tube([[0mm,0mm,0mm],[40mm,0mm,0mm],[40mm,20mm,8mm]], 2mm);
//! let part = cad::merge([base, handle]).fuse();
//! // a `cad` or `model` card renders `part.mesh()`; `part.step()` is the
//! // AP214 export.
//! ```
//!
//! Shapes are exact B-Reps held in a per-VM registry ([`CadIo`]); a `Cad`
//! value is just a handle. Every op is immutable-style — it writes a fresh
//! entry and returns a new handle, so a `let` keeps its meaning across a
//! card's re-eval. Lengths are `Len`-dimmed: `40mm`, `1.5inch`, `0.02m` all
//! carry meters at the boundary while the kernel itself works in
//! millimetres — the `MM` factor converts both ways (mesh verts and
//! section loops come back in meters).
//!
//! r[impl cad.lib]

use std::cell::RefCell;
use std::collections::HashMap;

use cadcore::mesh::{
    mesh_brep, mesh_volume, read_step_to_brep, section_outline, FaceMesh, ImportOptions,
    SectionOptions,
};
use cadcore::ops::{
    build_solid_box, build_solid_rounded_box_full, build_solid_rounded_plate, half_space_cut_brep,
    sweep_circle_along_polyline, sweep_circle_along_rounded_polyline, transform_brep,
    union_solids, ClipPlane, SweepOptions,
};
use cadcore::step::brep_to_step_assembly;
use cadcore::topo::{BRep, PrismAxis};
use cadcore_stl::{brep_to_stl, read_stl_to_brep};
use cadcore::math::Transform3;
use cadcore::{Point3, UnitVec3, Vec3};

use lina::library::JsonValue;
use lina::vm::{api::Api, conversion::Raisable, Ctx, Len, Rad};
use lina::{native, LinaStruct};

/// Kernel units: cadcore's lengths are millimetres; `Len` carries meters.
const MM: f64 = 1000.0;

/// Default mesh chord tolerance, in kernel units (mm).
const CHORD_TOL: f64 = 0.02;

/// One registry entry: an exact solid (or assembly) plus its paint.
struct CadShape {
    brep: BRep,
    /// `model-gen`'s `c` when the Mimas code didn't pass one to `mesh`.
    color: Option<String>,
}

/// Per-VM shape table. A `Cad`'s `id` indexes `shapes`; the table dies
/// with the VM (a repl replay rebuilds it from the transcript's own
/// calls), so an id can never dangle into another session's arena.
#[derive(Default)]
struct CadIo {
    shapes: RefCell<Vec<CadShape>>,
}

fn io<'gc>(ctx: Ctx<'gc>) -> &'gc CadIo {
    ctx.fixture::<CadIo>()
}

fn reg(ctx: Ctx, brep: BRep) -> Cad {
    let mut t = io(ctx).shapes.borrow_mut();
    t.push(CadShape { brep, color: None });
    Cad {
        id: t.len() as i64 - 1,
    }
}

/// The brep behind `s`, or the raise a dead id earns.
fn brep_of<'a>(ctx: Ctx<'a>, s: &Cad) -> Result<std::cell::Ref<'a, BRep>, String> {
    let t = io(ctx).shapes.borrow();
    let i = usize::try_from(s.id).map_err(|_| format!("bad cad handle {}", s.id))?;
    if i >= t.len() {
        return Err(format!("no cad shape #{i} in this session"));
    }
    Ok(std::cell::Ref::map(t, |t| &t[i].brep))
}

/// Deep-copy `src` into a fresh `BRep` (`append_solid` rewires every id)
/// — the clone an op edits so the operand's handle keeps what it meant.
fn clone_brep(src: &BRep) -> BRep {
    let mut out = BRep::new();
    for id in src.solids.keys() {
        out.append_solid(src, id);
    }
    out
}

fn color_of(ctx: Ctx, s: &Cad) -> Option<String> {
    io(ctx)
        .shapes
        .borrow()
        .get(usize::try_from(s.id).ok()?)
        .and_then(|r| r.color.clone())
}

/// A handle to an exact B-Rep in the session's `cad` table. Opaque —
/// passed back to constructors, methods and emitters. `Cad(0)` written
/// in source names nothing stable; the `id` field exists only so the
/// table can be addressed.
#[derive(Debug, Clone, Copy, PartialEq, LinaStruct)]
pub struct Cad {
    pub id: i64,
}

fn axis_of(axis: &str) -> Result<(usize, UnitVec3), String> {
    match axis {
        "x" | "X" => Ok((0, UnitVec3::X)),
        "y" | "Y" => Ok((1, UnitVec3::Y)),
        "z" | "Z" => Ok((2, UnitVec3::Z)),
        other => Err(format!("bad axis {other:?} — \"x\", \"y\" or \"z\"")),
    }
}

fn raise<T>(msg: impl Into<String>) -> Raisable<T> {
    Raisable::Raised(msg.into())
}

// ── constructors ────────────────────────────────────────────────────

/// `cad::box(w, h, d)`. A solid box, low corner at the origin: `w` along
/// x, `h` along y, `d` up z (z-up, the kernel's own frame).
#[native]
#[effects()]
#[must_use]
fn solid_box<'gc>(ctx: Ctx<'gc>, w: Len, h: Len, d: Len) -> Raisable<Cad> {
    if w.0 <= 0.0 || h.0 <= 0.0 || d.0 <= 0.0 {
        return raise("cad::box: w, h and d must be > 0");
    }
    let mut brep = BRep::new();
    build_solid_box(&mut brep, 0.0, w.0 * MM, 0.0, h.0 * MM, 0.0, d.0 * MM, None)
        .map(|_| reg(ctx, brep))
        .into()
}

/// `cad::cbox(w, h, d)`. The same box centered on the origin.
#[native]
#[effects()]
#[must_use]
fn cbox<'gc>(ctx: Ctx<'gc>, w: Len, h: Len, d: Len) -> Raisable<Cad> {
    if w.0 <= 0.0 || h.0 <= 0.0 || d.0 <= 0.0 {
        return raise("cad::cbox: w, h and d must be > 0");
    }
    let (hx, hy, hz) = (w.0 * MM / 2.0, h.0 * MM / 2.0, d.0 * MM / 2.0);
    let mut brep = BRep::new();
    build_solid_box(&mut brep, -hx, hx, -hy, hy, -hz, hz, None)
        .map(|_| reg(ctx, brep))
        .into()
}

/// `cad::rbox(w, h, d, r)`. A box, low corner at the origin, with every
/// edge and corner filleted by radius `r` — an all-analytic rounded
/// solid (the shrunken box plus a ball).
#[native]
#[effects()]
#[must_use]
fn rbox<'gc>(ctx: Ctx<'gc>, w: Len, h: Len, d: Len, r: Len) -> Raisable<Cad> {
    if w.0 <= 0.0 || h.0 <= 0.0 || d.0 <= 0.0 {
        return raise("cad::rbox: w, h and d must be > 0");
    }
    let mut brep = BRep::new();
    build_solid_rounded_box_full(
        &mut brep,
        0.0,
        w.0 * MM,
        0.0,
        h.0 * MM,
        0.0,
        d.0 * MM,
        r.0 * MM,
        None,
    )
    .map(|_| reg(ctx, brep))
    .into()
}

/// `cad::plate(w, h, t, r, axis?)`. A rounded-rectangle plate `w`×`h`,
/// `t` thick along `axis` (`"z"` default — the printer-bed plate), its
/// vertical edges filleted by `r`. Low corner at the origin.
#[native]
#[effects()]
#[must_use]
fn plate<'gc>(
    ctx: Ctx<'gc>,
    w: Len,
    h: Len,
    t: Len,
    r: Len,
    axis: Option<&str>,
) -> Raisable<Cad> {
    let axis = match axis.unwrap_or("z") {
        "x" | "X" => PrismAxis::X,
        "y" | "Y" => PrismAxis::Y,
        "z" | "Z" => PrismAxis::Z,
        other => return raise(format!("cad::plate: bad axis {other:?}")),
    };
    let mut brep = BRep::new();
    build_solid_rounded_plate(
        &mut brep,
        axis,
        0.0,
        w.0 * MM,
        0.0,
        h.0 * MM,
        0.0,
        t.0 * MM,
        r.0 * MM,
        None,
    )
    .map(|_| reg(ctx, brep))
    .into()
}

/// `cad::tube(path, r, corner?)`. The O(N) filament sweep: a tube of
/// radius `r` along the `[[x,y,z]…]` waypoints — `Len`s like every
/// other dimension, so `[[0mm,0mm,14mm], …]` reads as it is. `corner`
/// rounds sharp joints to that center-line radius; a path whose last
/// point repeats its first sweeps closed, which is how a ring is written.
#[native]
#[effects()]
#[must_use]
fn tube<'gc>(
    ctx: Ctx<'gc>,
    path: Vec<Vec<Len>>,
    r: Len,
    corner: Option<Len>,
) -> Raisable<Cad> {
    if r.0 <= 0.0 {
        return raise("cad::tube: r must be > 0");
    }
    if path.len() < 2 {
        return raise("cad::tube: path needs at least two points");
    }
    let mut pts = Vec::with_capacity(path.len());
    for (i, p) in path.iter().enumerate() {
        if p.len() < 3 {
            return raise(format!("cad::tube: point {i} wants [x,y,z]"));
        }
        pts.push(Point3::new(p[0].0 * MM, p[1].0 * MM, p[2].0 * MM));
    }
    let mut brep = BRep::new();
    let res = match corner {
        Some(c) => sweep_circle_along_rounded_polyline(
            &mut brep,
            &pts,
            r.0 * MM,
            c.0 * MM,
            &SweepOptions::default(),
        ),
        None => sweep_circle_along_polyline(
            &mut brep,
            &pts,
            r.0 * MM,
            &SweepOptions {
                fillet_corners: true,
                ..Default::default()
            },
        ),
    };
    res.map(|_| reg(ctx, brep)).into()
}

/// `cad::merge(parts)`. One shape holding every solid of `parts`,
/// untouched — the way an assembly is staged before `.fuse()` or a
/// multi-body `.step()` export.
#[native]
#[effects()]
#[must_use]
fn merge<'gc>(ctx: Ctx<'gc>, parts: Vec<Cad>) -> Raisable<Cad> {
    let mut out = BRep::new();
    for p in &parts {
        let src = match brep_of(ctx, p) {
            Ok(b) => b,
            Err(e) => return raise(e),
        };
        for id in src.solids.keys() {
            out.append_solid(&src, id);
        }
    }
    Raisable::Ok(reg(ctx, out))
}

/// `cad::read_step(text)`. Parse a STEP AP203/214 file back into a
/// shape — the import path for models that started life in another CAD.
#[native]
#[effects()]
#[must_use]
fn read_step<'gc>(ctx: Ctx<'gc>, text: &str) -> Raisable<Cad> {
    read_step_to_brep(text).map(|brep| reg(ctx, brep)).into()
}

/// `cad::read_stl(text)`. An STL file as a `Cad` shape. `text` is the
/// ASCII STL itself, or `base64:`-prefixed bytes for a binary file —
/// the channel a `model`/`file` card's blob reaches page code through.
/// Every facet becomes a planar face in one shell, so a fine import is
/// a lot of exact faces: `.mesh()`, `.fuse()`, `.step()` all work, at
/// a cost that scales with the triangle count.
#[native]
#[effects()]
#[must_use]
fn read_stl<'gc>(ctx: Ctx<'gc>, text: &str) -> Raisable<Cad> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let bytes: Vec<u8> = match text.strip_prefix("base64:") {
        Some(b64) => match STANDARD.decode(b64) {
            Ok(b) => b,
            Err(e) => return raise(format!("not base64: {e}")),
        },
        None => text.as_bytes().to_vec(),
    };
    let mut brep = BRep::new();
    match read_stl_to_brep(&mut brep, &bytes, None) {
        Ok(_) => Raisable::Ok(reg(ctx, brep)),
        Err(e) => raise(e),
    }
}

// ── ops (immutable-style: each returns a fresh handle) ───────────────

/// `s.fuse()`. Boolean union of the swept solids `s` holds into one
/// watertight body — crossed tubes and a tube through a plate's wall
/// knit together; analytic solids (boxes, plates) pass through
/// unchanged, which is what `.solids()` will still count.
#[native]
#[effects()]
#[must_use]
fn fuse<'gc>(ctx: Ctx<'gc>, s: Cad) -> Raisable<Cad> {
    let mut out = match brep_of(ctx, &s) {
        Ok(b) => clone_brep(&b),
        Err(e) => return raise(e),
    };
    union_solids(&mut out);
    Raisable::Ok(reg(ctx, out))
}

/// `s.cut(axis, at)`. Half-space cut: keeps the material *below* the
/// `axis = at` plane (`"x"|"y"|"z"`). The kernel trims cylinder faces —
/// this is how a swept tube is clipped; purely planar solids (a lone
/// box) pass through unchanged.
#[native]
#[effects()]
#[must_use]
fn cut<'gc>(ctx: Ctx<'gc>, s: Cad, axis: &str, at: Len) -> Raisable<Cad> {
    let (i, u) = match axis_of(axis) {
        Ok(a) => a,
        Err(e) => return raise(e),
    };
    let mut out = match brep_of(ctx, &s) {
        Ok(b) => clone_brep(&b),
        Err(e) => return raise(e),
    };
    let at = at.0 * MM;
    let origin = match i {
        0 => Point3::new(at, 0.0, 0.0),
        1 => Point3::new(0.0, at, 0.0),
        _ => Point3::new(0.0, 0.0, at),
    };
    half_space_cut_brep(&mut out, &ClipPlane { origin, normal: -u });
    Raisable::Ok(reg(ctx, out))
}

/// `s.move(x, y, z)`. The same solid set down at a new station —
/// constructors all build at the origin, so `move` is how a part
/// takes its place in an assembly:
/// `cad::cbox(20mm, 12mm, 6mm)!.move(0mm, 0mm, 18mm)`.
#[native]
#[effects()]
#[must_use]
fn mv<'gc>(ctx: Ctx<'gc>, s: Cad, x: Len, y: Len, z: Len) -> Raisable<Cad> {
    let mut out = match brep_of(ctx, &s) {
        Ok(b) => clone_brep(&b),
        Err(e) => return raise(e),
    };
    let d = Vec3::new(x.0 * MM, y.0 * MM, z.0 * MM);
    transform_brep(&mut out, Transform3::from_translation(d));
    keep_paint(ctx, &s, reg(ctx, out))
}

/// `s.rot(axis, angle)`. Rotate about the `"x"|"y"|"z"` axis through the
/// origin by `angle` (`45deg`, `0.25turn`, `1.2rad` all read as `Rad`).
/// Origin-anchored like OpenSCAD's `rotate`: pivot elsewhere by moving
/// first, rotating, moving back.
#[native]
#[effects()]
#[must_use]
fn rot_about<'gc>(ctx: Ctx<'gc>, s: Cad, axis: &str, angle: Rad) -> Raisable<Cad> {
    let (_, u) = match axis_of(axis) {
        Ok(a) => a,
        Err(e) => return raise(e),
    };
    let mut out = match brep_of(ctx, &s) {
        Ok(b) => clone_brep(&b),
        Err(e) => return raise(e),
    };
    transform_brep(&mut out, Transform3::from_rotation(u, angle.0));
    keep_paint(ctx, &s, reg(ctx, out))
}

/// `paint`'s colour survives `move`/`rot` — the op clones the B-Rep, so
/// the paint is copied onto the fresh handle by hand.
fn keep_paint(ctx: Ctx, src: &Cad, dst: Cad) -> Raisable<Cad> {
    if let Some(c) = color_of(ctx, src) {
        io(ctx).shapes.borrow_mut()[dst.id as usize].color = Some(c);
    }
    Raisable::Ok(dst)
}

/// `s.paint("#hex")`. The same solid wearing `c`, which a `model-gen`
/// or `cad` card renders when `.mesh()` gets no color of its own.
#[native]
#[effects()]
#[must_use]
fn paint<'gc>(ctx: Ctx<'gc>, s: Cad, c: &str) -> Raisable<Cad> {
    let out = match brep_of(ctx, &s) {
        Ok(b) => clone_brep(&b),
        Err(e) => return raise(e),
    };
    let cad = reg(ctx, out);
    io(ctx).shapes.borrow_mut()[cad.id as usize].color = Some(c.to_string());
    Raisable::Ok(cad)
}

// ── emit ────────────────────────────────────────────────────────────

fn mesh_faces(ctx: Ctx, s: &Cad, tol: f64) -> Result<Vec<FaceMesh>, String> {
    let src = brep_of(ctx, s)?;
    let (faces, _report) = mesh_brep(
        &src,
        &ImportOptions {
            chord_tol: tol,
            ..Default::default()
        },
    )?;
    Ok(faces)
}

/// `s.mesh(c?)`. The shape as a `parse::Value` mesh dict — `{v, f, c}`
/// vertices (meters), 0-based faces, color — which a `model-gen` or
/// `cad` card renders. An explicit `c` wins over `.paint`.
#[native]
#[effects()]
#[must_use]
fn mesh<'gc>(ctx: Ctx<'gc>, s: Cad, c: Option<&str>) -> Raisable<JsonValue> {
    let faces = match mesh_faces(ctx, &s, CHORD_TOL) {
        Ok(f) => f,
        Err(e) => return raise(e),
    };
    let mut v = Vec::new();
    let mut f = Vec::new();
    for fm in &faces {
        let base = v.len() as f64;
        for p in fm.positions.chunks_exact(3) {
            v.push(JsonValue::Array(
                p.iter()
                    .map(|x| JsonValue::Number(*x as f64 / MM))
                    .collect(),
            ));
        }
        for t in fm.indices.chunks_exact(3) {
            f.push(JsonValue::Array(
                t.iter()
                    .map(|i| JsonValue::Number(*i as f64 + base))
                    .collect(),
            ));
        }
    }
    let mut out: HashMap<String, JsonValue> = HashMap::new();
    out.insert("v".to_string(), JsonValue::Array(v));
    out.insert("f".to_string(), JsonValue::Array(f));
    if let Some(c) = c.map(String::from).or_else(|| color_of(ctx, &s)) {
        out.insert("c".to_string(), JsonValue::String(c));
    }
    Raisable::Ok(JsonValue::Object(out))
}

/// `s.obj()`. The tessellation as Wavefront OBJ text — portable into
/// any mesh tool, and the `String` form a `model` card accepts.
#[native]
#[effects()]
#[must_use]
fn obj<'gc>(ctx: Ctx<'gc>, s: Cad) -> Raisable<String> {
    let faces = match mesh_faces(ctx, &s, CHORD_TOL) {
        Ok(f) => f,
        Err(e) => return raise(e),
    };
    let mut out = String::from("o cad\n");
    let mut base = 1usize;
    for fm in &faces {
        for p in fm.positions.chunks_exact(3) {
            out.push_str(&format!(
                "v {} {} {}\n",
                p[0] as f64 / MM,
                p[1] as f64 / MM,
                p[2] as f64 / MM
            ));
        }
        for t in fm.indices.chunks_exact(3) {
            out.push_str(&format!(
                "f {} {} {}\n",
                t[0] + base as u32,
                t[1] + base as u32,
                t[2] + base as u32
            ));
        }
        base += fm.positions.len() / 3;
    }
    Raisable::Ok(out)
}

// r[impl cad.step]
/// `s.step()`. The exact B-Rep as STEP AP214 text — one product
/// assembly holding every solid, what a slicer or FEM importer reads.
#[native]
#[effects()]
#[must_use]
fn step<'gc>(ctx: Ctx<'gc>, s: Cad) -> Raisable<String> {
    match brep_of(ctx, &s) {
        Ok(b) => brep_to_step_assembly(&b).into(),
        Err(e) => raise(e),
    }
}

// r[impl cad.stl]
/// `s.stl()`. The shape as ASCII STL text — the tessellation, not the
/// exact B-Rep (STL knows no surfaces). `cad::read_stl` reads it back.
#[native]
#[effects()]
#[must_use]
fn stl<'gc>(ctx: Ctx<'gc>, s: Cad) -> Raisable<String> {
    match brep_of(ctx, &s) {
        Ok(b) => brep_to_stl(
            &b,
            &ImportOptions {
                chord_tol: CHORD_TOL,
                ..Default::default()
            },
            "shape",
        )
        .into(),
        Err(e) => raise(e),
    }
}

/// `s.volume()`. Enclosed volume in m³ (the tessellation's divergence
/// integral — mm³ internally, scaled back).
#[native]
#[effects()]
fn volume<'gc>(ctx: Ctx<'gc>, s: Cad) -> Raisable<f64> {
    match mesh_faces(ctx, &s, CHORD_TOL) {
        Ok(f) => Raisable::Ok(mesh_volume(&f) / (MM * MM * MM)),
        Err(e) => raise(e),
    }
}

/// `s.stats()`. `{solids, shells, faces, loops, edges, coedges,
/// vertices}` — the entity census of the exact model, for
/// sanity-printing a build.
#[native]
#[effects()]
#[must_use]
fn stats<'gc>(ctx: Ctx<'gc>, s: Cad) -> Raisable<JsonValue> {
    let src = match brep_of(ctx, &s) {
        Ok(b) => b,
        Err(e) => return raise(e),
    };
    let st = src.stats();
    let mut out: HashMap<String, JsonValue> = HashMap::new();
    for (k, n) in [
        ("solids", st.solids),
        ("shells", st.shells),
        ("faces", st.faces),
        ("loops", st.loops),
        ("edges", st.edges),
        ("coedges", st.coedges),
        ("vertices", st.vertices),
    ] {
        out.insert(k.to_string(), JsonValue::Number(n as f64));
    }
    Raisable::Ok(JsonValue::Object(out))
}

/// `s.section(axis, at)`. The outline the `axis = at` plane cuts out of
/// the shape: `{loops: [[ [u,v]… ]…], closed: [bool…]}` in the plane's
/// own two coordinates (meters) — a cross-section drawing in the making.
#[native]
#[effects()]
#[must_use]
fn section<'gc>(ctx: Ctx<'gc>, s: Cad, axis: &str, at: Len) -> Raisable<JsonValue> {
    let (i, _) = match axis_of(axis) {
        Ok(a) => a,
        Err(e) => return raise(e),
    };
    let faces = match mesh_faces(ctx, &s, CHORD_TOL) {
        Ok(f) => f,
        Err(e) => return raise(e),
    };
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    for fm in &faces {
        let base = positions.len() as u32 / 3;
        positions.extend_from_slice(&fm.positions);
        indices.extend(fm.indices.iter().map(|x| x + base));
    }
    let out = section_outline(&positions, &indices, i, at.0 * MM, &SectionOptions::default());
    let loops = out
        .loops
        .iter()
        .map(|lp| {
            JsonValue::Array(
                lp.iter()
                    .map(|p| {
                        JsonValue::Array(p.iter().map(|x| JsonValue::Number(*x / MM)).collect())
                    })
                    .collect(),
            )
        })
        .collect();
    let mut o: HashMap<String, JsonValue> = HashMap::new();
    o.insert("loops".to_string(), JsonValue::Array(loops));
    o.insert(
        "closed".to_string(),
        JsonValue::Array(out.closed.iter().map(|b| JsonValue::Bool(*b)).collect()),
    );
    Raisable::Ok(JsonValue::Object(o))
}

/// `s.solids()`. How many bodies the shape holds — 1 for most parts,
/// more for an assembly `merge` made and `fuse` didn't (or couldn't)
/// join.
#[native]
#[effects()]
fn solids<'gc>(ctx: Ctx<'gc>, s: Cad) -> Raisable<i64> {
    match brep_of(ctx, &s) {
        Ok(b) => Raisable::Ok(b.solids.len() as i64),
        Err(e) => raise(e),
    }
}

/// `Vm::compile` install-closure contribution: the `cad` module plus the
/// `Cad` handle adt. Composed with `lina::library::std` everywhere
/// `game::install` is.
pub fn install<'gc>(api: &mut Api<'_, 'gc>) {
    api.add_adt::<Cad>();
    api.add_method(fuse);
    api.add_method(cut);
    api.add_method_named("move", mv);
    api.add_method_named("rot", rot_about);
    api.add_method(paint);
    api.add_method(mesh);
    api.add_method(obj);
    api.add_method(step);
    api.add_method(volume);
    api.add_method(stats);
    api.add_method(section);
    api.add_method(solids);
    api.add_method(stl);
    let mut m = api.module("cad");
    m.add_named("box", solid_box);
    m.add(cbox);
    m.add(rbox);
    m.add(plate);
    m.add(tube);
    m.add(merge);
    m.add(read_step);
    m.add(read_stl);
}
