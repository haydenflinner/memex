//! S9 interpolating spline for Darkly and Nina.
//!
//! The curve and solver are a Rust port of Aurimas Gasiulis's S9 spline
//! (MIT license): <https://github.com/aurimasg/splines>, described at
//! <https://gasiulis.name/new-spline/>. S9 is a G2-continuous interpolating
//! spline built from Cesàro-equation curves: smooth curvature variation,
//! at most one inflection per segment, and smooth response to knot edits.
//!
//! Coordinates follow the source convention: Y grows downward (the curve is
//! solved on a unit chord then mirrored into place), which suits screen
//! space directly.
//!
//! Knots in, cubic Béziers out:
//!
//! ```
//! use spline::{Pt, Spline};
//!
//! let spline = Spline::solve(
//!     &[Pt::new(0.0, 0.0), Pt::new(50.0, 40.0), Pt::new(100.0, 0.0)],
//!     false,
//! )
//! .unwrap();
//! assert!(spline.len() > 100.0);
//! ```

mod curve;
mod gauss;
mod pt;
mod solve;
mod tridiag;

pub use curve::Curve;
pub use pt::Pt;
pub use solve::EndControls;

/// One cubic Bézier: start point `p0`, controls `p1`/`p2`, end point `p3`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cubic {
    pub p0: Pt,
    pub p1: Pt,
    pub p2: Pt,
    pub p3: Pt,
}

impl Cubic {
    /// Point at curve parameter `t` in [0, 1].
    pub fn at(&self, t: f64) -> Pt {
        let s = 1.0 - t;

        s * s * s * self.p0
            + 3.0 * s * s * t * self.p1
            + 3.0 * s * t * t * self.p2
            + t * t * t * self.p3
    }

    /// Unit tangent at curve parameter `t` (unnormalized when the curve is
    /// degenerate).
    pub fn tangent(&self, t: f64) -> Pt {
        let s = 1.0 - t;
        let d = 3.0 * s * s * (self.p1 - self.p0)
            + 6.0 * s * t * (self.p2 - self.p1)
            + 3.0 * t * t * (self.p3 - self.p2);
        let len = d.length();

        if len > f64::EPSILON {
            d * (1.0 / len)
        } else {
            Pt::new(1.0, 0.0)
        }
    }
}

/// A growing sequence of cubic curves behind one `moveTo` — the port's
/// `CurveArray<CubicCurve>`. The spline solver and the curve approximation
/// append through it.
#[derive(Default)]
pub struct CurveSink {
    /// The moveTo point the curves run from.
    pub start: Pt,
    /// Appended cubic pieces; `p0` of each is the previous `p3`.
    pub cubics: Vec<Cubic>,
}

impl CurveSink {
    /// Replaces all points with one start point. The resulting curve count
    /// is zero — `Restart` in the C++ `CurveArray`, not a second moveTo.
    pub fn restart(&mut self, start: Pt) {
        self.start = start;
        self.cubics.clear();
    }

    /// Appends a cubic from the current end to `p3`.
    pub fn curve_to(&mut self, p1: Pt, p2: Pt, p3: Pt) {
        let p0 = self.cubics.last().map(|c| c.p3).unwrap_or(self.start);

        self.cubics.push(Cubic { p0, p1, p2, p3 });
    }

    /// Removes every appended piece.
    pub fn erase(&mut self) {
        self.cubics.clear();
    }

    pub fn curve_count(&self) -> usize {
        self.cubics.len()
    }

    /// Points are the start followed by p1, p2, p3 of each cubic.
    pub fn point_count(&self) -> usize {
        1 + 3 * self.cubics.len()
    }

    pub fn point_at_index(&self, index: usize) -> Pt {
        debug_assert!(index < self.point_count());

        if index == 0 {
            return self.start;
        }

        let i = index - 1;
        let cubic = &self.cubics[i / 3];

        match i % 3 {
            0 => cubic.p1,
            1 => cubic.p2,
            _ => cubic.p3,
        }
    }

    /// A shared endpoint changes both adjacent curves — the C++ stores
    /// points contiguously, so one write updates the `p3` of one cubic and
    /// the `p0` of the next.
    pub fn set_point_at_index(&mut self, index: usize, point: Pt) {
        debug_assert!(index < self.point_count());
        debug_assert!(index > 0, "the start point is set by restart");

        let i = index - 1;
        let n = i / 3;

        match i % 3 {
            0 => self.cubics[n].p1 = point,
            1 => self.cubics[n].p2 = point,
            _ => {
                self.cubics[n].p3 = point;
                if n + 1 < self.cubics.len() {
                    self.cubics[n + 1].p0 = point;
                }
            }
        }
    }

    pub fn curve_at_index(&self, index: usize) -> Cubic {
        self.cubics[index]
    }
}

/// A solved S9 spline: the knots it was built from, its cubic
/// approximation, and an arc-length table for uniform queries.
#[derive(Clone, Debug)]
pub struct Spline {
    /// Knots the spline interpolates.
    pub knots: Vec<Pt>,
    /// True for a closed spline — the last segment ends at knot zero.
    pub closed: bool,
    /// Cubic pieces of the solved curve.
    pub cubics: Vec<Cubic>,
    /// Polyline sampled uniformly in curve parameter, for arc-length
    /// queries and geometric tests (closest point, crossings).
    samples: Vec<Pt>,
    /// Cumulative arc length at each sample, parallel to `samples`.
    arcs: Vec<f64>,
}

/// Solves an open or closed S9 spline through `knots` — the shared entry
/// point. Needs at least two knots (three for a closed loop) and no two
/// consecutive knots ~coincident in the same units; returns None when a
/// segment cannot be solved or approximated.
pub fn solve(knots: &[Pt], closed: bool) -> Option<Vec<Cubic>> {
    if !valid_knots(knots, closed) {
        return None;
    }
    if closed {
        solve::solve_cyclic(knots)
    } else {
        solve::solve_acyclic(knots)
    }
}

/// Solves an open S9 spline with explicit end tangents: the line from the
/// first knot to `controls.start` aims the start, and from `controls.end`
/// to the last knot aims the end.
pub fn solve_with_ends(knots: &[Pt], controls: &EndControls) -> Option<Vec<Cubic>> {
    if !valid_knots(knots, false) {
        return None;
    }
    solve::solve_acyclic_explicit(knots, controls)
}

/// The solver's knot-list precondition, checked once at the public
/// boundary: enough knots, and every segment chord longer than ~1e-9
/// (the closed loop's last segment ends at knot zero).
fn valid_knots(knots: &[Pt], closed: bool) -> bool {
    if knots.len() < if closed { 3 } else { 2 } {
        return false;
    }
    for i in 0..knots.len() {
        let j = if i + 1 == knots.len() {
            if closed {
                0
            } else {
                break;
            }
        } else {
            i + 1
        };
        if !(knots[j] - knots[i]).length().is_finite() || (knots[j] - knots[i]).length() <= 1e-9 {
            return false;
        }
    }
    true
}

/// Default polyline density for queries: samples per cubic piece.
const SAMPLES_PER_CUBIC: usize = 24;

impl Spline {
    /// Solves an S9 spline through `knots` and builds its query tables.
    /// Returns None when the solve fails (see [`solve`]).
    pub fn solve(knots: &[Pt], closed: bool) -> Option<Spline> {
        let cubics = solve(knots, closed)?;

        Some(Self::from_cubics(knots, closed, cubics))
    }

    /// Solves with explicit end tangents, see [`solve_with_ends`].
    pub fn solve_with_ends(knots: &[Pt], controls: &EndControls) -> Option<Spline> {
        let cubics = solve_with_ends(knots, controls)?;

        Some(Self::from_cubics(knots, false, cubics))
    }

    /// Builds a queryable spline from already-solved cubics (e.g. a spline
    /// restored from a document). The cubics must chain: each `p0` is the
    /// previous `p3`, and `cubics[0].p0` is `knots[0]`.
    pub fn from_cubics(knots: &[Pt], closed: bool, cubics: Vec<Cubic>) -> Spline {
        let mut samples = Vec::with_capacity(cubics.len() * SAMPLES_PER_CUBIC + 1);
        let mut arcs = Vec::with_capacity(cubics.len() * SAMPLES_PER_CUBIC + 1);
        let mut length = 0.0;
        let mut previous = knots.first().copied().unwrap_or(Pt::ZERO);

        samples.push(previous);
        arcs.push(0.0);

        for cubic in &cubics {
            for i in 1..=SAMPLES_PER_CUBIC {
                let p = cubic.at(i as f64 / SAMPLES_PER_CUBIC as f64);

                length += (p - previous).length();
                samples.push(p);
                arcs.push(length);
                previous = p;
            }
        }

        Spline {
            knots: knots.to_vec(),
            closed,
            cubics,
            samples,
            arcs,
        }
    }

    /// Total arc length of the spline.
    pub fn len(&self) -> f64 {
        *self.arcs.last().unwrap_or(&0.0)
    }

    /// Point at normalized arc length `t` in [0, 1] — `at(0)` is the first
    /// knot, `at(1)` the last (closed splines return knot zero). This is
    /// the game-facing query: `spline.at(t)` walks the path at speed `t`.
    pub fn at(&self, t: f64) -> Pt {
        let (point, _) = self.sample_at(t);

        point
    }

    /// Unit tangent at normalized arc length `t`.
    pub fn tangent(&self, t: f64) -> Pt {
        let (_, seg) = self.sample_at(t);

        seg
    }

    /// Signed curvature at normalized arc length `t`, estimated from the
    /// sample table: the turn rate per unit arc length at the sample.
    pub fn curvature(&self, t: f64) -> f64 {
        if self.samples.len() < 3 {
            return 0.0;
        }

        let s = (t.clamp(0.0, 1.0)) * self.len();
        let index = self.sample_index(s);
        let prev = (index.max(1)) - 1;
        let next = (index + 1).min(self.samples.len() - 1);
        let t0 = (self.samples[index] - self.samples[prev]).normalized_or_x();
        let t1 = (self.samples[next] - self.samples[index]).normalized_or_x();
        let turn = signed_turn(t0, t1);
        let width = self.arcs[next] - self.arcs[prev];

        if width > f64::EPSILON {
            turn / width
        } else {
            0.0
        }
    }

    /// Closest point on the spline to `p`: `(point, arc_length_fraction,
    /// distance)`. For a closed spline the wrap samples are included.
    /// This is the pen-guide projection and the game "nearest point on
    /// path" query.
    pub fn closest(&self, p: Pt) -> (Pt, f64, f64) {
        if self.samples.len() < 2 {
            return (self.knots.first().copied().unwrap_or(Pt::ZERO), 0.0, 0.0);
        }

        let mut best = (self.samples[0], 0.0f64, f64::MAX);
        let total = self.len();
        let n = if self.closed {
            self.samples.len()
        } else {
            self.samples.len() - 1
        };

        for i in 0..n {
            let a = self.samples[i];
            let b = self.samples[(i + 1) % self.samples.len()];
            let ab = b - a;
            let seg_len2 = ab.x * ab.x + ab.y * ab.y;
            let u = if seg_len2 > f64::EPSILON {
                (((p - a).x * ab.x + (p - a).y * ab.y) / seg_len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let q = a + ab * u;
            let d = (p - q).length();

            if d < best.2 {
                let arc = if i + 1 < self.arcs.len() {
                    self.arcs[i] + u * (self.arcs[i + 1] - self.arcs[i])
                } else {
                    self.arcs[i] + u * (total - self.arcs[i])
                };

                best = (
                    q,
                    if total > f64::EPSILON {
                        arc / total
                    } else {
                        0.0
                    },
                    d,
                );
            }
        }

        best
    }

    /// True when the open segment `a → b` crosses the spline's polyline —
    /// the pen-guide wall test. Cheap O(n) over the sample segments.
    pub fn crosses(&self, a: Pt, b: Pt) -> bool {
        let n = if self.closed {
            self.samples.len()
        } else {
            self.samples.len().saturating_sub(1)
        };

        for i in 0..n {
            let c = self.samples[i];
            let d = self.samples[(i + 1) % self.samples.len()];

            if segments_cross(a, b, c, d) {
                return true;
            }
        }

        false
    }

    /// The first crossing point of `a → b` with the spline's polyline, if
    /// any — where the pen tip should be stopped.
    pub fn crossing(&self, a: Pt, b: Pt) -> Option<(Pt, f64)> {
        let n = if self.closed {
            self.samples.len()
        } else {
            self.samples.len().saturating_sub(1)
        };
        let total = self.len();

        for i in 0..n {
            let c = self.samples[i];
            let d = self.samples[(i + 1) % self.samples.len()];

            if let Some((q, u)) = segment_intersection(a, b, c, d) {
                let arc = if i + 1 < self.arcs.len() {
                    self.arcs[i] + u * (self.arcs[i + 1] - self.arcs[i])
                } else {
                    self.arcs[i] + u * (total - self.arcs[i])
                };
                let t = if total > f64::EPSILON {
                    arc / total
                } else {
                    0.0
                };

                return Some((q, t));
            }
        }

        None
    }

    /// The flat sample polyline, knots' drawing view.
    pub fn samples(&self) -> &[Pt] {
        &self.samples
    }

    /// Index of the sample at arc length `s` (binary search).
    fn sample_index(&self, s: f64) -> usize {
        match self
            .arcs
            .binary_search_by(|a| a.partial_cmp(&s).unwrap_or(std::cmp::Ordering::Equal))
        {
            Ok(i) => i.min(self.samples.len() - 1),
            Err(i) => i.saturating_sub(1).min(self.samples.len() - 1),
        }
    }

    /// Point and unit tangent at normalized arc length `t`.
    fn sample_at(&self, t: f64) -> (Pt, Pt) {
        if self.samples.len() < 2 {
            let p = self.knots.first().copied().unwrap_or(Pt::ZERO);

            return (p, Pt::new(1.0, 0.0));
        }

        let total = self.len();
        let s = t.clamp(0.0, 1.0) * total;
        let i = self.sample_index(s);
        let a = self.samples[i];
        let b = self.samples[(i + 1).min(self.samples.len() - 1)];
        let width = if i + 1 < self.arcs.len() {
            self.arcs[i + 1] - self.arcs[i]
        } else {
            0.0
        };
        let u = if width > f64::EPSILON {
            ((s - self.arcs[i]) / width).clamp(0.0, 1.0)
        } else {
            0.0
        };

        (a + (b - a) * u, (b - a).normalized_or_x())
    }
}

impl Pt {
    fn normalized_or_x(self) -> Pt {
        let len = self.length();

        if len > f64::EPSILON {
            self * (1.0 / len)
        } else {
            Pt::new(1.0, 0.0)
        }
    }
}

/// Signed turn from tangent `a` to tangent `b`, in (-π, π].
fn signed_turn(a: Pt, b: Pt) -> f64 {
    let cross = a.x * b.y - a.y * b.x;
    let dot = a.x * b.x + a.y * b.y;

    cross.atan2(dot)
}

/// Whether segments `a→b` and `c→d` properly intersect (touching an
/// endpoint counts — a pen resting on the guide must not tunnel through).
fn segments_cross(a: Pt, b: Pt, c: Pt, d: Pt) -> bool {
    let d1 = cross_d(b - a, c - a);
    let d2 = cross_d(b - a, d - a);
    let d3 = cross_d(d - c, a - c);
    let d4 = cross_d(d - c, b - c);

    ((d1 > 0.0) != (d2 > 0.0)) && ((d3 > 0.0) != (d4 > 0.0))
}

fn cross_d(u: Pt, v: Pt) -> f64 {
    u.x * v.y - u.y * v.x
}

/// Intersection point of `a→b` with `c→d` and `u` — the fraction along
/// `c→d` where it lands, for arc-length lookup.
fn segment_intersection(a: Pt, b: Pt, c: Pt, d: Pt) -> Option<(Pt, f64)> {
    let r = b - a;
    let s = d - c;
    let denom = cross_d(r, s);

    if denom.abs() < f64::EPSILON {
        return None;
    }

    let ca = c - a;
    let t = cross_d(ca, s) / denom;
    let u = cross_d(ca, r) / denom;

    if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
        Some((a + r * t, u))
    } else {
        None
    }
}
