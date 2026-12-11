//! Rigid-body transforms over a whole [`BRep`].
//!
//! `transform_brep` walks every geometric entity — vertex points, edge
//! curves, face carriers, and the face extents the STEP writer reads —
//! and applies an isometry (translation, rotation about the origin, or
//! any composition of them). Topology is untouched: ids, coedge links,
//! loop order and `FaceNormal` flags all survive.
//!
//! The one casualty is [`FaceExtent::RoundedRectCap`]: its
//! `umin/umax/vmin/vmax` are axis-aligned bounds in the prism's own
//! basis, so a rotation can't express them. A non-identity rotation
//! demotes it to [`FaceExtent::Trimmed`], which the emitters already
//! handle by walking the real trim loops; a pure translation just
//! shifts the bounds. Every other extent variant is either parametric
//! (angles measured off the carrier frame, which transforms) or holds
//! its own curves, which transform with it.

use cadcore_geom::{Circle3, CylSurf, Ellipse3, Plane3, SphereSurf, TorusSurf};
use cadcore_math::{Frame3, Mat3, Point3, Transform3, UnitVec3, Vec3};
use cadcore_topo::{BRep, EdgeGeom, FaceBoundary, FaceExtent, FaceGeom};

/// Apply `t` to every geometric entity in `brep`, in place.
pub fn transform_brep(brep: &mut BRep, t: Transform3) {
    let delta = t.translation;

    for v in brep.vertices.values_mut() {
        v.point = t.apply_point(v.point);
    }
    for e in brep.edges.values_mut() {
        match &mut e.geom {
            EdgeGeom::Line(l) => {
                l.origin = t.apply_point(l.origin);
                l.direction = rot(t, l.direction);
            }
            EdgeGeom::Circle(c) => c.frame = frame(t, c.frame),
            EdgeGeom::Ellipse(c) => c.frame = frame(t, c.frame),
            EdgeGeom::Polyline(pts) => {
                for p in pts.iter_mut() {
                    *p = t.apply_point(*p);
                }
            }
        }
    }
    for f in brep.faces.values_mut() {
        f.geom = match f.geom {
            FaceGeom::Plane(p) => FaceGeom::Plane(Plane3 { frame: frame(t, p.frame) }),
            FaceGeom::Cylinder(c) => {
                FaceGeom::Cylinder(CylSurf { frame: frame(t, c.frame), ..c })
            }
            FaceGeom::Sphere(s) => FaceGeom::Sphere(SphereSurf {
                centre: t.apply_point(s.centre),
                frame: frame(t, s.frame),
                ..s
            }),
            FaceGeom::Torus(s) => FaceGeom::Torus(TorusSurf { frame: frame(t, s.frame), ..s }),
        };
        extent(t, &mut f.extent, delta);
    }
}

fn extent(t: Transform3, e: &mut FaceExtent, delta: Vec3) {
    match e {
        FaceExtent::None | FaceExtent::Trimmed | FaceExtent::Disk { .. } => {}
        FaceExtent::Cylinder { start, end, .. } => {
            boundary(t, start);
            boundary(t, end);
        }
        FaceExtent::PartialCylinder { arc_ref_dir, .. }
        | FaceExtent::CylinderArcFace { arc_ref_dir, .. } => {
            *arc_ref_dir = rot(t, *arc_ref_dir);
        }
        FaceExtent::TorusFillet { start_circle, end_circle } => {
            circle(t, start_circle);
            circle(t, end_circle);
        }
        FaceExtent::PlanarBoundary { boundary: b } => boundary(t, b),
        FaceExtent::Polygon { points } => {
            for p in points.iter_mut() {
                *p = t.apply_point(*p);
            }
        }
        FaceExtent::PartialDisk { .. } => {
            // Angles are measured off the carrier plane's own frame,
            // which transforms — nothing embedded to shift.
        }
        FaceExtent::RoundedRectCap { axis, umin, umax, vmin, vmax, w, .. } => {
            if t.rotation == Mat3::IDENTITY {
                // split() is a pure coordinate permutation, so it
                // decomposes the delta the same way it would a point.
                let (du, dv, dw) = axis.split(Point3::from_vec(delta));
                *umin += du;
                *umax += du;
                *vmin += dv;
                *vmax += dv;
                *w += dw;
            } else {
                // A rotated cap has no axis-aligned bounds left; the
                // emitters fall back to walking the trim loops.
                *e = FaceExtent::Trimmed;
            }
        }
    }
}

fn boundary(t: Transform3, b: &mut FaceBoundary) {
    match b {
        FaceBoundary::Circle(c) => circle(t, c),
        FaceBoundary::Ellipse(c) => ellipse(t, c),
    }
}

fn circle(t: Transform3, c: &mut Circle3) {
    c.frame = frame(t, c.frame);
}

fn ellipse(t: Transform3, c: &mut Ellipse3) {
    c.frame = frame(t, c.frame);
}

fn frame(t: Transform3, f: Frame3) -> Frame3 {
    Frame3 {
        origin: t.apply_point(f.origin),
        x: rot(t, f.x),
        y: rot(t, f.y),
        z: rot(t, f.z),
    }
}

fn rot(t: Transform3, u: UnitVec3) -> UnitVec3 {
    UnitVec3::try_from_vec(t.apply_vec(u.as_vec())).unwrap_or(u)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_solid_box;
    use cadcore_math::Vec3;

    /// Every point the shape's geometry carries — vertex arena plus the
    /// `Polygon` extents an analytic box keeps its corners in.
    fn all_points(b: &BRep) -> Vec<Point3> {
        let mut out: Vec<Point3> = b.vertices.values().map(|v| v.point).collect();
        for f in b.faces.values() {
            if let FaceExtent::Polygon { points } = &f.extent {
                out.extend(points.iter().copied());
            }
        }
        out
    }

    #[test]
    fn translate_moves_every_point() {
        let mut b = BRep::new();
        build_solid_box(&mut b, 0.0, 10.0, 0.0, 10.0, 0.0, 10.0, None).unwrap();
        transform_brep(&mut b, Transform3::from_translation(Vec3::new(5.0, 7.0, 11.0)));
        let xs: Vec<f64> = all_points(&b).iter().map(|p| p.x).collect();
        assert!(!xs.is_empty() && xs.iter().all(|x| *x >= 4.999 && *x <= 15.001));
    }

    #[test]
    fn rotate_swaps_box_extents() {
        let mut b = BRep::new();
        build_solid_box(&mut b, 0.0, 10.0, 0.0, 20.0, 0.0, 5.0, None).unwrap();
        transform_brep(
            &mut b,
            Transform3::from_rotation(UnitVec3::Z, std::f64::consts::FRAC_PI_2),
        );
        let pts = all_points(&b);
        let xs: Vec<f64> = pts.iter().map(|p| p.x).collect();
        let ys: Vec<f64> = pts.iter().map(|p| p.y).collect();
        let span = |a: &[f64]| a.iter().cloned().fold(f64::MIN, f64::max)
            - a.iter().cloned().fold(f64::MAX, f64::min);
        assert!((span(&xs) - 20.0).abs() < 1e-9, "x span {}", span(&xs));
        assert!((span(&ys) - 10.0).abs() < 1e-9, "y span {}", span(&ys));
    }
}
