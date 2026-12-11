//! Walk on spheres on `sdf-kit` shapes, run two ways.
//!
//! 1. [`load`]: the heat kit (`host/web/lessons/sdf-heat-kit.mimas`) in
//!    the Mimas interpreter, as a page runs it.
//! 2. [`Twin`]: the same walk, staged by `tools/wos/stage.mim` into
//!    straight-line Nina for one solid, compiled by Mimas and wasmgen
//!    (`tools/sdfflatten/jit`), and run under wasmtime.
//!
//! The twin does the kit's arithmetic in the kit's order, so one seed
//! gives the same mean in both, to the bit. `tests/oracle.rs` asserts
//! that, and checks both against closed-form steady states.

pub use sdfflatten::{Kit, Natives};
use wasmtime::{Caller, Engine, Func, Instance, Module, Store, TypedFunc, Val};

/// `Shape`, `sdf` and the flattener `flat` (the sdfflatten lane's file).
pub const FLATTEN: &str = include_str!("../../../sdfflatten/flatten.lina");
/// The kit itself, as pages include it.
pub const HEAT_KIT: &str = include_str!("../../../../host/web/lessons/sdf-heat-kit.lina");
/// The walk, staged for the compiler.
pub const STAGE: &str = include_str!("../../stage.lina");
/// The problems and the entry points.
pub const STUDY: &str = include_str!("../../study.lina");

/// One Nina source with all of it. `flatten.mim` carries a copy of
/// `sdf-kit`'s `Shape` and `sdf`, so the kit's own `use "sdf-kit";`
/// line is dropped here. `tests/oracle.rs` also loads the kit beside the
/// real `sdf-kit`, the way a page does.
///
/// With `WOS_LIVE=1` the four files are read from the checkout the
/// crate was built in and not from the copies in the binary, so an edit
/// to the kit or the study needs no rebuild.
pub fn source() -> String {
    let live = std::env::var("WOS_LIVE").is_ok();
    let text = |path: &str, baked: &str| -> String {
        if live {
            let full = format!("{}/{path}", env!("CARGO_MANIFEST_DIR"));
            std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("{full}: {e}"))
        } else {
            baked.to_string()
        }
    };
    let heat = heat_kit();
    let kit = heat.replacen("use \"sdf-kit\";", "", 1);
    assert!(kit.len() < heat.len(), "the heat kit no longer starts with `use \"sdf-kit\";`");
    format!("{}\n{kit}\n{}\n{}\n", text("../../sdfflatten/flatten.mim", FLATTEN), text("../stage.mim", STAGE), text("../study.mim", STUDY))
}

/// The kit's text. It is the file `WOS_HEAT_KIT` names when that is
/// set: the mutation runner (`tools/mutant`) sets it to run this crate's
/// tests on a kit with one bug put in, with no rebuild for each. With
/// `WOS_LIVE` it is the checkout's file, and otherwise [`HEAT_KIT`].
pub fn heat_kit() -> String {
    let read = |path: &str| std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    match std::env::var("WOS_HEAT_KIT") {
        Ok(path) if !path.is_empty() => read(&path),
        _ if std::env::var("WOS_LIVE").is_ok() => read(&format!("{}/../../../host/web/lessons/sdf-heat-kit.mimas", env!("CARGO_MANIFEST_DIR"))),
        _ => HEAT_KIT.to_string(),
    }
}

/// The interpreter, with [`source`] loaded and run.
pub fn load() -> Kit {
    Kit::load(&source()).unwrap_or_else(|e| panic!("the kit does not load: {e}"))
}

/// A staged heat program, compiled to wasm and instantiated.
pub struct Twin {
    store: Store<()>,
    solve: TypedFunc<(f64, f64, f64, i64, i64), f64>,
    hops: TypedFunc<(f64, f64, f64, i64, i64), i64>,
    /// only a walk on stars counts its meetings with the jacket
    bounces: Option<TypedFunc<(f64, f64, f64, i64, i64), i64>>,
    /// and the walks that ran out of jumps
    lost: Option<TypedFunc<(f64, f64, f64, i64, i64), i64>>,
    /// size of the wasm module
    pub bytes: usize,
}

impl Twin {
    /// Compile `src` (a `program_of` result) and instantiate it. Every
    /// import traps, but one: the staged walk must need none, and a
    /// surface temperature may call `cos` (the slab's does, once a walk).
    pub fn build(src: &str, natives: &Natives) -> Result<Twin, String> {
        let c = sdfflatten::compile(src).map_err(|e| format!("staged source does not compile: {e}\n{src}"))?;
        let e = sdfflatten::codegen(&c, natives)?;
        if !e.skipped.is_empty() {
            return Err(format!("wasmgen skipped {:?}", e.skipped));
        }
        let engine = Engine::default();
        let module = Module::new(&engine, &e.bytes).map_err(|e| format!("module does not validate: {e}"))?;
        let mut store = Store::new(&engine, ());
        let mut imports = Vec::new();
        for imp in module.imports() {
            let ty = imp.ty().func().cloned().ok_or_else(|| format!("non-fn import {}", imp.name()))?;
            let name = imp.name().to_string();
            // an import is named `n<id>_<signature>`; the id names the native
            let id = name.strip_prefix('n').and_then(|r| r.split('_').next()).and_then(|d| d.parse::<u32>().ok());
            let native = id.and_then(|i| natives.names.get(&i)).cloned().unwrap_or_default();
            if native == "float::cos" {
                let cos = |_: Caller<'_, ()>, a: &[Val], r: &mut [Val]| {
                    r[0] = Val::F64(a[0].unwrap_f64().cos().to_bits());
                    Ok(())
                };
                imports.push(Func::new(&mut store, ty, cos).into());
                continue;
            }
            imports.push(Func::new(&mut store, ty, move |_, _, _| panic!("staged code called import {name} ({native})")).into());
        }
        let inst = Instance::new(&mut store, &module, &imports).map_err(|e| format!("instantiate: {e}"))?;
        let mut get = |name: &str| -> Result<Func, String> {
            let export = e.export(name).ok_or_else(|| format!("no export for fn {name}"))?;
            inst.get_func(&mut store, export).ok_or_else(|| format!("no wasm export {export}"))
        };
        let (solve, hops) = (get("solve")?, get("hops")?);
        let (bounces, lost) = (get("bounces").ok(), get("lost").ok());
        Ok(Twin {
            solve: solve.typed(&store).map_err(|e| format!("solve: {e}"))?,
            hops: hops.typed(&store).map_err(|e| format!("hops: {e}"))?,
            bounces: match bounces {
                Some(f) => Some(f.typed(&store).map_err(|e| format!("bounces: {e}"))?),
                None => None,
            },
            lost: match lost {
                Some(f) => Some(f.typed(&store).map_err(|e| format!("lost: {e}"))?),
                None => None,
            },
            store,
            bytes: e.bytes.len(),
        })
    }

    /// The mean surface temperature over `walks` walks from `p`.
    pub fn solve(&mut self, p: [f64; 3], walks: i64, seed: i64) -> f64 {
        self.solve.call(&mut self.store, (p[0], p[1], p[2], walks, seed)).expect("solve traps")
    }

    /// The jumps those same walks take in all.
    pub fn hops(&mut self, p: [f64; 3], walks: i64, seed: i64) -> i64 {
        self.hops.call(&mut self.store, (p[0], p[1], p[2], walks, seed)).expect("hops traps")
    }

    /// The times those same walks meet the jacket in all (zero for a
    /// program with no jacket).
    pub fn bounces(&mut self, p: [f64; 3], walks: i64, seed: i64) -> i64 {
        match &self.bounces {
            Some(f) => f.call(&mut self.store, (p[0], p[1], p[2], walks, seed)).expect("bounces traps"),
            None => 0,
        }
    }

    /// How many of those same walks ran out of jumps (a walk on stars only).
    pub fn lost(&mut self, p: [f64; 3], walks: i64, seed: i64) -> i64 {
        match &self.lost {
            Some(f) => f.call(&mut self.store, (p[0], p[1], p[2], walks, seed)).expect("lost traps"),
            None => 0,
        }
    }
}

/// The heat problems of `study.mim`, by number.
pub const PROBLEMS: [&str; 21] = [
    "shell", "cube", "part", "demo", "peanut", "bore", "pearl", "peanut-half", "part-poly", "rod", "half-cube", "lagged", "cored", "wedge",
    "slab", "plate", "twin-balls", "peanut-z", "half-shell", "ell", "cored-split",
];
/// Problems 0 to 6 have seven different solids; 7 and 8 reuse two of them.
pub const SOLIDS: usize = 7;
/// Problems 0 to 8 hold their whole surface at a temperature.
pub const HELD: usize = 9;
/// Problems 9 to 20 have an insulated jacket (walk on stars).
pub const JACKETED: std::ops::Range<usize> = 9..21;

/// The kit's `temperature` at one point: what `run` in `study.mim` prints.
#[derive(Debug, Clone, Copy)]
pub struct Reading {
    pub t: f64,
    pub err: f64,
    pub hops: i64,
    pub lost: i64,
    pub bounces: i64,
}

/// Calls the kit's walker in the interpreter.
pub fn run(kit: &mut Kit, which: usize, p: [f64; 3], walks: i64, seed: i64) -> Reading {
    let text = kit
        .call::<String>("run", (which as i64, p[0], p[1], p[2], walks, seed))
        .unwrap_or_else(|e| panic!("run({which}): {e}"));
    let f: Vec<&str> = text.split(' ').collect();
    Reading {
        t: f[0].parse().unwrap(),
        err: f[1].parse().unwrap(),
        hops: f[2].parse().unwrap(),
        lost: f[3].parse().unwrap(),
        bounces: f[4].parse().unwrap(),
    }
}

/// The true steady temperature of a problem at `p` (NaN for the two grid problems).
pub fn exact(kit: &mut Kit, which: usize, p: [f64; 3]) -> f64 {
    kit.call::<f64>("exact_of", (which as i64, p[0], p[1], p[2])).unwrap()
}

/// The staged twin of a problem, with the kit's own stopping distance.
pub fn twin(kit: &mut Kit, natives: &Natives, which: usize) -> Twin {
    let eps = kit.call::<f64>("kit_eps", ()).unwrap();
    twin_with(kit, natives, which, 1.0, eps)
}

/// The staged twin with another jump scale or stopping distance.
pub fn twin_with(kit: &mut Kit, natives: &Natives, which: usize, greed: f64, eps: f64) -> Twin {
    let src = kit.call::<String>("program_of", (which as i64, greed, eps)).unwrap();
    Twin::build(&src, natives).unwrap_or_else(|e| panic!("{}: {e}", PROBLEMS[which]))
}

/// The distances of a walk on stars: where it stops at a held surface
/// (`eps`), how far it steps off an insulated wall (`skin`), and how
/// near that wall counts as on it (`touch`); the most jumps a walk may
/// take; and which radius the ball gets near the jacket.
#[derive(Debug, Clone, Copy)]
pub struct StarRules {
    pub eps: f64,
    pub skin: f64,
    pub touch: f64,
    pub max_hops: i64,
    pub ball: Ball,
}

/// The radius a ball gets near the jacket.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ball {
    /// the kit's `star`
    Star,
    /// no rule: clear of the held surface only, a star or not
    Any,
    /// a ball that fits in the jacket, which is all `star` has near a
    /// blend's fillet: walk on spheres with a reflecting skin
    Fits,
}

/// The kit's own distances.
pub fn star_rules(kit: &mut Kit) -> StarRules {
    let get = |kit: &mut Kit, name: &str| kit.call::<f64>(name, ()).unwrap();
    let max_hops = kit.call::<i64>("kit_max_hops", ()).unwrap();
    StarRules { eps: get(kit, "kit_eps"), skin: get(kit, "kit_skin"), touch: get(kit, "kit_touch"), max_hops, ball: Ball::Star }
}

/// The staged source of an insulated problem (9 to 20).
pub fn star_source(kit: &mut Kit, which: usize, r: StarRules) -> String {
    kit.call::<String>("star_program_of", (which as i64, r.eps, r.skin, r.touch, r.max_hops, r.ball as i64)).unwrap()
}

/// The staged source of an insulated problem with its jacket left out.
pub fn bare_source(kit: &mut Kit, which: usize) -> String {
    kit.call::<String>("bare_program_of", (which as i64,)).unwrap()
}

/// One estimate from many seeds, each on its own thread with its own
/// copy of the compiled walk: the mean over the seeds, the standard
/// error of that mean, and the jumps and jacket meetings a walk.
#[derive(Debug, Clone, Copy)]
pub struct Pooled {
    pub t: f64,
    pub err: f64,
    pub hops: f64,
    pub bounces: f64,
    /// the share of the counted walks that ran out of jumps
    pub lost: f64,
}

/// Runs `src` from `p` on seeds `first`, `first + 1000`, ... (`seeds`
/// of them, `walks` walks each), at most `threads` at a time. With
/// `count`, each thread also counts the jumps of its first 20,000 walks.
pub fn pooled(src: &str, p: [f64; 3], walks: i64, seeds: usize, first: i64, threads: usize, count: bool) -> (Pooled, Vec<f64>) {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let out = std::sync::Mutex::new(vec![(0.0f64, 0.0f64, 0.0f64, 0.0f64); seeds]);
    std::thread::scope(|sc| {
        for _ in 0..threads.min(seeds) {
            sc.spawn(|| {
                let natives = Natives::new();
                let mut t = Twin::build(src, &natives).unwrap_or_else(|e| panic!("{e}"));
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= seeds {
                        break;
                    }
                    let seed = first + 1000 * i as i64;
                    let m = t.solve(p, walks, seed);
                    let k = walks.min(20_000);
                    let per = |n: i64| n as f64 / k as f64;
                    let (h, b, l) = if count { (per(t.hops(p, k, seed)), per(t.bounces(p, k, seed)), per(t.lost(p, k, seed))) } else { (0.0, 0.0, 0.0) };
                    out.lock().unwrap()[i] = (m, h, b, l);
                }
            });
        }
    });
    let rows = out.into_inner().unwrap();
    let n = seeds as f64;
    let est: Vec<f64> = rows.iter().map(|r| r.0).collect();
    let m = est.iter().sum::<f64>() / n;
    let var = est.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / (n - 1.0).max(1.0);
    let mean = |f: fn(&(f64, f64, f64, f64)) -> f64| rows.iter().map(f).sum::<f64>() / n;
    let pooled = Pooled { t: m, err: (var / n).sqrt(), hops: mean(|r| r.1), bounces: mean(|r| r.2), lost: mean(|r| r.3) };
    (pooled, est)
}

/// The steady temperature on a lattice, by finite differences: the
/// second oracle, for a solid with no formula.
///
/// The lattice has `n + 1` points a side over [-1, 1]³. `cells` holds,
/// for each point, -1 if it is inside the solid (an unknown) or the
/// surface temperature if it is not (see `lattice_row` in `study.mim`).
/// Each unknown is relaxed toward the mean of its six neighbours
/// (successive over-relaxation) until no value moves by more than
/// `tol`. The surface is the staircase of lattice cells, so the answer
/// is first-order in the spacing.
pub struct Lattice {
    pub n: usize,
    pub t: Vec<f64>,
    inside: Vec<bool>,
    pub sweeps: usize,
}

impl Lattice {
    pub fn read(kit: &mut Kit, which: usize, n: usize) -> Lattice {
        let side = n + 1;
        let mut t = Vec::with_capacity(side * side * side);
        for k in 0..side {
            for j in 0..side {
                let row = kit
                    .call::<Vec<f64>>("lattice_row", (which as i64, n as i64, j as i64, k as i64))
                    .unwrap_or_else(|e| panic!("lattice_row: {e}"));
                t.extend(row);
            }
        }
        let inside: Vec<bool> = t.iter().map(|&v| v < 0.0).collect();
        for (v, &i) in t.iter_mut().zip(&inside) {
            if i {
                *v = 0.5;
            }
        }
        Lattice { n, t, inside, sweeps: 0 }
    }

    pub fn solve(&mut self, tol: f64, max_sweeps: usize) {
        let side = self.n + 1;
        let (sj, sk) = (side, side * side);
        // the best over-relaxation factor for a box this size
        let omega = 2.0 / (1.0 + (std::f64::consts::PI / self.n as f64).sin());
        for sweep in 0..max_sweeps {
            let mut moved: f64 = 0.0;
            for k in 1..self.n {
                for j in 1..self.n {
                    for i in 1..self.n {
                        let c = i + sj * j + sk * k;
                        if !self.inside[c] {
                            continue;
                        }
                        let mean = (self.t[c - 1] + self.t[c + 1] + self.t[c - sj] + self.t[c + sj] + self.t[c - sk] + self.t[c + sk]) / 6.0;
                        let step = omega * (mean - self.t[c]);
                        self.t[c] += step;
                        moved = moved.max(step.abs());
                    }
                }
            }
            self.sweeps = sweep + 1;
            if moved < tol {
                break;
            }
        }
    }

    /// The lattice value at `p` (trilinear between the eight points around it).
    pub fn at(&self, p: [f64; 3]) -> f64 {
        let side = self.n + 1;
        let f = |v: f64| (v + 1.0) * 0.5 * self.n as f64;
        let (fx, fy, fz) = (f(p[0]), f(p[1]), f(p[2]));
        let (i, j, k) = (fx.floor() as usize, fy.floor() as usize, fz.floor() as usize);
        let (ax, ay, az) = (fx - i as f64, fy - j as f64, fz - k as f64);
        let mut sum = 0.0;
        for (dk, wz) in [(0, 1.0 - az), (1, az)] {
            for (dj, wy) in [(0, 1.0 - ay), (1, ay)] {
                for (di, wx) in [(0, 1.0 - ax), (1, ax)] {
                    sum += wx * wy * wz * self.t[(i + di) + side * ((j + dj) + side * (k + dk))];
                }
            }
        }
        sum
    }
}
