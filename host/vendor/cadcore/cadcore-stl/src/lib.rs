//! STL in and out of a cadcore [`BRep`].
//!
//! An STL is triangle soup — no surface types, no topology. Import
//! turns each triangle into a planar face whose corners live in
//! [`FaceExtent::Polygon`], the same convention `build_solid_box` uses;
//! the whole soup lands in one outer shell, one solid. Degenerate
//! (zero-area) facets are skipped. That means booleans and sweeps see
//! the file as thousands of flat faces, and `.mesh()` tessellates it
//! straight back to triangles.
//!
//! Export tessellates the B-Rep with [`mesh_brep`] and writes binary
//! STL through `stl_io` — no new mesh format code.
//!
//! Not upstream cadcore: a Nina vendored addition for `use cad`'s
//! `cad::read_stl` and `shape.stl()`.

use cadcore_geom::surfaces::Plane3;
use cadcore_math::{Point3, UnitVec3, Vec3};
use cadcore_mesh::{mesh_brep, ImportOptions};
use cadcore_topo::{
    BRep, CoEdgeId, Face, FaceExtent, FaceGeom, FaceId, FaceNormal, Loop, Shell, ShellId,
    Solid, SolidId,
};
use std::io::Cursor;

/// Parse `bytes` — ASCII or binary STL, `stl_io` sniffs — and append one
/// solid of planar triangle faces to `brep`. Returns the new solid's id.
/// Raises when the soup holds no usable triangle.
pub fn read_stl_to_brep(
    brep: &mut BRep,
    bytes: &[u8],
    name: Option<String>,
) -> Result<SolidId, String> {
    let mesh = stl_io::read_stl(&mut Cursor::new(bytes))
        .map_err(|e| format!("not an STL file: {e}"))?;

    let mut face_ids: Vec<FaceId> = Vec::with_capacity(mesh.faces.len());
    for tri in &mesh.faces {
        let pts: Vec<Point3> = tri
            .vertices
            .iter()
            .map(|&i| {
                let v = mesh.vertices[i].0;
                Point3::new(v[0] as f64, v[1] as f64, v[2] as f64)
            })
            .collect();
        // The file's own normal is advisory — the winding decides.
        let normal = match UnitVec3::try_from_vec((pts[1] - pts[0]).cross(pts[2] - pts[0])) {
            Some(n) => n,
            None => continue,
        };
        let loop_id = brep.add_loop(Loop {
            start: CoEdgeId::default(),
            face: FaceId::default(),
        });
        face_ids.push(brep.add_face(Face {
            geom: FaceGeom::Plane(Plane3::from_origin_normal(pts[0], normal)),
            normal: FaceNormal::Same,
            outer_loop: loop_id,
            inner_loops: vec![],
            shell: ShellId::default(),
            extent: FaceExtent::Polygon { points: pts },
        }));
    }
    if face_ids.is_empty() {
        return Err("the STL holds no usable triangle".into());
    }

    let shell_id = brep.add_shell(Shell {
        faces: face_ids.clone(),
        is_outer: true,
        solid: SolidId::default(),
    });
    for &fid in &face_ids {
        if let Some(f) = brep.faces.get_mut(fid) {
            f.shell = shell_id;
        }
    }
    let solid_id = brep.add_solid(Solid {
        shells: vec![shell_id],
        name,
    });
    if let Some(sh) = brep.shells.get_mut(shell_id) {
        sh.solid = solid_id;
    }
    Ok(solid_id)
}

/// Tessellate every solid in `brep` at `opts` and write ASCII STL text —
/// a `str` can hold it, a reader can diff it, and `read_stl_to_brep`
/// takes it straight back.
pub fn brep_to_stl(brep: &BRep, opts: &ImportOptions, name: &str) -> Result<String, String> {
    let (faces, _report) = mesh_brep(brep, opts)?;
    let mut out = format!("solid {name}\n");
    for fm in &faces {
        for ix in fm.indices.chunks_exact(3) {
            let p = |i: u32| {
                let a = i as usize * 3;
                [fm.positions[a], fm.positions[a + 1], fm.positions[a + 2]]
            };
            let (v0, v1, v2) = (p(ix[0]), p(ix[1]), p(ix[2]));
            let n = tri_normal(v0, v1, v2);
            out.push_str(&format!(
                " facet normal {} {} {}\n  outer loop\n   vertex {} {} {}\n   vertex {} {} {}\n   vertex {} {} {}\n  endloop\n endfacet\n",
                n[0], n[1], n[2], v0[0], v0[1], v0[2], v1[0], v1[1], v1[2], v2[0], v2[1], v2[2],
            ));
        }
    }
    out.push_str(&format!("endsolid {name}\n"));
    Ok(out)
}

fn tri_normal(v0: [f32; 3], v1: [f32; 3], v2: [f32; 3]) -> [f32; 3] {
    let u = Vec3::new(
        (v1[0] - v0[0]) as f64,
        (v1[1] - v0[1]) as f64,
        (v1[2] - v0[2]) as f64,
    );
    let w = Vec3::new(
        (v2[0] - v0[0]) as f64,
        (v2[1] - v0[1]) as f64,
        (v2[2] - v0[2]) as f64,
    );
    match u.cross(w).try_normalize() {
        Some(n) => [n.x as f32, n.y as f32, n.z as f32],
        None => [0.0, 0.0, 0.0],
    }
}
