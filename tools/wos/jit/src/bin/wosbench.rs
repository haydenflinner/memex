//! `wosbench <section> [out-dir]`: the measurements behind
//! docs/devlog/wosthermal-2026-12-01.md, one section a run so that each
//! fits a build-lock hold. Every table prints as Markdown.
//!
//! Sections: `twin`, `converge`, `points`, `eps`, `contract`, `greed`,
//! `speed`, `grid`, `paths`.
//!
//! The sections behind docs/devlog/wosstars-2026-12-01.md (insulated
//! walls, walk on stars): `stars`, `stars-converge`, `stars-skin`,
//! `stars-touch`, `stars-bold`, `stars-bare`, `stars-speed`,
//! `stars-reach`, `stars-fits`, `stars-probe`. The walks run one seed
//! a thread; `WOS_THREADS` sets how many (default 6). `WOS_ONLY=<n>`
//! keeps `stars`, `stars-bold` and `stars-bare` to problem `n`.

use std::time::Instant;

use wos::{
    Ball, HELD, JACKETED, Kit, Lattice, Natives, PROBLEMS, SOLIDS, StarRules, Twin, bare_source, exact, load, pooled, run, star_rules,
    star_source, twin, twin_with,
};

/// Query points of each problem, all well inside its solid.
fn points(which: usize) -> Vec<[f64; 3]> {
    let spoke = |r: f64| [r * 2.0 / 7.0, r * 3.0 / 7.0, r * 6.0 / 7.0];
    match which {
        0 => vec![spoke(0.55), spoke(0.65), spoke(0.75), spoke(0.85), spoke(0.95)],
        1 => vec![[0.0, 0.0, 0.0], [0.3, -0.2, 0.5], [0.0, 0.0, 0.8], [-0.6, 0.5, -0.4]],
        2 => vec![[0.1, 0.1, -0.1], [0.6, 0.1, 0.0], [-0.4, -0.2, 0.0]],
        3 => vec![[0.0, 0.0, 0.0], [-0.3, -0.2, 0.1], [-0.55, -0.3, 0.0]],
        4 => vec![[0.0, 0.0, 0.0], [0.0, 0.15, 0.1], [0.5, 0.1, -0.2]],
        5 => vec![[-0.3, 0.0, 0.0], [0.2, -0.35, 0.2], [0.6, 0.3, -0.2]],
        // the first two are where the blend reports too little
        6 => vec![spoke(0.5), spoke(0.52), spoke(0.6), spoke(0.8)],
        // the first is on the plane of symmetry, where the answer is 1/2
        7 => vec![[0.0, 0.2, 0.1], [0.3, 0.1, 0.0], [-0.5, 0.0, 0.2], [0.05, 0.3, 0.1]],
        // insulated walls. rod: the last point is 0.02 from a side
        9 => vec![[0.1, 0.2, 0.3], [-0.4, 0.3, -0.6], [0.0, 0.48, 0.9]],
        // half-cube: the second point is 0.05 from the insulated plane
        10 => vec![[0.3, -0.2, 0.5], [0.05, 0.4, 0.0], [0.7, 0.6, -0.5]],
        // lagged: the second point is 0.03 from the insulated outside
        11 => vec![spoke(0.75), [0.3, 0.2, 0.9], [0.6, 0.0, -0.1]],
        // cored: the second point is 0.05 from the insulated hollow
        12 => vec![spoke(0.75), [0.1, 0.2, 0.5], [0.0, 0.9, 0.3]],
        13 => vec![[0.5, 0.3, 0.4], [0.2, 0.6, -0.3], [0.52, 0.05, 0.0]],
        14 => vec![[0.0, 0.0, 0.5], [0.3, -0.2, 0.8], [-0.8, 0.4, 0.2]],
        // plate: the second point is 0.02 above the plate, near its rim
        15 => vec![[0.1, 0.1, 0.15], [0.5, 0.0, 0.02], [0.0, 0.0, -0.5]],
        16 => vec![[0.3, 0.1, 0.0], [0.2, 0.3, 0.5], [0.45, 0.2, -0.3]],
        17 => vec![[0.3, 0.1, 0.0], [0.2, 0.3, 0.5]],
        18 => vec![spoke(0.75), [0.6, 0.3, 0.05], [0.1, -0.5, 0.3]],
        // ell: one point in each arm, one in the corner block, and one
        // 0.16 from the edge where the two insulated planes meet. None
        // is on the plane x + y = 0: the cube's answer is the same on
        // both sides of it, so a point there cannot see the star rule
        19 => vec![[0.3, -0.5, 0.2], [-0.4, 0.3, 0.5], [0.2, 0.2, -0.3], [0.15, -0.05, 0.3]],
        // cored-split: the cored ball's points, and one in the band
        // (|z| < 0.1) where the two halves of its jacket overlap
        20 => vec![spoke(0.75), [0.1, 0.2, 0.5], [0.0, 0.9, 0.3], [0.6, 0.2, 0.05]],
        _ => points(2),
    }
}

fn fmt_p(p: [f64; 3]) -> String {
    format!("({:.3}, {:.3}, {:.3})", p[0], p[1], p[2])
}

/// The mean and the standard error of that mean, from independent runs.
fn mean_err(xs: &[f64]) -> (f64, f64) {
    let n = xs.len() as f64;
    let m = xs.iter().sum::<f64>() / n;
    let var = xs.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / (n - 1.0).max(1.0);
    (m, (var / n).sqrt())
}

/// `k` runs of the twin on seeds 1001, 2001, ...
fn runs(t: &mut Twin, p: [f64; 3], walks: i64, k: usize) -> Vec<f64> {
    (0..k).map(|i| t.solve(p, walks, 1001 + 1000 * i as i64)).collect()
}

/// The twin gives the kit's mean, bit for bit.
fn section_twin(kit: &mut Kit, natives: &Natives) {
    println!("| problem | point | walks | kit (interpreter) | twin (wasm) | same bits | wasm bytes |");
    println!("|---|---|---|---|---|---|---|");
    for which in 0..PROBLEMS.len() {
        let mut t = twin(kit, natives, which);
        for p in points(which) {
            // a walk on stars costs the interpreter ten times a walk on spheres
            let walks = if which == 17 { 50 } else if which >= HELD { 300 } else { 2000 };
            let a = kit.call::<f64>("mean", (which as i64, p[0], p[1], p[2], walks, 7i64)).unwrap();
            let b = t.solve(p, walks, 7);
            let mine = run(kit, which, p, walks, 7);
            let same = a.to_bits() == b.to_bits() && mine.hops == t.hops(p, walks, 7) && mine.bounces == t.bounces(p, walks, 7);
            println!(
                "| {} | {} | {walks} | {a} | {b} | {} | {} |",
                PROBLEMS[which],
                fmt_p(p),
                if same { "yes" } else { "NO" },
                t.bytes
            );
        }
    }
}

/// Error against walk count on the hollow ball: the root mean square
/// error of `k` independent estimates, next to the 1/√N law.
fn section_converge(kit: &mut Kit, natives: &Natives) {
    let which = 0;
    let p = points(which)[2];
    let truth = exact(kit, which, p);
    // each walk reads 1 or 0, so one walk's spread is √(T (1 - T))
    let sigma = (truth * (1.0 - truth)).sqrt();
    let mut t = twin(kit, natives, which);
    println!("hollow ball, point {} (r = 0.75), exact T = {truth:.9}, one-walk spread σ = {sigma:.6}\n", fmt_p(p));
    println!("| walks N | seeds | rms error, twin | rms error, kit | σ/√N | twin / law | mean of the twin estimates | its error |");
    println!("|---|---|---|---|---|---|---|---|");
    let mut logs = Vec::new();
    for walks in [100i64, 1_000, 10_000, 100_000, 1_000_000, 10_000_000] {
        // ten million walks a seed is slow: fewer seeds on the last row
        let k = if walks > 1_000_000 { 8 } else { 32 };
        let est = runs(&mut t, p, walks, k);
        let rms = (est.iter().map(|e| (e - truth) * (e - truth)).sum::<f64>() / k as f64).sqrt();
        let kit_rms = if walks <= 10_000 {
            let e: Vec<f64> = (0..k).map(|i| run(kit, which, p, walks, 1001 + 1000 * i as i64).t).collect();
            format!("{:.3e}", (e.iter().map(|e| (e - truth) * (e - truth)).sum::<f64>() / k as f64).sqrt())
        } else {
            "—".into()
        };
        let law = sigma / (walks as f64).sqrt();
        let (m, _) = mean_err(&est);
        println!("| {walks} | {k} | {rms:.3e} | {kit_rms} | {law:.3e} | {:.2} | {m:.7} | {:+.2e} |", rms / law, m - truth);
        logs.push(((walks as f64).ln(), rms.ln()));
    }
    // least-squares slope of log error against log N
    let n = logs.len() as f64;
    let (sx, sy) = logs.iter().fold((0.0, 0.0), |a, l| (a.0 + l.0, a.1 + l.1));
    let (sxx, sxy) = logs.iter().fold((0.0, 0.0), |a, l| (a.0 + l.0 * l.0, a.1 + l.0 * l.1));
    println!("\nfitted slope of log(rms error) against log(N): {:.3} (the law is -0.5)", (n * sxy - sx * sy) / (n * sxx - sx * sx));
}

/// Every problem with a formula, at every query point: the estimate
/// from `k` runs of a million walks, against the exact temperature.
fn section_points(kit: &mut Kit, natives: &Natives) {
    let (walks, k) = (1_000_000i64, 8);
    println!("{k} seeds × {walks} walks a point; the error bar is the standard error over the seeds\n");
    println!("| problem | point | depth | exact | walk on spheres | ± | error | error / ± | hops a walk |");
    println!("|---|---|---|---|---|---|---|---|---|");
    for which in [0usize, 1, 6, 2, 3, 4] {
        if (2..=4).contains(&which) {
            let gap = kit.call::<f64>("source_gap", (which as i64,)).unwrap();
            assert!(gap > 0.0, "{}: a source is inside the solid", PROBLEMS[which]);
            eprintln!("{}: nearest source is {gap:.3} outside the solid", PROBLEMS[which]);
        }
        let mut t = twin(kit, natives, which);
        for p in points(which) {
            let depth = kit.call::<f64>("depth_at", (which as i64, p[0], p[1], p[2])).unwrap();
            let truth = exact(kit, which, p);
            let (m, e) = mean_err(&runs(&mut t, p, walks, k));
            let hops = t.hops(p, 100_000, 1001) as f64 / 1e5;
            println!(
                "| {} | {} | {depth:.3} | {truth:.6} | {m:.6} | {e:.6} | {:+.6} | {:+.1} | {hops:.1} |",
                PROBLEMS[which],
                fmt_p(p),
                m - truth,
                (m - truth) / e
            );
        }
    }
}

/// The stopping distance: the bias it leaves and the jumps it costs.
fn section_eps(kit: &mut Kit, natives: &Natives) {
    let (walks, k) = (1_000_000i64, 8);
    for (which, p) in [(0usize, points(0)[2]), (6, points(6)[1])] {
        let truth = exact(kit, which, p);
        println!("\n{} at {}, exact {truth:.6}, {k} × {walks} walks\n", PROBLEMS[which], fmt_p(p));
        println!("| eps | estimate | ± | error | error / ± | hops a walk |");
        println!("|---|---|---|---|---|---|");
        for eps in [0.1, 0.03, 0.01, 0.001, 0.0001, 0.00001, 0.000001] {
            let mut t = twin_with(kit, natives, which, 1.0, eps);
            let (m, e) = mean_err(&runs(&mut t, p, walks, k));
            let hops = t.hops(p, 100_000, 1001) as f64 / 1e5;
            println!("| {eps} | {m:.6} | {e:.6} | {:+.6} | {:+.1} | {hops:.1} |", m - truth, (m - truth) / e);
        }
    }
}

/// The contract, measured: does a full jump ever land outside, how
/// steep is the field, and how gentle near the surface.
fn section_contract(kit: &mut Kit) {
    println!("| solid | operators | worst overshoot in 200,000 jumps | steepest slope (200,000 steps) | least slope near the surface (20,000 points) | share of them under 0.99 |");
    println!("|---|---|---|---|---|---|");
    let ops = [
        "Cut, Ball",
        "Brick",
        "Union, Inter, Cut, Move, Ball, Brick",
        "Blend, Cut, Move, Ball, Brick",
        "Blend (k = 0.4), Move, Ball",
        "Cut, Move, Ball, Brick",
        "Blend (k = 0.3) across a gap, Cut, Ball",
    ];
    for which in 0..SOLIDS {
        let over = kit.call::<f64>("overshoot_of", (which as i64, 200_000i64, 5i64)).unwrap();
        let steep = kit.call::<f64>("steepest_of", (which as i64, 200_000i64, 6i64)).unwrap();
        let gentle = kit.call::<String>("gentlest_of", (which as i64, 20_000i64, 7i64)).unwrap();
        let (least, share) = gentle.split_once(' ').unwrap();
        let (least, share): (f64, f64) = (least.parse().unwrap(), share.parse().unwrap());
        println!("| {} | {} | {over:.2e} | {steep:.6} | {least:.4} | {:.1}% |", PROBLEMS[which], ops[which], share * 100.0);
    }
}

/// What a field that reports too much costs: each jump scaled by
/// `greed`, as if `sdf` returned `greed` times the true distance.
fn section_greed(kit: &mut Kit, natives: &Natives) {
    let (walks, k) = (1_000_000i64, 4);
    let eps = kit.call::<f64>("kit_eps", ()).unwrap();
    for (which, p) in [(0usize, points(0)[2]), (6, points(6)[1]), (2, points(2)[0]), (4, points(4)[0]), (8, points(8)[0])] {
        let truth = exact(kit, which, p);
        println!("\n{} at {}, exact {truth:.6}, {k} × {walks} walks\n", PROBLEMS[which], fmt_p(p));
        println!("| distance reported / true | estimate | ± | error | error / ± |");
        println!("|---|---|---|---|---|");
        for greed in [1.0, 1.01, 1.05, 1.1, 1.25, 1.5, 2.0] {
            let mut t = twin_with(kit, natives, which, greed, eps);
            let (m, e) = mean_err(&runs(&mut t, p, walks, k));
            println!("| {greed} | {m:.6} | {e:.6} | {:+.6} | {:+.1} |", m - truth, (m - truth) / e);
        }
    }
}

/// Walks a second: the kit in the interpreter and the twin as wasm.
fn section_speed(kit: &mut Kit, natives: &Natives) {
    println!("| problem | point | hops a walk | kit, interpreter: walks/s | hops/s | twin, wasm: walks/s | hops/s | speedup |");
    println!("|---|---|---|---|---|---|---|---|");
    for which in 0..SOLIDS {
        let p = points(which)[0];
        let mut t = twin(kit, natives, which);
        // warm both
        run(kit, which, p, 500, 1);
        t.solve(p, 20_000, 1);
        let mut best_kit = f64::MAX;
        let kit_walks = 20_000i64;
        let mut hops = 0;
        for rep in 0..3 {
            let at = Instant::now();
            hops = run(kit, which, p, kit_walks, 11 + rep).hops;
            best_kit = best_kit.min(at.elapsed().as_secs_f64());
        }
        let per_walk = hops as f64 / kit_walks as f64;
        let twin_walks = 2_000_000i64;
        let mut best_twin = f64::MAX;
        for rep in 0..3 {
            let at = Instant::now();
            t.solve(p, twin_walks, 11 + rep);
            best_twin = best_twin.min(at.elapsed().as_secs_f64());
        }
        let twin_hops = t.hops(p, twin_walks, 13) as f64 / twin_walks as f64;
        let (kw, tw) = (kit_walks as f64 / best_kit, twin_walks as f64 / best_twin);
        println!(
            "| {} | {} | {per_walk:.1} | {kw:.0} | {:.0} | {tw:.0} | {:.0} | {:.0}× |",
            PROBLEMS[which],
            fmt_p(p),
            kw * per_walk,
            tw * twin_hops,
            tw / kw
        );
    }
}

/// The two painted solids with no formula: a finite-difference solve
/// on a lattice is the second oracle.
fn section_grid(kit: &mut Kit, natives: &Natives) {
    let (walks, k) = (1_000_000i64, 8);
    for which in [5usize, 7] {
        let mut t = twin(kit, natives, which);
        let mut grids = Vec::new();
        println!("\n{}\n", PROBLEMS[which]);
        for n in [32usize, 64, 128, 256] {
            let at = Instant::now();
            let mut g = Lattice::read(kit, which, n);
            let read = at.elapsed().as_secs_f64();
            let at = Instant::now();
            g.solve(1e-10, 20_000);
            println!("lattice n = {n}: read in {read:.1} s (interpreter), solved in {:.1} s, {} sweeps", at.elapsed().as_secs_f64(), g.sweeps);
            grids.push(g);
        }
        println!("\n| point | grid n = 32 | n = 64 | n = 128 | n = 256 | extrapolated | walk on spheres | ± | walk - n = 256 | walk - extrapolated |");
        println!("|---|---|---|---|---|---|---|---|---|---|");
        for p in points(which) {
            let v: Vec<f64> = grids.iter().map(|g| g.at(p)).collect();
            // first-order in the spacing: the limit is 2 v(h/2) - v(h)
            let limit = 2.0 * v[3] - v[2];
            let (m, e) = mean_err(&runs(&mut t, p, walks, k));
            println!("| {} | {:.5} | {:.5} | {:.5} | {:.5} | {limit:.5} | {m:.5} | {e:.5} | {:+.5} | {:+.5} |", fmt_p(p), v[0], v[1], v[2], v[3], m - v[3], m - limit);
        }
    }
}

/// Whole walks, written as data for a later drawing.
fn section_paths(kit: &mut Kit, out: &str) {
    std::fs::create_dir_all(out).unwrap();
    println!("| file | problem | from | walks | rows |");
    println!("|---|---|---|---|---|");
    for which in 0..SOLIDS {
        let p = points(which)[0];
        let n = 64i64;
        let text = kit.call::<String>("paths", (which as i64, p[0], p[1], p[2], n, 3i64)).unwrap();
        let path = format!("{out}/paths-{}.txt", PROBLEMS[which]);
        std::fs::write(&path, &text).unwrap();
        println!("| {path} | {} | {} | {n} | {} |", PROBLEMS[which], fmt_p(p), text.lines().count() - 1);
    }
}

// ---------- insulated walls: walk on stars ----------

fn threads() -> usize {
    std::env::var("WOS_THREADS").ok().and_then(|v| v.parse().ok()).unwrap_or(6)
}

/// `WOS_ONLY=<problem number>` keeps a section to one problem.
fn wanted(which: usize) -> bool {
    std::env::var("WOS_ONLY").ok().and_then(|v| v.parse::<usize>().ok()).is_none_or(|only| only == which)
}

/// Seeds and walks a seed for one problem. The blend's jacket falls
/// back to a plain walk on spheres near its fillet, at 100 times the cost.
fn budget(which: usize) -> (usize, i64) {
    if which == 17 { (16, 25_000) } else { (16, 500_000) }
}

/// The blend's walks are long: the kit's 10,000 jumps cut some short.
/// The experiments on it give a walk a million.
fn roomy(which: usize, rules: StarRules) -> StarRules {
    if which == 17 { StarRules { max_hops: 1_000_000, ..rules } } else { rules }
}

/// Every insulated problem at every query point, against its exact answer.
fn section_stars(kit: &mut Kit) {
    let rules = star_rules(kit);
    println!("eps {}, skin {}, touch {}; the error bar is the standard error over the seeds\n", rules.eps, rules.skin, rules.touch);
    println!("| problem | point | depth | star radius | walks | exact | walk on stars | ± | error | error / ± | hops a walk | bounces a walk | walks out of jumps |");
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    // the blend twice: with the kit's 10,000 jumps, then with a million
    for (which, rules) in JACKETED.map(|w| (w, rules)).chain([(17, roomy(17, rules))]) {
        if !wanted(which) {
            continue;
        }
        let src = star_source(kit, which, rules);
        let (seeds, walks) = budget(which);
        for p in points(which) {
            let depth = kit.call::<f64>("depth_at", (which as i64, p[0], p[1], p[2])).unwrap();
            assert!(depth > 0.0, "{} {}: outside the solid", PROBLEMS[which], fmt_p(p));
            let star = kit.call::<f64>("star_at", (which as i64, p[0], p[1], p[2])).unwrap();
            let star = if star > 1e29 { "any".to_string() } else { format!("{star:.3}") };
            let truth = exact(kit, which, p);
            let (r, _) = pooled(&src, p, walks, seeds, 1001, threads(), true);
            println!(
                "| {}{} | {} | {depth:.3} | {star} | {seeds} × {walks} | {truth:.6} | {:.6} | {:.6} | {:+.6} | {:+.1} | {:.1} | {:.1} | {:.3}% |",
                PROBLEMS[which],
                if rules.max_hops > 10_000 { ", a million jumps" } else { "" },
                fmt_p(p),
                r.t,
                r.err,
                r.t - truth,
                (r.t - truth) / r.err,
                r.hops,
                r.bounces,
                r.lost * 100.0
            );
        }
    }
}

/// Error against walk count on two insulated problems: the root mean
/// square error of independent estimates, next to the 1/√N law.
fn section_stars_converge(kit: &mut Kit) {
    let rules = star_rules(kit);
    for (which, point) in [(12usize, 0usize), (14, 1)] {
        let p = points(which)[point];
        let truth = exact(kit, which, p);
        let src = star_source(kit, which, rules);
        // one walk's spread, from the kit's own error bar in the interpreter
        let own = run(kit, which, p, 20_000, 77);
        let sigma = own.err * (20_000f64).sqrt();
        println!("\n{} at {}, exact T = {truth:.9}, one-walk spread σ = {sigma:.4} (the kit's error bar on 20,000 walks, times √20,000)\n", PROBLEMS[which], fmt_p(p));
        println!("| walks N | seeds | rms error | σ/√N | measured / law | mean of the estimates | its error | its error / its ± |");
        println!("|---|---|---|---|---|---|---|---|");
        let mut logs = Vec::new();
        for walks in [100i64, 1_000, 10_000, 100_000, 1_000_000, 10_000_000] {
            let k = if walks > 1_000_000 { 12 } else { 36 };
            let (r, est) = pooled(&src, p, walks, k, 1001, threads(), false);
            let rms = (est.iter().map(|e| (e - truth) * (e - truth)).sum::<f64>() / k as f64).sqrt();
            let law = sigma / (walks as f64).sqrt();
            println!("| {walks} | {k} | {rms:.3e} | {law:.3e} | {:.2} | {:.7} | {:+.2e} | {:+.1} |", rms / law, r.t, r.t - truth, (r.t - truth) / r.err);
            logs.push(((walks as f64).ln(), rms.ln()));
        }
        let n = logs.len() as f64;
        let (sx, sy) = logs.iter().fold((0.0, 0.0), |a, l| (a.0 + l.0, a.1 + l.1));
        let (sxx, sxy) = logs.iter().fold((0.0, 0.0), |a, l| (a.0 + l.0 * l.0, a.1 + l.0 * l.1));
        println!("\nfitted slope of log(rms error) against log(N): {:.3} (the law is -0.5)", (n * sxy - sx * sy) / (n * sxx - sx * sx));
    }
}

/// One row of a distance experiment: the estimate with other rules.
fn star_row(kit: &mut Kit, which: usize, p: [f64; 3], rules: StarRules, label: String, seeds: usize, walks: i64) {
    let truth = exact(kit, which, p);
    let src = star_source(kit, which, rules);
    let (r, _) = pooled(&src, p, walks, seeds, 1001, threads(), true);
    println!("| {label} | {:.6} | {:.6} | {:+.6} | {:+.1} | {:.1} | {:.1} |", r.t, r.err, r.t - truth, (r.t - truth) / r.err, r.hops, r.bounces);
}

/// The step off an insulated wall: the bias it leaves and what it costs.
fn section_stars_skin(kit: &mut Kit) {
    let rules = star_rules(kit);
    for (which, point) in [(12usize, 1usize), (11, 1), (14, 1), (13, 0), (17, 0)] {
        let p = points(which)[point];
        let (seeds, walks) = budget(which);
        println!("\n{} at {}, exact {:.6}, {seeds} × {walks} walks, touch {}\n", PROBLEMS[which], fmt_p(p), exact(kit, which, p), rules.touch);
        println!("| skin | estimate | ± | error | error / ± | hops a walk | bounces a walk |");
        println!("|---|---|---|---|---|---|---|");
        for skin in [0.1, 0.03, 0.01, 0.003, 0.001, 0.0003, 0.0001] {
            star_row(kit, which, p, StarRules { skin, ..roomy(which, rules) }, format!("{skin}"), seeds, walks);
        }
    }
}

/// A ball that fits, in place of a star: walk on spheres with a
/// reflecting skin. This is what the kit does near a blend's fillet,
/// run here on problems that can see its error.
fn section_stars_fits(kit: &mut Kit) {
    let rules = StarRules { max_hops: 1_000_000, ball: Ball::Fits, ..star_rules(kit) };
    let (seeds, walks) = (16, 100_000);
    for (which, point) in [(12usize, 1usize), (11, 1), (14, 1)] {
        let p = points(which)[point];
        println!("\n{} at {}, exact {:.6}, {seeds} × {walks} walks, a ball that fits, a million jumps\n", PROBLEMS[which], fmt_p(p), exact(kit, which, p));
        println!("| skin | estimate | ± | error | error / ± | hops a walk | bounces a walk |");
        println!("|---|---|---|---|---|---|---|");
        // the slab's walks are the longest (five insulated faces): at a
        // skin of 0.003 one takes 20,000 jumps, so its rows stop at 0.01
        let skins: &[f64] = if which == 14 { &[0.1, 0.03, 0.01] } else { &[0.1, 0.03, 0.01, 0.003, 0.001] };
        for &skin in skins {
            star_row(kit, which, p, StarRules { skin, ..rules }, format!("{skin}"), seeds, walks);
        }
    }
}

/// How near an insulated wall counts as on it.
fn section_stars_touch(kit: &mut Kit) {
    let rules = star_rules(kit);
    for (which, point) in [(12usize, 1usize), (14, 1)] {
        let p = points(which)[point];
        let (seeds, walks) = budget(which);
        println!("\n{} at {}, exact {:.6}, {seeds} × {walks} walks, skin {}\n", PROBLEMS[which], fmt_p(p), exact(kit, which, p), rules.skin);
        println!("| touch | estimate | ± | error | error / ± | hops a walk | bounces a walk |");
        println!("|---|---|---|---|---|---|---|");
        for touch in [0.0005, 0.0001, 0.00001, 0.000001, 0.0000001, 0.00000001] {
            star_row(kit, which, p, StarRules { touch, ..rules }, format!("{touch}"), seeds, walks);
        }
    }
}

/// The star rule turned off: the ball is kept clear of the held surface
/// only, so near a wall that bulges into the solid it holds points the
/// centre cannot see.
fn section_stars_bold(kit: &mut Kit) {
    let rules = star_rules(kit);
    println!("| problem | point | jacket | exact | with the star rule | error / ± | without it | ± | error | error / ± |");
    println!("|---|---|---|---|---|---|---|---|---|---|");
    let jackets = [
        "convex",
        "convex",
        "convex",
        "a ball's outside",
        "a hollow ball",
        "convex",
        "a plate's outside",
        "two balls joined",
        "a blend",
        "convex",
        "two half-spaces joined",
        "a ball's outside, as two halves joined",
    ];
    for which in JACKETED {
        if which == 17 || !wanted(which) {
            continue;
        }
        let (seeds, walks) = budget(which);
        // the second point of each problem; the ell's last, near its edge
        let at = if which == 19 { 3 } else { 1 };
        for p in points(which).into_iter().skip(at).take(1) {
            let truth = exact(kit, which, p);
            let (a, _) = pooled(&star_source(kit, which, rules), p, walks, seeds, 1001, threads(), false);
            let (b, _) = pooled(&star_source(kit, which, StarRules { ball: Ball::Any, ..rules }), p, walks, seeds, 1001, threads(), false);
            println!(
                "| {} | {} | {} | {truth:.6} | {:.6} | {:+.1} | {:.6} | {:.6} | {:+.6} | {:+.1} |",
                PROBLEMS[which],
                fmt_p(p),
                jackets[which - JACKETED.start],
                a.t,
                (a.t - truth) / a.err,
                b.t,
                b.err,
                b.t - truth,
                (b.t - truth) / b.err
            );
        }
    }
}

/// The jacket left out: the same body and surface, walked on spheres.
/// A problem whose answer does not change cannot tell that its wall is there.
fn section_stars_bare(kit: &mut Kit) {
    println!("| problem | point | exact, with the wall | walk on spheres, the wall left out | ± | difference | difference / ± |");
    println!("|---|---|---|---|---|---|---|");
    for which in JACKETED {
        if !wanted(which) {
            continue;
        }
        let src = bare_source(kit, which);
        let p = points(which)[0];
        let truth = exact(kit, which, p);
        let (r, _) = pooled(&src, p, 250_000, 16, 1001, threads(), false);
        println!("| {} | {} | {truth:.6} | {:.6} | {:.6} | {:+.6} | {:+.1} |", PROBLEMS[which], fmt_p(p), r.t, r.err, r.t - truth, (r.t - truth) / r.err);
    }
}

/// Walks a second on the insulated problems: the kit in the interpreter
/// and the twin as wasm, one thread each.
fn section_stars_speed(kit: &mut Kit, natives: &Natives) {
    println!("| problem | point | hops a walk | bounces a walk | kit, interpreter: walks/s | twin, wasm: walks/s | speedup |");
    println!("|---|---|---|---|---|---|---|");
    for which in JACKETED {
        let p = points(which)[0];
        let mut t = twin(kit, natives, which);
        let (kit_walks, twin_walks) = if which == 17 { (60i64, 4_000i64) } else { (1_500, 200_000) };
        run(kit, which, p, 20, 1);
        t.solve(p, twin_walks / 10, 1);
        let (mut best_kit, mut best_twin) = (f64::MAX, f64::MAX);
        let mut mine = run(kit, which, p, 1, 1);
        for rep in 0..3 {
            let at = Instant::now();
            mine = run(kit, which, p, kit_walks, 11 + rep);
            best_kit = best_kit.min(at.elapsed().as_secs_f64());
            let at = Instant::now();
            t.solve(p, twin_walks, 11 + rep);
            best_twin = best_twin.min(at.elapsed().as_secs_f64());
        }
        let (kw, tw) = (kit_walks as f64 / best_kit, twin_walks as f64 / best_twin);
        println!(
            "| {} | {} | {:.1} | {:.1} | {kw:.0} | {tw:.0} | {:.0}× |",
            PROBLEMS[which],
            fmt_p(p),
            mine.hops as f64 / kit_walks as f64,
            mine.bounces as f64 / kit_walks as f64,
            tw / kw
        );
    }
}

/// One insulated problem and point again, on other seeds:
/// `stars-probe <problem> <point> <seeds> <walks> <first seed>`.
fn section_stars_probe(kit: &mut Kit, a: &[String]) {
    let n = |i: usize| a[i].parse::<i64>().expect("a number");
    let (which, point, k, walks, first) = (n(0) as usize, n(1) as usize, n(2) as usize, n(3), n(4));
    let p = points(which)[point];
    let truth = exact(kit, which, p);
    // `WOS_SKIN` and `WOS_MAX_HOPS` replace the kit's values for this run
    let env = |name: &str| std::env::var(name).ok();
    let mut rules = star_rules(kit);
    if let Some(v) = env("WOS_SKIN") {
        rules.skin = v.parse().expect("WOS_SKIN is a number");
    }
    if let Some(v) = env("WOS_MAX_HOPS") {
        rules.max_hops = v.parse().expect("WOS_MAX_HOPS is a number");
    }
    let (r, _) = pooled(&star_source(kit, which, rules), p, walks, k, first, threads(), true);
    println!(
        "| {} | {} | skin {}, {} jumps | {k} × {walks}, from seed {first} | {truth:.6} | {:.6} | {:.6} | {:+.6} | {:+.1} | {:.1} | {:.3}% |",
        PROBLEMS[which],
        fmt_p(p),
        rules.skin,
        rules.max_hops,
        r.t,
        r.err,
        r.t - truth,
        (r.t - truth) / r.err,
        r.hops,
        r.lost * 100.0
    );
}

/// The jackets `star` is measured on (`star_case` in `study.mim`).
const STAR_CASES: [&str; 23] = [
    "rod: a box",
    "half-cube: a half-space",
    "lagged: a ball",
    "cored: around a ball",
    "wedge: a hollow ball",
    "slab: a box",
    "plate: around a plate with no thickness",
    "twin-balls: a union of balls",
    "peanut-z: a blend of balls",
    "half-shell: a half-space",
    "part (Union, Inter, Cut, Move)",
    "demo (Blend, Cut, Move)",
    "peanut (Blend)",
    "bore (Cut, Move)",
    "pearl (Blend of two parts that do not touch, Cut)",
    "around part",
    "around demo",
    "around peanut",
    "around bore",
    "around pearl",
    "ell: a union of half-spaces",
    "around a thin box",
    "around a thin box with a hole",
];

/// The star rule, measured two ways on each jacket. `jumps`: turning a
/// ray round a circle, does the distance to the first wall ever jump
/// (the rule the walk needs). `unseen`: does a ray that has left the
/// jacket ever come back into it (the strict rule that two joined parts
/// need of each other).
fn section_stars_reach(kit: &mut Kit) {
    // with no rule the rays are long and the jumps many: fewer circles
    let (circles, free_circles, rays) = (300i64, 60i64, 3_000i64);
    // `WOS_CASE=<n>` runs one jacket, with no heading
    let only = std::env::var("WOS_CASE").ok().and_then(|v| v.parse::<usize>().ok());
    if only.is_none() {
        println!("{circles} circles of 240 directions and {rays} rays a jacket, each to the radius `star` gives (at most 2)\n");
        println!("| jacket | mean radius | circles with a jump | largest jump | strict radius: rays that come back in | no rule (radius 2): circles with a jump | rays that come back in |");
        println!("|---|---|---|---|---|---|---|");
    }
    for (i, name) in STAR_CASES.iter().enumerate() {
        if only.is_some_and(|o| o != i) {
            continue;
        }
        let read = |kit: &mut Kit, f: &str, rule: i64, n: i64| -> Vec<f64> {
            let text = kit.call::<String>(f, (i as i64, rule, n, 5i64)).unwrap();
            text.split(' ').map(|v| v.parse().unwrap()).collect()
        };
        let (walk, strict, free) = (read(kit, "jumps_of", 0, circles), read(kit, "unseen_of", 1, rays), read(kit, "jumps_of", 2, free_circles));
        let (reach, loose) = (read(kit, "unseen_of", 0, rays), read(kit, "unseen_of", 2, rays));
        println!(
            "| {name} | {:.3} | {:.0} | {:.1e} | {:.0} | {:.1}% | {:.1}% |",
            reach[2],
            walk[1] * circles as f64,
            walk[0],
            strict[1] * rays as f64,
            free[1] * 100.0,
            loose[1] * 100.0
        );
        if reach[1] > 0.0 {
            eprintln!("{name}: with the walk's radius {:.0} rays come back in, {:.3} deep (behind a thin wall)", reach[1] * rays as f64, reach[0]);
        }
    }
}

/// One problem and point again, on other seeds: `probe <problem> <point> <seeds> <walks> <first seed>`.
fn section_probe(kit: &mut Kit, natives: &Natives, a: &[String]) {
    let n = |i: usize| a[i].parse::<i64>().expect("a number");
    let (which, point, k, walks, first) = (n(0) as usize, n(1) as usize, n(2) as usize, n(3), n(4));
    let p = points(which)[point];
    let truth = exact(kit, which, p);
    // a sixth argument swaps the walk's first Lehmer generator for
    // another (48271 mod 2³¹ - 1): the same problem on other numbers
    let other = a.len() > 5;
    let mut t = if other {
        let eps = kit.call::<f64>("kit_eps", ()).unwrap();
        let src = kit.call::<String>("program_of", (which as i64, 1.0f64, eps)).unwrap();
        let swapped = src
            .replace("* 40014) mod 2147483563", "* 48271) mod 2147483647")
            .replace("k += 2147483562", "k += 2147483646")
            .replace("/ 2147483563.0", "/ 2147483647.0");
        assert!(swapped != src);
        Twin::build(&swapped, natives).unwrap()
    } else {
        twin(kit, natives, which)
    };
    let est: Vec<f64> = (0..k).map(|i| t.solve(p, walks, first + 7919 * i as i64)).collect();
    let (m, e) = mean_err(&est);
    println!(
        "| {} | {} | {} | {k} × {walks} | {truth:.6} | {m:.6} | {e:.6} | {:+.6} | {:+.1} |",
        PROBLEMS[which],
        fmt_p(p),
        if other { "other generator" } else { "kit's generator" },
        m - truth,
        (m - truth) / e
    );
    if (2..=4).contains(&which) {
        let margin = kit.call::<f64>("source_margin", (which as i64, 1_000_000i64, first)).unwrap();
        let gap = kit.call::<f64>("source_gap", (which as i64,)).unwrap();
        println!("least margin of a ball from a source, 1,000,000 points: {margin:.6} (the nearest source is {gap:.6} outside)");
    }
}

fn main() {
    let mut a = std::env::args().skip(1);
    let section = a.next().expect("usage: wosbench <section> [out-dir]");
    let out = a.next().unwrap_or_else(|| "../out".into());
    let at = Instant::now();
    let mut kit = load();
    let natives = Natives::new();
    eprintln!("kit loaded in {:.0} ms", at.elapsed().as_secs_f64() * 1e3);
    let at = Instant::now();
    match section.as_str() {
        "twin" => section_twin(&mut kit, &natives),
        "converge" => section_converge(&mut kit, &natives),
        "points" => section_points(&mut kit, &natives),
        "eps" => section_eps(&mut kit, &natives),
        "contract" => section_contract(&mut kit),
        "greed" => section_greed(&mut kit, &natives),
        "speed" => section_speed(&mut kit, &natives),
        "grid" => section_grid(&mut kit, &natives),
        "paths" => section_paths(&mut kit, &out),
        "probe" => section_probe(&mut kit, &natives, &std::env::args().skip(2).collect::<Vec<_>>()),
        "stars" => section_stars(&mut kit),
        "stars-converge" => section_stars_converge(&mut kit),
        "stars-skin" => section_stars_skin(&mut kit),
        "stars-touch" => section_stars_touch(&mut kit),
        "stars-bold" => section_stars_bold(&mut kit),
        "stars-bare" => section_stars_bare(&mut kit),
        "stars-speed" => section_stars_speed(&mut kit, &natives),
        "stars-reach" => section_stars_reach(&mut kit),
        "stars-fits" => section_stars_fits(&mut kit),
        "stars-probe" => section_stars_probe(&mut kit, &std::env::args().skip(2).collect::<Vec<_>>()),
        other => panic!("no section {other}"),
    }
    eprintln!("{section}: {:.1} s", at.elapsed().as_secs_f64());
}
