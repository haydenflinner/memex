//! `racer ladder`. Grow the track until each solver breaks.
//! `racer solve`. Print one track, its best tape, and stats.
//! `racer sense`. Solve, then show which ticks of the lap matter.
//! `racer ppo`. Train a PPO driver on the Rapier car.

use racer::course;
use racer::env::End;
use racer::fuzz::Fuzz;
use racer::plan::{self, Plan, Style};
use racer::ppo::{Config, Noise, Ppo};
use racer::rapier::Rapier;
use racer::search::{self, Budget, Outcome, Run, Solver};
use racer::sense::{regret, sensitivity, sparkline};
use racer::sim::Step;
use racer::sim::{replay, Pac, Physics, Vector};
use racer::track::{Spec, Track};
use std::process::exit;
use std::time::Instant;

struct Args {
    cmd: String,
    physics: String,
    solvers: Vec<Solver>,
    scale: u32,
    max_scale: u32,
    seed: u64,
    budget: Budget,
    horizon: usize,
    rewind: usize,
    seg: usize,
    ppo: Config,
    ppo_iters: Option<usize>,
    /// `viz`: also write a `use "racer-viz-data"` Mimas page here
    /// (e.g. --mimas ../web/games/racer-viz-data.mimas).
    mimas: Option<String>,
    track: Option<String>,
    holdout: Option<String>,
    patience: usize,
    frames: u32,
    drag: f32,
    engine: f32,
    /// --car july: run everything on the car-july joints rig instead of
    /// the raycast-controller car (training physics = deployment physics).
    car: String,
    wv: f64,
    plan: Plan,
    guide: Option<Solver>,
    /// --dump PATH: write the best analog tape (steer,pedal per line).
    /// --tape PATH: read one back (used by polish as the CEM seed).
    tape_path: Option<String>,
    dump_path: Option<String>,
    /// --save PATH / --load PATH: persist or resume a trained policy.
    save_path: Option<String>,
    load_path: Option<String>,
    /// --spec-iters N: on `routes`, train a per-corridor specialist for
    /// N iters (cached under --nets DIR); 0 reuses cached nets only.
    spec_iters: usize,
    /// --nets DIR: specialist net cache (default `nets/`).
    nets: String,
    /// --viz 1: `ladder` also exports ghost traces (every rung's
    /// track + each solver's lap line) to racer-ladder-<physics>.json/.html
    /// (and the --mimas page when given).
    viz: bool,
    /// --runup N: sector probes spawn N shared cells before the branch
    /// so corridor entry speed is part of the measurement.
    runup: usize,
    /// --retrain 1: ignore cached nets and train specialists fresh.
    retrain: bool,
}

fn parse_solver(s: &str) -> Solver {
    match s {
        "bfs" => Solver::Bfs,
        "astar" => Solver::AStar,
        "hybrid" => Solver::Hybrid,
        _ if s.starts_with("dur") => match s.strip_prefix("dur").and_then(|w| w.parse().ok()) {
            Some(w) => Solver::DurBeam(w),
            _ => die(&format!("unknown solver {s:?}")),
        },
        _ => match s.strip_prefix("beam").and_then(|w| w.parse().ok()) {
            Some(w) => Solver::Beam(w),
            None => die(&format!("unknown solver {s:?}")),
        },
    }
}

fn die(msg: &str) -> ! {
    eprintln!("racer: {msg}\n\nusage: racer (ladder|solve|sense|repair|retro|fuzz|ppo|adapt|vbeam|mtrain|polish|cem|mppi|viz|routes) [--physics pac|vector|rapier|all|a,b] [--car ray|july] [--solver bfs,astar,hybrid,beam256] [--scale N] [--max-scale N] [--seed N] [--states N] [--ms N] [--horizon N] [--iters N] [--envs N] [--hold 0|1] [--noise white|pink] [--smooth JERK,SNAP,CRACKLE] [--lr F] [--critic-lr F] [--delay N] [--tick F] [--anneal 0|1] [--patience N] [--norm 0|1] [--ret-norm 0|1] [--grad-clip F] [--rnd W] [--prio A] [--kl F] [--kl-lr F] [--epochs N] [--minibatch N] [--frames N] [--drag F] [--engine F] [--bc N] [--backplay 0|1] [--wv F] [--tape PATH] [--dump PATH] [--track name[,name...]] [--holdout name] [--pop N] [--elite N] [--temp F] [--shift N] [--rho F] [--sigma F] [--polish N] [--eps F] [--windows N] [--guide beamN] [--ppo-iters N] [--spec-iters N] [--nets DIR] [--runup N] [--retrain 0|1] [--save PATH] [--load PATH] [--mimas path] [--viz 0|1]

  tracks: NAME or NAME:corridor (e.g. routes:jump — the masked corridor track).
  ppo --load resumes a saved policy; --save writes weights + meta sidecar.
  routes: --spec-iters trains one specialist net per corridor (cached in --nets);
  probes spawn --runup cells upstream of the branch so entry speed counts.
  mtrain trains one policy across all courses except --track (the holdout), then zero-shots it.
  --car july swaps the raycast car for the car-july joints rig (120 Hz, real
  wall colliders, pits/ramps as physical geometry) on the 2m-cell analog.");
    exit(2)
}

fn args() -> Args {
    let mut it = std::env::args().skip(1);
    let cmd = it.next().unwrap_or_else(|| die("missing command"));
    let mut a = Args {
        cmd,
        physics: "all".into(),
        solvers: vec![
            Solver::Bfs,
            Solver::AStar,
            Solver::Beam(256),
            Solver::Beam(4096),
        ],
        scale: 2,
        max_scale: 40,
        seed: 1,
        budget: Budget::default(),
        horizon: 10,
        rewind: 8,
        seg: 8,
        ppo: Config::default(),
        ppo_iters: None,
        mimas: None,
        track: None,
        holdout: None,
        patience: 0,
        frames: 6,
        drag: 0.35,
        engine: 60.0,
        car: "ray".into(),
        wv: 1.0,
        plan: Plan::default(),
        guide: None,
        tape_path: None,
        dump_path: None,
        save_path: None,
        load_path: None,
        spec_iters: 0,
        nets: "nets".into(),
        viz: false,
        runup: 8,
        retrain: false,
    };
    while let Some(flag) = it.next() {
        let val = it
            .next()
            .unwrap_or_else(|| die(&format!("{flag} needs a value")));
        let num = || {
            val.parse::<u64>()
                .unwrap_or_else(|_| die(&format!("{flag}: not a number")))
        };
        match flag.as_str() {
            "--physics" => a.physics = val.clone(),
            "--solver" => a.solvers = val.split(',').map(parse_solver).collect(),
            "--scale" => a.scale = num() as u32,
            "--max-scale" => a.max_scale = num() as u32,
            "--seed" => a.seed = num(),
            "--states" => a.budget.max_states = num() as usize,
            "--ms" => a.budget.max_ms = num() as u128,
            "--horizon" => {
                a.horizon = num() as usize;
                a.plan.horizon = a.horizon;
            }
            "--rewind" => a.rewind = num() as usize,
            "--seg" => a.seg = num().max(2) as usize,
            "--iters" => {
                a.ppo.iters = num() as usize;
                a.plan.iters = a.ppo.iters;
            }
            "--ppo-iters" => a.ppo_iters = Some(num() as usize),
            "--mimas" => a.mimas = Some(val.clone()),
            "--epochs" => a.ppo.epochs = num() as usize,
            "--minibatch" => a.ppo.minibatch = num() as usize,
            "--envs" => a.ppo.envs = num() as usize,
            "--lr" => a.ppo.lr = val.parse().unwrap_or_else(|_| die("--lr: number")),
            "--critic-lr" => {
                a.ppo.critic_lr = val.parse().unwrap_or_else(|_| die("--critic-lr: number"))
            }
            "--delay" => a.ppo.delay = num() as usize,
            "--tick" => a.ppo.tick_cost = val.parse().unwrap_or_else(|_| die("--tick: number")),
            "--anneal" => a.ppo.anneal = num() != 0,
            "--patience" => a.patience = num() as usize,
            "--norm" => a.ppo.norm = num() != 0,
            "--ret-norm" => a.ppo.ret_norm = num() != 0,
            "--grad-clip" => {
                a.ppo.grad_clip = val.parse().unwrap_or_else(|_| die("--grad-clip: number"))
            }
            "--rnd" => a.ppo.rnd = val.parse().unwrap_or_else(|_| die("--rnd: number")),
            "--prio" => a.ppo.prio = val.parse().unwrap_or_else(|_| die("--prio: number")),
            "--kl" => a.ppo.kl = val.parse().unwrap_or_else(|_| die("--kl: number")),
            "--bc" => a.ppo.bc = num() as usize,
            "--backplay" => a.ppo.backplay = num() != 0,
            "--kl-lr" => a.ppo.kl_lr = val.parse().unwrap_or_else(|_| die("--kl-lr: number")),
            "--wv" => a.wv = val.parse().unwrap_or_else(|_| die("--wv: number")),
            "--frames" => {
                a.frames = num().max(1) as u32;
                a.ppo.frames = a.frames;
                a.plan.frames = a.frames;
            }
            "--drag" => {
                a.drag = val.parse().unwrap_or_else(|_| die("--drag: number"));
                a.ppo.drag = a.drag;
                a.plan.drag = a.drag;
            }
            "--engine" => {
                a.engine = val.parse().unwrap_or_else(|_| die("--engine: number"));
                a.ppo.engine = a.engine;
            }
            "--car" => {
                a.car = val.clone();
                let july = a.car == "july";
                a.ppo.july = july;
                a.plan.july = july;
            }
            "--pop" => a.plan.pop = num() as usize,
            "--elite" => a.plan.elite = num() as usize,
            "--temp" => a.plan.temp = val.parse().unwrap_or_else(|_| die("--temp: number")),
            "--shift" => a.plan.shift = num() as usize,
            "--rho" => a.plan.rho = val.parse().unwrap_or_else(|_| die("--rho: number")),
            "--sigma" => a.plan.sigma = val.parse().unwrap_or_else(|_| die("--sigma: number")),
            "--polish" => a.plan.polish = num() as usize,
            "--eps" => a.plan.eps = val.parse().unwrap_or_else(|_| die("--eps: number")),
            "--windows" => a.plan.max_windows = num() as usize,
            "--holdout" => a.holdout = Some(val.clone()),
            "--guide" => a.guide = Some(parse_solver(&val)),
            "--hold" => a.ppo.hold = num() != 0,
            "--noise" => {
                a.ppo.noise = match val.as_str() {
                    "white" => Noise::White,
                    "pink" => Noise::Pink,
                    _ => die("--noise: white|pink"),
                }
            }
            "--smooth" => {
                let w: Vec<f32> = val
                    .split(',')
                    .map(|x| x.parse().unwrap_or_else(|_| die("--smooth: numbers")))
                    .collect();
                for (k, v) in w.into_iter().take(3).enumerate() {
                    a.ppo.smooth[k] = v;
                }
            }
            "--track" => a.track = Some(val.clone()),
            "--tape" => a.tape_path = Some(val.clone()),
            "--dump" => a.dump_path = Some(val.clone()),
            "--save" => a.save_path = Some(val.clone()),
            "--load" => a.load_path = Some(val.clone()),
            "--spec-iters" => a.spec_iters = num() as usize,
            "--nets" => a.nets = val.clone(),
            "--runup" => a.runup = num() as usize,
            "--retrain" => a.retrain = num() != 0,
            "--viz" => a.viz = num() != 0,
            _ => die(&format!("unknown flag {flag}")),
        }
    }
    a
}

fn cell(run: &Run) -> String {
    match &run.outcome {
        Outcome::Solved { tape, optimal } => format!(
            "{}{} ({:.0}ms, {}k st)",
            tape.len(),
            if *optimal { "" } else { "~" },
            run.stats.ms,
            run.stats.states / 1000
        ),
        Outcome::NoPath => "no path".into(),
        Outcome::OutOfBudget => format!(
            "BROKE ({:.0}ms, {}k st)",
            run.stats.ms,
            run.stats.states / 1000
        ),
    }
}

fn named_track(name: &str) -> Track {
    // `routes:jump` style names resolve to the corridor's masked track
    if let Some((base, label)) = name.split_once(':') {
        let t = named_track(base);
        return racer::route::corridor_track(&t, label)
            .map(|c| c.track)
            .unwrap_or_else(|| die(&format!("{base}: no corridor {label:?}")));
    }
    course::build_named(name)
        .unwrap_or_else(|| die(&format!("--track: one of {:?}", course::NAMES)))
        .unwrap_or_else(|e| die(&e))
}

/// `--track a,b,c` → one track per name; no flag → one generated loop.
fn tracks(a: &Args) -> Vec<Track> {
    match &a.track {
        Some(list) => list.split(',').map(named_track).collect(),
        None => vec![Track::generate(Spec::new(a.scale, a.seed))],
    }
}

fn track(a: &Args) -> Track {
    tracks(a).remove(0)
}

fn ladder<P: Physics>(
    p: &P,
    a: &Args,
    vts: &mut Vec<VizTrack>,
    tv: &mut Vec<(String, Track)>,
) {
    println!(
        "\n### {} (seed {}, budget {}k states / {}s)\n",
        p.name(),
        a.seed,
        a.budget.max_states / 1000,
        a.budget.max_ms / 1000
    );
    let heads: Vec<String> = a.solvers.iter().map(Solver::label).collect();
    println!("| scale | road cells | {} |", heads.join(" | "));
    println!("|---|---|{}", "---|".repeat(heads.len()));
    let mut alive = vec![true; a.solvers.len()];
    // Each rung becomes a viewer track, each solver's lap a ghost,
    // failed runs keep their end label with an empty line. `vts`/`tv`
    // collect across physics so --mimas emits one merged page.
    for scale in 0..=a.max_scale {
        if !alive.iter().any(|&x| x) {
            break;
        }
        let t = Track::generate(Spec::new(scale, a.seed));
        let name = format!("{} s{scale}", p.name());
        let mut vt = VizTrack {
            name: name.clone(),
            cell: p.cell_m(),
            w: t.w,
            h: t.h,
            grid: t.ascii().lines().map(|l| l.trim_end().to_string()).collect(),
            runs: vec![],
        };
        let mut row = vec![];
        for (k, s) in a.solvers.iter().enumerate() {
            if !alive[k] {
                row.push("—".to_string());
                continue;
            }
            let run = s.run(p, &t, a.budget);
            if let Outcome::Solved { tape, .. } = &run.outcome {
                if let Err(e) = replay(p, &t, tape) {
                    panic!(
                        "{} {} scale {scale}: tape does not replay: {e}",
                        p.name(),
                        s.label()
                    );
                }
                vt.runs.push(VizRun {
                    solver: s.label(),
                    end: "Some(Finish)".into(),
                    ticks: tape.len() as u32,
                    poses: ghost(p, &t, tape),
                });
            } else {
                alive[k] = false;
                vt.runs.push(VizRun {
                    solver: s.label(),
                    end: format!("{:?}", run.outcome),
                    ticks: 0,
                    poses: vec![],
                });
            }
            row.push(cell(&run));
        }
        println!("| {scale} | {} | {} |", t.road_cells(), row.join(" | "));
        vts.push(vt);
        tv.push((name, t));
    }
}

fn solve<P: Physics>(p: &P, a: &Args) {
    let t = track(a);
    print!("{}", t.ascii());
    for s in &a.solvers {
        let run = s.run(p, &t, a.budget);
        let tape: String = match &run.outcome {
            Outcome::Solved { tape, .. } => tape.iter().map(|&i| p.input_char(i)).collect(),
            _ => String::new(),
        };
        println!("{} {}: {} {}", p.name(), s.label(), cell(&run), tape);
    }
}

fn sense<P: Physics>(p: &P, a: &Args) {
    let t = track(a);
    print!("{}", t.ascii());
    let s = a.solvers[0];
    let run = s.run(p, &t, a.budget);
    let Outcome::Solved { tape, .. } = &run.outcome else {
        die(&format!("{} {}: {}", p.name(), s.label(), cell(&run)))
    };
    let ticks = sensitivity(p, &t, tape, a.horizon);
    let chars: String = tape.iter().map(|&i| p.input_char(i)).collect();
    println!(
        "{} {}: {} horizon {}\ntape  |{chars}|\nsense |{}|",
        p.name(),
        s.label(),
        cell(&run),
        a.horizon,
        sparkline(&ticks)
    );
    let reg = regret(p, &t, tape, a.horizon, 32);
    let marks: String = reg
        .iter()
        .map(|alts| {
            let lost = alts.iter().filter(|r| r.is_none()).count();
            let worst = alts.iter().flatten().max().copied().unwrap_or(0);
            match (lost, worst) {
                (0, 0) => ' ',
                (0, 1) => '.',
                (0, _) => ':',
                (l, _) if l * 2 < alts.len() => '+',
                _ => '#',
            }
        })
        .collect();
    println!("regret|{marks}|  (' ' any input recovers, '.'/':' ≤1/2+ ticks lost, '+' some unrecoverable, '#' most)");
    for (k, (x, r)) in ticks.iter().zip(&reg).enumerate() {
        let r: String = r
            .iter()
            .map(|c| match c {
                None => 'X',
                Some(c) => char::from_digit((*c).min(9), 10).unwrap(),
            })
            .collect();
        println!(
            "{k:4} {} crash {}/{} drift {:6.2} regret {r}",
            p.input_char(x.input),
            x.crashed,
            x.tried,
            x.drift
        );
    }
}

/// Trains on one generated track, printing a row per iteration; the
/// best greedy lap's analog tape is replayed before it's reported.
/// Seed tape for behavior cloning: beam-solve the track, convert the
/// discrete tape to analog controls.
fn seed_tape(r: &Rapier, t: &Track, a: &Args) -> Vec<[f32; 2]> {
    match Solver::Beam(512).run(r, t, a.budget).outcome {
        Outcome::Solved { tape, .. } => racer::fuzz::analog(&tape),
        out => die(&format!("no beam lap for --bc: {out:?}")),
    }
}

fn ppo(a: &Args) {
    let ts = tracks(a);
    let t = ts[0].clone();
    print!("{}", t.ascii());
    if ts.len() > 1 {
        println!("generalist: training one policy on {} tracks", ts.len());
    }
    let mut cfg = a.ppo.clone();
    cfg.seed = a.seed;
    // room for a lap at a quarter cell per tick
    cfg.max_ticks = cfg
        .max_ticks
        .max(4 * t.dist_to_finish()[t.idx(t.start.0, t.start.1)]);
    println!("{cfg:?}\n\n| iter | ticks | secs | episodes | finish% | return | greedy | best | roll/upd/eval s |\n|---|---|---|---|---|---|---|---|---|");
    let mut p = match &a.load_path {
        Some(path) => Ppo::load(std::path::Path::new(path), &ts, cfg.clone())
            .unwrap_or_else(|e| die(&format!("--load: {e}"))),
        None => Ppo::new_multi(&ts, cfg.clone()).unwrap_or_else(|e| die(&e.to_string())),
    };
    if a.load_path.is_some() {
        println!("loaded policy from {}", a.load_path.as_deref().unwrap());
    }
    if cfg.bc > 0 {
        let tape = seed_tape(&rp(a), &t, a);
        p.bc(&tape, cfg.bc).unwrap_or_else(|e| die(&e.to_string()));
        println!("bc: {} tape ticks, {} epochs fit", tape.len(), cfg.bc);
    }
    let (t0, mut steps) = (Instant::now(), 0);
    let (mut best, mut since) = (None, 0);
    for i in 0..cfg.iters {
        let r = p
            .iterate(i, t0, &mut steps)
            .unwrap_or_else(|e| die(&e.to_string()));
        if r.best != best {
            (best, since) = (r.best, 0);
        } else if best.is_some() {
            since += 1;
        }
        let extra = if r.greedies.len() > 1 {
            format!(
                " — all: {}",
                r.greedies
                    .iter()
                    .zip(&r.bests)
                    .map(|(g, b)| format!("{:?}{}@{}", g.0, g.1, b.map_or("-".into(), |x| x.to_string())))
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        } else {
            String::new()
        };
        println!(
            "| {} | {} | {:.0} | {} | {:.0} | {:.1} | {:?} {} | {} | {:.2}/{:.2}/{:.2} |{}",
            r.iter,
            r.steps,
            r.secs,
            r.episodes,
            100.0 * r.finish_rate,
            r.mean_return,
            r.greedy.0,
            r.greedy.1,
            r.best.map_or("-".into(), |b| b.to_string()),
            r.split[0],
            r.split[1],
            r.split[2],
            extra
        );
        if a.patience > 0 && since >= a.patience {
            println!(
                "plateau: best unchanged for {since} iters, stopping after {steps} steps / {:.0}s",
                r.secs
            );
            break;
        }
    }
    if let Some(name) = &a.holdout {
        let ht = named_track(name);
        let lap = p.greedy_on(&ht).unwrap_or_else(|e| die(&e.to_string()));
        println!(
            "holdout {name}: greedy {:?} in {} ticks (never trained on it)",
            lap.end, lap.ticks
        );
    }
    if let Some(path) = &a.save_path {
        p.save(std::path::Path::new(path))
            .unwrap_or_else(|e| die(&format!("--save: {e}")));
        println!("saved policy to {path}");
    }
    if let Some(b) = &p.best {
        let (end, ticks) = racer::ppo::replay_with(&rp(a), &t, cfg.max_ticks, &b.tape);
        println!("best lap {} ticks, replay {end:?} {ticks}", b.ticks);
        if let Some(path) = &a.dump_path {
            let text = b
                .tape
                .iter()
                .map(|u| format!("{},{}", u[0], u[1]))
                .collect::<Vec<_>>()
                .join("\n");
            std::fs::write(path, text + "\n").unwrap_or_else(|e| die(&format!("--dump: {e}")));
        }
        let glyph = |v: f32| b" .:-=+*#%@"[((v.clamp(0.0, 1.0)) * 9.0).round() as usize] as char;
        let d: Vec<f32> = std::iter::once(&[0.0, 0.0])
            .chain(&b.tape)
            .zip(&b.tape)
            .map(|(p, a)| (a[0] - p[0]).abs().max((a[1] - p[1]).abs()))
            .collect();
        let bar =
            |f: &dyn Fn(&[f32; 2]) -> f32| b.tape.iter().map(|a| glyph(f(a))).collect::<String>();
        println!("left  |{}|", bar(&|a| a[0]));
        println!("right |{}|", bar(&|a| -a[0]));
        println!("gas   |{}|", bar(&|a| a[1]));
        println!("brake |{}|", bar(&|a| -a[1]));
        println!(
            "|Δu|  |{}|",
            d.iter().map(|&v| glyph(v / 2.0)).collect::<String>()
        );
        let quiet = d.iter().filter(|&&v| v < 0.05).count();
        let [d1, d2, d3] = racer::ppo::roughness(&b.tape);
        println!(
            "mean |Δu| {d1:.3} |Δ²u| {d2:.3} |Δ³u| {d3:.3} per tick, {quiet}/{} ticks with max |Δu| < 0.05",
            d.len()
        );
    }
}

/// Which corridor a lap transited on the `routes` circuit,
/// histogram the zone ids under its pose trace.
fn route_of(t: &Track, pts: &[[f32; 4]]) -> &'static str {
    let mut hits = [0usize; 4];
    for p in pts {
        let z = t.zone(p[0].floor() as i32, p[1].floor() as i32) as usize;
        if z < hits.len() {
            hits[z] += 1;
        }
    }
    match hits[1..].iter().enumerate().max_by_key(|&(_, n)| n) {
        Some((i, n)) if *n > 4 => ["jump", "chicane", "loop"][i],
        _ => "—",
    }
}

/// `racer routes`. The multi-route circuit: which corridor each
/// solver takes, how fast its lap is, and at what search cost.
/// `--spec-iters N` trains (or `--nets DIR` reuses) one specialist
/// policy per corridor. The "drive each route a few laps" probe,
/// and tier-1 then ranks on the admissible physics bound plus the
/// specialist's greedy lap instead of a junction-mouth CEM probe.
fn routes_cmd(a: &Args) {
    let t = named_track("routes");
    print!("{}", t.ascii());
    let r = rp(a);
    let mut cfg = a.plan.clone();
    cfg.seed = a.seed;
    let report = |name: &str, tape: &[[f32; 2]], cost: String| {
        let (pts, end, ticks) = plan::trace(&r, &t, tape);
        println!(
            "| {name} | {} | {end:?} {ticks} | {cost} |",
            route_of(&t, &pts)
        );
    };
    // ---- TAMP discrete layer: skeletons over the route graph ----
    let g = racer::route::route_graph(&t);
    let nets = std::path::Path::new(&a.nets);
    let mut pcfg = a.ppo.clone();
    pcfg.seed = a.seed;
    pcfg.iters = a.spec_iters;
    struct Row {
        cor: racer::route::Corridor,
        bound: u32,
        spec: Option<Ppo>,
        lap: Option<racer::ppo::Lap>,
        probe: String,
        probe_score: f32,
        verdict: String,
    }
    let mut rows: Vec<Row> = vec![];
    let mut probe_cfg = cfg.clone();
    probe_cfg.max_windows = 8;
    probe_cfg.iters = 4;
    probe_cfg.pop = 64;
    probe_cfg.polish = 0;
    for cor in racer::route::corridors(&t, 8) {
        if cor.dist == u32::MAX {
            rows.push(Row {
                cor,
                bound: u32::MAX,
                spec: None,
                lap: None,
                probe: "—".into(),
                probe_score: f32::MIN,
                verdict: "killed (geometric)".into(),
            });
            continue;
        }
        let bound = r.lower_bound(cor.dist, &r.start(&cor.track));
        // specialist: cached net under --nets, else train --spec-iters
        let file = nets.join(format!(
            "routes-{}.safetensors",
            cor.label
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect::<String>()
        ));
        let mut spec = (!a.retrain && file.exists()).then(|| {
            Ppo::load(&file, std::slice::from_ref(&cor.track), pcfg.clone())
                .unwrap_or_else(|e| die(&format!("{}: {e}", file.display())))
        });
        if spec.is_none() && a.spec_iters > 0 {
            let mut c = pcfg.clone();
            c.max_ticks = c.max_ticks.max(4 * cor.dist);
            let mut p = Ppo::new(&cor.track, c).unwrap_or_else(|e| die(&e.to_string()));
            let (t0, mut steps) = (Instant::now(), 0);
            for i in 0..a.spec_iters {
                p.iterate(i, t0, &mut steps)
                    .unwrap_or_else(|e| die(&e.to_string()));
            }
            p.save(&file)
                .unwrap_or_else(|e| die(&format!("{}: {e}", file.display())));
            spec = Some(p);
        }
        let lap = spec.as_ref().and_then(|p| p.greedy_on(&cor.track).ok());
        let (probe, probe_score) = match &lap {
            Some(l) => (
                format!("spec {:?} {}", l.end, l.ticks),
                match l.end {
                    End::Finish => -(l.ticks as f32),
                    _ => f32::MIN,
                },
            ),
            None => {
                // sector probe: spawn --runup cells upstream of the
                // branch so entry speed is measured, and score to the
                // finish so merge exit speed counts too
                let res = match racer::route::approach_pose(&t, &g, &cor.skel, a.runup) {
                    Some((px, py, h)) => {
                        let j = r.start_at(&cor.track, (px, py), h);
                        plan::plan_from(Style::Cem, &probe_cfg, &cor.track, &j, &[])
                    }
                    None => plan::plan_guided(Style::Cem, &probe_cfg, &cor.track, &[]),
                };
                (
                    format!("cem {:.1} ({}k ro)", res.score, res.rollouts / 1000),
                    res.score,
                )
            }
        };
        rows.push(Row {
            cor,
            bound,
            spec,
            lap,
            probe,
            probe_score,
            verdict: String::new(),
        });
    }
    // Verdicts: a corridor whose admissible bound already exceeds a lap
    // we can drive can never win, cut it outright. Successive halving
    // (ranked by achieved lap, else bound) culls the rest.
    let best_lap = rows
        .iter()
        .filter_map(|r| r.lap.as_ref())
        .filter(|l| l.end == End::Finish)
        .map(|l| l.ticks)
        .min();
    let mut order: Vec<usize> = (0..rows.len())
        .filter(|&i| rows[i].bound != u32::MAX)
        .collect();
    // rank on the best evidence of speed: a finished specialist lap
    // beats any probe estimate; laps rank by ticks, probes by score.
    // The bound stays the admissibility cut only.
    order.sort_by(|&i, &j| {
        let lap = |r: &Row| r.lap.as_ref().filter(|l| l.end == End::Finish).map(|l| l.ticks);
        match (lap(&rows[i]), lap(&rows[j])) {
            (Some(a), Some(b)) => a.cmp(&b),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => rows[j].probe_score.total_cmp(&rows[i].probe_score),
        }
    });
    let mut kept: Vec<usize> = vec![];
    for &i in &order {
        if best_lap.is_some_and(|ba| rows[i].bound > ba) {
            rows[i].verdict = "killed (bound>lap)".into();
        } else {
            kept.push(i);
        }
    }
    let keep_n = (kept.len() + 1) / 2;
    for (k, &i) in kept.iter().enumerate() {
        rows[i].verdict = if k < keep_n {
            "solve".into()
        } else {
            "killed (halving)".into()
        };
    }
    println!("\n| skeleton | dist | bound | probe | verdict |\n|---|---|---|---|---|");
    for r in &rows {
        if r.cor.dist == u32::MAX {
            println!("| {} | — | — | — | {} |", r.cor.label, r.verdict);
        } else {
            println!(
                "| {} | {} | {} | {} | {} |",
                r.cor.label, r.cor.dist, r.bound, r.probe, r.verdict
            );
        }
    }
    println!("\n| solver | route | lap | cost |\n|---|---|---|---|");
    // ---- the specialists' own laps, replayed on the unmasked track ----
    for r in &rows {
        if let Some(l) = &r.lap {
            report(
                &format!("spec[{}]", r.cor.label),
                &l.tape,
                "greedy net".into(),
            );
        }
    }
    // ---- tier-2 solve: full-budget CEM per survivor, seeded with the
    // specialist's best tape when we have one ----
    let mut guide = vec![];
    let mut best_ticks = u32::MAX;
    for &i in kept.iter().take(keep_n) {
        let row = &rows[i];
        let seed_tape = row
            .spec
            .as_ref()
            .and_then(|p| p.best.as_ref())
            .map(|b| b.tape.as_slice())
            .or(row.lap.as_ref().map(|l| l.tape.as_slice()))
            .unwrap_or(&[]);
        let res = plan::plan_guided(Style::Cem, &cfg, &row.cor.track, seed_tape);
        let (pts, end, ticks) = plan::trace(&r, &row.cor.track, &res.tape);
        println!(
            "| cem[{}] | {} | {end:?} {ticks} | {}k rollouts, {:.0}ms |",
            row.cor.label,
            route_of(&row.cor.track, &pts),
            res.rollouts / 1000,
            res.ms
        );
        if matches!(end, Some(End::Finish)) && ticks < best_ticks {
            best_ticks = ticks;
            guide = res.tape;
        }
    }
    // ---- mixed-mode baselines on the unmasked track ----
    for w in [128, 512] {
        let run = Solver::Beam(w).run(&r, &t, a.budget);
        match &run.outcome {
            Outcome::Solved { tape, .. } => {
                let at = racer::fuzz::analog(tape);
                if w == 512 {
                    guide = at.clone();
                }
                report(
                    &format!("beam{w}"),
                    &at,
                    format!("{}k st, {:.0}ms", run.stats.states / 1000, run.stats.ms),
                );
            }
            out => println!(
                "| beam{w} | — | {out:?} | {}k st, {:.0}ms |",
                run.stats.states / 1000,
                run.stats.ms
            ),
        }
    }
    if let Some(iters) = a.ppo_iters {
        let mut pc = a.ppo.clone();
        pc.seed = a.seed;
        pc.iters = iters;
        pc.max_ticks = pc
            .max_ticks
            .max(4 * t.dist_to_finish()[t.idx(t.start.0, t.start.1)]);
        let mut p = Ppo::new_multi(&[t.clone()], pc).unwrap_or_else(|e| die(&e.to_string()));
        let (t0, mut steps) = (Instant::now(), 0);
        for i in 0..iters {
            p.iterate(i, t0, &mut steps)
                .unwrap_or_else(|e| die(&e.to_string()));
        }
        match &p.best {
            Some(b) => {
                if guide.is_empty() {
                    guide = b.tape.clone();
                }
                report("ppo", &b.tape, format!("{iters} iters, {steps} steps"))
            }
            None => println!("| ppo | — | no greedy lap | {iters} iters, {steps} steps |"),
        }
    }
    for style in [Style::Cem, Style::Mppi] {
        let name = format!("{style:?}").to_lowercase();
        for (g, label) in [(&[][..], ""), (&guide[..], "+guide")] {
            if g.is_empty() && !label.is_empty() {
                continue;
            }
            let res = plan::plan_guided(style, &cfg, &t, g);
            report(
                &format!("{name}{label}"),
                &res.tape,
                format!("{}k rollouts, {:.0}ms", res.rollouts / 1000, res.ms),
            );
        }
    }
}

/// `racer cem|mppi`. Receding-horizon sampled planner on the Rapier
/// car, with finite-difference gradient polish of the committed tape.
fn plan_cmd(style: Style, a: &Args) {
    for t in tracks(a) {
        print!("{}", t.ascii());
        let mut cfg = a.plan.clone();
        cfg.seed = a.seed;
        let guide = guide_tape(a, &cfg, &t);
        let res = plan::plan_guided(style, &cfg, &t, &guide);
        let (end, ticks) =
            racer::ppo::replay_with(&cfg.rapier(), &t, res.tape.len() as u32 + 64, &res.tape);
        println!(
            "{style:?}: {:?} after {} ticks ({} windows, {}k rollouts, {:.0}ms, score {:.1}); replay {:?} {}",
            res.end,
            res.ticks,
            res.windows,
            res.rollouts / 1000,
            res.ms,
            res.score,
            end,
            ticks
        );
    }
}

/// `--guide beamN` → the coarse line CEM/MPPI refine (empty without).
fn guide_tape(a: &Args, cfg: &Plan, t: &Track) -> Vec<[f32; 2]> {
    match a.guide {
        Some(s) => match s.run(&cfg.rapier(), t, a.budget).outcome {
            Outcome::Solved { tape, .. } => racer::fuzz::analog(&tape),
            out => die(&format!("--guide: no lap: {out:?}")),
        },
        None => vec![],
    }
}

/// `racer viz`. Race beam/CEM/MPPI (and a short PPO if --iters>0)
/// on each --track, dump their ghost traces to racer-viz.json plus a
/// self-contained racer-viz.html: every solver overlaid on one track
/// (Trackmania-style ghosts) and a per-solver grid, with a track picker.
struct VizRun {
    solver: String,
    end: String,
    ticks: u32,
    poses: Vec<[f32; 4]>,
}
struct VizTrack {
    name: String,
    cell: f32,
    w: i32,
    h: i32,
    grid: Vec<String>,
    runs: Vec<VizRun>,
}

fn viz(a: &Args) {
    let mut cfg = a.plan.clone();
    cfg.seed = a.seed;
    let names: Vec<String> = match &a.track {
        Some(l) => l.split(',').map(|s| s.to_string()).collect(),
        None => vec!["gen".into()],
    };
    let tv: Vec<(String, Track)> = names.iter().cloned().zip(tracks(a)).collect();
    let mut vts: Vec<VizTrack> = vec![];
    for (name, t) in &tv {
        let mut runs: Vec<(String, Vec<[f32; 2]>)> = vec![];
        let mut guide = vec![];
        if let Outcome::Solved { tape, .. } = Solver::Beam(512).run(&cfg.rapier(), &t, a.budget).outcome
        {
            guide = racer::fuzz::analog(&tape);
            runs.push(("beam512".into(), guide.clone()));
        }
        for (label, style) in [("cem", Style::Cem), ("mppi", Style::Mppi)] {
            let res = plan::plan_guided(style, &cfg, &t, &guide);
            runs.push((label.into(), res.tape));
        }
        if let Some(ppo_iters) = a.ppo_iters {
            let mut pc = a.ppo.clone();
            pc.seed = a.seed;
            pc.iters = ppo_iters;
            pc.max_ticks = pc.max_ticks.max(4 * t.dist_to_finish()[t.idx(t.start.0, t.start.1)]);
            let mut p = Ppo::new(&t, pc).unwrap_or_else(|e| die(&e.to_string()));
            let (t0, mut steps) = (Instant::now(), 0);
            for i in 0..ppo_iters {
                p.iterate(i, t0, &mut steps).unwrap_or_else(|e| die(&e.to_string()));
            }
            if let Some(b) = &p.best {
                runs.push(("ppo".into(), b.tape.clone()));
            }
        }
        // cached corridor specialists (--nets DIR) ghost their own
        // lines, the routes run's drivers, replayed on the full track
        if !t.zones.is_empty() {
            let nets = std::path::Path::new(&a.nets);
            for cor in racer::route::corridors(&t, 8) {
                if cor.dist == u32::MAX {
                    continue;
                }
                let file = nets.join(format!("{name}-{}.safetensors", cor.label));
                if !file.exists() {
                    continue;
                }
                let Ok(p) =
                    Ppo::load(&file, std::slice::from_ref(&cor.track), a.ppo.clone())
                else {
                    continue;
                };
                let tape = p
                    .best
                    .as_ref()
                    .map(|b| b.tape.clone())
                    .or_else(|| p.greedy_on(&cor.track).ok().map(|l| l.tape));
                if let Some(tape) = tape {
                    runs.push((format!("spec[{}]", cor.label), tape));
                }
            }
        }
        let mut vt = VizTrack {
            name: name.clone(),
            cell: cfg.rapier().cell_m,
            w: t.w,
            h: t.h,
            grid: t.ascii().lines().map(|l| l.trim_end().to_string()).collect(),
            runs: vec![],
        };
        for (label, tape) in runs {
            let (pts, end, ticks) = plan::trace(&cfg.rapier(), &t, &tape);
            println!("viz: {name} {label} {end:?} {ticks} ticks");
            vt.runs.push(VizRun {
                solver: label,
                end: format!("{end:?}"),
                ticks,
                poses: pts,
            });
        }
        vts.push(vt);
    }
    write_viz_files(&vts, "racer-viz");
    if let Some(path) = &a.mimas {
        std::fs::write(path, emit_mimas(&vts, &tv, a)).expect("viz mimas");
        println!("wrote {path}");
    }
}

/// Serialize `vts` to `<stem>.json` plus a self-contained `<stem>.html`
/// built on the `viz.html` ghost viewer. Shared by `viz` and `ladder`.
fn write_viz_files(vts: &[VizTrack], stem: &str) {
    use std::fmt::Write as _;
    let mut json = String::from("{\"tracks\":[");
    for (i, vt) in vts.iter().enumerate() {
        if i > 0 {
            json.push(',');
        }
        let grid: Vec<String> = vt.grid.iter().map(|l| format!("\"{l}\"")).collect();
        write!(
            json,
            "{{\"name\":{:?},\"cell\":{},\"grid\":[{}],\"runs\":[",
            vt.name,
            vt.cell,
            grid.join(",")
        )
        .unwrap();
        for (j, r) in vt.runs.iter().enumerate() {
            if j > 0 {
                json.push(',');
            }
            let ps: Vec<String> = r
                .poses
                .iter()
                .map(|p| format!("[{:.3},{:.3},{:.3},{:.2}]", p[0], p[1], p[2], p[3]))
                .collect();
            write!(
                json,
                "{{\"solver\":{:?},\"end\":{:?},\"ticks\":{},\"poses\":[{}]}}",
                r.solver,
                r.end,
                r.ticks,
                ps.join(",")
            )
            .unwrap();
        }
        json.push_str("]}");
    }
    json.push_str("]}");
    std::fs::write(format!("{stem}.json"), &json).expect("viz json");
    let html = include_str!("viz.html").replace("__DATA__", &json);
    std::fs::write(format!("{stem}.html"), html).expect("viz html");
    println!("wrote {stem}.json + {stem}.html");
}

/// Replay `tape` over `p`, collecting `[x, z, heading, speed]` per
/// tick (meters, `pos` × `cell_m`). The grid rungs have no heading
/// channel, so it's the step delta's atan2 and speed is meters/tick.
fn ghost<P: Physics>(p: &P, t: &Track, tape: &[usize]) -> Vec<[f32; 4]> {
    let m = p.cell_m();
    let mut s = p.start(t);
    let mut pts = vec![{
        let (x, y) = p.pos(&s);
        [x * m, y * m, 0.0, 0.0]
    }];
    for &i in tape {
        let (px, py) = p.pos(&s);
        match p.step(t, &s, i) {
            Step::Move(n) => s = n,
            Step::Finish | Step::Crash => break,
        }
        let (x, y) = p.pos(&s);
        let (dx, dy) = ((x - px) * m, (y - py) * m);
        let sp = (dx * dx + dy * dy).sqrt();
        let h = if sp > 0.0 { dy.atan2(dx) } else { pts.last().unwrap()[2] };
        pts.push([x * m, y * m, h, sp]);
    }
    pts
}

/// Render the viz data as a `use "racer-viz-data"` Mimas page, plain
/// const lists Nina's games can include. Cells are int codes
/// (0 wall, 1 road, 2 grass, 3 berm, 4 ramp, 5 pit, 6 start, 7 finish);
/// poses are `[x, z, heading, speed]` per tick, meters.
fn emit_mimas(vts: &[VizTrack], tv: &[(String, Track)], a: &Args) -> String {
    use std::fmt::Write as _;
    let cell_code = |b: u8| -> i32 {
        match b {
            b'#' => 0,
            b'.' => 1,
            b',' => 2,
            b'b' => 3,
            b'^' => 4,
            b'_' => 5,
            b'S' | b'@' => 6,
            b'F' => 7,
            _ => 0,
        }
    };
    let mut s = String::from(
        "// GENERATED by `racer (viz|ladder) --mimas` — do not edit by hand.\n\
         // Ghost-replay data page — Nina `use\"s it from a viewer:\n\
         // `racerviz`/`racerladder` draw the board + ghosts (shared\n\
         // `racerviz-kit` body), `racerghosts` drives the same lines\n\
         // through the 3D room's raycast cars.\n\
         // cell codes: 0 wall · 1 road · 2 grass · 3 berm · 4 ramp ·\n\
         // 5 pit · 6 start · 7 finish. poses: [x, z, heading, speed]\n\
         // per tick, meters; cos(h)·x + sin(h)·z is the nose.\n\n",
    );
    write!(s, "const TRACKS = [").unwrap();
    for (i, vt) in vts.iter().enumerate() {
        if i > 0 {
            s.push_str(", ");
        }
        write!(s, "{:?}", vt.name).unwrap();
    }
    write!(s, "];\nconst W = [").unwrap();
    for (i, vt) in vts.iter().enumerate() {
        if i > 0 {
            s.push_str(", ");
        }
        write!(s, "{}", vt.w).unwrap();
    }
    write!(s, "];\nconst H = [").unwrap();
    for (i, vt) in vts.iter().enumerate() {
        if i > 0 {
            s.push_str(", ");
        }
        write!(s, "{}", vt.h).unwrap();
    }
    write!(s, "];\nconst CELL = [").unwrap();
    for (i, vt) in vts.iter().enumerate() {
        if i > 0 {
            s.push_str(", ");
        }
        write!(s, "{:.1}", vt.cell).unwrap();
    }
    // SOLVERS[n][i] is the label for run i of track n; ENDS/TICKS the
    // outcome; POSES[n][i][t] = [x, z, heading, speed]; CELLS[n] is the
    // row-major cell grid.
    write!(s, "];\n\nconst SOLVERS = [\n").unwrap();
    for (i, vt) in vts.iter().enumerate() {
        if i > 0 {
            s.push_str(",\n");
        }
        let ls: Vec<String> = vt.runs.iter().map(|r| format!("{:?}", r.solver)).collect();
        write!(s, "    [{}]", ls.join(", ")).unwrap();
    }
    write!(s, "];\nconst ENDS = [\n").unwrap();
    for (i, vt) in vts.iter().enumerate() {
        if i > 0 {
            s.push_str(",\n");
        }
        let ls: Vec<String> = vt
            .runs
            .iter()
            .map(|r| {
                format!(
                    "{:?}",
                    r.end
                        .strip_prefix("Some(")
                        .and_then(|e| e.strip_suffix(')'))
                        .map(|e| e.to_lowercase())
                        .unwrap_or_else(|| r.end.to_lowercase())
                )
            })
            .collect();
        write!(s, "    [{}]", ls.join(", ")).unwrap();
    }
    write!(s, "];\nconst TICKS = [\n").unwrap();
    for (i, vt) in vts.iter().enumerate() {
        if i > 0 {
            s.push_str(",\n");
        }
        let ls: Vec<String> = vt.runs.iter().map(|r| r.ticks.to_string()).collect();
        write!(s, "    [{}]", ls.join(", ")).unwrap();
    }
    write!(s, "];\nconst CELLS = [\n").unwrap();
    for (i, vt) in vts.iter().enumerate() {
        if i > 0 {
            s.push_str(",\n");
        }
        let mut row = String::from("    [");
        for (y, line) in vt.grid.iter().enumerate() {
            for b in line.bytes() {
                write!(row, "{},", cell_code(b)).unwrap();
            }
            for _ in line.len()..(vt.w as usize) {
                row.push_str("0,");
            }
            let _ = y;
        }
        // drop the trailing comma
        row.pop();
        write!(s, "{}]", row).unwrap();
    }
    // Raw track grids, `world::jcar` hands one to the wasm JulySim,
    // which rebuilds the exact collider set (walls/pits/ramps) from it.
    write!(s, "];\nconst GRIDS = [\n").unwrap();
    for (i, vt) in vts.iter().enumerate() {
        if i > 0 {
            s.push_str(",\n");
        }
        write!(s, "    {:?}\n", vt.grid.join("\n")).unwrap();
    }
    write!(s, "];\n\nconst POSES = [\n").unwrap();
    for (i, vt) in vts.iter().enumerate() {
        if i > 0 {
            s.push_str(",\n");
        }
        s.push_str("    [\n");
        for (j, r) in vt.runs.iter().enumerate() {
            if j > 0 {
                s.push_str(",\n");
            }
            let ps: Vec<String> = r
                .poses
                .iter()
                .map(|p| format!("[{:.3}, {:.3}, {:.3}, {:.2}]", p[0], p[1], p[2], p[3]))
                .collect();
            write!(s, "        [{}]", ps.join(", ")).unwrap();
        }
        s.push_str("\n    ]");
    }
    s.push_str("\n];\n");

    // ---- closed-loop driver data (`racerdrive.mimas`) ----
    // STARTS[n] = settled start pose [x, z, heading] in track meters;
    // ZONES[n] = zone grid ([] when the track has none). Each cached
    // corridor net under --nets emits its masked world, nET_CELLS and
    // NET_DIST are the corridor track the specialist actually trained
    // on, so the in-page observation matches its training
    // distribution; NET_W is the flat actor (pi0.w|b, pi1.w|b,
    // mu.w|b).
    let r = Rapier::default();
    write!(s, "\nconst STARTS = [\n").unwrap();
    for (i, (_, t)) in tv.iter().enumerate() {
        if i > 0 {
            s.push_str(",\n");
        }
        let p = r.start(t).pose();
        write!(
            s,
            "    [{:.3}, {:.3}, {:.4}]",
            p.x, p.z, p.heading
        )
        .unwrap();
    }
    write!(s, "];\nconst ZONES = [\n").unwrap();
    for (i, (_, t)) in tv.iter().enumerate() {
        if i > 0 {
            s.push_str(",\n");
        }
        let zs: Vec<String> = t.zones.iter().map(|z| z.to_string()).collect();
        write!(s, "    [{}]", zs.join(",")).unwrap();
    }
    s.push_str("];\n");
    let nets_dir = std::path::Path::new(&a.nets);
    let mut labels = vec![];
    let mut blocks: Vec<(usize, u8, Vec<String>, Vec<u32>, Vec<f32>)> = vec![];
    let mut hidden = 0usize;
    for (i, (name, t)) in tv.iter().enumerate() {
        if t.zones.is_empty() {
            continue;
        }
        let g = racer::route::route_graph(t);
        for cor in racer::route::corridors(t, 8) {
            if cor.dist == u32::MAX {
                continue;
            }
            let file = nets_dir.join(format!("{name}-{}.safetensors", cor.label));
            if !file.exists() {
                continue;
            }
            let Ok(p) = Ppo::load(&file, std::slice::from_ref(&cor.track), a.ppo.clone())
            else {
                continue;
            };
            let Ok(w) = p.actor_flat() else { continue };
            let zone = cor
                .skel
                .iter()
                .map(|&c| g.nodes[c].zone)
                .find(|&z| z != 0)
                .unwrap_or(0);
            labels.push(format!("{name}:{}", cor.label));
            hidden = p.cfg.hidden;
            blocks.push((
                i,
                zone,
                cor.track.cells().iter().map(|&b| cell_code(b).to_string()).collect(),
                cor.track.dist_to_finish().to_vec(),
                w,
            ));
        }
    }
    write!(s, "\nconst NET_LABELS = [").unwrap();
    for (i, l) in labels.iter().enumerate() {
        if i > 0 {
            s.push_str(", ");
        }
        write!(s, "{l:?}").unwrap();
    }
    write!(s, "];\nconst NET_TI = [").unwrap();
    for (i, b) in blocks.iter().enumerate() {
        if i > 0 {
            s.push_str(", ");
        }
        write!(s, "{}", b.0).unwrap();
    }
    write!(s, "];\nconst NET_ZONE = [").unwrap();
    for (i, b) in blocks.iter().enumerate() {
        if i > 0 {
            s.push_str(", ");
        }
        write!(s, "{}", b.1).unwrap();
    }
    write!(s, "];\nconst NET_CELLS = [\n").unwrap();
    for (i, b) in blocks.iter().enumerate() {
        if i > 0 {
            s.push_str(",\n");
        }
        write!(s, "    [{}]", b.2.join(",")).unwrap();
    }
    write!(s, "];\nconst NET_DIST = [\n").unwrap();
    for (i, b) in blocks.iter().enumerate() {
        if i > 0 {
            s.push_str(",\n");
        }
        let ds: Vec<String> = b
            .3
            .iter()
            .map(|&d| if d == u32::MAX { "99999.0".into() } else { format!("{d}.0") })
            .collect();
        write!(s, "    [{}]", ds.join(",")).unwrap();
    }
    s.push_str("];\n");
    write!(s, "const NET_HIDDEN = {hidden};\nconst NET_W = [\n").unwrap();
    for (i, b) in blocks.iter().enumerate() {
        if i > 0 {
            s.push_str(",\n");
        }
        let ws: Vec<String> = b.4.iter().map(|w| format!("{w}")).collect();
        write!(s, "    [{}]", ws.join(",")).unwrap();
    }
    s.push_str("];\n");
    s
}

fn rp(a: &Args) -> Rapier {
    if a.car == "july" {
        return Rapier::july();
    }
    let mut r = Rapier::tuned(a.frames, a.drag);
    r.engine = a.engine;
    r
}

/// Train PPO for `--iters`, then beam-search with the critic as the
/// heuristic, side by side with a cold beam.
fn vbeam(a: &Args) {
    let t = track(a);
    let mut cfg = a.ppo.clone();
    cfg.seed = a.seed;
    cfg.max_ticks = cfg
        .max_ticks
        .max(4 * t.dist_to_finish()[t.idx(t.start.0, t.start.1)]);
    let mut p = Ppo::new(&t, cfg.clone()).unwrap_or_else(|e| die(&e.to_string()));
    let (t0, mut steps) = (Instant::now(), 0);
    for i in 0..cfg.iters {
        p.iterate(i, t0, &mut steps)
            .unwrap_or_else(|e| die(&e.to_string()));
    }
    println!("trained {} iters; vbeam wv={}", cfg.iters, a.wv);
    for (name, r) in [
        ("vbeam", p.vbeam(512, a.wv as f32, a.budget)),
        ("cold beam", Solver::Beam(512).run(&rp(a), &t, a.budget)),
    ] {
        match r.outcome {
            Outcome::Solved { tape, .. } => println!(
                "{name}: {} ticks ({:.0}ms, {} st)",
                tape.len(),
                r.stats.ms as f32,
                r.stats.states
            ),
            out => println!(
                "{name}: {out:?} ({:.0}ms, {} st)",
                r.stats.ms as f32, r.stats.states
            ),
        }
    }
}

/// Train on `--track`, then add the jump (`NAME+gap`) under the same
/// policy and train until a greedy or sampled lap clears it.
fn adapt(a: &Args) {
    let base = track(a);
    let name = a
        .track
        .clone()
        .unwrap_or_else(|| die("adapt needs --track kink|tradeoff"));
    let gapped = course::named(&format!("{name}+gap"))
        .unwrap_or_else(|| die("no +gap variant"))
        .build()
        .unwrap_or_else(|e| die(&e));
    print!("{}", gapped.ascii());
    let mut cfg = a.ppo.clone();
    cfg.seed = a.seed;
    let far = |t: &Track| t.dist_to_finish()[t.idx(t.start.0, t.start.1)];
    cfg.max_ticks = cfg.max_ticks.max(4 * far(&base).max(far(&gapped)));
    let mut p = Ppo::new(&base, cfg.clone()).unwrap_or_else(|e| die(&e.to_string()));
    let (t0, mut steps) = (Instant::now(), 0);
    for i in 0..cfg.iters {
        p.iterate(i, t0, &mut steps)
            .unwrap_or_else(|e| die(&e.to_string()));
    }
    let Some(old) = p.best.clone() else {
        die("no lap on the base track");
    };
    let (end, ticks) = racer::ppo::replay_cfg(&gapped, &cfg, &old.tape);
    println!(
        "base: best {} ticks after {steps} steps / {:.0}s; its tape on the gap track: {end:?} at {ticks}",
        old.ticks,
        t0.elapsed().as_secs_f32()
    );
    p.retrack(&gapped);
    let (t1, s0) = (Instant::now(), steps);
    let mut first = None;
    for i in 0..cfg.iters {
        let r = p
            .iterate(i, t0, &mut steps)
            .unwrap_or_else(|e| die(&e.to_string()));
        if first.is_none() && r.best.is_some() {
            first = Some((
                i + 1,
                steps - s0,
                t1.elapsed().as_secs_f32(),
                r.best.unwrap_or(0),
            ));
        }
        println!(
            "| gap iter {} | finish% {:.0} | greedy {:?} {} | best {} |",
            i,
            100.0 * r.finish_rate,
            r.greedy.0,
            r.greedy.1,
            r.best.map_or("-".into(), |b| b.to_string())
        );
    }
    match first {
        Some((it, st, secs, lap)) => println!(
            "adapted: first gap lap ({lap} ticks) after {it} iters, {st} steps, {secs:.0}s"
        ),
        None => println!("never cleared the gap in {} iters", cfg.iters),
    }
    if let Some(b) = &p.best {
        println!(
            "gap best {} ticks, replay {:?}",
            b.ticks,
            racer::ppo::replay_cfg(&gapped, &cfg, &b.tape)
        );
    }
}

/// Multi-track training + held-out transfer test: the env pool is
/// spread round-robin over every suite course except `--track` (the
/// holdout). Prints a per-course greedy lap table during training, then
/// the zero-shot greedy lap on the held-out course, then a few-shot
/// fine-tune on it (the same retrack the `adapt` command uses).
fn mtrain(a: &Args) {
    let hold = a
        .track
        .clone()
        .unwrap_or_else(|| die("mtrain needs --track HOLDOUT (one of NAMES or a +gap variant)"));
    let held = named_track(&hold);
    let names: Vec<&str> = course::NAMES.iter().copied().filter(|n| *n != hold).collect();
    let tracks: Vec<Track> = names.iter().map(|n| named_track(n)).collect();
    let mut cfg = a.ppo.clone();
    cfg.seed = a.seed;
    let far = |t: &Track| t.dist_to_finish()[t.idx(t.start.0, t.start.1)];
    cfg.max_ticks = cfg
        .max_ticks
        .max(4 * tracks.iter().chain([&held]).map(far).max().unwrap());
    println!(
        "mtrain: {} envs on [{}], holdout {hold}\n{cfg:?}",
        cfg.envs,
        names.join(",")
    );
    let mut p = Ppo::new_multi(&tracks, cfg.clone()).unwrap_or_else(|e| die(&e.to_string()));
    let every = (cfg.iters / 8).max(1);
    println!(
        "| iter | finish% | {} | secs |",
        names.iter().map(|n| &n[..n.len().min(4)]).collect::<Vec<_>>().join(" | ")
    );
    println!("|---|{}|---|", "---|".repeat(names.len() + 1));
    let (t0, mut steps) = (Instant::now(), 0);
    for i in 0..cfg.iters {
        let r = p
            .iterate(i, t0, &mut steps)
            .unwrap_or_else(|e| die(&e.to_string()));
        if i % every == 0 || i + 1 == cfg.iters {
            let laps: Vec<String> = tracks
                .iter()
                .map(|t| {
                    p.greedy_on(t)
                        .map(|l| format!("{} {}", short_end(l.end), l.ticks))
                        .unwrap_or_else(|_| "?".into())
                })
                .collect();
            println!(
                "| {} | {:.0} | {} | {:.0} |",
                i,
                100.0 * r.finish_rate,
                laps.join(" | "),
                t0.elapsed().as_secs_f32()
            );
        }
    }
    let lap = |e: std::result::Result<racer::ppo::Lap, candle_core::Error>| {
        e.map(|l| format!("{:?} {} ticks", l.end, l.ticks))
            .unwrap_or_else(|e| format!("err {e}"))
    };
    println!("zero-shot {hold}: {}", lap(p.greedy_on(&held)));
    if let Some(path) = &a.save_path {
        p.save(std::path::Path::new(path))
            .unwrap_or_else(|e| die(&format!("--save: {e}")));
        println!("saved generalist policy to {path}");
    }
    // few-shot: move every env to the holdout and fine-tune, reporting
    // the first iteration that produces a full lap.
    p.retrack(&held);
    let (t1, s0) = (Instant::now(), steps);
    let mut first = None;
    for i in 0..cfg.iters {
        let r = p
            .iterate(i, t0, &mut steps)
            .unwrap_or_else(|e| die(&e.to_string()));
        if first.is_none() && r.best.is_some() {
            first = Some((i + 1, steps - s0, t1.elapsed().as_secs_f32()));
        }
        if i % every == 0 || r.best.is_some() {
            println!(
                "| ft iter {} | finish% {:.0} | greedy {:?} {} | best {} |",
                i,
                100.0 * r.finish_rate,
                r.greedy.0,
                r.greedy.1,
                r.best.map_or("-".into(), |b| b.to_string())
            );
        }
    }
    match first {
        Some((it, st, secs)) => println!(
            "few-shot: first {hold} lap ({:?} ticks) after {it} iters, {st} steps, {secs:.0}s",
            p.best.map(|b| b.ticks)
        ),
        None => println!("never lapped {hold} in {} fine-tune iters", cfg.iters),
    }
}

fn short_end(e: racer::env::End) -> &'static str {
    use racer::env::End::*;
    match e {
        Finish => "F",
        Crash => "X",
        Timeout => "T",
        Stuck => "S",
    }
}

/// CEM polish on the analog tape: seed from the beam lap, perturb with
/// AR(1)-correlated noise (whole segments shift as one, the "rhythm"),
/// refit mean/sigma on the top quartile, then print a per-tick
/// sensitivity profile: adjacent-swap timing jitter and ±0.1 amplitude.
fn polish(a: &Args) {
    let t = track(a);
    let mut cfg = a.ppo.clone();
    cfg.seed = a.seed;
    cfg.max_ticks = cfg
        .max_ticks
        .max(4 * t.dist_to_finish()[t.idx(t.start.0, t.start.1)]);
    let seed = match &a.tape_path {
        Some(p) => load_tape(p),
        None => seed_tape(&rp(a), &t, a),
    };
    let mut rng = racer::ppo::Rng::new(a.seed);
    let n = seed.len();
    // score = lap ticks; a non-finish scores past max_ticks (later
    // crash > earlier crash), so elites drift toward completing laps
    let score = |tape: &[[f32; 2]]| -> u32 {
        match racer::ppo::replay_cfg(&t, &cfg, tape) {
            (Some(racer::env::End::Finish), k) => k,
            (_, k) => cfg.max_ticks + k,
        }
    };
    let (mut mean, mut sigma) = (seed.clone(), vec![0.15f32; 2 * n]);
    let mut best = (score(&seed), seed);
    for g in 0..cfg.iters {
        let mut pop: Vec<(u32, Vec<[f32; 2]>)> = Vec::with_capacity(cfg.envs + 1);
        pop.push(best.clone());
        for _ in 0..cfg.envs {
            let mut z = [0.0f32; 2];
            let tape: Vec<[f32; 2]> = mean
                .iter()
                .enumerate()
                .map(|(k, m)| {
                    let mut u = [0.0; 2];
                    for c in 0..2 {
                        // rho=0.9 AR(1): unit variance is sqrt(1-rho²)
                        z[c] = 0.9 * z[c] + 0.435_889_9 * rng.normal();
                        u[c] = (m[c] + sigma[2 * k + c] * z[c]).clamp(-1.0, 1.0);
                    }
                    u
                })
                .collect();
            pop.push((score(&tape), tape));
        }
        pop.sort_by_key(|(s, _)| *s);
        if pop[0].0 < best.0 {
            best = pop[0].clone();
        }
        let e = (cfg.envs / 4).max(2);
        for k in 0..n {
            for c in 0..2 {
                let m = pop[..e].iter().map(|(_, t)| t[k][c]).sum::<f32>() / e as f32;
                let v = pop[..e]
                    .iter()
                    .map(|(_, t)| (t[k][c] - m).powi(2))
                    .sum::<f32>()
                    / e as f32;
                mean[k][c] = m;
                sigma[2 * k + c] = (v.sqrt() * 0.9).max(0.02);
            }
        }
        if g % 5 == 0 || g + 1 == cfg.iters {
            println!(
                "gen {g}: best {} | elite mean {:.1} | mean sigma {:.3}",
                best.0,
                pop[..e].iter().map(|p| p.0 as f32).sum::<f32>() / e as f32,
                sigma.iter().sum::<f32>() / (2 * n) as f32
            );
        }
    }
    let (bs, bt) = best;
    let glyph = |d: i64| match d {
        i64::MIN..=0 => ' ',
        1 => '.',
        2..=4 => ':',
        5..=9 => '+',
        _ => '#',
    };
    // per-tick sensitivity: swap this input with the next (timing),
    // and the worst of ±0.1 on either channel (amplitude)
    let (mut timing, mut ampl) = (String::new(), String::new());
    for k in 0..n {
        if k + 1 < n {
            let mut sw = bt.clone();
            sw.swap(k, k + 1);
            timing.push(glyph(score(&sw) as i64 - bs as i64));
        } else {
            timing.push(' ');
        }
        let mut worst = 0i64;
        for c in 0..2 {
            for &d in &[0.1f32, -0.1] {
                let mut tp = bt.clone();
                tp[k][c] = (tp[k][c] + d).clamp(-1.0, 1.0);
                worst = worst.max(score(&tp) as i64 - bs as i64);
            }
        }
        ampl.push(glyph(worst));
    }
    let chars: String = bt
        .iter()
        .map(|u| match u[1] {
            p if p > 0.5 => '^',
            p if p < -0.5 => 'v',
            _ => match u[0] {
                s if s > 0.5 => 'L',
                s if s < -0.5 => 'R',
                _ => '-',
            },
        })
        .collect();
    println!(
        "polished lap {bs} ticks (seed {}); '#' = ≥10 ticks lost or crash\ncontrol |{chars}|\ntiming  |{timing}|\nampl    |{ampl}|",
        n
    );
}

/// Load an analog tape: one "steer,pedal" pair per line (the --dump
/// format).
fn load_tape(path: &str) -> Vec<[f32; 2]> {
    std::fs::read_to_string(path)
        .unwrap_or_else(|e| die(&format!("--tape: {e}")))
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let (a, b) = l.split_once(',').unwrap_or_else(|| die("--tape: bad row"));
            [
                a.trim().parse().unwrap_or_else(|_| die("--tape: bad f32")),
                b.trim().parse().unwrap_or_else(|_| die("--tape: bad f32")),
            ]
        })
        .collect()
}

fn main() {
    let a = args();
    let on = |name: &str| {
        a.physics == "all" || a.physics.split(',').any(|p| p.trim() == name)
    };
    if !["pac", "vector", "rapier"].iter().any(|n| on(n)) {
        die(&format!("unknown physics {:?}", a.physics));
    }
    let go = |pac: &dyn Fn(&Args), vector: &dyn Fn(&Args), rapier: &dyn Fn(&Args)| {
        if on("pac") {
            pac(&a);
        }
        if on("vector") {
            vector(&a);
        }
        if on("rapier") {
            rapier(&a);
        }
    };
    /// Go-Explore archive + tape mutator, seeded with the beam lap.
    fn fuzz(a: &Args) {
        let t = track(a);
        let r = rp(a);
        print!("{}", t.ascii());
        let mut f = Fuzz::new(&r, &t, a.seed);
        let mut seeded = 0;
        for s in &a.solvers {
            if let Outcome::Solved { tape, .. } = s.run(&r, &t, a.budget).outcome {
                f.seed(&racer::fuzz::analog(&tape));
                seeded += 1;
            }
        }
        println!("seeded {seeded} tape(s) into the archive; mutating...");
        let t0 = Instant::now();
        let mut it = 0;
        while it < a.ppo.iters * 100 {
            f.step();
            it += 1;
        }
        let Some((n, tape)) = &f.best else {
            die(&format!("no lap found in {} plays", f.played))
        };
        let (end, ticks) = racer::ppo::replay_cfg(
            &t,
            &Config {
                max_ticks: 10000,
                ..a.ppo.clone()
            },
            tape,
        );
        println!(
        "fuzz: best lap {n} ticks over {} plays / {} sim ticks / {:.0}s; replay {end:?} {ticks}; archive {} cells",
        f.played, f.ticks, t0.elapsed().as_secs(), f.cells()
    );
    }

    /// Retro chaining: checkpoint the seed tape every `--seg` ticks, then
    /// solve each span with its own shallow beam, divide & conquer instead
    /// of one long search. Reports segment cost vs the cold solve.
    fn retro<P: Physics>(p: &P, a: &Args) {
        let t = track(a);
        print!("{}", t.ascii());
        let dist = t.dist_to_finish();
        let Solver::Beam(w) = a.solvers[0] else {
            die("retro needs a beam solver")
        };
        let run = Solver::Beam(w).run(p, &t, a.budget);
        let Outcome::Solved { tape, .. } = &run.outcome else {
            die(&format!("seed tape: {}", cell(&run)))
        };
        // checkpoint states every seg ticks along the seed lap
        let mut s = p.start(&t);
        let mut ckpts = vec![s.clone()];
        for (k, &i) in tape.iter().enumerate() {
            match p.step(&t, &s, i) {
                Step::Move(n) => {
                    s = n;
                    if (k + 1) % a.seg == 0 {
                        ckpts.push(s.clone());
                    }
                }
                Step::Finish => break,
                Step::Crash => die("seed tape crashed on its own track"),
            }
        }
        let field = |st: &P::State| {
            let (x, y) = p.cell(st);
            dist[t.idx(x, y)]
        };
        let t0 = Instant::now();
        let mut whole: Vec<usize> = vec![];
        let (mut expanded, mut remembered, mut segs) = (0u64, 0usize, 0usize);
        // every segment starts where the previous one actually ended and
        // aims at the next checkpoint still ahead of it
        let mut cur = ckpts[0].clone();
        let mut ci = 1;
        let mut finished = false;
        while ci < ckpts.len() && !finished {
            // aim at the nearest still-ahead checkpoint; if it can't be
            // reached (the road loops away first), try further ones
            let (mut seg, mut at) = (None, ci);
            while at < ckpts.len() && seg.is_none() {
                while at < ckpts.len() && field(&ckpts[at]) >= field(&cur) {
                    at += 1;
                }
                if at >= ckpts.len() {
                    break;
                }
                let (gx, gy) = p.cell(&ckpts[at]);
                let r = search::beam_to(
                    p,
                    &t,
                    cur.clone(),
                    w,
                    a.budget,
                    &|st| {
                        let (x, y) = p.cell(st);
                        (x - gx) * (x - gx) + (y - gy) * (y - gy) <= 4
                    },
                    &|st| {
                        let (x, y) = p.cell(st);
                        let d = (x - gx) * (x - gx) + (y - gy) * (y - gy);
                        4 * d as u32 + p.lower_bound(field(st), st)
                    },
                );
                expanded += r.stats.expanded;
                remembered += r.stats.states;
                match r.outcome {
                    Outcome::Solved { tape: t_seg, .. } => seg = Some(t_seg),
                    _ => at += 1,
                }
            }
            let Some(seg) = seg else {
                // no checkpoint is reachable, go for the finish itself
                break;
            };
            ci = at + 1;
            whole.extend_from_slice(&seg);
            segs += 1;
            for &i in &seg {
                match p.step(&t, &cur, i) {
                    Step::Move(n) => cur = n,
                    Step::Finish => {
                        finished = true;
                        break;
                    }
                    Step::Crash => die("segment tape crashed"),
                }
            }
            if t0.elapsed().as_millis() > a.budget.max_ms {
                println!("retro: out of time after {segs} segs");
                return;
            }
        }
        if !finished {
            let r = search::beam_from(p, &t, cur.clone(), w, a.budget);
            expanded += r.stats.expanded;
            remembered += r.stats.states;
            match r.outcome {
                Outcome::Solved { tape: seg, .. } => whole.extend(seg),
                _ => {
                    println!("retro: final segment broke: {}", cell(&r));
                    return;
                }
            }
            segs += 1;
        }
        let tape_s: String = whole.iter().map(|&i| p.input_char(i)).collect();
        let replay_ok = matches!(replay(p, &t, &whole), Ok(n) if n as usize == whole.len());
        println!(
            "retro: {} segs -> lap {} ticks, {} states / {} expanded / {:.0}s; replay {}",
            segs,
            whole.len(),
            remembered,
            expanded,
            t0.elapsed().as_secs(),
            replay_ok
        );
        println!("tape  |{tape_s}|");
    }

    fn repair<P: Physics>(p: &P, a: &Args) {
        let name = a
            .track
            .clone()
            .unwrap_or_else(|| die("repair needs --track kink|tradeoff"));
        let gapped = course::named(&format!("{name}+gap"))
            .unwrap_or_else(|| die("no +gap variant"))
            .build()
            .unwrap_or_else(|e| die(&e));
        let base = track(a);
        print!("{}", gapped.ascii());
        let Solver::Beam(w) = a.solvers[0] else {
            die("repair needs a beam solver")
        };
        let run = Solver::Beam(w).run(p, &base, a.budget);
        let Outcome::Solved { tape, .. } = &run.outcome else {
            die(&format!("base tape: {}", cell(&run)))
        };
        // replay on the changed track until it breaks, keeping each state
        let mut s = p.start(&gapped);
        let mut states = vec![s.clone()];
        let (mut crash, mut fin) = (None, false);
        for (k, &i) in tape.iter().enumerate() {
            match p.step(&gapped, &s, i) {
                Step::Move(n) => {
                    s = n;
                    states.push(s.clone());
                }
                Step::Crash => {
                    crash = Some(k);
                    break;
                }
                Step::Finish => {
                    fin = true;
                    break;
                }
            }
        }
        if fin {
            println!("old tape still laps the +gap track; nothing to repair");
            return;
        }
        let Some(crash) = crash else {
            die("tape ran out without crashing — repair logic needs a longer tape")
        };
        let ckpt = crash.saturating_sub(a.rewind);
        println!(
            "base tape {} ticks breaks at tick {crash}; rewinding {} -> checkpoint {ckpt}/{}",
            tape.len(),
            a.rewind,
            tape.len() - 1
        );
        let fix = search::beam_from(p, &gapped, states[ckpt].clone(), w, a.budget);
        let Outcome::Solved { tape: suffix, .. } = &fix.outcome else {
            println!("repair: {}", cell(&fix));
            return;
        };
        let mut whole: Vec<usize> = tape[..ckpt].to_vec();
        whole.extend(suffix);
        let cold = Solver::Beam(w).run(p, &gapped, a.budget);
        let tape_s: String = whole.iter().map(|&i| p.input_char(i)).collect();
        println!(
            "repair {}: {} -> lap {} ticks\ncold beam {}: {}\ntape  |{tape_s}|",
            cell(&fix),
            ckpt,
            whole.len(),
            w,
            cell(&cold)
        );
    }

    match a.cmd.as_str() {
        "ladder" => {
            // Rungs collect across physics so --viz/--mimas emit one
            // merged viewer set, "pac s3" next to "vector s3".
            let mut vts: Vec<VizTrack> = vec![];
            let mut tv: Vec<(String, Track)> = vec![];
            if on("pac") {
                ladder(&Pac, &a, &mut vts, &mut tv);
            }
            if on("vector") {
                ladder(&Vector, &a, &mut vts, &mut tv);
            }
            if on("rapier") {
                ladder(&rp(&a), &a, &mut vts, &mut tv);
            }
            if a.viz {
                write_viz_files(&vts, "racer-ladder");
            }
            if let Some(path) = &a.mimas {
                std::fs::write(path, emit_mimas(&vts, &tv, &a)).expect("ladder mimas");
                println!("wrote {path}");
            }
        }
        "repair" => go(&|a| repair(&Pac, a), &|a| repair(&Vector, a), &|a| {
            repair(&rp(a), a)
        }),
        "solve" => go(&|a| solve(&Pac, a), &|a| solve(&Vector, a), &|a| {
            solve(&rp(a), a)
        }),
        "retro" => go(&|a| retro(&Pac, a), &|a| retro(&Vector, a), &|a| {
            retro(&rp(a), a)
        }),
        "fuzz" => fuzz(&a),
        "ppo" => ppo(&a),
        "adapt" => adapt(&a),
        "sense" => go(&|a| sense(&Pac, a), &|a| sense(&Vector, a), &|a| {
            sense(&rp(a), a)
        }),
        "vbeam" => vbeam(&a),
        "mtrain" => mtrain(&a),
        "polish" => polish(&a),
        "cem" => plan_cmd(Style::Cem, &a),
        "mppi" => plan_cmd(Style::Mppi, &a),
        "viz" => viz(&a),
        "routes" => routes_cmd(&a),
        c => die(&format!("unknown command {c:?}")),
    }
}
