//! Walk on spheres against answers that are known.
//!
//! Three kinds of oracle:
//!
//! - a formula: the hollow ball (a line in 1/r) and the cube with one
//!   hot face (a series, and 1/6 at the centre by symmetry);
//! - the field of heat sources outside the solid, which is its own
//!   steady state in any solid, CSG or blended;
//! - a finite-difference solve on a lattice, for a painted solid with
//!   no formula.
//!
//! Most tests run the compiled twin, because it is 60 times faster than
//! the interpreter. `the_twin_matches_the_kit` is what lets them speak
//! for the kit: the two give the same mean to the bit.
//!
//! Run with `cargo test --release` (the interpreter is slow in a dev build).

use wos::{Ball, HELD, JACKETED, Lattice, Natives, PROBLEMS, SOLIDS, StarRules, exact, load, pooled, run, star_rules, star_source, twin, twin_with};

/// One query point per problem, well inside its solid.
fn point(which: usize) -> [f64; 3] {
    match which {
        0 => [0.75 * 2.0 / 7.0, 0.75 * 3.0 / 7.0, 0.75 * 6.0 / 7.0],
        1 => [0.3, -0.2, 0.5],
        2 | 8 => [0.1, 0.1, -0.1],
        3 => [-0.55, -0.3, 0.0],
        4 => [0.0, 0.15, 0.1],
        5 => [-0.3, 0.0, 0.0],
        6 => [0.52 * 2.0 / 7.0, 0.52 * 3.0 / 7.0, 0.52 * 6.0 / 7.0],
        9 => [0.1, 0.2, 0.3],
        10 => [0.05, 0.4, 0.0],
        11 => [0.3, 0.2, 0.9],
        12 => [0.1, 0.2, 0.5],
        13 => [0.5, 0.3, 0.4],
        14 => [0.3, -0.2, 0.8],
        15 => [0.5, 0.0, 0.02],
        16 | 17 => [0.2, 0.3, 0.5],
        18 => [0.6, 0.3, 0.05],
        19 => [0.15, -0.05, 0.3],
        20 => [0.1, 0.2, 0.5],
        _ => [0.3, 0.1, 0.0],
    }
}

/// The mean and the standard error of that mean, from independent runs.
fn mean_err(xs: &[f64]) -> (f64, f64) {
    let n = xs.len() as f64;
    let m = xs.iter().sum::<f64>() / n;
    let var = xs.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / (n - 1.0);
    (m, (var / n).sqrt())
}

/// The kit beside the real `sdf-kit`, as a page includes it: it
/// compiles, and every `check` line in it holds.
#[test]
fn the_kit_checks_pass_beside_sdf_kit() {
    let host = include_str!("../../../../host/eval/src/host.lina");
    let img_kit = include_str!("../../../../host/web/games/img.lina");
    // `use "img"` splices the host's scene vocabulary; outside the app,
    // take `enum Img` through the `Draw` pact from host.mim, and the
    // one constructor sdf-kit calls, `raster`, from the img kit
    let from = host.find("\nenum Img {").expect("host.mim has enum Img") + 1;
    let pact = from + host[from..].find("\npact Draw {").expect("host.mim has pact Draw");
    let to = pact + host[pact..].find("\n}\n").expect("pact Draw closes") + 3;
    let raster = img_kit.find("\nfn raster(").expect("img.mimas has fn raster") + 1;
    let raster_end = raster + img_kit[raster..].find("\n}\n").expect("fn raster closes") + 3;
    let img = format!("{}{}", &host[from..to], &img_kit[raster..raster_end]);
    let kit = wos::heat_kit();
    let files = [
        ("img.mim", img.as_str()),
        ("sdf-kit.mim", include_str!("../../../../host/web/lessons/sdf-kit.lina")),
        ("sdf-heat-kit.mim", kit.as_str()),
        ("main.mim", "use \"sdf-heat-kit\";\n"),
    ];
    let mut vm = lina::Vm::compile_files(&files, lina::library::std).unwrap_or_else(|e| panic!("{e:?}"));
    let results = vm.run_tests();
    let heat: Vec<_> = results.iter().filter(|r| !r.passed()).collect();
    assert!(heat.is_empty(), "failing checks: {heat:#?}");
    // sdf-kit has 12 checks and the heat kit 27
    assert!(results.len() >= 39, "only {} checks ran", results.len());
}

/// The staged walk is the kit's walk: one seed, the same mean and the
/// same number of jumps, bit for bit, on every problem.
#[test]
fn the_twin_matches_the_kit() {
    let mut kit = load();
    let natives = Natives::new();
    for which in 0..PROBLEMS.len() {
        let p = point(which);
        let mut t = twin(&mut kit, &natives, which);
        // the blend's jacket (17) is a hundred times the work of the others
        let walks = if which == 17 { 30 } else if which >= HELD { 200 } else { 500 };
        let mine = run(&mut kit, which, p, walks, 7);
        let twins = t.solve(p, walks, 7);
        assert_eq!(mine.t.to_bits(), twins.to_bits(), "{}: kit {} twin {twins}", PROBLEMS[which], mine.t);
        assert_eq!(mine.hops, t.hops(p, walks, 7), "{}: jumps", PROBLEMS[which]);
        assert_eq!(mine.bounces, t.bounces(p, walks, 7), "{}: meetings with the jacket", PROBLEMS[which]);
        assert_eq!(mine.bounces > 0, which >= HELD, "{}: {} meetings with a jacket", PROBLEMS[which], mine.bounces);
        if which >= HELD {
            assert_eq!(mine.lost, t.lost(p, walks, 7), "{}: walks out of jumps", PROBLEMS[which]);
        }
        // only the blend's jacket (17) is known to run walks out of jumps
        assert!(mine.lost == 0 || which == 17, "{}: {} walks ran out of jumps", PROBLEMS[which], mine.lost);
    }
}

/// Oracle 1: the hollow ball. The steady temperature is a straight line
/// in 1/r, and the walk finds it at five radii.
#[test]
fn the_hollow_ball_is_linear_in_one_over_r() {
    let mut kit = load();
    let natives = Natives::new();
    let mut t = twin(&mut kit, &natives, 0);
    let (walks, seeds) = (200_000i64, 4);
    for r in [0.55, 0.65, 0.75, 0.85, 0.95] {
        let p = [r * 2.0 / 7.0, r * 3.0 / 7.0, r * 6.0 / 7.0];
        let truth = exact(&mut kit, 0, p);
        // inner at 1, outer at 0: (1/r - 1/b) / (1/a - 1/b) with a = 1/2, b = 1
        assert!((truth - (1.0 / r - 1.0)).abs() < 1e-12, "r = {r}: the kit's formula gives {truth}");
        let est: Vec<f64> = (0..seeds).map(|i| t.solve(p, walks, 1001 + 1000 * i)).collect();
        let (m, _) = mean_err(&est);
        // each walk reads 1 or 0, so the spread of the mean is known
        let sigma = (truth * (1.0 - truth) / (walks * seeds) as f64).sqrt();
        // 4 sigma, and the bias the stopping distance leaves (about eps / 3)
        assert!((m - truth).abs() < 4.0 * sigma + 1e-4, "r = {r}: walk {m}, exact {truth}, sigma {sigma}");
    }
}

/// The error of the mean falls as 1/√N: a hundred times the walks, a
/// tenth of the error.
#[test]
fn the_error_falls_as_one_over_root_n() {
    let mut kit = load();
    let natives = Natives::new();
    let mut t = twin(&mut kit, &natives, 0);
    let p = point(0);
    let truth = exact(&mut kit, 0, p);
    let rms = |t: &mut wos::Twin, walks: i64| {
        let seeds = 32;
        ((0..seeds).map(|i| (t.solve(p, walks, 1001 + 1000 * i) - truth).powi(2)).sum::<f64>() / seeds as f64).sqrt()
    };
    let (few, many) = (rms(&mut t, 1_000), rms(&mut t, 100_000));
    let sigma = (truth * (1.0 - truth)).sqrt();
    // with 32 seeds the rms itself is good to about one part in eight
    assert!((few / (sigma / 1_000f64.sqrt()) - 1.0).abs() < 0.4, "rms at 1,000 walks: {few}");
    assert!((many / (sigma / 100_000f64.sqrt()) - 1.0).abs() < 0.4, "rms at 100,000 walks: {many}");
    assert!((few / many - 10.0).abs() < 4.0, "ratio {}", few / many);
}

/// Oracle 2: a second solid with mixed surface temperatures. The cube
/// with one hot face is 1/6 at its centre (six such cubes, one for each
/// face, add up to a cube at 1 all over), and the series gives the rest.
#[test]
fn the_cube_with_one_hot_face() {
    let mut kit = load();
    let natives = Natives::new();
    let mut t = twin(&mut kit, &natives, 1);
    let centre = exact(&mut kit, 1, [0.0, 0.0, 0.0]);
    assert!((centre - 1.0 / 6.0).abs() < 1e-9, "the series at the centre: {centre}");
    let (walks, seeds) = (200_000i64, 4);
    for p in [[0.0, 0.0, 0.0], [0.3, -0.2, 0.5], [0.0, 0.0, 0.8], [-0.6, 0.5, -0.4]] {
        let truth = exact(&mut kit, 1, p);
        let est: Vec<f64> = (0..seeds).map(|i| t.solve(p, walks, 1001 + 1000 * i)).collect();
        let (m, _) = mean_err(&est);
        let sigma = (truth * (1.0 - truth) / (walks * seeds) as f64).sqrt();
        assert!((m - truth).abs() < 4.0 * sigma + 1e-4, "{p:?}: walk {m}, exact {truth}, sigma {sigma}");
    }
}

/// Oracle 3: heat sources outside the solid. Their field is the exact
/// steady state inside any solid, so it checks the CSG operators and
/// the blend, where no formula exists.
#[test]
fn sources_outside_a_solid_are_reproduced() {
    let mut kit = load();
    let natives = Natives::new();
    for which in [2usize, 3, 4] {
        let gap = kit.call::<f64>("source_gap", (which as i64,)).unwrap();
        assert!(gap > 0.03, "{}: a source is {gap} from the solid", PROBLEMS[which]);
        // no ball of a walk reaches a source
        let margin = kit.call::<f64>("source_margin", (which as i64, 20_000i64, 3i64)).unwrap();
        assert!(margin >= gap - 1e-9, "{}: a ball comes within {margin} of a source, nearer than the solid ({gap})", PROBLEMS[which]);
        let mut t = twin(&mut kit, &natives, which);
        let p = point(which);
        let truth = exact(&mut kit, which, p);
        let est: Vec<f64> = (0..8).map(|i| t.solve(p, 100_000, 1001 + 1000 * i)).collect();
        let (m, e) = mean_err(&est);
        assert!(e < 5e-4, "{}: spread {e}", PROBLEMS[which]);
        assert!((m - truth).abs() < 5.0 * e, "{}: walk {m} ± {e}, exact {truth}", PROBLEMS[which]);
    }
}

/// The contract. On every solid here, blends included, a jump of the
/// full reported distance lands inside the solid, and the field never
/// changes faster than the point moves.
#[test]
fn no_jump_leaves_the_solid() {
    let mut kit = load();
    for which in 0..SOLIDS {
        let over = kit.call::<f64>("overshoot_of", (which as i64, 20_000i64, 5i64)).unwrap();
        assert!(over <= 1e-12, "{}: a jump landed {over} outside", PROBLEMS[which]);
        let steep = kit.call::<f64>("steepest_of", (which as i64, 20_000i64, 6i64)).unwrap();
        assert!(steep <= 1.0 + 1e-6, "{}: slope {steep}", PROBLEMS[which]);
    }
}

/// The same, where a blend reports much less than the true distance.
/// The pearl's hollow wall is a blend across a gap: near it `sdf` gives
/// about 0.57 of the distance. Reporting too little is safe: the walk
/// still finds the line in 1/r, from the wall the blend made.
#[test]
fn a_blend_that_reports_too_little_is_still_exact() {
    let mut kit = load();
    let natives = Natives::new();
    let wall = kit.call::<f64>("pearl_wall", ()).unwrap();
    assert!(wall > 0.47 && wall < 0.5, "the blend moves the wall in from 0.5: {wall}");
    let gentle = kit.call::<String>("gentlest_of", (6i64, 2_000i64, 7i64)).unwrap();
    let least: f64 = gentle.split_once(' ').unwrap().0.parse().unwrap();
    assert!(least < 0.7, "the pearl's blend was expected to report too little: least slope {least}");
    let mut t = twin(&mut kit, &natives, 6);
    let (walks, seeds) = (200_000i64, 4);
    for r in [0.5, 0.52, 0.6, 0.8] {
        let p = [r * 2.0 / 7.0, r * 3.0 / 7.0, r * 6.0 / 7.0];
        let truth = exact(&mut kit, 6, p);
        assert!((truth - (1.0 / r - 1.0) / (1.0 / wall - 1.0)).abs() < 1e-12);
        let est: Vec<f64> = (0..seeds).map(|i| t.solve(p, walks, 1001 + 1000 * i)).collect();
        let (m, _) = mean_err(&est);
        let sigma = (truth * (1.0 - truth) / (walks * seeds) as f64).sqrt();
        assert!((m - truth).abs() < 4.0 * sigma + 3e-4, "r = {r}: walk {m}, exact {truth}, sigma {sigma}");
    }
}

/// The oracles have teeth, and they differ in what they see.
///
/// A walk that jumps 1.25 times the distance (a field that reports too
/// much) gets the hollow ball wrong by many standard errors: a painted
/// surface sees every jump through a wall. The sources see only a jump
/// that swallows a source, so they need a walk that jumps twice the
/// distance. The polynomial control sees nothing at all: its mean over
/// any sphere is its centre value, in the solid or out.
#[test]
fn a_walk_that_jumps_too_far_is_caught() {
    let mut kit = load();
    let natives = Natives::new();
    let eps = kit.call::<f64>("kit_eps", ()).unwrap();
    let miss = |kit: &mut wos::Kit, which: usize, greed: f64| {
        let mut t = twin_with(kit, &natives, which, greed, eps);
        let p = point(which);
        let truth = exact(kit, which, p);
        let est: Vec<f64> = (0..8).map(|i| t.solve(p, 100_000, 1001 + 1000 * i)).collect();
        let (m, e) = mean_err(&est);
        (m - truth) / e
    };
    for which in [0usize, 2, 6, 8] {
        assert!(miss(&mut kit, which, 1.0).abs() < 5.0, "{}: the honest walk is off", PROBLEMS[which]);
    }
    assert!(miss(&mut kit, 0, 1.25).abs() > 10.0, "the hollow ball does not see a walk that jumps 1.25 times too far");
    assert!(miss(&mut kit, 2, 2.0).abs() > 10.0, "the sources do not see a walk that jumps twice too far");
    assert!(miss(&mut kit, 8, 2.0).abs() < 5.0, "the polynomial was expected to be blind to a greedy walk");
}

/// Oracle 4: the grid. The block with a hot bore has no formula; a
/// finite-difference solve at two spacings, extrapolated to zero
/// spacing, agrees with the walk to the grid's accuracy.
#[test]
fn the_grid_agrees_on_the_bore() {
    let mut kit = load();
    let natives = Natives::new();
    let which = 5;
    let mut t = twin(&mut kit, &natives, which);
    let mut coarse = Lattice::read(&mut kit, which, 32);
    let mut fine = Lattice::read(&mut kit, which, 64);
    coarse.solve(1e-9, 5_000);
    fine.solve(1e-9, 5_000);
    for p in [[-0.3, 0.0, 0.0], [0.2, -0.35, 0.2], [0.6, 0.3, -0.2]] {
        let limit = 2.0 * fine.at(p) - coarse.at(p);
        let est: Vec<f64> = (0..8).map(|i| t.solve(p, 100_000, 1001 + 1000 * i)).collect();
        let (m, e) = mean_err(&est);
        assert!((m - limit).abs() < 0.015 + 4.0 * e, "{p:?}: walk {m} ± {e}, grid {limit} ({} then {})", coarse.at(p), fine.at(p));
    }
}

// ---------- insulated walls: walk on stars ----------

/// The compiled walk on stars of one problem, on `seeds` seeds.
fn stars(kit: &mut wos::Kit, which: usize, rules: StarRules, p: [f64; 3], walks: i64, seeds: usize) -> wos::Pooled {
    pooled(&star_source(kit, which, rules), p, walks, seeds, 1001, 4, false).0
}

/// Every insulated problem agrees with its exact answer: a rod, a cube
/// and a hollow ball cut by an insulated plane, a ball lagged outside or
/// cored inside, a wedge, a slab with five insulated faces, a ball with
/// an insulated plate in it, a union and a blend of balls, three
/// quarters of a cube, and the cored ball with its jacket in two halves.
#[test]
fn an_insulated_solid_agrees_with_its_exact_answer() {
    let mut kit = load();
    let rules = star_rules(&mut kit);
    for which in JACKETED {
        let p = point(which);
        let truth = exact(&mut kit, which, p);
        // the blend's jacket walks on spheres near its fillet: fewer walks
        let (walks, seeds) = if which == 17 { (4_000i64, 4) } else { (100_000, 4) };
        let got = stars(&mut kit, which, rules, p, walks, seeds);
        // one walk reads a value between -1 and 1; its spread is under 0.6
        let sigma = 0.6 / ((walks * seeds as i64) as f64).sqrt();
        assert!((got.t - truth).abs() < 4.0 * sigma + 2e-4, "{}: walk {}, exact {truth}, sigma {sigma}", PROBLEMS[which], got.t);
    }
}

/// The error of the walk on stars falls as 1/√N too: a hundred times
/// the walks, a tenth of the error.
#[test]
fn the_star_error_falls_as_one_over_root_n() {
    let mut kit = load();
    let rules = star_rules(&mut kit);
    let (which, p) = (12, point(12));
    let truth = exact(&mut kit, which, p);
    let src = star_source(&mut kit, which, rules);
    let rms = |walks: i64| {
        let est = pooled(&src, p, walks, 32, 1001, 4, false).1;
        (est.iter().map(|e| (e - truth) * (e - truth)).sum::<f64>() / est.len() as f64).sqrt()
    };
    let (few, many) = (rms(100), rms(10_000));
    assert!((few / many - 10.0).abs() < 4.0, "rms {few} at 100 walks, {many} at 10,000: ratio {}", few / many);
}

/// A ball that is not a star gives a wrong answer, and so does a step
/// off the wall that is too long. Both are far outside the noise on the
/// ball with an insulated hollow, so the tests above can fail.
#[test]
fn a_ball_that_is_not_a_star_is_caught() {
    let mut kit = load();
    let rules = star_rules(&mut kit);
    let (which, p) = (12, point(12));
    let truth = exact(&mut kit, which, p);
    let kept = stars(&mut kit, which, rules, p, 100_000, 4);
    assert!((kept.t - truth).abs() < 0.004, "the kit's rule: walk {}, exact {truth}", kept.t);
    // measured: +0.0246 with no rule, +0.0174 with a step of 0.1
    let any = stars(&mut kit, which, StarRules { ball: Ball::Any, ..rules }, p, 100_000, 4);
    assert!(any.t - truth > 0.015, "no rule: walk {}, exact {truth}", any.t);
    let long = stars(&mut kit, which, StarRules { skin: 0.1, ..rules }, p, 100_000, 4);
    assert!(long.t - truth > 0.010, "a step of 0.1: walk {}, exact {truth}", long.t);
}

/// The star rule, measured on 23 jackets. Within the radius the walk
/// uses, the distance to the first wall never jumps as a ray turns: the
/// walk can see all it can get to. Within the strict radius, no ray
/// that has left the jacket comes back into it. And both rules are
/// needed: with no limit, jackets that are not convex fail both tests.
#[test]
fn the_ball_near_a_jacket_holds_a_star() {
    let mut kit = load();
    let read = |kit: &mut wos::Kit, f: &str, i: i64, rule: i64, n: i64| -> Vec<f64> {
        let text = kit.call::<String>(f, (i, rule, n, 3i64)).unwrap();
        text.split(' ').map(|v| v.parse().unwrap()).collect()
    };
    for i in 0..23 {
        let walk = read(&mut kit, "jumps_of", i, 0, 40);
        assert_eq!(walk[1], 0.0, "jacket {i}: the first wall jumps by {} of the radius", walk[0]);
        let strict = read(&mut kit, "unseen_of", i, 1, 400);
        assert_eq!(strict[0], 0.0, "jacket {i}: a ray comes back in, {} deep ({}% of the rays)", strict[0], strict[1] * 100.0);
        assert!(strict[2] > 0.01, "jacket {i}: the strict radius has a mean of {} only", strict[2]);
    }
    // around a ball, around the part, the ell, around a thin box with
    // and without a hole: not convex
    for i in [3, 15, 20, 21, 22] {
        assert!(read(&mut kit, "unseen_of", i, 2, 400)[1] > 0.02, "jacket {i}: with no limit, too few rays come back in");
        assert!(read(&mut kit, "jumps_of", i, 2, 40)[1] > 0.05, "jacket {i}: with no limit, too few circles have a jump");
    }
    // a box and a ball are convex: nothing is hidden at any radius
    for i in [0, 2] {
        assert_eq!(read(&mut kit, "unseen_of", i, 2, 400)[1], 0.0, "jacket {i} is convex");
        assert_eq!(read(&mut kit, "jumps_of", i, 2, 40)[1], 0.0, "jacket {i} is convex");
    }
    // the walk's radius reaches through a thin box, the strict one does not
    assert!(read(&mut kit, "unseen_of", 21, 0, 2_000)[1] > 0.0, "around a thin box: the walk's radius is the strict one");
}
