//! Tracks are ASCII grids: `#` off-road, `.` road, `S` the start band,
//! `F` the finish band just behind it, `@` the car's grid slot (an `S`
//! cell). A lap runs from `@` forward around the loop and ends the tick
//! the car touches `F`; moving straight from `S` into `F` is the wrong
//! way over the line and counts as a crash. `,` grass and `b` berm are
//! drivable surfaces with less or more grip than road. `^` is a ramp
//! launching over `_`, a pit with no ground.

use std::collections::VecDeque;

pub const WALL: u8 = b'#';
pub const ROAD: u8 = b'.';
pub const START: u8 = b'S';
pub const FINISH: u8 = b'F';
/// Drivable runoff with little grip.
pub const GRASS: u8 = b',';
/// Drivable kerb/berm with extra grip.
pub const BERM: u8 = b'b';
/// Road that ramps up towards the pit it launches over.
pub const RAMP: u8 = b'^';
/// A gap with no ground: fall in and the car can never climb out.
pub const PIT: u8 = b'_';

#[derive(Clone, Debug)]
pub struct Track {
    pub w: i32,
    pub h: i32,
    cells: Vec<u8>,
    /// Optional route id per cell, authored multi-corridor tracks
    /// paint their corridors so runs can be classified by the line
    /// taken. 0 = shared/undecorated road.
    pub zones: Vec<u8>,
    pub start: (i32, i32),
}

/// Route ids painted by `course::routes_track`.
pub const ZONE_JUMP: u8 = 1;
pub const ZONE_CHICANE: u8 = 2;
pub const ZONE_LOOP: u8 = 3;

/// Knobs for [`Track::generate`]. `scale` grows the loop; everything
/// else stays fixed so the ladder isolates track length.
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub scale: u32,
    pub seed: u64,
    /// Road half-width in cells.
    pub half_width: f64,
}

impl Spec {
    pub fn new(scale: u32, seed: u64) -> Self {
        Spec {
            scale,
            seed,
            half_width: 1.6,
        }
    }
}

/// SplitMix64. Deterministic across platforms, no deps.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed ^ 0x9e37_79b9_7f4a_7c15)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    /// Uniform in [0, 1).
    pub fn f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

impl Track {
    #[inline]
    /// Raw cell bytes, row-major, an identity key for caching.
    pub fn cells(&self) -> &[u8] {
        &self.cells
    }

    pub fn at(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            WALL
        } else {
            self.cells[(y * self.w + x) as usize]
        }
    }

    /// Route id at a cell (0 outside or on shared road).
    pub fn zone(&self, x: i32, y: i32) -> u8 {
        if self.zones.is_empty() || x < 0 || y < 0 || x >= self.w || y >= self.h {
            0
        } else {
            self.zones[(y * self.w + x) as usize]
        }
    }

    /// An authored track from painted cells (+ optional zones).
    /// Route-isolated copy: corridor cells of other zones become
    /// walls, shared (zone 0) cells stay. Used to measure each
    /// corridor of a multi-route course with the ordinary solvers.
    pub fn masked(&self, keep_zone: u8) -> Track {
        let mut cells = self.cells.clone();
        for y in 0..self.h {
            for x in 0..self.w {
                let z = self.zones[self.idx(x, y)];
                if z != 0 && z != keep_zone {
                    cells[self.idx(x, y)] = WALL;
                }
            }
        }
        Track::from_parts(
            self.w,
            self.h,
            cells,
            self.zones.clone(),
            self.start,
        )
    }

    pub fn from_parts(w: i32, h: i32, cells: Vec<u8>, zones: Vec<u8>, start: (i32, i32)) -> Self {
        debug_assert_eq!(cells.len(), (w * h) as usize);
        debug_assert!(zones.is_empty() || zones.len() == cells.len());
        Track { w, h, cells, zones, start }
    }

    #[inline]
    pub fn idx(&self, x: i32, y: i32) -> usize {
        (y * self.w + x) as usize
    }

    pub fn road_cells(&self) -> usize {
        self.cells.iter().filter(|&&c| c != WALL).count()
    }

    pub fn parse(src: &str) -> Result<Track, String> {
        let rows: Vec<&str> = src
            .lines()
            .map(str::trim_end)
            .filter(|l| !l.is_empty())
            .collect();
        let h = rows.len() as i32;
        let w = rows.iter().map(|r| r.len()).max().unwrap_or(0) as i32;
        let mut cells = vec![WALL; (w * h) as usize];
        let mut start = None;
        for (y, row) in rows.iter().enumerate() {
            for (x, b) in row.bytes().enumerate() {
                let c = match b {
                    b'@' => {
                        if start.replace((x as i32, y as i32)).is_some() {
                            return Err("more than one '@'".into());
                        }
                        START
                    }
                    WALL | ROAD | START | FINISH | GRASS | BERM | RAMP | PIT => b,
                    b' ' => WALL,
                    _ => return Err(format!("bad cell {:?} at {x},{y}", b as char)),
                };
                cells[y * w as usize + x] = c;
            }
        }
        let start = start.ok_or("no '@' start cell")?;
        Ok(Track { w, h, cells, zones: vec![], start })
    }

    pub fn ascii(&self) -> String {
        let mut s = String::with_capacity(((self.w + 1) * self.h) as usize);
        for y in 0..self.h {
            for x in 0..self.w {
                s.push(if (x, y) == self.start {
                    '@'
                } else {
                    self.at(x, y) as char
                });
            }
            s.push('\n');
        }
        s
    }

    /// Fewest 8-connected steps from each cell to any `F` cell, never
    /// stepping `S`→`F`. `u32::MAX` where the finish is unreachable.
    /// Every legal move's Bresenham line is a road path at most its
    /// Chebyshev length long, so this bounds real lap distance from below.
    pub fn dist_to_finish(&self) -> Vec<u32> {
        let mut d = vec![u32::MAX; self.cells.len()];
        let mut q = VecDeque::new();
        for y in 0..self.h {
            for x in 0..self.w {
                if self.at(x, y) == FINISH {
                    d[self.idx(x, y)] = 0;
                    q.push_back((x, y));
                }
            }
        }
        while let Some((x, y)) = q.pop_front() {
            let here = self.at(x, y);
            let dn = d[self.idx(x, y)] + 1;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (nx, ny) = (x + dx, y + dy);
                    let c = self.at(nx, ny);
                    if c == WALL || c == FINISH || (c == START && here == FINISH) {
                        continue;
                    }
                    let i = self.idx(nx, ny);
                    if d[i] == u32::MAX {
                        d[i] = dn;
                        q.push_back((nx, ny));
                    }
                }
            }
        }
        d
    }

    /// A closed loop through `5 + scale` control points on a jittered
    /// circle, Catmull-Rom smoothed and rasterized at `half_width`.
    /// Retries seeds until the loop has no shortcut (two stretches of
    /// road touching would let the car skip the lap).
    pub fn generate(spec: Spec) -> Track {
        let mut rng = Rng::new(spec.seed.wrapping_mul(1000).wrapping_add(spec.scale as u64));
        for _ in 0..200 {
            if let Some(t) = Self::try_generate(spec, &mut rng) {
                return t;
            }
        }
        panic!("no valid track for {spec:?}");
    }

    fn try_generate(spec: Spec, rng: &mut Rng) -> Option<Track> {
        let k = 5 + spec.scale as usize;
        let radius = 5.0 + 2.5 * spec.scale as f64;
        let hw = spec.half_width;
        let tau = std::f64::consts::TAU;
        let ctrl: Vec<(f64, f64)> = (0..k)
            .map(|i| {
                let th = tau * (i as f64 + 0.3 * (rng.f64() - 0.5)) / k as f64;
                let r = radius * (0.55 + 0.45 * rng.f64());
                (r * th.cos(), r * th.sin())
            })
            .collect();
        // closed Catmull-Rom
        let per = 16;
        let mut pts = Vec::with_capacity(k * per);
        for i in 0..k {
            let p0 = ctrl[(i + k - 1) % k];
            let p1 = ctrl[i];
            let p2 = ctrl[(i + 1) % k];
            let p3 = ctrl[(i + 2) % k];
            for j in 0..per {
                let t = j as f64 / per as f64;
                let (t2, t3) = (t * t, t * t * t);
                let f = |a: f64, b: f64, c: f64, d: f64| {
                    0.5 * (2.0 * b
                        + (-a + c) * t
                        + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
                        + (-a + 3.0 * b - 3.0 * c + d) * t3)
                };
                pts.push((f(p0.0, p1.0, p2.0, p3.0), f(p0.1, p1.1, p2.1, p3.1)));
            }
        }
        let edge = Edge {
            surface: ROAD,
            road: hw,
            extra: 0.0,
            mat: WALL,
        };
        Self::raster(&pts, &vec![(edge, edge); pts.len()])
    }

    /// Rasterizes a closed centerline (first point = start line, driven
    /// in order) with per-point left/right edges. Cells within `road` of
    /// the line are road (the first and last 2 cells of arc are the `S`
    /// and `F` bands); a further `extra` on that side is `mat`. `None`
    /// if the road touches itself closely enough to cut the lap short.
    pub fn raster(pts: &[(f64, f64)], edges: &[(Edge, Edge)]) -> Option<Track> {
        let n = pts.len();
        let mut arc = vec![0.0; n + 1];
        for i in 0..n {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            arc[i + 1] = arc[i] + ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        }
        let len = arc[n];
        let reach = edges
            .iter()
            .map(|(l, r)| (l.road + l.extra).max(r.road + r.extra))
            .fold(0.0, f64::max);
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for &(x, y) in pts {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
        let margin = reach.ceil() + 1.0;
        let (ox, oy) = ((x0 - margin).floor(), (y0 - margin).floor());
        let w = (x1 + margin - ox).ceil() as i32 + 1;
        let h = (y1 + margin - oy).ceil() as i32 + 1;
        let band = 2.0;
        let mut cells = vec![WALL; (w * h) as usize];
        let mut best_start = (f64::MAX, (0, 0));
        for gy in 0..h {
            for gx in 0..w {
                let (px, py) = (gx as f64 + ox, gy as f64 + oy);
                let (mut bd, mut bs, mut bi, mut left) = (f64::MAX, 0.0, 0, false);
                for i in 0..n {
                    let (a, b) = (pts[i], pts[(i + 1) % n]);
                    let (ex, ey) = (b.0 - a.0, b.1 - a.1);
                    let l2 = ex * ex + ey * ey;
                    let t = if l2 == 0.0 {
                        0.0
                    } else {
                        (((px - a.0) * ex + (py - a.1) * ey) / l2).clamp(0.0, 1.0)
                    };
                    let (qx, qy) = (a.0 + t * ex - px, a.1 + t * ey - py);
                    let d2 = qx * qx + qy * qy;
                    if d2 < bd {
                        bd = d2;
                        bs = arc[i] + t * (arc[i + 1] - arc[i]);
                        bi = if t < 0.5 { i } else { (i + 1) % n };
                        // y grows down the screen: left of travel is cross < 0
                        left = ex * (py - a.1) - ey * (px - a.0) < 0.0;
                    }
                }
                let dist = bd.sqrt();
                let e = if left { edges[bi].0 } else { edges[bi].1 };
                let c = if dist <= e.road {
                    if bs < band {
                        START
                    } else if bs >= len - band {
                        FINISH
                    } else {
                        e.surface
                    }
                } else if dist <= e.road + e.extra {
                    e.mat
                } else {
                    continue;
                };
                cells[(gy * w + gx) as usize] = c;
                if c == START {
                    // grid slot: on the centerline, one cell past the line
                    let score = dist + (bs - 1.0).abs();
                    if score < best_start.0 {
                        best_start = (score, (gx, gy));
                    }
                }
            }
        }
        if best_start.0 == f64::MAX {
            return None;
        }
        let t = Track {
            w,
            h,
            cells,
            zones: vec![],
            start: best_start.1,
        };
        let d = t.dist_to_finish()[t.idx(t.start.0, t.start.1)];
        // shortcut guard: the road distance must be most of the loop
        if d == u32::MAX || (d as f64) < 0.6 * len {
            return None;
        }
        Some(t)
    }
}

/// Tyre grip multiplier on a surface.
pub fn grip(c: u8) -> f32 {
    match c {
        GRASS => 0.4,
        BERM => 1.6,
        _ => 1.0,
    }
}

/// One side of the road at a centerline point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    /// What the road itself is: `ROAD`, `RAMP` or `PIT`.
    pub surface: u8,
    /// Road half-width on this side, cells.
    pub road: f64,
    /// Width of `mat` beyond the road edge, cells.
    pub extra: f64,
    pub mat: u8,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_roundtrip() {
        let src = "#####\n#.@F#\n#####\n";
        let t = Track::parse(src).unwrap();
        assert_eq!(t.ascii(), src);
        assert_eq!(t.start, (2, 1));
    }

    #[test]
    fn generated_tracks_are_loops() {
        for scale in 0..12 {
            let t = Track::generate(Spec::new(scale, 1));
            let reparsed = Track::parse(&t.ascii()).unwrap();
            assert_eq!(reparsed.ascii(), t.ascii());
            let d = t.dist_to_finish();
            assert!(d[t.idx(t.start.0, t.start.1)] > 4, "scale {scale}");
        }
    }
}
