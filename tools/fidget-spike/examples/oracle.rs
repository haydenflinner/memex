//! The fidget oracle for `sdf-mesh-kit`. Each subcommand answers one
//! question about a `.vm` shape with fidget's own evaluator or mesher, so
//! the Nina port can be checked against it number by number.
//!
//! ```text
//! cargo run --release --features mesh --example oracle -- <cmd> ...
//!   lattice3 shape.vm n          corners inside / crossing edges, (n+1)^3 lattice on [-1,1]^3
//!   lattice2 shape.vm n          the same on the (n+1)^2 lattice of the z = 0 slice
//!   area2    shape.vm n          inside area of the z = 0 slice from n^2 cell centres
//!   volume3  shape.vm n          inside volume from n^3 cell centres
//!   mesh     shape.vm depth out.obj   fidget-mesh (manifold dual contouring), one thread
//!   stats    shape.vm a.obj      a mesh: counts, closed?, Euler number, volume, area, |f| at vertices
//!   compare  shape.vm a.obj b.obj     stats of both, plus the two one-sided distances
//!   contour  shape.vm c.txt      a 2D contour (x1 y1 x2 y2 per line): count, area, |f| at points
//! ```
//!
//! The lattice is the one both meshers sample: corner `i` of `n` sits at
//! `-1 + 2 i / n`. fidget evaluates in f32, the kit in f64, so a corner
//! whose value rounds across zero can differ; the counts say how many.
use std::collections::HashMap;
use std::time::Instant;

use fidget::{
    context::Context,
    mesh::{Octree, Settings},
    render::CancelToken,
    shape::BoundShape,
    vm::VmShape,
};

type V3 = [f64; 3];

fn shape(path: &str) -> VmShape {
    let text = std::fs::read_to_string(path).expect("read .vm");
    let (ctx, root) = Context::from_text(text.as_bytes()).expect("parse .vm");
    VmShape::new(&ctx, root).expect("compile .vm")
}

/// fidget's float evaluator over a list of points, 256 at a time.
fn eval(s: &VmShape, pts: &[V3]) -> Vec<f32> {
    let tape = s.float_slice_tape(Default::default());
    let mut ev = VmShape::new_float_slice_eval();
    let mut out = Vec::with_capacity(pts.len());
    for chunk in pts.chunks(256) {
        let xs: Vec<f32> = chunk.iter().map(|p| p[0] as f32).collect();
        let ys: Vec<f32> = chunk.iter().map(|p| p[1] as f32).collect();
        let zs: Vec<f32> = chunk.iter().map(|p| p[2] as f32).collect();
        out.extend_from_slice(ev.eval(&tape, &xs, &ys, &zs).expect("eval"));
    }
    out
}

fn coord(i: usize, n: usize) -> f64 {
    -1.0 + 2.0 * i as f64 / n as f64
}

/// Corners below zero, and lattice edges whose two ends differ in sign.
fn lattice(s: &VmShape, n: usize, dims: usize) -> (usize, usize) {
    let m = n + 1;
    let nz = if dims == 3 { m } else { 1 };
    let mut pts = Vec::with_capacity(m * m * nz);
    for k in 0..nz {
        for j in 0..m {
            for i in 0..m {
                let z = if dims == 3 { coord(k, n) } else { 0.0 };
                pts.push([coord(i, n), coord(j, n), z]);
            }
        }
    }
    let inside: Vec<bool> = eval(s, &pts).iter().map(|v| *v < 0.0).collect();
    let at = |i: usize, j: usize, k: usize| inside[i + m * (j + m * k)];
    let mut crossing = 0;
    for k in 0..nz {
        for j in 0..m {
            for i in 0..m {
                let a = at(i, j, k);
                if i + 1 < m && a != at(i + 1, j, k) {
                    crossing += 1;
                }
                if j + 1 < m && a != at(i, j + 1, k) {
                    crossing += 1;
                }
                if dims == 3 && k + 1 < m && a != at(i, j, k + 1) {
                    crossing += 1;
                }
            }
        }
    }
    (inside.iter().filter(|b| **b).count(), crossing)
}

struct Mesh {
    v: Vec<V3>,
    f: Vec<[usize; 3]>,
}

fn read_obj(path: &str) -> Mesh {
    let text = std::fs::read_to_string(path).expect("read .obj");
    let mut m = Mesh { v: vec![], f: vec![] };
    for line in text.lines() {
        let mut w = line.split_whitespace();
        match w.next() {
            Some("v") => {
                let p: Vec<f64> = w.map(|t| t.parse().unwrap()).collect();
                m.v.push([p[0], p[1], p[2]]);
            }
            Some("f") => {
                let p: Vec<usize> =
                    w.map(|t| t.split('/').next().unwrap().parse::<usize>().unwrap() - 1).collect();
                m.f.push([p[0], p[1], p[2]]);
            }
            _ => {}
        }
    }
    m
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}

/// Closed: every directed edge appears once and its reverse once.
/// Returns (closed, edge count).
fn closed(m: &Mesh) -> (bool, usize) {
    let mut seen: HashMap<(usize, usize), usize> = HashMap::new();
    for t in &m.f {
        for e in 0..3 {
            *seen.entry((t[e], t[(e + 1) % 3])).or_default() += 1;
        }
    }
    let ok = seen.iter().all(|(&(a, b), &c)| c == 1 && seen.get(&(b, a)) == Some(&1));
    (ok, seen.len() / 2)
}

fn stats(s: &VmShape, name: &str, m: &Mesh) {
    let (ok, e) = closed(m);
    let used: std::collections::HashSet<usize> = m.f.iter().flatten().copied().collect();
    let mut vol = 0.0;
    let mut area = 0.0;
    for t in &m.f {
        let (a, b, c) = (m.v[t[0]], m.v[t[1]], m.v[t[2]]);
        vol += dot(a, cross(b, c)) / 6.0;
        area += norm(cross(sub(b, a), sub(c, a))) / 2.0;
    }
    let fv: Vec<f64> =
        eval(s, &used.iter().map(|i| m.v[*i]).collect::<Vec<_>>()).iter().map(|v| v.abs() as f64).collect();
    let fmax = fv.iter().cloned().fold(0.0, f64::max);
    let fmean = fv.iter().sum::<f64>() / fv.len().max(1) as f64;
    let chi = used.len() as i64 - e as i64 + m.f.len() as i64;
    println!(
        "{name}: {} verts used ({} listed), {} tris, closed {ok}, euler {chi}, volume {vol:.6}, area {area:.6}, |f| at verts max {fmax:.2e} mean {fmean:.2e}",
        used.len(),
        m.v.len(),
        m.f.len()
    );
}

/// Closest point on triangle `abc` to `p` (Ericson, Real-Time Collision
/// Detection, 5.1.5); returns the distance.
fn point_tri(p: V3, a: V3, b: V3, c: V3) -> f64 {
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return norm(ap);
    }
    let bp = sub(p, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return norm(bp);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return norm(sub(p, [a[0] + v * ab[0], a[1] + v * ab[1], a[2] + v * ab[2]]));
    }
    let cp = sub(p, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return norm(cp);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return norm(sub(p, [a[0] + w * ac[0], a[1] + w * ac[1], a[2] + w * ac[2]]));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let bc = sub(c, b);
        return norm(sub(p, [b[0] + w * bc[0], b[1] + w * bc[1], b[2] + w * bc[2]]));
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    norm(sub(p, [a[0] + ab[0] * v + ac[0] * w, a[1] + ab[1] * v + ac[1] * w, a[2] + ab[2] * v + ac[2] * w]))
}

/// Triangles bucketed on a uniform grid over [-1.1, 1.1]^3, for nearest
/// queries that search outward ring by ring.
struct Grid {
    g: usize,
    cell: f64,
    buckets: Vec<Vec<usize>>,
}

const LO: f64 = -1.1;

impl Grid {
    fn new(m: &Mesh, g: usize) -> Grid {
        let cell = 2.2 / g as f64;
        let mut buckets = vec![vec![]; g * g * g];
        let idx = |x: f64| (((x - LO) / cell).floor().max(0.0) as usize).min(g - 1);
        for (ti, t) in m.f.iter().enumerate() {
            let ps = [m.v[t[0]], m.v[t[1]], m.v[t[2]]];
            let lo: Vec<usize> = (0..3).map(|a| idx(ps.iter().map(|p| p[a]).fold(f64::MAX, f64::min))).collect();
            let hi: Vec<usize> = (0..3).map(|a| idx(ps.iter().map(|p| p[a]).fold(f64::MIN, f64::max))).collect();
            for k in lo[2]..=hi[2] {
                for j in lo[1]..=hi[1] {
                    for i in lo[0]..=hi[0] {
                        buckets[i + g * (j + g * k)].push(ti);
                    }
                }
            }
        }
        Grid { g, cell, buckets }
    }

    fn nearest(&self, m: &Mesh, p: V3) -> f64 {
        let g = self.g as i64;
        let c: Vec<i64> = (0..3).map(|a| (((p[a] - LO) / self.cell).floor() as i64).clamp(0, g - 1)).collect();
        let mut best = f64::MAX;
        for r in 0..g {
            for k in (c[2] - r).max(0)..=(c[2] + r).min(g - 1) {
                for j in (c[1] - r).max(0)..=(c[1] + r).min(g - 1) {
                    for i in (c[0] - r).max(0)..=(c[0] + r).min(g - 1) {
                        let ring = (i - c[0]).abs().max((j - c[1]).abs()).max((k - c[2]).abs());
                        if ring != r {
                            continue;
                        }
                        for &ti in &self.buckets[(i + g * (j + g * k)) as usize] {
                            let t = m.f[ti];
                            best = best.min(point_tri(p, m.v[t[0]], m.v[t[1]], m.v[t[2]]));
                        }
                    }
                }
            }
            // every cell past ring r is at least r cells from p
            if best <= r as f64 * self.cell {
                break;
            }
        }
        best
    }
}

/// Distances from `a`'s vertices and triangle centroids to the surface of
/// `b`: (max, mean).
fn one_sided(a: &Mesh, b: &Mesh) -> (f64, f64, V3) {
    let grid = Grid::new(b, 64);
    let mut pts: Vec<V3> = a.f.iter().flatten().map(|i| a.v[*i]).collect();
    pts.sort_by(|p, q| p.partial_cmp(q).unwrap());
    pts.dedup();
    for t in &a.f {
        let (p, q, r) = (a.v[t[0]], a.v[t[1]], a.v[t[2]]);
        pts.push([(p[0] + q[0] + r[0]) / 3.0, (p[1] + q[1] + r[1]) / 3.0, (p[2] + q[2] + r[2]) / 3.0]);
    }
    let ds: Vec<f64> = pts.iter().map(|p| grid.nearest(b, *p)).collect();
    let worst = (0..ds.len()).max_by(|i, j| ds[*i].total_cmp(&ds[*j])).unwrap();
    (ds[worst], ds.iter().sum::<f64>() / ds.len() as f64, pts[worst])
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let s = shape(&args[1]);
    match args[0].as_str() {
        "lattice3" | "lattice2" => {
            let n: usize = args[2].parse().unwrap();
            let dims = if args[0] == "lattice3" { 3 } else { 2 };
            let (inside, crossing) = lattice(&s, n, dims);
            println!("fidget lattice{dims} n={n}: {inside} corners inside, {crossing} crossing edges");
        }
        "area2" => {
            let n: usize = args[2].parse().unwrap();
            let mut pts = Vec::with_capacity(n * n);
            for j in 0..n {
                for i in 0..n {
                    pts.push([coord(2 * i + 1, 2 * n), coord(2 * j + 1, 2 * n), 0.0]);
                }
            }
            let inside = eval(&s, &pts).iter().filter(|v| **v < 0.0).count();
            println!("fidget area2 n={n}: {inside} cells inside, area {:.6}", inside as f64 * 4.0 / (n * n) as f64);
        }
        "volume3" => {
            let n: usize = args[2].parse().unwrap();
            let mut inside = 0usize;
            for k in 0..n {
                let mut pts = Vec::with_capacity(n * n);
                for j in 0..n {
                    for i in 0..n {
                        pts.push([coord(2 * i + 1, 2 * n), coord(2 * j + 1, 2 * n), coord(2 * k + 1, 2 * n)]);
                    }
                }
                inside += eval(&s, &pts).iter().filter(|v| **v < 0.0).count();
            }
            println!("fidget volume3 n={n}: {inside} cells inside, volume {:.6}", inside as f64 * 8.0 / (n * n * n) as f64);
        }
        "mesh" => {
            let depth: u8 = args[2].parse().unwrap();
            let settings = Settings { depth, threads: None, cancel: CancelToken::new(), ..Default::default() };
            let b = BoundShape::try_from(s.clone()).unwrap();
            let t = Instant::now();
            let o = Octree::build(&b, &settings).expect("octree");
            let mesh = o.walk_dual();
            let ms = t.elapsed().as_secs_f64() * 1e3;
            let mut out = String::new();
            for v in &mesh.vertices {
                out += &format!("v {} {} {}\n", v.x, v.y, v.z);
            }
            for t in &mesh.triangles {
                out += &format!("f {} {} {}\n", t.x + 1, t.y + 1, t.z + 1);
            }
            std::fs::write(&args[3], out).unwrap();
            println!("fidget mesh depth {depth}: {ms:.1} ms, {} verts, {} tris -> {}", mesh.vertices.len(), mesh.triangles.len(), args[3]);
        }
        "stats" => stats(&s, &args[2], &read_obj(&args[2])),
        "compare" => {
            let a = read_obj(&args[2]);
            let b = read_obj(&args[3]);
            stats(&s, &args[2], &a);
            stats(&s, &args[3], &b);
            let (ab_max, ab_mean, ab_at) = one_sided(&a, &b);
            let (ba_max, ba_mean, ba_at) = one_sided(&b, &a);
            let p = |v: V3| format!("({:.3}, {:.3}, {:.3})", v[0], v[1], v[2]);
            println!("a -> b surface: max {ab_max:.2e} at {} mean {ab_mean:.2e}", p(ab_at));
            println!("b -> a surface: max {ba_max:.2e} at {} mean {ba_mean:.2e}", p(ba_at));
            println!("hausdorff (sampled at vertices and centroids): {:.2e}", ab_max.max(ba_max));
        }
        "contour" => {
            let text = std::fs::read_to_string(&args[2]).unwrap();
            let segs: Vec<[f64; 4]> = text
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| {
                    let p: Vec<f64> = l.split_whitespace().map(|t| t.parse().unwrap()).collect();
                    [p[0], p[1], p[2], p[3]]
                })
                .collect();
            let area: f64 = segs.iter().map(|s| 0.5 * (s[0] * s[3] - s[2] * s[1])).sum();
            let mut pts: Vec<V3> = vec![];
            for g in &segs {
                pts.push([g[0], g[1], 0.0]);
                pts.push([(g[0] + g[2]) / 2.0, (g[1] + g[3]) / 2.0, 0.0]);
            }
            let fv: Vec<f64> = eval(&s, &pts).iter().map(|v| v.abs() as f64).collect();
            let at = |k: usize| fv.iter().skip(k).step_by(2).cloned().fold(0.0, f64::max);
            println!(
                "contour: {} segments, area {area:.6}, |f| max at vertices {:.2e}, at midpoints {:.2e}",
                segs.len(),
                at(0),
                at(1)
            );
        }
        c => panic!("unknown command {c}"),
    }
}
