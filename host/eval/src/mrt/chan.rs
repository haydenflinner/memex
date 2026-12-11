//! `chan`. The generated-code twin of `eval::chan` (the VM natives).
//!
//! A channel is an embedded Loro document living in this process's
//! thread-local registry. Same shape as the VM's per-Vm `ChanIo`, but the
//! registry is process-wide so plain `fn`s emitted by rustgen can reach it.
//! Nothing leaves the process on its own: a host (or a multi-session test)
//! calls [`take_frames`] / [`feed_frames`] between frames, exactly like the
//! VM's `take_chan_frames` / `feed_chan_frames`.
//!
//! Values crossing a channel are plain data only. [`CVal`] mirrors the
//! `val_to_loro` domain (null/bool/int/float/str/list/map). Structs marshal
//! through [`ChanData`]: rustgen emits an impl per struct that flows into
//! `view`/`share`, and `Shared<T>` (the view handle, the VM's `Shared`
//! marker adt) projects the struct's named fields into a mergeable map.

use super::{Arr, MDict};
use loro::event::Diff;
use loro::{
    ContainerID, ContainerTrait, ExportMode, Frontiers, Index, LoroDoc, LoroMap, LoroValue, PeerID,
    VersionVector,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

// -- wire values ------------------------------------------------------------

/// Data that can cross a channel. The wire twin of mimas's `v?`-style
/// reads: `get` returns `CVal` and `Null` stands in for an absent key, so
/// the Option-ish checks (`is_none`/`is_some`/`unwrap`) read the same as
/// their `Option` counterparts in generated code.
#[derive(Clone, Debug, PartialEq)]
pub enum CVal {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    List(Vec<CVal>),
    Map(Vec<(String, CVal)>),
}

impl CVal {
    /// Absent-key check, `x == null` on a `get` result.
    pub fn is_none(&self) -> bool {
        matches!(self, CVal::Null)
    }
    pub fn is_some(&self) -> bool {
        !self.is_none()
    }
    /// `x!` on a `get` result, asserts the key was present.
    pub fn unwrap(self) -> Self {
        assert!(!matches!(self, CVal::Null), "chan: unwrap on null");
        self
    }

    fn to_loro(&self) -> LoroValue {
        match self {
            CVal::Null => LoroValue::Null,
            CVal::Bool(b) => LoroValue::Bool(*b),
            CVal::Int(i) => LoroValue::I64(*i),
            CVal::Float(f) => LoroValue::Double(*f),
            CVal::Str(s) => LoroValue::String(s.as_str().into()),
            CVal::List(xs) => {
                LoroValue::List(xs.iter().map(|v| v.to_loro()).collect::<Vec<_>>().into())
            }
            CVal::Map(m) => LoroValue::Map(
                m.iter()
                    .map(|(k, v)| (k.clone(), v.to_loro()))
                    .collect::<Vec<(String, LoroValue)>>()
                    .into(),
            ),
        }
    }

    fn from_loro(v: LoroValue) -> CVal {
        match v {
            LoroValue::Null => CVal::Null,
            LoroValue::Bool(b) => CVal::Bool(b),
            LoroValue::I64(i) => CVal::Int(i),
            LoroValue::Double(f) => CVal::Float(f),
            LoroValue::String(s) => CVal::Str(s.to_string()),
            LoroValue::List(xs) => CVal::List(xs.iter().cloned().map(CVal::from_loro).collect()),
            LoroValue::Map(m) => CVal::Map(
                m.iter()
                    .map(|(k, v)| (k.to_string(), CVal::from_loro(v.clone())))
                    .collect(),
            ),
            _ => CVal::Null,
        }
    }
}

// `m.get(k) == w.me`. Chan values compare against plain scalars (and
// int==float is allowed, same as mimas `==` across numerics).
impl PartialEq<i64> for CVal {
    fn eq(&self, o: &i64) -> bool {
        matches!(self, CVal::Int(i) if i == o) || matches!(self, CVal::Float(f) if *f == *o as f64)
    }
}
impl PartialEq<CVal> for i64 {
    fn eq(&self, o: &CVal) -> bool {
        o == self
    }
}
impl PartialEq<f64> for CVal {
    fn eq(&self, o: &f64) -> bool {
        matches!(self, CVal::Float(f) if f == o) || matches!(self, CVal::Int(i) if *i as f64 == *o)
    }
}
impl PartialEq<CVal> for f64 {
    fn eq(&self, o: &CVal) -> bool {
        o == self
    }
}
impl PartialEq<bool> for CVal {
    fn eq(&self, o: &bool) -> bool {
        matches!(self, CVal::Bool(b) if b == o)
    }
}
impl PartialEq<CVal> for bool {
    fn eq(&self, o: &CVal) -> bool {
        o == self
    }
}
impl PartialEq<str> for CVal {
    fn eq(&self, o: &str) -> bool {
        matches!(self, CVal::Str(s) if s == o)
    }
}
impl PartialEq<&str> for CVal {
    fn eq(&self, o: &&str) -> bool {
        self == *o
    }
}
impl PartialEq<CVal> for &str {
    fn eq(&self, o: &CVal) -> bool {
        o == self
    }
}
impl PartialEq<String> for CVal {
    fn eq(&self, o: &String) -> bool {
        self == o.as_str()
    }
}
impl PartialEq<CVal> for String {
    fn eq(&self, o: &CVal) -> bool {
        o == self
    }
}

/// `T` ↔ [`CVal`]. The trait bound on everything `set`/`view`/`share`
/// moves across a channel. rustgen emits an impl for each user struct a
/// program shares; scalars and collections implement it here.
pub trait ChanData: Sized + Clone {
    fn to_chan(&self) -> CVal;
    fn from_chan(v: &CVal) -> Option<Self>;
    /// Named-field projection for `view`/`share`, the field *names* are
    /// the wire identity. Empty for non-structs (whole-value marshal).
    fn chan_fields(&self) -> Vec<(String, CVal)> {
        Vec::new()
    }
    /// Rebuild `self`'s shape with each named field replaced by `wire`'s
    /// merged value when present. `self` is the template, its fields are
    /// the defaults for keys the map doesn't carry.
    fn chan_project(&self, _wire: &dyn Fn(&str) -> Option<CVal>) -> Self {
        self.clone()
    }
}

/// `field` init inside a generated `ChanData::from_chan`. The wire map's
/// value for `name`, decoded.
pub fn field_get<T: ChanData>(m: &[(String, CVal)], name: &str) -> Option<T> {
    m.iter()
        .find(|(k, _)| k == name)
        .and_then(|(_, v)| T::from_chan(v))
}

/// One field of `chan_project`. The wire value decoded, else the
/// template's.
pub fn field_or<T: ChanData>(dflt: &T, name: &str, wire: &dyn Fn(&str) -> Option<CVal>) -> T {
    wire(name)
        .and_then(|v| T::from_chan(&v))
        .unwrap_or_else(|| dflt.clone())
}

macro_rules! chan_scalar {
    ($t:ty, $mk:expr, $un:expr) => {
        impl ChanData for $t {
            fn to_chan(&self) -> CVal {
                ($mk)(*self)
            }
            fn from_chan(v: &CVal) -> Option<Self> {
                ($un)(v)
            }
        }
    };
}
chan_scalar!(bool, CVal::Bool, |v: &CVal| match v {
    CVal::Bool(b) => Some(*b),
    _ => None,
});
chan_scalar!(i64, CVal::Int, |v: &CVal| match v {
    CVal::Int(i) => Some(*i),
    CVal::Float(f) => Some(*f as i64),
    _ => None,
});
chan_scalar!(f64, CVal::Float, |v: &CVal| match v {
    CVal::Float(f) => Some(*f),
    CVal::Int(i) => Some(*i as f64),
    _ => None,
});
chan_scalar!(i32, |v: i32| CVal::Int(v as i64), |v: &CVal| match v {
    CVal::Int(i) => Some(*i as i32),
    _ => None,
});

impl ChanData for String {
    fn to_chan(&self) -> CVal {
        CVal::Str(self.clone())
    }
    fn from_chan(v: &CVal) -> Option<Self> {
        match v {
            CVal::Str(s) => Some(s.clone()),
            _ => None,
        }
    }
}
impl ChanData for CVal {
    fn to_chan(&self) -> CVal {
        self.clone()
    }
    fn from_chan(v: &CVal) -> Option<Self> {
        Some(v.clone())
    }
}
impl ChanData for super::Value {
    fn to_chan(&self) -> CVal {
        match self {
            super::Value::Null => CVal::Null,
            super::Value::Bool(b) => CVal::Bool(*b),
            super::Value::Number(f) => CVal::Float(*f),
            super::Value::String(s) => CVal::Str(s.clone()),
            super::Value::Array(xs) => CVal::List(xs.iter().map(|v| v.to_chan()).collect()),
            super::Value::Object(d) => {
                CVal::Map(d.iter().map(|(k, v)| (k.clone(), v.to_chan())).collect())
            }
        }
    }
    fn from_chan(v: &CVal) -> Option<Self> {
        Some(match v {
            CVal::Null => super::Value::Null,
            CVal::Bool(b) => super::Value::Bool(*b),
            CVal::Int(i) => super::Value::Number(*i as f64),
            CVal::Float(f) => super::Value::Number(*f),
            CVal::Str(s) => super::Value::String(s.clone()),
            CVal::List(xs) => super::Value::Array(
                xs.iter()
                    .map(|v| Self::from_chan(v).unwrap_or(super::Value::Null))
                    .collect(),
            ),
            CVal::Map(m) => {
                let mut d = MDict::new();
                for (k, v) in m {
                    d.insert(k.clone(), Self::from_chan(v).unwrap_or(super::Value::Null));
                }
                super::Value::Object(d)
            }
        })
    }
}
impl<T: ChanData> ChanData for Arr<T> {
    fn to_chan(&self) -> CVal {
        CVal::List(self.iter().map(|v| v.to_chan()).collect())
    }
    fn from_chan(v: &CVal) -> Option<Self> {
        let CVal::List(xs) = v else { return None };
        xs.iter()
            .map(T::from_chan)
            .collect::<Option<Vec<_>>>()
            .map(Into::into)
    }
}
impl<T: ChanData> ChanData for Vec<T> {
    fn to_chan(&self) -> CVal {
        CVal::List(self.iter().map(|v| v.to_chan()).collect())
    }
    fn from_chan(v: &CVal) -> Option<Self> {
        let CVal::List(xs) = v else { return None };
        xs.iter().map(T::from_chan).collect()
    }
}
impl<T: ChanData> ChanData for MDict<T> {
    fn to_chan(&self) -> CVal {
        CVal::Map(self.iter().map(|(k, v)| (k.clone(), v.to_chan())).collect())
    }
    fn from_chan(v: &CVal) -> Option<Self> {
        let CVal::Map(m) = v else { return None };
        let mut d = MDict::new();
        for (k, v) in m {
            d.insert(k.clone(), T::from_chan(v)?);
        }
        Some(d)
    }
}
impl<T: ChanData> ChanData for Option<T> {
    fn to_chan(&self) -> CVal {
        self.as_ref().map(T::to_chan).unwrap_or(CVal::Null)
    }
    fn from_chan(v: &CVal) -> Option<Self> {
        Some(if matches!(v, CVal::Null) {
            None
        } else {
            Some(T::from_chan(v)?)
        })
    }
}
/// A shared cell marshals its contents. The handle itself is per-process.
impl<T: ChanData> ChanData for super::Shared<T> {
    fn to_chan(&self) -> CVal {
        self.borrow().to_chan()
    }
    fn from_chan(v: &CVal) -> Option<Self> {
        T::from_chan(v).map(super::Shared::new)
    }
}
impl<T: ChanData> ChanData for &T {
    fn to_chan(&self) -> CVal {
        (*self).to_chan()
    }
    fn from_chan(_v: &CVal) -> Option<Self> {
        None
    }
}

// -- embedded docs ----------------------------------------------------------

/// One channel's document + the frame-pump watermarks (same fields as the
/// VM's `Channel`: `exported` for `take_frames`, `drained` for `drain`).
struct Channel {
    doc: LoroDoc,
    exported: VersionVector,
    drained: Frontiers,
    root: ContainerID,
}

thread_local! {
    static CHANNELS: RefCell<HashMap<String, Channel>> = RefCell::new(HashMap::new());
    /// 0 (default) = random peer ids; a sim harness sets this before the
    /// first `open` for deterministic oplogs, mirrors `set_chan_seed`.
    static SEED: Cell<u64> = const { Cell::new(0) };
}

/// Lazily create `name`'s doc. Every handle method ensures its channel,
/// so a `feed_frames` or a forged handle opens the doc too.
fn ensure(name: &str) {
    CHANNELS.with(|m| {
        if m.borrow().contains_key(name) {
            return;
        }
        let doc = LoroDoc::new();
        let seed = SEED.with(|s| s.get());
        if seed != 0 {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            seed.hash(&mut h);
            name.hash(&mut h);
            let _ = doc.set_peer_id(h.finish() as PeerID);
        }
        let root = doc.get_map("root").id();
        // Detached from birth, `feed_frames` stays OpLog-only (no
        // closing state-diff per blob); ops that consult materialized
        // state attach once via `with_chan` instead. Mirrors the VM's
        // `Channel`, see `chan::channel`.
        doc.detach();
        m.borrow_mut().insert(
            name.to_string(),
            Channel {
                doc,
                exported: VersionVector::new(),
                drained: Frontiers::default(),
                root,
            },
        );
    });
}

fn with_chan<R>(name: &str, f: impl FnOnce(&Channel) -> R) -> R {
    ensure(name);
    CHANNELS.with(|m| {
        let ch = m.borrow();
        let ch = ch.get(name).expect("channel ensured");
        // Materialize pending imports, detached docs keep deliveries in
        // the OpLog; a state op pays one checkout per call instead of
        // `import_batch` paying one per blob. `drain`/`feed_frames` use
        // `with_chan_mut` and stay on the oplog.
        if ch.doc.is_detached() {
            ch.doc.checkout_to_latest();
        }
        f(ch)
    })
}

fn with_chan_mut<R>(name: &str, f: impl FnOnce(&mut Channel) -> R) -> R {
    ensure(name);
    CHANNELS.with(|m| f(m.borrow_mut().get_mut(name).expect("channel ensured")))
}

/// A handle's existing container. `None` when nothing has written `key`,
/// so reads on untouched handles are free.
fn existing<T>(
    ch: &Channel,
    key: &str,
    pick: impl FnOnce(loro::Container) -> Option<T>,
) -> Option<T> {
    let voc = ch.doc.get_map("root").get(key)?;
    pick(voc.into_container().ok()?)
}

// -- handles ----------------------------------------------------------------

/// `chan::open(name)`. The channel's handle. `let` copies are the same
/// channel: the state lives in the registry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chan {
    pub name: String,
}

impl Chan {
    /// `c.map("seats")`, a shared key/value record under `key`.
    pub fn map(&self, key: impl Into<String>) -> ChanMap {
        ChanMap {
            chan: self.name.clone(),
            key: key.into(),
        }
    }
    /// `c.text("chat")`, a shared text document under `key`.
    pub fn text(&self, key: impl Into<String>) -> ChanText {
        ChanText {
            chan: self.name.clone(),
            key: key.into(),
        }
    }
    /// `c.list("moves")`, a shared ordered collection under `key`.
    pub fn list(&self, key: impl Into<String>) -> ChanList {
        ChanList {
            chan: self.name.clone(),
            key: key.into(),
        }
    }
    /// `c.set(key, v)`, last-writer-wins root write.
    pub fn set(&self, key: impl AsRef<str>, v: impl ChanData) {
        let lv = v.to_chan().to_loro();
        with_chan(&self.name, |ch| {
            ch.doc
                .get_map("root")
                .insert(key.as_ref(), lv)
                .unwrap_or_else(|e| panic!("chan set failed: {e}"));
        });
    }
    /// `c.get(key)`, the merged value at `key` (`CVal::Null` when unset).
    pub fn get(&self, key: impl AsRef<str>) -> CVal {
        with_chan(&self.name, |ch| {
            ch.doc
                .get_map("root")
                .get(key.as_ref())
                .map(|voc| CVal::from_loro(voc.get_deep_value()))
                .unwrap_or(CVal::Null)
        })
    }
    /// `c.keys()`, top-level keys currently in the doc.
    pub fn keys(&self) -> Arr<String> {
        with_chan(&self.name, |ch| {
            let mut out = Vec::new();
            ch.doc
                .get_map("root")
                .for_each(|k, _| out.push(k.to_string()));
            out.into()
        })
    }
    /// `c.id()`, this peer's stable identity on the channel.
    pub fn id(&self) -> i64 {
        with_chan(&self.name, |ch| ch.doc.peer_id() as i64)
    }
    /// `c.drain()`, top-level keys under which anything changed since the
    /// last `drain` (own writes included): the pull-model "did anything
    /// move" check a game loop calls each frame.
    pub fn drain(&self) -> Arr<String> {
        with_chan_mut(&self.name, |ch| {
            let now = ch.doc.oplog_frontiers();
            if now == ch.drained {
                return Arr::new();
            }
            let batch = ch
                .doc
                .diff(&ch.drained, &now)
                .unwrap_or_else(|e| panic!("chan drain failed: {e}"));
            ch.drained = now;
            let mut out = Vec::new();
            for (cid, diff) in batch.iter() {
                if *cid == ch.root {
                    if let Diff::Map(delta) = diff {
                        out.extend(delta.updated.keys().map(|k| k.to_string()));
                    }
                } else if let Some(key) = root_key(&ch.doc, cid) {
                    out.push(key);
                }
            }
            out.sort();
            out.dedup();
            out.into()
        })
    }
    /// `c.view("ball", default)`, the typed projection's read half: `get`
    /// merges whatever's on the wire over `template`'s fields.
    pub fn shared<T: ChanData>(&self, key: impl Into<String>, template: &T) -> Shared<T> {
        ensure(&self.name);
        Shared {
            chan: self.name.clone(),
            key: key.into(),
            template: template.clone(),
        }
    }
    /// `c.view(key, template)`, read-side projection (see [`Chan::shared`]).
    pub fn view<T: ChanData>(&self, key: impl Into<String>, template: &T) -> Shared<T> {
        self.shared(key, template)
    }
    /// `c.share(key, v)`, the projection plus a first write, so peers see
    /// `v`'s fields immediately.
    pub fn share<T: ChanData>(&self, key: impl Into<String>, v: &T) -> Shared<T> {
        let s = self.shared(key, v);
        s.set(v);
        s
    }
}

/// `c.map(key)`'s handle. A shared key/value record under `key`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChanMap {
    pub chan: String,
    pub key: String,
}

impl ChanMap {
    fn handle(&self) -> Option<LoroMap> {
        with_chan(&self.chan, |ch| {
            existing(ch, &self.key, |c| c.into_map().ok())
        })
    }
    /// `m.get(k)`, merged value at `k` (`CVal::Null` when absent).
    pub fn get(&self, k: impl AsRef<str>) -> CVal {
        self.handle()
            .and_then(|h| h.get(k.as_ref()))
            .map(|voc| CVal::from_loro(voc.get_deep_value()))
            .unwrap_or(CVal::Null)
    }
    /// `m.set(k, v)`, shared-map write.
    pub fn set(&self, k: impl AsRef<str>, v: impl ChanData) {
        let lv = v.to_chan().to_loro();
        let k = k.as_ref().to_string();
        with_chan(&self.chan, |ch| {
            ch.doc
                .get_map("root")
                .ensure_mergeable_map(&self.key)
                .and_then(|h| h.insert(&k, lv))
                .unwrap_or_else(|e| panic!("chan map set failed: {e}"));
        });
    }
    /// `m.del(k)`, remove `k` if present.
    pub fn del(&self, k: impl AsRef<str>) {
        let k = k.as_ref().to_string();
        with_chan(&self.chan, |ch| {
            ch.doc
                .get_map("root")
                .ensure_mergeable_map(&self.key)
                .and_then(|h| h.delete(&k))
                .unwrap_or_else(|e| panic!("chan map del failed: {e}"));
        });
    }
    /// `m.keys()`, the shared map's keys.
    pub fn keys(&self) -> Arr<String> {
        let mut out = Vec::new();
        if let Some(h) = self.handle() {
            h.for_each(|k, _| out.push(k.to_string()));
        }
        out.into()
    }
}

/// `c.text(key)`'s handle. A shared text document under `key`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChanText {
    pub chan: String,
    pub key: String,
}

impl ChanText {
    /// `t.get()`, the whole text (empty when untouched).
    pub fn get(&self) -> String {
        with_chan(&self.chan, |ch| {
            existing(ch, &self.key, |c| c.into_text().ok())
                .map(|h| h.to_string())
                .unwrap_or_default()
        })
    }
    /// `t.len()`, length in unicode units.
    pub fn len(&self) -> i64 {
        with_chan(&self.chan, |ch| {
            existing(ch, &self.key, |c| c.into_text().ok())
                .map(|h| h.len_unicode() as i64)
                .unwrap_or(0)
        })
    }
    /// `t.insert(pos, s)`, shared text edit.
    pub fn insert(&self, pos: i64, s: impl AsRef<str>) {
        let s = s.as_ref().to_string();
        with_chan(&self.chan, |ch| {
            ch.doc
                .get_map("root")
                .ensure_mergeable_text(&self.key)
                .and_then(|h| h.insert(pos.max(0) as usize, &s))
                .unwrap_or_else(|e| panic!("chan text insert failed: {e}"));
        });
    }
    /// `t.delete(pos, n)`, remove `n` units starting at `pos`.
    pub fn delete(&self, pos: i64, n: i64) {
        with_chan(&self.chan, |ch| {
            ch.doc
                .get_map("root")
                .ensure_mergeable_text(&self.key)
                .and_then(|h| h.delete(pos.max(0) as usize, n.max(0) as usize))
                .unwrap_or_else(|e| panic!("chan text delete failed: {e}"));
        });
    }
}

/// `c.list(key)`'s handle. A shared ordered collection under `key`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChanList {
    pub chan: String,
    pub key: String,
}

impl ChanList {
    /// `l.len()`, shared-list length.
    pub fn len(&self) -> i64 {
        with_chan(&self.chan, |ch| {
            existing(ch, &self.key, |c| c.into_list().ok())
                .map(|h| h.len() as i64)
                .unwrap_or(0)
        })
    }
    /// `l.get(i)`, element at `i` (`CVal::Null` out of bounds/untouched).
    pub fn get(&self, i: i64) -> CVal {
        with_chan(&self.chan, |ch| {
            existing(ch, &self.key, |c| c.into_list().ok())
                .and_then(|h| h.get(i.max(0) as usize))
                .map(|voc| CVal::from_loro(voc.get_deep_value()))
                .unwrap_or(CVal::Null)
        })
    }
    /// `l.values()`, the whole list as data.
    pub fn values(&self) -> Arr<CVal> {
        with_chan(&self.chan, |ch| {
            existing(ch, &self.key, |c| c.into_list().ok())
                .map(|h| match h.get_deep_value() {
                    LoroValue::List(xs) => xs.iter().cloned().map(CVal::from_loro).collect(),
                    _ => Vec::new(),
                })
                .unwrap_or_default()
                .into()
        })
    }
    /// `l.push(v)`, append.
    pub fn push(&self, v: impl ChanData) {
        let lv = v.to_chan().to_loro();
        with_chan(&self.chan, |ch| {
            ch.doc
                .get_map("root")
                .ensure_mergeable_list(&self.key)
                .and_then(|h| h.push(lv))
                .unwrap_or_else(|e| panic!("chan list push failed: {e}"));
        });
    }
    /// `l.insert(i, v)`, insert at position `i`.
    pub fn insert(&self, i: i64, v: impl ChanData) {
        let lv = v.to_chan().to_loro();
        with_chan(&self.chan, |ch| {
            ch.doc
                .get_map("root")
                .ensure_mergeable_list(&self.key)
                .and_then(|h| h.insert(i.max(0) as usize, lv))
                .unwrap_or_else(|e| panic!("chan list insert failed: {e}"));
        });
    }
    /// `l.delete(i, n)`, remove `n` elements starting at `i`.
    pub fn delete(&self, i: i64, n: i64) {
        with_chan(&self.chan, |ch| {
            ch.doc
                .get_map("root")
                .ensure_mergeable_list(&self.key)
                .and_then(|h| h.delete(i.max(0) as usize, n.max(0) as usize))
                .unwrap_or_else(|e| panic!("chan list delete failed: {e}"));
        });
    }
    /// `l.pop()`, remove and return the tail (`CVal::Null` when empty).
    pub fn pop(&self) -> CVal {
        with_chan(&self.chan, |ch| {
            existing(ch, &self.key, |c| c.into_list().ok())
                .and_then(|h| h.pop().ok().flatten())
                .map(CVal::from_loro)
                .unwrap_or(CVal::Null)
        })
    }
}

/// `c.view(key, template)` / `c.share(key, v)`'s handle. A struct
/// projected into a mergeable map. `get()` merges the wire map over the
/// template's fields; `set(v)` writes `v`'s changed fields.
#[derive(Clone, Debug, PartialEq)]
pub struct Shared<T> {
    pub chan: String,
    pub key: String,
    pub template: T,
}

impl<T: ChanData> Shared<T> {
    fn map(&self) -> Option<LoroMap> {
        with_chan(&self.chan, |ch| {
            existing(ch, &self.key, |c| c.into_map().ok())
        })
    }
    /// `sh.get()`, the struct rebuilt from the merged map; missing fields
    /// read the template's defaults.
    pub fn get(&self) -> T {
        let map = self.map();
        self.template.chan_project(&|name| {
            map.as_ref()
                .and_then(|h| h.get(name))
                .map(|voc| CVal::from_loro(voc.get_deep_value()))
        })
    }
    /// `sh.set(v)`, write `v`'s fields back; unchanged fields emit no
    /// ops, so this is cheap to call every tick.
    pub fn set(&self, v: &T) {
        let fields = v.chan_fields();
        with_chan(&self.chan, |ch| {
            let map = match ch.doc.get_map("root").ensure_mergeable_map(&self.key) {
                Ok(h) => h,
                Err(e) => panic!("share: `{}` isn't a map slot: {e}", self.key),
            };
            for (name, cv) in fields {
                let lv = cv.to_loro();
                let same = map
                    .get(&name)
                    .map(|voc| voc.get_deep_value() == lv)
                    .unwrap_or(false);
                if !same {
                    map.insert(&name, lv)
                        .unwrap_or_else(|e| panic!("share: set `{name}` failed: {e}"));
                }
            }
        });
    }
    /// `sh.field("x")`, one field's merged value, untyped (template
    /// default, then `CVal::Null`).
    pub fn field(&self, name: impl AsRef<str>) -> CVal {
        let name = name.as_ref();
        if let Some(voc) = self.map().and_then(|h| h.get(name)) {
            return CVal::from_loro(voc.get_deep_value());
        }
        self.template
            .chan_fields()
            .into_iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v)
            .unwrap_or(CVal::Null)
    }
    /// `sh.field_set("x", v)`, write one field without touching the rest.
    pub fn field_set(&self, name: impl AsRef<str>, v: impl ChanData) {
        let lv = v.to_chan().to_loro();
        let name = name.as_ref().to_string();
        with_chan(&self.chan, |ch| {
            ch.doc
                .get_map("root")
                .ensure_mergeable_map(&self.key)
                .and_then(|h| h.insert(&name, lv))
                .unwrap_or_else(|e| panic!("share: field_set `{name}` failed: {e}"));
        });
    }
}

/// `chan::open(name)`. The channel's handle; the doc materializes on
/// first use.
pub fn open(name: impl Into<String>) -> Chan {
    let c = Chan { name: name.into() };
    ensure(&c.name);
    c
}

// -- host pump --------------------------------------------------------------

/// The top-level key a non-root container lives under. The first step
/// past the document root.
fn root_key(doc: &LoroDoc, cid: &ContainerID) -> Option<String> {
    let path = doc.get_path_to_container(cid)?;
    let path = match path.first() {
        Some((_, Index::Key(k))) if &**k == "root" => &path[1..],
        _ => &path[..],
    };
    match path.first()?.1 {
        Index::Key(ref k) => Some(k.to_string()),
        _ => None,
    }
}

/// Names of every open channel. The pump lists these pre-frame so a
/// channel opened *during* a frame only starts receiving next frame.
pub fn chan_names() -> Vec<String> {
    CHANNELS.with(|m| m.borrow().keys().cloned().collect())
}

/// `(name, frame)` pairs emitted since the last take. Each frame merges
/// into any other copy of the doc. Same contract as the VM's
/// `take_chan_frames`.
pub fn take_frames() -> Vec<(String, Vec<u8>)> {
    CHANNELS.with(|m| {
        let mut m = m.borrow_mut();
        let mut out = Vec::new();
        for (name, ch) in m.iter_mut() {
            ch.doc.commit();
            let vv = ch.doc.oplog_vv();
            if vv == ch.exported {
                continue;
            }
            match ch.doc.export(ExportMode::updates(&ch.exported)) {
                Ok(bytes) => {
                    ch.exported = vv;
                    out.push((name.clone(), bytes));
                }
                Err(e) => panic!("chan {name}: export failed: {e}"),
            }
        }
        out
    })
}

/// Feed wire frames into `name`'s doc, `import_batch` merges, so
/// duplicates and reorder are fine. Imported spans fold into the export
/// watermark so the next `take_frames` doesn't echo remote ops back.
pub fn feed_frames(name: &str, frames: &[Vec<u8>]) {
    ensure(name);
    with_chan_mut(name, |ch| {
        // Detach first so `import_batch` keeps the batch OpLog-only,
        // see `ensure`.
        if !ch.doc.is_detached() {
            ch.doc.detach();
        }
        let pre = ch.doc.oplog_vv();
        if let Err(e) = ch.doc.import_batch(frames) {
            panic!("chan {name}: import failed: {e}");
        }
        for (peer, counter) in pre.diff(&ch.doc.oplog_vv()).forward {
            ch.exported
                .extend_to_include(loro::IdSpan { peer, counter });
        }
    });
}

/// Deterministic peer ids for a sim harness. Call before the first
/// `open`. 0 keeps random peers.
pub fn set_seed(seed: u64) {
    SEED.with(|s| s.set(seed));
}

/// `name`'s merged state (root-map deep value) for sim-harness
/// convergence checks.
pub fn chan_state(name: &str) -> Option<LoroValue> {
    ensure(name);
    with_chan(name, |ch| Some(ch.doc.get_map("root").get_deep_value()))
}
