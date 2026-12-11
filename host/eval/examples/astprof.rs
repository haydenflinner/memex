//! asteroids profile, `cargo run -p literate-eval --example astprof [frames]`
//!
//! Feeds the shipped page scripted input and reports, per 120-frame
//! block: frame wall cost, prim + squish-mesh volume, live body count
//! (one `squish` prim per `squish::draw`), and (for the steering
//! question) the ship's nose direction read two ways: `dir` style
//! (center → the rest-farthest particle, tracked by index) vs the
//! mesh's principal axis (what the hull looks like). Divergence
//! between them is the visual-vs-thrust mismatch.

use literate_eval::game::{Game, Input, Key};
use literate_eval::DrawPrim;
use std::time::Instant;

fn read_game(name: &str) -> Option<String> {
    std::fs::read_to_string(format!(
        "{}/../web/games/{name}.lina",
        env!("CARGO_MANIFEST_DIR")
    ))
    .ok()
}

struct Mesh {
    pts: Vec<f64>,
}

fn squish_meshes(prims: &[DrawPrim]) -> Vec<(String, Mesh)> {
    prims
        .iter()
        .filter_map(|p| {
            let DrawPrim::Opaque { kind, text } = p else {
                return None;
            };
            if kind != "squish" {
                return None;
            }
            let v: serde_json::Value = serde_json::from_str(text).ok()?;
            let pts: Vec<f64> = v["pts"]
                .as_array()?
                .iter()
                .filter_map(|x| x.as_f64())
                .collect();
            Some((v["name"].as_str()?.to_string(), Mesh { pts }))
        })
        .collect()
}

/// centroid of the flat xy list
fn centroid(pts: &[f64]) -> (f64, f64) {
    let (mut x, mut y) = (0.0, 0.0);
    for c in pts.chunks_exact(2) {
        x += c[0];
        y += c[1];
    }
    let n = (pts.len() / 2).max(1) as f64;
    (x / n, y / n)
}

/// index of the particle farthest from `c`, `squish::dir`'s nose pick
fn farthest(pts: &[f64], c: (f64, f64)) -> usize {
    let mut bi = 0;
    let mut bd = 0.0f64;
    for (i, p) in pts.chunks_exact(2).enumerate() {
        let d = (p[0] - c.0).hypot(p[1] - c.1);
        if d > bd {
            bd = d;
            bi = i;
        }
    }
    bi
}

/// principal axis of the point cloud (mod π). The hull's visual long
/// axis, as opposed to any single vertex
fn pca_axis(pts: &[f64], c: (f64, f64)) -> f64 {
    let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
    for p in pts.chunks_exact(2) {
        let (dx, dy) = (p[0] - c.0, p[1] - c.1);
        sxx += dx * dx;
        syy += dy * dy;
        sxy += dx * dy;
    }
    0.5 * (2.0 * sxy).atan2(sxx - syy)
}

/// smallest angle between directions a (rad) and axis b (rad, mod π)
fn dir_vs_axis(dir: f64, axis: f64) -> f64 {
    let mut d = (dir - axis).abs() % std::f64::consts::PI;
    if d > std::f64::consts::FRAC_PI_2 {
        d = std::f64::consts::PI - d;
    }
    d
}

fn main() {
    let frames: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(2400);
    let own = read_game("asteroids").expect("asteroids.lina");
    let src = literate_eval::splice_includes(&own, |inc| read_game(inc))
        .unwrap_or_else(|m| panic!("missing includes {m:?}"));
    // accessor the probe can `call_str` between frames: live body map
    // size vs the script-side rock list, corpse accounting.
    let src = format!("{src}\nfn zsqcount() -> str {{ f\"{{squish::count()}}\" }}\n");
    let mut g = Game::compile(&src).unwrap();

    // the ship's rest cloud at first sight (com-relative), the basis
    // for both nose reads: `dir` = fitted rotation × rest heading vs
    // the old single-particle track
    let mut rest: Option<Vec<f64>> = None;
    let mut nose0 = (0.0f64, 0.0f64);

    println!("blk  ms/f   max  prims sqKB drawn rocks live  bults wave score minid maxid  fit°   axis°  fitdiv olddiv");
    for blk in 0..frames.div_ceil(120) {
        let t0 = Instant::now();
        let (mut max_ms, mut prims_n, mut sq_bytes, mut sq_prims) =
            (0.0f64, 0usize, 0usize, 0usize);
        let mut ship_probe: Option<(f64, f64, f64, f64)> = None;
        for _ in 0..120 {
            // throttle + constant fire; weave a slow turn through blocks
            // so hits, cuts, and respawns all happen
            let held = match blk % 6 {
                2 | 3 => vec![Key::Space, Key::ArrowUp, Key::ArrowLeft],
                _ => vec![Key::Space, Key::ArrowUp],
            };
            let t = Instant::now();
            let prims = g
                .feed_and_frame(
                    Input {
                        dt: 1.0 / 60.0,
                        held,
                        ..Default::default()
                    },
                    vec![],
                )
                .unwrap_or_else(|e| panic!("frame {}: {e}", blk * 120));
            max_ms = max_ms.max(t.elapsed().as_secs_f64() * 1000.0);
            prims_n += prims.len();
            let meshes = squish_meshes(&prims);
            sq_prims += meshes.len();
            for (name, m) in &meshes {
                sq_bytes += m.pts.len() * 6 + 200; // rough json weight
                if name == "ship" {
                    let c = centroid(&m.pts);
                    // (re)baseline: at spawn the cloud IS the rest pose
                    if rest.as_ref().map_or(true, |r| r.len() != m.pts.len()) {
                        rest = Some(
                            m.pts
                                .chunks_exact(2)
                                .flat_map(|p| [p[0] - c.0, p[1] - c.1])
                                .collect(),
                        );
                        let r = rest.as_ref().unwrap();
                        let ni = farthest(r, (0.0, 0.0));
                        let l = r[ni * 2].hypot(r[ni * 2 + 1]).max(1e-6);
                        nose0 = (r[ni * 2] / l, r[ni * 2 + 1] / l);
                    }
                    let r = rest.as_ref().unwrap();
                    // Procrustes θ rest → current, the new `dir`'s fit
                    let (mut cr, mut dt) = (0.0f64, 0.0f64);
                    for (i, p) in m.pts.chunks_exact(2).enumerate() {
                        let (qx, qy) = (r[i * 2], r[i * 2 + 1]);
                        let (px, py) = (p[0] - c.0, p[1] - c.1);
                        cr += qx * py - qy * px;
                        dt += qx * px + qy * py;
                    }
                    let th = cr.atan2(dt);
                    let (s, co) = th.sin_cos();
                    let fit = (s * nose0.0 + co * nose0.1).atan2(co * nose0.0 - s * nose0.1);
                    // the old read: same tracked particle, live
                    let ni = farthest(r, (0.0, 0.0));
                    let i = ni.min(m.pts.len() / 2 - 1);
                    let old = (m.pts[i * 2 + 1] - c.1).atan2(m.pts[i * 2] - c.0);
                    let axis = pca_axis(&m.pts, c);
                    ship_probe = Some((
                        fit.to_degrees(),
                        axis.to_degrees(),
                        dir_vs_axis(fit, axis).to_degrees(),
                        dir_vs_axis(old, axis).to_degrees(),
                    ));
                }
            }
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.0 / 120.0;
        let s = g.sample(&[
            "count:w.rocks.*.id".into(),
            "count:w.bullets.*".into(),
            "w.wave".into(),
            "w.score".into(),
            "min:w.rocks.*.id".into(),
            "max:w.rocks.*.id".into(),
        ]);
        let live = g.call_str("zsqcount").unwrap_or_else(|| "?".into());
        let (nd, ax, dv, od) = ship_probe.unwrap_or((f64::NAN, f64::NAN, f64::NAN, f64::NAN));
        println!(
            "{:3} {:6.2} {:5.1} {:6.1} {:4.0} {:6.1} {:5.0} {:5} {:5.0} {:4.0} {:5.0} {:5.0} {:5.0} {:6.1} {:6.1} {:6.1} {:6.1}",
            blk * 120,
            ms,
            max_ms,
            prims_n as f64 / 120.0,
            sq_bytes as f64 / 120.0 / 1024.0,
            sq_prims as f64 / 120.0,
            s[0].unwrap_or(-1.0),
            live,
            s[1].unwrap_or(-1.0),
            s[2].unwrap_or(-1.0),
            s[3].unwrap_or(-1.0),
            s[4].unwrap_or(-1.0),
            s[5].unwrap_or(-1.0),
            nd,
            ax,
            dv,
            od,
        );
        // dump the full id list every ~10 blocks, corpse archaeology
        if blk % 10 == 0 {
            if let Some((dump, _)) = g.resolve_for_host("w") {
                let ids: Vec<String> = dump
                    .split("id = ")
                    .skip(1)
                    .filter_map(|t| t.split([',', '}', ']']).next().map(str::to_string))
                    .collect();
                if ids.is_empty() {
                    println!("    w: {}", &dump[..dump.len().min(400)]);
                } else {
                    println!("    ids: {}", ids.join(","));
                }
            }
        }
        if g.finished {
            break;
        }
    }
}
