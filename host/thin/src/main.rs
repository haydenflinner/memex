//! literate-thin — a headless Nina client.
#![recursion_limit = "256"]
//!
//! One process joins a keeper library over iroh exactly the way the
//! browser client does (docs/network.md), syncs person/index/page
//! rosters and their sealed Loro logs, keeps the pages open as plain
//! `literate_page::Page` docs — no renderer — and serves the app's
//! `/agent/issue` ops surface (`host/web/src/app/agentops.ts`) so
//! `tools/memex-society/driver.lina` can point at it with `BOT_BRIDGE`
//! unchanged. Ops that need pixels (`see`, `view`, `game_*`, …)
//! answer an honest "no eyes" error or, when `--eyes <bridge-url>`
//! is given, proxy to a real browser tab's bridge.
//!
//! Layout: [`Core`] is the shared session state, one tokio Mutex so
//! ops stay serial like the app's single command queue. The link task
//! owns the keeper conn; reads pump on a dedicated loop (a mid-frame
//! read is never cancelled, see AGENTS.md). Persistence is one JSON
//! file — device secret, person, keycard, roster ops, sealed logs and
//! doc saves — a `--state` path the caller owns.

mod carry;
mod docs;
#[cfg(test)]
mod dst;
mod flow;
mod httpd;
mod importhtml;
mod importpdf;
mod invite;
mod importurl;
mod memory;
mod mesh;
mod note_picture;
mod ophelp;
mod ops;
mod peer;
#[cfg(unix)]
mod request_webhook;
#[cfg(unix)]
mod request_outbox;
mod screen;
mod spans;
mod sqlite;
mod stalls;
mod tablestore;
mod webhook;
mod widgets;

use literate_keeper::proto::{
    self, b64, encode_bounded, read_frame, unb64, write_frame, Frame, Who, ALPN,
};
use literate_page::Page;
use literate_seal_wasm::keyring::{Keyring, Opened};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{broadcast, mpsc, oneshot, Mutex};

/// `host/web` protocol version sent in `hi`.
const PROTO_V: u32 = 5;
/// `frameparts.ts`/`hub.ts` write framing: 768 KiB plaintext slices
/// under `[1][u16le parts][u16le index][8-byte id]`.
const PART: usize = 768 * 1024;
/// Parts a write sends at full speed; past them each waits `PACE_MS`
/// (hub.ts `PACE_FREE`), under the keeper's 64 MiB and 600 puts a minute.
const PACE_FREE: usize = 64;
const PACE_MS: u64 = 1_100;
const HEAD: usize = 13;
/// Ask deadlines, `hub.ts` ASK_MS / PUT_MS.
const ASK_MS: u64 = 15_000;
/// A blob read can be a big parted serve; give it longer than an ask.
const BLOB_MS: u64 = 120_000;
const PUT_MS: u64 = 30_000;
/// Serve-stall bound: a sub that brings no `!more` chunk this long is
/// treated as failed for the waiting op.
const SERVE_MS: u64 = 30_000;
/// A sealed log kept per sub is capped — long-running bots would grow
/// it otherwise; the persisted `save` + `known` carry state forward.
const LOG_CAP: usize = 8192;
/// `persist` flushes a dirty doc's `save_doc` at most this often — the
/// snapshot may trail the wire; a crash replays the gap from `logs`.
const SAVE_MIN_GAP_S: u64 = 30;
/// `persist` spends at most this long on deferred `save_doc`s — the
/// flush runs under the core mutex on the frame-read path.
const SAVE_FLUSH_MS: u64 = 250;
/// Deferred doc saves wait until no agent op has run for this long. A
/// full `save_doc` of a page holding a 10 MB attachment took 3.6 to 5.8 s
/// under the core mutex (debug build, capture-latency devlog), so a save
/// on the op path stalled every write and the read after it.
const SAVE_IDLE_MS: u64 = 3_000;

/// One background writer for state files. `persist` swaps the newest
/// `Persisted` into the slot and returns; the thread serializes,
/// writes and renames off the read path. A snapshot queued behind a
/// write is superseded by the next — state writes only need the tail.
struct PersistSlot {
    slot: std::sync::Mutex<Option<(Persisted, std::path::PathBuf)>>,
    cv: std::sync::Condvar,
}

static PERSIST_SLOT: std::sync::OnceLock<&'static PersistSlot> = std::sync::OnceLock::new();

fn persist_enqueue(st: Persisted, path: std::path::PathBuf) {
    // Tests write in place. A crash in the sync harness (`dst.rs`) then
    // reloads exactly what the last `persist` held, and two tests never
    // share the one slot (a second test's snapshot used to supersede
    // the first's before the thread wrote it).
    #[cfg(test)]
    {
        if path.as_os_str().is_empty() {
            return;
        }
        if let Ok(js) = serde_json::to_vec(&st) {
            let tmp = path.with_extension("tmp");
            if std::fs::write(&tmp, &js).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
        return;
    }
    #[allow(unreachable_code)]
    let ps = PERSIST_SLOT.get_or_init(|| {
        let ps: &'static PersistSlot = Box::leak(Box::new(PersistSlot {
            slot: std::sync::Mutex::new(None),
            cv: std::sync::Condvar::new(),
        }));
        std::thread::Builder::new()
            .name("thin-persist".into())
            .spawn(move || {
                let mut guard = ps.slot.lock().unwrap();
                loop {
                    let job = loop {
                        if let Some(j) = guard.take() {
                            break j;
                        }
                        guard = ps.cv.wait(guard).unwrap();
                    };
                    drop(guard);
                    let (st, path) = job;
                    if let Ok(js) = serde_json::to_vec(&st) {
                        let tmp = path.with_extension("tmp");
                        if std::fs::write(&tmp, &js).is_ok() {
                            let _ = std::fs::rename(&tmp, &path);
                        }
                    }
                    guard = ps.slot.lock().unwrap();
                }
            })
            .expect("spawn thin-persist");
        ps
    });
    *ps.slot.lock().unwrap() = Some((st, path));
    ps.cv.notify_one();
}

/// `Pos` — where a sub stands in a roster's sealed log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pos {
    pub at: u64,
    pub gen: u64,
}

impl Pos {
    /// The earlier of two positions. Positions of two generations do
    /// not compare (a ban purge renumbered the log): the start stands
    /// for both, so the next serve replays from the base.
    pub fn min(self, o: Pos) -> Pos {
        if self.gen != o.gen {
            Pos::default()
        } else if self.at <= o.at {
            self
        } else {
            o
        }
    }
}

/// `tip`/`pos` wire form: `u64le(at) ‖ u64le(gen) ‖ u64le(serve)`, b64.
pub fn tip_b64(at: u64, gen: u64, serve: u64) -> String {
    let mut u = [0u8; 24];
    u[0..8].copy_from_slice(&at.to_le_bytes());
    u[8..16].copy_from_slice(&gen.to_le_bytes());
    u[16..24].copy_from_slice(&serve.to_le_bytes());
    b64(&u)
}

pub fn pos_of_tip(tip: &str) -> Option<(u64, u64, u64)> {
    let u = unb64(tip).ok()?;
    if u.len() < 24 {
        return None;
    }
    let g = |o: usize| u64::from_le_bytes(u[o..o + 8].try_into().unwrap());
    Some((g(0), g(8), g(16)))
}

/// `[u32 LE len][blob]` concatenated — a `chunk`'s `bytes`.
pub fn unframe_blobs(buf: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + 4 <= buf.len() {
        let len = u32::from_le_bytes(buf[off..off + 4].try_into().unwrap()) as usize;
        off += 4;
        if off + len > buf.len() {
            break;
        }
        out.push(buf[off..off + len].to_vec());
        off += len;
    }
    out
}

/// `hub.ts` `frameParts`: split `delta` into parts under
/// `[1][u16le n][u16le i][8-byte id][slice]`; each part is sealed
/// separately and rides its own `put`.
///
/// The 8-byte write id is a hash of the delta, not a random draw: a
/// retry of the same delta seals the same plaintext, so its envelopes
/// carry the same content id and the keeper dedups the parts that
/// already landed instead of storing orphans (audit finding 4).
pub fn frame_parts(delta: &[u8]) -> Vec<Vec<u8>> {
    use sha2::Digest;
    let n = (delta.len() / PART + usize::from(delta.len() % PART != 0)).max(1);
    let mut id = [0u8; 8];
    id.copy_from_slice(&sha2::Sha256::digest(delta)[..8]);
    (0..n)
        .map(|i| {
            let slice = &delta[i * PART..delta.len().min((i + 1) * PART)];
            let mut u = Vec::with_capacity(HEAD + slice.len());
            u.push(1u8);
            u.extend_from_slice(&(n as u16).to_le_bytes());
            u.extend_from_slice(&(i as u16).to_le_bytes());
            u.extend_from_slice(&id);
            u.extend_from_slice(slice);
            u
        })
        .collect()
}

/// The head id of a sealed envelope, hex: what `wrote`/`deny` echo.
pub fn env_id(env: &[u8]) -> String {
    literate_seal::envelope::id_of(env)
        .map(|i| literate_seal::hex_lower(&i))
        .unwrap_or_default()
}

fn rand32() -> [u8; 32] {
    literate_seal::identity::IdentityKey::generate().seed_bytes()
}

/// Milliseconds since the epoch — the `at` stamps meta keys and soc
/// envelope data carry.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// social.ts `LOCAL_PREFIX` — a thread's doc binds `thread-<roster>`
/// on every body, thin or browser.
pub fn thread_local(roster: &str) -> String {
    format!("thread-{roster}")
}

pub fn rand_hex(bytes: usize) -> String {
    literate_seal::hex_lower(&rand32()[..bytes])
}

/// Ops the host's `known` vv claims over this doc's applied ops —
/// the per-peer gap summed. `ahead`'s mirror: writes the sealed log
/// holds that never applied here (refused, parked, or never served).
pub fn behind_of(page: &mut Page, known: &[u8]) -> u64 {
    let Some(kv) = Page::vv_from_bytes(known) else {
        return 0;
    };
    let mine = page.oplog_vv();
    kv.iter()
        .map(|(p, c)| (*c - mine.get(p).copied().unwrap_or(0)).max(0) as u64)
        .sum()
}

/// A fully assembled inbound write: `pt` is the plaintext delta,
/// `who` the envelope's verified fields.
#[derive(Debug)]
pub struct Write {
    pub pt: Vec<u8>,
    pub person: String,
    pub device: String,
    pub peers: Vec<u64>,
    pub admin: bool,
}

/// Parts of a multi-part inbound write, joined by its 8-byte id.
/// `from` is the log position before the chunk that brought its first
/// part: a save holds there until the write joins.
#[derive(Default)]
pub struct Asm {
    from: Pos,
    n: usize,
    got: HashMap<usize, Vec<u8>>,
    person: String,
    device: String,
    peers: Vec<u64>,
    admin: bool,
}

/// One roster's sealed-log subscription state (`hub.ts` `Sub`), plus
/// `known`: the version vector the host is known to hold, what
/// `export_own_since` diffs against (`session.ts` `known`/`learn`).
pub struct Sub {
    pub serve: u64,
    pub pos: Pos,
    pub first_done: bool,
    /// Held envelopes, b64 in memory — `persist` shares the Arcs
    /// instead of re-encoding every entry under the core mutex.
    pub log: Vec<Arc<String>>,
    /// Envelopes waiting for a roster this keyring lacks, each with the
    /// log position before the chunk that brought it.
    pub stash: Vec<(Vec<u8>, Pos)>,
    pub parts: HashMap<u64, Asm>,
    pub known: Vec<u8>,
    /// `known` at the last `heal_behind` resub — the heal retries only
    /// when the wire teaches us new ops, so a doc parked on missing
    /// deps doesn't re-run the replay on every `self sync`.
    pub healed: Vec<u8>,
    /// Last `heal_behind` attempt — whole-log work, so it is capped at
    /// one run a minute even while `known` keeps advancing on ops that
    /// cannot heal the gap.
    pub last_heal: std::time::Instant,
}

impl Sub {
    /// The position a save may claim: `pos`, held back to the start of
    /// the first chunk that left an envelope only in memory, stashed or
    /// half-joined. A restart replays from there, so a crash loses
    /// nothing the position passed (audit finding 3).
    // r[impl sync.pos.safe]
    pub fn safe_pos(&self) -> Pos {
        let mut p = self.pos;
        for (_, from) in &self.stash {
            p = p.min(*from);
        }
        for a in self.parts.values() {
            p = p.min(a.from);
        }
        p
    }

    fn new(serve: u64, pos: Pos, known: Vec<u8>) -> Self {
        Self {
            serve,
            pos,
            first_done: false,
            log: Vec::new(),
            stash: Vec::new(),
            parts: HashMap::new(),
            known,
            healed: Vec::new(),
            last_heal: std::time::Instant::now(),
        }
    }
}

/// An open page: the CRDT doc plus its shelf binding (`session.ts`
/// `track` local↔roster).
pub struct Doc {
    pub page: Page,
    pub local: String,
    pub roster: String,
    pub name: String,
}

/// P-032: a live projection binding — this doc declared `project` on
/// `upstream` and refolds on each of its `changed` events. Live state
/// only: the declaration itself is `meta.proj.upstream` inside the doc,
/// so a restart re-arms from the restored `save`, not from here.
pub struct Projection {
    /// Upstream roster the fold reads.
    pub upstream: String,
    /// The name the declaration resolved (`@owner/name` or an id), for
    /// receipts and errors.
    pub upstream_name: String,
    /// The upstream pos the last fold write was stamped with.
    pub as_of: Option<Pos>,
    /// The last fold's error (kept while the binding retries on the
    /// next `changed`), cleared on a clean write.
    pub error: Option<String>,
}

/// A plaintext that starts with this byte is a loss record, not a
/// part-framed delta (`[1]…`): `[2]` then JSON `{"t":"lost","peers":
/// [{"peer","from"}],"why","at"}`. Readers before it ignore it (the
/// browser joins only `[1]`; an older thin's import refuses it).
pub const LOSS: u8 = 2;

/// One accepted loss on a page (`sync.lost`): `peer`'s operations from
/// counter `from` on are gone for good. `by` is the admin person whose
/// sealed record said so, `at` when, `why` the reason it gave.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct LossRec {
    pub peer: String,
    pub from: i32,
    #[serde(default)]
    pub by: String,
    #[serde(default)]
    pub at: u64,
    #[serde(default)]
    pub why: String,
}

/// Persisted state — the `nina:device`/`nina:person`/`nina:keycard`
/// secret-store keys, roster op replays, sub logs and doc saves, as
/// one JSON file under `--state`.
#[derive(Default, Serialize, Deserialize)]
pub struct Persisted {
    #[serde(default)]
    pub device_secret: String,
    #[serde(default)]
    pub person: Option<String>,
    #[serde(default)]
    pub keycard: Option<String>,
    /// Our person view's index roster id (the carry doc's roster).
    #[serde(default)]
    pub index: Option<String>,
    #[serde(default)]
    pub handle: Option<String>,
    /// `page.ts` `tabNonce`: 16 bytes hex; persists so peers this
    /// device authored under stay claimable across restarts.
    #[serde(default)]
    pub tab_nonce: String,
    /// peer (decimal) → nonce hex, `nonceOf`'s store.
    #[serde(default)]
    pub nonces: BTreeMap<String, String>,
    /// roster id → the ops applied so far (replay on boot).
    #[serde(default)]
    pub rosters: BTreeMap<String, Vec<Value>>,
    /// roster id → head seq we hold.
    #[serde(default)]
    pub seqs: BTreeMap<String, u64>,
    /// roster id → sealed envelopes seen, for `export_since` rebuilds.
    #[serde(default)]
    pub logs: BTreeMap<String, Vec<Arc<String>>>,
    /// roster id → `{at, gen}` log position.
    #[serde(default)]
    pub poss: BTreeMap<String, Pos>,
    /// roster id → vv bytes (b64) the host is known to have.
    #[serde(default)]
    pub knowns: BTreeMap<String, String>,
    /// roster id → peers seen in other devices' writes (`foreign`).
    #[serde(default)]
    pub foreign: BTreeMap<String, Vec<String>>,
    /// local → doc binding + last `save()` snapshot (b64).
    #[serde(default)]
    pub docs: BTreeMap<String, DocState>,
    /// Chat thread records — social.ts's `t.<roster>` manifest entries:
    /// which rosters are dm/group/party threads and who else is in them.
    #[serde(default)]
    pub threads: BTreeMap<String, ThreadRec>,
    #[serde(default)]
    pub current: Option<String>,
    /// Docs with writes the keeper has not acked yet: local id → why the
    /// last push failed. Saved, so a restart (every deploy) keeps
    /// retrying them. Every receipt naming one says `synced: false` with
    /// that reason; `retry_unsynced` pushes them until the keeper acks.
    /// Before 2026-11-20 this was an in-memory set that was written and
    /// never read: a write whose push timed out answered `ok: true` and
    /// waited, unsent, for the next write to its page.
    #[serde(default)]
    pub unsynced: BTreeMap<String, String>,
    /// Roster ids born while the link was down (🚪/one-page-one-link):
    /// the genesis op applied locally, `st.rosters` holds it, and every
    /// relink resends it until a `rosterok` acks the roster.
    #[serde(default)]
    pub pending_births: BTreeSet<String>,
    /// roster id → accepted losses, from admin loss records in its log.
    #[serde(default)]
    pub lost: BTreeMap<String, Vec<LossRec>>,
}

/// One chat thread as social.ts keeps it (`put("t.<roster>", …)`).
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ThreadRec {
    /// "dm" | "group" | "party"
    pub kind: String,
    #[serde(default)]
    pub with: Vec<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub at: u64,
    #[serde(default)]
    pub left: bool,
    /// `rd.<roster>` — where reading stopped (`messages {markRead}`).
    #[serde(default)]
    pub read_at: u64,
}

/// A `soc` envelope that arrived before the roster it was sealed
/// under — the same "ops outrun roster" race `pending_ops` covers for
/// roster frames. Retried on every successful roster apply.
pub struct PendingSoc {
    pub social: String,
    pub env: String,
    pub from: String,
    pub at: u64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct DocState {
    pub roster: String,
    #[serde(default)]
    pub name: String,
    /// `Page::save()` bytes, b64 — '' for a never-saved blank doc.
    #[serde(default)]
    pub save: Arc<String>,
}

/// What an `ask` waits on. Roster appends pair on `rosterok`/`deny` by
/// roster id; `put`s on `wrote`/`deny` by page and the envelope's head
/// id (hex) when the keeper echoes it; tagged asks on the answer frame
/// itself.
struct Asks {
    roster: HashMap<String, VecDeque<(Vec<Value>, oneshot::Sender<Result<u64, String>>)>>,
    write: HashMap<String, VecDeque<(String, oneshot::Sender<Result<(u64, u64), String>>)>>,
    /// Name records by `person/name`, with the page each one names.
    name: HashMap<String, VecDeque<(String, oneshot::Sender<Result<(), String>>)>>,
    handle: HashMap<String, VecDeque<oneshot::Sender<Result<(), String>>>>,
    tag: HashMap<String, oneshot::Sender<Value>>,
    /// `getblob` answers by the id asked for: the `part` strings seen so
    /// far of a split blob, and who waits on it.
    blob: HashMap<String, BlobAsk>,
}

/// One outstanding `getblob`: a split answer's parts as they arrive, and
/// the waiters that resolve with the whole bytes (or None on `noblob`).
#[derive(Default)]
struct BlobAsk {
    parts: Vec<Option<String>>,
    waiters: Vec<oneshot::Sender<Option<Vec<u8>>>>,
}

/// Waiters that resume when a roster lands (apply succeeded or the
/// host reported it `missing`).
type RosterWaits = HashMap<String, Vec<oneshot::Sender<bool>>>;
/// Waiters for a sub's first complete serve (`!more` seen).
type ServeWaits = HashMap<String, Vec<oneshot::Sender<bool>>>;

pub struct Core {
    pub path: PathBuf,
    pub kr: Keyring,
    pub st: Persisted,
    /// Our person id (`kr.person()`), mirrored for the op layer.
    pub person: Option<String>,
    /// `who` fields for `hi` and `peers`'s self line.
    pub who: Who,
    pub host_id: String,
    /// Rosters whose ops the keyring has actually applied (a `need`'d
    /// apply leaves `st.rosters` ahead of the keyring).
    pub applied: BTreeSet<String>,
    /// Ops stashed against a roster the keyring still needs.
    pub pending_ops: HashMap<String, Vec<Value>>,
    pub watching: BTreeSet<String>,
    /// Newly-watched ids not yet sent — `flush_watches` batches them
    /// into one `Watch` frame. A sync cascade can `need` hundreds of
    /// rosters; one frame each trips the keeper's rate cap and the
    /// drop re-triggers the whole serve on relink — a livelock.
    pub watch_pending: BTreeSet<String>,
    pub subs: HashMap<String, Sub>,
    /// roster → peers other devices introduced (admin push filter).
    pub foreign: HashMap<String, BTreeSet<u64>>,
    /// roster → minting peer → person, learned from each env's
    /// verified claims (`o.peers` are peers the signing device can
    /// prove). The merge dedup's author table (foreman/P-013).
    pub peer_people: HashMap<String, HashMap<u64, String>>,
    pub docs: HashMap<String, Doc>,
    pub by_roster: HashMap<String, String>,
    /// P-032 live projection bindings, local → [`Projection`]. Armed by
    /// the `project` op, re-armed at load from each doc's
    /// `meta.proj.upstream`, disarmed by `project {detach}`/`forget`.
    pub projections: HashMap<String, Projection>,
    /// Names seen through `lookup`/`names` for `@handle/name` reads —
    /// `library-<roster>` locals mirror `libraryLocalId`.
    pub resolved: HashMap<String, String>,
    link: Option<mpsc::UnboundedSender<Vec<u8>>>,
    pub link_up: bool,
    /// When the current link came up; `None` while down. A link-down
    /// event says how long the link lived.
    pub link_since: Option<std::time::Instant>,
    /// When the last keeper frame arrived, on any link. Health reports
    /// its age, and the silence watchdog redials when it grows stale.
    pub last_frame: Option<std::time::Instant>,
    /// Why the link last dropped, and when. Kept after the link comes
    /// back, so health can say what happened.
    pub last_down: Option<(String, std::time::Instant)>,
    /// Set by the silence watchdog before it closes the conn, so the
    /// link-down reason names the silence, not the close it caused.
    pub close_why: Option<String>,
    pub host_person: String,
    pub host_name: String,
    /// The host's hi said it is a devnet: publishing defaults to
    /// public-read there, and to members-only anywhere else.
    pub host_devnet: bool,
    /// `--reach <roster>` (🔒/open-door layer 0): this body opens only
    /// pages whose roster that society roster reaches. `None`: no limit.
    pub reach: Option<String>,
    serve_seq: u64,
    tag_seq: u64,
    asks: Asks,
    roster_waits: RosterWaits,
    serve_waits: ServeWaits,
    /// The op stream's event bus, `/agent/watch` tails it.
    pub events: broadcast::Sender<Value>,
    /// The body's append-only memory log. `None` only in tests or when
    /// the sidecar database could not open; memory ops then refuse aloud.
    pub memory: Option<Arc<memory::Memory>>,
    /// Card ids the last write touched (thin `focus` stands on).
    pub last_card: Option<String>,
    /// 🚪/one-page-one-link item 4a: `cur()` fired for the in-flight
    /// op — the receipt gets `deprecated:"current"` (issue() reads and
    /// clears it). In-memory only; a leak only over-marks one receipt.
    pub implicit_current: bool,
    /// `orphan-relay` posts waiting for the sync pass to seal —
    /// `on_post` cannot await, so it queues them here.
    pub orel_in: Vec<Value>,
    /// (roster, peer-set) already offered, and when — the offer pass
    /// skips a repeat until the cooldown has passed.
    pub orel_sent: std::collections::HashMap<String, std::time::Instant>,
    /// Inbound posts, oldest first — `inbox` reads them, `on_post`
    /// buffers them from live `post` frames and `posts` replays.
    /// In-memory only: a restart replays from `Inbox{since:0}` anyway.
    pub inbox: Vec<Value>,
    /// `soc` envelopes waiting on a roster — `flush_soc` retries on
    /// apply, like `pending_ops` for roster frames.
    pub pending_soc: Vec<PendingSoc>,
    /// Parked import ranges per local, for `self sync`'s `forked`
    /// verdict (🔗/orphan-relay).
    pub stalls: stalls::Stalls,
    /// Locals whose Page changed since their `st.docs` snapshot —
    /// `persist` flushes them with `save_doc`. Deferring the save
    /// keeps a catch-up import from paying a full doc serialize per
    /// envelope.
    save_deferred: BTreeSet<String>,
    /// When each local last had `save_doc` exported — bounds per-doc
    /// re-export rate during a dirty storm (a doc's snapshot may trail
    /// the wire; a crash replays the gap from the persisted `logs`).
    doc_saved: HashMap<String, std::time::Instant>,
    /// Last `persist()` — `on_chunk` throttles on this; a catch-up
    /// stream otherwise pays a full-state encode per frame.
    last_persist: std::cell::Cell<std::time::Instant>,
    /// When the last agent op started (`ops::issue`). Deferred doc saves
    /// flush only once this is `SAVE_IDLE_MS` old.
    pub(crate) last_op: std::time::Instant,
}

impl Core {
    pub fn emit(&self, ev: Value) {
        if let Some(mem) = &self.memory {
            // A note's watch-row carries only a 280-character preview.
            // `on_post` writes the full plaintext to memory itself, so the
            // preview is not a second lossy copy of the same event.
            if ev.get("type").and_then(Value::as_str) != Some("note") {
                let name = ev
                    .get("type")
                    .and_then(Value::as_str)
                    .or_else(|| ev.get("kind").and_then(Value::as_str))
                    .unwrap_or("event");
                if let Err(e) = mem.append("core", name, ev.clone()) {
                    eprintln!("memory: core event not appended: {e}");
                }
            }
        }
        let _ = self.events.send(ev);
    }

    pub fn device(&self) -> String {
        self.kr.device_id()
    }

    /// Send one frame over the live link; false when unlinked (asks
    /// then never resolve — callers race a link drop).
    /// The link as health reports it. `link` is `down`, `hydrating`
    /// (up less than HYDRATE_S and some doc still behind what the keeper
    /// holds) or `up`. `frame_age_ms` is the time since any keeper frame;
    /// `down_reason` is the last drop's reason, kept after a relink.
    /// The behind scan runs only inside the hydrate window, so a health
    /// poll on a settled body stays cheap.
    // r[impl link.health.report]
    pub fn link_report(&mut self) -> Value {
        let frame_age_ms = self.last_frame.map(|t| t.elapsed().as_millis() as u64);
        let (down_reason, down_age_s) = match &self.last_down {
            Some((why, at)) => (Some(why.clone()), Some(at.elapsed().as_secs())),
            None => (None, None),
        };
        let up_s = self.link_since.map(|t| t.elapsed().as_secs());
        let mut behind_docs = None;
        let link = if !self.link_up {
            "down"
        } else if up_s.is_some_and(|s| s < HYDRATE_S) {
            let Core { docs, subs, .. } = self;
            let mut n = 0;
            for d in docs.values_mut() {
                let known = subs
                    .get(&d.roster)
                    .map(|s| s.known.clone())
                    .unwrap_or_default();
                if behind_of(&mut d.page, &known) > 0 {
                    n += 1;
                }
            }
            behind_docs = Some(n);
            if n > 0 {
                "hydrating"
            } else {
                "up"
            }
        } else {
            "up"
        };
        json!({
            "link": link,
            "up_s": up_s,
            "frame_age_ms": frame_age_ms,
            "down_reason": down_reason,
            "down_age_s": down_age_s,
            "behind_docs": behind_docs,
        })
    }

    pub fn send(&mut self, f: &Frame) -> Result<(), String> {
        let body = encode_bounded(f).map_err(|e| e.to_string())?;
        tracing::debug!("send: {:.200}", format!("{f:?}"));
        match &self.link {
            Some(tx) => tx.send(body).map_err(|_| "link closed".into()),
            // r[impl link.refuse]
            None => Err(match &self.last_down {
                Some((why, at)) => format!("link down: {why} ({}s ago)", at.elapsed().as_secs()),
                None => "link down: not linked yet".into(),
            }),
        }
    }

    fn mk_tag(&mut self) -> String {
        self.tag_seq += 1;
        format!("th-{:x}", self.tag_seq)
    }

    // ── rosters ────────────────────────────────────────────────────

    /// `watch` ids at the seqs we hold (empty = genesis).
    fn send_watch(&mut self, ids: &[String]) {
        if ids.is_empty() || !self.link_up {
            return;
        }
        let mut from = BTreeMap::new();
        for id in ids {
            // The watermark is the ops we actually hold, not the highest
            // ack'd seq — a `rosterok` can move `seqs` for an op that
            // never reached `st.rosters`, and asking "from seq N" then
            // silences the replay that rebuilds the keyring.
            let held = self.st.rosters.get(id).map(|v| v.len()).unwrap_or(0);
            if held > 0 {
                from.insert(id.clone(), held as u64 - 1);
            }
        }
        let _ = self.send(&Frame::Watch {
            ids: ids.to_vec(),
            from,
        });
    }

    /// Keep `id` watched, now and across relinks. Queues the wire
    /// watch; `flush_watches` sends it. Callers that await a serve for
    /// the id must flush first — no later frame may arrive to do it.
    pub fn watch(&mut self, id: &str) {
        if self.watching.insert(id.to_string()) {
            self.watch_pending.insert(id.to_string());
        }
    }

    /// Send every queued watch as one `Watch` frame.
    pub fn flush_watches(&mut self) {
        if self.watch_pending.is_empty() {
            return;
        }
        let ids: Vec<String> = std::mem::take(&mut self.watch_pending)
            .into_iter()
            .collect();
        self.send_watch(&ids);
    }

    /// Apply roster ops like `hub.onRosterFrame`: into the keyring,
    /// parking `need`'d ops against the roster they name. The persist
    /// mirror is the keyring's own op list (`persistRoster` writes
    /// `ops_from(id, 0)`), not the frame — the same op can arrive from
    /// an echo and from our own `rosterok` path.
    fn apply_ops(&mut self, id: &str, ops: &[Value]) -> Result<u64, String> {
        let js = Value::Array(ops.to_vec()).to_string();
        let seq = self.kr.apply(id, &js).map_err(|e| e)?;
        self.applied.insert(id.to_string());
        if let Ok(all) = self.kr.ops_from(id, 0) {
            if let Ok(v) = serde_json::from_str::<Vec<Value>>(&all) {
                self.st.rosters.insert(id.to_string(), v);
            }
        }
        self.st.seqs.insert(id.to_string(), seq);
        // Roster state just advanced — parked `soc` envelopes (and any
        // doc writes they were waiting on) may now open.
        self.flush_soc();
        Ok(seq)
    }

    /// `need <hexid>` parses an apply error into the roster to fetch.
    fn need_of(err: &str) -> Option<String> {
        let rest = err.strip_prefix("need ")?.trim();
        (!rest.is_empty()).then(|| rest.to_string())
    }

    /// Apply everything in `pending_ops` whose needs may now be met;
    /// loops until no progress (`apply` order matters, ops chain).
    fn flush_pending(&mut self) {
        for _ in 0..8 {
            let mut moved = false;
            let keys: Vec<String> = self.pending_ops.keys().cloned().collect();
            for k in keys {
                let ops = match self.pending_ops.get(&k) {
                    Some(o) if !o.is_empty() => o.clone(),
                    _ => {
                        self.pending_ops.remove(&k);
                        continue;
                    }
                };
                match self.apply_ops(&k, &ops) {
                    Ok(_) => {
                        self.pending_ops.remove(&k);
                        moved = true;
                        self.wake_roster(&k, true);
                        if self.person.as_deref() == Some(k.as_str()) {
                            self.on_own_roster();
                        }
                    }
                    Err(e) => {
                        if let Some(need) = Self::need_of(&e) {
                            self.watch(&need);
                        }
                    }
                }
            }
            if !moved {
                return;
            }
        }
    }

    fn wake_roster(&mut self, id: &str, ok: bool) {
        if let Some(ws) = self.roster_waits.remove(id) {
            for w in ws {
                let _ = w.send(ok);
            }
        }
    }

    /// Our own roster moved: the index id it names may be new.
    fn on_own_roster(&mut self) {
        let Some(p) = self.person.clone() else { return };
        let Ok(raw) = self.kr.view(&p) else { return };
        let Ok(v) = serde_json::from_str::<Value>(&raw) else {
            return;
        };
        if let Some(ix) = v.get("index").and_then(Value::as_str).map(str::to_string) {
            if self.st.index.as_deref() != Some(ix.as_str()) {
                self.st.index = Some(ix.clone());
                self.persist();
            }
            self.watch(&ix);
        }
    }

    fn on_roster_frame(&mut self, id: String, ops: Vec<Value>, missing: bool) {
        if missing {
            self.wake_roster(&id, false);
            self.emit(json!({"kind":"roster","id":id,"missing":true}));
            return;
        }
        match self.apply_ops(&id, &ops) {
            Ok(seq) => {
                self.wake_roster(&id, true);
                if self.person.as_deref() == Some(id.as_str()) {
                    self.on_own_roster();
                }
                self.emit(json!({"kind":"roster","id":id,"seq":seq}));
                self.flush_pending();
                self.retry_stashed();
            }
            Err(e) => {
                if let Some(need) = Self::need_of(&e) {
                    self.pending_ops.entry(id).or_default().extend(ops);
                    self.watch(&need);
                } else {
                    self.wake_roster(&id, false);
                    self.emit(json!({"kind":"roster","id":id,"error":e}));
                }
            }
        }
        self.persist();
    }

    /// Wait until the keyring knows `id` (`watch` first). Resolves
    /// `true` when ops applied, `false` on `missing`/drop.
    pub async fn roster_known(core: &Arc<Mutex<Core>>, id: &str) -> bool {
        let rx = {
            let mut c = core.lock().await;
            if c.kr.has(id) {
                return true;
            }
            let (tx, rx) = oneshot::channel();
            c.roster_waits.entry(id.to_string()).or_default().push(tx);
            c.watch(id);
            c.flush_watches();
            rx
        };
        matches!(
            tokio::time::timeout(std::time::Duration::from_millis(ASK_MS), rx).await,
            Ok(Ok(ok)) if ok
        )
    }

    /// Resolves once our copy of roster `id` reaches seq `at_least`: the
    /// read watermark (`hub.ts` `rosterAtLeast`). A keeper answer
    /// stamped at a roster seq is weighed only against a copy at least
    /// that fresh. Watching the roster is how its missing ops arrive.
    // r[impl wire.read-watermark]
    pub async fn roster_at_least(core: &Arc<Mutex<Core>>, id: &str, at_least: u64) -> bool {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(ASK_MS);
        loop {
            let rx = {
                let mut c = core.lock().await;
                if c.kr.has(id) && c.kr.seq(id).is_some_and(|s| s >= at_least) {
                    return true;
                }
                let (tx, rx) = oneshot::channel();
                c.roster_waits.entry(id.to_string()).or_default().push(tx);
                c.watch(id);
                c.flush_watches();
                rx
            };
            match tokio::time::timeout_at(deadline, rx).await {
                Ok(Ok(true)) => continue,
                _ => {
                    let c = core.lock().await;
                    return c.kr.has(id) && c.kr.seq(id).is_some_and(|s| s >= at_least);
                }
            }
        }
    }

    /// The person holding `handle`, from the keeper's `lookup` answer,
    /// but only when the record checks out against that person's
    /// roster at the answer's watermark. The keeper is a relay: a
    /// record it made up or altered fails the signature check.
    // r[impl sync.names.verified]
    pub async fn verified_holder(core: &Arc<Mutex<Core>>, handle: &str) -> Result<String, String> {
        let v = Self::lookup(core, vec![handle.to_string()], vec![]).await?;
        let rec = v
            .get("recs")
            .and_then(Value::as_array)
            .and_then(|rs| {
                rs.iter().find(|r| {
                    r.get("handle").and_then(Value::as_str) == Some(handle)
                        && !r.get("released").and_then(Value::as_bool).unwrap_or(false)
                })
            })
            .cloned()
            .ok_or_else(|| format!("no handle '@{handle}'"))?;
        let person = rec
            .get("person")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("no handle '@{handle}'"))?
            .to_string();
        let at = v.get("rseqs").and_then(|m| m.get(&person)).and_then(Value::as_u64).unwrap_or(0);
        if !Self::roster_at_least(core, &person, at).await {
            return Err(format!("@{handle}: their roster has not reached seq {at} here yet; try again"));
        }
        let c = core.lock().await;
        if !c.kr.check_handle(&rec.to_string()) {
            return Err(format!("@{handle}: the keeper's record does not check out against their roster — not used"));
        }
        Ok(person)
    }

    /// `person`'s published name records that check out against their
    /// roster at the answer's watermark; released names are dropped.
    // r[impl sync.names.verified]
    pub async fn verified_names(core: &Arc<Mutex<Core>>, person: &str) -> Result<Vec<Value>, String> {
        let v = Self::names(core, person).await?;
        let recs: Vec<Value> = v.get("recs").and_then(Value::as_array).cloned().unwrap_or_default();
        let at = v.get("rseq").and_then(Value::as_u64).unwrap_or(0);
        if !Self::roster_at_least(core, person, at).await {
            return Err(format!("{person:.8}: their roster has not reached seq {at} here yet; try again"));
        }
        let c = core.lock().await;
        let ok: Vec<bool> = serde_json::from_str(&c.kr.check_names(&Value::Array(recs.clone()).to_string())).unwrap_or_default();
        Ok(recs
            .into_iter()
            .zip(ok)
            .filter(|(r, ok)| *ok && r.get("page").and_then(Value::as_str).is_some_and(|p| !p.is_empty()))
            .map(|(r, _)| r)
            .collect())
    }

    /// `hub.appendWith`: send `ops` as `{t:'roster'}` and await
    /// `rosterok`. The op's own `roster` field routes it.
    pub async fn append(core: &Arc<Mutex<Core>>, ops: Vec<Value>) -> Result<u64, String> {
        let id = ops
            .first()
            .and_then(|o| o.get("roster"))
            .and_then(Value::as_str)
            .ok_or("op has no roster")?
            .to_string();
        let ops: Vec<proto::Op> = ops
            .into_iter()
            .map(|o| serde_json::from_value(o).map_err(|e| e.to_string()))
            .collect::<Result<_, _>>()?;
        // `rosterok` applies these ops locally — the host fans a roster
        // frame to watchers but the sender never sees its own echo, so
        // like `onRosterOk` we land them ourselves (`kr.apply` dedupes).
        let own: Vec<Value> = ops
            .iter()
            .map(|o| serde_json::to_value(o).unwrap_or_default())
            .collect();
        let rx = {
            let mut c = core.lock().await;
            let (tx, rx) = oneshot::channel();
            c.asks
                .roster
                .entry(id.clone())
                .or_default()
                .push_back((own, tx));
            if let Err(e) = c.send(&Frame::Roster {
                id: id.clone(),
                ops,
                more: None,
                missing: None,
                wipe: None,
                capability: None,
                push: false,
            }) {
                if let Some(q) = c.asks.roster.get_mut(&id) {
                    q.pop_front();
                }
                return Err(e);
            }
            rx
        };
        match tokio::time::timeout(std::time::Duration::from_millis(ASK_MS), rx).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err("ask dropped".into()),
            Err(_) => Err("roster ask timed out".into()),
        }
    }

    /// `appendWith` for one op: `build` makes the op JSON the keyring
    /// minted (it signs against roster state it already holds).
    pub async fn append_with<F>(core: &Arc<Mutex<Core>>, build: F) -> Result<u64, String>
    where
        F: FnOnce(&mut Core) -> Result<Value, String>,
    {
        let op = {
            let mut c = core.lock().await;
            build(&mut c)?
        };
        Self::append(core, vec![op]).await
    }

    // ── subs / sealed log ─────────────────────────────────────────

    /// `sub` a roster's log; resolves `true` when the first complete
    /// serve lands (`!more`), `false` on deny/timeout.
    pub async fn serve(core: &Arc<Mutex<Core>>, roster: &str) -> bool {
        let rx = {
            let mut c = core.lock().await;
            let (tx, rx) = oneshot::channel();
            c.serve_waits
                .entry(roster.to_string())
                .or_default()
                .push(tx);
            c.resub(roster);
            rx
        };
        matches!(tokio::time::timeout(std::time::Duration::from_millis(SERVE_MS), rx).await, Ok(Ok(ok)) if ok)
    }

    /// Send `sub` for `roster` at its stored position (a fresh serve
    /// id per ask, matching `sendSub` on relink).
    fn resub(&mut self, roster: &str) {
        self.serve_seq += 1;
        let serve = self.serve_seq;
        let sub = self
            .subs
            .entry(roster.to_string())
            .or_insert_with(|| Sub::new(serve, Pos::default(), Vec::new()));
        sub.serve = serve;
        let pos = sub.pos;
        let tip = tip_b64(pos.at, pos.gen, serve);
        let _ = self.send(&Frame::Sub {
            key: roster.to_string(),
            tip,
            link: None,
        });
    }

    /// Bounded catch-up for a doc whose `behind` won't drain: replay
    /// the held sealed log through the live import path (dedup makes
    /// resends safe, parked deps get another chance), then — if the
    /// doc still lags — resub from the log's start so the keeper
    /// re-serves what the cap dropped or the first serve never
    /// fetched. Returns true when a resub was asked for.
    pub fn heal_behind(&mut self, local: &str, roster: &str) -> bool {
        let (envs, pos, first_done, known) = self
            .subs
            .get(roster)
            .map(|s| {
                (
                    s.log
                        .iter()
                        .filter_map(|e| unb64(e).ok())
                        .collect::<Vec<_>>(),
                    s.pos,
                    s.first_done,
                    s.known.clone(),
                )
            })
            .unwrap_or_default();
        // A resub or first serve already in flight is bringing the
        // gap down on its own.
        if pos == Pos::default() && !envs.is_empty() {
            return false;
        }
        // The wire taught us nothing since the last resub — replaying
        // the same envs re-emits the same stalls and changes nothing.
        if !known.is_empty() && self.subs.get(roster).is_some_and(|s| s.healed == known) {
            return false;
        }
        // Rate-limit the whole heal. Both halves are whole-log work —
        // the replay re-imports up to LOG_CAP envelopes and the resub
        // re-serves them — and a doc parked on deps the log does not
        // carry stays `behind` no matter how often it retries, while
        // `known` keeps advancing on unrelated ops and re-arming the
        // attempt every `self sync`. Once a minute keeps the retry
        // honest; before this it looped and held the bridge at 100%.
        if self
            .subs
            .get(roster)
            .is_some_and(|s| s.last_heal.elapsed() < std::time::Duration::from_secs(60))
        {
            return false;
        }
        if let Some(s) = self.subs.get_mut(roster) {
            s.last_heal = std::time::Instant::now();
        }
        if !envs.is_empty() {
            self.import_envs(roster, envs, Pos::default());
            self.persist();
        }
        let still = match self.docs.get_mut(local) {
            Some(d) => behind_of(&mut d.page, &known) > 0,
            None => false,
        };
        if !still || !first_done {
            return false;
        }
        if let Some(s) = self.subs.get_mut(roster) {
            s.healed = known;
            s.pos = Pos::default();
        }
        self.resub(roster);
        true
    }

    fn on_chunk(&mut self, key: String, bytes: String, tip: String, more: bool) {
        let Some((at, gen, serve)) = pos_of_tip(&tip) else {
            return;
        };
        let envs = unframe_blobs(&unb64(&bytes).unwrap_or_default());
        let pos = Pos { at, gen };
        let from;
        {
            let Some(sub) = self.subs.get_mut(&key) else {
                return;
            };
            from = sub.pos;
            if serve != sub.serve {
                // A stale serve's chunks — the resub it answered for
                // was superseded. Position still moves forward.
                if at <= sub.pos.at && gen <= sub.pos.gen {
                    return;
                }
            }
            for env in &envs {
                if sub.log.len() >= LOG_CAP {
                    sub.log.remove(0);
                }
                sub.log.push(Arc::new(b64(env)));
            }
            sub.pos = pos;
        }
        self.import_envs(&key, envs, from);
        if !more {
            if let Some(sub) = self.subs.get_mut(&key) {
                sub.first_done = true;
            }
            if let Some(ws) = self.serve_waits.remove(&key) {
                for w in ws {
                    let _ = w.send(true);
                }
            }
            self.emit(json!({"kind":"serve","page":key}));
        }
        // Throttle: a catch-up stream lands frames back-to-back, and
        // each persist re-encodes every sub's held log — per-frame
        // persists pinned a core at 100% for minutes on restart,
        // starving the bridge. The batch's last frame (`!more`)
        // always persists; mid-stream at most once every 2s.
        if !more || self.last_persist.get().elapsed() >= std::time::Duration::from_secs(2) {
            self.persist();
        }
    }

    /// Open each sealed env (`kr.open`), park `need`'d ones, assemble
    /// parts, hand each complete write to [`Self::apply_write`]. `pos`
    /// is the log position before these envelopes (the start for a
    /// replay of the held log): what a stash entry or a new assembly
    /// holds a save back to.
    fn import_envs(&mut self, roster: &str, envs: Vec<Vec<u8>>, pos: Pos) {
        for env in envs {
            match self.kr.open(roster, &env) {
                Ok(o) => self.open_write(roster, o, pos),
                Err(e) => {
                    if let Some(need) = Self::need_of(&e) {
                        self.subs
                            .entry(roster.to_string())
                            .or_insert_with(|| Sub::new(0, Pos::default(), Vec::new()))
                            .stash
                            .push((env, pos));
                        self.watch(&need);
                    } else {
                        self.emit(json!({"kind":"open-fail","page":roster,"why":e}));
                    }
                }
            }
        }
    }

    /// One opened envelope: a part joins its write (`[1][u16 n][u16
    /// i][8-byte id]` head, `frame_parts`), and a whole write goes to
    /// [`Self::apply_write`]. Every write is part-framed, also a
    /// one-part one, so every opened envelope must pass here: the
    /// stash retry once handed the framed bytes straight to the
    /// import, which refused them, and the write vanished without a
    /// trace (🧪/sync-dst finding 1).
    // r[impl sync.model.lost]
    fn open_write(&mut self, roster: &str, o: Opened, pos: Pos) {
        if o.delta.first() == Some(&LOSS) {
            self.on_loss(roster, o);
            return;
        }
        let delta = o.delta;
        if delta.len() < HEAD || delta[0] != 1 {
            self.apply_write(
                roster,
                Write {
                    pt: delta,
                    person: o.person,
                    device: o.device,
                    peers: o.peers,
                    admin: o.admin,
                },
                pos,
            );
            return;
        }
        let n = u16::from_le_bytes([delta[1], delta[2]]) as usize;
        let i = u16::from_le_bytes([delta[3], delta[4]]) as usize;
        let id = u64::from_le_bytes(delta[5..13].try_into().unwrap());
        let sub = self
            .subs
            .entry(roster.to_string())
            .or_insert_with(|| Sub::new(0, Pos::default(), Vec::new()));
        let asm = sub.parts.entry(id).or_insert_with(|| Asm {
            n,
            from: pos,
            ..Default::default()
        });
        asm.person = o.person;
        asm.device = o.device;
        asm.peers = o.peers;
        asm.admin = o.admin;
        asm.got.insert(i, delta[HEAD..].to_vec());
        if asm.got.len() < asm.n {
            return;
        }
        let asm = self
            .subs
            .get_mut(roster)
            .unwrap()
            .parts
            .remove(&id)
            .unwrap();
        let mut pt = Vec::new();
        for k in 0..asm.n {
            if let Some(p) = asm.got.get(&k) {
                pt.extend_from_slice(p);
            }
        }
        self.apply_write(
            roster,
            Write {
                pt,
                person: asm.person,
                device: asm.device,
                peers: asm.peers,
                admin: asm.admin,
            },
            pos,
        );
    }

    /// Stashed envs retry after each roster lands (their `need` may
    /// now be held). An env that opens takes the same path as a live
    /// one ([`Self::open_write`]).
    fn retry_stashed(&mut self) {
        let keys: Vec<String> = self.subs.keys().cloned().collect();
        for k in keys {
            let stash = match self.subs.get_mut(&k) {
                Some(s) if !s.stash.is_empty() => std::mem::take(&mut s.stash),
                _ => continue,
            };
            let mut back = Vec::new();
            for (env, pos) in stash {
                match self.kr.open(&k, &env) {
                    Ok(o) => self.open_write(&k, o, pos),
                    Err(_) => back.push((env, pos)),
                }
            }
            // Keep anything stashed while this loop ran.
            if let Some(s) = self.subs.get_mut(&k) {
                back.append(&mut s.stash);
                s.stash = back;
            }
        }
    }

    /// `session.onWrites`: claims check, foreign-peer bookkeeping,
    /// `importAdds` into the bound doc, `learn` the delta's end vv.
    fn apply_write(&mut self, roster: &str, w: Write, _pos: Pos) {
        let end = Page::update_end_vv(&w.pt);
        let Some(local) = self.by_roster.get(roster).cloned() else {
            // No doc bound (a watched roster's own ops, or a page we
            // peek without keeping) — `learn` still moves `known`.
            if let Some(end) = end {
                self.learn(roster, end);
            }
            return;
        };
        if local == "carry" {
            // `mergeCarry`: the manifest doc imports wholesale — the
            // shelf re-materializes from meta after the merge.
            if !w.admin && !claims_cover(&w.pt, &w.peers) {
                return;
            }
            let moved = {
                let Some(d) = self.docs.get_mut(&local) else {
                    return;
                };
                let before = d.page.vv_bytes();
                d.page.import_update(&w.pt).is_ok() && d.page.has_ops_beyond(&before)
            };
            if let Some(end) = end {
                self.learn(roster, end);
            }
            if moved {
                self.emit(json!({"kind":"shelf","page":roster}));
                self.save_deferred.insert(local.clone());
            }
            return;
        }
        if !w.admin && !claims_cover(&w.pt, &w.peers) {
            self.emit(json!({"kind":"refused","page":roster,"why":"claims"}));
            return;
        }
        if w.device != self.device() {
            if let Ok(peers) = Page::blob_peers(&w.pt) {
                let f = self.foreign.entry(roster.to_string()).or_default();
                for (p, _, _) in peers {
                    f.insert(p);
                }
            }
        }
        let end = Page::update_end_vv(&w.pt);
        // The env's claimed peers are the writer's own — attribute
        // them to its person before the import lands, for the merge
        // dedup's author table.
        {
            let people = self.peer_people.entry(roster.to_string()).or_default();
            for p in &w.peers {
                people.entry(*p).or_insert_with(|| w.person.clone());
            }
        }
        let (pending, moved) = match self.docs.get_mut(&local) {
            Some(doc) => {
                let before = doc.page.vv_bytes();
                match doc.page.import_update_status(&w.pt) {
                    // A parked range means the delta's start frontier
                    // names ops this doc never got — the replica forks
                    // here, so say so instead of staying quiet.
                    Ok(status) => {
                        if let Some(p) = &status.pending {
                            let flat: Vec<(u64, i32, i32)> =
                                p.iter().map(|(peer, (s, e))| (*peer, *s, *e)).collect();
                            self.stalls.note(&local, &flat);
                            // What the parked ops wait on, which may be
                            // a peer this write carries nothing of.
                            let vv = doc.page.oplog_vv();
                            let lacking: Vec<(u64, i32)> = Page::blob_deps(&w.pt)
                                .unwrap_or_default()
                                .into_iter()
                                .filter(|(peer, c)| vv.get(peer).copied().unwrap_or(0) <= *c)
                                .collect();
                            self.stalls.note_deps(&local, &lacking);
                        }
                        (
                            status.pending.map(|p| format!("{p:?}")),
                            doc.page.has_ops_beyond(&before),
                        )
                    }
                    Err(_) => (None, false),
                }
            }
            None => (None, false),
        };
        if let Some(p) = pending {
            self.emit(
                json!({"kind":"stalled","page":roster,"local":local,"by":w.person,"pending":p}),
            );
        }
        if moved {
            self.emit(json!({"kind":"changed","page":roster,"local":local,"by":w.person}));
            // foreman/P-013: a verbatim card re-minted by the same
            // person on a fork collapses onto the survivor, flagged
            // `fork-twin` — the duplicate is a fork artifact, not a
            // second card.
            let twins = if let Ok(arrivals) = Page::blob_peers(&w.pt) {
                let people = self.peer_people.entry(roster.to_string()).or_default();
                let own: HashMap<u64, String> = self
                    .person
                    .iter()
                    .flat_map(|me| {
                        self.st
                            .nonces
                            .keys()
                            .filter_map(|k| k.parse::<u64>().ok().map(|p| (p, me.clone())))
                            .collect::<Vec<_>>()
                    })
                    .collect();
                match self.docs.get_mut(&local) {
                    Some(doc) => doc
                        .page
                        .dedup_verbatim_twins(&arrivals, |peer| {
                            people
                                .get(&peer)
                                .cloned()
                                .or_else(|| own.get(&peer).cloned())
                        })
                        .unwrap_or_default(),
                    None => Vec::new(),
                }
            } else {
                Vec::new()
            };
            if !twins.is_empty() {
                self.emit(json!({"kind":"twin-dedup","page":roster,"local":local,"by":w.person,"twins":twins.len()}));
            }
        }
        if let Some(end) = end {
            self.learn(roster, end);
        }
        if self.st.lost.contains_key(roster) {
            self.lost_trim(roster);
        }
        // Persist the doc snapshot lazily — pushes call persist()
        // anyway; a serve-only session still wants the import stored.
        // Deferred to the next persist: a catch-up import moves on
        // nearly every envelope, and an eager save pays a full doc
        // serialize each time.
        self.save_deferred.insert(local.clone());
    }

    /// The put waiter an answer for `key` resolves: the one whose
    /// envelope `id` names when the keeper echoes it, else the oldest.
    /// A `read` deny without an id answers a sub, not a put.
    fn write_waiter(
        &mut self,
        key: &str,
        id: Option<&str>,
        read: bool,
    ) -> Option<oneshot::Sender<Result<(u64, u64), String>>> {
        let q = self.asks.write.get_mut(key)?;
        let at = match id {
            Some(id) => q.iter().position(|(e, _)| e == id)?,
            None if read => return None,
            None => 0,
        };
        q.remove(at).map(|(_, a)| a)
    }

    /// A loss record opened from `roster`'s log. Only an admin's counts;
    /// it is kept with the state, and the binding drops the parked ops
    /// that wait on it (`sync.lost.drop`).
    // r[impl sync.lost.drop]
    fn on_loss(&mut self, roster: &str, o: Opened) {
        if !o.admin {
            self.emit(json!({"kind":"refused","page":roster,"why":"a loss record not from an admin"}));
            return;
        }
        let Ok(v) = serde_json::from_slice::<Value>(&o.delta[1..]) else {
            self.emit(json!({"kind":"open-fail","page":roster,"why":"loss record json"}));
            return;
        };
        let why = v.get("why").and_then(Value::as_str).unwrap_or_default().to_string();
        let at = v.get("at").and_then(Value::as_u64).unwrap_or(0);
        let mut recs = self.st.lost.get(roster).cloned().unwrap_or_default();
        for p in v.get("peers").and_then(Value::as_array).cloned().unwrap_or_default() {
            let (Some(peer), Some(from)) = (p.get("peer").and_then(Value::as_str), p.get("from").and_then(Value::as_i64)) else {
                continue;
            };
            match recs.iter_mut().find(|r| r.peer == peer) {
                Some(r) if r.from <= from as i32 => {}
                Some(r) => r.from = from as i32,
                None => recs.push(LossRec { peer: peer.to_string(), from: from as i32, by: o.person.clone(), at, why: why.clone() }),
            }
        }
        self.st.lost.insert(roster.to_string(), recs);
        self.emit(json!({"kind":"lost","page":roster,"by":o.person}));
        self.lost_trim(roster);
        self.persist();
    }

    /// Drop the parked ops of `roster`'s binding that wait on accepted
    /// losses, and clamp `known` so it no longer claims them.
    pub fn lost_trim(&mut self, roster: &str) {
        let marks: BTreeMap<u64, i32> = self
            .st
            .lost
            .get(roster)
            .map(|rs| rs.iter().filter_map(|r| r.peer.parse().ok().map(|p| (p, r.from))).collect())
            .unwrap_or_default();
        if marks.is_empty() {
            return;
        }
        let Some(local) = self.by_roster.get(roster).cloned() else {
            return;
        };
        let known = self.subs.get(roster).map(|s| s.known.clone()).unwrap_or_default();
        let Some(doc) = self.docs.get_mut(&local) else {
            return;
        };
        if let Some(k) = self.stalls.excuse(&local, &mut doc.page, &known, &marks) {
            if let Some(s) = self.subs.get_mut(roster) {
                s.known = k;
            }
        }
    }

    /// `learn(roster, vv)`: `known = vvMerge(known, vv)`.
    pub fn learn(&mut self, roster: &str, vv: Vec<u8>) {
        let cur = self
            .subs
            .get(roster)
            .map(|s| s.known.clone())
            .unwrap_or_default();
        if let Some(m) = Page::vv_merge(&cur, &vv) {
            if let Some(s) = self.subs.get_mut(roster) {
                s.known = m.clone();
            }
            self.st.knowns.insert(roster.to_string(), b64(&m));
        }
    }

    // ── writes ────────────────────────────────────────────────────

    /// `push(local)`: export our ops since `known`, seal per part,
    /// `put` each, `learn` on `wrote`. Serial per roster.
    pub async fn push(core: &Arc<Mutex<Core>>, local: &str) -> Result<(), String> {
        use crate::spans::mark;
        use std::time::Instant;
        let t = Instant::now();
        let (roster, delta, claims, vv) = {
            let mut c = core.lock().await;
            mark("push.lock", t);
            let t = Instant::now();
            let Some(roster) = c.docs.get(local).map(|d| d.roster.clone()) else {
                return Ok(());
            };
            let peers = c.push_peers(local, &roster);
            let known = c
                .subs
                .get(&roster)
                .map(|s| s.known.clone())
                .unwrap_or_default();
            let doc = c.docs.get_mut(local).unwrap();
            if !doc.page.has_ops_beyond(&known) {
                return Ok(());
            }
            let vv = doc.page.vv_bytes();
            let delta = doc
                .page
                .export_own_since(&known, &peers)
                .map_err(|e| e.to_string())?;
            let claims = c.claims_for(&delta);
            mark("push.export", t);
            (roster, delta, claims, vv)
        };
        let t = Instant::now();
        let envs = {
            let c = core.lock().await;
            let claims_cl: Vec<literate_seal::authorship::Claim> = claims;
            frame_parts(&delta)
                .iter()
                .map(|part| c.kr.seal(&roster, &claims_cl, part).map_err(|e| format!("seal {roster:.8}: {e}")))
                .collect::<Result<Vec<_>, _>>()?
        };
        mark("push.seal", t);
        let t = Instant::now();
        let rxs = Self::send_parts(core, &roster, envs).await?;
        mark("push.send", t);
        let t = Instant::now();
        for rx in rxs {
            match tokio::time::timeout(std::time::Duration::from_millis(PUT_MS), rx).await {
                Ok(Ok(Ok(_))) => {}
                Ok(Ok(Err(e))) => return Err(e),
                Ok(Err(_)) => return Err("write ask dropped".into()),
                Err(_) => return Err("put timed out".into()),
            }
        }
        mark("push.keeper_ack", t);
        let t = Instant::now();
        let mut c = core.lock().await;
        mark("push.relock", t);
        let t = Instant::now();
        c.learn(&roster, vv);
        c.st.unsynced.remove(local);
        mark("push.learn", t);
        // The keeper holds the write now, so the local snapshot is a
        // cache that may trail it: a crash reloads the older snapshot and
        // the serve brings the write back (`dst.rs`, finding 4). The full
        // re-export waits for an idle core (`SAVE_IDLE_MS`).
        // NINA_THIN_EAGER_DOC_SAVE=1 restores the old save-per-push, for A/B.
        let t = Instant::now();
        if eager_doc_save() {
            c.save_doc(local);
        } else {
            c.save_deferred.insert(local.to_string());
        }
        mark("push.save_doc", t);
        let t = Instant::now();
        c.persist();
        mark("push.persist", t);
        Ok(())
    }

    /// Seal `delta` as one write on `roster` and wait for every part's
    /// ack. The admin relay path (`relay` op): unlike `push` it sends the
    /// bytes it is given, whatever peers they carry, and claims nothing,
    /// so only an admin write passes the readers' claims check.
    pub async fn put_delta(
        core: &Arc<Mutex<Core>>,
        roster: &str,
        delta: &[u8],
    ) -> Result<usize, String> {
        let envs = {
            let c = core.lock().await;
            frame_parts(delta)
                .iter()
                .map(|part| c.kr.seal(roster, &[], part).map_err(|e| format!("seal {roster:.8}: {e}")))
                .collect::<Result<Vec<_>, _>>()?
        };
        let rxs = Self::send_parts(core, roster, envs).await?;
        let n = rxs.len();
        for rx in rxs {
            match tokio::time::timeout(std::time::Duration::from_millis(PUT_MS), rx).await {
                Ok(Ok(Ok(_))) => {}
                Ok(Ok(Err(e))) => return Err(e),
                Ok(Err(_)) => return Err("write ask dropped".into()),
                Err(_) => return Err("put timed out".into()),
            }
        }
        Ok(n)
    }

    /// Put each sealed part, a waiter per part keyed by its envelope id.
    /// Past `PACE_FREE` parts each waits `PACE_MS` with the core free, so
    /// a big write stays under the keeper's per-link meter instead of
    /// being refused part-way (audit finding 4).
    pub(crate) async fn send_parts(
        core: &Arc<Mutex<Core>>,
        roster: &str,
        envs: Vec<Vec<u8>>,
    ) -> Result<Vec<oneshot::Receiver<Result<(u64, u64), String>>>, String> {
        let mut rxs = Vec::new();
        for (i, env) in envs.into_iter().enumerate() {
            if i >= PACE_FREE {
                tokio::time::sleep(std::time::Duration::from_millis(PACE_MS)).await;
            }
            let mut c = core.lock().await;
            let (tx, rx) = oneshot::channel();
            let id = env_id(&env);
            c.asks.write.entry(roster.to_string()).or_default().push_back((id, tx));
            if let Err(e) = c.send(&Frame::Put {
                key: roster.to_string(),
                bytes: b64(&env),
                capability: None,
                push: false,
            }) {
                c.asks.write.get_mut(roster).map(|q| q.pop_back());
                return Err(e);
            }
            rxs.push(rx);
        }
        Ok(rxs)
    }

    /// The peers this push may carry: an admin vouches every doc peer
    /// minus `foreign`; a member only its own (`docs/crdt-trust.md`).
    fn push_peers(&mut self, local: &str, roster: &str) -> Vec<u64> {
        let all: Vec<u64> = match self.docs.get_mut(local) {
            Some(d) => d.page.oplog_vv().iter().map(|(p, _)| *p).collect(),
            None => return Vec::new(),
        };
        if self.role(roster) == "admin" {
            let f = self.foreign.get(roster);
            all.into_iter()
                .filter(|p| !f.is_some_and(|s| s.contains(p)))
                .collect()
        } else {
            all.into_iter()
                .filter(|p| self.st.nonces.contains_key(&p.to_string()))
                .collect()
        }
    }

    /// `claimsFor(delta)`: `[[peer, n]]` for doc peers our nonces own.
    fn claims_for(&self, delta: &[u8]) -> Vec<literate_seal::authorship::Claim> {
        let mut out = Vec::new();
        if let Ok(peers) = Page::blob_peers(delta) {
            for (p, _, _) in peers {
                if let Some(n) = self.st.nonces.get(&p.to_string()) {
                    if let Ok(bytes) = literate_seal::unhex(n) {
                        out.push(literate_seal::authorship::Claim { peer: p, n: bytes });
                    }
                }
            }
        }
        out
    }

    /// `claimsCover` — every peer a delta carries is in `peers`.
    fn _claims_cover_static(delta: &[u8], peers: &[u64]) -> bool {
        claims_cover(delta, peers)
    }

    /// This device's peer ids among a doc's (`ownPeers`).
    pub fn own_peers(&mut self, local: &str) -> Vec<u64> {
        let all: Vec<u64> = match self.docs.get_mut(local) {
            Some(d) => d.page.oplog_vv().iter().map(|(p, _)| *p).collect(),
            None => return Vec::new(),
        };
        all.into_iter()
            .filter(|p| self.st.nonces.contains_key(&p.to_string()))
            .collect()
    }

    /// Our roster role on `roster` (`hub.role`), '' when unknown.
    pub fn role(&self, roster: &str) -> String {
        let me = match &self.person {
            Some(p) => p.clone(),
            None => return String::new(),
        };
        self.kr.role(roster, &me).unwrap_or_default()
    }

    /// `hub.view` — the roster's member view JSON.
    pub fn view(&self, roster: &str) -> Option<Value> {
        self.kr
            .view(roster)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
    }

    // ── docs ──────────────────────────────────────────────────────

    /// One binding per roster. A `library-*` mirror never displaces an
    /// owned doc's binding — a mirror that wins `by_roster` swallows
    /// the imports the real doc should get while `resolve` keeps
    /// reading the owned doc (`prefer_owned`): imports and reads fork.
    fn bind_local(&mut self, local: &str, roster: &str) {
        let rebind = match self.by_roster.get(roster) {
            Some(prev) => {
                prev == local || !(local.starts_with("library-") && !prev.starts_with("library-"))
            }
            None => true,
        };
        if rebind {
            self.by_roster.insert(roster.to_string(), local.to_string());
        }
    }

    /// Pin this device's authoring peer onto `page` (`pinAuthor`) and
    /// remember its nonce for claims.
    pub fn pin_author(&mut self, local: &str) {
        let n = format!("{}{}", self.st.tab_nonce, peer::doc_salt(local));
        let Ok(nb) = literate_seal::unhex(&n) else {
            return;
        };
        let peer = self.kr.peer_of(&nb);
        self.st.nonces.insert(peer.to_string(), n);
        if let Some(d) = self.docs.get(local) {
            let _ = d.page.set_peer_id(peer);
        }
    }

    /// Register a doc bound `local ↔ roster` (`track`) and pin it.
    pub fn track(&mut self, local: &str, roster: &str) {
        self.bind_local(local, roster);
        let name = self
            .docs
            .get(local)
            .map(|d| d.name.clone())
            .unwrap_or_default();
        self.docs.entry(local.to_string()).or_insert_with(|| Doc {
            page: Page::bare(),
            local: local.to_string(),
            roster: roster.to_string(),
            name,
        });
        if let Some(d) = self.docs.get_mut(local) {
            d.roster = roster.to_string();
        }
        self.st
            .docs
            .entry(local.to_string())
            .or_insert_with(|| DocState {
                roster: roster.to_string(),
                name: String::new(),
                save: Arc::new(String::new()),
            });
        if let Some(s) = self.st.docs.get_mut(local) {
            s.roster = roster.to_string();
        }
        self.pin_author(local);
        self.watch(roster);
        self.flush_watches();
        if !self.subs.contains_key(roster) {
            let pos = self.st.poss.get(roster).copied().unwrap_or_default();
            let known = self
                .st
                .knowns
                .get(roster)
                .and_then(|k| unb64(k).ok())
                .unwrap_or_default();
            self.serve_seq += 1;
            self.subs
                .insert(roster.to_string(), Sub::new(self.serve_seq, pos, known));
        }
    }

    /// Snapshot a doc's `save()` into the persisted state.
    pub(crate) fn save_doc(&mut self, local: &str) {
        if let Some(d) = self.docs.get_mut(local) {
            if let Some(s) = self.st.docs.get_mut(local) {
                let t = std::time::Instant::now();
                let bytes = d.page.save();
                crate::spans::mark("push.save_doc.export", t);
                let t = std::time::Instant::now();
                s.save = Arc::new(b64(&bytes));
                crate::spans::mark("push.save_doc.encode", t);
                s.name = d.name.clone();
            }
        }
    }

    /// 🚪/one-page-one-link item 1: one local doc per roster. When a
    /// second binding for a roster exists — a persisted pair restored
    /// from state, a shelf manifest naming two locals — the stray's
    /// unique ops fold into the canonical doc (a stray write is
    /// somebody's work, not litter), verbatim twins collapse like any
    /// fork merge, and the stray binding drops. Returns each
    /// (stray, canonical) pair it folded.
    // r[impl sync.one-local]
    pub fn fold_strays(&mut self) -> Vec<(String, String)> {
        let mut groups: HashMap<String, Vec<String>> = HashMap::new();
        for d in self.docs.values() {
            if !d.roster.is_empty() {
                groups
                    .entry(d.roster.clone())
                    .or_default()
                    .push(d.local.clone());
            }
        }
        let mut folded = Vec::new();
        for (roster, mut locals) in groups {
            if locals.len() < 2 {
                continue;
            }
            locals.sort();
            // The canonical pick is `held_local_for_roster`'s rule
            // (`docs` is exactly `locals` for this roster): a
            // `by_roster` pick that is not a mirror, else an owned
            // local, else the pick, else the first local.
            let canon = crate::ops::held_local_for_roster(&self.docs, &self.by_roster, &roster)
                .filter(|l| locals.contains(l))
                .unwrap_or_else(|| locals[0].clone());
            for stray in locals
                .iter()
                .filter(|l| **l != canon)
                .cloned()
                .collect::<Vec<_>>()
            {
                let bytes = self
                    .docs
                    .get_mut(&stray)
                    .and_then(|d| d.page.export_since(None).ok());
                if let Some(bytes) = bytes {
                    let arrivals = Page::blob_peers(&bytes).unwrap_or_default();
                    let people = self.peer_people.get(&roster).cloned().unwrap_or_default();
                    let own: HashMap<u64, String> = self
                        .person
                        .iter()
                        .flat_map(|me| {
                            self.st
                                .nonces
                                .keys()
                                .filter_map(|k| k.parse::<u64>().ok().map(|p| (p, me.clone())))
                                .collect::<Vec<_>>()
                        })
                        .collect();
                    let stray_name = self.docs.get(&stray).map(|d| d.name.clone());
                    if let Some(cd) = self.docs.get_mut(&canon) {
                        let _ = cd.page.import_update(&bytes);
                        let _ = cd.page.dedup_verbatim_twins(&arrivals, |peer| {
                            people
                                .get(&peer)
                                .cloned()
                                .or_else(|| own.get(&peer).cloned())
                        });
                        if cd.name.is_empty() {
                            if let Some(n) = stray_name {
                                cd.name = n;
                            }
                        }
                    }
                }
                // A stray's unacked writes ride on into the canonical
                // doc's retry queue.
                if let Some(why) = self.st.unsynced.remove(&stray) {
                    self.st.unsynced.entry(canon.clone()).or_insert(why);
                }
                self.docs.remove(&stray);
                self.st.docs.remove(&stray);
                self.save_deferred.remove(&stray);
                // A stray's projection binding folds into the canonical
                // doc with the rest of its state.
                if let Some(p) = self.projections.remove(&stray) {
                    self.projections.insert(canon.clone(), p);
                }
                self.save_deferred.insert(canon.clone());
                if self.st.current.as_deref() == Some(stray.as_str()) {
                    self.st.current = Some(canon.clone());
                }
                self.emit(json!({"type":"doc","kind":"fold","stray":stray,"canonical":canon,"roster":roster}));
                folded.push((stray, canon.clone()));
            }
            self.by_roster.insert(roster.clone(), canon);
        }
        if !folded.is_empty() {
            self.persist();
        }
        folded
    }

    // ── asks the app protocol answers ─────────────────────────────

    /// A tagged ask: send `frame` with a fresh `tag`, resolve with the
    /// answer frame's JSON on its `tag` echo.
    async fn ask_tag(core: &Arc<Mutex<Core>>, mut f: Value) -> Result<Value, String> {
        let rx = {
            let mut c = core.lock().await;
            let tag = c.mk_tag();
            f["tag"] = json!(tag);
            let frame: Frame = serde_json::from_value(f).map_err(|e| e.to_string())?;
            let (tx, rx) = oneshot::channel();
            c.asks.tag.insert(tag, tx);
            if let Err(e) = c.send(&frame) {
                return Err(e);
            }
            rx
        };
        match tokio::time::timeout(std::time::Duration::from_millis(ASK_MS), rx).await {
            Ok(Ok(v)) => Ok(v),
            Ok(Err(_)) => Err("ask dropped".into()),
            Err(_) => Err("ask timed out".into()),
        }
    }

    /// `ack(ids)` → `{ids}` removed: free handled notes at the keeper.
    pub async fn ack(core: &Arc<Mutex<Core>>, ids: Vec<i64>) -> Result<Value, String> {
        Self::ask_tag(core, json!({"t":"ack","ids":ids})).await
    }

    /// `lookup(handles, persons)` → `{recs, free, rseqs}`.
    pub async fn lookup(
        core: &Arc<Mutex<Core>>,
        handles: Vec<String>,
        persons: Vec<String>,
    ) -> Result<Value, String> {
        Self::ask_tag(
            core,
            json!({"t":"lookup","handles":handles,"persons":persons}),
        )
        .await
    }

    /// `getnames(person)` → `{recs, rseq}`.
    pub async fn names(core: &Arc<Mutex<Core>>, person: &str) -> Result<Value, String> {
        Self::ask_tag(core, json!({"t":"getnames","person":person})).await
    }

    /// `claimHandle`: sign and append the handle record.
    pub async fn claim_handle(
        core: &Arc<Mutex<Core>>,
        handle: &str,
        release: bool,
    ) -> Result<(), String> {
        let canon = handle.trim().trim_start_matches('@').to_lowercase();
        let seq = match Self::lookup(core, vec![canon.clone()], vec![]).await.ok() {
            Some(v) => {
                v.get("recs")
                    .and_then(Value::as_array)
                    .and_then(|rs| {
                        rs.iter()
                            .find(|r| {
                                r.get("handle").and_then(Value::as_str) == Some(canon.as_str())
                            })
                            .and_then(|r| r.get("seq"))
                            .and_then(Value::as_u64)
                    })
                    .unwrap_or(0)
                    + 1
            }
            None => 1,
        };
        let (rec, key) = {
            let c = core.lock().await;
            let rec: Value =
                serde_json::from_str(&c.kr.sign_handle(&canon, seq, release).map_err(|e| e)?)
                    .map_err(|e| e.to_string())?;
            (rec, canon)
        };
        let rx = {
            let mut c = core.lock().await;
            let (tx, rx) = oneshot::channel();
            c.asks.handle.entry(key.clone()).or_default().push_back(tx);
            let rec_s: proto::Handle = serde_json::from_value(rec).map_err(|e| e.to_string())?;
            if let Err(e) = c.send(&Frame::Handle { rec: rec_s }) {
                c.asks.handle.get_mut(&key).map(|q| q.pop_front());
                return Err(e);
            }
            rx
        };
        match tokio::time::timeout(std::time::Duration::from_millis(ASK_MS), rx).await {
            Ok(Ok(r)) => {
                // Record what `self status` reports: a successful
                // claim stores the handle, a release drops it.
                if r.is_ok() {
                    let mut c = core.lock().await;
                    c.st.handle = if release { None } else { Some(key) };
                    c.persist();
                }
                r
            }
            Ok(Err(_)) => Err("ask dropped".into()),
            Err(_) => Err("handle ask timed out".into()),
        }
    }

    /// `publish(name, page)`: sign the name record, await `nameok`.
    pub async fn publish_name(
        core: &Arc<Mutex<Core>>,
        name: &str,
        page: &str,
    ) -> Result<(), String> {
        let canon = name.trim().to_lowercase();
        let me = {
            let c = core.lock().await;
            c.person
                .clone()
                .ok_or("no person yet — self become first")?
        };
        let cur = Self::names(core, &me).await.ok().and_then(|v| {
            v.get("recs").and_then(Value::as_array).and_then(|rs| {
                rs.iter()
                    .find(|r| r.get("name").and_then(Value::as_str) == Some(canon.as_str()))
                    .and_then(|r| r.get("seq"))
                    .and_then(Value::as_u64)
            })
        });
        let (rec, key) = {
            let c = core.lock().await;
            let rec: Value = serde_json::from_str(
                &c.kr
                    .sign_name(&canon, page, cur.unwrap_or(0) + 1)
                    .map_err(|e| e)?,
            )
            .map_err(|e| e.to_string())?;
            (rec, format!("{me}/{canon}"))
        };
        let rx = {
            let mut c = core.lock().await;
            let (tx, rx) = oneshot::channel();
            c.asks.name.entry(key).or_default().push_back((page.to_string(), tx));
            let rec_s: proto::Name = serde_json::from_value(rec).map_err(|e| e.to_string())?;
            if let Err(e) = c.send(&Frame::Name {
                rec: rec_s,
                capability: None,
                push: false,
            }) {
                return Err(e);
            }
            rx
        };
        match tokio::time::timeout(std::time::Duration::from_millis(ASK_MS), rx).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err("ask dropped".into()),
            Err(_) => Err("name ask timed out".into()),
        }
    }

    /// Page-level `chat` frame — `seal(page, [], payload)` then send.
    pub async fn chat(core: &Arc<Mutex<Core>>, roster: &str, body: &[u8]) -> Result<(), String> {
        let mut c = core.lock().await;
        let env = c.kr.seal(roster, &[], body).map_err(|e| e)?;
        c.send(&Frame::Chat {
            key: roster.to_string(),
            body: b64(&env),
            from: None,
            at: None,
        })
    }

    /// A sealed note to `person`'s inbox — `post`, awaited on its
    /// `postok`. `tag` is the host's idempotency key: a resend of the
    /// same tag re-answers the first stamp, it never double-delivers.
    /// The person's roster must be held before `seal_post` can read
    /// their box key (`roster_known` covers a fresh thin).
    pub async fn post(
        core: &Arc<Mutex<Core>>,
        person: &str,
        pt: &[u8],
        tag: Option<String>,
    ) -> Result<Value, String> {
        Self::roster_known(core, person).await;
        let (rx, memory, sent_tag) = {
            let mut c = core.lock().await;
            let body = c.kr.seal_post(person, pt).map_err(|e| e)?;
            let tag = tag.unwrap_or_else(|| c.mk_tag());
            let (tx, rx) = oneshot::channel();
            c.asks.tag.insert(tag.clone(), tx);
            let frame = Frame::Post {
                post: proto::Post {
                    to: person.to_string(),
                    body,
                    from: None,
                    at: None,
                    person: None,
                    id: None,
                },
                tag: Some(tag.clone()),
            };
            if let Err(e) = c.send(&frame) {
                c.asks.tag.remove(&tag);
                return Err(e);
            }
            (rx, c.memory.clone(), tag)
        };
        match tokio::time::timeout(std::time::Duration::from_millis(ASK_MS), rx).await {
            Ok(Ok(v)) => {
                if let Some(mem) = memory {
                    let receipt = v.clone();
                    let body = json!({
                        "type": "note", "direction": "out", "to": person,
                        "wire": String::from_utf8_lossy(pt).into_owned(),
                        "tag": sent_tag, "receipt": receipt,
                    });
                    if let Err(e) = mem.append("note", "out", body) {
                        eprintln!("memory: outgoing note not appended: {e}");
                    }
                }
                Ok(v)
            }
            Ok(Err(_)) => Err("post ask dropped".into()),
            Err(_) => Err("post ask timed out".into()),
        }
    }

    // ── frame pump ────────────────────────────────────────────────

    fn on_hello(&mut self, host: Option<String>, who: Who, devnet: bool) {
        self.link_up = true;
        self.host_devnet = devnet;
        self.link_since = Some(std::time::Instant::now());
        self.host_person = host.unwrap_or_default();
        self.host_name = who.name.clone();
        if !self.host_person.is_empty() {
            self.watch(&self.host_person.clone());
        }
        if let Some(me) = self.person.clone() {
            self.watch(&me);
            let _ = self.send(&Frame::Inbox { since: 0 });
        }
        // `watching` is the full set — one frame covers everything
        // queued while the link was down.
        self.watch_pending.clear();
        let watching: Vec<String> = self.watching.iter().cloned().collect();
        self.send_watch(&watching);
        for roster in self.subs.keys().cloned().collect::<Vec<_>>() {
            self.resub(&roster);
        }
        // 🚪/one-page-one-link item 1: rosters born while the link was
        // down resend their ops now — the host dedupes by seq, and the
        // `rosterok` ack drops the id from `pending_births`.
        for id in self.st.pending_births.iter().cloned().collect::<Vec<_>>() {
            let Some(held) = self.st.rosters.get(&id) else {
                continue;
            };
            let ops: Vec<proto::Op> = held
                .iter()
                .filter_map(|o| serde_json::from_value(o.clone()).ok())
                .collect();
            if !ops.is_empty() {
                let _ = self.send(&Frame::Roster {
                    id,
                    ops,
                    more: None,
                    missing: None,
                    wipe: None,
                    capability: None,
                    push: false,
                });
            }
        }
        tracing::info!("link: up (host {})", self.host_name);
        self.emit(json!({"type":"link","kind":"link","up":true,"host":self.host_person,"name":self.host_name}));
    }

    /// An inbox note arrived — a live `post` or one row of a `posts`
    /// replay. Open it against our box keys, buffer the plaintext for
    /// `inbox`, ring the bus so `/agent/watch` hears it. Dedup on
    /// (from, at): `Inbox{since:0}` on every relink replays rows we
    /// already hold, and the host's own tag dedup only covers sends.
    fn on_post(&mut self, post: proto::Post) {
        // `from` names the sender's person when the host stamps one (it
        // is who a reply goes to); the bare device id is the fallback
        // from an older host.
        let device = post.from.clone().unwrap_or_default();
        let from = post.person.clone().unwrap_or_else(|| device.clone());
        let id = post.id;
        let at = post.at.unwrap_or_default();
        // A repeat has the same id AND the same stamp. An id alone is
        // not enough: a pre-v7 keeper reused an acked note's id, and an
        // id-only check dropped every new note (residents slept on).
        if id.is_some()
            && self
                .inbox
                .iter()
                .any(|e| e["id"] == json!(id) && e["at"] == json!(at))
        {
            return;
        }
        if self
            .inbox
            .iter()
            .any(|e| e["from"] == json!(from) && e["at"] == json!(at))
        {
            return;
        }
        let entry = match self.kr.open_post(&post.body) {
            Ok(pt) => {
                let (what, text, pri, attachments) = read_post(&pt);
                if what == "soc" {
                    self.on_soc_post(&text, &from, at.max(0) as u64);
                }
                // 🔗/orphan-relay: a holder's offer of ops the sealed
                // log lacks. Queue them — the sync pass seals what it
                // can (on_post cannot await).
                if what == "orel" {
                    if let Ok(m) = serde_json::from_str::<Value>(&text) {
                        self.orel_in.push(m);
                    }
                }
                let mut e = json!({"id": id, "from": from, "device": device, "at": at, "what": what, "text": text});
                // r[impl society.wake-tiering.wire]
                if let Some(pri) = pri {
                    e["pri"] = json!(pri);
                }
                if let Some(attachments) = attachments {
                    e["attachments"] = json!(attachments);
                }
                if what == "note" {
                    if let Some(picture) = serde_json::from_slice::<Value>(&pt).ok()
                        .and_then(|wire| note_picture::Picture::parse(&wire["picture"]))
                    {
                        e["picture"] = json!(picture);
                    }
                }
                e
            }
            Err(e) => json!({"from": from, "at": at, "error": e}),
        };
        if let Some(mem) = &self.memory {
            let mut body = entry.clone();
            body["type"] = json!("note");
            body["direction"] = json!("in");
            body["wire_at"] = json!(at);
            if let Err(e) = mem.append("note", "in", body) {
                eprintln!("memory: incoming note not appended: {e}");
            }
        }
        // 🔔/wake-tiering: machine sync traffic the body consumes
        // itself never rings the ring — an orphan-relay offer is not
        // something a resident can act on, and each one used to be a
        // wake with nothing to do. It still buffers for `inbox`.
        // r[impl society.wake-tiering.orel-silent]
        if entry["what"].as_str() != Some("orel") {
            // The ring carries the text itself: a watcher hears the note
            // and can answer it without a second `inbox` round trip.
            let preview: String = entry["text"]
                .as_str()
                .unwrap_or("")
                .chars()
                .take(280)
                .collect();
            let mut ev = json!({"type":"note","kind":"post","id": id,"from":from,"at":at,
                             "what": entry["what"], "text": preview});
            if let Some(pri) = entry.get("pri") {
                ev["pri"] = pri.clone();
            }
            self.emit(ev);
        }
        self.inbox.push(entry);
        while self.inbox.len() > 256 {
            self.inbox.remove(0);
        }
    }

    // ── soc envelopes: the door `send`/`messages` rides ───────────

    /// A `{t:'soc', social, env}` post body: open `env` against the
    /// `social` roster, learn what it carries. What the browser's
    /// `onNote` does for `m.t === 'soc'`, scoped to the `k:'thread'`
    /// invite a dm/group needs — the rest (friend, party, trophies)
    /// stays unread until those ops port.
    fn on_soc_post(&mut self, text: &str, from: &str, at: u64) {
        let Ok(m) = serde_json::from_str::<Value>(text) else {
            return;
        };
        let (Some(social), Some(env)) = (
            m.get("social").and_then(Value::as_str),
            m.get("env").and_then(Value::as_str),
        ) else {
            return;
        };
        self.try_soc(social, env, from, at);
    }

    /// Open one `soc` envelope; park it (with a watch on whatever the
    /// keyring still needs) when roster state hasn't caught up — the
    /// invite routinely outruns the `add_member` op it points at.
    fn try_soc(&mut self, social: &str, env: &str, from: &str, at: u64) {
        let Ok(envb) = unb64(env) else { return };
        match self.kr.open(social, &envb) {
            Ok(o) => self.handle_soc_env(&o, social, env, from, at),
            Err(e) => {
                if let Some(need) = Self::need_of(&e) {
                    self.watch(&need);
                }
                self.watch(social);
                self.flush_watches();
                if self.pending_soc.len() < 64 {
                    self.pending_soc.push(PendingSoc {
                        social: social.to_string(),
                        env: env.to_string(),
                        from: from.to_string(),
                        at,
                    });
                }
            }
        }
    }

    /// Retry every parked `soc` envelope — `apply_ops` calls this on
    /// each roster that lands, the same cadence `flush_pending` uses.
    fn flush_soc(&mut self) {
        if self.pending_soc.is_empty() {
            return;
        }
        let stash = std::mem::take(&mut self.pending_soc);
        for p in stash {
            self.try_soc(&p.social, &p.env, &p.from, p.at);
        }
    }

    /// `onThreadNote`: the signer must be an admin of the thread page,
    /// we must be on it, and the note must be addressed to us. Then the
    /// thread rec lands and the doc binds `thread-<roster>` — the same
    /// local id the browser's `LOCAL_PREFIX` mints, so a thread opened
    /// here reads as one doc on both bodies.
    fn handle_soc_env(&mut self, o: &Opened, social: &str, env: &str, from: &str, at: u64) {
        let Ok(d) = serde_json::from_slice::<Value>(&o.delta) else {
            return;
        };
        if d.get("k").and_then(Value::as_str) != Some("thread") {
            return;
        }
        if self.person.as_deref() != d.get("to").and_then(Value::as_str) {
            return;
        }
        let page = match d.get("page").and_then(Value::as_str) {
            Some(p) if !p.is_empty() => p.to_string(),
            _ => return,
        };
        if !self.kr.has(&page) {
            // The thread roster itself hasn't landed — watch it and
            // re-park the envelope for the next apply.
            self.watch(&page);
            self.flush_watches();
            self.pending_soc.push(PendingSoc {
                social: social.to_string(),
                env: env.to_string(),
                from: from.to_string(),
                at,
            });
            return;
        }
        let me = self.person.clone().unwrap_or_default();
        let signer_admin = self
            .kr
            .role(&page, &o.person)
            .map(|r| r == "admin")
            .unwrap_or(false);
        let i_am_in = self
            .kr
            .role(&page, &me)
            .map(|r| !r.is_empty())
            .unwrap_or(false);
        if !signer_admin || !i_am_in {
            return;
        }
        let kind = match d.get("kind").and_then(Value::as_str) {
            Some("party") => "party",
            Some("group") => "group",
            _ => "dm",
        };
        let withs: Vec<String> = d
            .get("with")
            .and_then(Value::as_array)
            .map(|ws| {
                ws.iter()
                    .filter_map(Value::as_str)
                    .filter(|p| *p != me)
                    .map(str::to_string)
                    .collect()
            })
            .filter(|ws: &Vec<String>| !ws.is_empty())
            .unwrap_or_else(|| vec![o.person.clone()]);
        let rec = self.st.threads.entry(page.clone()).or_default();
        if rec.left {
            return;
        }
        rec.kind = kind.to_string();
        rec.with = withs;
        rec.at = now_ms();
        if let Some(n) = d
            .get("name")
            .and_then(Value::as_str)
            .filter(|n| !n.is_empty())
        {
            rec.name = Some(n.to_string());
        }
        let local = thread_local(&page);
        self.track(&local, &page);
        // `track` registers the sub but asks nothing — send it so the
        // thread's log starts serving now, not on the next sync pass.
        self.resub(&page);
        self.persist();
        self.emit(json!({"type":"doc","kind":"thread","roster":page,"from":o.person}));
    }

    /// One inbound frame — serial under the core lock.
    /// A `blob` answer, whole or one `part` of `parts`. The waiters
    /// resolve once every part is in; a blob nobody asked for is dropped.
    // r[impl blob.parts]: a reader joins the parts before acting on them
    fn on_blob(&mut self, id: String, bytes: String, part: Option<u32>, parts: Option<u32>) {
        let Some(ask) = self.asks.blob.get_mut(&id) else {
            return;
        };
        let whole = match (part, parts) {
            (Some(i), Some(n)) if i < n && n <= 1 << 16 => {
                ask.parts.resize(n as usize, None);
                ask.parts[i as usize] = Some(bytes);
                if ask.parts.iter().any(Option::is_none) {
                    return;
                }
                ask.parts
                    .iter()
                    .flatten()
                    .map(String::as_str)
                    .collect::<String>()
            }
            _ => bytes,
        };
        let ask = self.asks.blob.remove(&id).unwrap_or_default();
        let got = unb64(&whole).ok();
        for w in ask.waiters {
            let _ = w.send(got.clone());
        }
    }

    /// The raw bytes the host keeps under `id`, or None (`noblob`, a
    /// timeout, or the link down). The caller checks what they are.
    async fn get_raw(core: &Arc<Mutex<Core>>, id: &str) -> Option<Vec<u8>> {
        let rx = {
            let mut c = core.lock().await;
            let (tx, rx) = oneshot::channel();
            c.asks
                .blob
                .entry(id.to_string())
                .or_default()
                .waiters
                .push(tx);
            if c.send(&Frame::Getblob {
                hash: id.to_string(),
            })
            .is_err()
            {
                c.asks.blob.remove(id);
                return None;
            }
            rx
        };
        tokio::time::timeout(std::time::Duration::from_millis(BLOB_MS), rx)
            .await
            .ok()?
            .ok()?
    }

    async fn get_note_picture(core: &Arc<Mutex<Core>>, picture: &note_picture::Picture) -> Option<Vec<u8>> {
        let scope = picture.scope_bytes()?;
        let id = literate_seal::blob::sealed_id_v2(&picture.hash, &scope)?;
        let ct = Self::get_raw(core, &id).await?;
        let bytes = literate_seal::blob::open_blob_v2(&picture.hash, &ct, &scope)?;
        (bytes.len() == picture.size).then_some(bytes)
    }

    /// `hub.getBlob`: the bytes whose blake3 is `hash`, opened and
    /// re-hashed (literate_seal::blob). With `roster`, the page's v2 id
    /// under its blob scope first, then the v1 id. The plaintext hash
    /// never goes to the host (🔒/blob-scope).
    // r[impl privacy.blob.no-hash]
    pub async fn get_blob(core: &Arc<Mutex<Core>>, hash: &str, roster: Option<&str>) -> Option<Vec<u8>> {
        let sid = literate_seal::blob::sealed_id(hash)?;
        let scope = match roster {
            Some(r) => core.lock().await.blob_scope(r),
            None => None,
        };
        if let Some(sc) = scope {
            let id2 = literate_seal::blob::sealed_id_v2(hash, &sc)?;
            if let Some(ct) = Self::get_raw(core, &id2).await {
                if let Some(pt) = literate_seal::blob::open_blob_v2(hash, &ct, &sc) {
                    return Some(pt);
                }
            }
        }
        let ct = Self::get_raw(core, &sid).await?;
        literate_seal::blob::open_blob(hash, &ct)
    }

    /// A page's blob scope: from its genesis epoch key (the lowest one
    /// this keyring reaches), as blobseal.ts `blobScopeOf` does.
    fn blob_scope(&self, roster: &str) -> Option<[u8; 32]> {
        let keys: std::collections::BTreeMap<String, String> =
            serde_json::from_str(&self.kr.page_keys(roster).ok()?).ok()?;
        let (_, k) = keys.iter().min_by_key(|(ep, _)| ep.parse::<u32>().unwrap_or(u32::MAX))?;
        let k: [u8; 32] = unb64(k).ok()?.try_into().ok()?;
        Some(literate_seal::blob::blob_scope(roster, &k))
    }

    fn on_frame(&mut self, f: Frame) {
        self.last_frame = Some(std::time::Instant::now());
        tracing::debug!("frame: {:.200}", format!("{f:?}"));
        match f {
            Frame::Hi {
                host, who, devnet, ..
            } => self.on_hello(host, who, devnet),
            Frame::Roster {
                id, ops, missing, ..
            } => {
                let ops: Vec<Value> = ops
                    .iter()
                    .map(|o| serde_json::to_value(o).unwrap_or_default())
                    .collect();
                self.on_roster_frame(id, ops, missing.unwrap_or(false))
            }
            Frame::RosterOk { id, seq } => {
                self.st
                    .seqs
                    .insert(id.clone(), seq.max(*self.st.seqs.get(&id).unwrap_or(&0)));
                // A queued birth landed — the doc's own writes follow on
                // the next `retry_unsynced` tick.
                if self.st.pending_births.remove(&id) {
                    self.persist();
                }
                if let Some(q) = self.asks.roster.get_mut(&id) {
                    if let Some((ops, a)) = q.pop_front() {
                        // `onRosterOk`: our own op counts as landed.
                        match self.apply_ops(&id, &ops) {
                            Ok(_) => {
                                self.wake_roster(&id, true);
                                if self.person.as_deref() == Some(id.as_str()) {
                                    self.on_own_roster();
                                }
                                self.flush_pending();
                                self.retry_stashed();
                            }
                            Err(e) => self.emit(json!({"kind":"roster","id":id,"error":e})),
                        }
                        self.persist();
                        let _ = a.send(Ok(seq));
                    }
                }
            }
            Frame::Deny {
                key,
                hint,
                seq,
                at,
                tag,
                id,
                ..
            } => {
                let read = hint.as_deref() == Some("read");
                let why = format!(
                    "denied{}{}",
                    hint.map(|h| format!(": {h}")).unwrap_or_default(),
                    match (seq, at) {
                        (Some(s), Some(a)) => format!(" (seq {s}, head {a})"),
                        _ => String::new(),
                    }
                );
                if let Some(t) = tag {
                    if let Some(a) = self.asks.tag.remove(&t) {
                        let _ = a.send(json!({"t":"deny","why":why}));
                    }
                }
                // Roster denies key `roster:{id}`; asks register bare.
                // Without the strip a refused append timed out and the
                // hint (why it refused) never reached the caller.
                let bare = key.strip_prefix("roster:").unwrap_or(&key);
                if let Some(q) = self.asks.roster.get_mut(bare) {
                    if let Some((_, a)) = q.pop_front() {
                        let _ = a.send(Err(why.clone()));
                    }
                }
                // A put's deny names its envelope (v7); a sub's `read`
                // deny is never a put's answer (audit finding 8).
                // r[impl wire.answered]
                if let Some(a) = self.write_waiter(&key, id.as_deref(), read) {
                    let _ = a.send(Err(why));
                }
            }
            Frame::Chunk {
                key,
                bytes,
                tip,
                more,
            } => self.on_chunk(key, bytes, tip, more.unwrap_or(false)),
            Frame::Wrote { key, tip, id, .. } => {
                let at = unb64(&tip)
                    .ok()
                    .and_then(|u| u.get(..8).map(|b| u64::from_le_bytes(b.try_into().unwrap())))
                    .unwrap_or(0);
                if let Some(a) = self.write_waiter(&key, id.as_deref(), false) {
                    let _ = a.send(Ok((at, 0)));
                }
            }
            Frame::HandleOk {
                handle,
                ok,
                why,
                person,
                ..
            } => {
                if let Some(q) = self.asks.handle.get_mut(&handle) {
                    if let Some(a) = q.pop_front() {
                        let res = if ok {
                            Ok(())
                        } else if why.as_deref() == Some("stale")
                            && person.as_deref() == Some(self.person.as_deref().unwrap_or(""))
                        {
                            Ok(())
                        } else if why.as_deref() == Some("stale") {
                            Err("taken".into())
                        } else {
                            Err(why.unwrap_or_else(|| "refused".into()))
                        };
                        let _ = a.send(res);
                    }
                }
            }
            Frame::Handles {
                recs,
                free,
                tag,
                rseqs,
            } => {
                if let Some(t) = tag {
                    if let Some(a) = self.asks.tag.remove(&t) {
                        let _ = a.send(json!({"recs":recs,"free":free,"rseqs":rseqs}));
                    }
                }
            }
            Frame::NameOk {
                person,
                name,
                ok,
                why,
                page,
                ..
            } => {
                let key = format!("{person}/{name}");
                if let Some(q) = self.asks.name.get_mut(&key) {
                    if let Some((asked, a)) = q.pop_front() {
                        // A 'stale' record is ours only when it names our
                        // page: another device of this person may hold the
                        // name for another page (audit finding 6). A keeper
                        // before v7 sends no page; trust the seq then.
                        // r[impl name.stale-page]
                        let res = if ok {
                            Ok(())
                        } else if why.as_deref() == Some("stale") {
                            match page {
                                Some(p) if p != asked => Err(format!(
                                    "stale: the name already names {} (another device's record)",
                                    if p.is_empty() { "nothing".to_string() } else { p }
                                )),
                                _ => Ok(()),
                            }
                        } else {
                            Err(why.unwrap_or_else(|| "refused".into()))
                        };
                        let _ = a.send(res);
                    }
                }
            }
            Frame::Names {
                person: _,
                recs,
                rseq,
                tag,
            } => {
                if let Some(t) = tag {
                    if let Some(a) = self.asks.tag.remove(&t) {
                        let _ = a.send(json!({"recs":recs,"rseq":rseq}));
                    }
                }
            }
            Frame::Post { post, .. } => self.on_post(post),
            Frame::Posts { posts } => {
                for post in posts {
                    self.on_post(post);
                }
            }
            Frame::AckOk { ids, tag } => {
                // Acked notes leave the local buffer too, so `inbox`
                // shows only what is still unhandled.
                self.inbox
                    .retain(|e| !e["id"].as_i64().is_some_and(|i| ids.contains(&i)));
                if let Some(t) = tag {
                    if let Some(a) = self.asks.tag.remove(&t) {
                        let _ = a.send(json!({"ids": ids}));
                    }
                }
            }
            Frame::PostOk { to, at, tag } => {
                if let Some(a) = self.asks.tag.remove(&tag) {
                    let _ = a.send(json!({"t":"postok","to":to,"at":at,"tag":tag}));
                }
            }
            Frame::Blob {
                hash,
                bytes,
                part,
                parts,
                ..
            } => self.on_blob(hash, bytes, part, parts),
            Frame::Noblob { hash } => {
                if let Some(ask) = self.asks.blob.remove(&hash) {
                    for w in ask.waiters {
                        let _ = w.send(None);
                    }
                }
            }
            _ => {}
        }
        // The `need` cascade above queues watches; send them as one
        // frame so a sync burst stays under the keeper's rate cap.
        self.flush_watches();
    }

    /// Link dropped: fail every outstanding ask and waiter so ops
    /// error instead of hanging until their timeout.
    fn on_link_down(&mut self, why: &str) {
        let lived_s = self.link_since.take().map(|t| t.elapsed().as_secs());
        // Logged at warn, with the reason and the link's age: before this
        // a drop went to `debug` and the logs showed only the redials, so
        // nobody could count drops or tell a restart from a lost conn.
        tracing::warn!("link: down after {}s — {why}", lived_s.unwrap_or(0));
        self.link_up = false;
        self.link = None;
        self.last_down = Some((why.to_string(), std::time::Instant::now()));
        for (_, q) in self.asks.roster.iter_mut() {
            while let Some((_, a)) = q.pop_front() {
                let _ = a.send(Err("link dropped".into()));
            }
        }
        for (_, q) in self.asks.write.iter_mut() {
            while let Some((_, a)) = q.pop_front() {
                let _ = a.send(Err("link dropped".into()));
            }
        }
        for (_, q) in self.asks.name.iter_mut() {
            while let Some((_, a)) = q.pop_front() {
                let _ = a.send(Err("link dropped".into()));
            }
        }
        for (_, q) in self.asks.handle.iter_mut() {
            while let Some(a) = q.pop_front() {
                let _ = a.send(Err("link dropped".into()));
            }
        }
        for (_, a) in self.asks.tag.drain() {
            let _ = a.send(json!({"t":"deny","why":"link dropped"}));
        }
        // `type` too: `/agent/watch?kinds=` filters on `type`, so a
        // waiter (await-wake.lina) can sleep on `note,link`.
        self.emit(json!({"type":"link","kind":"link","up":false,"why":why,"lived_s":lived_s}));
    }

    /// Write the persisted state file (atomic-ish: tmp + rename, off the
    /// frame-read path — see [`persist_enqueue`]). Both costs are
    /// bounded because `persist` runs under the core mutex inside
    /// `on_chunk`: an unbounded flush + encode once blocked the socket
    /// reader past the keeper's 60s write-stall drop, livelocking fable
    /// (2026-11-22, 69MB state).
    pub fn persist(&mut self) {
        self.last_persist.set(std::time::Instant::now());
        // Flush deferred doc saves, bounded twice: a doc re-exports at
        // most every SAVE_MIN_GAP_S, and the loop stops at
        // SAVE_FLUSH_MS so a dirty storm cannot hold the reader.
        let t0 = std::time::Instant::now();
        let idle = self.last_op.elapsed() >= std::time::Duration::from_millis(SAVE_IDLE_MS);
        let mut rest = std::mem::take(&mut self.save_deferred);
        for local in rest.clone() {
            if !idle || t0.elapsed() >= std::time::Duration::from_millis(SAVE_FLUSH_MS) {
                break;
            }
            let due = self.doc_saved.get(&local).map_or(true, |t| {
                t.elapsed() >= std::time::Duration::from_secs(SAVE_MIN_GAP_S)
            });
            if !due {
                continue;
            }
            self.save_doc(&local);
            self.doc_saved.insert(local.clone(), t0);
            rest.remove(&local);
        }
        self.save_deferred = rest;
        crate::spans::mark("push.persist.flush", t0);
        let t1 = std::time::Instant::now();
        let st = Persisted {
            device_secret: self.st.device_secret.clone(),
            person: self.person.clone(),
            keycard: self.st.keycard.clone(),
            index: self.st.index.clone(),
            handle: self.st.handle.clone(),
            tab_nonce: self.st.tab_nonce.clone(),
            nonces: self.st.nonces.clone(),
            rosters: self.st.rosters.clone(),
            seqs: self.st.seqs.clone(),
            logs: self
                .subs
                .iter()
                .map(|(k, s)| (k.clone(), s.log.clone()))
                .collect(),
            poss: self.subs.iter().map(|(k, s)| (k.clone(), s.safe_pos())).collect(),
            knowns: self
                .subs
                .iter()
                .map(|(k, s)| (k.clone(), b64(&s.known)))
                .collect(),
            foreign: self
                .foreign
                .iter()
                .map(|(k, s)| (k.clone(), s.iter().map(u64::to_string).collect()))
                .collect(),
            unsynced: self.st.unsynced.clone(),
            docs: self.st.docs.clone(),
            threads: self.st.threads.clone(),
            current: self.st.current.clone(),
            pending_births: self.st.pending_births.clone(),
            lost: self.st.lost.clone(),
        };
        persist_enqueue(st, self.path.clone());
        crate::spans::mark("push.persist.state", t1);
    }

    /// Load persisted state into a fresh Core: keyring replayed from
    /// stored ops, docs restored from their `save` snapshots.
    fn load(path: PathBuf, host_id: String, who: Who, device_secret: &str) -> Result<Self, String> {
        let st: Persisted = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let device_secret = device_secret.to_string();
        let mut kr = Keyring::new(&device_secret).map_err(|e| e)?;
        if let Some(kc) = &st.keycard {
            let _ = kr.set_keycard(kc);
        }
        if let Some(p) = &st.person {
            kr.set_person(p);
        }
        // A fresh authoring nonce every boot, as a browser takes one per
        // page load (`page.ts` `tabNonce`). The doc a crash cut short
        // can trail what the keeper already holds of our own ops (the
        // position persists on each chunk, the doc save at most every
        // 30 s), and an edit under the old peer would mint an op id the
        // keeper already holds with other content (🧪/sync-dst finding
        // 4). Older peers stay claimable: `nonces` keeps their nonces.
        // r[impl sync.model.ids]
        let tab_nonce = rand_hex(16);
        // Room for a hydrate burst (one event per doc served) so the
        // watch ring rarely lags; httpd.rs survives a lag either way.
        let (events, _) = broadcast::channel(4096);
        let person = st.person.clone();
        let mut c = Core {
            path,
            kr,
            st: Persisted {
                device_secret,
                tab_nonce,
                ..st
            },
            person,
            who,
            host_id,
            applied: BTreeSet::new(),
            pending_ops: HashMap::new(),
            watching: BTreeSet::new(),
            watch_pending: BTreeSet::new(),
            subs: HashMap::new(),
            foreign: HashMap::new(),
            peer_people: HashMap::new(),
            docs: HashMap::new(),
            by_roster: HashMap::new(),
            projections: HashMap::new(),
            resolved: HashMap::new(),
            link: None,
            link_up: false,
            link_since: None,
            last_frame: None,
            last_down: None,
            close_why: None,
            host_person: String::new(),
            host_name: String::new(),
            host_devnet: false,
            reach: None,
            serve_seq: 0,
            // The keeper treats (device, tag) as a post's idempotency
            // key for good, and the device outlives this process. A
            // count from 0 reused old tags after every restart, and the
            // keeper dropped those notes, answering the first stamp.
            // Start from the boot time in µs so no earlier run's tag
            // comes back.
            tag_seq: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_micros() as u64),
            asks: Asks {
                roster: HashMap::new(),
                write: HashMap::new(),
                name: HashMap::new(),
                handle: HashMap::new(),
                tag: HashMap::new(),
                blob: HashMap::new(),
            },
            roster_waits: HashMap::new(),
            serve_waits: HashMap::new(),
            events,
            memory: None,
            last_card: None,
            implicit_current: false,
            inbox: Vec::new(),
            orel_in: Vec::new(),
            orel_sent: std::collections::HashMap::new(),
            pending_soc: Vec::new(),
            stalls: stalls::Stalls::default(),
            save_deferred: BTreeSet::new(),
            doc_saved: HashMap::new(),
            last_persist: std::cell::Cell::new(
                std::time::Instant::now() - std::time::Duration::from_secs(60),
            ),
            last_op: std::time::Instant::now() - std::time::Duration::from_secs(60),
        };
        // Replay rosters into the keyring in dependency order — a
        // `need`'d apply parks its ops, exactly like live frames.
        let ids: Vec<String> = c.st.rosters.keys().cloned().collect();
        for id in &ids {
            let ops = c.st.rosters.get(id).cloned().unwrap_or_default();
            match c.apply_ops(id, &ops) {
                Ok(_) => {}
                Err(e) => {
                    if let Some(need) = Self::need_of(&e) {
                        c.pending_ops.entry(id.clone()).or_default().extend(ops);
                        c.watch(&need);
                    }
                }
            }
            c.watch(id);
        }
        c.flush_pending();
        // Restore foreign-peer sets and subs.
        for (r, peers) in &c.st.foreign {
            c.foreign.insert(
                r.clone(),
                peers.iter().filter_map(|p| p.parse().ok()).collect(),
            );
        }
        for (r, poss) in &c.st.poss {
            c.serve_seq += 1;
            let known =
                c.st.knowns
                    .get(r)
                    .and_then(|k| unb64(k).ok())
                    .unwrap_or_default();
            let mut sub = Sub::new(c.serve_seq, *poss, known);
            if let Some(log) = c.st.logs.get(r) {
                sub.log = log.clone();
            }
            c.subs.insert(r.clone(), sub);
        }
        // Restore docs.
        for (local, ds) in c.st.docs.clone() {
            let page = match unb64(ds.save.as_str()).ok().filter(|b| !b.is_empty()) {
                Some(bytes) => Page::load(&bytes).unwrap_or_else(|_| Page::bare()),
                None => Page::bare(),
            };
            c.bind_local(&local, &ds.roster);
            c.docs.insert(
                local.clone(),
                Doc {
                    page,
                    local: local.clone(),
                    roster: ds.roster.clone(),
                    name: ds.name.clone(),
                },
            );
            c.watch(&ds.roster.clone());
            c.pin_author(&local);
            // P-032: the declaration rides the doc's own meta
            // (`meta.proj.upstream`), so a restore re-arms the binding
            // and re-watches its upstream. The catch-up fold runs when
            // `serve` opens the projection driver.
            if let Some(up) = c
                .docs
                .get(&local)
                .and_then(|d| d.page.meta_get("proj.upstream").ok().flatten())
            {
                let name = c
                    .docs
                    .get(&local)
                    .and_then(|d| d.page.meta_get("proj.upstream_name").ok().flatten())
                    .unwrap_or_else(|| up.clone());
                c.projections.insert(
                    local.clone(),
                    Projection { upstream: up.clone(), upstream_name: name, as_of: None, error: None },
                );
                c.watch(&up);
            }
        }
        // 🚪/one-page-one-link item 1: a state file written before the
        // one-local rule can carry two bindings on one roster — fold
        // them at load, once, before anything reads the docs map.
        c.fold_strays();
        c.boot_heal();
        c.prune_nonces();
        if let Some(me) = c.st.person.clone() {
            c.person = Some(me.clone());
            c.watch(&me);
        }
        if let Some(ix) = c.st.index.clone() {
            c.watch(&ix);
        }
        Ok(c)
    }
}

impl Core {
    /// A doc whose saved copy trails the held log (`behind_of > 0`
    /// against the persisted `known`) replays that log at boot, so
    /// the writes the last save missed, our own among them, are back
    /// before anything reads or edits the doc. Only lagging docs pay
    /// the replay.
    fn boot_heal(&mut self) {
        let lag: Vec<(String, String)> = self
            .docs
            .iter_mut()
            .filter_map(|(local, d)| {
                let known = self.subs.get(&d.roster)?.known.clone();
                (behind_of(&mut d.page, &known) > 0).then(|| (local.clone(), d.roster.clone()))
            })
            .collect();
        for (_, roster) in lag {
            let Some(s) = self.subs.get(&roster) else { continue };
            let envs: Vec<Vec<u8>> = s.log.iter().filter_map(|e| unb64(e).ok()).collect();
            self.import_envs(&roster, envs, Pos::default());
        }
    }

    /// A fresh nonce per boot pins new peers; keep only the nonces of
    /// peers some doc holds ops of (a later push may claim them) and
    /// of the peers pinned now.
    fn prune_nonces(&mut self) {
        let mut keep: BTreeSet<String> = BTreeSet::new();
        for d in self.docs.values_mut() {
            keep.insert(d.page.peer_id().to_string());
            for (p, _) in d.page.oplog_vv().iter() {
                keep.insert(p.to_string());
            }
        }
        self.st.nonces.retain(|p, _| keep.contains(p));
    }
}

/// claimsCover — every peer a delta carries is claimed.
pub fn claims_cover(delta: &[u8], peers: &[u64]) -> bool {
    match Page::blob_peers(delta) {
        Ok(ps) => ps.iter().all(|(p, _, _)| peers.contains(p)),
        Err(_) => false,
    }
}

// ── link task ─────────────────────────────────────────────────────

/// How often the silence watchdog looks, when it probes, and when it
/// gives the link up for dead (seconds since the last keeper frame).
/// How long after a relink health may say `hydrating`.
const HYDRATE_S: u64 = 120;
const SILENCE_TICK_S: u64 = 5;
const SILENCE_PROBE_S: u64 = 20;
const SILENCE_DEAD_S: u64 = 60;

/// Dial the keeper once and pump frames until the link dies.
async fn link_once(
    core: &Arc<Mutex<Core>>,
    ep: &iroh::Endpoint,
    addr: iroh::EndpointAddr,
) -> Result<(), String> {
    tracing::info!("link: dialing {} ({} addrs)", addr.id, addr.addrs.len());
    let conn = tokio::time::timeout(std::time::Duration::from_secs(30), ep.connect(addr, ALPN))
        .await
        .map_err(|_| "dial: 30s, no conn".to_string())?
        .map_err(|e| format!("dial: {e}"))?;
    tracing::info!("link: conn up");
    let (mut send, mut recv) = conn.open_bi().await.map_err(|e| format!("stream: {e}"))?;
    // Both ends open with `hi` (proto.rs): ours announces the device.
    let who = {
        let c = core.lock().await;
        c.who.clone()
    };
    write_frame(
        &mut send,
        &Frame::Hi {
            v: PROTO_V,
            who,
            host: None,
            devnet: false,
            crypto: Some(literate_seal::suite::CryptoHello::current()),
            push: None,
        },
    )
    .await
    .map_err(|e| format!("hi: {e}"))?;
    let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
    {
        let mut c = core.lock().await;
        c.link = Some(tx);
    }
    // Outbound pump: already-encoded frames (encode_bounded).
    let writer = tokio::spawn(async move {
        while let Some(body) = rx.recv().await {
            if proto::write_raw(&mut send, &body).await.is_err() {
                break;
            }
        }
    });
    // Keepalive: QUIC datagrams, same as the web transport's.
    let ka_conn = conn.clone();
    let ka = tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(10)).await;
            if ka_conn
                .send_datagram(bytes::Bytes::from_static(b"ka"))
                .is_err()
            {
                break;
            }
        }
    });
    // Silence watchdog. A keeper restart once left a conn that QUIC
    // still called open while no frame came for good. After PROBE_S of
    // silence we ask for something the keeper always answers (an inbox
    // read past every stamp: an empty `posts`); after DEAD_S we close the
    // whole conn. Closing never cuts a frame in half for a later reader:
    // the read below fails, and the next dial opens a fresh stream.
    // r[impl link.silence]
    {
        let mut c = core.lock().await;
        c.last_frame = Some(std::time::Instant::now());
        c.close_why = None;
    }
    let wd_core = core.clone();
    let wd_conn = conn.clone();
    let watchdog = tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(SILENCE_TICK_S)).await;
            let mut c = wd_core.lock().await;
            let quiet = c.last_frame.map(|t| t.elapsed().as_secs()).unwrap_or(0);
            if c.watching.is_empty() || quiet < SILENCE_PROBE_S {
                continue;
            }
            if quiet >= SILENCE_DEAD_S {
                c.close_why = Some(format!(
                    "silent {quiet}s: no keeper frame, probe unanswered"
                ));
                drop(c);
                wd_conn.close(0u32.into(), b"silent");
                break;
            }
            let _ = c.send(&Frame::Inbox { since: i64::MAX });
        }
    });
    // Inbound pump: read_frame is a dedicated task — never cancelled
    // mid-frame (AGENTS.md on async stream cancel-safety).
    let mut failed = None;
    loop {
        match read_frame(&mut recv).await {
            Ok(Some(f)) => {
                let mut c = core.lock().await;
                c.on_frame(f);
            }
            Ok(None) => break,
            Err(e) => {
                failed = Some(e.to_string());
                break;
            }
        }
    }
    ka.abort();
    writer.abort();
    watchdog.abort();
    let mut c = core.lock().await;
    // A bare EOF said only "link closed"; the conn knows more (timed
    // out, reset, closed by the peer with a code).
    let why = c
        .close_why
        .take()
        .or(failed)
        .unwrap_or_else(|| match conn.close_reason() {
            Some(r) => format!("link closed: {r}"),
            None => "link closed".into(),
        });
    c.on_link_down(&why);
    Err(why)
}

/// The link supervisor: dial → pump → backoff → redial, forever.
async fn link_supervisor(core: Arc<Mutex<Core>>, ep: iroh::Endpoint, addr: iroh::EndpointAddr) {
    let mut backoff = 1u64;
    loop {
        match link_once(&core, &ep, addr.clone()).await {
            Err(e) => {
                tracing::debug!("link: {e}");
                tokio::time::sleep(std::time::Duration::from_secs(backoff.min(15))).await;
                backoff = (backoff * 2).min(15);
            }
            Ok(_) => backoff = 1,
        }
        // A live link resets the backoff.
        if core.lock().await.link_up {
            backoff = 1;
        }
    }
}

/// Redeem a pasteable agent invite once the first keeper link is up,
/// then open its page. This is membership delegation, not the courier
/// lane: the agent acts as its own person, at the invite link's write
/// role, and the page owner can remove that person later.
// r[impl invite.agent.accept]
async fn join_invite(core: Arc<Mutex<Core>>, inv: invite::AgentInvite, agent_name: String) {
    let ops = ops::new(core.clone(), None);
    let mut up = false;
    for _ in 0..240 {
        if core.lock().await.link_up {
            up = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    let finish = async |kind: &str, error: Option<String>, member: Option<String>| {
        let c = core.lock().await;
        c.emit(json!({"type":"invite","kind":kind,"page":inv.page.roster,"error":error,"member":member}));
    };
    if !up {
        eprintln!("thin: invite: no keeper link after 60 s");
        finish("failed", Some("no keeper link after 60 s".into()), None).await;
        return;
    }
    let person = match docs::ensure_person(&core, &agent_name).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("thin: invite: person: {e}");
            finish("failed", Some(format!("person: {e}")), None).await;
            return;
        }
    };
    // A restart with the same one-use invite already spent it. When the
    // persisted keyring says this person is still in the page, opening it
    // is the right retry; spending the link again would only be refused.
    let already = !core.lock().await.role(&inv.page.roster).is_empty();
    if !already {
        if let Err(e) = ops::issue(&ops, "redeem", &json!({"ticket": inv.link_ticket()})).await {
            if core.lock().await.role(&inv.page.roster).is_empty() {
                eprintln!("thin: invite: redeem refused: {e}");
                finish("refused", Some(e), None).await;
                return;
            }
            eprintln!("thin: invite: already a member; continuing after redeem refusal: {e}");
        }
    }
    match ops::issue(&ops, "goto", &json!({"page": inv.page.roster})).await {
        Ok(v) => {
            let local = v.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            eprintln!("thin: invite: joined '{}' {} as {}", inv.page.name, &inv.page.roster[..12], local);
            finish("joined", None, Some(person.clone())).await;
        }
        Err(e) => {
            eprintln!("thin: invite: joined but the page did not open: {e}");
            finish("open-failed", Some(e), Some(person.clone())).await;
        }
    }
}

fn arg(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn note_webhook_arg(args: &[String], has_url: bool) -> Result<Option<&str>, &'static str> {
    let Some(i) = args.iter().position(|a| a == "--note-webhook") else {
        return if has_url {
            Err("NINA_NOTE_WEBHOOK_URL requires --note-webhook <file>")
        } else {
            Ok(None)
        };
    };
    let path = args
        .get(i + 1)
        .map(String::as_str)
        .filter(|s| !s.is_empty() && !s.starts_with('-'))
        .ok_or("--note-webhook requires a handler file")?;
    if !has_url {
        return Err("--note-webhook requires NINA_NOTE_WEBHOOK_URL");
    }
    Ok(Some(path))
}

#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "literate_thin=info".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        eprintln!(
            "literate-thin — headless Nina client + agent bridge\n\
             \n\
             required:\n\
             \x20 --host <keeper endpoint id>     (or --invite carrying one)\n\
             options:\n\
             \x20 --relay <relay url>            e.g. http://localhost:54465; absent: public relay fallback\n\
             \x20 --state <path>                 state file (default ./thin-state.json)\n\
             \x20 --memory <path>               verbatim event memory db (default <state>.memory.db)\n\
             \x20 --no-memory                  do not open the event memory\n\
             \x20 --port <n>                    agent bridge port (default 4414)\n\
             \x20 --no-bridge                   do not start the agent bridge\n\
             \x20 --name <display name>         presence name (default thin-<id>)\n\
             \x20 --note-webhook <file>         run a local Mimas handler on incoming notes\n\
             \x20 --request-webhook <file>      serve a Mimas handler on a systemd socket\n\
             \x20 --eyes <bridge url>           proxy renderer ops to this /agent/issue\n\
             \x20 --reach <roster id>           open only pages that society roster reaches\n\
             \x20 --invite <file|paste>          accept a nina-agent-invite after linking\n\
             \x20 (an invite's relay/host ticket fill --relay/--host/--ticket)\n\
             "
        );
        return;
    }
    let note_webhook = note_webhook_arg(&args, std::env::var_os("NINA_NOTE_WEBHOOK_URL").is_some())
        .unwrap_or_else(|err| {
            eprintln!("thin: note webhook: {err}");
            std::process::exit(2);
        });
    let invite = match arg(&args, "--invite") {
        Some(raw) => match invite::load_invite(&raw) {
            Ok(inv) => Some(inv),
            Err(e) => {
                eprintln!("thin: bad --invite: {e}");
                std::process::exit(2);
            }
        },
        None => None,
    };
    let Some(host_id) = arg(&args, "--host").or_else(|| invite.as_ref().map(|i| i.host.id.clone())) else {
        eprintln!("thin: --host <endpoint id> required (or --invite carrying one)");
        std::process::exit(2);
    };
    // A dev/test invite usually carries its local relay. When it does
    // not, the N0 preset already means iroh's public relay mode — the
    // same fallback the browser documents — so the paste still carries
    // enough to reach a production host.
    let relay = arg(&args, "--relay")
        .or_else(|| invite.as_ref().map(|i| i.host.relay.clone()).filter(|r| !r.is_empty()))
        .unwrap_or_default();
    let relay_url = if relay.is_empty() {
        None
    } else {
        Some(relay.parse::<iroh::RelayUrl>().unwrap_or_else(|e| {
            eprintln!("thin: bad --relay: {e}");
            std::process::exit(2);
        }))
    };
    let state_path =
        PathBuf::from(arg(&args, "--state").unwrap_or_else(|| "thin-state.json".into()));
    let port: u16 = arg(&args, "--port")
        .and_then(|p| p.parse().ok())
        .unwrap_or(4414);
    let eyes = arg(&args, "--eyes");

    // Boot the core — replaying state may take a moment for big logs.
    let who = Who {
        tab: format!("thin-{}", &rand_hex(4)),
        name: arg(&args, "--name").unwrap_or_else(|| "thin".into()),
        hue: (rand32()[0] as f64) * 360.0 / 255.0,
    };
    let device_secret = {
        // The endpoint binds the device secret so remote_id == device,
        // exactly what `Endpoint.bindKeyed(relay, secret)` gives the
        // browser (`session.ts` `hub.start(target, secret, …)`).
        let st: Persisted = std::fs::read(&state_path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if st.device_secret.is_empty() {
            literate_seal::hex_lower(&rand32())
        } else {
            st.device_secret
        }
    };
    let secret_bytes = literate_seal::unhex(&device_secret)
        .ok()
        .and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok())
        .unwrap_or_else(rand32);
    let secret = iroh::SecretKey::from_bytes(&secret_bytes);
    let mut epb = iroh::Endpoint::builder(iroh::endpoint::presets::N0)
        .alpns(vec![
            ALPN.to_vec(),
            literate_sqlite_repo::DATA_QUERY_ALPN.to_vec(),
        ])
        .secret_key(secret);
    if let Some(url) = relay_url.clone() {
        epb = epb.relay_mode(iroh::RelayMode::custom([url]));
    }
    let ep = match epb.bind().await
    {
        Ok(ep) => ep,
        Err(e) => {
            eprintln!("thin: endpoint bind: {e}");
            std::process::exit(1);
        }
    };
    mesh::init(&ep).await;
    let agent_name = who.name.clone();
    let mut core = match Core::load(state_path.clone(), host_id.clone(), who, &device_secret) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("thin: state load: {e}");
            std::process::exit(1);
        }
    };
    // One secret drives both the keyring and the endpoint, so
    // `remote_id == device` holds like the browser's bindKeyed pair.
    core.st.device_secret = device_secret.clone();
    let bridge_token = httpd::bridge_token(&device_secret);
    if !args.iter().any(|arg| arg == "--no-memory") {
        let default_memory = {
            let name = state_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("thin-state.json");
            state_path.with_file_name(format!("{name}.memory.db"))
        };
        let memory_path = arg(&args, "--memory").map(PathBuf::from).unwrap_or(default_memory);
        let mut secrets = vec![device_secret.clone(), bridge_token.clone()];
        if let Some(kc) = core.kr.keycard_hex() {
            secrets.push(kc);
        }
        if let Some(ticket) = arg(&args, "--ticket") {
            secrets.push(ticket);
        }
        let session = format!("thin-{}-{}", now_ms(), rand_hex(4));
        match memory::Memory::open(&memory_path, session, secrets) {
            Ok(mem) => {
                let boot = json!({
                    "type": "boot", "thin": true, "version": "thin-0.1",
                    "device": core.device(), "port": port, "name": agent_name.clone(),
                    "host": host_id.clone(), "relay": relay.clone(),
                    "state": state_path.display().to_string(),
                    "memory": memory_path.display().to_string(),
                });
                if let Err(e) = mem.append("boot", "thin", boot) {
                    eprintln!("thin: memory boot event not appended: {e}");
                }
                core.memory = Some(Arc::new(mem));
            }
            Err(e) => {
                eprintln!("thin: memory disabled: {e}");
            }
        }
    }
    eprintln!(
        "thin: device {}… endpoint {}",
        &core.device()[..core.device().len().min(12)],
        ep.id()
    );
    let core = Arc::new(Mutex::new(core));
    let webhook_gate = webhook::send_gate();
    if args.iter().any(|arg| arg == "--request-webhook") {
        #[cfg(unix)]
        {
            let path = arg(&args, "--request-webhook")
                .filter(|path| !path.is_empty() && !path.starts_with('-'));
            let person = core.lock().await.person.clone();
            let server = path
                .as_deref()
                .ok_or("--request-webhook requires a handler file")
                .and_then(|path| {
                    request_webhook::Server::load(
                        path,
                        &state_path,
                        ops::new(core.clone(), None),
                        person.as_deref(),
                        webhook_gate.clone(),
                    )
                })
                .unwrap_or_else(|err| {
                    eprintln!("thin: request webhook: {err}");
                    std::process::exit(2);
                });
            tokio::spawn(async move {
                if server.run().await.is_err() {
                    eprintln!("thin: request webhook socket stopped");
                    std::process::exit(1);
                }
            });
        }
        #[cfg(not(unix))]
        {
            eprintln!("thin: request webhook needs a Unix socket from systemd");
            std::process::exit(2);
        }
    }
    if let Some(path) = note_webhook {
        match webhook::Hook::load(path, core.lock().await.person.as_deref(), webhook_gate) {
            Ok(hook) => {
                tokio::spawn(hook.run(ops::new(core.clone(), None)));
            }
            Err(err) => {
                eprintln!("thin: note webhook: {err}");
                std::process::exit(2);
            }
        }
    }

    // `--ticket` is the keeper's full EndpointAddr (postcard+b64url,
    // what library.json serves); `--host` alone builds id+relay.
    let addr = match arg(&args, "--ticket").or_else(|| invite.as_ref().map(|i| i.host.ticket.clone()).filter(|t| !t.is_empty())) {
        Some(t) => {
            let bytes = data_encoding::BASE64URL_NOPAD
                .decode(t.as_bytes())
                .unwrap_or_else(|e| {
                    eprintln!("thin: bad --ticket: {e}");
                    std::process::exit(2);
                });
            postcard::from_bytes(&bytes).unwrap_or_else(|e| {
                eprintln!("thin: bad --ticket addr: {e}");
                std::process::exit(2);
            })
        }
        None => {
            let peer_id: iroh::EndpointId = host_id.parse().unwrap_or_else(|e| {
                eprintln!("thin: bad --host id: {e}");
                std::process::exit(2);
            });
            match relay_url.clone() {
                Some(url) => iroh::EndpointAddr::new(peer_id).with_relay_url(url),
                None => iroh::EndpointAddr::new(peer_id),
            }
        }
    };
    core.lock().await.reach = arg(&args, "--reach");
    let sqlite_bridge = Arc::new(sqlite::SqliteBridge::for_device(core.lock().await.device()));
    tokio::spawn(sqlite::serve_data_query_endpoint(
        ep.clone(),
        core.clone(),
        sqlite_bridge.clone(),
    ));
    tokio::spawn(link_supervisor(core.clone(), ep, addr));
    tokio::spawn(retry_unsynced(core.clone()));
    tokio::spawn(flush_idle(core.clone()));
    if let Some(inv) = invite {
        tokio::spawn(join_invite(core.clone(), inv, agent_name));
    }
    if args.iter().any(|arg| arg == "--no-bridge") {
        std::future::pending::<()>().await;
    } else {
        httpd::serve(core, port, eyes, bridge_token, sqlite_bridge).await;
    }
}

#[test]
fn note_webhook_requires_both_handler_and_url() {
    let parse = |args: &[&str], has_url| {
        let args = args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        note_webhook_arg(&args, has_url).map(|path| path.map(str::to_owned))
    };
    assert_eq!(parse(&[], false), Ok(None));
    assert!(parse(&[], true).is_err());
    assert!(parse(&["--note-webhook"], true).is_err());
    assert!(parse(&["--note-webhook", "--host", "key"], true).is_err());
    assert!(parse(&["--note-webhook", "handler.mimas"], false).is_err());
    assert_eq!(
        parse(&["--note-webhook", "handler.mimas"], true),
        Ok(Some("handler.mimas".into()))
    );
}

/// Push every doc whose last push failed, every 15 s while the link is
/// up, until the keeper acks it (`push` clears the entry on the ack). A
/// relink is covered within one tick, and the list is saved, so a
/// restart keeps retrying. A page not served since the restart is served
/// first, so the push sends only what the host lacks. Before this loop a
/// failed push waited for the next write to the same page.
// r[impl thin.write.retry]
/// `NINA_THIN_EAGER_DOC_SAVE=1`: save the doc snapshot on every push, as
/// before the idle flush. Kept so a measurement can compare both.
fn eager_doc_save() -> bool {
    static EAGER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *EAGER.get_or_init(|| std::env::var("NINA_THIN_EAGER_DOC_SAVE").is_ok_and(|v| v == "1"))
}

/// Flush deferred doc saves once the agent bridge has been quiet for
/// `SAVE_IDLE_MS`. `persist` skips the flush while ops run, so without
/// this tick a quiet thin would hold a dirty doc until the next frame.
async fn flush_idle(core: Arc<Mutex<Core>>) {
    loop {
        tokio::time::sleep(std::time::Duration::from_millis(1_000)).await;
        let mut c = core.lock().await;
        if !c.save_deferred.is_empty()
            && c.last_op.elapsed() >= std::time::Duration::from_millis(SAVE_IDLE_MS)
        {
            c.persist();
        }
    }
}

async fn retry_unsynced(core: Arc<Mutex<Core>>) {
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(15)).await;
        let todo: Vec<(String, String, bool)> = {
            let c = core.lock().await;
            if !c.link_up {
                continue;
            }
            c.st.unsynced
                .keys()
                .filter_map(|l| {
                    c.docs
                        .get(l)
                        .map(|d| (l.clone(), d.roster.clone(), c.subs.contains_key(&d.roster)))
                })
                .collect()
        };
        for (local, roster, served) in todo {
            if !served && !roster.is_empty() {
                Core::serve(&core, &roster).await;
            }
            let res = Core::push(&core, &local).await;
            let mut c = core.lock().await;
            match res {
                Ok(()) => {
                    c.emit(json!({"type": "doc", "kind": "pushed", "page": local, "retried": true}))
                }
                Err(e) => {
                    if c.st.unsynced.contains_key(&local) {
                        c.st.unsynced.insert(local.clone(), e);
                    }
                }
            }
        }
    }
}

pub(crate) fn message_attachments(value: Option<&Value>) -> Option<Vec<Value>> {
    value.and_then(Value::as_array).filter(|items| !items.is_empty()).cloned()
}

/// A post's plaintext → `(what, text, pri, attachments)`. The note wire format is JSON
/// `{"t":"note","text":…}` — the shape the browser's session reads —
/// so a thin and a browser body hear each other. Other JSON posts (a
/// browser `soc` envelope, a `shared` invite, a `report`) answer their
/// `t` with the raw body; a body that is not JSON is a bare-text note
/// from an older thin. `pri` is the sender's wake class
/// (🔔/wake-tiering: `"batch"` holds the note for the digest, anything
/// else wakes); absent on posts that carry none.
pub fn read_post(pt: &[u8]) -> (String, String, Option<String>, Option<Vec<Value>>) {
    let s = String::from_utf8_lossy(pt).into_owned();
    match serde_json::from_str::<Value>(&s) {
        Ok(Value::Object(m)) => {
            let t = m
                .get("t")
                .and_then(Value::as_str)
                .unwrap_or("json")
                .to_string();
            let pri = m
                .get("pri")
                .and_then(Value::as_str)
                .map(str::to_string);
            match (t.as_str(), m.get("text").and_then(Value::as_str)) {
                ("note", Some(text)) => (t, text.to_string(), pri, message_attachments(m.get("attachments"))),
                _ => (t, s, pri, None),
            }
        }
        _ => ("text".into(), s, None, None),
    }
}

#[cfg(test)]
impl Core {
    /// A doc-holding test core: a real keyring (capability tests need
    /// real roster roles), no link, no persisted file.
    pub(crate) fn for_test(kr: Keyring, person: Option<String>) -> Core {
        let (events, _) = broadcast::channel(64);
        Core {
            path: PathBuf::new(),
            kr,
            st: Persisted {
                device_secret: rand_hex(32),
                tab_nonce: rand_hex(16),
                ..Persisted::default()
            },
            person,
            who: Who {
                tab: "t".into(),
                name: "thin".into(),
                hue: 0.0,
            },
            host_id: String::new(),
            applied: BTreeSet::new(),
            pending_ops: HashMap::new(),
            watching: BTreeSet::new(),
            watch_pending: BTreeSet::new(),
            subs: HashMap::new(),
            foreign: HashMap::new(),
            peer_people: HashMap::new(),
            docs: HashMap::new(),
            by_roster: HashMap::new(),
            projections: HashMap::new(),
            resolved: HashMap::new(),
            link: None,
            link_up: false,
            link_since: None,
            last_frame: None,
            last_down: None,
            close_why: None,
            host_person: String::new(),
            host_name: String::new(),
            host_devnet: true,
            reach: None,
            serve_seq: 0,
            tag_seq: 0,
            asks: Asks {
                roster: HashMap::new(),
                write: HashMap::new(),
                name: HashMap::new(),
                handle: HashMap::new(),
                tag: HashMap::new(),
                blob: HashMap::new(),
            },
            roster_waits: HashMap::new(),
            serve_waits: HashMap::new(),
            events,
            memory: None,
            last_card: None,
            implicit_current: false,
            inbox: Vec::new(),
            orel_in: Vec::new(),
            orel_sent: std::collections::HashMap::new(),
            pending_soc: Vec::new(),
            stalls: stalls::Stalls::default(),
            save_deferred: BTreeSet::new(),
            doc_saved: HashMap::new(),
            last_persist: std::cell::Cell::new(std::time::Instant::now()),
            last_op: std::time::Instant::now() - std::time::Duration::from_secs(60),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn who() -> Who {
        Who {
            tab: "t".into(),
            name: "thin".into(),
            hue: 0.0,
        }
    }

    fn state_path() -> PathBuf {
        std::env::temp_dir().join(format!("thin-fold-{}.json", rand_hex(4)))
    }

    fn live_page(peer: u64, text: &str) -> Page {
        let mut p = Page::empty().unwrap();
        p.set_peer_id(peer).unwrap();
        p.add_card(0.0, 0.0, 100.0, "md", text).unwrap();
        p
    }

    fn page_save(peer: u64, text: &str) -> String {
        let mut p = live_page(peer, text);
        b64(&p.save())
    }

    fn texts(d: &Doc) -> Vec<String> {
        d.page.cards().iter().map(|c| c.text.clone()).collect()
    }

    // r[verify blob.parts]: a parted `blob` serve joins before the waiter
    // sees it, in any arrival order; `noblob` answers None; a blob nobody
    // asked for is dropped.
    #[test]
    fn a_parted_blob_answer_joins_for_its_waiter() {
        let path = state_path();
        let mut c = Core::load(path.clone(), "host".into(), who(), &rand_hex(32)).unwrap();
        let whole = b64(b"the music of the primes");
        let (a, b) = whole.split_at(10);
        let (tx, mut rx) = oneshot::channel();
        c.asks
            .blob
            .entry("sid".into())
            .or_default()
            .waiters
            .push(tx);
        c.on_frame(Frame::Blob {
            hash: "sid".into(),
            bytes: b.into(),
            part: Some(1),
            parts: Some(2),
            tag: None,
            capability: None,
            push: false,
        });
        assert!(rx.try_recv().is_err(), "half a blob must not resolve");
        c.on_frame(Frame::Blob {
            hash: "sid".into(),
            bytes: a.into(),
            part: Some(0),
            parts: Some(2),
            tag: None,
            capability: None,
            push: false,
        });
        assert_eq!(
            rx.try_recv().unwrap().as_deref(),
            Some(&b"the music of the primes"[..])
        );
        assert!(c.asks.blob.is_empty());

        let (tx, mut rx) = oneshot::channel();
        c.asks
            .blob
            .entry("gone".into())
            .or_default()
            .waiters
            .push(tx);
        c.on_frame(Frame::Noblob {
            hash: "gone".into(),
        });
        assert_eq!(rx.try_recv().unwrap(), None);

        c.on_frame(Frame::Blob {
            hash: "unasked".into(),
            bytes: whole,
            part: None,
            parts: None,
            tag: None,
            capability: None,
            push: false,
        });
        assert!(c.asks.blob.is_empty());
        let _ = std::fs::remove_file(path);
    }

    // 🚪/one-page-one-link item 1: a roster that grew two live bindings
    // keeps one. `by_roster` naming the mirror still picks the owned
    // sibling as canonical; the stray's unique work merges in, its
    // unsynced marker and `current` ride onto the canonical doc, and
    // the drop is a loud event naming all three ids.
    // r[verify sync.one-local]
    #[test]
    fn a_stray_mirror_folds_into_the_owned_doc() {
        let r = "aa".repeat(32);
        let path = state_path();
        let secret = rand_hex(32);
        let mut c = Core::load(path.clone(), "host".into(), who(), &secret).unwrap();
        let owned = Doc {
            page: live_page(11, "kept"),
            local: "p-own".into(),
            roster: r.clone(),
            name: "zine".into(),
        };
        let mirror = Doc {
            page: live_page(22, "stray work"),
            local: "library-mir".into(),
            roster: r.clone(),
            name: "market".into(),
        };
        c.docs.insert("p-own".into(), owned);
        c.docs.insert("library-mir".into(), mirror);
        // A stale pick left pointing at the mirror — the fold must
        // still land the writes on the owned doc.
        c.by_roster.insert(r.clone(), "library-mir".into());
        c.st.docs.insert(
            "library-mir".into(),
            DocState {
                roster: r.clone(),
                name: "market".into(),
                save: Arc::new(page_save(22, "stray work")),
            },
        );
        c.st.current = Some("library-mir".into());
        c.st.unsynced
            .insert("library-mir".into(), "link down".into());
        let mut rx = c.events.subscribe();

        let folded = c.fold_strays();
        assert_eq!(
            folded,
            vec![("library-mir".to_string(), "p-own".to_string())]
        );
        let ev = rx.try_recv().expect("a fold event");
        assert_eq!(ev["kind"], json!("fold"));
        assert_eq!(ev["stray"], json!("library-mir"));
        assert_eq!(ev["canonical"], json!("p-own"));
        assert_eq!(ev["roster"], json!(r));

        assert!(!c.docs.contains_key("library-mir"));
        assert!(!c.st.docs.contains_key("library-mir"));
        let texts = texts(&c.docs["p-own"]);
        assert!(texts.contains(&"kept".to_string()), "{texts:?}");
        assert!(texts.contains(&"stray work".to_string()), "{texts:?}");
        assert_eq!(c.by_roster[&r], "p-own");
        assert_eq!(c.st.current.as_deref(), Some("p-own"));
        assert_eq!(
            c.st.unsynced.get("p-own").map(String::as_str),
            Some("link down")
        );
        assert!(!c.st.unsynced.contains_key("library-mir"));
        let _ = std::fs::remove_file(&path);
    }

    // 🚪/one-page-one-link item 1: a state file saved before the rule —
    // two locals on one roster — folds during load, before anything
    // reads the docs map. An unpaired doc is untouched.
    // r[verify sync.one-local]
    #[test]
    fn a_persisted_pair_folds_at_boot() {
        let r = "bb".repeat(32);
        let r2 = "cc".repeat(32);
        let path = state_path();
        let secret = rand_hex(32);
        let st = json!({
            "device_secret": secret,
            "docs": {
                "library-mir": {"roster": r, "name": "market", "save": page_save(22, "mirror work")},
                "p-own": {"roster": r, "name": "zine", "save": page_save(11, "kept")},
                "p-other": {"roster": r2, "name": "other", "save": ""},
            },
            "current": "library-mir",
            "unsynced": {"library-mir": "offline"},
        });
        std::fs::write(&path, st.to_string()).unwrap();

        let c = Core::load(path.clone(), "host".into(), who(), &secret).unwrap();
        assert!(c.docs.contains_key("p-own"));
        assert!(!c.docs.contains_key("library-mir"));
        assert!(
            c.docs.contains_key("p-other"),
            "an unpaired doc is untouched"
        );
        let texts = texts(&c.docs["p-own"]);
        assert!(texts.contains(&"kept".to_string()), "{texts:?}");
        assert!(texts.contains(&"mirror work".to_string()), "{texts:?}");
        assert_eq!(c.by_roster.get(&r).map(String::as_str), Some("p-own"));
        assert_eq!(c.by_roster.get(&r2).map(String::as_str), Some("p-other"));
        assert_eq!(c.st.current.as_deref(), Some("p-own"));
        assert_eq!(
            c.st.unsynced.get("p-own").map(String::as_str),
            Some("offline")
        );
        // And the fold persisted: a reload never sees the stray. The
        // write runs on the thin-persist thread — poll until it lands.
        let mut folded = false;
        for _ in 0..200 {
            if let Ok(st2) =
                serde_json::from_slice::<Persisted>(&std::fs::read(&path).unwrap_or_default())
            {
                if !st2.docs.contains_key("library-mir") {
                    folded = true;
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(folded, "the background persist dropped the stray doc");
        let _ = std::fs::remove_file(&path);
    }

    // 🚪/one-page-one-link item 1: a birth that landed while the link
    // was down resends its ops on the next hello, and the rosterok
    // takes it off the pending list.
    // r[verify sync.one-local]
    #[test]
    fn a_queued_birth_resends_on_relink() {
        let path = state_path();
        let secret = rand_hex(32);
        let mut c = Core::load(path.clone(), "host".into(), who(), &secret).unwrap();
        // A real signed genesis — minted and applied exactly the way
        // `birth_named`'s offline branch does it.
        c.kr.new_person("thin", 1).unwrap();
        let born = c.kr.new_roster("", false, 2).unwrap();
        let v: Value = serde_json::from_str(&born).unwrap();
        let roster = v["id"].as_str().unwrap().to_string();
        let op = v["op"].clone();
        c.apply_ops(&roster, std::slice::from_ref(&op)).unwrap();
        c.st.pending_births.insert(roster.clone());

        let (tx, mut rx) = mpsc::unbounded_channel();
        c.link = Some(tx);
        c.on_hello(Some("host".into()), who(), false);
        let mut resent = false;
        while let Ok(bytes) = rx.try_recv() {
            if let Ok(Frame::Roster { id, .. }) = Frame::decode(&bytes) {
                if id == roster {
                    resent = true;
                }
            }
        }
        assert!(resent, "the queued birth's ops resend on relink");
        c.on_frame(Frame::RosterOk {
            id: roster.clone(),
            seq: 0,
        });
        assert!(!c.st.pending_births.contains(&roster));
        let _ = std::fs::remove_file(&path);
    }

    /// Bob's core plus a second keyring (alice) that can seal notes to
    /// him: alice holds bob's person roster, as the keeper would relay
    /// it to her.
    fn post_rig() -> (Core, Keyring, String, PathBuf) {
        let path = state_path();
        let secret = rand_hex(32);
        let mut c = Core::load(path.clone(), "host".into(), who(), &secret).unwrap();
        c.kr.new_person("bob", 1).unwrap();
        let bob = c.kr.person().unwrap();
        let mut a = Keyring::new(&rand_hex(32)).unwrap();
        a.new_person("alice", 1).unwrap();
        a.apply(&bob, &c.kr.ops_from(&bob, 0).unwrap()).unwrap();
        (c, a, bob, path)
    }

    fn post_from(a: &Keyring, bob: &str, pt: &[u8]) -> proto::Post {
        // A fresh stamp per post: (id, at) repeats dedup as replays.
        use std::sync::atomic::{AtomicI64, Ordering};
        static AT: AtomicI64 = AtomicI64::new(1000);
        proto::Post {
            to: bob.to_string(),
            body: a.seal_post(bob, pt).unwrap(),
            from: Some("alice-dev".into()),
            at: Some(AT.fetch_add(1, Ordering::SeqCst)),
            person: Some("alice-person".into()),
            id: Some(AT.fetch_add(1, Ordering::SeqCst)),
        }
    }

    #[test]
    fn a_note_picture_reference_survives_inbox_delivery() {
        let (mut c, a, bob, path) = post_rig();
        let picture = json!({"hash": "a".repeat(64), "scope": "b".repeat(64), "mime": "image/png", "size": 42});
        let note = json!({"t": "note", "text": "Picture", "picture": picture});
        c.on_post(post_from(&a, &bob, note.to_string().as_bytes()));
        assert_eq!(c.inbox.last().unwrap()["picture"], picture);
        assert_eq!(c.inbox.last().unwrap()["text"], "Picture");
        let mut bad = note;
        bad["picture"]["mime"] = json!("image/svg+xml");
        c.on_post(post_from(&a, &bob, bad.to_string().as_bytes()));
        assert!(c.inbox.last().unwrap().get("picture").is_none());
        let _ = std::fs::remove_file(path);
    }

    // 🔔/wake-tiering: a note sealed with `pri:"batch"` buffers with
    // its class, and the ring event carries it — what await-wake
    // classes the note by. A plain note carries no `pri`.
    // r[verify society.wake-tiering.wire]
    #[test]
    fn a_batch_note_rings_with_its_class() {
        let (mut c, a, bob, path) = post_rig();
        let mut rx = c.events.subscribe();
        c.on_post(post_from(&a, &bob, br#"{"t":"note","text":"gossip","pri":"batch"}"#));
        let e = c.inbox.last().expect("the note buffers");
        assert_eq!(e["pri"], json!("batch"));
        assert_eq!(e["what"], json!("note"));
        assert_eq!(e["text"], json!("gossip"));
        let ev = rx.try_recv().expect("a plain note still rings");
        assert_eq!(ev["type"], json!("note"));
        assert_eq!(ev["pri"], json!("batch"));
        assert_eq!(ev["text"], json!("gossip"));

        c.on_post(post_from(&a, &bob, br#"{"t":"note","text":"a direct ask"}"#));
        let e = c.inbox.last().unwrap();
        assert!(e.get("pri").is_none(), "no pri key rides a plain note");
        let ev = rx.try_recv().unwrap();
        assert!(ev.get("pri").is_none());
        let _ = std::fs::remove_file(&path);
    }

    // 🔔/wake-tiering: machine sync traffic never rings. An orel offer
    // still buffers for `inbox` and still queues for the sync pass;
    // it just never wakes a resident.
    // r[verify society.wake-tiering.orel-silent]
    #[test]
    fn an_orel_post_never_rings() {
        let (mut c, a, bob, path) = post_rig();
        let mut rx = c.events.subscribe();
        let body = json!({"t": "orel", "roster": "ff".repeat(32), "peers": [3], "bytes": "AA"})
            .to_string();
        c.on_post(post_from(&a, &bob, body.as_bytes()));
        let e = c.inbox.last().expect("the offer still buffers");
        assert_eq!(e["what"], json!("orel"));
        assert_eq!(c.orel_in.len(), 1, "the sync pass still gets it");
        assert!(
            rx.try_recv().is_err(),
            "an orel offer must not ring the watch ring"
        );
        let _ = std::fs::remove_file(&path);
    }
}
