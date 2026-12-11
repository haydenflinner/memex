//! `jit::`, scalar Nina compiled to wasm while the page runs.
//!
//! The interpreter reads a distance field about 100,000 times a second,
//! and a picture needs millions of reads. A kit that knows its shape can
//! print the field as straight-line Nina (`sdf-fast-kit`'s `flat`), and
//! this module compiles that text and calls it:
//!
//! ```lina
//! let pixels = jit::raster(src, 128, 128, [yaw, pitch])   // [int]!
//! let d = jit::call(src, "shape", [0.0, 0.0, 0.0])        // float!
//! let sums = jit::map(src, "more", n, n, sums, [walks])   // [float]!
//! ```
//!
//! `jit::raster` calls the source's `fn pixel(u: float, v: float, ..)`
//! once at the centre of each cell of a `cols` by `rows` grid over
//! `[-1, 1]²`, row 0 at the bottom, and returns the list an
//! `Img::Raster` takes. `pixel` returns the colour as an int, or as a
//! float that holds one (the host drops the fraction). `jit::call`
//! calls one fn of float parameters.
//!
//! `jit::map` is the grid call for a picture that carries a number in
//! each cell from one run to the next: a sum that grows, a field that
//! relaxes. It calls the named `fn f(i: float, j: float, v: float, ..)`
//! at every cell, where `(i, j)` is the cell's column and row and `v`
//! is the number the caller holds for that cell, and returns the new
//! numbers. `jit::map_int` is the same call with each result cut to an
//! int: the pixels, when `f` returns a colour.
//!
//! The source compiles against [`lina::library::scalar`]: floats, ints,
//! bools and fns, with none of std's Mimas sources, so a compile costs
//! milliseconds. `mimas-wasmgen` emits the module. The float methods
//! that are not one wasm instruction (`sin`, `to_int`, `round`, …) are
//! imports, and both hosts fill them with the Rust functions the
//! interpreter calls, so a compiled program gives the interpreter's
//! bits. That is what lets a page check one against the other with
//! `==`.
//!
//! Two hosts run the module: wasmtime in a native build, and the
//! browser's own `WebAssembly` in a wasm32 build (the eval worker). A
//! module is cached by its source text, so the views of a turntable
//! compile once and an unchanged shape does not compile again.
//!
//! A kit may write the pixel loop in Nina too, in the same source as
//! the fns it calls (`__jit_raster` and `__jit_raster_pass` for a
//! picture, `__jit_map_<name>` for a cell map). The host calls that loop
//! once for a pass, copies the result array out of the jit module's
//! memory, and merges the progressive passes. A source without those
//! entry points still works: this crate runs the loop itself, one wasm
//! call a cell. An import still costs a crossing, so a `pixel` that is
//! called a million times should use only what wasm has an instruction
//! for: arithmetic, `sqrt`, `abs`, `min`, `max`, `floor`, the float
//! `clamp`.
//!
//! Limit: the compiled code has no op budget. A source whose loop never
//! ends hangs the worker; the kits bound every loop by a step count.
// r[impl page.jit]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use lina::native;
use lina::vm::Ctx;
use lina::vm::api::Api;
use lina::vm::conversion::Raisable;
use lina_wasmgen::{MathNatives, Opts, math_op, wfull::emit_waffle_ir};
use web_time::Instant;

/// The most pixels one `jit::raster` call makes: `Img::Raster`'s cap.
pub const MAX_CELLS: i64 = 4_194_304;

/// How many compiled sources a thread keeps, in each of its two stores
/// (see [`set_background`]).
const KEEP: usize = 8;

/// How many pixels of finished pictures a thread keeps in each store,
/// over all of them.
const KEEP_PIXELS: usize = 2 * MAX_CELLS as usize;

/// A float method a compiled program may import.
#[derive(Clone, Copy)]
pub(crate) enum HostFn {
    F1(fn(f64) -> f64),
    F2(fn(f64, f64) -> f64),
    ToInt(fn(f64) -> i64),
    I1(fn(i64) -> i64),
    I2(fn(i64, i64) -> i64),
    /// `int::clamp`, which faults when `lo > hi`
    IClamp,
}

/// A value on its way into or out of an import. wasm hands an import
/// an `f64` or an `i64`, and an `i64` is an int or a float's bits (see
/// [`Wire`]); the host fn knows which it wants.
#[derive(Clone, Copy)]
pub(crate) enum Num {
    F(f64),
    I(i64),
}

impl Num {
    fn float(self) -> f64 {
        match self {
            Num::F(f) => f,
            Num::I(bits) => f64::from_bits(bits as u64),
        }
    }
    fn int(self) -> i64 {
        match self {
            Num::F(f) => f as i64,
            Num::I(i) => i,
        }
    }
    /// This value as an `i64` on the wire: an int as it is, a float as its bits.
    pub(crate) fn word(self) -> i64 {
        match self {
            Num::F(f) => f.to_bits() as i64,
            Num::I(i) => i,
        }
    }
    /// This value as an `f64` on the wire.
    pub(crate) fn wire_float(self) -> f64 {
        match self {
            Num::F(f) => f,
            Num::I(i) => i as f64,
        }
    }
}

impl HostFn {
    /// Call the native with what wasm handed the import.
    pub(crate) fn apply(self, a: &[Num]) -> Result<Num, &'static str> {
        let at = |k: usize| a.get(k).copied().ok_or("an import called with too few values");
        Ok(match self {
            HostFn::F1(g) => Num::F(g(at(0)?.float())),
            HostFn::F2(g) => Num::F(g(at(0)?.float(), at(1)?.float())),
            HostFn::ToInt(g) => Num::I(g(at(0)?.float())),
            HostFn::I1(g) => Num::I(g(at(0)?.int())),
            HostFn::I2(g) => Num::I(g(at(0)?.int(), at(1)?.int())),
            HostFn::IClamp => {
                // `int::clamp` as the library has it
                let (n, lo, hi) = (at(0)?.int(), at(1)?.int(), at(2)?.int());
                if lo > hi {
                    return Err("clamp requires lo <= hi");
                }
                Num::I(n.clamp(lo, hi))
            }
        })
    }
}

/// The Rust function behind a native of `library::scalar`, by its name.
/// Each body is the body `mimas/crates/library/src/methods/float.rs`
/// or `int.rs` has, so the compiled program and the interpreter agree to the bit.
// r[impl page.jit.exact]
fn host_fn(name: &str) -> Option<HostFn> {
    Some(match name {
        "float::sqrt" => HostFn::F1(f64::sqrt),
        "float::sin" => HostFn::F1(f64::sin),
        "float::cos" => HostFn::F1(f64::cos),
        "float::tan" => HostFn::F1(f64::tan),
        "float::asin" => HostFn::F1(f64::asin),
        "float::acos" => HostFn::F1(f64::acos),
        "float::atan" => HostFn::F1(f64::atan),
        "float::exp" => HostFn::F1(f64::exp),
        "float::ln" => HostFn::F1(f64::ln),
        "float::round" => HostFn::F1(f64::round),
        "float::ceil" => HostFn::F1(f64::ceil),
        "float::atan2" => HostFn::F2(f64::atan2),
        "float::pow" => HostFn::F2(f64::powf),
        "float::hypot" => HostFn::F2(f64::hypot),
        "float::to_int" => HostFn::ToInt(|n| n as i64),
        "int::abs" => HostFn::I1(i64::abs),
        "int::min" => HostFn::I2(i64::min),
        "int::max" => HostFn::I2(i64::max),
        "int::clamp" => HostFn::IClamp,
        _ => return None,
    })
}

/// The natives of `library::scalar`: names by id, and the ones wasmgen
/// emits inline. Ids depend on the library, so this table and the
/// compile must use the same one.
struct Natives {
    names: HashMap<u32, String>,
    math: MathNatives,
}

impl Natives {
    fn scalar() -> Natives {
        let lib = lina::Vm::new().install_library(lina::library::scalar);
        let mut names = HashMap::new();
        let mut math = MathNatives::new();
        for (id, e) in lib.natives() {
            let name = match e {
                api::ApiEntry::Function(f) => format!("{}::{}", f.module.join("::"), f.name),
                api::ApiEntry::Method(m) => format!("{}::{}", m.recv_ty, m.name),
                _ => format!("native {id:?}"),
            };
            let k = id.index() as u32;
            if let Some(op) = math_op(&name) {
                math.insert(k, op);
            }
            names.insert(k, name);
        }
        Natives { names, math }
    }
    /// The native an import `n{id}_{params}_{ret}` stands for.
    fn of_import(&self, import: &str) -> String {
        import
            .strip_prefix('n')
            .and_then(|s| s.split('_').next())
            .and_then(|id| id.parse::<u32>().ok())
            .and_then(|id| self.names.get(&id).cloned())
            .unwrap_or_else(|| import.to_string())
    }
}

/// A value a compiled fn returns.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Out {
    Int(i64),
    Float(f64),
}

// r[impl page.jit.wire]
/// How wasm carries one value of an exported fn. wasmgen picks the
/// class from how the body uses the value, not from the declared type:
/// a float the body only passes on travels as its bits in an `i64`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Wire {
    F64,
    I64,
}

/// One argument, in the form its parameter's [`Wire`] wants.
#[derive(Clone, Copy)]
pub(crate) enum Arg {
    F(f64),
    W(i64),
}

/// A fn the source declares that a host may call: its export, how many
/// floats it takes, whether it returns an int, and its wasm types.
struct Entry {
    export: String,
    params: Vec<Wire>,
    result: Wire,
    returns_int: bool,
}

/// The `(params, result)` of each exported fn of a wasm module, by
/// export name. It reads the type, import, function and export
/// sections, and skips the rest. An export whose types are not `f64`
/// and `i64` with one result is left out.
fn export_types(bytes: &[u8]) -> HashMap<String, (Vec<Wire>, Wire)> {
    fn leb(b: &[u8], at: &mut usize) -> Option<u32> {
        let (mut v, mut shift) = (0u32, 0);
        loop {
            let byte = *b.get(*at)?;
            *at += 1;
            v |= ((byte & 0x7f) as u32).checked_shl(shift)?;
            if byte & 0x80 == 0 {
                return Some(v);
            }
            shift += 7;
        }
    }
    fn name(b: &[u8], at: &mut usize) -> Option<String> {
        let n = leb(b, at)? as usize;
        let s = std::str::from_utf8(b.get(*at..*at + n)?).ok()?.to_string();
        *at += n;
        Some(s)
    }
    fn limits(b: &[u8], at: &mut usize) -> Option<()> {
        let flags = leb(b, at)?;
        leb(b, at)?;
        if flags & 1 == 1 {
            leb(b, at)?;
        }
        Some(())
    }
    fn wire(byte: u8) -> Option<Wire> {
        match byte {
            0x7c => Some(Wire::F64),
            0x7e => Some(Wire::I64),
            _ => None,
        }
    }
    fn read(b: &[u8]) -> Option<HashMap<String, (Vec<Wire>, Wire)>> {
        // each fn type, or None when it is not a shape a host calls
        let mut types: Vec<Option<(Vec<Wire>, Wire)>> = Vec::new();
        // the type index of each fn, imports first
        let mut fns: Vec<u32> = Vec::new();
        let mut out = HashMap::new();
        let mut at = 8;
        while at < b.len() {
            let id = b[at];
            at += 1;
            let size = leb(b, &mut at)? as usize;
            let end = at + size;
            let mut p = at;
            match id {
                1 => {
                    for _ in 0..leb(b, &mut p)? {
                        if *b.get(p)? != 0x60 {
                            return None;
                        }
                        p += 1;
                        let np = leb(b, &mut p)? as usize;
                        let params: Option<Vec<Wire>> = b.get(p..p + np)?.iter().map(|x| wire(*x)).collect();
                        p += np;
                        let nr = leb(b, &mut p)? as usize;
                        let results = b.get(p..p + nr)?;
                        p += nr;
                        types.push(match (params, results) {
                            (Some(ps), [r]) => wire(*r).map(|r| (ps, r)),
                            _ => None,
                        });
                    }
                }
                2 => {
                    for _ in 0..leb(b, &mut p)? {
                        name(b, &mut p)?;
                        name(b, &mut p)?;
                        let kind = *b.get(p)?;
                        p += 1;
                        match kind {
                            0 => fns.push(leb(b, &mut p)?),
                            1 => {
                                p += 1;
                                limits(b, &mut p)?;
                            }
                            2 => limits(b, &mut p)?,
                            3 => p += 2,
                            _ => return None,
                        }
                    }
                }
                3 => {
                    for _ in 0..leb(b, &mut p)? {
                        fns.push(leb(b, &mut p)?);
                    }
                }
                7 => {
                    for _ in 0..leb(b, &mut p)? {
                        let n = name(b, &mut p)?;
                        let kind = *b.get(p)?;
                        p += 1;
                        let idx = leb(b, &mut p)? as usize;
                        if kind == 0 {
                            if let Some(Some(t)) = fns.get(idx).and_then(|t| types.get(*t as usize)) {
                                out.insert(n, t.clone());
                            }
                        }
                    }
                }
                _ => {}
            }
            at = end;
        }
        Some(out)
    }
    read(bytes).unwrap_or_default()
}

/// One source, compiled and loaded.
struct Built {
    src: String,
    /// BLAKE3 hex of `src`, the metrics registry's source key.
    hash: String,
    /// The emitted module's size in bytes.
    bytes: usize,
    /// the fns a host may call, by name
    entries: HashMap<String, Result<Entry, String>>,
    /// fn bodies wasmgen could not emit, as `name: reason`
    skipped: Vec<String>,
    module: backend::Module,
}

/// One finished picture: the module, the grid and the floats that made
/// it. A compiled `pixel` reads nothing but its arguments, so the same
/// call gives the same pixels.
struct Shot {
    built: Rc<Built>,
    cols: i64,
    rows: i64,
    args: Vec<u64>,
    pixels: Rc<Vec<i64>>,
}

/// What the last `jit::` call on this thread cost, in ms.
#[derive(Clone, Copy, Default, Debug)]
pub struct Cost {
    /// Mimas parse, solve, lower and optimize; 0 on a cache hit
    pub compile: f64,
    /// wasmgen emit; 0 on a cache hit
    pub emit: f64,
    /// the host's own compile of the module; 0 on a cache hit
    pub load: f64,
    /// instantiate and every call
    pub run: f64,
    /// the emitted module's size in bytes
    pub bytes: f64,
    /// calls made
    pub calls: f64,
}

/// The compiled sources and the finished pictures of one kind of pass,
/// each list with the last one used first.
struct Store {
    built: Vec<Rc<Built>>,
    shots: Vec<Shot>,
}

impl Store {
    const fn new() -> Store {
        Store { built: Vec::new(), shots: Vec::new() }
    }
    fn keep_built(&mut self, b: Rc<Built>) -> Vec<Rc<Built>> {
        self.built.insert(0, b);
        if self.built.len() > KEEP { self.built.split_off(KEEP) } else { Vec::new() }
    }
    fn keep_shot(&mut self, s: Shot) {
        self.shots.insert(0, s);
        let mut held = 0;
        self.shots.retain(|s| {
            held += s.pixels.len();
            held <= KEEP_PIXELS
        });
    }
}

/// One `jit::raster` call a picture's `draw` made: its grid and its pixels.
pub(crate) struct RasterCall {
    pub cols: i64,
    pub rows: i64,
    pub pixels: Rc<Vec<i64>>,
}

thread_local! {
    static NATIVES: Natives = Natives::scalar();
    /// What the page's own passes compiled and drew.
    static OWN: RefCell<Store> = const { RefCell::new(Store::new()) };
    /// What background passes compiled and drew (see [`set_background`]).
    static BACK: RefCell<Store> = const { RefCell::new(Store::new()) };
    static BACKGROUND: Cell<bool> = const { Cell::new(false) };
    /// The binding whose picture the live pass draws now, with the
    /// rasters its `draw` has asked for (see [`begin_owner`]).
    static OWNER: RefCell<Option<(String, Vec<RasterCall>)>> = const { RefCell::new(None) };
    static LAST: Cell<Cost> = const { Cell::new(Cost { compile: 0.0, emit: 0.0, load: 0.0, run: 0.0, bytes: 0.0, calls: 0.0 }) };
}

/// Mark the passes that follow as background work (`true`) or as the
/// page's own (`false`).
///
/// A host runs a page's text for the page (the live pass, the checks),
/// and it also runs changed copies of the text to learn what each
/// constant moves (a probe). One probe sweep compiles more sources than
/// a store keeps. With one store, the sweep dropped the page's own
/// module and pictures, and the next edit to a view compiled the same
/// shape again. So background passes keep what they make in a store of
/// their own. They may read the page's store, and they do not change its
/// order.
// r[impl page.jit.cache.background]
pub fn set_background(on: bool) {
    BACKGROUND.set(on);
}

/// The live pass is about to draw the picture of the top-level binding
/// `name`. Until [`end_owner`], each `jit::raster` call is recorded, and
/// a host that paints a picture while its rays run learns which binding
/// the pixels belong to.
pub(crate) fn begin_owner(name: &str) {
    OWNER.set(Some((name.to_string(), Vec::new())));
}

/// The `jit::raster` calls since [`begin_owner`], in call order.
pub(crate) fn end_owner() -> Vec<RasterCall> {
    OWNER.take().map(|(_, calls)| calls).unwrap_or_default()
}

/// The cost of the last `jit::` call on this thread.
pub fn last_cost() -> Cost {
    LAST.get()
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// Count and report the modules `keep_built` dropped from `store`.
fn note_cache_evictions(store: &str, evicted: Vec<Rc<Built>>) {
    for b in evicted {
        crate::metrics::count(&format!("jit.cache.{store}.evictions"), 1);
        crate::metrics::event(
            "jit.cache.evict",
            [
                ("store".to_string(), store.to_string()),
                ("source".to_string(), b.hash.clone()),
                ("bytes".to_string(), b.bytes.to_string()),
            ],
        );
    }
}

/// The cache's answer for one lookup, counted against the store that
/// answered it (or against the active store when neither had the source).
fn note_cache_lookup(store: &str, hit: bool) {
    let outcome = if hit { "hits" } else { "misses" };
    crate::metrics::count(&format!("jit.cache.{store}.{outcome}"), 1);
}

/// Aggregate one high-level jit use, then keep the legacy last-cost read.
fn note_use(b: &Built, cost: Cost) {
    let calls = cost.calls as u64;
    crate::metrics::time_ms("jit.run", cost.run);
    crate::metrics::count("jit.calls", calls);
    crate::metrics::jit_used(&b.hash, b.bytes, cost.run, calls);
    LAST.set(cost);
}

/// Compile `src`, or find it in the cache. `cost` gets the three compile
/// phases when the source is new.
// r[impl page.jit.cache]
fn build(src: &str, cost: &mut Cost) -> Result<Rc<Built>, String> {
    let background = BACKGROUND.get();
    // the page's store first. A background pass reads it and leaves its
    // order alone.
    let own = OWN.with_borrow_mut(|c| {
        let at = c.built.iter().position(|b| b.src == src)?;
        if background {
            return Some(c.built[at].clone());
        }
        let b = c.built.remove(at);
        c.built.insert(0, b.clone());
        Some(b)
    });
    if let Some(b) = own {
        note_cache_lookup("own", true);
        return Ok(b);
    }
    // then the background store. The page's own pass takes the module
    // over: a probe compiled the text the page now holds.
    let back = BACK.with_borrow_mut(|c| {
        let at = c.built.iter().position(|b| b.src == src)?;
        let b = c.built.remove(at);
        if background {
            c.built.insert(0, b.clone());
        }
        Some(b)
    });
    if let Some(b) = back {
        note_cache_lookup("back", true);
        if !background {
            let evicted = OWN.with_borrow_mut(|c| c.keep_built(b.clone()));
            note_cache_evictions("own", evicted);
        }
        return Ok(b);
    }
    note_cache_lookup(if background { "back" } else { "own" }, false);
    let hash = blake3::hash(src.as_bytes()).to_hex().to_string();
    let t = Instant::now();
    // r[impl page.jit.scalar]
    let (program, ir, _sources) = lina::Vm::compile_parts_ir(&[("jit", src)], lina::library::scalar).map_err(|e| format!("jit: the source does not compile: {e}"))?;
    cost.compile = ms(t);
    let t = Instant::now();
    let w = NATIVES
        .with(|n| emit_waffle_ir(&ir, &program.strs, &Opts::default(), None, Some(&n.math), 0, 0))
        .map_err(|e| format!("jit: wasmgen: {e}"))?;
    cost.emit = ms(t);
    let mut names = HashMap::new();
    for (n, f) in &program.root.functions {
        names.insert(f.body.index(), n.clone());
    }
    let types = export_types(&w.bytes);
    let mut entries = HashMap::new();
    for b in &w.bodies {
        let Some(name) = names.get(&b.body) else {
            continue;
        };
        let header = &program.root.functions[name].header;
        let entry = (|| {
            let (params, result) = types.get(&b.name).cloned().ok_or_else(|| format!("jit: `{name}` has a value compiled code cannot hand to a host"))?;
            // `__jit_*` entry points are the host's batch ABI: a kit writes
            // them in Nina, and they hand back a wasm array object. They are
            // not page-facing fns, so the scalar result rule does not apply.
            if name.starts_with("__jit_") {
                return Ok(Entry {
                    export: b.name.clone(),
                    params,
                    result,
                    returns_int: true,
                });
            }
            if header.parameters.iter().any(|p| p.ty != shared::Ty::Float) {
                return Err(format!("jit: every parameter of `{name}` must be a float"));
            }
            let returns_int = match &*header.return_ty {
                shared::Ty::Float => false,
                shared::Ty::Int => true,
                _ => return Err(format!("jit: `{name}` must return a float or an int")),
            };
            Ok(Entry {
                export: b.name.clone(),
                params,
                result,
                returns_int,
            })
        })();
        entries.insert(name.clone(), entry);
    }
    let skipped = w
        .skipped
        .iter()
        .map(|s| format!("{}: {}", names.get(&s.body).cloned().unwrap_or_else(|| format!("b{}", s.body)), s.reason))
        .collect();
    let t = Instant::now();
    let module = backend::Module::new(&w.bytes)?;
    cost.load = ms(t);
    cost.bytes = w.bytes.len() as f64;
    let built = Rc::new(Built {
        src: src.to_string(),
        hash: hash.clone(),
        bytes: w.bytes.len(),
        entries,
        skipped,
        module,
    });
    crate::metrics::time_ms("jit.compile", cost.compile);
    crate::metrics::time_ms("jit.emit", cost.emit);
    crate::metrics::time_ms("jit.load", cost.load);
    crate::metrics::jit_compiled(&hash, w.bytes.len(), cost.compile, cost.emit, cost.load);
    let store_name = if background { "back" } else { "own" };
    crate::metrics::event(
        "jit.module.compile",
        [
            ("source".to_string(), hash.clone()),
            ("bytes".to_string(), w.bytes.len().to_string()),
            ("store".to_string(), store_name.to_string()),
        ],
    );
    for skipped in &built.skipped {
        let (name, reason) = skipped.split_once(':').unwrap_or((skipped, ""));
        crate::metrics::event(
            "jit.wasmgen.skip",
            [
                ("source".to_string(), hash.clone()),
                ("fn".to_string(), name.trim().to_string()),
                ("reason".to_string(), reason.trim().to_string()),
            ],
        );
    }
    let store = if background { &BACK } else { &OWN };
    let evicted = store.with_borrow_mut(|c| c.keep_built(built.clone()));
    note_cache_evictions(store_name, evicted);
    Ok(built)
}

// r[impl page.jit.raise]
/// The entry for fn `name`, or why the module has none.
fn entry<'a>(b: &'a Built, name: &str) -> Result<&'a Entry, String> {
    if let Some(e) = b.entries.get(name) {
        return e.as_ref().map_err(String::clone);
    }
    let prefix = format!("{name}:");
    match b.skipped.iter().find(|s| s.starts_with(&prefix)) {
        Some(s) => Err(format!(
            "jit: `{name}` uses something compiled code cannot do ({s}); a jit source holds floats, ints, bools and fns only"
        )),
        None => Err(format!("jit: the source has no `fn {name}`")),
    }
}

/// Fill the module's imports: a known float method gets its Rust
/// function, and any other import traps with its name when called.
fn instance<'a>(b: &'a Built, name: &str) -> Result<Running<'a>, String> {
    let entry = entry(b, name)?;
    let inst = NATIVES.with(|n| {
        b.module.instantiate(&entry.export, &|import| {
            let native = n.of_import(import);
            (host_fn(&native), native)
        })
    })?;
    Ok(Running {
        inst,
        entry,
        name: name.to_string(),
        args: Vec::with_capacity(entry.params.len()),
    })
}

/// One instance and the fn it will call.
struct Running<'a> {
    inst: backend::Instance,
    entry: &'a Entry,
    name: String,
    args: Vec<Arg>,
}

impl Running<'_> {
    /// Numeric arguments in the wire form this export takes.
    fn wire_args(&mut self, args: &[f64]) -> Result<(), String> {
        let e = self.entry;
        if args.len() != e.params.len() {
            return Err(format!("jit: `{}` takes {} floats, and the call gives {}", self.name, e.params.len(), args.len()));
        }
        self.args.clear();
        self.args.extend(e.params.iter().zip(args).map(|(w, a)| match w {
            Wire::F64 => Arg::F(*a),
            Wire::I64 => Arg::W(a.to_bits() as i64),
        }));
        Ok(())
    }

    /// One scalar call, read by the type the source declares.
    fn call(&mut self, args: &[f64]) -> Result<Out, String> {
        self.wire_args(args)?;
        let e = self.entry;
        let raw = self.inst.call(&self.args).map_err(|m| format!("jit: `{}` stopped: {m}", self.name))?;
        Ok(match (raw, e.result, e.returns_int) {
            (Out::Int(i), Wire::I64, true) => Out::Int(i),
            (Out::Int(bits), Wire::I64, false) => Out::Float(f64::from_bits(bits as u64)),
            (Out::Float(f), Wire::F64, false) => Out::Float(f),
            _ => {
                return Err(format!("jit: `{}` returned a value the host cannot read", self.name));
            }
        })
    }

    /// One host-ABI call. The caller reads the raw result itself; a batch
    /// entry point's `i64` is a wasm array object, not an int value.
    fn call_raw(&mut self, args: &[Arg]) -> Result<Out, String> {
        if args.len() != self.entry.params.len() {
            return Err(format!("jit: `{}` takes {} values, and the call gives {}", self.name, self.entry.params.len(), args.len()));
        }
        self.inst.call(args).map_err(|m| format!("jit: `{}` stopped: {m}", self.name))
    }
}

/// Numeric arguments for a host-ABI call, in the export's wire form.
fn numeric_args(entry: &Entry, vals: &[f64]) -> Vec<Arg> {
    entry
        .params
        .iter()
        .zip(vals)
        .map(|(w, a)| match w {
            Wire::F64 => Arg::F(*a),
            Wire::I64 => Arg::W(a.to_bits() as i64),
        })
        .collect()
}

/// Call a batch export whose result is a wasm array object, and answer
/// the object's address in the module's memory.
fn call_array_ptr(inst: &mut Running<'_>, args: Vec<Arg>) -> Result<i64, String> {
    match inst.call_raw(&args)? {
        Out::Int(p) if p > 0 => Ok(p),
        _ => Err(format!("jit: `{}` did not return a wasm array", inst.name)),
    }
}

/// Call a batch export whose result is a wasm array object, and copy the
/// array's element words out of the module's memory.
fn call_word_array(inst: &mut Running<'_>, args: Vec<Arg>) -> Result<Vec<u64>, String> {
    let ptr = call_array_ptr(inst, args)?;
    let out = inst.inst.read_array(ptr)?;
    // The jit ABI has no free. A batch array is copied out here, after
    // which nothing in the module can still need the pass's heap objects;
    // the next call may reuse the memory. Baked statics sit below the
    // first heap pointer and are not touched.
    inst.inst.reset_heap();
    Ok(out)
}

/// `name(args)` in `src`: one call.
pub fn call_src(src: &str, name: &str, args: &[f64]) -> Result<Out, String> {
    if name.starts_with("__jit_") {
        return Err(format!("jit: `{name}` is an internal batch entry point, not a scalar call"));
    }
    let mut cost = Cost::default();
    let b = build(src, &mut cost)?;
    let t = Instant::now();
    let mut inst = instance(&b, name)?;
    let out = inst.call(args);
    cost.run = ms(t);
    cost.calls = 1.0;
    note_use(&b, cost);
    out
}

/// A batch export by name, when it has the shape the host ABI expects.
fn batch_instance<'a>(b: &'a Built, name: &str, params: usize) -> Option<Running<'a>> {
    instance(b, name).ok().filter(|r| r.entry.params.len() == params)
}

/// The step of the first progressive pass: the largest power of two, at
/// most 16, that leaves 24 cells on the long side.
fn first_step(cols: i64, rows: i64) -> i64 {
    let mut s = 1;
    while s < 16 && cols.max(rows) / (s * 2) >= 24 {
        s *= 2;
    }
    s
}

/// A scalar pixel result as the word a wasm array of its values carries:
/// an int as its bits, a float as its bits.
fn word_of_out(out: Out) -> u64 {
    match out {
        Out::Int(i) => i as u64,
        Out::Float(f) => f.to_bits(),
    }
}

/// One array word as the pixel int `jit::raster` returns. The declared
/// type decides the read: ints are already ints, floats are cut as `as i64`.
fn int_of_word(word: u64, returns_int: bool) -> i64 {
    if returns_int { word as i64 } else { f64::from_bits(word) as i64 }
}

/// One array word as the float `jit::map` returns.
#[cfg(target_arch = "wasm32")]
fn float_of_word(word: u64, returns_int: bool) -> f64 {
    if returns_int { word as i64 as f64 } else { f64::from_bits(word) }
}

/// Merge one compact pass into the whole grid. `vals` is in the order the
/// pass reads cells: row order, skipping the cells every earlier pass read.
fn merge_pass(out: &mut [u64], vals: &[u64], cols: i64, rows: i64, step: i64, before: i64) -> Result<(), String> {
    let mut at = 0;
    let mut j = 0;
    while j < rows {
        let row_read = before != 0 && j % before == 0;
        let mut i = 0;
        while i < cols {
            if !(row_read && i % before == 0) {
                if at >= vals.len() {
                    return Err(format!("jit: a pass ended early at cell ({i}, {j})"));
                }
                let k = (j * cols + i) as usize;
                out[k] = vals[at];
                at += 1;
            }
            i += step;
        }
        j += step;
    }
    if at != vals.len() {
        return Err(format!("jit: a pass returned {} cells for {} it reads", vals.len(), at));
    }
    Ok(())
}

/// The picture after the pass of `step`, top row first: each cell shows
/// the nearest cell whose row and column are multiples of `step`.
fn picture_at(words: &[u64], returns_int: bool, cols: i64, rows: i64, step: i64) -> Vec<u8> {
    let (cols, rows, step) = (cols as usize, rows as usize, step as usize);
    let near = |k: usize, n: usize| {
        let c = ((k as f64 / step as f64).round() as usize) * step;
        if c < n { c } else { c - step }
    };
    let col_of: Vec<usize> = (0..cols).map(|i| near(i, cols)).collect();
    let mut out = vec![0u8; cols * rows * 4];
    for j in 0..rows {
        let from = near(j, rows) * cols;
        let mut at = (rows - 1 - j) * cols * 4;
        for i in 0..cols {
            let p = int_of_word(words[from + col_of[i]], returns_int);
            out[at..at + 4].copy_from_slice(&crate::raster_rgba(p));
            at += 4;
        }
    }
    out
}

#[cfg(target_arch = "wasm32")]
fn preview_hook() -> bool {
    use wasm_bindgen::JsCast;
    js_sys::Reflect::get(&js_sys::global(), &wasm_bindgen::JsValue::from_str("__litJitPreview"))
        .ok()
        .and_then(|v| v.dyn_into::<js_sys::Function>().ok())
        .is_some()
}

#[cfg(not(target_arch = "wasm32"))]
fn preview_hook() -> bool {
    false
}

#[cfg(target_arch = "wasm32")]
fn emit_preview(owner: &str, n: u32, cols: i64, rows: i64, step: i64, rgba: &[u8]) -> Result<(), String> {
    use js_sys::{Function, Object, Reflect, Uint8Array};
    use wasm_bindgen::{JsCast, JsValue};
    let run: Function = Reflect::get(&js_sys::global(), &JsValue::from_str("__litJitPreview"))
        .ok()
        .and_then(|v| v.dyn_into::<Function>().ok())
        .ok_or_else(|| "jit: no preview listener".to_string())?;
    let p = Object::new();
    Reflect::set(&p, &"kind".into(), &"raster".into()).ok();
    Reflect::set(&p, &"owner".into(), &JsValue::from_str(owner)).ok();
    Reflect::set(&p, &"n".into(), &JsValue::from_f64(n as f64)).ok();
    Reflect::set(&p, &"cols".into(), &JsValue::from_f64(cols as f64)).ok();
    Reflect::set(&p, &"rows".into(), &JsValue::from_f64(rows as f64)).ok();
    Reflect::set(&p, &"step".into(), &JsValue::from_f64(step as f64)).ok();
    Reflect::set(&p, &"rgba".into(), &Uint8Array::from(rgba).into()).ok();
    run.call1(&JsValue::NULL, &p).map(|_| ()).map_err(|e| {
        e.dyn_ref::<js_sys::Error>()
            .map(|e| String::from(e.message()))
            .or_else(|| e.as_string())
            .unwrap_or_else(|| format!("{e:?}"))
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn emit_preview(_owner: &str, _n: u32, _cols: i64, _rows: i64, _step: i64, _rgba: &[u8]) -> Result<(), String> {
    Ok(())
}

/// Hand the picture after one pass to the host that shows it, when one listens.
fn show_preview(words: &[u64], returns_int: bool, cols: i64, rows: i64, step: i64, tag: &Option<(String, u32)>) -> Result<(), String> {
    if !preview_hook() {
        return Ok(());
    }
    let Some((owner, n)) = tag else { return Ok(()) };
    let rgba = picture_at(words, returns_int, cols, rows, step);
    emit_preview(owner, *n, cols, rows, step, &rgba)
}

/// Numeric arguments after a leading array argument of a batch export.
#[cfg(target_arch = "wasm32")]
fn numeric_tail_args(entry: &Entry, vals: &[f64]) -> Vec<Arg> {
    entry
        .params
        .iter()
        .skip(1)
        .zip(vals)
        .map(|(w, a)| match w {
            Wire::F64 => Arg::F(*a),
            Wire::I64 => Arg::W(a.to_bits() as i64),
        })
        .collect()
}

/// `pixel(u, v, args..)` in `src` at every cell centre of a `cols` by
/// `rows` grid over `[-1, 1]²`, row 0 at the bottom.
// r[impl page.jit.raster]
pub fn raster_src(src: &str, cols: i64, rows: i64, args: &[f64]) -> Result<Vec<i64>, String> {
    if cols < 1 || rows < 1 {
        return Err(format!("jit::raster: cols and rows must be 1 or more, got {cols} by {rows}"));
    }
    if cols.saturating_mul(rows) > MAX_CELLS {
        return Err(format!("jit::raster: {cols} by {rows} is more than {MAX_CELLS} pixels"));
    }
    let mut cost = Cost::default();
    let b = build(src, &mut cost)?;
    // a page runs its code more than once for one edit (the live pass,
    // then the checks): the second run gets the first run's picture
    // r[impl page.jit.cache]
    let bits: Vec<u64> = args.iter().map(|a| a.to_bits()).collect();
    let background = BACKGROUND.get();
    let same = |s: &Shot| Rc::ptr_eq(&s.built, &b) && s.cols == cols && s.rows == rows && s.args == bits;
    let kept = OWN
        .with_borrow_mut(|c| {
            let at = c.shots.iter().position(same)?;
            if background {
                return Some(c.shots[at].pixels.clone());
            }
            let s = c.shots.remove(at);
            let px = s.pixels.clone();
            c.shots.insert(0, s);
            Some(px)
        })
        .or_else(|| {
            let s = BACK.with_borrow_mut(|c| {
                let at = c.shots.iter().position(same)?;
                Some(c.shots.remove(at))
            })?;
            let px = s.pixels.clone();
            let store = if background { &BACK } else { &OWN };
            store.with_borrow_mut(|c| c.keep_shot(s));
            Some(px)
        });
    // which picture of which binding this is, for a host that paints
    // the pixels while the rays run
    let tag = OWNER.with_borrow(|o| o.as_ref().map(|(name, calls)| (name.clone(), calls.len() as u32)));
    let note = |pixels: &Rc<Vec<i64>>| {
        OWNER.with_borrow_mut(|o| {
            if let Some((_, calls)) = o {
                calls.push(RasterCall { cols, rows, pixels: pixels.clone() });
            }
        })
    };
    if let Some(px) = kept {
        note_use(&b, cost);
        note(&px);
        return Ok((*px).clone());
    }
    let t = Instant::now();
    let mut inst = instance(&b, "pixel")?;
    if inst.entry.params.len() != 2 + args.len() {
        return Err(format!("jit: `pixel` takes {} floats, and the call gives u, v and {}", inst.entry.params.len(), args.len()));
    }
    let returns_int = inst.entry.returns_int;
    let n = (cols * rows) as usize;
    let wants_preview = tag.is_some() && preview_hook();
    let mut words: Option<Vec<u64>> = None;

    // r[impl page.jit.grid]
    // A kit may write the grid loop in Nina itself: `__jit_raster` for
    // one pass and `__jit_raster_pass` for the progressive passes. Both
    // return a wasm array of the cells they read. The host then only
    // copies memory; no pixel crosses into JS.
    if wants_preview {
        if let Some(mut pass) = batch_instance(&b, "__jit_raster_pass", 4 + args.len()) {
            let mut acc = vec![0u64; n];
            let first = first_step(cols, rows);
            let mut shown: Option<Instant> = None;
            let mut step = first;
            let mut failed = None;
            while step >= 1 {
                let before = if step == first { 0 } else { step * 2 };
                let mut vals = vec![cols as f64, rows as f64, step as f64, before as f64];
                vals.extend_from_slice(args);
                let wire = numeric_args(pass.entry, &vals);
                let part = call_word_array(&mut pass, wire).and_then(|part| merge_pass(&mut acc, &part, cols, rows, step, before).map(|_| part.len()));
                if let Err(e) = part {
                    failed = Some(e);
                    break;
                }
                let show = step == 1 || shown.is_none_or(|t| t.elapsed().as_secs_f64() * 1000.0 >= 12.0);
                if show {
                    if let Err(e) = show_preview(&acc, returns_int, cols, rows, step, &tag) {
                        failed = Some(e);
                        break;
                    }
                    shown = Some(Instant::now());
                }
                step /= 2;
            }
            if let Some(e) = failed {
                return Err(e);
            }
            words = Some(acc);
        }
    }
    if words.is_none() {
        if let Some(mut full) = batch_instance(&b, "__jit_raster", 2 + args.len()) {
            let mut vals = vec![cols as f64, rows as f64];
            vals.extend_from_slice(args);
            let wire = numeric_args(full.entry, &vals);
            let got = call_word_array(&mut full, wire).map_err(|m| format!("jit: `pixel` stopped: {m}"))?;
            if got.len() != n {
                return Err(format!("jit: `__jit_raster` returned {} cells for {n}", got.len()));
            }
            words = Some(got);
        } else if let Some(mut pass) = batch_instance(&b, "__jit_raster_pass", 4 + args.len()) {
            let mut vals = vec![cols as f64, rows as f64, 1.0, 0.0];
            vals.extend_from_slice(args);
            let wire = numeric_args(pass.entry, &vals);
            let got = call_word_array(&mut pass, wire).map_err(|m| format!("jit: `pixel` stopped: {m}"))?;
            if got.len() != n {
                return Err(format!("jit: `__jit_raster_pass` returned {} cells for {n}", got.len()));
            }
            words = Some(got);
        }
    }

    let words = match words {
        Some(w) => w,
        None => {
            // The general source has no batch loop of its own. Run the
            // same loop here, in passes when a picture is listening so the
            // reader still sees it come in coarse to fine.
            let mut acc = vec![0u64; n];
            let mut a = vec![0.0; 2 + args.len()];
            a[2..].copy_from_slice(args);
            let cell = |i: i64, j: i64, a: &mut [f64], inst: &mut Running<'_>| -> Result<u64, String> {
                a[1] = -1.0 + (2.0 * j as f64 + 1.0) / rows as f64;
                a[0] = -1.0 + (2.0 * i as f64 + 1.0) / cols as f64;
                inst.call(a).map(word_of_out)
            };
            if wants_preview {
                let first = first_step(cols, rows);
                let mut shown: Option<Instant> = None;
                let mut step = first;
                while step >= 1 {
                    let before = if step == first { 0 } else { step * 2 };
                    let mut part = Vec::new();
                    let mut j = 0;
                    while j < rows {
                        let row_read = before != 0 && j % before == 0;
                        let mut i = 0;
                        while i < cols {
                            if !(row_read && i % before == 0) {
                                part.push(cell(i, j, &mut a, &mut inst)?);
                            }
                            i += step;
                        }
                        j += step;
                    }
                    merge_pass(&mut acc, &part, cols, rows, step, before)?;
                    let show = step == 1 || shown.is_none_or(|t| t.elapsed().as_secs_f64() * 1000.0 >= 12.0);
                    if show {
                        show_preview(&acc, returns_int, cols, rows, step, &tag)?;
                        shown = Some(Instant::now());
                    }
                    step /= 2;
                }
            } else {
                for j in 0..rows {
                    for i in 0..cols {
                        acc[(j * cols + i) as usize] = cell(i, j, &mut a, &mut inst)?;
                    }
                }
            }
            acc
        }
    };
    let out: Vec<i64> = words.into_iter().map(|w| int_of_word(w, returns_int)).collect();
    cost.run = ms(t);
    cost.calls = (cols * rows) as f64;
    note_use(&b, cost);
    let pixels = Rc::new(out);
    note(&pixels);
    let store = if background { &BACK } else { &OWN };
    store.with_borrow_mut(|c| {
        c.keep_shot(Shot {
            built: b.clone(),
            cols,
            rows,
            args: bits,
            pixels: pixels.clone(),
        })
    });
    Ok((*pixels).clone())
}

/// `name(i, j, v, args..)` in `src` at every cell of a `cols` by `rows`
/// grid, row 0 first: `i` and `j` are the cell's column and row, and `v`
/// is `cells[j * cols + i]`, or 0 when `cells` is empty.
///
/// Unlike `raster_src` this keeps no finished grid. A caller hands back
/// the grid it got, so two calls are the same only by chance.
// r[impl page.jit.map]
pub fn map_src(src: &str, name: &str, cols: i64, rows: i64, cells: &[f64], args: &[f64]) -> Result<Vec<f64>, String> {
    if cols < 1 || rows < 1 {
        return Err(format!("jit::map: cols and rows must be 1 or more, got {cols} by {rows}"));
    }
    if cols.saturating_mul(rows) > MAX_CELLS {
        return Err(format!("jit::map: {cols} by {rows} is more than {MAX_CELLS} cells"));
    }
    let n = (cols * rows) as usize;
    if !cells.is_empty() && cells.len() != n {
        return Err(format!("jit::map: {} cell values for {cols} by {rows} cells (give {n}, or none)", cells.len()));
    }
    let mut cost = Cost::default();
    let b = build(src, &mut cost)?;
    let t = Instant::now();
    let mut inst = instance(&b, name)?;
    let entry = inst.entry;
    if entry.params.len() != 3 + args.len() {
        return Err(format!(
            "jit: `{name}` takes {} floats, and the call gives i, j, the cell's value and {}",
            entry.params.len(),
            args.len()
        ));
    }
    // r[impl page.jit.grid]
    // A kit may write this cell loop in Nina too, as `__jit_map_<name>`.
    // It takes the input cells as one wasm array, then cols, rows and the
    // caller's floats, and returns the new cells as another wasm array.
    // `__jit_cells` makes the input array inside the same module instance.
    // The browser backend shares one instance between exports; wasmtime's
    // backend does not, so this fast path is wasm32-only for now.
    #[cfg(target_arch = "wasm32")]
    let out = {
        let batch_name = format!("__jit_map_{name}");
        let pair = batch_instance(&b, "__jit_cells", 1).and_then(|make| batch_instance(&b, &batch_name, 3 + args.len()).map(|batch| (make, batch)));
        match pair {
            Some((mut make, mut batch)) => {
                let wire = numeric_args(make.entry, &[cells.len() as f64]);
                let ptr = call_array_ptr(&mut make, wire)?;
                make.inst.write_array(ptr, cells)?;
                let mut vals = vec![cols as f64, rows as f64];
                vals.extend_from_slice(args);
                let mut wire = vec![Arg::W(ptr)];
                wire.extend(numeric_tail_args(batch.entry, &vals));
                let got = call_word_array(&mut batch, wire).map_err(|m| format!("jit: `{name}` stopped: {m}"))?;
                if got.len() != n {
                    return Err(format!("jit: `{batch_name}` returned {} cells for {n}", got.len()));
                }
                got.into_iter().map(|w| float_of_word(w, entry.returns_int)).collect::<Vec<f64>>()
            }
            None => {
                let mut out = Vec::with_capacity(n);
                let mut a = vec![0.0; 3 + args.len()];
                a[3..].copy_from_slice(args);
                for j in 0..rows as usize {
                    a[1] = j as f64;
                    for i in 0..cols as usize {
                        a[0] = i as f64;
                        a[2] = cells.get(j * cols as usize + i).copied().unwrap_or(0.0);
                        out.push(match inst.call(&a).map_err(|m| format!("{m} (at cell ({i}, {j}))"))? {
                            Out::Float(f) => f,
                            Out::Int(k) => k as f64,
                        });
                    }
                }
                out
            }
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    let out = {
        let mut out = Vec::with_capacity(n);
        let mut a = vec![0.0; 3 + args.len()];
        a[3..].copy_from_slice(args);
        for j in 0..rows as usize {
            a[1] = j as f64;
            for i in 0..cols as usize {
                a[0] = i as f64;
                a[2] = cells.get(j * cols as usize + i).copied().unwrap_or(0.0);
                out.push(match inst.call(&a).map_err(|m| format!("{m} (at cell ({i}, {j}))"))? {
                    Out::Float(f) => f,
                    Out::Int(k) => k as f64,
                });
            }
        }
        out
    };
    cost.run = ms(t);
    cost.calls = n as f64;
    note_use(&b, cost);
    Ok(out)
}

/// `jit::raster(src, cols, rows, args)`. Compiles `src` and calls its
/// `fn pixel(u: float, v: float, ..)` at the centre of each cell of a
/// `cols` by `rows` grid over `[-1, 1]²`, row 0 at the bottom; the
/// floats of `args` follow `u` and `v`. `pixel` returns the colour as an
/// int, or as a float that holds one. Returns the pixels in the order
/// `Img::Raster` takes. Raises when the source does not compile, has no
/// `pixel`, or traps.
#[native]
#[effects()]
#[must_use]
fn raster<'gc>(_ctx: Ctx<'gc>, src: String, cols: i64, rows: i64, args: Vec<f64>) -> Raisable<Vec<i64>> {
    raster_src(&src, cols, rows, &args).into()
}

/// `jit::call(src, name, args)`. Compiles `src` and calls its fn `name`
/// with the floats of `args`. The fn returns a float, or an int that
/// comes back as a float. Raises as `jit::raster` does.
#[native]
#[effects()]
#[must_use]
fn call<'gc>(_ctx: Ctx<'gc>, src: String, name: String, args: Vec<f64>) -> Raisable<f64> {
    call_src(&src, &name, &args)
        .map(|o| match o {
            Out::Float(f) => f,
            Out::Int(i) => i as f64,
        })
        .into()
}

/// `jit::map(src, name, cols, rows, cells, args)`. Compiles `src` and
/// calls its fn `name(i, j, v, ..)` at every cell of a `cols` by `rows`
/// grid, row 0 first. `i` and `j` are the cell's column and row, as
/// floats. `v` is `cells[j * cols + i]`, or 0 when `cells` is empty.
/// The floats of `args` follow. Returns the results in the same order,
/// so the next call can take them as `cells`. Raises as `jit::raster`
/// does, and when `cells` is not empty and not the grid's size.
#[native]
#[effects()]
#[must_use]
fn map<'gc>(_ctx: Ctx<'gc>, src: String, name: String, cols: i64, rows: i64, cells: Vec<f64>, args: Vec<f64>) -> Raisable<Vec<f64>> {
    map_src(&src, &name, cols, rows, &cells, &args).into()
}

/// `jit::map_int(src, name, cols, rows, cells, args)`. `jit::map` with
/// each result cut to an int: the pixels of an `Img::Raster`, when the
/// fn returns a colour.
#[native]
#[effects()]
#[must_use]
fn map_int<'gc>(_ctx: Ctx<'gc>, src: String, name: String, cols: i64, rows: i64, cells: Vec<f64>, args: Vec<f64>) -> Raisable<Vec<i64>> {
    map_src(&src, &name, cols, rows, &cells, &args)
        .map(|out| out.into_iter().map(|v| v as i64).collect::<Vec<i64>>())
        .into()
}

/// `jit::cost()`. What the last `jit::` call cost, in ms: `[compile,
/// emit, load, run, bytes, calls]`. The first three are 0 when the
/// source was already compiled, and `run` and `calls` are 0 when the
/// picture was already made. A clock read: two runs differ.
#[native]
#[effects(time)]
#[must_use]
fn cost<'gc>(_ctx: Ctx<'gc>) -> Vec<f64> {
    let c = last_cost();
    vec![c.compile, c.emit, c.load, c.run, c.bytes, c.calls]
}

/// Install `jit`. Part of every runtime's library.
pub fn install<'gc>(api: &mut Api<'_, 'gc>) {
    let mut m = api.module("jit");
    m.add(raster);
    m.add(call);
    m.add(map);
    m.add(map_int);
    m.add(cost);
}

/// The message for an import no host fills.
fn no_import(native: &str) -> String {
    format!("jit: the compiled code called `{native}`, which a jit source cannot use")
}

#[cfg(not(target_arch = "wasm32"))]
mod backend {
    //! wasmtime, for native builds (tests, the CLI, the gpui app).
    use wasmtime::{Engine, ExternType, Func, Global, Instance as WInstance, Memory, Module as WModule, Store, Val, ValType};

    use super::{Arg, HostFn, Num, Out, no_import};

    thread_local! {
        static ENGINE: Engine = Engine::default();
    }

    pub struct Module(WModule);

    pub struct Instance {
        store: Store<()>,
        f: Func,
        vals: Vec<Val>,
        memory: Option<Memory>,
    }

    impl Module {
        pub fn new(bytes: &[u8]) -> Result<Module, String> {
            ENGINE
                .with(|e| WModule::new(e, bytes))
                .map(Module)
                .map_err(|e| format!("jit: the emitted module is not valid wasm: {e:#}"))
        }

        pub fn instantiate(&self, export: &str, fill: &dyn Fn(&str) -> (Option<HostFn>, String)) -> Result<Instance, String> {
            let mut store = Store::new(self.0.engine(), ());
            let mut imports = Vec::new();
            for imp in self.0.imports() {
                match imp.ty() {
                    ExternType::Func(ty) => {
                        let (host, name) = fill(imp.name());
                        let float_out = matches!(ty.results().next(), Some(ValType::F64));
                        let f = Func::new(&mut store, ty, move |_, params, results| {
                            let Some(host) = host else {
                                return Err(wasmtime::Error::msg(no_import(&name)));
                            };
                            let mut a = [Num::I(0); 3];
                            for (slot, p) in a.iter_mut().zip(params) {
                                *slot = match p {
                                    Val::F64(bits) => Num::F(f64::from_bits(*bits)),
                                    Val::I64(i) => Num::I(*i),
                                    _ => Num::I(0),
                                };
                            }
                            let r = host.apply(&a[..params.len().min(3)]).map_err(wasmtime::Error::msg)?;
                            if let Some(out) = results.first_mut() {
                                *out = if float_out { Val::F64(r.wire_float().to_bits()) } else { Val::I64(r.word()) };
                            }
                            Ok(())
                        });
                        imports.push(f.into());
                    }
                    ExternType::Global(ty) => {
                        let zero = match ty.content() {
                            ValType::I64 => Val::I64(0),
                            ValType::F64 => Val::F64(0),
                            _ => Val::I32(0),
                        };
                        imports.push(Global::new(&mut store, ty, zero).map_err(|e| format!("jit: {e}"))?.into());
                    }
                    _ => {
                        return Err(format!("jit: the module imports `{}`, which no host fills", imp.name()));
                    }
                }
            }
            let inst = WInstance::new(&mut store, &self.0, &imports).map_err(|e| format!("jit: {e}"))?;
            let f = inst.get_func(&mut store, export).ok_or_else(|| format!("jit: no export `{export}`"))?;
            let memory = inst.get_memory(&mut store, "memory");
            Ok(Instance { store, f, vals: Vec::new(), memory })
        }
    }

    impl Instance {
        /// Copy the element words of a wasmgen array object out of memory.
        /// Layout: `[tag u32][data u32][len u32][cap u32]`, then 8-byte words.
        pub fn read_array(&mut self, ptr: i64) -> Result<Vec<u64>, String> {
            let Some(mem) = self.memory else {
                return Err("jit: the module exports no memory".into());
            };
            let data = mem.data(&self.store);
            let at = usize::try_from(ptr).map_err(|_| "jit: a negative array pointer".to_string())?;
            let head = data.get(at..at + 16).ok_or("jit: an array pointer outside memory")?;
            if u32::from_le_bytes(head[0..4].try_into().unwrap()) != 1 {
                return Err("jit: the result is not a wasm array".into());
            }
            let data_at = u32::from_le_bytes(head[4..8].try_into().unwrap()) as usize;
            let len = u32::from_le_bytes(head[8..12].try_into().unwrap()) as usize;
            let bytes = data.get(data_at..data_at + len * 8).ok_or("jit: an array body outside memory")?;
            Ok(bytes.chunks_exact(8).map(|w| u64::from_le_bytes(w.try_into().unwrap())).collect())
        }

        /// One call. The error is the trap's own message.
        pub fn call(&mut self, args: &[Arg]) -> Result<Out, String> {
            self.vals.clear();
            self.vals.extend(args.iter().map(|a| match a {
                Arg::F(f) => Val::F64(f.to_bits()),
                Arg::W(w) => Val::I64(*w),
            }));
            let mut out = [Val::I64(0)];
            self.f.call(&mut self.store, &self.vals, &mut out).map_err(|e| e.root_cause().to_string())?;
            Ok(match out[0] {
                Val::F64(bits) => Out::Float(f64::from_bits(bits)),
                Val::I64(i) => Out::Int(i),
                _ => return Err("a result that is not a number".into()),
            })
        }
        /// Native instances are made afresh for a run, so there is no heap
        /// high-water mark to lower here.
        pub fn reset_heap(&mut self) {}
    }
}

#[cfg(target_arch = "wasm32")]
mod backend {
    //! The browser's own `WebAssembly`, for the eval worker. The compile
    //! and the instantiate are the synchronous forms: a native call
    //! cannot wait on a promise.
    use std::cell::RefCell;
    use std::rc::Rc;

    use js_sys::{Array, ArrayBuffer, BigInt, Function, Object, Reflect, Uint8Array, WebAssembly};
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::{JsCast, JsValue};

    use super::{Arg, HostFn, Num, Out, no_import};

    /// A compiled module and, between calls, one instance of it.
    ///
    /// To make an instance is to hand each import a closure, and each
    /// closure is a crossing from this crate's wasm into JS: about 9 ms
    /// for a module in all. A page that draws a frame makes several
    /// calls, so the instance is kept. A call that stops (a trap, an
    /// import no host fills) drops it, because the stopped fn may have
    /// left the module's stack pointer where it was. The next call then
    /// starts from a new instance, as every call did before.
    pub struct Module {
        module: WebAssembly::Module,
        live: Rc<RefCell<Option<Rc<Live>>>>,
    }

    /// One instance: its exports, and the imports' closures, which live
    /// as long as it does.
    struct Live {
        exports: JsValue,
        memory: Option<WebAssembly::Memory>,
        heap0: Option<f64>,
        _keep: Vec<Box<dyn std::any::Any>>,
    }

    pub struct Instance {
        f: Function,
        args: Array,
        _live: Rc<Live>,
        /// the module's slot, to empty when a call stops
        slot: Rc<RefCell<Option<Rc<Live>>>>,
    }

    fn js_err(e: JsValue) -> String {
        e.dyn_ref::<js_sys::Error>()
            .map(|e| String::from(e.message()))
            .or_else(|| e.as_string())
            .unwrap_or_else(|| format!("{e:?}"))
    }

    fn get(o: &JsValue, key: &str) -> JsValue {
        Reflect::get(o, &JsValue::from_str(key)).unwrap_or(JsValue::UNDEFINED)
    }

    /// Hand `c` to JS and keep it alive in `keep`.
    fn held<T: ?Sized + wasm_bindgen::closure::WasmClosure + 'static>(c: Closure<T>, keep: &mut Vec<Box<dyn std::any::Any>>) -> JsValue {
        let v = c.as_ref().clone();
        keep.push(Box::new(c));
        v
    }

    impl Module {
        pub fn new(bytes: &[u8]) -> Result<Module, String> {
            let buf = Uint8Array::from(bytes);
            WebAssembly::Module::new(&buf.into())
                .map(|module| Module {
                    module,
                    live: Rc::new(RefCell::new(None)),
                })
                .map_err(|e| format!("jit: the emitted module is not valid wasm: {}", js_err(e)))
        }

        pub fn instantiate(&self, export: &str, fill: &dyn Fn(&str) -> (Option<HostFn>, String)) -> Result<Instance, String> {
            let kept = self.live.borrow().clone();
            let live = match kept {
                Some(live) => live,
                None => {
                    let live = Rc::new(self.fresh(fill)?);
                    *self.live.borrow_mut() = Some(live.clone());
                    live
                }
            };
            let f: Function = get(&live.exports, export).dyn_into().map_err(|_| format!("jit: no export `{export}`"))?;
            Ok(Instance {
                f,
                args: Array::new(),
                _live: live,
                slot: self.live.clone(),
            })
        }

        /// A new instance, its imports filled.
        fn fresh(&self, fill: &dyn Fn(&str) -> (Option<HostFn>, String)) -> Result<Live, String> {
            let env = Object::new();
            let mut keep: Vec<Box<dyn std::any::Any>> = Vec::new();
            for imp in WebAssembly::Module::imports(&self.module).iter() {
                let name = get(&imp, "name").as_string().unwrap_or_default();
                let kind = get(&imp, "kind").as_string().unwrap_or_default();
                let value: JsValue = match kind.as_str() {
                    "function" => {
                        let (host, native) = fill(&name);
                        // `n{id}_{params}_{ret}`: the result is an f64 when `ret` is `f`
                        let float_out = name.ends_with("_f");
                        let read = |v: JsValue| match v.as_f64() {
                            Some(f) => Num::F(f),
                            None => Num::I(i64::try_from(v).unwrap_or(0)),
                        };
                        held(
                            Closure::<dyn Fn(JsValue, JsValue, JsValue) -> JsValue>::new(move |x, y, z| {
                                let Some(host) = host else { wasm_bindgen::throw_str(&no_import(&native)) };
                                match host.apply(&[read(x), read(y), read(z)]) {
                                    Ok(r) if float_out => JsValue::from_f64(r.wire_float()),
                                    Ok(r) => BigInt::from(r.word()).into(),
                                    Err(m) => wasm_bindgen::throw_str(m),
                                }
                            }),
                            &mut keep,
                        )
                    }
                    "global" => {
                        // wasmgen's imported globals are counters: `__fuel` is an i64
                        let d = Object::new();
                        let wide = name == "__fuel";
                        Reflect::set(&d, &"value".into(), &(if wide { "i64" } else { "i32" }).into()).ok();
                        Reflect::set(&d, &"mutable".into(), &JsValue::TRUE).ok();
                        let zero = if wide { BigInt::from(0).into() } else { JsValue::from_f64(0.0) };
                        WebAssembly::Global::new(&d, &zero).map_err(|e| format!("jit: {}", js_err(e)))?.into()
                    }
                    _ => {
                        return Err(format!("jit: the module imports `{name}`, which no host fills"));
                    }
                };
                Reflect::set(&env, &JsValue::from_str(&name), &value).ok();
            }
            let imports = Object::new();
            Reflect::set(&imports, &"env".into(), &env).ok();
            let inst = WebAssembly::Instance::new(&self.module, &imports).map_err(|e| format!("jit: {}", js_err(e)))?;
            let exports: JsValue = inst.exports().into();
            let memory = get(&exports, "memory").dyn_into::<WebAssembly::Memory>().ok();
            let heap0 = get(&exports, "__hp")
                .dyn_into::<WebAssembly::Global>()
                .ok()
                .and_then(|g| Reflect::get(&g, &"value".into()).ok())
                .and_then(|v| v.as_f64());
            Ok(Live { exports, memory, heap0, _keep: keep })
        }
    }

    impl Instance {
        fn memory(&self) -> Result<&WebAssembly::Memory, String> {
            self._live.memory.as_ref().ok_or_else(|| "jit: the module exports no memory".to_string())
        }

        fn buffer(&self) -> Result<ArrayBuffer, String> {
            self.memory()?.buffer().dyn_into::<ArrayBuffer>().map_err(|_| "jit: the module memory has no buffer".to_string())
        }

        fn read_u32(&self, buf: &ArrayBuffer, at: usize) -> Result<u32, String> {
            let view = Uint8Array::new_with_byte_offset_and_length(buf, at as u32, 4);
            let mut b = [0u8; 4];
            view.copy_to(&mut b);
            Ok(u32::from_le_bytes(b))
        }

        fn array_parts(&self, ptr: i64) -> Result<(ArrayBuffer, usize, usize), String> {
            let buf = self.buffer()?;
            let at = usize::try_from(ptr).map_err(|_| "jit: a negative array pointer".to_string())?;
            if self.read_u32(&buf, at)? != 1 {
                return Err("jit: the result is not a wasm array".into());
            }
            let data = self.read_u32(&buf, at + 4)? as usize;
            let len = self.read_u32(&buf, at + 8)? as usize;
            Ok((buf, data, len))
        }

        /// Copy the element words of a wasmgen array object out of memory.
        /// Layout: `[tag u32][data u32][len u32][cap u32]`, then 8-byte words.
        pub fn read_array(&mut self, ptr: i64) -> Result<Vec<u64>, String> {
            let (buf, data, len) = self.array_parts(ptr)?;
            let nbytes = len.checked_mul(8).ok_or("jit: an array too large to read")?;
            if data.checked_add(nbytes).is_none_or(|end| end > buf.byte_length() as usize) {
                return Err("jit: an array body outside memory".into());
            }
            let view = Uint8Array::new_with_byte_offset_and_length(&buf, data as u32, nbytes as u32);
            let mut bytes = vec![0u8; nbytes];
            view.copy_to(&mut bytes);
            Ok(bytes.chunks_exact(8).map(|w| u64::from_le_bytes(w.try_into().unwrap())).collect())
        }

        /// Write float elements into a wasmgen array made by the module.
        pub fn write_array(&mut self, ptr: i64, vals: &[f64]) -> Result<(), String> {
            let (buf, data, len) = self.array_parts(ptr)?;
            if len != vals.len() {
                return Err(format!("jit: the module made {len} cells for {}", vals.len()));
            }
            let nbytes = len * 8;
            if data.checked_add(nbytes).is_none_or(|end| end > buf.byte_length() as usize) {
                return Err("jit: an array body outside memory".into());
            }
            let mut bytes = Vec::with_capacity(nbytes);
            for v in vals {
                bytes.extend(v.to_bits().to_le_bytes());
            }
            Uint8Array::new_with_byte_offset_and_length(&buf, data as u32, nbytes as u32).copy_from(&bytes);
            Ok(())
        }

        /// Lower the bump pointer to where instantiation put it. wasmgen's
        /// heap has no free; every object a batch pass made has been copied
        /// out or was only scratch by the time this runs.
        pub fn reset_heap(&mut self) {
            let Some(hp0) = self._live.heap0 else { return };
            let Ok(hp) = get(&self._live.exports, "__hp").dyn_into::<WebAssembly::Global>() else {
                return;
            };
            Reflect::set(&hp, &"value".into(), &JsValue::from_f64(hp0)).ok();
        }

        /// A call stopped: the module's kept instance goes, and the
        /// message is the trap's own.
        fn stopped(&self, e: JsValue) -> String {
            self.slot.borrow_mut().take();
            js_err(e)
        }

        /// One call. The error is the trap's own message.
        pub fn call(&mut self, args: &[Arg]) -> Result<Out, String> {
            for (k, a) in args.iter().enumerate() {
                let v = match a {
                    Arg::F(f) => JsValue::from_f64(*f),
                    Arg::W(w) => BigInt::from(*w).into(),
                };
                self.args.set(k as u32, v);
            }
            let r = self.f.apply(&JsValue::NULL, &self.args).map_err(|e| self.stopped(e))?;
            if let Some(f) = r.as_f64() {
                return Ok(Out::Float(f));
            }
            i64::try_from(r).map(Out::Int).map_err(|_| "a result that is not a number".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "
fn half(x: float) -> float { x / 2.0 }
fn steps(x: float) -> int {
    let n = 0
    let t = x
    while t > 1.0 { t = half(t); n += 1 }
    n
}
fn wave(x: float) -> float { x.sin() + x.sqrt().round() }
fn pixel(u: float, v: float, k: float) -> int {
    let r = ((u + 1.0) * 127.5 * k).to_int().clamp(0, 255)
    let g = ((v + 1.0) * 127.5).to_int().clamp(0, 255)
    (r << 16) | (g << 8)
}
";

    // r[verify page.jit]
    #[test]
    fn calls_a_compiled_fn() {
        assert_eq!(call_src(SRC, "half", &[3.0]), Ok(Out::Float(1.5)));
        assert_eq!(call_src(SRC, "steps", &[1000.0]), Ok(Out::Int(10)));
    }

    // r[verify page.jit.exact]
    #[test]
    fn host_floats_match_the_interpreter() {
        let mut vm = lina::Vm::compile(SRC, lina::library::std).unwrap();
        vm.run().unwrap();
        for x in [0.1f64, 1.0, 2.5, 7.75, 1234.5] {
            let tree = vm.call::<f64>("wave", (x,)).unwrap();
            assert_eq!(call_src(SRC, "wave", &[x]), Ok(Out::Float(tree)), "wave({x})");
        }
    }

    // r[verify page.jit.raster]
    #[test]
    fn raster_reads_cell_centres_bottom_row_first() {
        let px = raster_src(SRC, 4, 2, &[1.0]).unwrap();
        assert_eq!(px.len(), 8);
        // u = -0.75, v = -0.5 at the first cell: r = 31, g = 63
        assert_eq!(px[0], (31 << 16) | (63 << 8));
        // the last cell: u = 0.75, v = 0.5
        assert_eq!(px[7], (223 << 16) | (191 << 8));
        // the extra float scales red
        assert_eq!(raster_src(SRC, 4, 2, &[0.0]).unwrap()[7], 191 << 8);
        // a float that holds the colour: the host drops the fraction
        let float = "fn pixel(u: float, v: float) -> float { if u < 0.0 { -1.0 } else { 65536.0 * 200.0 + 7.9 } }";
        assert_eq!(raster_src(float, 2, 1, &[]).unwrap(), vec![-1, (200 << 16) | 7]);
    }

    // r[verify page.jit.progressive]
    #[test]
    fn a_batch_raster_pass_reads_each_cell_once_in_row_order() {
        let src = "
fn pixel(u: float, v: float, k: float) -> float { (u + 1.0) * 100.0 + (v + 1.0) * 10.0 + k }
fn __jit_raster_pass(cols: float, rows: float, step: float, before: float, k: float) -> [float] {
    let out: [float] = []
    let ci = cols.to_int()
    let ri = rows.to_int()
    let st = step.to_int()
    let be = before.to_int()
    let j = 0
    while j < ri {
        let v = -1.0 + (2.0 * j.to_float() + 1.0) / rows
        let row_read = be != 0 && (j mod be) == 0
        let i = 0
        while i < ci {
            if !(row_read && (i mod be) == 0) {
                let u = -1.0 + (2.0 * i.to_float() + 1.0) / cols
                out.push(pixel(u, v, k))
            }
            i += st
        }
        j += st
    }
    out
}
";
        let mut cost = Cost::default();
        let b = build(src, &mut cost).unwrap();
        let mut pass = batch_instance(&b, "__jit_raster_pass", 5).expect("the batch pass exports");
        let (cols, rows) = (97, 53);
        let first = first_step(cols, rows);
        assert_eq!(first, 4);
        let mut acc = vec![0u64; (cols * rows) as usize];
        let mut step = first;
        while step >= 1 {
            let before = if step == first { 0 } else { step * 2 };
            let vals = [cols as f64, rows as f64, step as f64, before as f64, 1.0];
            let args = numeric_args(pass.entry, &vals);
            let part = call_word_array(&mut pass, args).unwrap();
            merge_pass(&mut acc, &part, cols, rows, step, before).unwrap();
            step /= 2;
        }
        let batch: Vec<i64> = acc.into_iter().map(|w| int_of_word(w, false)).collect();
        let plain = "fn pixel(u: float, v: float, k: float) -> float { (u + 1.0) * 100.0 + (v + 1.0) * 10.0 + k }";
        assert_eq!(batch, raster_src(plain, cols, rows, &[1.0]).unwrap());
    }

    // r[verify page.jit.wire]
    #[test]
    fn a_float_that_is_only_passed_on_keeps_its_value() {
        // wasmgen carries `x` as an i64 here: nothing in the body uses it as a float
        let src = "fn same(x: float) -> float { x }\nfn pick(a: float, b: float) -> float { if a < 0.0 { a } else { b } }";
        assert_eq!(call_src(src, "same", &[-2.25]), Ok(Out::Float(-2.25)));
        assert_eq!(call_src(src, "pick", &[1.0, 7.5]), Ok(Out::Float(7.5)));
    }

    #[test]
    fn metrics_follow_cache_hits() {
        crate::metrics::reset();
        let src = format!("{SRC}\nfn metrics_cache_probe() -> float {{ 2.0 }}\n");
        call_src(&src, "metrics_cache_probe", &[]).unwrap();
        call_src(&src, "metrics_cache_probe", &[]).unwrap();
        let snap = crate::metrics::snapshot();
        assert_eq!(snap.counters.get("jit.cache.own.misses"), Some(&1));
        assert_eq!(snap.counters.get("jit.cache.own.hits"), Some(&1));
        assert_eq!(snap.counters.get("jit.calls"), Some(&2));
        assert_eq!(snap.timers["jit.compile"].count, 1);
        assert_eq!(snap.timers["jit.run"].count, 2);
        let hash = blake3::hash(src.as_bytes()).to_hex().to_string();
        let source = &snap.jit.sources[&hash];
        assert_eq!(source.compiles, 1);
        assert_eq!(source.uses, 2);
        assert_eq!(source.calls, 2);
        assert!(source.bytes > 0);
        assert!(source.compile_ms > 0.0);
        assert!(snap.events.iter().any(|e| e.kind == "jit.module.compile" && e.tags.get("source") == Some(&hash)));
    }

    // r[verify page.jit.cache]
    #[test]
    fn a_source_compiles_once() {
        let src = format!("{SRC}\nfn once() -> float {{ 1.0 }}\n");
        call_src(&src, "once", &[]).unwrap();
        assert!(last_cost().compile > 0.0);
        call_src(&src, "once", &[]).unwrap();
        assert_eq!(last_cost().compile, 0.0);
        assert_eq!(last_cost().emit, 0.0);
        // a picture is made once for its source, its grid and its floats
        let first = raster_src(&src, 8, 8, &[1.0]).unwrap();
        assert_eq!(last_cost().calls, 64.0);
        assert_eq!(raster_src(&src, 8, 8, &[1.0]).unwrap(), first);
        assert_eq!(last_cost().calls, 0.0);
        raster_src(&src, 8, 8, &[0.5]).unwrap();
        assert_eq!(last_cost().calls, 64.0);
    }

    // r[verify page.jit.cache.background]
    #[test]
    fn a_probe_sweep_leaves_the_pages_module_and_picture() {
        let own = format!("{SRC}\nfn the_page() -> float {{ 1.0 }}\n");
        raster_src(&own, 4, 4, &[1.0]).unwrap();
        assert!(last_cost().compile > 0.0);
        // a sweep compiles more sources than a store keeps, with a picture each
        set_background(true);
        let probe = |k: usize| format!("{SRC}\nfn probe_{k}() -> float {{ {k}.0 }}\n");
        for k in 0..KEEP + 4 {
            raster_src(&probe(k), 4, 4, &[1.0]).unwrap();
            assert!(last_cost().compile > 0.0, "probe {k} was compiled before");
        }
        // a probe of the page's own text reads the page's module and picture
        raster_src(&own, 4, 4, &[1.0]).unwrap();
        assert_eq!((last_cost().compile, last_cost().calls), (0.0, 0.0));
        set_background(false);
        // the page still has both
        raster_src(&own, 4, 4, &[1.0]).unwrap();
        assert_eq!((last_cost().compile, last_cost().calls), (0.0, 0.0), "the sweep dropped the page's module or picture");
        // an edit to a text a probe tried: the page takes the probe's module and picture
        raster_src(&probe(KEEP + 3), 4, 4, &[1.0]).unwrap();
        assert_eq!((last_cost().compile, last_cost().calls), (0.0, 0.0));
        // and a probe finds them in the page's store from then on
        set_background(true);
        raster_src(&probe(KEEP + 3), 4, 4, &[1.0]).unwrap();
        assert_eq!((last_cost().compile, last_cost().calls), (0.0, 0.0));
        set_background(false);
    }

    // r[verify page.jit.cache.background]
    #[test]
    fn a_probe_that_reads_the_pages_store_leaves_its_order() {
        let page = |k: usize| format!("{SRC}\nfn page_{k}() -> float {{ {k}.0 }}\n");
        for k in 0..KEEP {
            call_src(&page(k), "half", &[2.0]).unwrap();
        }
        // a probe reads the oldest: under one store this made it the newest
        set_background(true);
        call_src(&page(0), "half", &[2.0]).unwrap();
        assert_eq!(last_cost().compile, 0.0);
        set_background(false);
        // one more page text pushes the oldest out, which is still `page(0)`
        call_src(&page(KEEP), "half", &[2.0]).unwrap();
        call_src(&page(1), "half", &[2.0]).unwrap();
        assert_eq!(last_cost().compile, 0.0, "page 1 left the store");
        call_src(&page(0), "half", &[2.0]).unwrap();
        assert!(last_cost().compile > 0.0, "the probe's read kept page 0 in the store");
    }

    // r[verify page.jit.progressive.slot]
    #[test]
    fn an_owner_hears_each_raster_its_draw_asks_for() {
        begin_owner("pic");
        let a = raster_src(SRC, 4, 2, &[1.0]).unwrap();
        let b = raster_src(SRC, 2, 2, &[0.5]).unwrap();
        // a picture made before is a call too: the host maps calls by their order
        let again = raster_src(SRC, 4, 2, &[1.0]).unwrap();
        assert_eq!(last_cost().calls, 0.0);
        let calls = end_owner();
        assert_eq!(calls.iter().map(|c| (c.cols, c.rows)).collect::<Vec<_>>(), vec![(4, 2), (2, 2), (4, 2)]);
        assert_eq!(*calls[0].pixels, a);
        assert_eq!(*calls[1].pixels, b);
        assert_eq!(*calls[2].pixels, again);
        // with no owner, nothing is recorded
        raster_src(SRC, 4, 2, &[1.0]).unwrap();
        assert!(end_owner().is_empty());
        // and one owner's calls do not reach the next
        begin_owner("other");
        raster_src(SRC, 2, 2, &[0.5]).unwrap();
        assert_eq!(end_owner().len(), 1);
    }

    // r[verify page.jit.raise]
    #[test]
    fn faults_name_the_cause() {
        let e = call_src("fn f( -> float { 1.0 }", "f", &[]).unwrap_err();
        assert!(e.contains("does not compile"), "{e}");
        let e = call_src(SRC, "nope", &[]).unwrap_err();
        assert!(e.contains("no `fn nope`"), "{e}");
        let e = call_src(SRC, "half", &[]).unwrap_err();
        assert!(e.contains("takes 1 floats"), "{e}");
        let e = raster_src(SRC, 0, 4, &[1.0]).unwrap_err();
        assert!(e.contains("1 or more"), "{e}");
        let e = raster_src(SRC, 2049, 2048, &[1.0]).unwrap_err();
        assert!(e.contains("more than"), "{e}");
        let e = raster_src(SRC, 2, 2, &[]).unwrap_err();
        assert!(e.contains("takes 3 floats"), "{e}");
        let e = call_src("fn f(n: int) -> float { n.to_float() }", "f", &[1.0]).unwrap_err();
        assert!(e.contains("must be a float"), "{e}");
        let e = call_src("fn f(x: float) -> int { x.to_int().clamp(3, 1) }", "f", &[1.0]).unwrap_err();
        assert!(e.contains("lo <= hi"), "{e}");
        let e = call_src("fn f(x: float) -> float { x.tanh() }", "f", &[1.0]).unwrap_err();
        assert!(e.contains("float::tanh"), "{e}");
        let e = call_src("fn __jit_raster(cols: float) -> [float] { [cols] }", "__jit_raster", &[1.0]).unwrap_err();
        assert!(e.contains("internal batch entry"), "{e}");
    }

    // r[verify page.jit.map]
    #[test]
    fn map_hands_each_cell_its_own_number() {
        let src = "
fn more(i: float, j: float, v: float, k: float) -> float { v + i + 10.0 * j + k }
fn keep(i: float, j: float, v: float) -> float { v }
fn cell(i: float, j: float, v: float) -> int { (i + 10.0 * j + v).to_int() }
fn walk(i: float, j: float, v: float, n: float) -> float {
    let a = 1 + (i + 3.0 * j).to_int()
    let s = v
    let k = 0.0
    while k < n {
        a = (a * 40014) mod 2147483563
        s += a.to_float() / 2147483563.0
        k += 1.0
    }
    s
}
";
        // row 0 first; the cell's own number, then the extra float
        assert_eq!(
            map_src(src, "more", 3, 2, &[100.0, 200.0, 300.0, 400.0, 500.0, 600.0], &[0.5]).unwrap(),
            [100.5, 201.5, 302.5, 410.5, 511.5, 612.5]
        );
        // no cell values: every cell starts at 0
        assert_eq!(map_src(src, "more", 2, 2, &[], &[0.0]).unwrap(), [0.0, 1.0, 10.0, 11.0]);
        // a float the body only passes on travels as its bits, and comes back whole
        assert_eq!(map_src(src, "keep", 2, 1, &[-2.25, 7.5], &[]).unwrap(), [-2.25, 7.5]);
        // an int result comes back as a float that holds it
        assert_eq!(map_src(src, "cell", 2, 2, &[0.0, 0.0, 0.0, 5.0], &[]).unwrap(), [0.0, 1.0, 10.0, 16.0]);
        // the grid a call returns is the next call's cells: two passes add up,
        // to the bit of the interpreter's own two passes
        let mut vm = lina::Vm::compile(src, lina::library::std).unwrap();
        vm.run().unwrap();
        let once = map_src(src, "walk", 2, 2, &[], &[50.0]).unwrap();
        let twice = map_src(src, "walk", 2, 2, &once, &[50.0]).unwrap();
        for (k, (i, j)) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].into_iter().enumerate() {
            let a = vm.call::<f64>("walk", (i, j, 0.0, 50.0)).unwrap();
            let b = vm.call::<f64>("walk", (i, j, a, 50.0)).unwrap();
            assert_eq!(once[k].to_bits(), a.to_bits(), "cell {k}, one pass");
            assert_eq!(twice[k].to_bits(), b.to_bits(), "cell {k}, two passes");
        }
        assert_eq!(last_cost().calls, 4.0);
    }

    // r[verify page.jit.map]
    // r[verify page.jit.raise]
    #[test]
    fn map_faults_name_the_cause() {
        let src = "fn f(i: float, j: float, v: float) -> float { v }\nfn g(x: float) -> float { x }";
        let e = map_src(src, "f", 3, 2, &[1.0], &[]).unwrap_err();
        assert!(e.contains("1 cell values") && e.contains("give 6"), "{e}");
        let e = map_src(src, "f", 0, 2, &[], &[]).unwrap_err();
        assert!(e.contains("1 or more"), "{e}");
        let e = map_src(src, "f", 2049, 2048, &[], &[]).unwrap_err();
        assert!(e.contains("more than"), "{e}");
        let e = map_src(src, "g", 2, 2, &[], &[]).unwrap_err();
        assert!(e.contains("takes 1 floats") && e.contains("the cell's value"), "{e}");
        let e = map_src(src, "f", 2, 2, &[], &[1.0]).unwrap_err();
        assert!(e.contains("takes 3 floats"), "{e}");
        let e = map_src("fn f(i: float, j: float, v: float) -> float { (i + j + v).tanh() }", "f", 2, 2, &[], &[]).unwrap_err();
        assert!(e.contains("float::tanh") && e.contains("cell (0, 0)"), "{e}");
    }

    // r[verify page.jit.scalar]
    #[test]
    fn std_is_not_in_a_jit_source() {
        // str methods are std's: the scalar library has none
        let e = call_src("fn f() -> float { \"abc\".len().to_float() }", "f", &[]).unwrap_err();
        assert!(e.contains("does not compile"), "{e}");
    }
}
