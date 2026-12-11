//! `use cad` — the cadcore B-Rep kernel through its Mimas library:
//! `Len`-dimmed constructors, immutable ops on `Cad` handles, the
//! `{v,f,c}` mesh dict a `model-gen`/`cad` card renders, and the STEP
//! AP214 export.
// r[verify cad.lib]
// r[verify cad.step]
// r[verify cad.stl]
// r[verify lina.unit.length]

use literate_eval::run_source;

fn check_all(page: &str) {
    let report = run_source(page);
    assert!(report.compile_error.is_none(), "{:?}", report.compile_error);
    assert!(!report.results.is_empty(), "no checks ran");
    for r in &report.results {
        assert!(r.ok, "{}", r.message);
    }
}

/// A box's mesh dict: `v`/`f` populated, volume exact in m³, stats
/// census of the exact B-Rep.
#[test]
fn box_mesh_volume_stats() {
    let page = r##"use cad;

let s = cad::box(40mm, 30mm, 6mm)!
let m = s.mesh()!
let v = m.get("v").as_array() ?? []
let f = m.get("f").as_array() ?? []
check v.len() >= 8
check f.len() >= 12
check (s.volume()! - 0.0000072).abs() < 0.0000001
check s.stats()!.get("faces").int_or(0) == 6
check s.stats()!.get("solids").int_or(0) == 1
check s.solids()! == 1
"##;
    check_all(page);
}

/// Unit literals normalize: `40mm` and `0.04m` build the same solid,
/// and a bare number is a compile error.
#[test]
fn lengths_are_dim_checked() {
    let page = r##"use cad;

let a = cad::box(40mm, 30mm, 6mm)!
let b = cad::box(0.04m, 3cm, 0.006m)!
check (a.volume()! - b.volume()!).abs() < 0.0000001
"##;
    check_all(page);

    let report = run_source("use cad;\nlet s = cad::box(40, 30, 6)\n");
    assert!(
        report.compile_error.is_some(),
        "bare floats must not type-check as lengths"
    );
}

/// `cbox` centers on the origin, `rbox` fillets, `plate` extrudes a
/// rounded rectangle — all `Len`-dimmed, all real solids.
#[test]
fn rounded_and_plate_constructors() {
    let page = r##"use cad;

let c = cad::cbox(10mm, 10mm, 10mm)!
check (c.volume()! - 0.000001).abs() < 0.0000001
let r = cad::rbox(40mm, 30mm, 6mm, 2mm)!
check r.volume()! > 0.000005 && r.volume()! < 0.0000072
let p = cad::plate(60mm, 40mm, 4mm, 3mm, "z")!
check p.volume()! > 0.000008 && p.volume()! < 0.0000096
check p.stats()!.get("solids").int_or(0) == 1
"##;
    check_all(page);
}

/// A polyline sweep, a `merge` assembly, `fuse` into one body, `cut`
/// slicing the top off, and `paint` carrying color into the mesh dict.
#[test]
fn tube_merge_fuse_cut_paint() {
    let page = r##"use cad;

let base = cad::box(40mm, 30mm, 6mm)!
let rail = cad::tube([[0mm,0mm,0mm],[40mm,0mm,0mm],[40mm,20mm,6mm]], 1mm)!
let both = cad::merge([base, rail])!
check both.solids()! == 2
let part = both.fuse()!
check part.solids()! >= 1
check part.volume()! > base.volume()!

// `cut` trims cylinder faces — exercise it on the tube, not the box.
let t = cad::tube([[0mm,0mm,0mm],[0mm,0mm,20mm]], 1mm)!
let half = t.cut("z", 10mm)!
check half.volume()! < t.volume()! * 0.7
check half.volume()! > t.volume()! * 0.3

let red = base.paint("#ff0000")!
check red.mesh()!.get("c").str_or("") == "#ff0000"
check base.mesh("#00ff00")!.get("c").str_or("") == "#00ff00"
"##;
    check_all(page);
}

/// STEP export is AP214 text a reader accepts; the round trip preserves
/// volume and face count. `obj()` is OBJ text and `section` returns the
/// closed outline loop.
#[test]
fn step_roundtrip_obj_section() {
    let page = r##"use cad;

let s = cad::box(40mm, 30mm, 6mm)!
let st = s.step()!
check st.contains("ISO-10303-21")
check st.contains("MANIFOLD_SOLID_BREP")

let back = cad::read_step(st)!
check (back.volume()! - s.volume()!).abs() < 0.0000002
check back.stats()!.get("faces").int_or(0) == 6

check s.obj()!.contains("v ")

let sec = s.section("z", 3mm)!
let loops = sec.get("loops").as_array() ?? []
check loops.len() == 1
check (sec.get("closed").as_array() ?? [])[0].bool_or(false)
"##;
    check_all(page);
}

/// `read_stl` turns STL — ASCII text or `base64:`-wrapped binary — into
/// a `Cad`: the tetra's four facets are its four faces, its volume is
/// exact, and `.stl()` writes text `read_stl` takes straight back.
#[test]
fn stl_import_export_roundtrip() {
    let page = r##"use cad;

let tet = """solid tet
 facet normal 0 0 -1
  outer loop
   vertex 0 0 0
   vertex 0 10 0
   vertex 10 0 0
  endloop
 endfacet
 facet normal -1 0 0
  outer loop
   vertex 0 0 0
   vertex 0 0 10
   vertex 0 10 0
  endloop
 endfacet
 facet normal 0 -1 0
  outer loop
   vertex 0 0 0
   vertex 10 0 0
   vertex 0 0 10
  endloop
 endfacet
 facet normal 1 1 1
  outer loop
   vertex 10 0 0
   vertex 0 10 0
   vertex 0 0 10
  endloop
 endfacet
endsolid tet"""

let s = cad::read_stl(tet)!
check s.solids()! == 1
check s.stats()!.get("faces").int_or(0) == 4
check (s.volume()! - 0.0000001667).abs() < 0.000000002

// the same tetra as a binary file, over the base64 channel
let bin = cad::read_stl("base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAEAAAAAAAAAAAAAAAAAIC/AAAAAAAAAAAAAAAAAAAAAAAAIEEAAAAAAAAgQQAAAAAAAAAAAAAAAIC/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAIEEAAAAAAAAgQQAAAAAAAAAAAAAAAIC/AAAAAAAAAAAAAAAAAAAAAAAAIEEAAAAAAAAAAAAAAAAAAAAAAAAgQQAAAACAPwAAgD8AAIA/AAAgQQAAAAAAAAAAAAAAAAAAIEEAAAAAAAAAAAAAAAAAACBBAAA=")!
check bin.stats()!.get("faces").int_or(0) == 4
check (bin.volume()! - s.volume()!).abs() < 0.000000002

// .stl() text round-trips through read_stl; a mesh comes out too
let back = cad::read_stl(s.stl()!)!
check (back.volume()! - s.volume()!).abs() < 0.000000002
check s.stl()!.contains("facet normal")
check (s.mesh()!.get("v").as_array() ?? []).len() >= 4

// garbage text raises instead of panicking
let junk = cad::read_stl("not an stl") absolve |e| { cad::box(1mm, 1mm, 1mm)! }
check junk.solids()! == 1
"##;
    check_all(page);
}

/// `move` re-stations a part, `rot` spins it about an origin axis —
/// volume is rigid-invariant, mesh bounds show the new pose, and paint
/// follows the handle across ops.
#[test]
fn move_rot_places_parts() {
    let page = r##"use cad;

let b = cad::box(40mm, 30mm, 6mm)!
let b2 = b.move(100mm, 0mm, 0mm)!
check (b2.volume()! - b.volume()!).abs() < 0.0000001

// moved mesh bounds: x now starts at 0.1 m
let v = b2.mesh()!.get("v").as_array() ?? []
let xs = [((p.as_array() ?? [])[0]).as_float() ?? 0.0 for p in v]
check ((xs.min() ?? 0.0) - 0.1).abs() < 0.0001

// a quarter-turn about z: the 40 mm extent now lies along y
let r = b.rot("z", 0.25turn)!
check (r.volume()! - 0.0000072).abs() < 0.0000001
let rv = r.mesh()!.get("v").as_array() ?? []
let rx = [((p.as_array() ?? [])[0]).as_float() ?? 0.0 for p in rv]
let xspan = (rx.max() ?? 0.0) - (rx.min() ?? 0.0)
check (xspan - 0.03).abs() < 0.001

// paint survives the chain; deg literals read as Rad too
let p = b.paint("#ff0000")!.rot("y", 90deg)!.move(5mm, 0mm, 0mm)!
check p.mesh()!.get("c").str_or("") == "#ff0000"
check p.volume()! > 0.0
"##;
    check_all(page);
}

/// Bad input raises, not panics: negative dims, a short path, a bad
/// axis, and a shape with no faces all surface as `Raised`.
#[test]
fn raises_not_panics() {
    let page = r##"use cad;

let bad = cad::box(-1mm, 30mm, 6mm) absolve |e| { cad::box(1mm, 1mm, 1mm)! }
check bad.solids()! == 1
let short = cad::tube([[0mm,0mm,0mm]], 1mm) absolve |e| { cad::box(1mm, 1mm, 1mm)! }
check short.solids()! == 1
let s = cad::box(10mm, 10mm, 10mm)!
let nope = s.cut("w", 5mm) absolve |e| { s }
check nope.volume()! > 0.0
let ghost = cad::merge([])!
check ghost.solids()! == 0
check ghost.stats()!.get("faces").int_or(-1) == 0
"##;
    check_all(page);
}
