//! Hand-designed tracks from turtle segments: straights and constant-
//! radius arcs, with per-stretch runoff (grass) and berms. Two straights
//! are marked `free`; their lengths are solved so the loop closes, so a
//! design only has to get its turn angles to sum to 360°.

use crate::track::{Edge, Track, BERM, FINISH, GRASS, PIT, RAMP, ROAD, START, WALL, ZONE_CHICANE, ZONE_JUMP, ZONE_LOOP};
use std::f64::consts::FRAC_PI_2;

#[derive(Clone, Copy, Debug)]
enum Seg {
    Straight(f64),
    Free(f64),
    /// radius, signed angle (rad): + turns right on screen (y down)
    Arc(f64, f64),
}

#[derive(Clone, Debug)]
pub struct Course {
    segs: Vec<(Seg, Edge, Edge)>,
    left: Edge,
    right: Edge,
}

const STEP: f64 = 0.25;

/// Dense centerline, its edges, and the end pose (x, y, heading).
type Traced = (Vec<(f64, f64)>, Vec<(Edge, Edge)>, (f64, f64, f64));

impl Course {
    pub fn new(half_width: f64) -> Self {
        let e = Edge {
            surface: ROAD,
            road: half_width,
            extra: 0.0,
            mat: WALL,
        };
        Course {
            segs: vec![],
            left: e,
            right: e,
        }
    }
    fn push(mut self, s: Seg) -> Self {
        self.segs.push((s, self.left, self.right));
        self
    }
    pub fn s(self, len: f64) -> Self {
        self.push(Seg::Straight(len))
    }
    /// A straight whose length (≥ `min`) is solved to close the loop.
    pub fn free(self, min: f64) -> Self {
        self.push(Seg::Free(min))
    }
    pub fn r(self, radius: f64, deg: f64) -> Self {
        self.push(Seg::Arc(radius, deg.to_radians()))
    }
    pub fn l(self, radius: f64, deg: f64) -> Self {
        self.push(Seg::Arc(radius, -deg.to_radians()))
    }
    fn surfaced(mut self, surface: u8, len: f64) -> Self {
        let (l, r) = (self.left, self.right);
        self.left.surface = surface;
        self.right.surface = surface;
        self = self.s(len);
        self.left = l;
        self.right = r;
        self
    }
    /// A straight ramp rising towards what follows.
    pub fn ramp(self, len: f64) -> Self {
        self.surfaced(RAMP, len)
    }
    /// A straight with no ground.
    pub fn pit(self, len: f64) -> Self {
        self.surfaced(PIT, len)
    }

    /// Grass beyond the left/right road edge for the following segments.
    pub fn grass(mut self, left: f64, right: f64) -> Self {
        self.left = Edge {
            extra: left,
            mat: GRASS,
            ..self.left
        };
        self.right = Edge {
            extra: right,
            mat: GRASS,
            ..self.right
        };
        self
    }
    /// A berm of width `w` on the right (+) or left (−) edge.
    pub fn berm(mut self, w: f64) -> Self {
        let e = |e: Edge| Edge {
            extra: w.abs(),
            mat: BERM,
            ..e
        };
        if w > 0.0 {
            self.right = e(self.right);
        } else {
            self.left = e(self.left);
        }
        self
    }
    pub fn plain(mut self) -> Self {
        self.left = Edge {
            extra: 0.0,
            mat: WALL,
            ..self.left
        };
        self.right = Edge {
            extra: 0.0,
            mat: WALL,
            ..self.right
        };
        self
    }

    fn trace(&self, free: [f64; 2]) -> Traced {
        let (mut x, mut y, mut th) = (0.0f64, 0.0f64, 0.0f64);
        let (mut pts, mut edges) = (vec![], vec![]);
        let mut k = 0;
        for &(seg, l, r) in &self.segs {
            match seg {
                Seg::Straight(_) | Seg::Free(_) => {
                    let len = match seg {
                        Seg::Straight(len) => len,
                        _ => {
                            k += 1;
                            free[k - 1]
                        }
                    };
                    let n = (len / STEP).ceil().max(1.0) as usize;
                    for i in 0..n {
                        let d = len * i as f64 / n as f64;
                        pts.push((x + d * th.cos(), y + d * th.sin()));
                        edges.push((l, r));
                    }
                    x += len * th.cos();
                    y += len * th.sin();
                }
                Seg::Arc(rad, ang) => {
                    let sg = ang.signum();
                    let (cx, cy) = (
                        x + rad * (th + sg * FRAC_PI_2).cos(),
                        y + rad * (th + sg * FRAC_PI_2).sin(),
                    );
                    let n = (rad * ang.abs() / STEP).ceil().max(1.0) as usize;
                    let at = |a: f64| {
                        let t = th + a;
                        (
                            cx - rad * (t + sg * FRAC_PI_2).cos(),
                            cy - rad * (t + sg * FRAC_PI_2).sin(),
                        )
                    };
                    for i in 0..n {
                        pts.push(at(ang * i as f64 / n as f64));
                        edges.push((l, r));
                    }
                    (x, y) = at(ang);
                    th += ang;
                }
            }
        }
        (pts, edges, (x, y, th))
    }

    pub fn build(&self) -> Result<Track, String> {
        let dirs: Vec<f64> = {
            let mut th = 0.0;
            let mut v = vec![];
            for &(s, ..) in &self.segs {
                match s {
                    Seg::Free(_) => v.push(th),
                    Seg::Arc(_, a) => th += a,
                    Seg::Straight(_) => {}
                }
            }
            let turn = th.to_degrees();
            if (turn.abs() - 360.0).abs() > 1e-6 {
                return Err(format!("turns sum to {turn}°, not ±360°"));
            }
            v
        };
        if dirs.len() != 2 {
            return Err(format!(
                "need exactly 2 free straights, have {}",
                dirs.len()
            ));
        }
        let (_, _, (ex, ey, _)) = self.trace([0.0, 0.0]);
        // end + a·d0 + b·d1 = 0
        let (d0, d1) = (
            (dirs[0].cos(), dirs[0].sin()),
            (dirs[1].cos(), dirs[1].sin()),
        );
        let det = d0.0 * d1.1 - d0.1 * d1.0;
        if det.abs() < 0.1 {
            return Err("free straights are (nearly) parallel".into());
        }
        let a = (-ex * d1.1 + ey * d1.0) / det;
        let b = (-d0.0 * ey + d0.1 * ex) / det;
        let mins: Vec<f64> = self
            .segs
            .iter()
            .filter_map(|&(s, ..)| match s {
                Seg::Free(m) => Some(m),
                _ => None,
            })
            .collect();
        if a < mins[0] || b < mins[1] {
            return Err(format!(
                "free straights solve to {a:.1}, {b:.1} (min {}, {})",
                mins[0], mins[1]
            ));
        }
        let (pts, edges, _) = self.trace([a, b]);
        Track::raster(&pts, &edges).ok_or_else(|| "road touches itself".into())
    }
}

pub const NAMES: [&str; 9] = [
    "hairpin", "chicane", "sweeper", "kink", "skip", "tradeoff", "gauntlet",
    "apron", "routes",
];

/// Where a `+gap` jump sits on a course's long straight.
#[derive(Clone, Copy)]
enum Gap {
    /// Ramp and pit dead-centre: the old `+gap`, which any fast line
    /// already clears, kept for comparison as `+gapm`.
    Mid(f64),
    /// Ramp `run_up` cells after the corner exit feeding the
    /// straight, over a pit `len` cells wide: the corner-exit-speed
    /// test, the old line can't carry enough speed out, so the
    /// corner itself has to be re-driven.
    Exit { run_up: f64, len: f64 },
}

/// A straight of `len`, optionally interrupted by a jump.
fn long(c: Course, len: f64, gap: Option<Gap>) -> Course {
    match gap {
        None => c.s(len),
        Some(Gap::Mid(g)) => {
            let run = (len - RAMP_LEN - g) / 2.0;
            c.s(run).ramp(RAMP_LEN).pit(g).s(run)
        }
        Some(Gap::Exit { run_up, len: g }) => {
            c.s(run_up)
                .ramp(RAMP_LEN)
                .pit(g)
                .s(len - run_up - RAMP_LEN - g)
        }
    }
}

pub const RAMP_LEN: f64 = 3.0;
pub const GAP_LEN: f64 = 3.0;

/// The suite, roughly in order of difficulty. `NAME+gap` puts an
/// exit-speed jump right after the corner feeding the main straight
/// of `kink` and `tradeoff`. The pre-gap line arrives too slow, so
/// clearing it means re-driving the prior corner for exit speed.
/// `+gapm` is the old mid-straight jump (cleared in ~0 adaptation);
/// `+gapN` is the exit jump with an N-cell pit, the difficulty dial.
pub fn named(name: &str) -> Option<Course> {
    let (name, gap) = match name.split_once('+') {
        Some((n, "gap")) => (n, Some(Gap::Exit { run_up: 3.0, len: 4.0 })),
        Some((n, "gapm")) => (n, Some(Gap::Mid(GAP_LEN))),
        Some((n, g)) if g.starts_with("gap") => {
            // `+gap{L}` = exit jump, L-cell pit, 3m run-up;
            // `+gap{L}r{R}` also moves the ramp to R m past the exit.
            let (len, run_up) = match g[3..].split_once('r') {
                Some((l, r)) => (l.parse().ok()?, r.parse().ok()?),
                None => (g[3..].parse().ok()?, 3.0),
            };
            (n, Some(Gap::Exit { run_up, len }))
        }
        _ => (name, None),
    };
    if gap.is_some() && !matches!(name, "kink" | "tradeoff") {
        return None;
    }
    let c = Course::new(1.8);
    Some(match name {
        "hairpin" => c
            .free(4.0)
            .r(6.0, 90.0)
            .free(4.0)
            .r(2.5, 180.0)
            .s(10.0)
            .l(4.0, 90.0)
            .s(10.0)
            .r(6.0, 180.0),
        "chicane" => c
            .free(4.0)
            .r(5.0, 90.0)
            .free(4.0)
            .r(5.0, 90.0)
            .s(6.0)
            .l(3.0, 45.0)
            .r(3.0, 90.0)
            .l(3.0, 45.0)
            .s(6.0)
            .r(5.0, 90.0)
            .s(12.0)
            .r(5.0, 90.0),
        "sweeper" => c
            .free(4.0)
            .r(14.0, 180.0)
            .s(4.0)
            .r(3.0, 90.0)
            .free(4.0)
            .r(3.0, 90.0),
        // a kink on the straight, then a decreasing-radius right
        "kink" => {
            let c = c
                .free(4.0)
                .l(8.0, 15.0)
                .r(8.0, 15.0)
                .s(4.0)
                .r(10.0, 40.0)
                .r(3.0, 50.0)
                .free(4.0)
                .r(5.0, 90.0);
            long(c, 20.0, gap).r(5.0, 90.0).s(8.0).r(5.0, 90.0)
        }
        // Skip Barber-style: long sweeping right, a lift-kink left, then
        // straight into a hard right with a sticky inside berm and grass
        // on the outside to run wide onto
        "skip" => c
            .s(10.0)
            .r(14.0, 60.0)
            .grass(2.5, 0.0)
            .l(6.0, 20.0)
            .berm(1.2)
            .r(3.5, 110.0)
            .plain()
            .free(4.0)
            .r(5.0, 120.0)
            .free(4.0)
            .r(5.0, 90.0),
        // compromise the left of an S to exit the right fast onto the
        // longest straight
        "tradeoff" => {
            let c = c
                .free(4.0)
                .r(4.0, 90.0)
                .s(4.0)
                .l(3.0, 90.0)
                .r(3.0, 90.0)
                .free(12.0)
                .r(5.0, 90.0);
            long(c, 30.0, gap).r(4.0, 90.0).s(24.0).r(4.0, 90.0)
        }
        "gauntlet" => c
            .free(6.0)
            .r(4.0, 90.0)
            .s(5.0)
            .l(3.0, 90.0)
            .s(4.0)
            .r(3.0, 180.0)
            .s(6.0)
            .l(5.0, 90.0)
            .r(12.0, 60.0)
            .grass(2.5, 0.0)
            .l(6.0, 20.0)
            .berm(1.2)
            .r(3.5, 110.0)
            .plain()
            .free(4.0)
            .r(5.0, 60.0)
            .s(6.0)
            .l(3.0, 45.0)
            .r(3.0, 90.0)
            .r(8.0, 15.0),
        // the world room's apron ring (games/racer3d.mimas): a wide
        // ~100m rounded square with a ramp+pit jump on the back
        // straight, the 3D course, run on the same raycast car.
        "apron" => Course::new(2.4)
            .free(4.0)
            .r(12.0, 90.0)
            .free(4.0)
            .r(12.0, 90.0)
            .s(5.0)
            .ramp(RAMP_LEN)
            .pit(4.0)
            .s(6.0)
            .r(12.0, 90.0)
            .s(12.0)
            .r(12.0, 90.0),
        _ => return None,
    })
}

/// `course::named` covers turtle strokes; `routes` is cell-painted.
/// One entry point for `--track NAME`.
pub fn build_named(name: &str) -> Option<Result<Track, String>> {
    if name == "routes" {
        return Some(routes_track());
    }
    named(name).map(|c| c.build())
}

/// A multi-route circuit: three qualitatively different corridors
/// between one split and one merge, then a shared westbound return
/// and an L-shaped lobby that gates the lap back over the line.
/// Every lap is exactly one corridor. The choice is the benchmark.
///
/// - Band A (top, `ZONE_JUMP`): the shortest path, interrupted by a
///   ramp + 2m pit. Free if you carry speed, a hole if you don't.
/// - Band B (`ZONE_CHICANE`): wall nubs alternate along the edges so
///   it reads as a slalom, but a dead-straight channel at y=10
///   threads every gap. Looks slow, isn't.
/// - Band C (`ZONE_LOOP`): a painted loop-de-loop. The road circles
///   an island, the honest slow way.
///
/// ```text
///   #FFSS...........................................#
///   #...→ corridor A: ^^^ ramp ___ pit ............#
///   #   [fanout] nubs in B, donut ring in C
///   #........← return leg, westbound ...............#
/// ```
pub fn routes_track() -> Result<Track, String> {
    let (w, h) = (64, 30);
    let mut cells = vec![WALL; w * h];
    let mut zones = vec![0u8; w * h];
    let i = |x: i32, y: i32| (y * w as i32 + x) as usize;
    let road = |cells: &mut Vec<u8>, x0: i32, y0: i32, x1: i32, y1: i32, c: u8| {
        for y in y0..=y1 {
            for x in x0..=x1 {
                cells[i(x, y)] = c;
            }
        }
    };
    let zone = |zones: &mut Vec<u8>, x0: i32, y0: i32, x1: i32, y1: i32, z: u8| {
        for y in y0..=y1 {
            for x in x0..=x1 {
                zones[i(x, y)] = z;
            }
        }
    };
    // Band A, the jump lane (corridor cells are x>=16)
    road(&mut cells, 6, 1, 54, 4, ROAD);
    road(&mut cells, 30, 1, 32, 4, RAMP);
    // 2m pit: clearable without a physics-maxed takeoff, still a
    // real flight, the jump must be a viable route, not a trap
    road(&mut cells, 33, 1, 34, 4, PIT);
    zone(&mut zones, 16, 1, 54, 4, ZONE_JUMP);
    // finish gate + start band at the west end of A. The S band is
    // walled off from the gate strip diagonally: an 8-connected
    // road↔S touch would let dist_to_finish leak through the start
    // line and understate every downstream cell's distance.
    road(&mut cells, 2, 1, 3, 4, FINISH);
    road(&mut cells, 4, 1, 5, 3, START);
    // gate strip down the west wall + lobby + return leg. The lobby
    // is deliberately narrow: it must NOT touch the fanout, if it
    // did, S→fanout→lobby→gate→F would skip every corridor.
    road(&mut cells, 2, 5, 3, 19, ROAD);
    road(&mut cells, 2, 20, 5, 28, ROAD);
    road(&mut cells, 2, 25, 61, 28, ROAD);
    // fanout joining A/B/C mouths on the west. 6 wide so dropping
    // from band A isn't a wall-corner squeeze
    road(&mut cells, 10, 1, 15, 23, ROAD);
    // merge plaza on the east
    road(&mut cells, 55, 1, 61, 28, ROAD);
    // Band B, the fake chicane: alternating wall nubs, straight
    // channel along y=10/11 the whole way
    road(&mut cells, 16, 8, 54, 12, ROAD);
    for x in [20, 28, 36, 44] {
        road(&mut cells, x, 8, x + 1, 9, WALL);
        road(&mut cells, x + 4, 11, x + 5, 12, WALL);
    }
    zone(&mut zones, 16, 8, 54, 12, ZONE_CHICANE);
    // Band C, the loop-de-loop: entry and exit are at island level,
    // so the island itself blocks any straight shot; every legal line
    // arcs at least a semicircle around it.
    road(&mut cells, 16, 19, 29, 20, ROAD); // entry
    road(&mut cells, 30, 16, 32, 23, ROAD); // ring west
    road(&mut cells, 33, 16, 43, 18, ROAD); // ring north
    road(&mut cells, 44, 16, 46, 23, ROAD); // ring east
    road(&mut cells, 33, 21, 43, 23, ROAD); // ring south
    road(&mut cells, 47, 19, 54, 20, ROAD); // exit
    zone(&mut zones, 16, 15, 54, 23, ZONE_LOOP);
    let t = Track::from_parts(w as i32, h as i32, cells, zones, (4, 2));
    let d = t.dist_to_finish()[t.idx(t.start.0, t.start.1)];
    if d == u32::MAX {
        return Err("routes: start can't reach finish".into());
    }
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suite_builds_closed_loops() {
        for name in NAMES.iter().copied().chain(["kink+gap", "tradeoff+gap"]) {
            let t = build_named(name)
                .unwrap()
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            println!("{name}\n{}", t.ascii());
            let d = t.dist_to_finish()[t.idx(t.start.0, t.start.1)];
            assert!(d > 20 && d != u32::MAX, "{name}: {d}");
        }
    }
}
