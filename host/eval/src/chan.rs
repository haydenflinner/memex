//! `chan`. Embedded-CRDT channels: a program's only door to the world
//! outside its own VM.
//!
//! Each channel is a private `LoroDoc` living in the per-Vm [`ChanIo`]
//! fixture. The *inner* document. It is never part of the host page's
//! CRDT; the host moves it around as opaque bytes. Writes (`set`) mutate
//! the inner doc; [`take_chan_frames`] exports `Updates { from: last }`
//! and the host appends each frame to the page's `chan:<name>` binary
//! list (one outer op, see `Page::chan_push`). Incoming list elements
//! come back through [`feed_chan_frames`] → `import_batch`, where the
//! inner CRDT does the actual merge. The outer doc carries bytes it can't
//! interpret, so a program can never corrupt the host's structure. The
//! JSON-string-inside-JSON containment, per the design note.
//!
//! Everything is pull-based: `drain` diffs the inner doc since its last
//! call, and the host decides when frames move. A simulation harness can
//! therefore schedule delivery exactly, if `chan` stays the only
//! external surface, deterministic replay is just an ordering problem.
//!
//! ## Values vs. containers, and the delta surface
//!
//! `set(key, v)` embeds `v` atomically. A later `set` is a whole-value
//! replace, and `changes()` can only report `was` → `now`. Real
//! containers go the other way: `c.text("chat")`, `c.list("moves")`,
//! `c.map("me")` hand out lazy handles whose first write materializes a
//! *mergeable* container (`ensure_mergeable_*`, two peers lazily
//! creating the same key land on one shared container, not a collision).
//! Their edits are real CRDT ops, so `changes()` reports ranged deltas:
//! inserts/deletes at positions, map updates by key path.
//!
//! `changes()` design notes, distilled from the last ~40 years of
//! wire-format practice:
//!
//! *   **Range-runs, not elements**. One `ChanEv` per delta run. 500
//!     pushes is one `list_insert` whose `values()` is 500 long, not 500
//!     events; internal span-boundary splits are coalesced back into the
//!     user's logical run before the events are built.
//! *   **Tags, not names**. The event's `[0]` field is a stable int tag
//!     (`kind()` is only a friendly read of it). New event kinds extend
//!     the numbering; old readers see `"tag:<n>"` rather than failing.
//! *   **Tolerate the unknown**. Diffs for container kinds we don't
//!     model are skipped, not fatal: a peer on a newer schema can't break
//!     an older build's event loop.
//! *   **Diffs, not snapshots**, `was` comes from the *backward* diff
//!     (`diff(now → drained)`), so old values arrive without a checkout
//!     or a retained copy of prior state.

use std::any::TypeId;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use std::marker::PhantomData;

use api::{ApiAdtKind, ApiVariantFields, Registry};
use loro::event::{Diff, ListDiffItem};
use loro::{
    ContainerID, ContainerTrait, ExportMode, Frontiers, Index, LoroDoc, LoroValue, PeerID,
    TextDelta, VersionVector,
};
use lina::vm::adt::{ApiAdtDescriptor, ApiVariantShape, InstanceOf, LinaAdt};
use lina::vm::anon;
use lina::vm::conversion::{LinaType, TypeError};
use lina::vm::{api::Api, Ctx, DictMap, Fields, RtErr, RtResult, Val};
use lina::{native, LinaEnum, LinaStruct};
use shared::Ty;

/// `chan::open("name")`'s handle — the channel's name and nothing else;
/// the document itself lives in the session's `ChanIo` fixture, so a
/// `let` copy of the handle is the same channel.
#[derive(Debug, Clone, PartialEq, Eq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct Chan {
    pub name: String,
}

/// `c.text("chat")`'s handle. A shared text document under `key`.
/// Creating the handle is free; the mergeable container materializes on
/// the first mutating call, and `ensure_mergeable_*` ids mean every peer
/// that touches `key` lands on the *same* container.
#[derive(Debug, Clone, PartialEq, Eq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct ChanText {
    pub chan: String,
    pub key: String,
}

/// `c.list("moves")`'s handle. A shared ordered collection.
#[derive(Debug, Clone, PartialEq, Eq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct ChanList {
    pub chan: String,
    pub key: String,
}

/// `c.map("me")`'s handle. A shared key/value record.
#[derive(Debug, Clone, PartialEq, Eq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct ChanMap {
    pub chan: String,
    pub key: String,
}

/// Marker for the `ChanEv` adt. Solver sees `Unit`, the runtime
/// instance carries positional fields (same trick as `Iso`):
///
/// ```text
/// [0] tag:    int. Stable event numbering; the serialization lesson
///                    is tags, not names, so reorder the `kind()` table
///                    freely but never renumber a shipped tag
///   map_set 0 | map_del 1 | list_insert 2 | list_delete 3 |
///   text_insert 4 | text_delete 5
/// [1] path:   [str]. Key/index route from the channel root
/// [2] was:    Val. Old value (map events; null elsewhere)
/// [3] now:    Val. New value (map_set) or inserted text (text_insert)
/// [4] index:  int. Edit position for list/text ops
/// [5] values: [Val], one event per *run*: a 500-item insert is one
///                     event with 500 values, not 500 events, the
///                     range-batch, not per-element, wire shape
/// [6] count:  int. Delete length for list/text deletes
/// ```
pub(crate) struct ChanEvTy;

impl LinaAdt for ChanEvTy {
    fn descriptor(_reg: &Registry) -> ApiAdtDescriptor {
        ApiAdtDescriptor {
            name: "ChanEv",
            module: &[],
            kind: ApiAdtKind::Struct,
            doc: "One delta on a channel — a batched change event from `c.changes()`. Read it through `ev.kind()`/`path()`/`was()`/`now()`/`index()`/`values()`/`count()`.",
            variants: vec![ApiVariantShape {
                name: "ChanEv".into(),
                doc: "",
                fields: ApiVariantFields::Unit,
            }],
        }
    }
}

impl<'gc> LinaType<'gc> for ChanEvTy {
    fn lina_ty(reg: &Registry) -> Option<Ty> {
        Some(Ty::adt(reg.get::<ChanEvTy>()?.adt_id))
    }
    fn from_value(_ctx: Ctx<'gc>, v: Val<'gc>) -> Result<Self, TypeError> {
        match v {
            Val::Instance(_) => Ok(ChanEvTy),
            other => Err(TypeError {
                expected: "ChanEv".into(),
                got: format!("{other:?}"),
            }),
        }
    }
    fn into_value(self, _ctx: Ctx<'gc>) -> Val<'gc> {
        unreachable!("ChanEvTy is a marker -- `changes` builds the Instances")
    }
}

fn ev_struct_id<'gc>(ctx: Ctx<'gc>) -> Option<u32> {
    ctx.binding(TypeId::of::<ChanEvTy>())
        .map(|b| u32::from(b.adt_id))
}

/// `ev.kind()`. The delta kind as a real enum, so `match` does
/// exhaustiveness. The tag numbering is the stable wire identity,
/// `Unknown(tag)` carries anything a newer build emits, so an old
/// reader *sees* the tag it can't handle rather than dropping the
/// event silently. (`ev.tag()` gives the raw int when a protocol wants
/// the number itself.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, LinaEnum)]
pub enum ChanKind {
    /// A map key gained or changed a value (`path()`, `was()`, `now()`).
    Set,
    /// A map key was removed (`path()`, `was()`).
    Del,
    /// Elements inserted into a list (`index()`, `values()`).
    ListInsert,
    /// Elements deleted from a list (`index()`, `count()`).
    ListDelete,
    /// Text inserted (`index()`, `now()` holds the str).
    TextInsert,
    /// Text deleted (`index()`, `count()`).
    TextDelete,
    /// A kind this build doesn't know, the tag survives for forwarding.
    Unknown(i64),
}

/// Marker for the `Shared` adt. `Unit` to the solver; the instance is
/// `[chan: str, key: str, struct_id: int]`, the sid so `get()` can
/// rebuild the declared struct.
pub(crate) struct SharedTy;

impl LinaAdt for SharedTy {
    fn descriptor(_reg: &Registry) -> ApiAdtDescriptor {
        ApiAdtDescriptor {
            name: "Shared",
            module: &[],
            kind: ApiAdtKind::Struct,
            doc: "A mimas struct projected into a channel's shared map — built by `c.share(key, v)`. `sh.get()` reads the merged struct back typed; `sh.set(v)` writes changed fields; `sh.field(k)`/`field_set(k, v)` are the untyped escape hatch.",
            variants: vec![ApiVariantShape {
                name: "Shared".into(),
                doc: "",
                fields: ApiVariantFields::Unit,
            }],
        }
    }
}

impl<'gc> LinaType<'gc> for SharedTy {
    fn lina_ty(reg: &Registry) -> Option<Ty> {
        Some(Ty::adt(reg.get::<SharedTy>()?.adt_id))
    }
    fn from_value(_ctx: Ctx<'gc>, v: Val<'gc>) -> Result<Self, TypeError> {
        match v {
            Val::Instance(_) => Ok(SharedTy),
            other => Err(TypeError {
                expected: "Shared".into(),
                got: format!("{other:?}"),
            }),
        }
    }
    fn into_value(self, _ctx: Ctx<'gc>) -> Val<'gc> {
        unreachable!("SharedTy is a marker -- `share` builds the Instance")
    }
}

/// Signature-facing `Shared<T>`. Phantom over the struct type so
/// `sh.get()`/`sh.set(v)` remember it (the `Iso<S, F>` trick).
pub struct Shared<T>(PhantomData<fn(T)>);

impl<'gc, T: LinaType<'gc>> LinaType<'gc> for Shared<T> {
    fn lina_ty(reg: &Registry) -> Option<Ty> {
        Some(Ty::Adt(
            reg.get::<SharedTy>()?.adt_id,
            vec![T::lina_ty(reg)?],
        ))
    }
    fn from_value(_ctx: Ctx<'gc>, v: Val<'gc>) -> Result<Self, TypeError> {
        match v {
            Val::Instance(_) => Ok(Shared(PhantomData)),
            other => Err(TypeError {
                expected: "Shared".into(),
                got: format!("{other:?}"),
            }),
        }
    }
    fn into_value(self, _ctx: Ctx<'gc>) -> Val<'gc> {
        unreachable!("Shared is a sig marker -- the Instance carries the data")
    }
}

fn shared_struct_id<'gc>(ctx: Ctx<'gc>) -> Option<u32> {
    ctx.binding(TypeId::of::<SharedTy>())
        .map(|b| u32::from(b.adt_id))
}

/// `(chan_name, key, struct_id)` unpacked from a `Shared` instance,
/// every method on the handle starts here.
fn shared_parts<'gc>(
    ev: &InstanceOf<'gc, Shared<anon::T<'gc>>>,
    name: &str,
) -> RtResult<(String, String, u32)> {
    let inst = ev.0 .0.borrow();
    let f = inst.fields.as_slice();
    match (f.first(), f.get(1), f.get(2)) {
        (Some(Val::Str(c)), Some(Val::Str(k)), Some(Val::Int(sid))) => {
            Ok((c.as_str().to_string(), k.as_str().to_string(), *sid as u32))
        }
        _ => Err(RtErr::InvalidArgument(format!(
            "{name}: not a Shared handle"
        ))),
    }
}

/// The template values stored at field [3], what `get`/`field` return
/// for keys the merged map doesn't carry yet.
fn shared_defaults<'gc>(s: &InstanceOf<'gc, Shared<anon::T<'gc>>>) -> Vec<Val<'gc>> {
    let inst = s.0 .0.borrow();
    let Some(v) = inst.fields.as_slice().get(3) else {
        return Vec::new();
    };
    let Some(n) = v.seq_len() else {
        return Vec::new();
    };
    (0..n).filter_map(|i| v.seq_get(i)).collect()
}

/// The declared field names for `struct_id`, from the arena-kept
/// reflection table (`State::field_names`, the same one `to_dataframe`
/// uses). `None` for anonymous/tuple-shaped adts.
fn names_of<'gc>(ctx: Ctx<'gc>, sid: u32) -> Option<Vec<String>> {
    let names = ctx.state().field_names.borrow();
    names.get(sid as usize).filter(|n| !n.is_empty()).cloned()
}

/// A struct value's id and fields, whatever its storage. A small
/// scalar struct such as `Pos { x, y }` arrives unboxed
/// (`Val::InlineStruct`, inferred by `lina-solve`'s value-struct pass),
/// and a struct made inside `region r { }` lives in the region arena.
/// `None` for a value that is not a struct.
fn struct_parts<'gc>(ctx: Ctx<'gc>, v: Val<'gc>) -> Option<(u32, Vec<Val<'gc>>)> {
    match v {
        Val::Instance(inst) => {
            let b = inst.0.borrow();
            Some((b.struct_id, b.fields.as_slice().to_vec()))
        }
        Val::InlineStruct(s) => Some((s.struct_id(), s.to_vals())),
        Val::RegionInstance(r) => ctx
            .state()
            .regions
            .borrow()
            .get(r)
            .map(|e| (e.struct_id, e.fields.as_slice().to_vec())),
        _ => None,
    }
}

/// Write `inst`'s named fields into `map`, skipping keys whose merged
/// value already equals the field, so `sh.set(v)` on an unchanged
/// struct emits zero ops.
fn write_fields<'gc>(map: &loro::LoroMap, fields: &[Val<'gc>], names: &[String]) -> RtResult<()> {
    for (name, v) in names.iter().zip(fields.iter()) {
        if matches!(
            v,
            Val::Instance(_) | Val::InlineStruct(_) | Val::RegionInstance(_)
        ) {
            return Err(RtErr::InvalidArgument(format!(
                "share: nested struct field `{name}` isn't decomposable yet -- \
                 share it under its own key, or embed it as a dict"
            )));
        }
        let lv = val_to_loro(*v)?;
        let same = map
            .get(name)
            .map(|voc| voc.get_deep_value() == lv)
            .unwrap_or(false);
        if !same {
            map.insert(name, lv)
                .map_err(|e| RtErr::Custom(format!("share: set `{name}` failed: {e}")))?;
        }
    }
    Ok(())
}

/// One channel's embedded document. `exported`/`drained` are the
/// watermark frontiers for `take_chan_frames` (ops since) and `drain`
/// (top-level keys changed since).
struct Channel {
    doc: LoroDoc,
    exported: VersionVector,
    drained: Frontiers,
    /// The `root` map's id, for `drain`'s DiffBatch scan.
    root: ContainerID,
}

/// One `chan` read the program is about to perform. Handed to the read
/// hook *before* the doc answers, so a harness sees exactly which
/// observation the run is about to make and can still influence it (by
/// feeding frames through [`ChanIo::feed`], "the packet lands exactly
/// as the program reaches for it").
#[derive(Debug, Clone)]
pub struct ChanRead {
    /// The channel being read.
    pub chan: String,
    /// Which op: `"get"`/`"keys"`/`"drain"`/`"changes"`/`"members"`/
    /// `"id"` or a handle read like `"text.get"`/`"map.get"`.
    pub op: &'static str,
    /// The key for `get`/single-key handle ops. `None` on whole-channel
    /// reads like `drain`/`members`.
    pub key: Option<String>,
    /// This Vm's nth chan read, a hook names "the third `drain`".
    pub ordinal: u64,
}

/// Host↔program channel for `chan::*`. One per Vm (fixtures are
/// per-Vm), so each running program owns its inner docs outright. The
/// only way state leaves is a `take_chan_frames` export.
#[derive(Default)]
pub(crate) struct ChanIo {
    channels: RefCell<HashMap<String, Channel>>,
    /// Peer-id seed: 0 = each inner doc takes a random peer (the
    /// default); a sim harness sets it via `set_chan_seed` before the
    /// program's first `open` for deterministic oplogs.
    seed: Cell<u64>,
    /// Fire inside every `chan` read op, before the doc is consulted,
    /// the "hook specific reads" lever: record the site, or `feed` frames
    /// so this exact read observes them (delivery at read granularity —
    /// an interleaving a per-tick scheduler can't express). Hooks compose —
    /// a sim's pull-delivery hook and a test's recorder coexist. Writes
    /// don't fire.
    read_hooks: RefCell<Vec<Box<dyn FnMut(&ChanIo, &ChanRead) -> Result<(), String>>>>,
    /// Read counter, the `ChanRead::ordinal` hooks match on.
    reads: Cell<u64>,
    /// Per peer, the op counter this node has sent up to. Not part of a
    /// [`ChanSnap`]: what left stays sent across a restore, and
    /// [`unsnap`] reads it so a rewound doc never reuses those ids.
    sent: RefCell<HashMap<PeerID, i32>>,
}

impl ChanIo {
    /// `doc`'s own ops are on the wire now.
    fn note_sent(&self, doc: &LoroDoc) {
        let peer = doc.peer_id();
        let end = doc.oplog_vv().get(&peer).copied().unwrap_or(0);
        let mut sent = self.sent.borrow_mut();
        let hw = sent.entry(peer).or_default();
        *hw = (*hw).max(end);
    }

    /// `feed_chan_frames`' core as a fixture method, so a read hook can
    /// deliver mid-frame too. Never call while `channels` is borrowed.
    pub(crate) fn feed(&self, name: &str, frames: Vec<Vec<u8>>) -> Result<(), String> {
        channel(self, name)?;
        let mut m = self.channels.borrow_mut();
        let ch = m.get_mut(name).expect("channel ensured above");
        // Detach first so `import_batch`'s `was_attached` is false and
        // the batch stays OpLog-only, see `channel`.
        if !ch.doc.is_detached() {
            ch.doc.detach();
        }
        let pre = ch.doc.oplog_vv();
        ch.doc
            .import_batch(&frames)
            .map_err(|e| format!("chan {name}: import failed: {e}"))?;
        for (peer, counter) in pre.diff(&ch.doc.oplog_vv()).forward {
            ch.exported
                .extend_to_include(loro::IdSpan { peer, counter });
        }
        Ok(())
    }

    /// Fire the read hooks for this site, every read native calls this
    /// *before* borrowing `channels` (a hook itself borrows it to
    /// feed). No hooks installed → free.
    fn note_read(&self, chan: &str, op: &'static str, key: Option<String>) -> Result<(), String> {
        let mut hooks = self.read_hooks.borrow_mut();
        if hooks.is_empty() {
            return Ok(());
        }
        self.reads.set(self.reads.get() + 1);
        let site = ChanRead {
            chan: chan.to_string(),
            op,
            key,
            ordinal: self.reads.get(),
        };
        for hook in hooks.iter_mut() {
            hook(self, &site)?;
        }
        Ok(())
    }
}

fn io<'gc>(ctx: Ctx<'gc>) -> &'gc ChanIo {
    ctx.fixture::<ChanIo>()
}

/// Inner docs a program may open. Each is a full `LoroDoc` with its
/// oplog, so `chan::open(name_i)` in a loop is a memory leak the op
/// budget can't see.
const MAX_CHANNELS: usize = 256;
/// Conversion ceilings for `val_to_loro`/`loro_to_val`. Recursive
/// value walks are invisible to bytecode fuel: depth caps the native
/// stack, nodes cap total marshalling.
const MAX_LORO_DEPTH: usize = 64;
const MAX_LORO_NODES: usize = 100_000;

/// Lazily create `name`'s inner doc. `open` is explicit in program code,
/// but every native ensures the channel exists. A forged `Chan` handle
/// just opens its channel rather than erroring. Errors past
/// [`MAX_CHANNELS`] instead of growing `channels` forever.
fn channel(io: &ChanIo, name: &str) -> Result<(), String> {
    if io.channels.borrow().contains_key(name) {
        return Ok(());
    }
    if io.channels.borrow().len() >= MAX_CHANNELS {
        return Err(format!("chan: {MAX_CHANNELS} channels max"));
    }
    let doc = LoroDoc::new();
    if io.seed.get() != 0 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        io.seed.get().hash(&mut h);
        name.hash(&mut h);
        // Best-effort only: a peer swap after the first commit fails,
        // the doc keeps its random peer, harmless.
        let _ = doc.set_peer_id(h.finish() as PeerID);
    }
    let root = doc.get_map("root").id();
    // Channels live detached: `feed`'s `import_batch` then only appends
    // to the OpLog (`was_attached == false` skips the closing
    // state-diff, on a dense multi-writer DAG that replay-base diff is
    // most of the delivery cost). The ops that consult materialized
    // state attach via `attach` once per op instead of once per blob;
    // only `members`/`id` stay purely on the oplog.
    doc.detach();
    io.channels.borrow_mut().insert(
        name.to_string(),
        Channel {
            doc,
            exported: VersionVector::new(),
            drained: Frontiers::default(),
            root,
        },
    );
    Ok(())
}

/// Materialize `name`'s pending imports before a state read or write,
/// the once-per-op counterpart of `feed`'s OpLog-only import. Cheap
/// when the doc is already attached (`is_detached` is an atomic load;
/// `checkout_to_latest` early-outs on an attached doc).
fn attach(io: &ChanIo, name: &str) {
    let m = io.channels.borrow();
    let Some(ch) = m.get(name) else { return };
    if ch.doc.is_detached() {
        ch.doc.checkout_to_latest();
    }
}

/// Program value → wire value. Only data crosses a channel: arrays and
/// dicts embed as *values* under the key (they merge by key, not
/// element), and anything with no plain-data form (closures, fn refs,
/// instances) raises.
fn val_to_loro(v: Val) -> RtResult<LoroValue> {
    fn go(v: &Val, depth: usize, budget: &mut usize) -> RtResult<LoroValue> {
        *budget = budget.saturating_sub(1);
        if *budget == 0 {
            return Err(RtErr::Custom(format!(
                "chan value has more than {MAX_LORO_NODES} nodes"
            )));
        }
        if depth > MAX_LORO_DEPTH {
            return Err(RtErr::Custom(format!(
                "chan value nested deeper than {MAX_LORO_DEPTH}"
            )));
        }
        Ok(match v {
            Val::Null => LoroValue::Null,
            Val::Bool(b) => LoroValue::Bool(*b),
            Val::Int(i) => LoroValue::I64(*i),
            Val::Float(f) => LoroValue::Double(*f),
            Val::Str(s) => LoroValue::String(s.as_str().into()),
            _ if v.is_seq() => LoroValue::List(
                (0..v.seq_len().unwrap_or(0))
                    .filter_map(|i| v.seq_get(i))
                    .map(|v| go(&v, depth + 1, budget))
                    .collect::<RtResult<Vec<_>>>()?
                    .into(),
            ),
            Val::Dict(d) => LoroValue::Map(
                d.0.borrow()
                    .iter()
                    .map(|(&k, v)| match k {
                        Val::Str(k) => Ok((k.as_str().to_string(), go(v, depth + 1, budget)?)),
                        _ => Err(RtErr::Custom(
                            "chan::set takes dicts with string keys: a Loro map keys by text"
                                .into(),
                        )),
                    })
                    .collect::<RtResult<Vec<(String, LoroValue)>>>()?
                    .into(),
            ),
            _ => {
                return Err(RtErr::Custom(
                    "chan::set only takes data (null/bool/num/str/array/dict)".into(),
                ));
            }
        })
    }
    let mut budget = MAX_LORO_NODES;
    go(&v, 0, &mut budget)
}

/// Wire value → program value. `Binary`/`Container` can't cross: `set`
/// never produces them, and a remote peer's container arrives through
/// `get`'s deep-value read already flattened.
pub(crate) fn loro_to_val<'gc>(ctx: Ctx<'gc>, v: LoroValue) -> RtResult<Val<'gc>> {
    fn go<'gc>(
        ctx: Ctx<'gc>,
        v: &LoroValue,
        depth: usize,
        budget: &mut usize,
    ) -> RtResult<Val<'gc>> {
        *budget = budget.saturating_sub(1);
        if *budget == 0 {
            return Err(RtErr::Custom(format!(
                "chan value has more than {MAX_LORO_NODES} nodes"
            )));
        }
        if depth > MAX_LORO_DEPTH {
            return Err(RtErr::Custom(format!(
                "chan value nested deeper than {MAX_LORO_DEPTH}"
            )));
        }
        Ok(match v {
            LoroValue::Null => Val::Null,
            LoroValue::Bool(b) => Val::Bool(*b),
            LoroValue::I64(i) => Val::Int(*i),
            LoroValue::Double(f) => Val::Float(*f),
            LoroValue::String(s) => Val::Str(ctx.intern(s)),
            LoroValue::List(items) => Val::Array(
                ctx.new_array(
                    items
                        .iter()
                        .map(|v| go(ctx, v, depth + 1, budget))
                        .collect::<RtResult<Vec<_>>>()?,
                ),
            ),
            LoroValue::Map(m) => {
                let mut out = DictMap::default();
                for (k, v) in m.iter() {
                    out.insert(ctx.intern(k), go(ctx, v, depth + 1, budget)?);
                }
                Val::Dict(ctx.new_dict(out))
            }
            _ => {
                return Err(RtErr::Custom(
                    "chan value is not readable (binary/container)".into(),
                ));
            }
        })
    }
    let mut budget = MAX_LORO_NODES;
    go(ctx, &v, 0, &mut budget)
}

/// `chan::open(name)`. The channel's handle; creates the embedded doc
/// on first use. `name` namespaces the page's `chan:<name>` wire list.
/// Past [`MAX_CHANNELS`] per VM this raises. A loop minting fresh
/// channel names is a memory leak, not an app.
#[native]
#[effects(net)]
#[must_use]
fn open<'gc>(ctx: Ctx<'gc>, name: &str) -> RtResult<Chan> {
    channel(io(ctx), name).map_err(RtErr::Custom)?;
    Ok(Chan { name: name.into() })
}

/// `c.set(key, v)`, write `v` at `key` in the channel doc (last-writer
/// wins per key across peers). Data only, see `val_to_loro`. The op
/// leaves the VM on the host's next `take_chan_frames`.
#[native]
#[effects(net)]
fn set<'gc>(ctx: Ctx<'gc>, c: Chan, key: &str, v: Val<'gc>) -> RtResult<()> {
    let lv = val_to_loro(v)?;
    let io = io(ctx);
    channel(io, &c.name).map_err(RtErr::Custom)?;
    attach(io, &c.name);
    io.channels.borrow()[&c.name]
        .doc
        .get_map("root")
        .insert(key, lv)
        .map_err(|e| RtErr::Custom(format!("chan set failed: {e}")))
}

/// `c.get(key)`. The current merged value at `key`, `null` when unset.
#[native]
#[effects(net)]
fn get<'gc>(ctx: Ctx<'gc>, c: Chan, key: &str) -> RtResult<Option<anon::T<'gc>>> {
    let io = io(ctx);
    channel(io, &c.name).map_err(RtErr::Custom)?;
    io.note_read(&c.name, "get", Some(key.into()))
        .map_err(RtErr::Custom)?;
    attach(io, &c.name);
    let m = io.channels.borrow();
    let Some(v) = m[&c.name].doc.get_map("root").get(key) else {
        return Ok(None);
    };
    loro_to_val(ctx, v.get_deep_value()).map(|v| Some(anon::Anon(v)))
}

/// `c.keys()`. Top-level keys currently in the channel doc.
#[native]
#[effects(net)]
fn keys<'gc>(ctx: Ctx<'gc>, c: Chan) -> RtResult<Vec<String>> {
    let io = io(ctx);
    channel(io, &c.name).map_err(RtErr::Custom)?;
    io.note_read(&c.name, "keys", None).map_err(RtErr::Custom)?;
    attach(io, &c.name);
    let m = io.channels.borrow();
    let mut out = Vec::new();
    m[&c.name]
        .doc
        .get_map("root")
        .for_each(|k, _| out.push(k.to_string()));
    Ok(out)
}

/// `c.drain()`. Top-level keys under which anything changed since the
/// last `drain` (own writes included): the pull-model "did anything
/// move" check a game loop calls each frame. Deep edits report their
/// root key. A peer appending to `chat`'s text shows up as `"chat"`.
/// For the edits themselves, [`changes`].
#[native]
#[effects(net)]
fn drain<'gc>(ctx: Ctx<'gc>, c: Chan) -> RtResult<Vec<String>> {
    let io = io(ctx);
    channel(io, &c.name).map_err(RtErr::Custom)?;
    io.note_read(&c.name, "drain", None)
        .map_err(RtErr::Custom)?;
    // Deep edits surface through `root_key`'s path lookup, which reads
    // the materialized container tree, attach first or imported
    // containers are invisible. (Also what keeps the `diff` below
    // cheap: attached, its checkouts stay inside the new region; on a
    // detached doc the replay-base search can retreat through history.)
    attach(io, &c.name);
    let mut m = io.channels.borrow_mut();
    let ch = m.get_mut(&c.name).expect("channel ensured above");
    let now = ch.doc.oplog_frontiers();
    if now == ch.drained {
        return Ok(vec![]);
    }
    let batch = ch
        .doc
        .diff(&ch.drained, &now)
        .map_err(|e| RtErr::Custom(format!("chan drain failed: {e}")))?;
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
    Ok(out)
}

/// `get_path_to_container` returns steps from the *document* root, so
/// the first step is always the root container's own name (`"root"` for
/// every channel container). Strip it; the rest is the user path.
fn user_path<'a>(path: &'a [(ContainerID, Index)]) -> &'a [(ContainerID, Index)] {
    match path.first() {
        Some((_, Index::Key(k))) if &**k == "root" => &path[1..],
        _ => path,
    }
}

/// The top-level key a non-root container lives under. The first step
/// past the root. `None` when the container is unreachable (deleted
/// subtree, unknown kind).
fn root_key(doc: &LoroDoc, cid: &ContainerID) -> Option<String> {
    let path = doc.get_path_to_container(cid)?;
    match user_path(&path).first()?.1 {
        Index::Key(ref k) => Some(k.to_string()),
        _ => None,
    }
}

/// `c.changes()`. The deltas since the last `drain`/`changes`, one
/// `ChanEv` per *run*: a list insert of 500 elements is one event whose
/// `values()` is 500 long; a 40-key map update is 40 events. Reads and
/// advances the same watermark as `drain`.
///
/// Event tags (stable wire numbering, see `ChanEvTy`'s layout note):
///   0 set | 1 del, `path()` includes the key; `was()`/`now()`
///   2 list_insert, `index()`, `values()` (the whole run)
///   3 list_delete, `index()`, `count()`
///   4 text_insert, `index()`, `now()` is the inserted str
///   5 text_delete, `index()`, `count()`
#[native]
#[effects(net)]
fn changes<'gc>(ctx: Ctx<'gc>, c: Chan) -> RtResult<Vec<InstanceOf<'gc, ChanEvTy>>> {
    let io = io(ctx);
    channel(io, &c.name).map_err(RtErr::Custom)?;
    io.note_read(&c.name, "changes", None)
        .map_err(RtErr::Custom)?;
    // Every row names its container's path and value, both consult the
    // materialized state, so imported ops must be applied first. Same
    // once-per-op `attach` as `get`/`set`.
    attach(io, &c.name);
    let mut m = io.channels.borrow_mut();
    let ch = m.get_mut(&c.name).expect("channel ensured above");
    let now = ch.doc.oplog_frontiers();
    if now == ch.drained {
        return Ok(vec![]);
    }
    let fwd = ch
        .doc
        .diff(&ch.drained, &now)
        .map_err(|e| RtErr::Custom(format!("chan changes failed: {e}")))?;
    // The backward diff carries pre-change values, `was()` without a
    // checkout.
    let back = ch
        .doc
        .diff(&now, &ch.drained)
        .map_err(|e| RtErr::Custom(format!("chan changes failed: {e}")))?;
    ch.drained = now;

    let sid = ev_struct_id(ctx).ok_or_else(|| {
        RtErr::Custom("ChanEv isn't registered -- install the host library first".into())
    })?;
    // Rows first, instances second: adjacent same-kind runs merge below,
    // so 500 pushes are one event even when the internal diff splits
    // them across span boundaries.
    let mut rows: Vec<Vec<Val<'gc>>> = Vec::new();
    let mut ev = |fields: Vec<Val<'gc>>| -> RtResult<()> {
        rows.push(fields);
        Ok(())
    };

    for (cid, diff) in fwd.iter() {
        let path = path_vals(ctx, &ch.doc, cid, &ch.root);
        match diff {
            Diff::Map(delta) => {
                let old = back.iter().find(|(id, _)| *id == cid).and_then(|(_, d)| {
                    if let Diff::Map(d) = d {
                        Some(d)
                    } else {
                        None
                    }
                });
                for (key, v) in &delta.updated {
                    let mut p = path.clone();
                    p.push(Val::Str(ctx.intern(key)));
                    let was = old
                        .and_then(|d| d.updated.get(key.as_ref()))
                        .and_then(|voc| voc.as_ref())
                        .map(|voc| loro_to_val(ctx, voc.get_deep_value()))
                        .transpose()?
                        .unwrap_or(Val::Null);
                    match v {
                        Some(voc) => ev(vec![
                            Val::Int(0),
                            Val::Array(ctx.new_array(p)),
                            was,
                            loro_to_val(ctx, voc.get_deep_value())?,
                            Val::Null,
                            Val::Null,
                            Val::Null,
                        ])?,
                        None => ev(vec![
                            Val::Int(1),
                            Val::Array(ctx.new_array(p)),
                            was,
                            Val::Null,
                            Val::Null,
                            Val::Null,
                            Val::Null,
                        ])?,
                    }
                }
            }
            Diff::List(items) => {
                let mut pos: usize = 0;
                for item in items {
                    match item {
                        ListDiffItem::Retain { retain } => pos += retain,
                        ListDiffItem::Insert { insert, .. } => {
                            let vals = insert
                                .iter()
                                .map(|voc| loro_to_val(ctx, voc.get_deep_value()))
                                .collect::<RtResult<Vec<_>>>()?;
                            ev(vec![
                                Val::Int(2),
                                Val::Array(ctx.new_array(path.clone())),
                                Val::Null,
                                Val::Null,
                                Val::Int(pos as i64),
                                Val::Array(ctx.new_array(vals)),
                                Val::Null,
                            ])?;
                            pos += insert.len();
                        }
                        ListDiffItem::Delete { delete } => ev(vec![
                            Val::Int(3),
                            Val::Array(ctx.new_array(path.clone())),
                            Val::Null,
                            Val::Null,
                            Val::Int(pos as i64),
                            Val::Null,
                            Val::Int(*delete as i64),
                        ])?,
                    }
                }
            }
            Diff::Text(ops) => {
                let mut pos: usize = 0;
                for op in ops {
                    match op {
                        TextDelta::Retain { retain, .. } => pos += retain,
                        TextDelta::Insert { insert, .. } => {
                            let s = insert.clone();
                            ev(vec![
                                Val::Int(4),
                                Val::Array(ctx.new_array(path.clone())),
                                Val::Null,
                                Val::Str(ctx.intern(&s)),
                                Val::Int(pos as i64),
                                Val::Null,
                                Val::Null,
                            ])?;
                            pos += s.chars().count();
                        }
                        TextDelta::Delete { delete } => ev(vec![
                            Val::Int(5),
                            Val::Array(ctx.new_array(path.clone())),
                            Val::Null,
                            Val::Null,
                            Val::Int(pos as i64),
                            Val::Null,
                            Val::Int(*delete as i64),
                        ])?,
                    }
                }
            }
            // Unknown/foreign container kinds: forward-compat, a peer
            // on a newer schema's containers are inert, not fatal.
            _ => {}
        }
    }

    // Coalesce adjacent runs: an insert immediately followed by another
    // insert at the boundary is one logical run, the rope-delta lesson
    // is range-runs; internal span-boundary splits shouldn't leak.
    let mut merged_rows: Vec<Vec<Val<'gc>>> = Vec::new();
    for r in rows {
        if let Some(last) = merged_rows.last_mut() {
            match (&last[0], &r[0]) {
                // list_insert + adjacent list_insert → extend `values`.
                (Val::Int(2), Val::Int(2)) => {
                    if let (Val::Int(li), Val::Int(ri)) = (&last[4], &r[4]) {
                        if let (Some(lv), Some(rv)) =
                            (last[5].as_untyped_array(ctx), r[5].as_untyped_array(ctx))
                        {
                            if *li + lv.0.borrow().len() as i64 == *ri {
                                let tail: Vec<Val> = rv.0.borrow().iter().copied().collect();
                                lv.0.borrow_mut(ctx.mutation()).extend(tail);
                                continue;
                            }
                        }
                    }
                }
                // text_insert + adjacent text_insert → concat `now`.
                (Val::Int(4), Val::Int(4)) => {
                    if let (Val::Int(li), Val::Int(ri), Val::Str(ls), Val::Str(rs)) =
                        (&last[4], &r[4], &last[3], &r[3])
                    {
                        if *li + ls.as_str().chars().count() as i64 == *ri {
                            let joined = format!("{}{}", ls.as_str(), rs.as_str());
                            last[3] = Val::Str(ctx.intern(&joined));
                            continue;
                        }
                    }
                }
                _ => {}
            }
        }
        merged_rows.push(r);
    }
    Ok(merged_rows
        .into_iter()
        .map(|r| InstanceOf::new(ctx.new_instance(sid, Fields::new(r))))
        .collect())
}

/// `cid`'s path from the root as mimas strs (`[]` for the root map),
/// `get_path_to_container` gives `(container, index)` steps; we keep
/// the index half. Unreachable containers degrade to their cid string
/// rather than erroring (a peer can always construct things we didn't).
fn path_vals<'gc>(
    ctx: Ctx<'gc>,
    doc: &LoroDoc,
    cid: &ContainerID,
    root: &ContainerID,
) -> Vec<Val<'gc>> {
    if *cid == *root {
        return vec![];
    }
    let Some(path) = doc.get_path_to_container(cid) else {
        return vec![Val::Str(ctx.intern(&cid.to_string()))];
    };
    user_path(&path)
        .iter()
        .map(|(_, ix)| {
            let s = match ix {
                Index::Key(k) => k.to_string(),
                Index::Seq(i) => i.to_string(),
                Index::Node(id) => format!("{id:?}"),
            };
            Val::Str(ctx.intern(&s))
        })
        .collect()
}

// ---- ChanEv accessors ------------------------------------------------
//
// Positional reads on the opaque instance, `ev.kind()`/`path()`/…,
// the same field-walk `un` does on `Iso`.

/// `ev.kind()`. The `ChanKind` for `match`; tags 0..5 map to the named
/// variants, anything else is `ChanKind::Unknown(tag)`.
#[native]
#[effects(net)]
fn ev_kind<'gc>(_ctx: Ctx<'gc>, ev: InstanceOf<'gc, ChanEvTy>) -> RtResult<ChanKind> {
    let tag = int_field(&ev, 0, "kind")?;
    Ok(match tag {
        0 => ChanKind::Set,
        1 => ChanKind::Del,
        2 => ChanKind::ListInsert,
        3 => ChanKind::ListDelete,
        4 => ChanKind::TextInsert,
        5 => ChanKind::TextDelete,
        n => ChanKind::Unknown(n),
    })
}

/// `ev.tag()`. The raw stable tag int (for bridging/logging; prefer
/// `kind()` for `match`).
#[native]
#[effects(net)]
fn ev_tag<'gc>(_ctx: Ctx<'gc>, ev: InstanceOf<'gc, ChanEvTy>) -> RtResult<i64> {
    int_field(&ev, 0, "tag")
}

/// Positional field read. The accessors' shared not-a-ChanEv check.
fn field<'gc>(ev: &InstanceOf<'gc, ChanEvTy>, i: usize, name: &str) -> RtResult<Val<'gc>> {
    ev.0 .0
        .borrow()
        .fields
        .as_slice()
        .get(i)
        .copied()
        .ok_or_else(|| RtErr::InvalidArgument(format!("{name}: not a ChanEv")))
}

fn int_field<'gc>(ev: &InstanceOf<'gc, ChanEvTy>, i: usize, name: &str) -> RtResult<i64> {
    match field(ev, i, name)? {
        Val::Int(n) => Ok(n),
        _ => Err(RtErr::InvalidArgument(format!(
            "{name}: not an int event field"
        ))),
    }
}

/// `ev.path()`. The str route from the channel root, including the
/// key for map events (`["me", "hp"]`, `["chat"]`).
#[native]
#[effects(net)]
fn ev_path<'gc>(ctx: Ctx<'gc>, ev: InstanceOf<'gc, ChanEvTy>) -> RtResult<Vec<String>> {
    let Some(a) = field(&ev, 1, "path")?.as_untyped_array(ctx) else {
        return Err(RtErr::InvalidArgument("path: not a ChanEv".into()));
    };
    a.0.borrow()
        .iter()
        .map(|v| match v {
            Val::Str(s) => Ok(s.as_str().to_string()),
            _ => Err(RtErr::InvalidArgument("path: malformed ChanEv".into())),
        })
        .collect()
}

/// `ev.was()`. The value a `set`/`del` event replaced (null if the
/// key was absent, and null for list/text events).
#[native]
#[effects(net)]
fn ev_was<'gc>(_ctx: Ctx<'gc>, ev: InstanceOf<'gc, ChanEvTy>) -> RtResult<Option<anon::T<'gc>>> {
    field(&ev, 2, "was").map(|v| (v != Val::Null).then(|| anon::Anon(v)))
}

/// `ev.now()`. The new value of a `set` event, or the inserted text
/// of a `text_insert`.
#[native]
#[effects(net)]
fn ev_now<'gc>(_ctx: Ctx<'gc>, ev: InstanceOf<'gc, ChanEvTy>) -> RtResult<Option<anon::T<'gc>>> {
    field(&ev, 3, "now").map(|v| (v != Val::Null).then(|| anon::Anon(v)))
}

/// `ev.index()`. The position a list/text event edits at.
#[native]
#[effects(net)]
fn ev_index<'gc>(_ctx: Ctx<'gc>, ev: InstanceOf<'gc, ChanEvTy>) -> RtResult<i64> {
    int_field(&ev, 4, "index")
}

/// `ev.values()`. The whole inserted run of a `list_insert` event.
#[native]
#[effects(net)]
fn ev_values<'gc>(
    ctx: Ctx<'gc>,
    ev: InstanceOf<'gc, ChanEvTy>,
) -> RtResult<lina::vm::anon::ArrayOf<'gc, 0>> {
    let Some(a) = field(&ev, 5, "values")?.as_untyped_array(ctx) else {
        return Err(RtErr::InvalidArgument("values: not a ChanEv".into()));
    };
    Ok(lina::vm::anon::ArrayOf(a))
}

/// `ev.count()`. The delete length of a `list_delete`/`text_delete`.
#[native]
#[effects(net)]
fn ev_count<'gc>(_ctx: Ctx<'gc>, ev: InstanceOf<'gc, ChanEvTy>) -> RtResult<i64> {
    int_field(&ev, 6, "count")
}

// ---- container handles ------------------------------------------------

/// `c.text("chat")`. Handle to the shared text doc under `key`.
/// Lazy: the mergeable container materializes on first write.
#[native]
#[effects(net)]
fn text<'gc>(_ctx: Ctx<'gc>, c: Chan, key: String) -> ChanText {
    ChanText { chan: c.name, key }
}

/// `c.list("moves")`. Handle to the shared list under `key`.
#[native]
#[effects(net)]
fn list<'gc>(_ctx: Ctx<'gc>, c: Chan, key: String) -> ChanList {
    ChanList { chan: c.name, key }
}

/// `c.map("me")`. Handle to the shared map under `key`.
#[native]
#[effects(net)]
fn map<'gc>(_ctx: Ctx<'gc>, c: Chan, key: String) -> ChanMap {
    ChanMap { chan: c.name, key }
}

/// A handle's existing container (reads). `None` when nothing has ever
/// written `key`, so reads on untouched handles are free of ops.
fn existing<T>(
    ch: &Channel,
    key: &str,
    pick: impl FnOnce(loro::Container) -> Option<T>,
) -> Option<T> {
    let voc = ch.doc.get_map("root").get(key)?;
    pick(voc.into_container().ok()?)
}

/// `t.get()`. The whole text (null-safe reads: an untouched handle is
/// the empty string).
#[native]
#[effects(net)]
fn text_get<'gc>(ctx: Ctx<'gc>, t: ChanText) -> RtResult<String> {
    let io = io(ctx);
    channel(io, &t.chan).map_err(RtErr::Custom)?;
    io.note_read(&t.chan, "text.get", Some(t.key.clone()))
        .map_err(RtErr::Custom)?;
    attach(io, &t.chan);
    let m = io.channels.borrow();
    let ch = m.get(&t.chan).expect("channel ensured above");
    Ok(existing(ch, &t.key, |c| c.into_text().ok())
        .map(|h| h.to_string())
        .unwrap_or_default())
}

/// `t.len()`. Text length in unicode units.
#[native]
#[effects(net)]
fn text_len<'gc>(ctx: Ctx<'gc>, t: ChanText) -> RtResult<i64> {
    let io = io(ctx);
    channel(io, &t.chan).map_err(RtErr::Custom)?;
    io.note_read(&t.chan, "text.len", Some(t.key.clone()))
        .map_err(RtErr::Custom)?;
    attach(io, &t.chan);
    let m = io.channels.borrow();
    let ch = m.get(&t.chan).expect("channel ensured above");
    Ok(existing(ch, &t.key, |c| c.into_text().ok())
        .map(|h| h.len_unicode() as i64)
        .unwrap_or(0))
}

/// `t.insert(pos, s)`. Shared text edit; peers see a text delta.
#[native]
#[effects(net)]
fn text_insert<'gc>(ctx: Ctx<'gc>, t: ChanText, pos: i64, s: String) -> RtResult<()> {
    let io = io(ctx);
    channel(io, &t.chan).map_err(RtErr::Custom)?;
    attach(io, &t.chan);
    let m = io.channels.borrow();
    let ch = m.get(&t.chan).expect("channel ensured above");
    ch.doc
        .get_map("root")
        .ensure_mergeable_text(&t.key)
        .and_then(|h| h.insert(pos.max(0) as usize, &s))
        .map_err(|e| RtErr::Custom(format!("chan text insert failed: {e}")))
}

/// `t.delete(pos, n)`. Remove `n` units starting at `pos`.
#[native]
#[effects(net)]
fn text_delete<'gc>(ctx: Ctx<'gc>, t: ChanText, pos: i64, n: i64) -> RtResult<()> {
    let io = io(ctx);
    channel(io, &t.chan).map_err(RtErr::Custom)?;
    attach(io, &t.chan);
    let m = io.channels.borrow();
    let ch = m.get(&t.chan).expect("channel ensured above");
    ch.doc
        .get_map("root")
        .ensure_mergeable_text(&t.key)
        .and_then(|h| h.delete(pos.max(0) as usize, n.max(0) as usize))
        .map_err(|e| RtErr::Custom(format!("chan text delete failed: {e}")))
}

/// `l.len()`. Shared-list length.
#[native]
#[effects(net)]
fn list_len<'gc>(ctx: Ctx<'gc>, l: ChanList) -> RtResult<i64> {
    let io = io(ctx);
    channel(io, &l.chan).map_err(RtErr::Custom)?;
    io.note_read(&l.chan, "list.len", Some(l.key.clone()))
        .map_err(RtErr::Custom)?;
    attach(io, &l.chan);
    let m = io.channels.borrow();
    let ch = m.get(&l.chan).expect("channel ensured above");
    Ok(existing(ch, &l.key, |c| c.into_list().ok())
        .map(|h| h.len() as i64)
        .unwrap_or(0))
}

/// `l.get(i)`. The element at `i` (null out of bounds or untouched).
#[native]
#[effects(net)]
fn list_get<'gc>(ctx: Ctx<'gc>, l: ChanList, i: i64) -> RtResult<Option<anon::T<'gc>>> {
    let io = io(ctx);
    channel(io, &l.chan).map_err(RtErr::Custom)?;
    io.note_read(&l.chan, "list.get", Some(l.key.clone()))
        .map_err(RtErr::Custom)?;
    attach(io, &l.chan);
    let m = io.channels.borrow();
    let ch = m.get(&l.chan).expect("channel ensured above");
    let Some(voc) =
        existing(ch, &l.key, |c| c.into_list().ok()).and_then(|h| h.get(i.max(0) as usize))
    else {
        return Ok(None);
    };
    loro_to_val(ctx, voc.get_deep_value()).map(|v| Some(anon::Anon(v)))
}

/// `l.values()`. The whole list as a mimas array.
#[native]
#[effects(net)]
fn list_values<'gc>(ctx: Ctx<'gc>, l: ChanList) -> RtResult<Vec<Val<'gc>>> {
    let io = io(ctx);
    channel(io, &l.chan).map_err(RtErr::Custom)?;
    io.note_read(&l.chan, "list.values", Some(l.key.clone()))
        .map_err(RtErr::Custom)?;
    attach(io, &l.chan);
    let m = io.channels.borrow();
    let ch = m.get(&l.chan).expect("channel ensured above");
    let Some(h) = existing(ch, &l.key, |c| c.into_list().ok()) else {
        return Ok(vec![]);
    };
    h.get_deep_value()
        .as_list()
        .map(|xs| {
            xs.iter()
                .map(|v| loro_to_val(ctx, v.clone()))
                .collect::<RtResult<Vec<_>>>()
        })
        .unwrap_or(Ok(vec![]))
}

/// `l.push(v)`. Append; consecutive pushes batch into run-length
/// insert deltas on the wire.
#[native]
#[effects(net)]
fn list_push<'gc>(_ctx: Ctx<'gc>, l: ChanList, v: Val<'gc>) -> RtResult<()> {
    let io = io(_ctx);
    channel(io, &l.chan).map_err(RtErr::Custom)?;
    attach(io, &l.chan);
    let lv = val_to_loro(v)?;
    let m = io.channels.borrow();
    let ch = m.get(&l.chan).expect("channel ensured above");
    ch.doc
        .get_map("root")
        .ensure_mergeable_list(&l.key)
        .and_then(|h| h.push(lv))
        .map_err(|e| RtErr::Custom(format!("chan list push failed: {e}")))
}

/// `l.insert(i, v)`. Insert at position `i`.
#[native]
#[effects(net)]
fn list_insert<'gc>(_ctx: Ctx<'gc>, l: ChanList, i: i64, v: Val<'gc>) -> RtResult<()> {
    let io = io(_ctx);
    channel(io, &l.chan).map_err(RtErr::Custom)?;
    attach(io, &l.chan);
    let lv = val_to_loro(v)?;
    let m = io.channels.borrow();
    let ch = m.get(&l.chan).expect("channel ensured above");
    ch.doc
        .get_map("root")
        .ensure_mergeable_list(&l.key)
        .and_then(|h| h.insert(i.max(0) as usize, lv))
        .map_err(|e| RtErr::Custom(format!("chan list insert failed: {e}")))
}

/// `l.delete(i, n)`. Remove `n` elements starting at `i`.
#[native]
#[effects(net)]
fn list_delete<'gc>(_ctx: Ctx<'gc>, l: ChanList, i: i64, n: i64) -> RtResult<()> {
    let io = io(_ctx);
    channel(io, &l.chan).map_err(RtErr::Custom)?;
    attach(io, &l.chan);
    let m = io.channels.borrow();
    let ch = m.get(&l.chan).expect("channel ensured above");
    ch.doc
        .get_map("root")
        .ensure_mergeable_list(&l.key)
        .and_then(|h| h.delete(i.max(0) as usize, n.max(0) as usize))
        .map_err(|e| RtErr::Custom(format!("chan list delete failed: {e}")))
}

/// `l.pop()`. Remove and return the tail (null when empty).
#[native]
#[effects(net)]
fn list_pop<'gc>(ctx: Ctx<'gc>, l: ChanList) -> RtResult<Option<anon::T<'gc>>> {
    let io = io(ctx);
    channel(io, &l.chan).map_err(RtErr::Custom)?;
    io.note_read(&l.chan, "list.pop", Some(l.key.clone()))
        .map_err(RtErr::Custom)?;
    attach(io, &l.chan);
    let m = io.channels.borrow();
    let ch = m.get(&l.chan).expect("channel ensured above");
    let Some(h) = existing(ch, &l.key, |c| c.into_list().ok()) else {
        return Ok(None);
    };
    let Some(v) = h
        .pop()
        .map_err(|e| RtErr::Custom(format!("chan list pop failed: {e}")))?
    else {
        return Ok(None);
    };
    loro_to_val(ctx, v).map(|v| Some(anon::Anon(v)))
}

/// `m.get(k)`. The map's value at `k` (null when absent/untouched).
/// Returns `T?` so one binding answers both `== null` and `== v`.
#[native]
#[effects(net)]
fn map_get<'gc>(ctx: Ctx<'gc>, mm: ChanMap, k: String) -> RtResult<Option<anon::T<'gc>>> {
    let io = io(ctx);
    channel(io, &mm.chan).map_err(RtErr::Custom)?;
    io.note_read(&mm.chan, "map.get", Some(format!("{}.{}", mm.key, k)))
        .map_err(RtErr::Custom)?;
    attach(io, &mm.chan);
    let m = io.channels.borrow();
    let ch = m.get(&mm.chan).expect("channel ensured above");
    let Some(voc) = existing(ch, &mm.key, |c| c.into_map().ok()).and_then(|h| h.get(&k)) else {
        return Ok(None);
    };
    loro_to_val(ctx, voc.get_deep_value()).map(|v| Some(anon::Anon(v)))
}

/// `m.set(k, v)`. Shared-map write; `changes()` reports the key path
/// with `was`/`now`.
#[native]
#[effects(net)]
fn map_set<'gc>(_ctx: Ctx<'gc>, mm: ChanMap, k: String, v: Val<'gc>) -> RtResult<()> {
    let io = io(_ctx);
    channel(io, &mm.chan).map_err(RtErr::Custom)?;
    attach(io, &mm.chan);
    let lv = val_to_loro(v)?;
    let m = io.channels.borrow();
    let ch = m.get(&mm.chan).expect("channel ensured above");
    ch.doc
        .get_map("root")
        .ensure_mergeable_map(&mm.key)
        .and_then(|h| h.insert(&k, lv))
        .map_err(|e| RtErr::Custom(format!("chan map set failed: {e}")))
}

/// `m.del(k)`. Remove `k` if present.
#[native]
#[effects(net)]
fn map_del<'gc>(_ctx: Ctx<'gc>, mm: ChanMap, k: String) -> RtResult<()> {
    let io = io(_ctx);
    channel(io, &mm.chan).map_err(RtErr::Custom)?;
    attach(io, &mm.chan);
    let m = io.channels.borrow();
    let ch = m.get(&mm.chan).expect("channel ensured above");
    ch.doc
        .get_map("root")
        .ensure_mergeable_map(&mm.key)
        .and_then(|h| h.delete(&k))
        .map_err(|e| RtErr::Custom(format!("chan map del failed: {e}")))
}

/// `m.keys()`. The shared map's keys.
#[native]
#[effects(net)]
fn map_keys<'gc>(ctx: Ctx<'gc>, mm: ChanMap) -> RtResult<Vec<String>> {
    let io = io(ctx);
    channel(io, &mm.chan).map_err(RtErr::Custom)?;
    io.note_read(&mm.chan, "map.keys", Some(mm.key.clone()))
        .map_err(RtErr::Custom)?;
    attach(io, &mm.chan);
    let m = io.channels.borrow();
    let ch = m.get(&mm.chan).expect("channel ensured above");
    let Some(h) = existing(ch, &mm.key, |c| c.into_map().ok()) else {
        return Ok(vec![]);
    };
    let mut out = Vec::new();
    h.for_each(|k, _| out.push(k.to_string()));
    Ok(out)
}

/// `c.id()`, this peer's stable identity on the channel: the inner
/// doc's peer id. Programs use it as the tiebreaker in claims,
/// `seats.set("left", c.id())`, so a merged value names *who* holds it.
#[native]
#[effects(net)]
fn id<'gc>(ctx: Ctx<'gc>, c: Chan) -> RtResult<i64> {
    let io = io(ctx);
    channel(io, &c.name).map_err(RtErr::Custom)?;
    let m = io.channels.borrow();
    Ok(m.get(&c.name).expect("channel ensured above").doc.peer_id() as i64)
}

/// `c.members()`. Every peer this channel has heard from: `c.id()`
/// plus each peer in the merged doc's oplog, sorted. This is "who has
/// *written*", not "who is online". A silent reader never appears, and
/// a departed writer stays a member forever (oplog history is
/// append-only). For seat assignment that's the right primitive:
/// `members().index(c.id())` is the same rank on every node that has
/// merged the same writes, no claim map needed. For liveness, write a
/// heartbeat key and reap stale ones, CRDTs can't distinguish "quiet"
/// from "gone".
#[native]
#[effects(net)]
fn members<'gc>(ctx: Ctx<'gc>, c: Chan) -> RtResult<Vec<i64>> {
    let io = io(ctx);
    channel(io, &c.name).map_err(RtErr::Custom)?;
    io.note_read(&c.name, "members", None)
        .map_err(RtErr::Custom)?;
    let m = io.channels.borrow();
    let ch = m.get(&c.name).expect("channel ensured above");
    let mut peers: Vec<i64> = ch
        .doc
        .oplog_vv()
        .iter()
        .map(|(&peer, _)| peer as i64)
        .collect();
    let me = ch.doc.peer_id() as i64;
    if !peers.contains(&me) {
        peers.push(me);
    }
    peers.sort_unstable();
    Ok(peers)
}

// ---- share: struct → shared-map projection -------------------------------
//
// A `Shared<T>` instance is a triple `(chan, key, struct-id)` plus a
// `defaults` array. The template's field values, which `get`/`field`
// return for keys the merged map doesn't carry yet. `share` publishes
// its value; `view` is the read-side twin: same projection, no write,
// a late joiner projects the map without a stale create-frame
// overwriting the owner's live fields.

/// `c.share("ball", Pos { x = 1.0, y = 2.0 })`. Project a struct's
/// fields into a mergeable map, returning `Shared<Pos>`. Field *names*
/// are the wire identity (readable state, forward-compatible adds,
/// the JSON/protobuf-field-name lesson; a rename is a schema change and
/// should be treated like one).
#[native]
#[effects(net)]
fn share<'gc>(
    ctx: Ctx<'gc>,
    c: Chan,
    key: String,
    v: anon::T<'gc>,
) -> RtResult<InstanceOf<'gc, Shared<anon::T<'gc>>>> {
    let (h, fields, names) = shared_handle(ctx, &c, &key, v)?;
    let io = io(ctx);
    attach(io, &c.name);
    let m = io.channels.borrow();
    let ch = m.get(&c.name).expect("channel opened in shared_handle");
    let map = ch
        .doc
        .get_map("root")
        .ensure_mergeable_map(&key)
        .map_err(|e| RtErr::Custom(format!("share: `{key}` isn't a map slot: {e}")))?;
    write_fields(&map, &fields, &names)?;
    drop(m);
    Ok(h)
}

/// `c.view("ball", Pos { x = 0.0, y = 0.0 })`. The `Shared<Pos>`
/// projection without the write: `get()` merges whatever's on the wire
/// over the template's defaults. The read-side of `share`. A late
/// joiner projects the map without a stale create-frame overwriting
/// the owner's live fields.
#[native]
#[effects(net)]
#[must_use]
fn view<'gc>(
    ctx: Ctx<'gc>,
    c: Chan,
    key: String,
    v: anon::T<'gc>,
) -> RtResult<InstanceOf<'gc, Shared<anon::T<'gc>>>> {
    Ok(shared_handle(ctx, &c, &key, v)?.0)
}

/// The shared half of `share`/`view`: validate the struct, open the
/// channel, build the `(chan, key, sid, defaults)` instance.
fn shared_handle<'gc>(
    ctx: Ctx<'gc>,
    c: &Chan,
    key: &str,
    v: anon::T<'gc>,
) -> RtResult<(
    InstanceOf<'gc, Shared<anon::T<'gc>>>,
    Vec<Val<'gc>>,
    Vec<String>,
)> {
    let Some((sid, fields)) = struct_parts(ctx, v.0) else {
        return Err(RtErr::InvalidArgument(
            "share: expected a struct value -- arrays/dicts go in c.list/c.map".into(),
        ));
    };
    let names = names_of(ctx, sid)
        .ok_or_else(|| RtErr::InvalidArgument("share: value has no named fields".into()))?;

    let io = io(ctx);
    channel(io, &c.name).map_err(RtErr::Custom)?;
    let sh_sid = shared_struct_id(ctx).ok_or_else(|| {
        RtErr::Custom("Shared isn't registered -- install the host library first".into())
    })?;
    let h = InstanceOf::new(ctx.new_instance(
        sh_sid,
        Fields::new(vec![
            Val::Str(ctx.intern(&c.name)),
            Val::Str(ctx.intern(key)),
            Val::Int(sid as i64),
            Val::Array(ctx.new_array(fields.clone())),
        ]),
    ));
    Ok((h, fields, names))
}

/// `sh.get()`. Rebuild the struct from the merged map. Missing fields
/// read their template defaults (the struct `share`/`view` was made
/// with), then null.
#[native]
#[effects(net)]
fn shared_get<'gc>(
    ctx: Ctx<'gc>,
    s: InstanceOf<'gc, Shared<anon::T<'gc>>>,
) -> RtResult<anon::T<'gc>> {
    let (chan, key, sid) = shared_parts(&s, "get")?;
    let names =
        names_of(ctx, sid).ok_or_else(|| RtErr::Custom("share: field names unavailable".into()))?;
    let defaults = shared_defaults(&s);
    let io = io(ctx);
    channel(io, &chan).map_err(RtErr::Custom)?;
    io.note_read(&chan, "shared.get", Some(key.clone()))
        .map_err(RtErr::Custom)?;
    attach(io, &chan);
    let m = io.channels.borrow();
    let ch = m.get(&chan).expect("channel ensured above");
    let map = existing(ch, &key, |c| c.into_map().ok());
    let fields: Vec<Val<'gc>> = names
        .iter()
        .enumerate()
        .map(|(i, n)| match map.as_ref().and_then(|h| h.get(n)) {
            Some(voc) => loro_to_val(ctx, voc.get_deep_value()),
            None => Ok(defaults.get(i).copied().unwrap_or(Val::Null)),
        })
        .collect::<RtResult<_>>()?;
    // Rebuild in the storage the program makes for this struct: an
    // unboxed value struct comes back unboxed.
    if ctx.is_unboxed_adt(sid) {
        if let Some(inline) = lina::vm::InlineStruct::try_new(sid, &fields) {
            return Ok(anon::Anon(Val::InlineStruct(inline)));
        }
    }
    Ok(anon::Anon(Val::Instance(
        ctx.new_instance(sid, Fields::new(fields)),
    )))
}

/// `sh.set(v)`. Write the struct's fields back; unchanged fields emit
/// no ops, so this is cheap to call every tick.
#[native]
#[effects(net)]
fn shared_set<'gc>(
    ctx: Ctx<'gc>,
    s: InstanceOf<'gc, Shared<anon::T<'gc>>>,
    v: anon::T<'gc>,
) -> RtResult<()> {
    let (chan, key, _sid) = shared_parts(&s, "set")?;
    let Some((sid, fields)) = struct_parts(ctx, v.0) else {
        return Err(RtErr::InvalidArgument("set: expected a struct".into()));
    };
    let names = names_of(ctx, sid)
        .ok_or_else(|| RtErr::InvalidArgument("set: value has no named fields".into()))?;
    let io = io(ctx);
    channel(io, &chan).map_err(RtErr::Custom)?;
    attach(io, &chan);
    let m = io.channels.borrow();
    let ch = m.get(&chan).expect("channel ensured above");
    let map = ch
        .doc
        .get_map("root")
        .ensure_mergeable_map(&key)
        .map_err(|e| RtErr::Custom(format!("share: `{key}` isn't a map slot: {e}")))?;
    write_fields(&map, &fields, &names)
}

/// `sh.field("x")`. One field's merged value, untyped. Falls back to
/// the template default, then null.
#[native]
#[effects(net)]
fn shared_field<'gc>(
    ctx: Ctx<'gc>,
    s: InstanceOf<'gc, Shared<anon::T<'gc>>>,
    name: String,
) -> RtResult<Option<anon::U<'gc>>> {
    let (chan, key, sid) = shared_parts(&s, "field")?;
    let io = io(ctx);
    channel(io, &chan).map_err(RtErr::Custom)?;
    io.note_read(&chan, "shared.field", Some(format!("{key}.{name}")))
        .map_err(RtErr::Custom)?;
    attach(io, &chan);
    let m = io.channels.borrow();
    let ch = m.get(&chan).expect("channel ensured above");
    if let Some(voc) = existing(ch, &key, |c| c.into_map().ok()).and_then(|h| h.get(&name)) {
        return loro_to_val(ctx, voc.get_deep_value()).map(|v| Some(anon::Anon(v)));
    }
    let defaults = shared_defaults(&s);
    Ok(names_of(ctx, sid)
        .and_then(|ns| ns.iter().position(|n| *n == name))
        .and_then(|i| defaults.get(i).copied())
        .map(anon::Anon))
}

/// `sh.field_set("x", v)`. Write one field without touching the rest.
#[native]
#[effects(net)]
fn shared_field_set<'gc>(
    ctx: Ctx<'gc>,
    s: InstanceOf<'gc, Shared<anon::T<'gc>>>,
    name: String,
    v: Val<'gc>,
) -> RtResult<()> {
    let (chan, key, _) = shared_parts(&s, "field_set")?;
    let lv = val_to_loro(v)?;
    let io = io(ctx);
    channel(io, &chan).map_err(RtErr::Custom)?;
    attach(io, &chan);
    let m = io.channels.borrow();
    let ch = m.get(&chan).expect("channel ensured above");
    ch.doc
        .get_map("root")
        .ensure_mergeable_map(&key)
        .and_then(|h| h.insert(&name, lv))
        .map_err(|e| RtErr::Custom(format!("share: field_set `{name}` failed: {e}")))
}

// ── Session-side fixture access ─────────────────────────────────────────
//
// Mirrors `session_feed`/`session_take_out` in `game.rs`: the host pumps
// frames between the page's wire lists and the fixture docs. The
// program never sees the transport.

/// Names of every open channel. The pump lists these pre-frame so a
/// channel opened *during* a frame only starts receiving next frame.
pub(crate) fn chan_names(vm: &lina::Vm) -> Vec<String> {
    vm.fixture::<ChanIo>()
        .channels
        .borrow()
        .keys()
        .cloned()
        .collect()
}

/// `(name, frame)` pairs emitted since the last take. Each frame is
/// `export(Updates { from: last watermark })`, so it merges into any
/// other copy of the doc. A channel with nothing new emits nothing.
pub(crate) fn take_chan_frames(vm: &lina::Vm) -> Result<Vec<(String, Vec<u8>)>, String> {
    let io = vm.fixture::<ChanIo>();
    let mut m = io.channels.borrow_mut();
    let mut out = Vec::new();
    for (name, ch) in m.iter_mut() {
        ch.doc.commit();
        let vv = ch.doc.oplog_vv();
        if vv == ch.exported {
            continue;
        }
        let bytes = ch
            .doc
            .export(ExportMode::updates(&ch.exported))
            .map_err(|e| format!("chan {name}: export failed: {e}"))?;
        io.note_sent(&ch.doc);
        ch.exported = vv;
        out.push((name.clone(), bytes));
    }
    Ok(out)
}

/// Feed wire frames into `name`'s inner doc, `import_batch` merges
/// them, so duplicates and reorder are both fine. Opens the doc lazily:
/// a frame may land before the program's own `open` ran. The imported
/// spans are folded into the export watermark so the next `take` never
/// echoes remote ops back onto the wire.
pub(crate) fn feed_chan_frames(
    vm: &lina::Vm,
    name: &str,
    frames: Vec<Vec<u8>>,
) -> Result<(), String> {
    vm.fixture::<ChanIo>().feed(name, frames)
}

/// Add a `chan` read hook on `vm`, fires inside every read op before
/// the doc answers (see [`ChanIo::note_read`]). The Hydro `non_det!`
/// hook pattern: the nondet decision a test takes manual control of is
/// *which remote writes this read observes*, and the hook resolves it
/// by [`ChanIo::feed`]ing frames at exactly this point. A delivery
/// schedule finer than the tick loop can express. Hooks compose: each
/// fires in install order.
pub(crate) fn add_read_hook(
    vm: &lina::Vm,
    hook: impl FnMut(&ChanIo, &ChanRead) -> Result<(), String> + 'static,
) {
    vm.fixture::<ChanIo>()
        .read_hooks
        .borrow_mut()
        .push(Box::new(hook));
}

/// Deterministic inner-doc peer ids. A sim harness calls this before
/// the program's first `chan::open`. 0 (the default) keeps random peers.
pub(crate) fn set_chan_seed(vm: &lina::Vm, seed: u64) {
    vm.fixture::<ChanIo>().seed.set(seed);
}

/// A full-snapshot export of `name`'s doc. Every op, not the delta
/// frames [`take_chan_frames`] emits. A sim harness queues these for a
/// late joiner or a post-drop resync (the vv-handshake the real
/// transport runs), and snapshots a crashed node's durable state before
/// reboot. `None` if the channel isn't open.
pub(crate) fn chan_snapshot(vm: &lina::Vm, name: &str) -> Option<Vec<u8>> {
    let io = vm.fixture::<ChanIo>();
    attach(&io, name);
    let m = io.channels.borrow();
    let ch = m.get(name)?;
    ch.doc.commit();
    ch.doc
        .export(ExportMode::Snapshot)
        .map_err(|e| format!("chan {name}: snapshot export failed: {e}"))
        .ok()
}

/// One channel's checkpoint payload: the full doc export plus the
/// watermarks `take_chan_frames`/`drain` compare against, and the peer
/// the doc ran under so a restore keeps `c.id()` stable.
struct ChannelSnap {
    /// `ExportMode::Snapshot` bytes, every op in the doc.
    export: Vec<u8>,
    /// The inner doc's peer id, `set_peer_id` must land before the
    /// first commit, so the restore builds a fresh doc under it.
    peer: PeerID,
    exported: VersionVector,
    drained: Frontiers,
}

/// All of a Vm's chan state — the piece of a program's world that isn't
/// in `vm.snapshot()` (inner docs live in the `ChanIo` fixture, not the
/// heap). `Game::snapshot`/`restore` carry it so a fuzz/rewind restore
/// also rewinds every channel's document and watermarks. Without it a
/// prefix-restored run keeps messages the queue has "un-delivered".
pub(crate) struct ChanSnap {
    /// `(name, snap)` pairs, the whole `channels` map.
    channels: Vec<(String, ChannelSnap)>,
    /// `ChanIo::reads`, the `ChanRead::ordinal` counter the
    /// pull-delivery hook keys parked deliveries on.
    reads: u64,
}

/// Capture `vm`'s channels. Every open doc as `ExportMode::Snapshot`
/// plus watermarks, and the read-ordinal. Read hooks and the peer seed
/// are harness state, not program state, they aren't part of the snap.
pub(crate) fn snap(vm: &lina::Vm) -> Result<ChanSnap, String> {
    let io = vm.fixture::<ChanIo>();
    let m = io.channels.borrow();
    let mut channels = Vec::with_capacity(m.len());
    for (name, ch) in m.iter() {
        attach(&io, name);
        ch.doc.commit();
        let export = ch
            .doc
            .export(ExportMode::Snapshot)
            .map_err(|e| format!("chan {name}: snapshot failed: {e}"))?;
        channels.push((
            name.clone(),
            ChannelSnap {
                export,
                peer: ch.doc.peer_id(),
                exported: ch.exported.clone(),
                drained: ch.drained.clone(),
            },
        ));
    }
    Ok(ChanSnap {
        channels,
        reads: io.reads.get(),
    })
}

/// Write a [`ChanSnap`] back. Rebuilds the `channels` map wholesale:
/// a channel opened since the snap disappears, and every restored doc
/// is a fresh detached `LoroDoc` that imported the snap's op span under
/// the recorded peer. Watermarks come back verbatim so the next
/// `take_chan_frames`/`drain` diffs exactly what the snapshot saw.
///
/// Except when ops under that peer past the snap already left this
/// node: writing again under it would reuse their ids with other
/// content, which every copy that saw them refuses ("every op id should
/// be unique"). Then the rewound run writes as a new peer (derived
/// from the old one, so a seeded sim stays deterministic) and `c.id()`
/// changes with it.
pub(crate) fn unsnap(vm: &lina::Vm, snap: &ChanSnap) -> Result<(), String> {
    let io = vm.fixture::<ChanIo>();
    let mut channels = HashMap::with_capacity(snap.channels.len());
    for (name, cs) in &snap.channels {
        let doc = LoroDoc::new();
        let _ = doc.set_peer_id(cs.peer);
        let root = doc.get_map("root").id();
        // Detached import, opLog-only append, same path `feed` takes.
        doc.detach();
        doc.import_batch(&[cs.export.clone()])
            .map_err(|e| format!("chan {name}: restore failed: {e}"))?;
        let sent = io.sent.borrow();
        let used = |p: PeerID| {
            let have = doc.oplog_vv().get(&p).copied().unwrap_or(0);
            sent.get(&p).is_some_and(|&hw| hw > have)
        };
        let mut peer = cs.peer;
        while used(peer) {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (peer, sent[&peer]).hash(&mut h);
            peer = h.finish() as PeerID;
        }
        if peer != cs.peer {
            doc.set_peer_id(peer)
                .map_err(|e| format!("chan {name}: restore re-peer failed: {e}"))?;
        }
        drop(sent);
        channels.insert(
            name.clone(),
            Channel {
                doc,
                exported: cs.exported.clone(),
                drained: cs.drained.clone(),
                root,
            },
        );
    }
    *io.channels.borrow_mut() = channels;
    io.reads.set(snap.reads);
    Ok(())
}

/// A checkpoint frame covering `frames`. The wire-list compaction
/// step. Every frame the list holds is fed to the inner doc first
/// (`import_batch` dedups, so already-merged frames are no-ops), then
/// the doc's full [`ExportMode::Snapshot`] is exported. By
/// construction the result spans every frame it replaces, so the page
/// may drop them from `chan:<name>`. Never `StateOnly`: a shallow
/// export can't re-export the prefix to a peer that missed it.
/// `None` when the channel isn't open. Without an authoritative doc
/// there is nothing to checkpoint from; the caller leaves the list.
pub(crate) fn chan_compact_frame(
    vm: &lina::Vm,
    name: &str,
    frames: Vec<Vec<u8>>,
) -> Option<Vec<u8>> {
    let io = vm.fixture::<ChanIo>();
    if !io.channels.borrow().contains_key(name) {
        return None;
    }
    io.feed(name, frames).ok()?;
    attach(&io, name);
    let m = io.channels.borrow();
    let ch = m.get(name)?;
    ch.doc.commit();
    let out = ch
        .doc
        .export(ExportMode::Snapshot)
        .map_err(|e| format!("chan {name}: compact export failed: {e}"))
        .ok();
    io.note_sent(&ch.doc);
    out
}

/// `name`'s inner-doc peer id, what `c.id()` returns inside the
/// program. `None` when the channel isn't open on this node.
pub(crate) fn chan_id(vm: &lina::Vm, name: &str) -> Option<i64> {
    let io = vm.fixture::<ChanIo>();
    let m = io.channels.borrow();
    Some(m.get(name)?.doc.peer_id() as i64)
}

/// `name`'s inner-doc version vector — everything this node's copy has
/// imported. A sim's resync reads a peer's vv to export *just* the ops
/// it's missing (the announce→`export_since` the real transport runs),
/// instead of always shipping a whole snapshot.
pub(crate) fn chan_vv(vm: &lina::Vm, name: &str) -> Option<VersionVector> {
    let io = vm.fixture::<ChanIo>();
    let m = io.channels.borrow();
    Some(m.get(name)?.doc.oplog_vv())
}

/// `export(updates)` covering every op `vv` doesn't name. The
/// incremental half of a resync. Importable by any copy of the doc;
/// ops `vv` knows are skipped. `None` when the channel isn't open.
pub(crate) fn chan_export_since(vm: &lina::Vm, name: &str, vv: &VersionVector) -> Option<Vec<u8>> {
    let io = vm.fixture::<ChanIo>();
    attach(&io, name);
    let m = io.channels.borrow();
    let ch = m.get(name)?;
    ch.doc.commit();
    ch.doc
        .export(ExportMode::updates(vv))
        .map_err(|e| format!("chan {name}: export-since failed: {e}"))
        .ok()
}

/// `name`'s merged state. The deep value of its root map. For
/// sim-harness convergence checks. `None` if the channel isn't open.
pub(crate) fn chan_state(vm: &lina::Vm, name: &str) -> Option<loro::LoroValue> {
    let io = vm.fixture::<ChanIo>();
    attach(&io, name);
    let m = io.channels.borrow();
    let ch = m.get(name)?;
    ch.doc.commit();
    Some(ch.doc.get_map("root").get_deep_value())
}

pub(crate) fn install<'gc>(api: &mut Api<'_, 'gc>) {
    api.add_adt::<Chan>();
    api.add_adt::<ChanText>();
    api.add_adt::<ChanList>();
    api.add_adt::<ChanMap>();
    api.add_adt::<ChanEvTy>();
    api.add_adt::<ChanKind>();
    let mut m = api.module("chan");
    m.add(open);
    api.add_method(set);
    api.add_method(get);
    api.add_method(id);
    api.add_method(members);
    api.add_method(keys);
    api.add_method(drain);
    api.add_method(changes);
    api.add_method_named("kind", ev_kind);
    api.add_method_named("tag", ev_tag);
    api.add_method_named("path", ev_path);
    api.add_method_named("was", ev_was);
    api.add_method_named("now", ev_now);
    api.add_method_named("index", ev_index);
    api.add_method_named("values", ev_values);
    api.add_method_named("count", ev_count);
    api.add_method_named("text", text);
    api.add_method_named("list", list);
    api.add_method_named("map", map);
    api.add_method_named("get", text_get);
    api.add_method_named("len", text_len);
    api.add_method_named("insert", text_insert);
    api.add_method_named("delete", text_delete);
    api.add_method_named("len", list_len);
    api.add_method_named("get", list_get);
    api.add_method_named("values", list_values);
    api.add_method_named("push", list_push);
    api.add_method_named("insert", list_insert);
    api.add_method_named("delete", list_delete);
    api.add_method_named("pop", list_pop);
    api.add_method_named("get", map_get);
    api.add_method_named("set", map_set);
    api.add_method_named("del", map_del);
    api.add_method_named("keys", map_keys);
    api.add_adt::<SharedTy>();
    api.add_method(share);
    api.add_method(view);
    api.add_method_named("get", shared_get);
    api.add_method_named("set", shared_set);
    api.add_method_named("field", shared_field);
    api.add_method_named("field_set", shared_field_set);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compile a program with std + the host library (which installs
    /// `chan`) and keep the raw Vm, tests can then drive the fixture
    /// directly, which makes each test a tiny delivery scheduler: the
    /// deterministic-sim shape by construction.
    fn compile(src: &str) -> lina::Vm {
        lina::vm::Vm::compile(src, |api| {
            crate::runtime::install(api, crate::runtime::Runtime::Game);
        })
        .expect("compile")
    }

    fn run(vm: &mut lina::Vm) {
        vm.run().expect("run");
    }

    /// Read `key` out of `name`'s inner doc, the "did it merge" probe.
    /// Attaches first: feeds leave docs detached (imports sit in the
    /// OpLog only), so a raw `get` would read the pre-import state,
    /// the same reason every state-touching native calls `attach`.
    fn peek(vm: &lina::Vm, name: &str, key: &str) -> Option<LoroValue> {
        let io = vm.fixture::<ChanIo>();
        attach(&io, name);
        let m = io.channels.borrow();
        let ch = m.get(name)?;
        ch.doc.get_map("root").get(key).map(|v| v.get_deep_value())
    }

    /// Move every pending frame `from` → `from`'s wire → `to`, like the
    /// wasm pump does per frame.
    fn pump(from: &lina::Vm, to: &lina::Vm) {
        for (name, frame) in take_chan_frames(from).expect("take") {
            feed_chan_frames(to, &name, vec![frame]).expect("feed");
        }
    }

    #[test]
    fn chan_frames_converge_across_vms() {
        let mut a = compile(r#"use chan; let l = chan::open("pong"); l.set("ball", [1.0, 2.0]);"#);
        let mut b = compile(r#"use chan; let l = chan::open("pong"); l.set("s2", 7);"#);
        run(&mut a);
        run(&mut b);
        pump(&a, &b);
        pump(&b, &a);
        assert_eq!(
            peek(&b, "pong", "ball"),
            Some(LoroValue::List(
                vec![LoroValue::Double(1.0), LoroValue::Double(2.0)].into()
            ))
        );
        assert_eq!(peek(&a, "pong", "s2"), Some(LoroValue::I64(7)));
        // Watermarks moved, a second take emits nothing.
        assert!(take_chan_frames(&a).unwrap().is_empty());
        assert!(take_chan_frames(&b).unwrap().is_empty());
    }

    /// The absent-read getters are honest `T?`: one `get` binding
    /// answers both `== null` and `== v`, an unconstrained return
    /// would pin to whichever comparison ran first.
    #[test]
    fn absent_reads_type_as_options() {
        let mut vm = compile(
            r#"use chan;
               let l = chan::open("p");
               let owner = l.map("seats").get("left");
               let same = owner == l.id();
               let free = owner == null;
               let x = l.get("x");
               l.set("first", if x == null { 0 } else { x! });
               l.set("second", l.get("y") ?? 5);
               let ls = l.list("xs");
               let tail = ls.pop() ?? 0;
               let at = ls.get(9) == null;"#,
        );
        run(&mut vm);
        assert_eq!(peek(&vm, "p", "first"), Some(LoroValue::I64(0)));
        assert_eq!(peek(&vm, "p", "second"), Some(LoroValue::I64(5)));
    }

    #[test]
    fn chan_duplicate_and_out_of_order_frames_converge() {
        let mut a = compile(r#"use chan; let l = chan::open("a"); l.set("x", 1);"#);
        run(&mut a);
        let first = take_chan_frames(&a).unwrap();
        // a keeps writing, the second take is a separate frame.
        let mut a2 = compile(r#"use chan; let l = chan::open("a"); l.set("y", 2);"#);
        run(&mut a2);
        let second = take_chan_frames(&a2).unwrap();
        let mut b = compile(r#"use chan; chan::open("a");"#);
        run(&mut b);
        // Reversed order plus a duplicate of the first frame, import
        // dedups, so both land fine.
        let frames: Vec<Vec<u8>> = second
            .iter()
            .map(|(_, f)| f.clone())
            .chain(first.iter().map(|(_, f)| f.clone()))
            .chain(first.iter().map(|(_, f)| f.clone()))
            .collect();
        feed_chan_frames(&b, "a", frames).unwrap();
        // b never saw a's doc seed frame for `x` (that's in `first`,
        // which arrived here), both keys present, merged by the inner
        // CRDT rather than by frame order.
        assert_eq!(peek(&b, "a", "x"), Some(LoroValue::I64(1)));
        assert_eq!(peek(&b, "a", "y"), Some(LoroValue::I64(2)));
    }

    #[test]
    fn chan_malformed_frame_errors_without_poisoning_the_doc() {
        let mut b = compile(r#"use chan; chan::open("pong");"#);
        run(&mut b);
        let err = feed_chan_frames(&b, "pong", vec![b"not a loro export".to_vec()]);
        assert!(err.is_err(), "bad bytes must error, got {err:?}");
        // The doc still works, a valid frame lands normally.
        let mut a = compile(r#"use chan; let l = chan::open("pong"); l.set("ok", true);"#);
        run(&mut a);
        pump(&a, &b);
        assert_eq!(peek(&b, "pong", "ok"), Some(LoroValue::Bool(true)));
    }

    #[test]
    fn chan_names_are_isolated() {
        let mut a = compile(r#"use chan; let l = chan::open("one"); l.set("k", 1);"#);
        let mut b = compile(r#"use chan; let l = chan::open("two"); l.set("k", 9);"#);
        run(&mut a);
        run(&mut b);
        pump(&a, &b);
        assert_eq!(peek(&b, "one", "k"), Some(LoroValue::I64(1)));
        assert_eq!(peek(&b, "two", "k"), Some(LoroValue::I64(9)));
        assert_eq!(peek(&b, "one", "missing"), None);
    }

    #[test]
    fn chan_drain_reports_keys_changed_since_last_call() {
        // `set` then `drain`: the watermark lands after `done`, so the
        // next drain must not echo it, only imported keys.
        let mut b =
            compile(r#"use chan; let l = chan::open("pong"); l.set("done", 1); l.drain();"#);
        run(&mut b);
        let mut a = compile(
            r#"use chan; let l = chan::open("pong"); l.set("ball", 1); l.set("score", 0);"#,
        );
        run(&mut a);
        pump(&a, &b);
        // The next `drain` on b diffs its watermark → now: exactly the
        // imported keys (its own writes were already drained above).
        let b_io = b.fixture::<ChanIo>();
        let m = b_io.channels.borrow();
        let ch = &m["pong"];
        let batch = ch.doc.diff(&ch.drained, &ch.doc.oplog_frontiers()).unwrap();
        let mut keys: Vec<String> = Vec::new();
        if let Some((_, Diff::Map(delta))) = batch.iter().find(|(id, _)| **id == ch.root) {
            keys.extend(delta.updated.keys().map(|k| k.to_string()));
        }
        keys.sort();
        assert_eq!(keys, ["ball", "score"]);
    }

    #[test]
    fn chan_containers_merge_across_vms() {
        let mut a = compile(
            r#"use chan;
               let l = chan::open("g");
               let t = l.text("chat");
               t.insert(0, "hi!");
               let xs = l.list("moves");
               xs.push("e4");
               xs.push("e5");
               let me = l.map("me");
               me.set("hp", 20);"#,
        );
        run(&mut a);
        let mut b = compile(r#"use chan; chan::open("g");"#);
        run(&mut b);
        pump(&a, &b);
        // Deep values merged, the containers live under their keys.
        assert_eq!(peek(&b, "g", "chat"), Some(LoroValue::String("hi!".into())));
        assert_eq!(
            peek(&b, "g", "moves"),
            Some(LoroValue::List(
                vec![
                    LoroValue::String("e4".into()),
                    LoroValue::String("e5".into())
                ]
                .into()
            ))
        );
        let LoroValue::Map(me) = peek(&b, "g", "me").unwrap() else {
            panic!("me should be a map");
        };
        assert_eq!(me.get("hp"), Some(&LoroValue::I64(20)));
    }

    /// Two peers lazily creating the same logical container must land
    /// on one mergeable container, not two colliding values on a key.
    #[test]
    fn chan_lazy_containers_converge_under_concurrent_create() {
        let mut a = compile(
            r#"use chan;
               let l = chan::open("g");
               l.text("doc").insert(0, "from-a ");
               l.list("moves").push("a-move");"#,
        );
        let mut b = compile(
            r#"use chan;
               let l = chan::open("g");
               l.text("doc").insert(0, "from-b ");
               l.list("moves").push("b-move");"#,
        );
        run(&mut a);
        run(&mut b);
        pump(&a, &b);
        pump(&b, &a);
        for v in [&a, &b] {
            let text = peek(v, "g", "doc").unwrap();
            let LoroValue::String(s) = &text else {
                panic!("doc should be text, got {text:?}");
            };
            assert!(
                s.contains("from-a") && s.contains("from-b"),
                "both inserts merged, got {s:?}"
            );
            let moves = peek(v, "g", "moves").unwrap();
            let LoroValue::List(xs) = &moves else {
                panic!("moves should be a list, got {moves:?}");
            };
            assert_eq!(xs.len(), 2, "both pushes merged, got {xs:?}");
        }
    }

    /// `changes()` surfaces the delta content `drain` flattens away:
    /// one event per *run*, paths into nested containers, `was`/`now`
    /// for map sets.
    #[test]
    fn chan_changes_reports_batched_runs() {
        let mut a = compile(
            r#"use chan;
               let l = chan::open("g");
               let xs = l.list("moves");
               for i in 0..500 { xs.push(i); }
               let me = l.map("me");
               me.set("hp", 20);
               l.drain();
               me.del("hp");
               l.set("probe", 1);"#,
        );
        run(&mut a);
        // The program can't easily assert mid-run, so drive the same
        // diff the native walks, then run a program that writes
        // `changes()` summaries back through `set` for us to peek.
        let io = a.fixture::<ChanIo>();
        let m = io.channels.borrow();
        let ch = &m["g"];
        let fwd = ch.doc.diff(&ch.drained, &ch.doc.oplog_frontiers()).unwrap();
        // Diff is state-net: set-then-del collapses to one absent-key
        // delta; `probe` is the only surviving set.
        let mut inserts = 0;
        let mut dels = 0;
        for (_, d) in fwd.iter() {
            if let Diff::Map(delta) = d {
                for (_, v) in &delta.updated {
                    match v {
                        Some(_) => inserts += 1,
                        None => dels += 1,
                    }
                }
            }
        }
        assert_eq!((inserts, dels), (1, 1), "set+del present, got {fwd:?}");
        drop(m);

        // Now the batched-run property through the actual native. The
        // first `push` also materializes the container, so the batch is
        // `set{moves: <list>}` + one run-length `list_insert`.
        let mut b = compile(
            r#"use chan;
               let l = chan::open("g");
               let xs = l.list("moves");
               for i in 0..500 { xs.push(i); }
               let evs = l.changes();
               l.set("nevs", evs.len());
               let ins = for e in evs { if e.tag() == 2 collect e; };
               let sets = for e in evs { if e.tag() == 0 collect e; };
               l.set("nins", ins.len());
               l.set("nsets", sets.len());
               l.set("size", ins[0].values().len());
               l.set("at", ins[0].index());
               l.set("spath", sets[0].path());
               let knames = for e in evs collect match e.kind() {
                   ChanKind::Set => "set",
                   ChanKind::ListInsert => "ins",
                   _ => "?",
               };
               l.set("knames", knames);"#,
        );
        run(&mut b);
        // 500 pushes = ONE run-length insert event carrying 500 values.
        assert_eq!(peek(&b, "g", "nevs"), Some(LoroValue::I64(2)));
        assert_eq!(peek(&b, "g", "nins"), Some(LoroValue::I64(1)));
        assert_eq!(peek(&b, "g", "nsets"), Some(LoroValue::I64(1)));
        assert_eq!(peek(&b, "g", "size"), Some(LoroValue::I64(500)));
        assert_eq!(peek(&b, "g", "at"), Some(LoroValue::I64(0)));
        assert_eq!(
            peek(&b, "g", "spath"),
            Some(LoroValue::List(
                vec![LoroValue::String("moves".into())].into()
            ))
        );
        // `kind()` returns a real enum, this match ran inside mimas.
        assert_eq!(
            peek(&b, "g", "knames"),
            Some(LoroValue::List(
                vec![
                    LoroValue::String("set".into()),
                    LoroValue::String("ins".into()),
                ]
                .into()
            ))
        );
    }

    /// was/now pairs on a nested map key, the backward diff supplies
    /// `was` without any checkout.
    #[test]
    fn chan_changes_map_events_carry_was_and_now() {
        let mut a = compile(
            r#"use chan;
               let l = chan::open("g");
               l.map("me").set("hp", 20);
               l.drain();
               l.map("me").set("hp", 10);
               let evs = l.changes();
               l.set("nevs", evs.len());
               let e = evs[0];
               l.set("kind", match e.kind() { ChanKind::Set => "set", _ => "?" });
               l.set("path", e.path());
               l.set("was", e.was());
               l.set("now", e.now());"#,
        );
        run(&mut a);
        assert_eq!(peek(&a, "g", "nevs"), Some(LoroValue::I64(1)));
        assert_eq!(peek(&a, "g", "kind"), Some(LoroValue::String("set".into())));
        assert_eq!(
            peek(&a, "g", "path"),
            Some(LoroValue::List(
                vec![
                    LoroValue::String("me".into()),
                    LoroValue::String("hp".into())
                ]
                .into()
            ))
        );
        assert_eq!(peek(&a, "g", "was"), Some(LoroValue::I64(20)));
        assert_eq!(peek(&a, "g", "now"), Some(LoroValue::I64(10)));
    }

    /// Text edits surface as ranged insert/delete events, not chars.
    #[test]
    fn chan_changes_text_events_are_ranged() {
        let mut a = compile(
            r#"use chan;
               let l = chan::open("g");
               let t = l.text("chat");
               t.insert(0, "hello world");
               l.drain();
               t.insert(5, " cruel");
               let ins = l.changes();
               t.delete(0, 2);
               let del = l.changes();
               l.set("nins", ins.len());
               l.set("ndel", del.len());
               l.set("ins", ins[0].now());
               l.set("at", ins[0].index());
               l.set("n", del[0].count());"#,
        );
        run(&mut a);
        assert_eq!(peek(&a, "g", "nins"), Some(LoroValue::I64(1)));
        assert_eq!(peek(&a, "g", "ndel"), Some(LoroValue::I64(1)));
        assert_eq!(
            peek(&a, "g", "ins"),
            Some(LoroValue::String(" cruel".into()))
        );
        assert_eq!(peek(&a, "g", "at"), Some(LoroValue::I64(5)));
        assert_eq!(peek(&a, "g", "n"), Some(LoroValue::I64(2)));
    }

    /// `share` projects a struct's named fields into a mergeable map,
    /// typed reads come back through `get()`, and a peer's raw map
    /// writes show up in the same struct.
    #[test]
    fn chan_share_projects_struct_fields() {
        let mut a = compile(
            r#"use chan;
               struct Pos { x: float, y: float }
               let l = chan::open("g");
               let ball = l.share("ball", Pos { x = 1.0, y = 2.0 });
               ball.field_set("x", 3.0);
               let p = ball.get();
               l.set("px", p.x);
               l.set("py", p.y);
               l.set("fx", ball.field("x"));"#,
        );
        run(&mut a);
        // The shared map carries the projected fields.
        let LoroValue::Map(m) = peek(&a, "g", "ball").unwrap() else {
            panic!("ball should be a map");
        };
        assert_eq!(m.get("x"), Some(&LoroValue::Double(3.0)));
        assert_eq!(m.get("y"), Some(&LoroValue::Double(2.0)));
        // Typed read-back: get() rebuilt a Pos.
        assert_eq!(peek(&a, "g", "px"), Some(LoroValue::Double(3.0)));
        assert_eq!(peek(&a, "g", "py"), Some(LoroValue::Double(2.0)));
        assert_eq!(peek(&a, "g", "fx"), Some(LoroValue::Double(3.0)));
    }

    /// The projection is bidirectional: a peer writing the map's fields
    /// through `map("ball").set` shows up inside `ball.get()`.
    #[test]
    fn chan_share_merges_peer_field_writes() {
        let mut a = compile(
            r#"use chan;
               struct Pos { x: float, y: float }
               let l = chan::open("g");
               let ball = l.share("ball", Pos { x = 1.0, y = 2.0 });"#,
        );
        let mut b = compile(
            r#"use chan;
               let l = chan::open("g");
               l.map("ball").set("y", 9.0);"#,
        );
        run(&mut a);
        run(&mut b);
        pump(&a, &b);
        pump(&b, &a);
        // `x` is unchallenged, 1.0 on both. `y` is a concurrent
        // collision (a's 2.0 vs b's 9.0), LWW picks one winner, and
        // the assertion that matters is both docs agreeing on which.
        for vm in [&a, &b] {
            let LoroValue::Map(m) = peek(vm, "g", "ball").unwrap() else {
                panic!("ball should be a map");
            };
            assert_eq!(m.get("x"), Some(&LoroValue::Double(1.0)));
        }
        let io = a.fixture::<ChanIo>();
        let ay = {
            let ch = io.channels.borrow();
            ch["g"].doc.get_map("root").get("ball").unwrap()
        };
        let io = b.fixture::<ChanIo>();
        let by = {
            let ch = io.channels.borrow();
            ch["g"].doc.get_map("root").get("ball").unwrap()
        };
        assert_eq!(ay.get_deep_value(), by.get_deep_value());
    }

    /// `set` skips unchanged fields, a write touches only the keys
    /// that moved, verified at the diff level.
    #[test]
    fn chan_share_set_is_incremental() {
        let mut a = compile(
            r#"use chan;
               struct Pos { x: float, y: float }
               let l = chan::open("g");
               let ball = l.share("ball", Pos { x = 1.0, y = 2.0 });
               ball.set(Pos { x = 1.0, y = 5.0 });"#,
        );
        run(&mut a);
        let m = peek(&a, "g", "ball").unwrap();
        let LoroValue::Map(mm) = m else { panic!() };
        assert_eq!(mm.get("x"), Some(&LoroValue::Double(1.0)));
        assert_eq!(mm.get("y"), Some(&LoroValue::Double(5.0)));

        // Now the incrementality claim, directly: write x=1.0 (same) +
        // y=9.0 (changed), the diff must name only `y`.
        let io = a.fixture::<ChanIo>();
        let m = io.channels.borrow();
        let ch = &m["g"];
        let map = existing(ch, "ball", |c| c.into_map().ok()).unwrap();
        let from = ch.doc.oplog_frontiers();
        write_fields(
            &map,
            &[Val::Float(1.0), Val::Float(9.0)],
            &["x".to_string(), "y".to_string()],
        )
        .unwrap();
        let batch = ch.doc.diff(&from, &ch.doc.oplog_frontiers()).unwrap();
        let mut touched: Vec<(bool, String)> = Vec::new();
        for (cid, diff) in batch.iter() {
            if let Diff::Map(d) = diff {
                touched.extend(d.updated.keys().map(|k| (*cid != ch.root, k.to_string())));
            }
        }
        assert_eq!(touched, [(true, "y".to_string())]);
    }

    /// Deep edits report their top-level key through `drain`, a peer's
    /// text append shows up as "chat", not an invisible no-op.
    #[test]
    fn chan_drain_reports_deep_root_keys() {
        let mut a = compile(r#"use chan; let l = chan::open("g"); l.text("chat").insert(0, "x");"#);
        run(&mut a);
        let mut b = compile(r#"use chan; let l = chan::open("g"); l.drain();"#);
        run(&mut b);
        pump(&a, &b);
        let io = b.fixture::<ChanIo>();
        // Imported ops are OpLog-only until attach, the same materialize
        // the `drain` native performs before resolving container paths.
        attach(&io, "g");
        let m = io.channels.borrow();
        let ch = &m["g"];
        let batch = ch.doc.diff(&ch.drained, &ch.doc.oplog_frontiers()).unwrap();
        let mut keys = Vec::new();
        for (cid, _) in batch.iter() {
            if *cid != ch.root {
                if let Some(k) = root_key(&ch.doc, cid) {
                    keys.push(k);
                }
            }
        }
        assert_eq!(keys, ["chat"]);
    }

    #[test]
    fn chan_seeded_peers_are_deterministic() {
        let src = r#"use chan; let l = chan::open("pong"); l.set("x", 1);"#;
        let mut s1 = compile(src);
        let mut s2 = compile(src);
        set_chan_seed(&s1, 42);
        set_chan_seed(&s2, 42);
        run(&mut s1);
        run(&mut s2);
        let f1 = take_chan_frames(&s1).unwrap();
        let f2 = take_chan_frames(&s2).unwrap();
        assert_eq!(f1.len(), 1);
        assert_eq!(f1, f2, "same seed + same ops → identical oplog");
    }

    /// `members()` is the sorted set of peers whose ops the doc has
    /// seen, self included even before a write, remote peers only once
    /// their frames merge.
    #[test]
    fn chan_members_lists_writers_sorted() {
        let mut a = compile(r#"use chan; let l = chan::open("p"); l.set("a", 1);"#);
        let mut b = compile(
            r#"use chan;
               let l = chan::open("p");
               let ms = l.members();
               l.set("n", ms.len());
               for m in ms { l.set(f"m{m}", m); }"#,
        );
        set_chan_seed(&a, 7);
        set_chan_seed(&b, 3);
        run(&mut a);
        // b hasn't heard from anyone, just itself.
        run(&mut b);
        assert_eq!(peek(&b, "p", "n"), Some(LoroValue::I64(1)));
        pump(&a, &b);
        // Re-run b's membership probe by hand: the merged doc now knows
        // a's peer id, and the sorted list is stable across nodes.
        let peers_b: Vec<i64> = {
            let io = b.fixture::<ChanIo>();
            let m = io.channels.borrow();
            let doc = &m["p"].doc;
            let mut v: Vec<i64> = doc.oplog_vv().iter().map(|(&p, _)| p as i64).collect();
            let me = doc.peer_id() as i64;
            if !v.contains(&me) {
                v.push(me);
            }
            v.sort_unstable();
            v
        };
        let peers_a: Vec<i64> = {
            let io = a.fixture::<ChanIo>();
            let m = io.channels.borrow();
            let doc = &m["p"].doc;
            doc.oplog_vv().iter().map(|(&p, _)| p as i64).collect()
        };
        // b sees [a, b] sorted; a's writers ⊂ b's members.
        assert_eq!(peers_b.len(), 2);
        assert_eq!(peers_b[0], peers_a[0]);
        assert_ne!(peers_b[0], peers_b[1]);
    }

    /// The read hook fires *inside* the op, before the doc answers: a
    /// frame fed there is observed by that exact `get`, an interleaving
    /// no tick-level scheduler can express.
    #[test]
    fn chan_read_hook_delivers_inside_the_read() {
        let mut a = compile(r#"use chan; let l = chan::open("p"); l.set("x", 42);"#);
        run(&mut a);
        let frames: Vec<Vec<u8>> = take_chan_frames(&a)
            .unwrap()
            .into_iter()
            .filter(|(n, _)| n == "p")
            .map(|(_, f)| f)
            .collect();
        assert_eq!(frames.len(), 1);

        let mut b = compile(
            r#"use chan;
               let l = chan::open("p");
               l.set("ks", l.keys().len());
               let x = l.get("x");
               l.set("first", if x == null { 0 } else { x! });
               let y = l.get("y");
               l.set("y", if y == null { 0 } else { y! });"#,
        );
        let staged = std::rc::Rc::new(std::cell::RefCell::new(frames));
        let sites = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let sites2 = std::rc::Rc::clone(&sites);
        add_read_hook(&b, move |io, site| {
            sites2
                .borrow_mut()
                .push((site.op, site.key.clone(), site.ordinal));
            // Deliver only when the program reaches for "x", reads of
            // other keys and earlier ops observe the empty doc.
            if site.op == "get" && site.key.as_deref() == Some("x") {
                for f in staged.borrow_mut().drain(..) {
                    io.feed("p", vec![f])?;
                }
            }
            Ok(())
        });
        run(&mut b);
        // `keys()` fired the hook first (ordinal 1, no key) and saw an
        // empty doc; `get("x")` fed the frame mid-call and saw 42.
        let log = sites.borrow();
        assert_eq!(
            log.as_slice(),
            &[
                ("keys", None, 1),
                ("get", Some("x".to_string()), 2),
                ("get", Some("y".to_string()), 3),
            ]
        );
        drop(log);
        assert_eq!(peek(&b, "p", "ks"), Some(LoroValue::I64(0)));
        assert_eq!(peek(&b, "p", "first"), Some(LoroValue::I64(42)));
        assert_eq!(peek(&b, "p", "y"), Some(LoroValue::I64(0)));
    }

    /// A hook that returns `Err` faults the read, the scripted-failure
    /// form of the lever (unrelated reads still run).
    #[test]
    fn chan_read_hook_can_fault_a_specific_read() {
        let mut vm = compile(
            r#"use chan;
               let l = chan::open("p");
               l.set("a", 1);
               l.get("x");
               l.set("b", 2);"#,
        );
        add_read_hook(&vm, |_, site| {
            if site.op == "get" && site.key.as_deref() == Some("x") {
                return Err("simulated read fault".into());
            }
            Ok(())
        });
        let err = vm.run().unwrap_err();
        assert!(format!("{err:?}").contains("simulated read fault"));
        assert_eq!(peek(&vm, "p", "a"), Some(LoroValue::I64(1)));
        assert_eq!(peek(&vm, "p", "b"), None);
    }

    /// Every random op draws the one per-Vm stream, seeding the fixture
    /// replays the whole sequence (`shuffle`/`choose` included); an
    /// unseeded Vm still draws entropy.
    #[test]
    fn chan_seeded_rng_replays_all_ops() {
        let src = r#"use chan;
            let l = chan::open("r");
            l.set("f", float::random(1.0));
            l.set("i", int::random(6));
            l.set("b", bool::random());
            let xs = [1, 2, 3, 4, 5, 6];
            xs.shuffle();
            l.set("deck", xs);
            l.set("pick", [10, 20, 30].choose() ?? 0);"#;
        let draw_all = |seed: u64| {
            let mut vm = compile(src);
            vm.fixture::<lina::vm::fixtures::Rng>().seed(seed);
            run(&mut vm);
            chan_state(&vm, "r")
        };
        assert_eq!(draw_all(9), draw_all(9));
        assert_ne!(draw_all(9), draw_all(10));
    }

    /// The seeded VM stream is `mrt`'s xorshift64*, an interpreter
    /// seeded `s` draws the same units as a transpiled run seeded `s`,
    /// so differentials can compare streams natively instead of
    /// replaying values through a table-lookup patch.
    #[test]
    fn chan_seeded_rng_matches_mrt_stream() {
        crate::mrt::seed_random(9);
        let native: Vec<f64> = (0..3).map(|_| crate::mrt::random(1.0)).collect();
        let mut vm = compile(
            r#"use chan;
               let l = chan::open("r");
               for i in 0..3 { l.set(f"d{i}", float::random(1.0)); }"#,
        );
        vm.fixture::<lina::vm::fixtures::Rng>().seed(9);
        run(&mut vm);
        for (i, want) in native.iter().enumerate() {
            assert_eq!(
                peek(&vm, "r", &format!("d{i}")),
                Some(LoroValue::Double(*want)),
                "draw {i} should match mrt's stream"
            );
        }
    }

    /// `Rng::script` replaces the value at the next draw positions
    /// only, the seeded stream still advances, so untouched draws
    /// replay at identical indices.
    #[test]
    fn chan_rng_script_replaces_specific_draws() {
        let src = r#"use chan;
            let l = chan::open("r");
            for i in 0..3 { l.set(f"d{i}", float::random(1.0)); }"#;
        let mut plain = compile(src);
        vm_seed(&plain, 9);
        run(&mut plain);
        let mut scripted = compile(src);
        vm_seed(&scripted, 9);
        // The first draw reads exactly 0.5; draws 2 and 3 see the same
        // stream values `plain` saw at those positions.
        scripted.fixture::<lina::vm::fixtures::Rng>().script([0.5]);
        run(&mut scripted);
        assert_eq!(peek(&scripted, "r", "d0"), Some(LoroValue::Double(0.5)));
        assert_eq!(peek(&scripted, "r", "d1"), peek(&plain, "r", "d1"));
        assert_eq!(peek(&scripted, "r", "d2"), peek(&plain, "r", "d2"));
        assert_ne!(peek(&scripted, "r", "d0"), peek(&plain, "r", "d0"));
    }

    /// `chan_compact_frame` folds a wire list into one frame that
    /// provably covers everything it replaces: the frames are imported
    /// first (even ones the doc never saw), then a full snapshot goes
    /// out. A fresh doc fed only the checkpoint holds the whole state.
    #[test]
    fn chan_compact_frame_covers_the_whole_list() {
        let mut a = compile(r#"use chan; let l = chan::open("p"); l.set("a", 1);"#);
        run(&mut a);
        let mut a2 = compile(r#"use chan; let l = chan::open("p"); l.set("b", 2);"#);
        run(&mut a2);
        let mut a3 = compile(r#"use chan; let l = chan::open("p"); l.set("c", 3);"#);
        run(&mut a3);
        // Three separate emits, as if three ticks' worth of frames.
        let frames: Vec<Vec<u8>> = [
            take_chan_frames(&a),
            take_chan_frames(&a2),
            take_chan_frames(&a3),
        ]
        .into_iter()
        .flat_map(|fs| fs.unwrap().into_iter().map(|(_, f)| f))
        .collect();
        assert_eq!(frames.len(), 3);
        // A compacting node that only imported the first two still
        // checkpoints all three, feed-then-snapshot.
        let mut b = compile(r#"use chan; chan::open("p");"#);
        run(&mut b);
        feed_chan_frames(&b, "p", frames[..2].to_vec()).unwrap();
        let snap = chan_compact_frame(&b, "p", frames.clone()).expect("channel open");
        // A fresh doc fed only the checkpoint has every key.
        let mut c = compile(r#"use chan; chan::open("p");"#);
        run(&mut c);
        feed_chan_frames(&c, "p", vec![snap.clone()]).unwrap();
        for k in ["a", "b", "c"] {
            assert!(peek(&c, "p", k).is_some(), "checkpoint lost {k}");
        }
        // The checkpoint also satisfies a mid-sync doc, b itself.
        assert_eq!(chan_state(&b, "p"), chan_state(&c, "p"));
        // An unopened channel yields no checkpoint, nothing to attest.
        let mut d = compile(r#"use chan; chan::open("q");"#);
        run(&mut d);
        assert!(chan_compact_frame(&d, "p", frames).is_none());
    }

    /// Channel count is capped, a loop minting fresh names can't grow
    /// the map (and a Loro doc per name) without bound.
    #[test]
    fn chan_open_beyond_cap_errors() {
        let mut vm = compile(&format!(
            r#"use chan; for i in 0..{} {{ chan::open(f"c{{i}}"); }}"#,
            MAX_CHANNELS + 1
        ));
        let e = vm.run().expect_err("the cap-th open must fail");
        assert!(
            format!("{e}").contains("channels max"),
            "expected the channels cap, got {e}"
        );
    }

    /// `set` of a value nested past MAX_LORO_DEPTH fails instead of
    /// recursing the doc converter into a stack overflow.
    #[test]
    fn chan_set_rejects_too_deep_values() {
        // Each level is a fresh binding, `v_i = [v_{i-1}]`, because a
        // loop-carried wrap would change the variable's type.
        let mut prog = String::from("use chan; let l = chan::open(\"p\"); let v0 = [0];");
        for i in 1..=MAX_LORO_DEPTH + 2 {
            prog += &format!(" let v{i} = [v{}];", i - 1);
        }
        prog += &format!(" l.set(\"k\", v{});", MAX_LORO_DEPTH + 2);
        let mut vm = compile(&prog);
        let e = vm.run().expect_err("an over-deep set must fail");
        assert!(
            format!("{e}").contains("deeper"),
            "expected the depth guard, got {e}"
        );
    }

    /// `set` of a value with more than MAX_LORO_NODES total nodes fails
    ///, a 100k-element array is cheap to build but the doc conversion
    /// must not go quadratic-or-worse on it.
    #[test]
    fn chan_set_rejects_oversized_values() {
        let mut vm = compile(&format!(
            "use chan; let l = chan::open(\"p\"); let v = []; for i in 0..{} {{ v.push(i); }} l.set(\"k\", v);",
            MAX_LORO_NODES + 1
        ));
        let e = vm.run().expect_err("an oversized set must fail");
        assert!(
            format!("{e}").contains("nodes"),
            "expected the node budget, got {e}"
        );
    }

    /// Reads defend too, a doc that somehow holds an over-deep value
    /// (a synced peer wrote it, or a future loro version allowed it)
    /// errors the `get` instead of recursing the value converter.
    #[test]
    fn chan_get_rejects_too_deep_doc_values() {
        let deep =
            (0..MAX_LORO_DEPTH + 2).fold(LoroValue::I64(1), |v, _| LoroValue::List(vec![v].into()));
        let mut vm = compile(r#"use chan; let l = chan::open("p"); l.get("k");"#);
        {
            let io = vm.fixture::<ChanIo>();
            channel(&io, "p").expect("open");
            attach(&io, "p");
            let m = io.channels.borrow();
            m.get("p")
                .unwrap()
                .doc
                .get_map("root")
                .insert("k", deep)
                .expect("insert");
        }
        let e = vm.run().expect_err("reading an over-deep value must fail");
        assert!(
            format!("{e}").contains("deeper"),
            "expected the depth guard, got {e}"
        );
    }

    fn vm_seed(vm: &lina::Vm, seed: u64) {
        vm.fixture::<lina::vm::fixtures::Rng>().seed(seed);
    }
}
