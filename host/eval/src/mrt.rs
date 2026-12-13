//! mrt. The Mimas runtime shim. Written for the (removed) rustgen
//! emitter; what still uses it is `pl` (`Arr`/`MErr`, the `std::polars`
//! wrapper surface) and `bot`. Keep it compiling under `gen`.
//!
//! Data model: persistent ("immutable-ish") collections, `imbl::Vector` for
//! `[T]`, `imbl::OrdMap` for `{T}`. Clones are O(1) structural shares and
//! `get_mut`/`iter_mut`/insert do copy-on-write, which collapses most of the
//! ownership friction of plain `Vec`/`IndexMap` codegen: snapshotting a state
//! is free, and mutating through `&mut` never needs a deep copy. Mimas's
//! shared-mutation semantics aren't reproduced (a second handle keeps the old
//! value). Meridian never relies on cross-binding aliasing, and dict keys
//! keep a sorted, deterministic iteration order.
//!
//! Entity-ish tables (`s.nodes`, `t.arena`, undo stacks) stay as source,
//! they're already key→row relations; the persistent stores make their rows
//! cheap to clone and snapshot.

use std::cmp::Ordering;
use std::fmt::Display;

pub type MErr = String;

/// `[T]`. Persistent vector.
pub type Arr<T> = imbl::Vector<T>;

/// `{T}`. Sorted-string map (deterministic iteration; O(1) clone).
/// String keys only: the VM's `{K: V}` dicts (value keys: ints, tuples,
/// plain structs; docs/lina-memex-reference.memex) have no form here, and `pl`/`bot` use none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MDict<T>(pub indexmap::IndexMap<String, T>);

impl<T: Clone> MDict<T> {
    pub fn new() -> Self {
        Self(indexmap::IndexMap::new())
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn get(&self, k: &str) -> Option<&T> {
        self.0.get(k)
    }
    pub fn get_mut(&mut self, k: &str) -> Option<&mut T> {
        self.0.get_mut(k)
    }
    pub fn insert(&mut self, k: String, v: T) -> Option<T> {
        self.0.insert(k, v)
    }
    pub fn remove(&mut self, k: &str) -> Option<T> {
        // `shift_remove`, not `swap_remove`: survivors keep insertion order,
        // matching the VM's `DictMap` (removal mustn't reorder iteration).
        self.0.shift_remove(k)
    }
    pub fn contains_key(&self, k: &str) -> bool {
        self.0.contains_key(k)
    }
    /// `d[k]` as a mutable place that inserts a default when absent.
    pub fn slot(&mut self, k: String) -> &mut T
    where
        T: Default,
    {
        self.0.entry(k).or_default()
    }
    pub fn iter(&self) -> impl Iterator<Item = (&String, &T)> {
        self.0.iter()
    }
    /// `IndexMap` has `iter_mut`, but a snapshotted key loop is safer:
    /// callers may touch other entries inside `f`.
    pub fn each_mut<F: FnMut(&str, &mut T)>(&mut self, mut f: F) {
        let keys: Vec<String> = self.0.keys().cloned().collect();
        for k in keys {
            if let Some(v) = self.0.get_mut(&k) {
                f(&k, v);
            }
        }
    }
    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.0.keys()
    }
    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.0.values()
    }
}

impl<T: Clone> IntoIterator for MDict<T> {
    type Item = (String, T);
    type IntoIter = indexmap::map::IntoIter<String, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<T: Clone> FromIterator<(String, T)> for MDict<T> {
    fn from_iter<I: IntoIterator<Item = (String, T)>>(it: I) -> Self {
        Self(it.into_iter().collect())
    }
}

pub fn dkeys<T: Clone>(d: &MDict<T>) -> Arr<String> {
    d.0.keys().cloned().collect()
}

// ---------------------------------------------------------------------------
// `Shared<T>`. The handle repr for values Mimas aliases
// ---------------------------------------------------------------------------

/// A Mimas heap handle. The VM stores every array/dict/instance as a
/// `Gc<RefLock<…>>`, `let b = a` copies the *handle*, so both names write
/// through to one storage card. rustgen reproduces that with
/// `Rc<RefCell<T>>`, but only where the alias analysis sees a handle reach
/// a second live slot *and* get mutated. Everywhere else stays a plain
/// value (the persistent `Arr`/`MDict` already give O(1) snapshots).
///
/// `.clone()` on a `Shared` clones the handle (the alias), not the value,
/// matching `let b = a` in the VM. Rebinding a variable assigns a new
/// handle to it; the old card is untouched.
pub struct Shared<T>(pub std::rc::Rc<std::cell::RefCell<T>>);

impl<T> Shared<T> {
    pub fn new(v: T) -> Self {
        Self(std::rc::Rc::new(std::cell::RefCell::new(v)))
    }
    pub fn borrow(&self) -> std::cell::Ref<'_, T> {
        self.0.borrow()
    }
    pub fn borrow_mut(&self) -> std::cell::RefMut<'_, T> {
        self.0.borrow_mut()
    }
    /// Same card? (`Val`'s `ptr_eq` fast path.)
    pub fn is(&self, other: &Self) -> bool {
        std::rc::Rc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(std::rc::Rc::clone(&self.0))
    }
}

impl<T: Default> Default for Shared<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

/// `a == b` is deep equality. The VM's `Val` eq is `ptr_eq || deep`, and
/// two shared borrows of the same card are legal, so this can't panic.
impl<T: PartialEq> PartialEq for Shared<T> {
    fn eq(&self, other: &Self) -> bool {
        self.is(other) || *self.0.borrow() == *other.0.borrow()
    }
}

/// `Shared<T> == T`. A handle compares by content against a plain value
/// too, so `t_insert() == vector![..]` in generated asserts just works.
/// (`T == Shared<T>` can't impl — `T` isn't a local type.)
impl<T: PartialEq> PartialEq<T> for Shared<T> {
    fn eq(&self, other: &T) -> bool {
        *self.0.borrow() == *other
    }
}

impl<T: PartialOrd> PartialOrd for Shared<T> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        if self.is(other) {
            return Some(Ordering::Equal);
        }
        self.0.borrow().partial_cmp(&other.0.borrow())
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Shared<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.borrow().fmt(f)
    }
}

impl<T: Display> Display for Shared<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.borrow().fmt(f)
    }
}

// ---------------------------------------------------------------------------
// scalar-ish methods
// ---------------------------------------------------------------------------

pub trait ToF64 {
    fn to_f64(&self) -> f64;
}
impl ToF64 for i64 {
    fn to_f64(&self) -> f64 {
        *self as f64
    }
}
impl ToF64 for f64 {
    fn to_f64(&self) -> f64 {
        *self
    }
}
impl ToF64 for String {
    fn to_f64(&self) -> f64 {
        self.parse().unwrap_or(0.0)
    }
}
impl ToF64 for bool {
    fn to_f64(&self) -> f64 {
        *self as u8 as f64
    }
}
pub fn to_float<T: ToF64>(x: T) -> f64 {
    x.to_f64()
}

pub trait ToI64 {
    fn to_i64(&self) -> i64;
}
impl ToI64 for i64 {
    fn to_i64(&self) -> i64 {
        *self
    }
}
impl ToI64 for f64 {
    fn to_i64(&self) -> i64 {
        *self as i64
    }
}
impl ToI64 for String {
    fn to_i64(&self) -> i64 {
        self.parse().unwrap_or(0)
    }
}
impl ToI64 for bool {
    fn to_i64(&self) -> i64 {
        *self as i64
    }
}
pub fn to_int<T: ToI64>(x: T) -> i64 {
    x.to_i64()
}
/// `str.to_int()` → `int?`. Parse, `null` on failure.
pub fn sto_int(x: &str) -> Option<i64> {
    x.trim().parse::<i64>().ok()
}

/// `q.to("unit")`. A base-unit quantity as a plain number in `unit`.
/// The VM raises on an unknown unit; solve proves literal units, so the
/// shim degrades to NaN for the unprovable computed-string case.
pub fn to<T: ToF64>(q: &T, unit: String) -> f64 {
    match shared::units::parse(&unit) {
        Some((_, scale)) => q.to_f64() / scale,
        None => f64::NAN,
    }
}
pub fn to_str<T: Display>(x: T) -> String {
    x.to_string()
}

pub fn min<T: PartialOrd + Copy>(a: T, b: T) -> T {
    if a < b {
        a
    } else {
        b
    }
}
pub fn max<T: PartialOrd + Copy>(a: T, b: T) -> T {
    if a > b {
        a
    } else {
        b
    }
}

/// `x.format(p)`. Fixed decimals.
pub fn format(x: f64, p: i64) -> String {
    format!("{:.*}", p.max(0) as usize, x)
}

/// `a ~/ b`. Floor integer division.
pub fn div_floor(a: i64, b: i64) -> i64 {
    (a as f64 / b as f64).floor() as i64
}

// ---------------------------------------------------------------------------
// collections
// ---------------------------------------------------------------------------

/// Parallel-key sort: `v.sort_by_float(keys)` permutes `v` by `keys` (stable).
fn sort_pairs<T: Clone, K: PartialOrd + Clone>(v: &mut Arr<T>, keys: Arr<K>) {
    let mut pairs: Vec<(K, T)> = keys.into_iter().zip(v.iter().cloned()).collect();
    pairs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(Ordering::Equal));
    *v = pairs.into_iter().map(|p| p.1).collect();
}
pub fn sort_by_int<T: Clone>(v: &mut Arr<T>, keys: Arr<i64>) {
    sort_pairs(v, keys)
}
pub fn sort_by_float<T: Clone>(v: &mut Arr<T>, keys: Arr<f64>) {
    sort_pairs(v, keys)
}

/// indices that sort the array ascending by value
pub fn argsort<T: PartialOrd + Clone>(v: &Arr<T>) -> Arr<i64> {
    let mut ix: Vec<i64> = (0..v.len() as i64).collect();
    ix.sort_by(|&a, &b| {
        v[a as usize]
            .partial_cmp(&v[b as usize])
            .unwrap_or(Ordering::Equal)
    });
    ix.into_iter().collect()
}

/// `v.contains(x)`. `IntoIterator<Item = T>` keeps `&` items honest:
/// callers pass `&elem` for `&`-iterating collections.
pub fn vcontains<T: PartialEq, I: IntoIterator<Item = T>>(v: I, x: T) -> bool {
    v.into_iter().any(|y| y == x)
}

/// Generic over `T: Display` so `Arr<Shared<String>>` joins too.
pub fn vjoin<T: std::fmt::Display>(v: &Arr<T>, sep: &str) -> String {
    v.iter()
        .map(|x| x.to_string())
        .collect::<Vec<_>>()
        .join(sep)
}

pub fn vsplit(s: &str, sep: &str) -> Arr<String> {
    s.split(sep).map(|p| p.to_string()).collect()
}

pub fn dvalues<T: Clone>(d: &MDict<T>) -> Arr<T> {
    d.0.values().cloned().collect()
}

/// `d.pairs()`. Insertion-order `(key, val)` vec, like `for` over the
/// dict but materialized for `.iter()` call sites.
pub fn pairs<T: Clone>(d: &MDict<T>) -> Arr<(String, T)> {
    d.0.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
}

/// The contents of a shared-elem array's cards. The plain `Arr` a
/// `keys`-style param (`sort_by_int(v, keys)`) actually reads. A handle
/// clone can't stand in: hoisted to dodge a receiver's `borrow_mut`,
/// it would re-borrow the same card at call time and panic.
pub fn elem_snapshot<T: Copy>(v: &Arr<Shared<T>>) -> Arr<T> {
    v.iter().map(|c| *c.borrow()).collect()
}

pub fn vreverse<T: Clone>(v: &mut Arr<T>) {
    let mut out = Arr::new();
    for x in v.iter().rev() {
        out.push_back(x.clone());
    }
    *v = out;
}

// ---------------------------------------------------------------------------
// std::parse. JSON
// ---------------------------------------------------------------------------

pub mod parse {
    use super::{Arr, MDict, MErr};

    #[derive(Clone, Debug, Default, PartialEq)]
    pub enum Value {
        #[default]
        Null,
        Bool(bool),
        Number(f64),
        String(String),
        Array(Arr<Value>),
        Object(MDict<Value>),
    }

    impl Value {
        pub fn as_float(&self) -> Option<f64> {
            match self {
                Value::Number(n) => Some(*n),
                _ => None,
            }
        }
        pub fn as_str(&self) -> Option<String> {
            match self {
                Value::String(s) => Some(s.clone()),
                _ => None,
            }
        }
        pub fn as_dict(&self) -> Option<MDict<Value>> {
            match self {
                Value::Object(d) => Some(d.clone()),
                _ => None,
            }
        }
        pub fn as_array(&self) -> Option<Arr<Value>> {
            match self {
                Value::Array(a) => Some(a.clone()),
                _ => None,
            }
        }
        pub fn as_int(&self) -> Option<i64> {
            self.as_float().map(|f| f as i64)
        }
        pub fn as_bool(&self) -> Option<bool> {
            match self {
                Value::Bool(b) => Some(*b),
                _ => None,
            }
        }
    }

    fn from_serde(v: &serde_json::Value) -> Value {
        match v {
            serde_json::Value::Null => Value::Null,
            serde_json::Value::Bool(b) => Value::Bool(*b),
            serde_json::Value::Number(n) => Value::Number(n.as_f64().unwrap_or(0.0)),
            serde_json::Value::String(s) => Value::String(s.clone()),
            serde_json::Value::Array(a) => Value::Array(a.iter().map(from_serde).collect()),
            serde_json::Value::Object(o) => {
                let mut d = MDict::new();
                for (k, v) in o {
                    d.insert(k.clone(), from_serde(v));
                }
                Value::Object(d)
            }
        }
    }

    fn to_serde(v: &Value) -> serde_json::Value {
        match v {
            Value::Null => serde_json::Value::Null,
            Value::Bool(b) => serde_json::Value::Bool(*b),
            Value::Number(n) => serde_json::json!(n),
            Value::String(s) => serde_json::Value::String(s.clone()),
            Value::Array(a) => serde_json::Value::Array(a.iter().map(to_serde).collect()),
            Value::Object(d) => {
                let mut o = serde_json::Map::new();
                for (k, v) in d.iter() {
                    o.insert(k.clone(), to_serde(v));
                }
                serde_json::Value::Object(o)
            }
        }
    }

    pub fn from_json(s: &str) -> Result<Value, MErr> {
        serde_json::from_str::<serde_json::Value>(s)
            .map(|v| from_serde(&v))
            .map_err(|e| e.to_string())
    }

    pub fn to_json(v: &Value) -> Result<String, MErr> {
        Ok(to_serde(v).to_string())
    }
}

pub use parse::Value;

/// `use chan`. Embedded CRDT channels for generated code; the
/// generated-code twin of `eval::chan` (the VM's per-Vm fixture). The
/// registry is a process-level thread-local, `mrt::chan::take_frames` /
/// `feed_frames` are the host pump.
pub mod chan;

/// `v.as_float()` on a `Value`, returns `float?`
pub fn vfloat(v: &Value) -> Option<f64> {
    v.as_float()
}
pub fn vstr(v: &Value) -> Option<String> {
    v.as_str()
}
pub fn vdict(v: &Value) -> Option<MDict<Value>> {
    v.as_dict()
}
pub fn varray(v: &Value) -> Option<Arr<Value>> {
    v.as_array()
}
pub fn vint(v: &Value) -> Option<i64> {
    v.as_int()
}
pub fn vbool(v: &Value) -> Option<bool> {
    v.as_bool()
}

/// `v["k"]` on a `Value`. `Object` lookup → `Value?`.
pub fn vindex(v: &Value, k: &str) -> Option<Value> {
    match v {
        Value::Object(d) => d.get(k).cloned(),
        _ => None,
    }
}

/// `v[i]` on a `Value`. `Array` index → `Value?`.
pub fn vindex_i(v: &Value, i: i64) -> Option<Value> {
    match v {
        Value::Array(a) => a.get(i as usize).cloned(),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// game. Headless stubs (native runs never draw)
// ---------------------------------------------------------------------------

pub use crate::game::{Ev, Input, Pad};
/// `std::polars` surface (`from_csv`, `pull`, `__q_*`, `DataFrame`, `PlExpr`,
/// `GroupBy`). Real polars behind the same names the VM exposes.
#[cfg(feature = "pl")]
pub use crate::pl::*;
/// page-global `let`s emit as `LazyLock`-backed fns. Re-exported so
/// `use crate::mrt::*` brings the type into generated modules.
pub use std::sync::LazyLock;

thread_local! {
    /// The current frame for pages that pull `game::input()` /
    /// `game::events()` inside `tick`/`draw` instead of taking
    /// `(inp, evs)` params, `__step`/`__draw` drivers publish it per
    /// frame via [`set_frame`].
    static FRAME_INP: std::cell::RefCell<Input> = std::cell::RefCell::new(Input::default());
    static FRAME_EVS: std::cell::RefCell<Arr<Ev>> = std::cell::RefCell::new(Arr::new());
}
/// Publish the current frame's input snapshot for `input()`/`events()`.
/// Every `__step`/`__draw` driver. Games-wasm `session!`, live-wasm
/// `live_frame`, corpus differentials. Must call this before stepping
/// a page that pulls `game::input()`/`game::events()` inside `tick`
/// or `draw` instead of taking `(inp, evs)` params.
pub fn set_frame(inp: &Input, evs: &Arr<Ev>) {
    FRAME_INP.with(|i| *i.borrow_mut() = inp.clone());
    FRAME_EVS.with(|e| *e.borrow_mut() = evs.clone());
}
pub fn input() -> Input {
    FRAME_INP.with(|i| i.borrow().clone())
}
pub fn events() -> Arr<Ev> {
    FRAME_EVS.with(|e| e.borrow().clone())
}
pub fn quitting() -> bool {
    false
}
pub fn yield_frame() {}

/// Color-ish draw argument. The VM natives' `ColorArg` twin: "#hex"
/// strings, `Color`s, and 0xrrggbb ints convert; anything else is
/// no-fill/no-stroke.
pub trait Col {
    fn col(self) -> Option<[u8; 4]>;
}
impl Col for &str {
    fn col(self) -> Option<[u8; 4]> {
        crate::parse_hex_color(self)
    }
}
impl Col for String {
    fn col(self) -> Option<[u8; 4]> {
        crate::parse_hex_color(&self)
    }
}
impl Col for &String {
    fn col(self) -> Option<[u8; 4]> {
        crate::parse_hex_color(self)
    }
}
impl Col for crate::game::Color {
    fn col(self) -> Option<[u8; 4]> {
        Some(self.rgba8())
    }
}
impl Col for &crate::game::Color {
    fn col(self) -> Option<[u8; 4]> {
        Some(self.rgba8())
    }
}
impl Col for i64 {
    fn col(self) -> Option<[u8; 4]> {
        Some([(self >> 16) as u8, (self >> 8) as u8, self as u8, 255])
    }
}

/// `burst`'s `colors` arg. One color or a list of them.
pub trait Cols {
    fn cols(self) -> Vec<[u8; 4]>;
}
impl<C: Col + Clone> Cols for Arr<C> {
    fn cols(self) -> Vec<[u8; 4]> {
        self.iter().filter_map(|c| c.clone().col()).collect()
    }
}
impl<C: Col + Clone> Cols for &Arr<C> {
    fn cols(self) -> Vec<[u8; 4]> {
        self.iter().filter_map(|c| c.clone().col()).collect()
    }
}
impl<C: Col> Cols for Vec<C> {
    fn cols(self) -> Vec<[u8; 4]> {
        self.into_iter().filter_map(|c| c.col()).collect()
    }
}
impl Cols for &str {
    fn cols(self) -> Vec<[u8; 4]> {
        self.col().into_iter().collect()
    }
}
impl Cols for String {
    fn cols(self) -> Vec<[u8; 4]> {
        self.col().into_iter().collect()
    }
}
impl Cols for crate::game::Color {
    fn cols(self) -> Vec<[u8; 4]> {
        vec![self.rgba8()]
    }
}
impl Cols for i64 {
    fn cols(self) -> Vec<[u8; 4]> {
        self.col().into_iter().collect()
    }
}

thread_local! {
    static OUT: std::cell::RefCell<Vec<crate::GameOut>> =
        const { std::cell::RefCell::new(Vec::new()) };
}
fn out(o: crate::GameOut) {
    OUT.with(|v| v.borrow_mut().push(o));
}
/// Drain one-shot effects (`sfx`/`sample`/`burst`) recorded since the
/// last call. The native `Game::take_out` analogue.
pub fn take_out() -> Vec<crate::GameOut> {
    OUT.with(|v| std::mem::take(&mut *v.borrow_mut()))
}

fn stroke_of(c: Option<[u8; 4]>, w: f64) -> Option<([u8; 4], f64)> {
    Some((c?, if w > 0.0 { w } else { 1.0 }))
}

thread_local! {
    static PRIMS: std::cell::RefCell<Vec<crate::DrawPrim>> =
        const { std::cell::RefCell::new(Vec::new()) };
}
fn prim(p: crate::DrawPrim) {
    PRIMS.with(|v| v.borrow_mut().push(p));
}
/// Drain the prims the draw stubs recorded since the last call. The
/// native `Game::feed_and_frame` analogue, for differential tests.
pub fn take_prims() -> Vec<crate::DrawPrim> {
    PRIMS.with(|v| std::mem::take(&mut *v.borrow_mut()))
}

pub fn rect(x: f64, y: f64, w: f64, h: f64, fill: impl Col, stroke: impl Col, sw: f64) {
    prim(crate::DrawPrim::Rect {
        x,
        y,
        w,
        h,
        fill: fill.col(),
        stroke: stroke_of(stroke.col(), sw),
        hatch: None,
    });
}
pub fn ellipse(x: f64, y: f64, w: f64, h: f64, fill: impl Col, stroke: impl Col, sw: f64) {
    prim(crate::DrawPrim::Ellipse {
        x,
        y,
        w,
        h,
        fill: fill.col(),
        stroke: stroke_of(stroke.col(), sw),
        hatch: None,
    });
}
pub fn line(x: f64, y: f64, x2: f64, y2: f64, stroke: impl Col, sw: f64) {
    prim(crate::DrawPrim::Line {
        x,
        y,
        x2,
        y2,
        stroke: stroke_of(stroke.col(), sw),
        dash: None,
        head: 0.0,
    });
}
pub fn path(pts: &Arr<Arr<f64>>, closed: bool, fill: impl Col, stroke: impl Col, sw: f64) {
    prim(crate::DrawPrim::Path {
        points: pts
            .iter()
            .filter_map(|p| match (p.get(0), p.get(1)) {
                (Some(x), Some(y)) => Some((*x, *y)),
                _ => None,
            })
            .collect(),
        closed,
        fill: fill.col(),
        stroke: stroke_of(stroke.col(), sw),
        dash: None,
        hatch: None,
    });
}
pub fn text(x: f64, y: f64, text: impl AsRef<str>, size: f64, fill: impl Col) {
    prim(crate::DrawPrim::Text {
        x,
        y,
        text: text.as_ref().to_string(),
        size,
        fill: fill.col(),
        align: None,
        weight: None,
        family: None,
        stretch: None,
    });
}
pub fn ctext(x: f64, y: f64, text: impl AsRef<str>, size: f64, fill: impl Col) {
    prim(crate::DrawPrim::Text {
        x,
        y,
        text: text.as_ref().to_string(),
        size,
        fill: fill.col(),
        align: Some("center".to_string()),
        weight: None,
        family: None,
        stretch: None,
    });
}

/// `print x` → stdout (the prelude native)
pub fn print<T: std::fmt::Display>(x: T) {
    println!("{x}");
}

// ---------------------------------------------------------------------------
// std::math, `use std::math::TAU`/`PI` resolves here; the float methods
// (`x.sin()`, `float::random`) land flat on the root like the VM's methods.
// ---------------------------------------------------------------------------

pub mod math {
    pub const PI: f64 = std::f64::consts::PI;
    pub const TAU: f64 = std::f64::consts::TAU;
}

/// `use std::debug` binds the module name; its fns (`caller_line`,
/// `srcfile`, …) emit flat `mrt::` calls since mimas modules double as
/// method namespaces.
pub mod debug {}

/// `debug::caller_line(skip)`. Call-site introspection; meaningless
/// natively, so always absent.
pub fn caller_line(_skip: i64) -> Option<i64> {
    None
}
pub fn srcfile(_skip: i64) -> Option<String> {
    None
}

// float methods / `float::*`. Deterministic everywhere a VM run would be
thread_local! {
    static RANDOM_SEED: std::cell::Cell<u64> =
        const { std::cell::Cell::new(0x9e3779b97f4a7c15) };
}
pub fn random(hi: impl std::borrow::Borrow<f64>) -> f64 {
    // xorshift64, headless games want a seedable stream, not entropy
    RANDOM_SEED.with(|s| {
        let mut x = s.get();
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        s.set(x);
        (x.wrapping_mul(0x2545F4914F6CDD1D) >> 11) as f64 / (1u64 << 53) as f64 * *hi.borrow()
    })
}
/// Rewind the deterministic stream. The "seedable" half. The VM's
/// `Rng` fixture runs the same xorshift64* bit-for-bit, so a mimas
/// `random::seed(n)` lands here and a seeded interpreter draws the
/// identical sequence.
pub fn seed_random(seed: i64) {
    RANDOM_SEED.with(|s| s.set(seed as u64));
}
/// The stream's current state — [`seed_random`] writes it back. Session
/// snapshots carry it: a world that drew from `random` mid-game only
/// replays identically if the xorshift resumes where the checkpoint
/// caught it.
pub fn random_seed() -> u64 {
    RANDOM_SEED.with(|s| s.get())
}
/// `int::random(n)`. Same stream, floored to `[0, n)`
pub fn random_int(hi: i64) -> i64 {
    (random(hi as f64) as i64).clamp(0, hi.max(1) - 1)
}
/// `bool::random()`
pub fn random_bool() -> bool {
    random(1.0) < 0.5
}
pub fn sin(x: impl std::borrow::Borrow<f64>) -> f64 {
    x.borrow().sin()
}
pub fn cos(x: impl std::borrow::Borrow<f64>) -> f64 {
    x.borrow().cos()
}
pub fn tan(x: impl std::borrow::Borrow<f64>) -> f64 {
    x.borrow().tan()
}
pub fn asin(x: impl std::borrow::Borrow<f64>) -> f64 {
    x.borrow().asin()
}
pub fn acos(x: impl std::borrow::Borrow<f64>) -> f64 {
    x.borrow().acos()
}
pub fn atan(x: impl std::borrow::Borrow<f64>) -> f64 {
    x.borrow().atan()
}
pub fn atan2(y: impl std::borrow::Borrow<f64>, x: impl std::borrow::Borrow<f64>) -> f64 {
    y.borrow().atan2(*x.borrow())
}
pub fn sqrt(x: impl std::borrow::Borrow<f64>) -> f64 {
    x.borrow().sqrt()
}
pub fn pow(x: impl std::borrow::Borrow<f64>, e: impl std::borrow::Borrow<f64>) -> f64 {
    x.borrow().powf(*e.borrow())
}
pub fn exp(x: impl std::borrow::Borrow<f64>) -> f64 {
    x.borrow().exp()
}
pub fn hypot(x: impl std::borrow::Borrow<f64>, y: impl std::borrow::Borrow<f64>) -> f64 {
    x.borrow().hypot(*y.borrow())
}
pub fn floor(x: impl std::borrow::Borrow<f64>) -> f64 {
    x.borrow().floor()
}
pub fn ceil(x: impl std::borrow::Borrow<f64>) -> f64 {
    x.borrow().ceil()
}
pub fn round(x: impl std::borrow::Borrow<f64>) -> f64 {
    x.borrow().round()
}
pub fn fabs(x: impl std::borrow::Borrow<f64>) -> f64 {
    x.borrow().abs()
}

// str methods / `str::*`
pub fn replace(s: impl AsRef<str>, from: impl AsRef<str>, to: impl AsRef<str>) -> String {
    s.as_ref().replace(from.as_ref(), to.as_ref())
}
pub fn starts_with(s: impl AsRef<str>, p: impl AsRef<str>) -> bool {
    s.as_ref().starts_with(p.as_ref())
}
pub fn ends_with(s: impl AsRef<str>, p: impl AsRef<str>) -> bool {
    s.as_ref().ends_with(p.as_ref())
}
pub fn trim(s: impl AsRef<str>) -> String {
    s.as_ref().trim().to_string()
}
pub fn lines(s: impl AsRef<str>) -> Arr<String> {
    s.as_ref().lines().map(|l| l.to_string()).collect()
}
pub fn to_upper(s: impl AsRef<str>) -> String {
    s.as_ref().to_uppercase()
}
/// `s.repeat(n)`, `n` copies concatenated.
pub fn repeat(s: impl AsRef<str>, n: i64) -> String {
    s.as_ref().repeat(n.max(0) as usize)
}
/// `s.find_all(p)`. Regex matches as `[full_match, groups..]` rows;
/// `None` when the pattern doesn't compile (the VM raises, the shim
/// degrades to `None` since `x ?? y` sites only model the Option layer).
pub fn find_all(s: impl AsRef<str>, p: impl AsRef<str>) -> Option<Arr<Arr<String>>> {
    let re = regex::Regex::new(p.as_ref()).ok()?;
    Some(
        re.captures_iter(s.as_ref())
            .map(|caps| {
                caps.iter()
                    .flatten()
                    .map(|m| m.as_str().to_string())
                    .collect::<Arr<String>>()
            })
            .collect(),
    )
}
/// `c.ord()`. The codepoint of a one-char string, absent otherwise.
pub fn ord(s: impl AsRef<str>) -> Option<i64> {
    let mut it = s.as_ref().chars();
    let c = it.next()?;
    if it.next().is_none() {
        Some(c as i64)
    } else {
        None
    }
}

// array fns
pub fn enumerate<T: Clone>(v: &Arr<T>) -> Arr<(i64, T)> {
    v.iter()
        .enumerate()
        .map(|(i, x)| (i as i64, x.clone()))
        .collect()
}
/// `array::new_filled(v, n)`, `n` copies of `v`.
pub fn new_filled<T: Clone>(v: T, n: i64) -> Arr<T> {
    (0..n.max(0)).map(|_| v.clone()).collect()
}

// ---------------------------------------------------------------------------
// game::*. The rest of the headless stub surface
// ---------------------------------------------------------------------------

pub use crate::game::{Color, GameLink, GameWho, Hap, HostState, Pat, Voice};

/// The emitted program's 2D vector: the same fields and operators as the
/// notebook's std `Vec2`, as a plain struct this runtime owns (it gives
/// it `new`, the operator impls and `MVec`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}

/// The emitted program's 3D vector, as [`Vec2`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

pub fn link(_page: impl std::fmt::Debug) {}
pub fn link_ctx(_page: impl std::fmt::Debug, _ctx: impl std::fmt::Debug) {}
pub fn back() {}
pub fn quit() {}
pub fn links() -> Arr<GameLink> {
    Arr::new()
}
pub fn book() -> Arr<String> {
    Arr::new()
}
pub fn page() -> String {
    String::new()
}
pub fn theme() -> String {
    "light".into()
}
pub fn context() -> Option<String> {
    None
}
/// `game::who()`. Headless sessions have no host-attributed user.
pub fn who() -> GameWho {
    GameWho::default()
}
/// `game::raw_keys(on)`. The page claims/releases raw keyboard input;
/// a host claim routed as a `GameOut` like `sfx`/`sample`.
pub fn raw_keys(on: bool) {
    out(crate::GameOut::RawKeys { on });
}
/// `game::achieve(name)` / `game::score(board, value)`. Trophy claims,
/// routed as `GameOut`s like `sfx`.
pub fn achieve(name: impl AsRef<str>) {
    out(crate::GameOut::Achieve {
        name: name.as_ref().to_string(),
    });
}
pub fn score(board: impl AsRef<str>, value: f64) {
    out(crate::GameOut::Score {
        board: board.as_ref().to_string(),
        value,
    });
}
pub fn prose(_x: f64, _y: f64, _w: f64, _markup: impl std::fmt::Debug) {}
/// `game::sprite(name, x, y, w?, h?, angle?)`. The host resolves `name`
/// to a rasterized asset at draw time; the prim just carries it.
pub fn sprite(
    name: impl AsRef<str>,
    x: f64,
    y: f64,
    w: Option<f64>,
    h: Option<f64>,
    angle: Option<f64>,
) {
    prim(crate::DrawPrim::Sprite {
        name: name.as_ref().to_string(),
        x,
        y,
        w: w.unwrap_or(0.0),
        h: h.unwrap_or(0.0),
        angle: angle.unwrap_or(0.0),
    });
}
/// `game::tile(name, x, y, w, h, tile)`. Same asset lookup, repeated.
pub fn tile(name: impl AsRef<str>, x: f64, y: f64, w: f64, h: f64, t: f64) {
    prim(crate::DrawPrim::Tile {
        name: name.as_ref().to_string(),
        x,
        y,
        w,
        h,
        tile: t,
    });
}
/// `game::cam(cx, cy, zoom)`. The follow-cam prim; `game::cam_reset()`
/// restores field-fit mid-frame.
pub fn cam(x: f64, y: f64, zoom: f64) {
    prim(crate::DrawPrim::Cam { x, y, zoom });
}
pub fn cam_reset() {
    prim(crate::DrawPrim::Cam {
        x: 0.0,
        y: 0.0,
        zoom: 0.0,
    });
}
/// `game::qr(data, x, y, w, fill)`. Dark modules as `fill` rects inside
/// the `w`×`w` box, 4-module quiet zone; must match `game::qr` in
/// `game.rs` prim-for-prim or native/transpiled runs diverge.
pub fn qr(data: impl AsRef<str>, x: f64, y: f64, w: f64, fill: impl Col) {
    const QUIET: f64 = 4.0;
    let Ok(code) = qrcode::QrCode::new(data.as_ref().as_bytes()) else {
        return;
    };
    let n = code.width();
    let card = w / (n as f64 + QUIET * 2.0);
    let fill = fill.col();
    let modules = code.to_colors();
    for row in 0..n {
        let mut col = 0;
        while col < n {
            if modules[row * n + col] != qrcode::Color::Dark {
                col += 1;
                continue;
            }
            let mut end = col + 1;
            while end < n && modules[row * n + end] == qrcode::Color::Dark {
                end += 1;
            }
            prim(crate::DrawPrim::Rect {
                x: x + (col as f64 + QUIET) * card,
                y: y + (row as f64 + QUIET) * card,
                w: (end - col) as f64 * card,
                h: card,
                fill,
                stroke: None,
                hatch: None,
            });
            col = end;
        }
    }
}
/// `game::sfx([params], room?)`. A raw zzfx param table.
pub fn sfx(params: Arr<f64>, room: Option<f64>) {
    out(crate::GameOut::Sfx {
        params: params.into_iter().collect(),
        room: room.unwrap_or(0.0),
    });
}
/// `game::sample(name, room?)`. Play a whole named sample.
pub fn sample(name: impl AsRef<str>, room: Option<f64>) {
    out(crate::GameOut::Sample {
        name: name.as_ref().to_string(),
        rate: 1.0,
        amp: 1.0,
        room: room.unwrap_or(0.0),
    });
}
/// `game::sample_at(name, rate, amp, room?)`.
pub fn sample_at(name: impl AsRef<str>, rate: f64, amp: f64, room: Option<f64>) {
    out(crate::GameOut::Sample {
        name: name.as_ref().to_string(),
        rate,
        amp,
        room: room.unwrap_or(0.0),
    });
}
/// `sample_note`'s dynamic note arg. Midi int / float / name str,
/// mirroring the natives' `NoteArg`. Unparseable names give −1 (the
/// rest sentinel, silence), same as `midi_arg`.
pub trait Midi {
    fn midi(self) -> i64;
}
impl Midi for i64 {
    fn midi(self) -> i64 {
        self
    }
}
impl Midi for i32 {
    fn midi(self) -> i64 {
        self as i64
    }
}
impl Midi for f64 {
    fn midi(self) -> i64 {
        self.round() as i64
    }
}
impl Midi for &str {
    fn midi(self) -> i64 {
        crate::game::midi_of(self)
            .or_else(|| self.trim().parse::<f64>().ok().map(|f| f.round() as i64))
            .unwrap_or(-1)
    }
}
impl Midi for String {
    fn midi(self) -> i64 {
        self.as_str().midi()
    }
}

/// `game::sample_note(bank, note, amp, room?)`, `note` is a midi int /
/// float / note-name str (dynamic `NoteArg`).
pub fn sample_note<N: Midi>(_bank: impl AsRef<str>, note: N, amp: f64, room: Option<f64>) {
    let m = note.midi();
    if m < 0 {
        return; // a pattern rest, no sound
    }
    out(crate::GameOut::SampleNote {
        page: _bank.as_ref().to_string(),
        midi: m,
        amp,
        room: room.unwrap_or(0.0),
    });
}
/// `game::burst(x, y, n, speed, size, life, gravity, colors)`. Particle
/// burst; `colors` is a `#hex`/`Color` or a list of them (dynamic arg).
#[allow(clippy::too_many_arguments)] // mirrors the mimas signature
pub fn burst<C: Cols>(
    x: f64,
    y: f64,
    n: f64,
    speed: f64,
    size: f64,
    life: f64,
    gravity: f64,
    colors: C,
) {
    out(crate::GameOut::Burst(crate::Burst {
        x,
        y,
        count: n.max(1.0),
        speed,
        size: size.max(0.5),
        life: life.max(0.05),
        gravity,
        colors: colors.cols(),
    }));
}
/// `game::draw(x)`. Scene objects for the inspector; no headless surface.
pub fn draw<T>(_x: T) {}
pub fn draw_in<T>(_x: T, _n: i64) {}
pub fn map_pt(x: f64, y: f64) -> (f64, f64) {
    (x, y)
}
pub fn bounds() -> (f64, f64, f64, f64) {
    (0.0, 0.0, 0.0, 0.0)
}

// Color/Vec2/Vec3 assoc fns and methods. Real math, not stubs; these run
// inside rules logic, not behind the drawing boundary.
impl Color {
    pub fn rgb(r: f64, g: f64, b: f64) -> Color {
        Color { r, g, b, a: 1.0 }
    }
    pub fn rgba(r: f64, g: f64, b: f64, a: f64) -> Color {
        Color { r, g, b, a }
    }
    pub fn gray(v: f64) -> Color {
        Color {
            r: v,
            g: v,
            b: v,
            a: 1.0,
        }
    }
    pub fn hex(s: impl AsRef<str>) -> Result<Color, MErr> {
        let s = s.as_ref().trim_start_matches('#');
        let p = |i: usize| -> Result<f64, MErr> {
            u8::from_str_radix(&s[i..i + 2], 16)
                .map(|v| v as f64 / 255.0)
                .map_err(|_| format!("bad hex color #{s}"))
        };
        if s.len() != 6 {
            return Err(format!("bad hex color #{s}"));
        }
        Ok(Color {
            r: p(0)?,
            g: p(2)?,
            b: p(4)?,
            a: 1.0,
        })
    }
}
impl Vec2 {
    pub fn new(x: f64, y: f64) -> Vec2 {
        Vec2 { x, y }
    }
}
impl Vec3 {
    pub fn new(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3 { x, y, z }
    }
}

pub fn with_alpha(c: &Color, a: f64) -> Color {
    Color { a, ..*c }
}
pub fn to_hex(c: &Color) -> String {
    let q = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", q(c.r), q(c.g), q(c.b))
}
/// `x.lerp(y, t)`. Overloaded on Color/Vec2/Vec3/f64 via a trait so the
/// one flat `mrt::lerp` emission serves them all.
pub trait MLerp {
    fn mlerp(&self, o: &Self, t: f64) -> Self;
}
impl MLerp for Color {
    fn mlerp(&self, o: &Self, t: f64) -> Self {
        let l = |a: f64, b: f64| a + (b - a) * t;
        Color {
            r: l(self.r, o.r),
            g: l(self.g, o.g),
            b: l(self.b, o.b),
            a: l(self.a, o.a),
        }
    }
}
impl MLerp for Vec2 {
    fn mlerp(&self, o: &Self, t: f64) -> Self {
        Vec2 {
            x: self.x + (o.x - self.x) * t,
            y: self.y + (o.y - self.y) * t,
        }
    }
}
impl MLerp for Vec3 {
    fn mlerp(&self, o: &Self, t: f64) -> Self {
        Vec3 {
            x: self.x + (o.x - self.x) * t,
            y: self.y + (o.y - self.y) * t,
            z: self.z + (o.z - self.z) * t,
        }
    }
}
impl MLerp for f64 {
    fn mlerp(&self, o: &Self, t: f64) -> Self {
        self + (o - self) * t
    }
}
pub fn lerp<T: MLerp>(a: &T, b: &T, t: f64) -> T {
    a.mlerp(b, t)
}
/// `v.dot(w)` / `v.dist(w)` / `v.norm()`. Vec2 and Vec3 share the names.
pub trait MVec {
    fn dot(&self, o: &Self) -> f64;
    fn norm(&self) -> Self;
    fn vlen(&self) -> f64;
    fn dist(&self, o: &Self) -> f64;
}
impl MVec for Vec2 {
    fn dot(&self, o: &Self) -> f64 {
        self.x * o.x + self.y * o.y
    }
    fn vlen(&self) -> f64 {
        self.x.hypot(self.y)
    }
    fn norm(&self) -> Self {
        let l = self.vlen();
        if l == 0.0 {
            *self
        } else {
            Vec2 {
                x: self.x / l,
                y: self.y / l,
            }
        }
    }
    fn dist(&self, o: &Self) -> f64 {
        (self.x - o.x).hypot(self.y - o.y)
    }
}
impl MVec for Vec3 {
    fn dot(&self, o: &Self) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    fn vlen(&self) -> f64 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }
    fn norm(&self) -> Self {
        let l = self.vlen();
        if l == 0.0 {
            *self
        } else {
            Vec3 {
                x: self.x / l,
                y: self.y / l,
                z: self.z / l,
            }
        }
    }
    fn dist(&self, o: &Self) -> f64 {
        ((self.x - o.x).powi(2) + (self.y - o.y).powi(2) + (self.z - o.z).powi(2)).sqrt()
    }
}
/// Vec2/Vec3 field accessors arrive as flat `mrt::` method emissions,
/// `dot`/`norm`/`len`/`dist` need their own names since `len` is claimed
/// by collection length in the emitter's method table.
pub fn mdot<T: MVec>(a: &T, b: &T) -> f64 {
    a.dot(b)
}
pub fn mnorm<T: MVec>(a: &T) -> T {
    a.norm()
}
pub fn vlen<T: MVec>(a: &T) -> f64 {
    a.vlen()
}
pub fn vdist<T: MVec>(a: &T, b: &T) -> f64 {
    a.dist(b)
}
pub fn cross(a: &Vec3, b: &Vec3) -> Vec3 {
    Vec3 {
        x: a.y * b.z - a.z * b.y,
        y: a.z * b.x - a.x * b.z,
        z: a.x * b.y - a.y * b.x,
    }
}
/// `x.neg()`. Vec negation arrives as a flat method call.
pub fn mneg2(a: &Vec2) -> Vec2 {
    Vec2 { x: -a.x, y: -a.y }
}
pub fn mneg3(a: &Vec3) -> Vec3 {
    Vec3 {
        x: -a.x,
        y: -a.y,
        z: -a.z,
    }
}

// Vec arithmetic. Mimas `+ - * /` component-wise, scalars mix both ways.
macro_rules! vecops {
    ($V:ident { $($f:ident),+ }) => {
        impl std::ops::Add for $V {
            type Output = $V;
            fn add(self, o: $V) -> $V { $V { $($f: self.$f + o.$f),+ } }
        }
        impl std::ops::Sub for $V {
            type Output = $V;
            fn sub(self, o: $V) -> $V { $V { $($f: self.$f - o.$f),+ } }
        }
        impl std::ops::Mul for $V {
            type Output = $V;
            fn mul(self, o: $V) -> $V { $V { $($f: self.$f * o.$f),+ } }
        }
        impl std::ops::Mul<f64> for $V {
            type Output = $V;
            fn mul(self, s: f64) -> $V { $V { $($f: self.$f * s),+ } }
        }
        impl std::ops::Mul<$V> for f64 {
            type Output = $V;
            fn mul(self, v: $V) -> $V { $V { $($f: v.$f * self),+ } }
        }
        impl std::ops::Div for $V {
            type Output = $V;
            fn div(self, o: $V) -> $V { $V { $($f: self.$f / o.$f),+ } }
        }
        impl std::ops::Div<f64> for $V {
            type Output = $V;
            fn div(self, s: f64) -> $V { $V { $($f: self.$f / s),+ } }
        }
        impl std::ops::Neg for $V {
            type Output = $V;
            fn neg(self) -> $V { $V { $($f: -self.$f),+ } }
        }
    };
}
vecops!(Vec2 { x, y });
vecops!(Vec3 { x, y, z });

// ---------------------------------------------------------------------------
// host::*. Chrome commands + queries. Commands emit the same `GameOut`s
// the VM's `emit` produces (the host's fx consumer reads them off the
// frame's `out` array identically); queries read the `HostState`
// snapshot this frame's [`Input`] carried. The same `input.host` the VM
// natives read back. A frame JSON with no `host` block answers the
// default state, exactly like a VM session the host doesn't narrate to.
// ---------------------------------------------------------------------------

pub mod host {
    use super::{out, Arr};

    /// This frame's chrome snapshot, as published by `set_frame`,
    /// `game::input().host` on the VM.
    fn hs() -> crate::game::HostState {
        super::input().host
    }

    /// `host::say(text)`, narration overlay line; replaces the last.
    pub fn say(text: impl AsRef<str>) {
        out(crate::GameOut::Say {
            text: text.as_ref().to_string(),
        });
    }
    /// `host::press(key)`, one keypress through the host's real dispatch.
    pub fn press(key: impl AsRef<str>) {
        out(crate::GameOut::Press {
            key: key.as_ref().to_string(),
        });
    }
    /// `host::go(page)`, open `page`.
    pub fn go(page: impl AsRef<str>) {
        out(crate::GameOut::Go {
            page: page.as_ref().to_string(),
        });
    }
    /// `host::focus(n)`, focus card `n` (0-based), caret at its start.
    pub fn focus(n: i64) {
        out(crate::GameOut::Focus { index: n });
    }
    /// `host::spot(n)` / `host::spot(n, sel)`, ring card `n` (and the
    /// `sel` element inside it when given); −1 clears.
    pub fn spot(n: i64, sel: &Option<String>) {
        out(crate::GameOut::Spot {
            card: n,
            sel: sel.clone(),
        });
    }
    /// `host::insert(text)`, type `text` into the focused card's editor.
    pub fn insert(text: impl AsRef<str>) {
        out(crate::GameOut::Insert {
            text: text.as_ref().to_string(),
        });
    }
    /// `host::set_card(index, text)`, replace card `index`'s whole text.
    pub fn set_card(index: i64, text: impl AsRef<str>) {
        out(crate::GameOut::SetCard {
            index,
            text: text.as_ref().to_string(),
        });
    }
    /// `host::set_const(page, name, value)`, rewrite `const name`'s
    /// numeric literal on `page` (any page by name).
    pub fn set_const(page: impl AsRef<str>, name: impl AsRef<str>, value: f64) {
        out(crate::GameOut::SetConst {
            page: page.as_ref().to_string(),
            name: name.as_ref().to_string(),
            value,
        });
    }
    /// `host::choices(labels)`, transient: re-emit per frame while the
    /// choice stands; stop and the buttons go away.
    pub fn choices(labels: &Arr<String>) {
        out(crate::GameOut::Choices {
            labels: labels.iter().cloned().collect(),
        });
    }
    /// `host::portal_screen(name, x, y, w, h, mode)`, transient like
    /// `choices`: the standing portal is re-emitted each frame.
    pub fn portal_screen(name: impl AsRef<str>, x: f64, y: f64, w: f64, h: f64, mode: impl AsRef<str>) {
        portal(name.as_ref(), [x, y, w, h], crate::PortalAnchor::Screen, mode.as_ref());
    }
    /// `host::portal_canvas(name, x, y, w, h, mode)`, on the page's sheet.
    pub fn portal_canvas(name: impl AsRef<str>, x: f64, y: f64, w: f64, h: f64, mode: impl AsRef<str>) {
        portal(name.as_ref(), [x, y, w, h], crate::PortalAnchor::Canvas, mode.as_ref());
    }
    fn portal(name: &str, [x, y, w, h]: [f64; 4], anchor: crate::PortalAnchor, mode: &str) {
        let mode = if mode == "readonly" { crate::PortalMode::Readonly } else { crate::PortalMode::Interactive };
        out(crate::GameOut::Portal { name: name.to_string(), x, y, w, h, anchor, mode });
    }
    /// `host::unportal(name)`, retract a portal now rather than at the
    /// end of the frame that stopped emitting it.
    pub fn unportal(name: impl AsRef<str>) {
        out(crate::GameOut::Unportal {
            name: name.as_ref().to_string(),
        });
    }
    /// `host::page()`, name of the page currently open (`""` mid-swap).
    pub fn page() -> String {
        hs().page
    }
    /// `host::mode()`, the open page's UI mode (`"edit"`/`"draw"`).
    pub fn mode() -> String {
        hs().mode
    }
    /// `host::cards()`, how many cards the open page carries.
    pub fn cards() -> i64 {
        hs().cards
    }
    /// `host::focused()`, index of the focused card, or −1.
    pub fn focused() -> i64 {
        hs().focused
    }
    /// `host::game_on()`, a foreground game session is running.
    pub fn game_on() -> bool {
        hs().game_on
    }
    /// `host::view_w()` / `host::view_h()`, the viewport a
    /// screen-anchored portal rect lives in, CSS px.
    pub fn view_w() -> f64 {
        hs().view_w
    }
    pub fn view_h() -> f64 {
        hs().view_h
    }
}

// ---------------------------------------------------------------------------
// music::*, pat/Voice/Hap combinators. Method calls on music adts route
// here via `mrt::music::{m}`, keeping `when`/`stack`/`fire`/`color`/`tile`
// out of the flat root is what lets `pl::when`/`str::repeat` coexist.
// ---------------------------------------------------------------------------

pub mod music {
    use super::*;

    /// The shared 21-slot zzfx table, mirrors `synth_table` in
    /// `eval/src/game.rs` (slot 0 base vol 0.4, slot 1 pitch jitter
    /// 0.0012, slot 6 shape, 7 curve, 3/4/5 attack/sustain/release,
    /// 17 sustain level, 20 negative cutoff).
    #[allow(clippy::too_many_arguments)]
    fn synth_table(
        shape: f64,
        curve: f64,
        attack: f64,
        sustain: f64,
        sustain_lvl: f64,
        release: f64,
        cut_hz: f64,
    ) -> Vec<f64> {
        let mut t = vec![0.0; 21];
        t[0] = 0.4;
        t[1] = 0.0012;
        t[3] = attack;
        t[4] = sustain;
        t[5] = release;
        t[6] = shape;
        t[7] = curve;
        t[17] = sustain_lvl;
        if cut_hz > 0.0 {
            t[20] = -cut_hz;
        }
        t
    }
    /// `music::synth(shape, curve, attack, sustain, sustain_lvl,
    /// release, cut_hz)`, the fixed-length pluck table.
    #[allow(clippy::too_many_arguments)]
    pub fn synth(
        shape: f64,
        curve: f64,
        attack: f64,
        sustain: f64,
        sustain_lvl: f64,
        release: f64,
        cut_hz: f64,
    ) -> Voice {
        Voice {
            params: synth_table(shape, curve, attack, sustain, sustain_lvl, release, cut_hz),
        }
    }
    /// `music::adsr(shape, curve, attack, decay, sustain_lvl, release,
    /// cut_hz)`, held-note envelope (decay lives in slot 18).
    #[allow(clippy::too_many_arguments)]
    pub fn adsr(
        shape: f64,
        curve: f64,
        attack: f64,
        decay: f64,
        sustain_lvl: f64,
        release: f64,
        cut_hz: f64,
    ) -> Voice {
        let mut t = synth_table(
            shape,
            curve,
            attack,
            0.0,
            sustain_lvl.max(0.001),
            release,
            cut_hz,
        );
        t[18] = decay;
        Voice { params: t }
    }
    /// `music::sfx(v)`, emit a Voice as a one-shot effect; headless silent.
    /// `music::sfx(v)`, emit a Voice as a one-shot effect.
    pub fn sfx(v: impl std::borrow::Borrow<Voice>, room: Option<f64>) {
        let mut t = v.borrow().params.clone();
        while t.len() < 21 {
            t.push(0.0);
        }
        out(crate::GameOut::Sfx {
            params: t,
            room: room.unwrap_or(0.0),
        });
    }
    pub fn pat(_spec: impl std::fmt::Debug) -> Pat {
        Pat {
            period: 1.0,
            haps: vec![],
            spec: String::new(),
            score: String::new(),
        }
    }
    pub fn pattern(spec: impl std::fmt::Debug) -> Pat {
        pat(spec)
    }
    /// `music::note(…)`, accepts a spec string or a midi-ish value.
    pub fn note<T>(_spec: T) -> Pat {
        Pat {
            period: 1.0,
            haps: vec![],
            spec: String::new(),
            score: String::new(),
        }
    }
    pub fn s<T>(_spec: T) -> Pat {
        note(_spec)
    }
    /// `music::midi("Bb0")`/`midi(7st)`/`midi(60)`, pitch as a midi int.
    pub fn midi<T>(_n: T) -> i64 {
        60
    }
    pub fn notes(_s: impl std::fmt::Debug) -> Arr<i64> {
        Arr::new()
    }
    pub fn hz<T>(_n: T) -> f64 {
        440.0
    }
    /// `music::rate(7st)`, semitones to a playback rate.
    pub fn rate<T>(_n: T) -> f64 {
        1.0
    }
    /// `music::play(v, note, room?)`, `note` is a midi int/float/name
    /// (`NoteArg`).
    pub fn play<N>(_v: impl std::borrow::Borrow<Voice>, _note: N, _room: Option<f64>) -> bool {
        true
    }
    /// `music::play_with(v, note, amp, cut_hz, room?)`.
    pub fn play_with<N>(
        _v: impl std::borrow::Borrow<Voice>,
        _note: N,
        _amp: f64,
        _cut_hz: f64,
        _room: Option<f64>,
    ) -> bool {
        true
    }
    /// `music::play_for(v, note, amp, cut_hz, secs)`.
    pub fn play_for<N>(
        _v: impl std::borrow::Borrow<Voice>,
        _note: N,
        _amp: f64,
        _cut_hz: f64,
        _secs: f64,
        _room: Option<f64>,
    ) -> bool {
        true
    }
    /// `music::ramp(lo, hi, t0, span, t)`, holds `lo` until `t0`, reaches
    /// `hi` `span` later, clamps outside. Real impl, pages ramp cutoffs
    /// through it inside rule logic.
    pub fn ramp(lo: f64, hi: f64, t0: f64, span: f64, t: f64) -> f64 {
        if span <= 0.0 {
            return hi;
        }
        let u = ((t - t0) / span).clamp(0.0, 1.0);
        lo + (hi - lo) * u
    }
    pub fn setcpm<T>(_c: T) -> f64 {
        0.0
    }
    pub fn cpm() -> f64 {
        0.0
    }
    pub fn euclid(p: &Pat, _k: i64, _n: i64) -> Pat {
        p.clone()
    }
    pub fn chord_notes(_spec: impl std::fmt::Debug) -> Arr<i64> {
        Arr::new()
    }

    // -- Pat combinators: `p.f(…)` → `mrt::music::f(&p, …)` --------------

    /// `p.fire(prev, t)`, haps between the last commit and now; headless
    /// audio never advances so there's nothing to fire.
    pub fn fire(_p: &Pat, _prev: f64, _t: f64) -> Arr<Hap> {
        Arr::new()
    }
    macro_rules! pat_id {
        ($f:ident, $($a:ident : $t:ty),*) => {
            pub fn $f(p: &Pat, $(#[allow(unused_variables)] $a: $t),*) -> Pat { p.clone() }
        };
    }
    pat_id!(mask, spec: String);
    /// `p.mask_h(m)`, mask by another pattern's onsets.
    pub fn mask_h(p: &Pat, _m: impl std::borrow::Borrow<Pat>) -> Pat {
        p.clone()
    }
    pat_id!(stretch, by: f64);
    /// `p.slow(spec)`/`p.fast(spec)`. `CtlArg` accepts f64 or str.
    pub fn slow<T>(p: &Pat, _spec: T) -> Pat {
        p.clone()
    }
    /// see `slow`
    pub fn fast<T>(p: &Pat, _spec: T) -> Pat {
        p.clone()
    }
    pat_id!(add, spec: String);
    pat_id!(color, spec: String);
    pat_id!(room, amt: f64);
    pat_id!(late, by: f64);
    pat_id!(rev,);
    pat_id!(transpose, by: f64);
    pat_id!(structure, spec: String);
    pat_id!(scale, spec: String);
    pat_id!(tag, spec: String);
    pat_id!(sound, spec: String);
    pat_id!(tile, per: f64);
    pat_id!(pat_shift, by: f64);
    pat_id!(pat_repeat, n: i64);
    // `p.adsr("a:d:s:r")` (the Pat-level adsr combinator (the Voice ctor
    // keeps the `adsr` name) same split the VM uses, `adsr_pat`).
    pat_id!(adsr_pat, spec: String);
    /// `p.layer([(t, amt)], spec)`
    pub fn layer(p: &Pat, _amps: &Arr<(f64, f64)>, _spec: String) -> Pat {
        p.clone()
    }
    /// `p.voicing(dict)`. `"<cm7 bb7>"`-style chord dictionary
    pub fn voicing(p: &Pat, _spec: impl AsRef<str>) -> Pat {
        p.clone()
    }
    /// `p.delay(d, taps)`, the echo taps as a `[Pat]` list.
    pub fn delay(p: &Pat, _d: f64, taps: i64) -> Arr<Pat> {
        (0..taps.max(0)).map(|_| p.clone()).collect()
    }
    /// `p.stack(q)`
    pub fn stack(p: &Pat, _o: impl std::borrow::Borrow<Pat>) -> Pat {
        p.clone()
    }
    // fn-valued combinators take `Fn(&Pat)`, the generated closures bind
    // `&Pat` and emit `(*p)` at use sites (the `Fn1<Pat,Pat>` VM shape borrows
    // here since generated code owns nothing)
    /// `p.every(n, f)`, headless evaluates `f` once for effect, keeps `p`
    pub fn every(p: &Pat, _n: impl std::borrow::Borrow<i64>, f: impl Fn(&Pat) -> Pat) -> Pat {
        let _ = f(p);
        p.clone()
    }
    /// `p.when(x, f)`
    pub fn when<T: Clone>(p: &Pat, _x: T, f: impl Fn(&Pat) -> Pat) -> Pat {
        let _ = f(p);
        p.clone()
    }
    /// `p.sometimes(f)`
    pub fn sometimes(p: &Pat, f: impl Fn(&Pat) -> Pat) -> Pat {
        let _ = f(p);
        p.clone()
    }
    /// `p.sometimes_by(by, f)`
    pub fn sometimes_by(p: &Pat, _by: f64, f: impl Fn(&Pat) -> Pat) -> Pat {
        let _ = f(p);
        p.clone()
    }
    /// `p.off(x, f)`
    pub fn off<T: Clone>(p: &Pat, _x: T, f: impl Fn(&Pat) -> Pat) -> Pat {
        let _ = f(p);
        p.clone()
    }
    /// `music::pat_every(p, q, n)`, the ApplyMerge lowering targets these:
    /// the compiler rewrites `p.every(n, f)` to `pat_every(p, f(p), n)`
    /// when `f` is a pat expression rather than a closure.
    pub fn pat_every(p: &Pat, _q: impl std::borrow::Borrow<Pat>, _n: i64) -> Pat {
        p.clone()
    }
    pub fn pat_when(
        p: &Pat,
        _q: impl std::borrow::Borrow<Pat>,
        _m: impl std::borrow::Borrow<Pat>,
    ) -> Pat {
        p.clone()
    }
    pub fn pat_off(p: &Pat, _q: impl std::borrow::Borrow<Pat>, _d: f64) -> Pat {
        p.clone()
    }
    pub fn pat_sometimes(p: &Pat, _q: impl std::borrow::Borrow<Pat>) -> Pat {
        p.clone()
    }
    pub fn pat_sometimes_by(p: &Pat, _q: impl std::borrow::Borrow<Pat>, _prob: f64) -> Pat {
        p.clone()
    }

    // -- Voice slot mutators: `v.f(x)` chains ----------------------------

    /// Set slot `i`, padding the table, the `slot()` helper in
    /// `eval/src/game.rs`'s twin.
    fn vslot(v: &Voice, i: usize, x: f64) -> Voice {
        let mut t = v.params.clone();
        while t.len() <= i {
            t.push(0.0);
        }
        t[i] = x;
        Voice { params: t }
    }
    pub fn vol(v: &Voice, x: f64) -> Voice {
        vslot(v, 0, x)
    }
    pub fn jitter(v: &Voice, x: f64) -> Voice {
        vslot(v, 1, x)
    }
    pub fn freq(v: &Voice, x: f64) -> Voice {
        vslot(v, 2, x)
    }
    pub fn slide(v: &Voice, x: f64) -> Voice {
        vslot(v, 8, x)
    }
    pub fn noise(v: &Voice, x: f64) -> Voice {
        vslot(v, 13, x)
    }
    pub fn modu(v: &Voice, x: f64) -> Voice {
        vslot(v, 14, x)
    }
    pub fn echo(v: &Voice, x: f64) -> Voice {
        vslot(v, 16, x)
    }
    pub fn sustain_lvl(v: &Voice, x: f64) -> Voice {
        vslot(v, 17, x)
    }
}

/// `xs.shuffle()`. In-place Fisher-Yates, mirroring the VM's `&mut`
/// native. The VM uses `rand::rng()`; headless runs get the same
/// deterministic stream `random` does.
pub fn shuffle<T: Clone>(v: &mut Arr<T>) {
    let mut xs: Vec<T> = v.iter().cloned().collect();
    for i in (1..xs.len()).rev() {
        let j = (random(i as f64 + 1.0) as usize).min(i);
        xs.swap(i, j);
    }
    *v = xs.into_iter().collect();
}

/// `array::new()`/`dict::new()`. Both emit `mrt::new`; inference picks the
/// concrete `Default` for the annotated binding.
pub fn new<T: Default>() -> T {
    T::default()
}

/// `MErr("…")`. Mimas's error constructor; natively `MErr` is `String`.
#[allow(non_snake_case)]
pub fn MErr(s: impl Into<String>) -> MErr {
    s.into()
}

// ---------------------------------------------------------------------------
// layout::*. Generated-code entry points into `crate::layout`'s arena +
// taffy compute. The interpreter's `layout` module uses the same `Arena`
// per-VM; transpiled pages get the thread-local below. Same code either
// way, so rects match bit for bit.
// ---------------------------------------------------------------------------
pub mod layout {
    use super::{Arr, MErr};
    pub use crate::layout::{split, Arena, LNode, Rect};
    use std::cell::RefCell;

    thread_local! {
        static ARENA: RefCell<Arena> = RefCell::new(Arena::default());
    }

    fn arena<R>(f: impl FnOnce(&mut Arena) -> R) -> R {
        ARENA.with(|a| f(&mut a.borrow_mut()))
    }

    fn or_fail<T>(r: Result<T, MErr>) -> T {
        r.unwrap_or_else(|e| panic!("{e}"))
    }

    pub fn leaf(id: impl AsRef<str>, w: f64, h: f64) -> LNode {
        arena(|a| a.leaf(id, w, h))
    }

    pub fn flex(id: impl AsRef<str>, share: f64) -> LNode {
        arena(|a| a.flex(id, share))
    }

    pub fn row(gap: f64, kids: Arr<LNode>) -> LNode {
        arena(|a| or_fail(a.row(gap, &kids.iter().copied().collect::<Vec<_>>())))
    }

    pub fn column(gap: f64, kids: Arr<LNode>) -> LNode {
        arena(|a| or_fail(a.column(gap, &kids.iter().copied().collect::<Vec<_>>())))
    }

    pub fn pad(node: LNode, p: f64) -> LNode {
        arena(|a| or_fail(a.pad(node, p)))
    }

    pub fn named(node: LNode, id: impl AsRef<str>) -> LNode {
        arena(|a| or_fail(a.named(node, id)))
    }

    pub fn grow(node: LNode, share: f64) -> LNode {
        arena(|a| or_fail(a.grow(node, share)))
    }

    pub fn compute(node: LNode, x: f64, y: f64, w: f64, h: f64) -> Arr<Rect> {
        arena(|a| or_fail(a.compute(node, x, y, w, h)))
            .into_iter()
            .collect()
    }

    pub fn split_row(x: f64, y: f64, w: f64, h: f64, gap: f64, sizes: Arr<f64>) -> Arr<Rect> {
        or_fail(split(
            false,
            x,
            y,
            w,
            h,
            gap,
            &sizes.iter().copied().collect::<Vec<_>>(),
        ))
        .into_iter()
        .collect()
    }

    pub fn split_col(x: f64, y: f64, w: f64, h: f64, gap: f64, sizes: Arr<f64>) -> Arr<Rect> {
        or_fail(split(
            true,
            x,
            y,
            w,
            h,
            gap,
            &sizes.iter().copied().collect::<Vec<_>>(),
        ))
        .into_iter()
        .collect()
    }

    pub fn reset() {
        arena(|a| a.reset());
    }

    /// The arena's node count, a checkpoint token for [`Sess`]: the
    /// table is append-only, so a snap's `LNode`s all index below it.
    pub fn arena_len() -> usize {
        arena(|a| a.len())
    }

    /// Rewind the arena to a checkpointed length, nodes allocated after
    /// it belong to the abandoned timeline, and truncating makes the
    /// replayed tail re-derive the same `LNode` ids.
    pub fn arena_truncate(len: usize) {
        arena(|a| a.truncate(len));
    }
}

pub use layout::{LNode, Rect};

// ---------------------------------------------------------------------------
// session. A rustgen `__init`/`__step`/`__draw` world driven frame by frame,
// with the checkpoint ring that makes replay seeks cheap.
// ---------------------------------------------------------------------------

/// What one fed frame produced. The prims `__draw` recorded and the
/// one-shot effects (`sfx`/`burst`/`host::*` commands) it emitted, drained
/// out of mrt's recorders. The native analogue of
/// `Game::feed_and_frame` + `Game::take_out`.
#[derive(Debug, Default)]
pub struct FrameOut {
    pub prims: Vec<crate::DrawPrim>,
    pub outs: Vec<crate::GameOut>,
}

/// One checkpoint. The whole native session state as a clone. `w` is the
/// page's world (`Arr`/`MDict` share structure, so this is cheap); `seed`
/// and `arena` are the only mrt state that persists across frame
/// boundaries. Everything else (`FRAME_INP`, `PRIMS`, `OUT`) is
/// per-frame scratch the runner republishes.
struct Snap<W> {
    /// Ring id, the handle [`Sess::restore`]/[`Sess::snap_drop`] take.
    id: u32,
    /// Fed-frame count when taken: restoring leaves the session having
    /// seen `tape[0..frame)`, the landing index is `frame - 1`.
    frame: u64,
    /// `RANDOM_SEED` at snap time, `float::random`'s xorshift position.
    seed: u64,
    /// `layout`'s arena length — handles the snap's `w` holds all index
    /// below it (the table is append-only).
    arena: usize,
    w: W,
}

/// A running native page session, `__init`/`__step`/`__draw` over a
/// cloned `W`, plus the input tape and checkpoint ring a seek replays
/// from. The VM path's twin is `game::Game` + `GameSnap`; here the whole
/// heap *is* `w`, so a snapshot is a struct clone, no walk, no
/// unshareable cases.
///
/// The ring mirrors the web host's replay panel (`RP_SNAP_EVERY`/
/// `RP_SNAP_CAP`): one snap every `snap_every` fed frames, thinned past
/// `snap_cap` by merging the densest pair (frame 0 and the newest stay).
/// [`Sess::seek`] restores the newest snap at-or-before the target and
/// refeeds the recorded tape's remainder. A backward scrub costs
/// `≤ snap_every` frames instead of the whole prefix.
///
/// `RANDOM_SEED` is thread-local, the generated code's one stream, so
/// each `Sess` parks its own cursor in `rng` and swaps it in around
/// `run_frame` (and `__init`). Sessions on one module interleave
/// without sharing draws, and a seeded session replays bit-identically
/// no matter what else ran in between.
pub struct Sess<W> {
    w: W,
    /// Fed frames, the JS host's `sess.frames`. `tape.len()` equals it
    /// outside a mid-seek refeed.
    steps: u64,
    init: fn() -> W,
    step: fn(&mut W, &Input, &Arr<Ev>),
    draw: fn(&mut W, &Input, &Arr<Ev>),
    /// Every fed frame's input, in order, the recording [`Sess::seek`]
    /// replays. A live `frame` call after a backward seek truncates the
    /// tail past `steps` first: the abandoned timeline's inputs don't
    /// survive takeover.
    tape: Vec<(Input, Arr<Ev>)>,
    /// Checkpoints sorted by `frame`, host snaps ride `snap()`, the
    /// auto-ring drops one every `snap_every` fed frames.
    snaps: Vec<Snap<W>>,
    next_snap: u32,
    snap_every: u64,
    snap_cap: usize,
    /// `RANDOM_SEED`/arena at `new`, the frame-0 floor a seek falls back
    /// to when no snap covers the target (its own `Snap` may have been
    /// dropped by the host).
    seed0: u64,
    arena0: usize,
    /// This session's parked stream cursor, swapped into `RANDOM_SEED`
    /// around every `run_frame`, so the thread-local stream a *seeded*
    /// session draws is exactly its own.
    rng: u64,
    /// Restores served, the probe proving a seek took the snapshot path.
    restores: u64,
    /// Whether the ring can checkpoint at all. `w.clone()` is an honest
    /// snapshot only when clone is deep; a `Shared`-card world clones
    /// its handle, so every "checkpoint" would alias live state and a
    /// restore would land on the *current* frame. `new_shared` leaves
    /// the ring empty, `seek` replays the tape from `__init` instead.
    snaps_on: bool,
}

impl<W: Clone> Sess<W> {
    fn build(
        init: fn() -> W,
        step: fn(&mut W, &Input, &Arr<Ev>),
        draw: fn(&mut W, &Input, &Arr<Ev>),
        snaps_on: bool,
        seed: Option<u64>,
    ) -> Sess<W> {
        if let Some(s) = seed {
            seed_random(s as i64);
        }
        let seed0 = random_seed();
        let arena0 = layout::arena_len();
        let w = init();
        let mut s = Sess {
            w,
            steps: 0,
            init,
            step,
            draw,
            tape: Vec::new(),
            snaps: Vec::new(),
            next_snap: 0,
            snap_every: 60,
            snap_cap: 32,
            seed0,
            arena0,
            rng: random_seed(), // the post-`__init` position, draws inside init advance it too
            restores: 0,
            snaps_on,
        };
        if snaps_on {
            s.snap(); // the ring's floor, seeks never restart cold
        }
        s
    }

    /// Start a session on the page's generated drivers, snapshots at
    /// frame 0 immediately (the ring's floor) and every 60 fed frames
    /// after, keeping at most 32.
    pub fn new(
        init: fn() -> W,
        step: fn(&mut W, &Input, &Arr<Ev>),
        draw: fn(&mut W, &Input, &Arr<Ev>),
    ) -> Sess<W> {
        Self::build(init, step, draw, true, None)
    }

    /// `new` on a fixed random seed, `__init` and every frame draw the
    /// same stream a same-seeded VM session (or tape replay) sees.
    pub fn new_seeded(
        seed: u64,
        init: fn() -> W,
        step: fn(&mut W, &Input, &Arr<Ev>),
        draw: fn(&mut W, &Input, &Arr<Ev>),
    ) -> Sess<W> {
        Self::build(init, step, draw, true, Some(seed))
    }

    /// `new` for a world whose `Clone` aliases mutable cards,
    /// `Sess<Shared<W>>` lowered pages. Snapshots can't freeze a shared
    /// card, so the ring stays empty: `snap` returns `u32::MAX`,
    /// `restore`/`seek` can't find a checkpoint, and a backward `seek`
    /// falls through to `rewind` + tape replay, slower, never wrong.
    pub fn new_shared(
        init: fn() -> W,
        step: fn(&mut W, &Input, &Arr<Ev>),
        draw: fn(&mut W, &Input, &Arr<Ev>),
    ) -> Sess<W> {
        let mut s = Self::build(init, step, draw, false, None);
        s.snap_every = 0;
        s
    }

    /// `new_shared` on a fixed random seed.
    pub fn new_shared_seeded(
        seed: u64,
        init: fn() -> W,
        step: fn(&mut W, &Input, &Arr<Ev>),
        draw: fn(&mut W, &Input, &Arr<Ev>),
    ) -> Sess<W> {
        let mut s = Self::build(init, step, draw, false, Some(seed));
        s.snap_every = 0;
        s
    }

    /// Override the ring policy, `every: 0` leaves the frame-0 floor and
    /// explicit [`Sess::snap`] calls only.
    pub fn set_snap_policy(&mut self, every: u64, cap: usize) {
        self.snap_every = every;
        self.snap_cap = cap.max(1);
    }

    /// Fed frames so far.
    pub fn steps(&self) -> u64 {
        self.steps
    }
    /// The live world, read-only, for transcript signatures and tests.
    pub fn world(&self) -> &W {
        &self.w
    }
    /// Checkpoint restores this session has served.
    pub fn restores(&self) -> u64 {
        self.restores
    }

    /// `set_frame` → `__step` → `set_frame` → `__draw`, then drain, the
    /// same per-frame contract games-wasm/live-wasm hand the host. The
    /// session's random cursor rides in and out around the frame, so the
    /// shared `RANDOM_SEED` stream this page draws is its own even when
    /// sibling sessions interleave on this module.
    fn run_frame(&mut self, inp: &Input, evs: &Arr<Ev>) -> FrameOut {
        seed_random(self.rng as i64);
        set_frame(inp, evs);
        (self.step)(&mut self.w, inp, evs);
        set_frame(inp, evs);
        (self.draw)(&mut self.w, inp, evs);
        self.rng = random_seed();
        self.steps += 1;
        if self.snap_every > 0 && self.steps % self.snap_every == 0 {
            self.snap();
        }
        FrameOut {
            prims: take_prims(),
            outs: take_out(),
        }
    }

    /// Feed one frame, the native `gameFrameAt` twin. A feed past a
    /// backward seek is a live takeover: the recorded tail and the snaps
    /// that watched it belong to the abandoned timeline.
    pub fn frame(&mut self, inp: &Input, evs: &Arr<Ev>) -> FrameOut {
        self.tape.truncate(self.steps as usize);
        self.snaps.retain(|s| s.frame <= self.steps);
        self.tape.push((inp.clone(), evs.clone()));
        self.run_frame(inp, evs)
    }

    /// `frame` on the wire format — `{"held","mouseX",…,"events"}` JSON
    /// in, `{prims, out, lines, finished, steps}` out. A `seed` key on
    /// the frame (the tape's frame 0 carries it) re-pins this session's
    /// stream, the wasm host's `gameFrameAt` does the same, so a
    /// verbatim tape refeed reproduces on either engine.
    pub fn frame_json(&mut self, input: &serde_json::Value) -> Result<String, String> {
        if let Some(s) = input["seed"].as_u64() {
            self.rng = s;
        }
        let (inp, evs) = crate::game::input_from_json(input);
        let evs: Arr<Ev> = evs.into_iter().collect();
        let out = self.frame(&inp, &evs);
        crate::game::frame_json(&out.prims, &out.outs, self.steps).map_err(|e| e.to_string())
    }

    /// Checkpoint the session now, returns the ring id
    /// [`Sess::restore`]/[`Sess::snap_drop`] take. Dedupes on `steps`: a
    /// snap at a fed count the ring already holds returns that id.
    /// `u32::MAX` on a `new_shared` session. `Shared` clones alias, so
    /// no honest checkpoint exists to hand back.
    pub fn snap(&mut self) -> u32 {
        if !self.snaps_on {
            return u32::MAX;
        }
        if let Some(s) = self.snaps.iter().find(|s| s.frame == self.steps) {
            return s.id;
        }
        let id = self.next_snap;
        self.next_snap += 1;
        self.snaps.push(Snap {
            id,
            frame: self.steps,
            seed: self.rng,
            arena: layout::arena_len(),
            w: self.w.clone(),
        });
        self.snaps.sort_by_key(|s| s.frame);
        self.thin();
        id
    }

    /// Keep the ring under `snap_cap`, dropping an entry costs the gap
    /// its neighbors open, so the densest pair merges; frame 0 and the
    /// newest stay (same thinning as the web host's ring).
    fn thin(&mut self) {
        while self.snaps.len() > self.snap_cap && self.snaps.len() > 1 {
            let mut best = 1;
            let mut span = u64::MAX;
            for i in 1..self.snaps.len().saturating_sub(1) {
                let s = self.snaps[i + 1].frame - self.snaps[i - 1].frame;
                if s < span {
                    span = s;
                    best = i;
                }
            }
            self.snaps.remove(best.min(self.snaps.len() - 1));
        }
    }

    /// Write a snap's state back, shared by `restore` (a host rewind)
    /// and `seek` (a tape-position land), which differ on tape/ring
    /// bookkeeping but not on what the session forgets.
    fn apply(&mut self, s: &Snap<W>) {
        self.w = s.w.clone();
        self.steps = s.frame;
        self.rng = s.seed;
        layout::arena_truncate(s.arena);
        // Stale drains from the abandoned timeline, the next frame's
        // take starts clean.
        let _ = take_prims();
        let _ = take_out();
        self.restores += 1;
    }

    /// Rewind to a `snap` checkpoint, the session resumes taking *new*
    /// inputs from that frame: the recorded tail past it and the snaps
    /// that watched it are dropped. Returns the fed count it landed on.
    pub fn restore(&mut self, snap: u32) -> Result<u64, String> {
        let Some(i) = self.snaps.iter().position(|s| s.id == snap) else {
            return Err(format!("no snapshot {snap}"));
        };
        let frame = self.snaps[i].frame;
        let s = Snap {
            id: snap,
            frame,
            seed: self.snaps[i].seed,
            arena: self.snaps[i].arena,
            w: self.snaps[i].w.clone(),
        };
        self.apply(&s);
        self.tape.truncate(frame as usize);
        self.snaps.retain(|s| s.frame <= frame);
        Ok(frame)
    }

    /// Drop a checkpoint the ring has thinned out.
    pub fn snap_drop(&mut self, snap: u32) {
        self.snaps.retain(|s| s.id != snap);
    }

    /// Back to `__init`, a seek with no usable snap replays the tape's
    /// whole prefix, like a pre-ring host did.
    fn rewind(&mut self) {
        seed_random(self.seed0 as i64);
        layout::arena_truncate(self.arena0);
        self.w = (self.init)();
        self.rng = random_seed(); // post-`__init`, same as `build`
        self.steps = 0;
        let _ = take_prims();
        let _ = take_out();
        self.restores += 1;
    }

    /// Land the session on tape frame `target` (a fed-frame index:
    /// `seek(t)` leaves the session having seen `tape[0..=t]`), and
    /// return what that frame drew. The ring serves both directions,
    /// a snap at-or-before the target's fed count rewinds the world (or
    /// skips a forward stretch it already covers); with none, the seek
    /// rewinds to `__init` and replays the prefix. The refeed is the
    /// recorded tape verbatim, so snaps past the restore stay valid and
    /// re-snapshots dedupe on fed count.
    pub fn seek(&mut self, target: usize) -> Result<FrameOut, String> {
        if self.tape.is_empty() {
            return Ok(FrameOut::default());
        }
        let target = target.min(self.tape.len() - 1);
        // A snap's `frame` is a fed count, floor(target + 1) can never
        // overshoot the landing index.
        let floor = self
            .snaps
            .iter()
            .filter(|s| s.frame as usize <= target + 1)
            .last()
            .map(|s| Snap {
                id: s.id,
                frame: s.frame,
                seed: s.seed,
                arena: s.arena,
                w: s.w.clone(),
            });
        match floor {
            // A snap ahead of the playhead skips a stretch it covers.
            Some(s) if s.frame > self.steps => self.apply(&s),
            // The target's behind us, the newest snap it can still
            // reach beats replaying the whole prefix…
            Some(s) if self.steps as usize > target + 1 => self.apply(&s),
            // …and with no snap at all a backward seek restarts cold.
            None if self.steps as usize > target + 1 => self.rewind(),
            // Otherwise the session sits at-or-before the target,
            // feeding forward is cheaper than restoring a snap behind it.
            _ => {}
        }
        let mut out = FrameOut::default();
        while self.steps as usize <= target {
            let (inp, evs) = self.tape[self.steps as usize].clone();
            out = self.run_frame(&inp, &evs);
        }
        Ok(out)
    }

    /// `seek` on the wire contract, the landing frame's
    /// `{prims, out, lines, finished, steps}` JSON.
    pub fn seek_json(&mut self, target: usize) -> Result<String, String> {
        let out = self.seek(target)?;
        crate::game::frame_json(&out.prims, &out.outs, self.steps).map_err(|e| e.to_string())
    }

    /// Fresh `__init`, tape and ring reset with the session (a new
    /// program's snaps would describe a different timeline).
    pub fn reset(&mut self) {
        self.rewind();
        self.tape.clear();
        self.snaps.clear();
        self.restores = 0;
        self.snap();
    }
}

#[cfg(test)]
mod tests {
    //! Seek-vs-replay on a hand-written `__init`/`__step`/`__draw` page
    //! whose world draws from `random` mid-tick, the snapped seed is
    //! what makes the replayed tail bit-identical. The real generated
    //! pages get the same check in corpus-gen's smoke tests.
    use super::*;

    #[derive(Clone, Debug, Default)]
    struct W {
        n: i64,
        mouse: f64,
        rand: f64,
        tree: LNode,
    }

    /// The comparable signature, everything but `tree`'s handle:
    /// `LNode` ids index a thread-local arena shared by every session,
    /// so two runs mint different ids for equal trees. What must match
    /// is what `compute` draws, the prims carry it.
    fn sig(w: &W) -> (i64, f64, f64) {
        (w.n, w.mouse, w.rand)
    }

    fn init() -> W {
        // `RANDOM_SEED` is thread-local, shared by every session in the
        // test, so the page pins it like a real seeded page would;
        // without it two interleaved sessions draw interleaved values.
        seed_random(42);
        W {
            n: 0,
            mouse: 0.0,
            // `init` draws from the stream too, the frame-0 snap (and a
            // cold `rewind`, which reseeds first) must land past it.
            rand: random(1.0),
            tree: LNode::default(),
        }
    }
    fn step(w: &mut W, inp: &Input, _evs: &Arr<Ev>) {
        w.n += 1;
        w.mouse = inp.mouse_x;
        w.rand = random(1.0);
        // A layout tree per frame, the arena grows; a restore must
        // truncate it or the refeed mints divergent `LNode` ids.
        let leaf = layout::leaf(format!("n{}", w.n), w.rand, 1.0);
        w.tree = layout::column(0.0, Arr::unit(leaf));
    }
    fn draw(w: &mut W, _inp: &Input, _evs: &Arr<Ev>) {
        for r in layout::compute(w.tree, 0.0, 0.0, 10.0, 10.0) {
            rect(r.x, r.y, r.w, r.h, "#000000", "", 0.0);
        }
    }

    fn sess() -> Sess<W> {
        let mut s = Sess::new(init, step, draw);
        s.set_snap_policy(10, 8);
        s
    }
    fn inp(x: f64) -> Input {
        Input {
            mouse_x: x,
            ..Input::default()
        }
    }
    fn feed<T: Clone>(s: &mut Sess<T>, frames: &[f64]) -> Vec<FrameOut> {
        frames
            .iter()
            .map(|&x| s.frame(&inp(x), &Arr::new()))
            .collect()
    }

    #[test]
    fn seek_backward_replays_from_nearest_snap() {
        let tape: Vec<f64> = (0..95).map(|i| i as f64).collect();
        // Reference: one session fed the prefix straight through.
        let mut want = sess();
        let want_outs = feed(&mut want, &tape[..38]);

        let mut s = sess();
        feed(&mut s, &tape);
        let restores = s.restores();
        let out = s.seek(37).expect("seek");
        assert!(s.restores() > restores, "seek should hit the ring");
        assert_eq!(s.steps(), 38);
        assert_eq!(sig(s.world()), sig(want.world()), "rewound world diverges");
        assert_eq!(out.prims, want_outs[37].prims);
    }

    #[test]
    fn seek_forward_skips_via_snap_and_matches() {
        let tape: Vec<f64> = (0..50).map(|i| i as f64).collect();
        let mut want = sess();
        let want_outs = feed(&mut want, &tape[..44]);

        // Feed the whole tape, scrub back to 5, then jump to 43, the
        // frame-40 snap sits between playhead and target, so the seek
        // restores it and refeeds only the last stretch.
        let mut s = sess();
        feed(&mut s, &tape);
        s.seek(5).unwrap();
        let restores = s.restores();
        let out = s.seek(43).expect("seek");
        assert!(
            s.restores() > restores,
            "forward seek should skip via the snap"
        );
        assert_eq!(s.steps(), 44);
        assert_eq!(sig(s.world()), sig(want.world()));
        assert_eq!(out.prims, want_outs[43].prims);
    }

    #[test]
    fn live_input_after_seek_abandons_the_tail() {
        let tape: Vec<f64> = (0..30).map(|i| i as f64).collect();
        let mut s = sess();
        feed(&mut s, &tape);
        s.seek(10).unwrap();
        // Live takeover: feed a different input, the tape tail past 10
        // and its snaps are the abandoned timeline.
        s.frame(&inp(999.0), &Arr::new());
        assert_eq!(s.world().mouse, 999.0);
        let mut want = sess();
        // seek(10) lands at 11 fed frames (indices 0..=10), then the
        // live input is frame 11.
        feed(&mut want, &tape[..11]);
        want.frame(&inp(999.0), &Arr::new());
        assert_eq!(sig(s.world()), sig(want.world()));
        // The abandoned tape is gone: seeking "back" clamps to the new
        // timeline's end, the session is already there.
        assert!(s.seek(25).is_ok());
        assert_eq!(s.steps(), 12);
    }

    #[test]
    fn snap_restore_round_trip() {
        let tape: Vec<f64> = (0..25).map(|i| i as f64).collect();
        let mut s = sess();
        feed(&mut s, &tape[..12]);
        let id = s.snap();
        feed(&mut s, &tape[12..]);
        let frame = s.restore(id).expect("restore");
        assert_eq!(frame, 12);
        assert_eq!(s.world().n, 12);
        // Same inputs re-fed re-derive the same world, rng included.
        feed(&mut s, &tape[12..]);
        let mut want = sess();
        feed(&mut want, &tape);
        assert_eq!(sig(s.world()), sig(want.world()));
    }

    /// A `Shared`-card world: the `Rc` clone aliases, so a checkpoint
    /// would capture a *view* of live state, not a freeze. `new_shared`
    /// keeps the ring empty, `seek` pays the full tape replay and lands
    /// the same world a straight run does.
    #[test]
    fn shared_world_seek_replays_the_tape() {
        fn init_s() -> Shared<W> {
            seed_random(42);
            Shared::new(init())
        }
        fn step_s(w: &mut Shared<W>, inp: &Input, evs: &Arr<Ev>) {
            let mut b = w.borrow_mut();
            step(&mut b, inp, evs);
        }
        fn draw_s(w: &mut Shared<W>, inp: &Input, evs: &Arr<Ev>) {
            let mut b = w.borrow_mut();
            draw(&mut b, inp, evs);
        }

        let tape: Vec<f64> = (0..25).map(|i| i as f64).collect();
        let mut want = sess();
        let want_outs = feed(&mut want, &tape[..17]);

        let mut s = Sess::new_shared(init_s, step_s, draw_s);
        assert_eq!(s.snap(), u32::MAX, "shared ring must stay empty");
        assert!(s.restore(0).is_err());
        feed(&mut s, &tape);
        let out = s.seek(16).expect("seek");
        assert_eq!(s.steps(), 17);
        assert_eq!(sig(&s.world().borrow()), sig(&want.world()));
        assert_eq!(out.prims, want_outs[16].prims);
    }
}
