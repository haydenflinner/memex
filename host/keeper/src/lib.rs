//! literate-keeper. The host engine (`docs/network.md`).
//!
//! A host is a blind store-and-forward node. It holds:
//!   - **rosters**. Every person, group and page roster it is sent,
//!     verified op by op through `literate-seal`'s rules and served to
//!     anyone who knows the id;
//!   - **sealed logs**. Each page's envelopes in arrival order, served
//!     verbatim to devices whose person can read the page;
//!   - **handles** and **names**. The first-come handle registry and
//!     per-person page names (`literate-names`);
//!   - **inboxes**. Sealed notes to persons, kept a week;
//!   - **blobs**. Content-addressed bytes; the hash is the capability.
//!
//! It can't read a page. It checks signatures and roles so it can refuse
//! spam, but every reader re-checks everything; the host is trusted only
//! to order appends and to stay up. The keeper is this engine run by the
//! `keeper` person, always on.
//!
//! Persistence is one directory:
//!   identity.key        the host device's seed (ed25519, mode 600). Its
//!                       iroh endpoint key; the keeper's keycard derives
//!                       from it
//!   keeper.db           everything else. One sqlite file (WAL)

pub mod admin;
pub mod agents_relay;
pub mod atproto;
pub mod billing;
pub mod dial;
pub mod erase;
pub mod federation;
pub mod http;
pub mod keytrans;
pub mod link;
pub mod moderation;
pub mod mls;
pub mod names;
pub mod page_tunnel;
pub mod proto;
pub mod push;
pub mod ringpush;
pub mod sealed;
pub mod sealedlog;
pub mod split;

pub use link::{LinkTx, LINK_QUEUE_CAP};
pub use moderation::TdKind;

pub use proto::{
    b64, encode_bounded, link_sub_bytes, read_frame, unb64, write_frame, write_raw, Frame, Handle,
    LinkProof, Name, Obj, Op, Post, ReadError, Who, WriteError, ALPN, FRAME_BUDGET, MAX_FRAME,
};

use literate_ledger::{self as ledger, Book, Entry as TxEntry, Tx};
use literate_seal::boxkey::{BoxKey, History};
use literate_seal::cap;
use literate_seal::identity::IdentityKey;
use literate_seal::roster::{self, Body, Kind, Mode, Principal, Recipient, Role, Roster};
use literate_store::identity::Identity;
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use moderation::hex64_runs;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::Path;
use std::time::{Duration, Instant};

/// A person's own pages, their friends' social pages (presence) and
/// their chat threads each take one.
const MAX_SUBS_PER_VISITOR: usize = 256;
/// Rosters one link may watch.
const MAX_WATCHES: usize = 4096;
/// Ticks (100ms) between full sub sweeps, `tick` otherwise visits
/// only woken pages and mid-serve subs (G-4).
const SWEEP_TICKS: u32 = 50;
/// A `sub`'s claim is 24 bytes (position ‖ generation ‖ serve, 32
/// base64 chars). Anything longer is refused before the decode.
const MAX_TIP_B64: usize = 64;
/// Handle and name records each fan into storage; one per second per
/// link keeps claim-toggling from being a write amplifier.
const RECORD_COOLDOWN: Duration = Duration::from_millis(1000);
/// Jacks a new person starts with. A `pay` from the host's own person
/// at their genesis (`--welcome N`; 0 grants none).
pub const WELCOME_JACKS: u64 = 5;
/// Transactions one link may send per minute. A hold and its post
/// come back to back, so the handle cooldown is the wrong meter.
const MAX_TX_PER_MIN: u32 = 60;
/// Inbound frames per second per link before the link is dropped.
pub const MAX_FRAME_RATE: u32 = 100;
/// Refusal fingerprints remembered per peer. A `sub` sweep of fake
/// page ids can't grow the map without bound; oldest evicts.
const MAX_DENY_STAMPS: usize = 256;
/// Content-addressed blobs ride `blob` frames. Pin modules are KBs
/// and a zarr chunk is typically single-digit MBs, but datasets go
/// bigger; a GiB covers them while `part`/`parts` slicing keeps every
/// frame under the wire ceiling.
const MAX_BLOB_BYTES: usize = 1024 * 1024 * 1024;
/// A `blob` put split across `part`/`parts` frames joins here (proto.rs
/// `Blob`): inbound buffered b64 per peer before the assembly is
/// refused. Just over the blob ceiling.
const MAX_BLOB_ASM_BYTES: usize = MAX_BLOB_BYTES + (64 << 20);
/// Open `blob` part assemblies one peer may hold at once.
const MAX_BLOB_ASMS: usize = 2;
/// Base64 buffered in part assemblies across every link together. The
/// keeper unit runs under `MemoryMax=3072M` and a join copies its
/// buffer twice more, so this bounds that memory for the host, not per
/// link (audit 2026-12-04 C1). A parted put bigger than this is
/// refused; big files travel as 4 MiB blobs (`bigfile.ts` FILE_PART).
const MAX_BLOB_ASM_TOTAL: usize = 256 << 20;
/// The unpaid pool splits this many ways between link sources: the
/// persons that arrived from one source hold at most `pool / N` (H1).
const SOURCE_POOL_SHARES: u64 = 8;
/// A `blob` part that doesn't follow within this window abandons the
/// assembly. The sender re-parts on its retry.
const BLOB_ASM_STALE: Duration = Duration::from_secs(60);
/// Distinct `part`/`parts` counts a blob's assembly accepts. Matches
/// the client assembler's `MAX_PARTS` (frameparts.ts).
const MAX_BLOB_PARTS: u32 = 256;
/// A `getblob` for a hash already answered inside this window is
/// dropped.
const BWANT_COOLDOWN: Duration = Duration::from_millis(2000);
/// Distinct blob hashes one peer may ask about before eviction.
const MAX_BLOB_WANTS: usize = 256;
/// Hashes one `touch` frame may refresh.
pub const MAX_TOUCH: usize = 256;
/// Most rows one `blobsof` answer lists (about 220 KB of JSON).
pub const MAX_BLOB_LIST: usize = 2000;

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}
/// A sealed blob's id: `s` + 64 hex (docs/warc.md D9). Its own
/// namespace, so a sealed put can never claim a plaintext content hash.
fn is_sealed_id(s: &str) -> bool {
    s.strip_prefix('s').is_some_and(is_hex64)
}
fn is_blob_id(s: &str) -> bool {
    is_hex64(s) || is_sealed_id(s)
}
/// `posts` / objects TTL sweep cadence. Blobs have no TTL: a blob
/// stays until its putter deletes it (`on_delblobs`).
const SWEEP_EVERY_MS: i64 = 3_600_000;
/// A single envelope. CRDT deltas inside; 1 MiB covers a real bake
/// while bounding one frame (clients slice at 768 KiB). Bigger is
/// refused at ingest with `deny{hint:"size"}` and never stored.
const MAX_SEAL_FRAME: usize = 1024 * 1024;
/// Most envelopes one `span` check may cover. The client asks in far
/// smaller pieces; this is the abuse ceiling for a database scan.
const MAX_SPAN_CONFIRM: u64 = 4096;
/// Sealed-log serving is paced (K-5): a sub's next chunk is queued
/// only while the link holds less than this many unsent bytes.
const BULK_LOW_WATER: usize = 4 << 20;
/// One sealed bulk frame stays small enough that tagged control
/// traffic behind it meets a bounded drain, even while a long catch-up
/// is streaming. This is a serving granularity, not the transport
/// ceiling (`FRAME_BUDGET` still bounds every frame).
const SEALED_CHUNK_BUDGET: usize = 2 << 20;
/// Per-transport write bounds, one minute window. The floor under the
/// per-person meter: fresh persons cost a new-key token to mint, but
/// they all cross the same transport.
const EP_SEAL_WUPDS_PER_MIN: u32 = 600;
const EP_SEAL_BYTES_PER_MIN: u64 = 64 << 20;
/// One roster op, encoded. A rotation wrapping to thousands of members
/// stays well under it.
const MAX_OP_BYTES: usize = 1 << 20;
/// Roster ops one signer (a person, a keycard, a link) may append per
/// minute. Counted on the host, not on the link: a reconnect used to
/// start a fresh window (audit 2026-12-04 C2).
const ROSTER_OPS_PER_MIN: u32 = 240;
/// Roster bytes charged to one owner: a person for their own roster,
/// the creator for a group or page (like `OWNER_SEALED_BYTES`). Every op
/// stays in RAM (`Roster.ops`) and replays at boot, so this and
/// `ROSTER_GLOBAL_BYTES` bound the keeper's memory, which nothing did
/// before (audit 2026-12-04 C2). A rotation to a thousand members is
/// about 100 KB.
const OWNER_ROSTER_BYTES: u64 = 16 << 20;
const PAID_OWNER_ROSTER_BYTES: u64 = 256 << 20;
/// Roster bytes on the host in all. Sized under the unit's
/// `MemoryMax=3072M` with room for the in-memory timelines.
const ROSTER_GLOBAL_BYTES: u64 = 512 << 20;
/// Groups and pages one person may create. A million, the same as the
/// published names a person may hold; `MAX_ROSTERS` (about 1.05 million)
/// still bounds the host as a whole.
const MAX_CREATED_PER_PERSON: usize = 1_000_000;
/// Rosters the host holds in all.
const MAX_ROSTERS: usize = 1 << 20;
/// Inbox bounds (K-1's shape: refuse when full, never evict another
/// sender's notes). A note older than a week is dead.
const POST_TTL_MS: i64 = 7 * 86_400_000;
const MAX_POST_BYTES: usize = 64 * 1024;
const MAX_POSTS_PER_PERSON: usize = 256;
const MAX_POSTS_PER_PAIR: usize = 32;
const MAX_POSTS_BYTES: usize = 64 << 20;
const MAX_SENDER_POST_BYTES: usize = 2 << 20;
/// Notes waiting from one link source (an IPv4 address, an IPv6 /64,
/// a relay-reported address) in one inbox, and bytes waiting from it in
/// all. Persons are cheap to mint from one source, so the per-person
/// caps alone let one source fill an inbox or the host's note pool
/// (audit 2026-12-04 C3). A link with no source skips these.
const MAX_POSTS_PER_SOURCE_BOX: usize = 64;
const MAX_SOURCE_POST_BYTES: usize = 8 << 20;
/// A `chat` body. A b64 envelope.
const MAX_CHAT_BYTES: usize = 8 * 1024;
/// Chat lines kept per page. An in-memory tail only.
const MAX_CHAT_TAIL: usize = 64;
/// Handles or persons one `lookup` may ask about.
const MAX_LOOKUP: usize = 64;
/// Channel objects (docs/channels.md): a serialized `Obj` record, its
/// `value` string, live objects per person and per (channel, person),
/// puts per link per minute, channels one link may tune, and how long
/// a tombstone still answers `stale` for replays after it's swept.
const MAX_OBJ_REC: usize = 512 * 1024;
const MAX_OBJ_VALUE: usize = 256 * 1024;
const MAX_OBJS_PER_PERSON: usize = 1024;
const MAX_OBJS_PER_CHAN_PERSON: usize = 256;
const OBJ_PUTS_PER_MIN: u32 = 120;
const MAX_TUNES: usize = 512;
const OBJ_GONE_TTL_MS: i64 = 30 * 86_400_000;
/// K-4: first-time persons take a token from one global bucket before
/// they create state. Device keys cost nothing and browsers reach the
/// host through the relay, so the remote address isn't a usable
/// per-client handle; this bounds how fast fresh persons can fill the
/// tables instead.
const NEW_KEYS_PER_MIN: f64 = 30.0;
const NEW_KEYS_BURST: f64 = 120.0;
/// The host-wide backstop over every source's bucket, so the roster
/// table still fills slowly when many sources mint at once.
const NEW_KEYS_HOST_PER_MIN: f64 = 240.0;
const NEW_KEYS_HOST_BURST: f64 = 960.0;
/// Source buckets kept at once. Full (idle) ones go first.
const MAX_KEY_SOURCES: usize = 4096;
/// Endpoint addresses the relay reported, kept at once.
const MAX_RELAY_ADDRS: usize = 200_000;
/// How long a relay-reported address names its endpoint's source.
const RELAY_ADDR_TTL_MS: i64 = 86_400_000;

/// A link source for an IP address: `ip:<v4>`, or `ip6:<the /64>`,
/// which one host or one home usually holds.
pub fn ip_source(ip: std::net::IpAddr) -> String {
    match ip.to_canonical() {
        std::net::IpAddr::V4(v4) => format!("ip:{v4}"),
        std::net::IpAddr::V6(v6) => {
            let s = v6.segments();
            format!("ip6:{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
        }
    }
}
/// K-2: sealed storage caps. Every log together, and one owner's
/// (a page's creator is charged for its frames, whoever wrote them).
const SEALED_GLOBAL_BYTES: u64 = 16 << 30;
const OWNER_SEALED_BYTES: u64 = 1 << 30;
/// A presence datagram, the app's cursor/hello/bye Msg, is a small
/// JSON object; nothing it legitimately carries nears this.
const MAX_DGRAM_BYTES: usize = 4 * 1024;
/// Presence relays per link refill one per this. The app's own ~20Hz
/// cursor rate, so a real cursor never drops while a flooder's ceiling
/// stays low.
const DGRAM_MIN_GAP: Duration = Duration::from_millis(50);
/// …with a few in hand, so a `here` beacon doesn't eat the cursor move
/// sent right after it.
const DGRAM_BURST: f32 = 4.0;

#[cfg(test)]
thread_local! {
    static TEST_NOW_MS: std::cell::Cell<Option<i64>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn with_frozen_clock<R>(t: i64, f: impl FnOnce() -> R) -> R {
    struct Guard(Option<i64>);
    impl Drop for Guard {
        fn drop(&mut self) {
            TEST_NOW_MS.with(|c| c.set(self.0));
        }
    }
    let prev = TEST_NOW_MS.with(|c| c.replace(Some(t)));
    let _g = Guard(prev);
    f()
}

/// Unix milliseconds.
fn now_ms() -> i64 {
    #[cfg(test)]
    if let Some(t) = TEST_NOW_MS.with(|c| c.get()) {
        return t;
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 'YYYY-MM' of a unix-ms timestamp. The monthly window the puts
/// counter resets on (civil-from-days, no chrono dep).
fn month_of(now_ms: i64) -> String {
    let days = now_ms.div_euclid(86_400_000);
    // Hinnant's civil_from_days: days since epoch → (y, m, d).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}")
}

/// Where an outbound frame goes.
#[derive(Debug)]
pub enum To {
    Peer(String),
    All,
    /// Send the frame, then drop the link's sender, the writer drains
    /// its queue and exits, taking the connection down with it.
    Close(String),
}

#[derive(Debug)]
pub struct Out {
    pub to: To,
    pub frame: Frame,
}

fn to_peer(id: &str, frame: Frame) -> Out {
    Out {
        to: To::Peer(id.to_string()),
        frame,
    }
}

fn deny(id: &str, key: &str, hint: &str) -> Vec<Out> {
    vec![to_peer(
        id,
        Frame::Deny {
            key: key.to_string(),
            hint: Some(hint.to_string()),
            seq: None,
            at: None,
            tag: None,
            id: None,
            used: None,
            cap: None,
        },
    )]
}

/// A refused `put`, echoing the envelope's head id when it parsed.
fn deny_put(id: &str, key: &str, hint: &str, env: Option<String>) -> Vec<Out> {
    vec![to_peer(
        id,
        Frame::Deny {
            key: key.to_string(),
            hint: Some(hint.to_string()),
            seq: None,
            at: None,
            tag: None,
            id: env,
            used: None,
            cap: None,
        },
    )]
}

/// `deny` echoing a tagged request's tag. The refusal reaches the
/// tagged ask rather than timing out on the client.
fn deny_tagged(id: &str, key: &str, hint: &str, tag: Option<String>) -> Vec<Out> {
    vec![to_peer(
        id,
        Frame::Deny {
            key: key.to_string(),
            hint: Some(hint.to_string()),
            seq: None,
            at: None,
            tag,
            id: None,
            used: None,
            cap: None,
        },
    )]
}

/// A refused blob put that names the limit it hit (`hint`: `quota`,
/// `pool`, `disk` or `puts`), what is used and the cap. A put fits when
/// `used` + its bytes stays at or under `cap`.
fn deny_full(id: &str, hash: &str, hint: &str, used: u64, cap: u64) -> Vec<Out> {
    vec![to_peer(
        id,
        Frame::Deny {
            key: format!("blob:{hash}"),
            hint: Some(hint.to_string()),
            seq: None,
            at: None,
            tag: None,
            id: None,
            used: Some(used),
            cap: Some(cap),
        },
    )]
}

/// Serve `bytes` for `hash`: one `blob` frame, or `part`/`parts` frames
/// when the base64 wouldn't fit `FRAME_BUDGET` (proto.rs `Blob`). The
/// client's assembler joins them back into the same `blob` frame.
/// r[impl blob.parts]
fn blob_frames(id: &str, hash: &str, bytes: &[u8]) -> Vec<Out> {
    let enc = b64(bytes);
    // `part`/`parts` print at most 3 digits under MAX_BLOB_PARTS, the
    // small margin covers the digits and the field names.
    let piece = FRAME_BUDGET - 512;
    if enc.len() <= piece {
        return vec![to_peer(
            id,
            Frame::Blob {
                hash: hash.to_string(),
                bytes: enc,
                part: None,
                parts: None,
                tag: None,
                capability: None,
                push: false,
            },
        )];
    }
    let n = enc.len().div_ceil(piece) as u32;
    enc.as_bytes()
        .chunks(piece)
        .enumerate()
        .map(|(i, c)| {
            to_peer(
                id,
                Frame::Blob {
                    hash: hash.to_string(),
                    bytes: String::from_utf8_lossy(c).into_owned(),
                    part: Some(i as u32),
                    parts: Some(n),
                    tag: None,
                    capability: None,
                    push: false,
                },
            )
        })
        .collect()
}


/// Pre-v7 databases kept notes under a plain rowid, which SQLite hands
/// out again once the highest row is deleted (an ack). Rebuild the
/// table with an AUTOINCREMENT `id` (the old rowid carried over), so a
/// note id is never reused. The sequence starts 1000 past the highest
/// surviving id: ids above it may have been issued and acked already.
// r[impl keeper.post.id-unique]
fn posts_never_reuse_ids(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    let sql: String = db.query_row(
        "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'posts'",
        [],
        |r| r.get(0),
    )?;
    if sql.contains("AUTOINCREMENT") {
        return Ok(());
    }
    db.execute_batch(
        "BEGIN;
         CREATE TABLE posts_v7 (
             id        INTEGER PRIMARY KEY AUTOINCREMENT,
             to_person TEXT NOT NULL,
             from_dev  TEXT NOT NULL,
             body      TEXT NOT NULL,
             at        INTEGER NOT NULL,
             tag       TEXT NOT NULL DEFAULT ''
         );
         INSERT INTO posts_v7 (id, to_person, from_dev, body, at, tag)
             SELECT rowid, to_person, from_dev, body, at, tag FROM posts;
         DROP TABLE posts;
         ALTER TABLE posts_v7 RENAME TO posts;
         CREATE INDEX posts_to ON posts (to_person, at);
         CREATE INDEX posts_tag ON posts (from_dev, tag);
         UPDATE sqlite_sequence SET seq = (SELECT COALESCE(MAX(id), 0) + 1000 FROM posts)
             WHERE name = 'posts';
         INSERT INTO sqlite_sequence (name, seq)
             SELECT 'posts', 1000 WHERE NOT EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = 'posts');
         COMMIT;",
    )
}

fn to_io(e: rusqlite::Error) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::Other, format!("sqlite: {e}"))
}

/// `[u32 LE len][blob]`. The frame form a client's unframe reads.
fn frame_blob(blob: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + blob.len());
    out.extend_from_slice(&(blob.len() as u32).to_le_bytes());
    out.extend_from_slice(blob);
    out
}

/// Why a roster op was refused, as the `deny` hint.
fn refusal(e: literate_seal::Error) -> String {
    match e {
        literate_seal::Error::Refused(why) => why.to_string(),
        literate_seal::Error::BadSig => "bad signature".into(),
        other => other.to_string(),
    }
}

struct Sub {
    /// Log position served through — starts at the client's own claim
    /// (on_sub, `sealed::claim`). Short of the page's end, the sub is
    /// stale and `tick` serves it.
    at: u64,
    /// First push after `sub` always answers, even with no new frames,
    /// an empty `bytes` tells the reader it's current.
    answer: bool,
    /// The client's id for the `sub` this serve answers, echoed in
    /// every chunk's tip (`sealed::tip`).
    serve: u64,
    /// The bearer link this sub reads through (a proven `LinkProof`),
    /// when the device's person isn't a member.
    link: Option<String>,
}

struct Peer {
    who: Who,
    /// The person this device belongs to, from the person rosters,
    /// what every read gate asks about.
    person: Option<String>,
    subs: HashMap<String, Sub>,
    /// Insertion order for `subs`, at the cap the *oldest* sub is
    /// evicted rather than refusing the new one silently. May hold
    /// stale keys, pop until a removal lands.
    sub_order: VecDeque<String>,
    /// Rosters whose new ops this link hears.
    watches: HashSet<String>,
    /// Hears new posts to its person live (after an `inbox`).
    inbox: bool,
    /// Channels this link tunes (v6), new objects posted to one push
    /// to it as `obj` frames.
    tunes: HashSet<String>,
    last_record: Option<Instant>,
    /// (window start ms, channel objects stored in it).
    obj_rate: (i64, u32),
    /// key → hint of the last `deny` sent, a repeat `sub` with nothing
    /// new to show gets silence, not another deny.
    deny_stamps: HashMap<String, String>,
    deny_order: VecDeque<String>,
    /// Blob hashes this peer asked for, and when.
    getblob_at: HashMap<String, Instant>,
    /// `blob` puts arriving as `part`/`parts` frames, by blob hash.
    blob_parts: HashMap<String, BlobAsm>,
    /// When the presence budget last refilled, and what's in it.
    dgram_at: Instant,
    dgram_tokens: f32,
    /// Where the link comes from, as the connection layer can see it
    /// (`set_source`): `ip:<addr>`, `relay:<host>`, `webrtc`, or empty.
    source: String,
    /// The generation of the conn whose `hi` made this entry
    /// (`on_link_hi`), 0 when the caller has none. A device that
    /// re-dials has two conns for a moment, and only the newest one's
    /// leave may end the entry.
    link: u64,
    /// When this link last sent a frame (ms). A ring goes out as a push
    /// too unless one of the owner's links was heard lately.
    heard: i64,
    /// Last verified `agent.read` Keycard used to authorize live Story Deck
    /// approval pushes over `iroh` (re-verified before each fan-out).
    agent_watch_keycard: Option<String>,
}

/// One in-flight `blob` part assembly: pieces in order, joined at the
/// count. `at` is the last part's arrival. Stale assemblies drop.
struct BlobAsm {
    parts: u32,
    next: u32,
    /// Base64 chars buffered so far (the inbound-memory bound).
    size: usize,
    pieces: Vec<String>,
    at: Instant,
}

/// Running tallies behind the inbox caps (bytes = body len).
#[derive(Default)]
struct PostCount {
    /// person → (notes held, notes per sender device).
    boxes: HashMap<String, (usize, HashMap<String, usize>)>,
    by_from: HashMap<String, usize>,
    /// (person, source) → notes held; source → bytes held.
    src_box: HashMap<(String, String), usize>,
    by_src: HashMap<String, usize>,
    bytes: usize,
}

impl PostCount {
    fn line(&mut self, to: &str, from: &str, src: &str, n: usize, add: bool) {
        if !src.is_empty() {
            let k = (to.to_string(), src.to_string());
            let sb = self.src_box.entry(k.clone()).or_default();
            let bs = self.by_src.entry(src.to_string()).or_default();
            if add {
                *sb += 1;
                *bs += n;
            } else {
                *sb = sb.saturating_sub(1);
                *bs = bs.saturating_sub(n);
            }
            if *sb == 0 {
                self.src_box.remove(&k);
            }
            if self.by_src.get(src) == Some(&0) {
                self.by_src.remove(src);
            }
        }
        let bx = self.boxes.entry(to.to_string()).or_default();
        let pf = bx.1.entry(from.to_string()).or_default();
        let bf = self.by_from.entry(from.to_string()).or_default();
        if add {
            bx.0 += 1;
            *pf += 1;
            *bf += n;
            self.bytes += n;
        } else {
            bx.0 = bx.0.saturating_sub(1);
            *pf = pf.saturating_sub(1);
            *bf = bf.saturating_sub(n);
            self.bytes = self.bytes.saturating_sub(n);
        }
        if *pf == 0 {
            bx.1.remove(from);
        }
        if bx.0 == 0 {
            self.boxes.remove(to);
        }
        if self.by_from.get(from) == Some(&0) {
            self.by_from.remove(from);
        }
    }

    fn admit(&self, to: &str, from: &str, src: &str, n: usize) -> bool {
        self.refuse(to, from, src, n).is_none()
    }

    /// Which inbox cap a note of `n` bytes would break, as a reason code
    /// and the counts that say how far over: `None` when it fits. One
    /// word ("full") for four caps sent senders retrying blind.
    fn refuse(&self, to: &str, from: &str, src: &str, n: usize) -> Option<(&'static str, String)> {
        if !src.is_empty() {
            let held = self.src_box.get(&(to.to_string(), src.to_string())).copied().unwrap_or(0);
            if held >= MAX_POSTS_PER_SOURCE_BOX {
                return Some(("source", format!("{held}/{MAX_POSTS_PER_SOURCE_BOX} notes from your network already wait in their inbox")));
            }
            let bytes = self.by_src.get(src).copied().unwrap_or(0);
            if bytes + n > MAX_SOURCE_POST_BYTES {
                return Some(("source-bytes", format!("notes from your network hold {bytes} of {MAX_SOURCE_POST_BYTES} bytes")));
            }
        }
        let (lines, per) = self
            .boxes
            .get(to)
            .map_or((0, 0), |b| (b.0, b.1.get(from).copied().unwrap_or(0)));
        let mine = self.by_from.get(from).copied().unwrap_or(0);
        if lines >= MAX_POSTS_PER_PERSON {
            Some(("box", format!("their inbox holds {lines}/{MAX_POSTS_PER_PERSON} notes")))
        } else if per >= MAX_POSTS_PER_PAIR {
            Some(("pair", format!("{per}/{MAX_POSTS_PER_PAIR} of your notes already wait in their inbox")))
        } else if self.bytes + n > MAX_POSTS_BYTES {
            Some(("bytes", format!("the keeper holds {} of {MAX_POSTS_BYTES} note bytes", self.bytes)))
        } else if mine + n > MAX_SENDER_POST_BYTES {
            Some(("sender-bytes", format!("your waiting notes hold {mine} of {MAX_SENDER_POST_BYTES} bytes")))
        } else {
            None
        }
    }
}

/// Operator-visible transport counters for live host links. Process-local
/// measurements: endpoint ids and path classes only, never payloads.
#[derive(Default)]
pub struct TransportMetrics {
    links_total: u64,
    initial: std::collections::BTreeMap<String, u64>,
    current: std::collections::BTreeMap<String, u64>,
    upgrades: std::collections::BTreeMap<String, u64>,
    downgrades: u64,
    upgrade_ms_total: u64,
    upgrade_ms_count: u64,
    upgrade_ms_max: u64,
    closed_never_direct_relay: u64,
    closed_direct: u64,
    closed_after_downgrade: u64,
    path_events_lagged: u64,
    /// Downgrades off a direct path that had held for less than
    /// [`FLAP_MS`]: a WebRTC channel that keeps dying young.
    flaps: u64,
}

fn direct_kind(kind: &str) -> bool {
    kind == "webrtc" || kind == "ip"
}

/// A direct path that drops sooner than this after it was selected is a
/// flap. Matches the browser's repair ladder (`host/net/src/ladder.rs`
/// `STABLE_MS`), so both ends count the same event.
pub const FLAP_MS: u64 = 30_000;

/// Is a downgrade after `direct_for_ms` on the direct path a flap?
// r[impl keeper.transport.flaps]
pub fn is_flap(direct_for_ms: u64) -> bool {
    direct_for_ms < FLAP_MS
}

impl TransportMetrics {
    fn bump(map: &mut std::collections::BTreeMap<String, u64>, kind: &str, delta: i64) {
        let n = map.entry(kind.to_string()).or_default();
        if delta < 0 { *n = n.saturating_sub((-delta) as u64) } else { *n += delta as u64 }
    }

    pub fn transport_initial(&mut self, kind: &str) {
        self.links_total += 1;
        Self::bump(&mut self.initial, kind, 1);
        Self::bump(&mut self.current, kind, 1);
    }

    pub fn transport_selected(&mut self, old: &str, new: &str, ms: u64) {
        Self::bump(&mut self.current, old, -1);
        Self::bump(&mut self.current, new, 1);
        if !direct_kind(old) && direct_kind(new) {
            Self::bump(&mut self.upgrades, new, 1);
            self.upgrade_ms_count += 1;
            self.upgrade_ms_total += ms;
            self.upgrade_ms_max = self.upgrade_ms_max.max(ms);
        } else if direct_kind(old) && !direct_kind(new) {
            self.downgrades += 1;
        }
    }

    pub fn transport_closed(&mut self, kind: &str, ever_direct: bool) {
        Self::bump(&mut self.current, kind, -1);
        if ever_direct && direct_kind(kind) { self.closed_direct += 1 }
        else if ever_direct { self.closed_after_downgrade += 1 }
        else if kind == "relay" { self.closed_never_direct_relay += 1 }
    }

    pub fn transport_lagged(&mut self) { self.path_events_lagged += 1; }

    /// A direct path dropped back to the relay after `direct_for_ms`.
    /// Counted beside `transport_selected`'s downgrade.
    pub fn transport_direct_lost(&mut self, direct_for_ms: u64) {
        if is_flap(direct_for_ms) {
            self.flaps += 1;
        }
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "links_total": self.links_total,
            "initial": self.initial,
            "current": self.current,
            "upgrades": self.upgrades,
            "downgrades": self.downgrades,
            "upgrade_ms": {
                "count": self.upgrade_ms_count,
                "avg": if self.upgrade_ms_count == 0 { serde_json::Value::Null } else { (self.upgrade_ms_total / self.upgrade_ms_count).into() },
                "max": self.upgrade_ms_max,
            },
            "closed": {
                "never_direct_relay": self.closed_never_direct_relay,
                "direct": self.closed_direct,
                "after_downgrade": self.closed_after_downgrade,
            },
            "path_events_lagged": self.path_events_lagged,
            "flaps": self.flaps,
        })
    }
}

pub struct World {
    db: Connection,
    ident: Identity,
    /// The host's own device key, and the person it belongs to.
    device: IdentityKey,
    person: String,
    who: String,
    peers: HashMap<String, Peer>,
    rosters: HashMap<String, Roster>,
    /// device → person, over every person roster's current devices. A
    /// device belongs to at most one person here.
    devices: HashMap<String, String>,
    /// Groups and pages each person created.
    created: HashMap<String, usize>,
    /// Roster op windows by signer: (window start ms, ops in it).
    roster_rate: HashMap<String, (i64, u32)>,
    /// Roster bytes by owner (`roster_owner`), and on the host in all.
    roster_bytes: HashMap<String, u64>,
    roster_total: u64,
    /// index page id → the person whose genesis named it. Only that
    /// person may create a page under it.
    indexes: HashMap<String, String>,
    /// Page id → its sealed log's bookkeeping.
    logs: HashMap<String, sealed::Log>,
    handles: BTreeMap<String, Handle>,
    /// Confusable skeleton (`names::confusable_skeleton`) → the held
    /// handles with it. A fresh claim whose skeleton another person
    /// holds is refused as a look-alike.
    handle_skel: HashMap<String, Vec<String>>,
    /// (person, name) → its latest record (an unpublish stays as a
    /// tombstone, so an older publish can't replay).
    names: BTreeMap<(String, String), Name>,
    /// Channel objects. (Person, id) → (seq, sig, at, gone) for dedup
    /// and per-person counts (live rows only). The records themselves
    /// live in `objects`/`obj_chans` on disk; discovery reads them there.
    obj_seqs: BTreeMap<(String, String), (u64, String, i64, bool)>,
    obj_counts: HashMap<String, usize>,
    /// Dial extensions (`dial.rs`): canonical number → the person whose
    /// live `dial.ext.<N>` record holds it. Rebuilt from `objects` at
    /// open; the first stored claim wins.
    dial_owners: BTreeMap<String, String>,
    operator_grant: Option<dial::Grant>,
    /// The VAPID public key a device subscribes to Web Push with, from
    /// `vapid.key` in the state dir (made at open when absent).
    vapid_public: Option<String>,
    /// Ring pushes owed, drained by the IO shell (`take_ring_pushes`).
    ring_pushes: Vec<ringpush::RingPush>,
    /// Per owner, when the last ring pushes went out (rate cap).
    ring_sent: HashMap<String, VecDeque<i64>>,
    /// Per ring record (caller, id), when it was last pushed, so a
    /// caller that refreshes its ring does not push again.
    ring_seen: HashMap<(String, String), i64>,
    /// Key-transparency chain tip and length, replayed from `keytrans`
    /// at open and advanced only after the object's store transaction commits.
    keytrans_tip: String,
    keytrans_seq: u64,
    posts: PostCount,
    /// Chat tail per page, relayed, never stored in the doc.
    /// (from, at, body).
    chat: BTreeMap<String, VecDeque<(String, i64, String)>>,
    /// When the hourly sweeps last ran (ms).
    swept: i64,
    meta_dirty: bool,
    /// Paid-account enforcement (`--billing`): blob storage checks
    /// `paid`/`usage`, billing.rs is the policy doc. Off by default:
    /// a self-hosted keeper caps every account at `blob_cap` instead.
    billing: bool,
    /// `--blob-cap`: one account's blob bytes when billing is off.
    blob_cap: u64,
    /// `--blob-pool`: the unpaid accounts' blob bytes together.
    blob_pool: u64,
    /// `--disk-floor`: a blob put that would leave less free space than
    /// this on the state dir's filesystem is refused.
    disk_floor: u64,
    /// The state dir's filesystem as (size, free) bytes (main.rs
    /// installs a statvfs probe; absent = no disk check, as in tests).
    disk: Option<DiskProbe>,
    /// The last `touched` stamp given out. Stamps only grow, so blobs
    /// touched in one pass keep the order the client sent them in.
    stamp_at: i64,
    /// `--devnet`: tell clients that publish means public-read here.
    devnet: bool,
    /// Accounts (person ids; a bare device id before it is one) with a
    /// paid plan, loaded from `accounts` at open,
    /// written through on every Stripe webhook / admin comp.
    paid: HashSet<String>,
    /// account → blob accounting (`account_use` is the disk copy).
    usage: HashMap<String, Usage>,
    /// Per-transport write meter: (window start ms, envelopes, bytes).
    ep_rate: HashMap<String, (i64, u32, u64)>,
    /// Unsent bytes queued on a link's writer (main.rs installs it;
    /// absent = 0, as in tests). Paces sealed-log serving.
    backlog: Option<BacklogProbe>,
    /// Bulk chunk bytes emitted per peer during the current `on_frame`
    /// / `tick` call, not yet visible to the probe.
    bulk_out: HashMap<String, usize>,
    /// Encoded sealed `chunk` frame bytes emitted since this keeper
    /// process opened its world (operator/e2e accounting).
    sealed_chunk_out_bytes: u64,
    /// Pages whose log grew (or whose readers changed) since the last
    /// `tick`, their subscribers are the only ones a tick looks at.
    woke: HashSet<String>,
    /// `(peer, page)` subs still short of the end after their last push.
    busy: HashSet<(String, String)>,
    since_sweep: u32,
    /// The `wipe` hint of the roster frame being appended, if any.
    wipe_hint: Option<proto::WipeHint>,
    /// K-2: bytes held by every sealed log, and per page owner.
    sealed_total: u64,
    owner_bytes: HashMap<String, u64>,
    /// K-4: the host-wide first-time-person bucket. (Tokens, last
    /// refill ms).
    new_keys: (f64, i64),
    /// K-4 per source: each link source's own new-person bucket, so one
    /// script can't drain the host's for everyone (`set_source`).
    new_key_src: HashMap<String, (f64, i64)>,
    /// K-12: live `vfs_blobs` bytes per putter, kept in step so a put
    /// never scans the table.
    vfs_bytes: HashMap<String, u64>,
    vfs_total: u64,
    /// Unpaid accounts that hold more blob bytes than their own cap (a
    /// lapsed paid account, or a cap the operator lowered). Their bytes
    /// past the cap stay out of the shared pool (`vfs_free_bytes`).
    /// Small: a put past the cap is refused, so only a cap change or a
    /// lapse puts an account here.
    vfs_over: HashSet<String>,
    /// The jacks ledger: `ledger` rows replayed at open. The host's own
    /// person is the issuer.
    book: Book,
    /// Why the ledger stopped taking entries, a row at open that no
    /// longer accounted. Served as it stands; an operator decides.
    ledger_frozen: Option<String>,
    /// Links that asked for their account, they hear new entries live.
    ledger_peers: HashSet<String>,
    /// When the earliest open hold expires; `tick` voids past it.
    ledger_due: i64,
    /// Frames made outside `on_frame`/`tick` (a mint from the operator's
    /// listener), sent on the next tick.
    queued: Vec<Out>,
    /// Jacks granted to each new person (`WELCOME_JACKS`; 0 = none).
    welcome: u64,
    /// Per-link transaction meter: (window start ms, sent in it).
    tx_rate: HashMap<String, (i64, u32)>,
    /// Persons banned host-wide (`moderation.rs`, the `bans` table).
    bans: HashSet<String>,
    /// Names, pages and blobs an operator took down (`takedowns`).
    takedowns: HashSet<(TdKind, String)>,
    /// Refusals per account since start, by kind, for the operator.
    hits: HashMap<String, BTreeMap<String, u64>>,
    /// person → (keeper ms, source) of its genesis, from `arrivals`.
    arrivals: HashMap<String, (i64, String)>,
    /// endpoint id → (source, ms): the client address the relay
    /// reported when that endpoint connected to it (`relay_access`).
    relay_addrs: HashMap<String, (String, i64)>,
    /// Persons who deleted their own account (`erase.rs`, the
    /// `gone_persons` table): their links, records and ops are refused.
    gone: HashSet<String>,
    /// Process-local transport measurements for operator stats.
    pub transport: TransportMetrics,
    /// `iroh` 1.6.0 mobile Story Deck approval relay (`memex.agents.v1`).
    pub agents_relay: agents_relay::AgentRelay,
    /// Ephemeral per-session HTTPS/HTTP/WebSocket/TCP tunnels for live Memex pages.
    pub page_tunnels: page_tunnel::PageTunnelRegistry,
}

/// Reports the unsent bytes queued for a link (by remote id).
pub type BacklogProbe = Box<dyn Fn(&str) -> usize + Send + Sync>;
/// Reports the state dir's filesystem as (size, free) bytes.
pub type DiskProbe = Box<dyn Fn() -> Option<(u64, u64)> + Send + Sync>;

/// One row of `account_use`, held in memory and written through.
#[derive(Default, Clone)]
struct Usage {
    bytes: u64,
    puts: u64,
    /// 'YYYY-MM' of the window `puts` counts in.
    month: String,
    /// First crossing of the cap, nonzero while over.
    over_at: i64,
}

impl World {
    /// Open (or create) a keeper directory.
    pub fn open(dir: &Path, who: &str) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let ident = Identity::load_or_create(dir)
            .map_err(|e| std::io::Error::new(e.kind(), format!("identity: {e}")))?;
        let db = Connection::open(dir.join("keeper.db")).map_err(to_io)?;
        db.pragma_update(None, "journal_mode", "WAL")
            .map_err(to_io)?;
        db.pragma_update(None, "synchronous", "NORMAL")
            .map_err(to_io)?;
        // A deleted row's bytes are overwritten, not left in free pages
        // (erase.rs). It costs a write of the deleted bytes.
        // r[impl keeper.delete.real]
        db.pragma_update(None, "secure_delete", "ON")
            .map_err(to_io)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(to_io)?;
        db.execute_batch(
            // The registries of the claim/caps/member-set model are gone
            // (persisted formats change freely; there's no installed base).
            "DROP TABLE IF EXISTS pages;
             DROP TABLE IF EXISTS page_frames;
             DROP TABLE IF EXISTS owners;
             DROP TABLE IF EXISTS uclaims;
             DROP TABLE IF EXISTS uclaim_hw;
             DROP TABLE IF EXISTS pubs;
             DROP TABLE IF EXISTS shared_by;
             DROP TABLE IF EXISTS enc_pages;
             DROP TABLE IF EXISTS enc_members;
             DROP TABLE IF EXISTS enc_readers;
             DROP TABLE IF EXISTS prekeys;
             DROP TABLE IF EXISTS wrap_mail;
             DROP TABLE IF EXISTS pending_mail;
             -- WITHOUT ROWID on the text-keyed tables: the row lives in
             -- the PK btree directly.
             CREATE TABLE IF NOT EXISTS rosters (
                 id    TEXT NOT NULL,
                 seq   INTEGER NOT NULL,
                 kind  TEXT NOT NULL,
                 op    TEXT NOT NULL,
                 PRIMARY KEY (id, seq)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS logs (
                 page   TEXT PRIMARY KEY,
                 owner  TEXT NOT NULL,
                 base   INTEGER NOT NULL DEFAULT 0,
                 gen    INTEGER NOT NULL
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS handles (
                 handle TEXT PRIMARY KEY,
                 rec    TEXT NOT NULL
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS names (
                 person TEXT NOT NULL,
                 name   TEXT NOT NULL,
                 rec    TEXT NOT NULL,
                 PRIMARY KEY (person, name)
             ) WITHOUT ROWID;
             -- `id` is a note's name on the wire (`ack` frees by it).
             -- AUTOINCREMENT: a plain rowid is reused once the highest
             -- row is acked, and a client that dedupes by id then drops
             -- the next note as a repeat (2026-11-20: residents slept
             -- through every note).
             CREATE TABLE IF NOT EXISTS posts (
                 id        INTEGER PRIMARY KEY AUTOINCREMENT,
                 to_person TEXT NOT NULL,
                 from_dev  TEXT NOT NULL,
                 body      TEXT NOT NULL,
                 at        INTEGER NOT NULL,
                 -- The sender's idempotency key ('' for pre-v5 puts): a
                 -- replay of a tagged post answers `postok` and adds nothing.
                 tag       TEXT NOT NULL DEFAULT ''
             );
             CREATE INDEX IF NOT EXISTS posts_to ON posts (to_person, at);
             CREATE INDEX IF NOT EXISTS posts_tag ON posts (from_dev, tag);
             -- Channel objects (v6): the latest record per (person, id)
             -- — `rec` carries the signature and the host's `at` stamp;
             -- `gone` tombstones stay so older records can't replay.
             CREATE TABLE IF NOT EXISTS objects (
                 person TEXT NOT NULL,
                 id     TEXT NOT NULL,
                 seq    INTEGER NOT NULL,
                 at     INTEGER NOT NULL,
                 gone   INTEGER NOT NULL DEFAULT 0,
                 rec    TEXT NOT NULL,
                 PRIMARY KEY (person, id)
             ) WITHOUT ROWID;
             -- The reverse index a `tune` reads: which (person, id)
             -- objects name a channel, in store order.
             CREATE TABLE IF NOT EXISTS obj_chans (
                 chan   TEXT NOT NULL,
                 person TEXT NOT NULL,
                 id     TEXT NOT NULL,
                 at     INTEGER NOT NULL,
                 PRIMARY KEY (chan, person, id)
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS obj_chans_at ON obj_chans (chan, at);
             -- The public key-transparency log (sec.keys.transparency):
             -- append-only, one row per accepted `#keys` channel object.
             CREATE TABLE IF NOT EXISTS keytrans (
                 seq     INTEGER PRIMARY KEY CHECK(seq > 0),
                 prev    TEXT NOT NULL,
                 payload TEXT NOT NULL,
                 at      INTEGER NOT NULL,
                 hash    TEXT NOT NULL,
                 person  TEXT NOT NULL,
                 objid   TEXT NOT NULL,
                 objseq  INTEGER NOT NULL
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS keytrans_obj ON keytrans (person, objid, objseq);
             CREATE TABLE IF NOT EXISTS meta (
                 k  TEXT PRIMARY KEY,
                 v  TEXT NOT NULL
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS vfs_blobs (
                 hash        TEXT PRIMARY KEY,
                 bytes       BLOB NOT NULL,
                 -- Last put/serve/touch (last-access stats).
                 touched     INTEGER NOT NULL DEFAULT 0,
                 -- The device that put it — the account charged.
                 putter      TEXT NOT NULL DEFAULT ''
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS vfs_blobs_touched ON vfs_blobs (touched);
             CREATE INDEX IF NOT EXISTS vfs_blobs_putter ON vfs_blobs (putter, touched);
             -- The jacks ledger: one row per admitted transaction, in
             -- order, replayed through literate-ledger at open. `pfrom`
             -- and `pto` are the two persons, for the account listing.
             CREATE TABLE IF NOT EXISTS ledger (
                 seq   INTEGER PRIMARY KEY,
                 id    TEXT NOT NULL UNIQUE,
                 at    INTEGER NOT NULL,
                 pfrom TEXT NOT NULL,
                 pto   TEXT NOT NULL,
                 tx    TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS ledger_from ON ledger (pfrom, seq);
             CREATE INDEX IF NOT EXISTS ledger_to ON ledger (pto, seq);
             -- Paid accounts: written by the Stripe webhook (or a sqlite
             -- INSERT for a comp); read only when --billing is on.
             CREATE TABLE IF NOT EXISTS accounts (
                 pk       TEXT PRIMARY KEY,
                 customer TEXT NOT NULL DEFAULT '',
                 sub      TEXT NOT NULL DEFAULT '',
                 updated  INTEGER NOT NULL DEFAULT 0
             ) WITHOUT ROWID;
             -- K-9: the last Stripe event applied per subscription.
             CREATE TABLE IF NOT EXISTS billing_events (
                 sub     TEXT PRIMARY KEY,
                 created INTEGER NOT NULL,
                 unpaid  INTEGER NOT NULL
             ) WITHOUT ROWID;
             -- Per-account blob accounting.
             CREATE TABLE IF NOT EXISTS account_use (
                 pk      TEXT PRIMARY KEY,
                 bytes   INTEGER NOT NULL DEFAULT 0,
                 puts    INTEGER NOT NULL DEFAULT 0,
                 month   TEXT NOT NULL DEFAULT '',
                 over_at INTEGER NOT NULL DEFAULT 0
             ) WITHOUT ROWID;",
        )
        .map_err(to_io)?;
        sealedlog::create(&db).map_err(to_io)?;
        moderation::create(&db).map_err(to_io)?;
        erase::create(&db).map_err(to_io)?;
        admin::create(&db).map_err(to_io)?;
        push::create(&db).map_err(to_io)?;
        mls::create(&db).map_err(to_io)?;
        federation::create(&db).map_err(to_io)?;
        // Pre-v5 databases: the post idempotency key (CREATE TABLE above
        // only shapes a fresh world).
        let _ = db.execute(
            "ALTER TABLE posts ADD COLUMN tag TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _ = db.execute(
            "CREATE INDEX IF NOT EXISTS posts_tag ON posts (from_dev, tag)",
            [],
        );
        posts_never_reuse_ids(&db).map_err(to_io)?;
        // The inbox caps count a note against its sending person, not
        // its device: devices are free to add (audit 2026-12-04 C3).
        // '' on older rows: they count against `from_dev` as before.
        let _ = db.execute(
            "ALTER TABLE posts ADD COLUMN sender TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _ = db.execute(
            "ALTER TABLE posts ADD COLUMN src TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _vapid = push::vapid_load_or_create(dir)?;
        let device = IdentityKey::from_seed(&ident.seed());
        let person = keeper_keycard(&ident.seed()).device_id();
        let mut w = World {
            book: Book::new(&person),
            ledger_frozen: None,
            ledger_peers: HashSet::new(),
            ledger_due: i64::MAX,
            queued: Vec::new(),
            welcome: WELCOME_JACKS,
            tx_rate: HashMap::new(),
            db,
            device,
            person,
            ident,
            who: who.to_string(),
            peers: HashMap::new(),
            rosters: HashMap::new(),
            devices: HashMap::new(),
            created: HashMap::new(),
            roster_rate: HashMap::new(),
            roster_bytes: HashMap::new(),
            roster_total: 0,
            indexes: HashMap::new(),
            logs: HashMap::new(),
            handles: BTreeMap::new(),
            handle_skel: HashMap::new(),
            names: BTreeMap::new(),
            obj_seqs: BTreeMap::new(),
            obj_counts: HashMap::new(),
            dial_owners: BTreeMap::new(),
            operator_grant: None,
            vapid_public: push::vapid_load_or_create(dir).ok().map(|v| v.public),
            ring_pushes: Vec::new(),
            ring_sent: HashMap::new(),
            ring_seen: HashMap::new(),
            keytrans_tip: keytrans::ZERO_HASH.to_string(),
            keytrans_seq: 0,
            posts: PostCount::default(),
            chat: BTreeMap::new(),
            swept: 0,
            meta_dirty: true,
            billing: false,
            blob_cap: billing::SELF_HOST_BLOB_BYTES,
            blob_pool: billing::BLOB_POOL_BYTES,
            disk_floor: billing::DISK_FLOOR_BYTES,
            disk: None,
            stamp_at: 0,
            devnet: false,
            paid: HashSet::new(),
            usage: HashMap::new(),
            ep_rate: HashMap::new(),
            backlog: None,
            bulk_out: HashMap::new(),
            sealed_chunk_out_bytes: 0,
            woke: HashSet::new(),
            busy: HashSet::new(),
            since_sweep: 0,
            wipe_hint: None,
            sealed_total: 0,
            owner_bytes: HashMap::new(),
            new_keys: (NEW_KEYS_HOST_BURST, now_ms()),
            new_key_src: HashMap::new(),
            vfs_bytes: HashMap::new(),
            vfs_total: 0,
            vfs_over: HashSet::new(),
            bans: HashSet::new(),
            takedowns: HashSet::new(),
            hits: HashMap::new(),
            arrivals: HashMap::new(),
            relay_addrs: HashMap::new(),
            gone: HashSet::new(),
            transport: TransportMetrics::default(),
            agents_relay: agents_relay::AgentRelay::new(),
            page_tunnels: page_tunnel::PageTunnelRegistry::new(),
        };
        w.load()?;
        Ok(w)
    }

    /// Read durable state back from keeper.db. Every roster replays
    /// through the same rules a reader runs, persons first, since group
    /// and page ops cite their signers' person rosters.
    fn load(&mut self) -> std::io::Result<()> {
        {
            let mut chains: BTreeMap<(u8, String), Vec<Op>> = BTreeMap::new();
            let mut sizes: HashMap<String, u64> = HashMap::new();
            let mut st = self
                .db
                .prepare("SELECT id, kind, op FROM rosters ORDER BY id, seq")
                .map_err(to_io)?;
            let rows = st
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })
                .map_err(to_io)?;
            let mut by_id: BTreeMap<String, (u8, Vec<Op>)> = BTreeMap::new();
            for row in rows {
                let (id, kind, op) = row.map_err(to_io)?;
                let base_rank = match kind.as_str() {
                    "person" => 0,
                    "group" => 2,
                    _ => 3,
                };
                *sizes.entry(id.clone()).or_default() += op.len() as u64;
                let Ok(op) = serde_json::from_str::<Op>(&op) else {
                    continue;
                };
                by_id.entry(id).or_insert_with(|| (base_rank, Vec::new())).1.push(op);
            }
            drop(st);
            // Replay human persons (0) before controlled bot persons (1), then groups (2), then pages (3),
            // so a controller-signed Delete op on a bot person always finds its controller loaded.
            for (id, (base_rank, ops)) in by_id {
                let rank = if base_rank == 0
                    && matches!(ops.first().map(|o| &o.body), Some(Body::Person { bot: true, .. }))
                {
                    1
                } else {
                    base_rank
                };
                chains.insert((rank, id), ops);
            }
            for ((_, id), ops) in chains {
                match Roster::from_ops(&ops, &self.rosters) {
                    Ok(ro) => {
                        self.index_roster(&ro);
                        let n = sizes.get(&id).copied().unwrap_or(0);
                        *self.roster_bytes.entry(roster_owner(&ro)).or_default() += n;
                        self.roster_total += n;
                        self.rosters.insert(id, ro);
                    }
                    // A chain that no longer replays (a corrupt row)
                    // belongs to nobody — drop it rather than serve it.
                    Err(e) => eprintln!("keeper: roster {id} doesn't replay ({e}) — dropped"),
                }
            }
        }
        sealedlog::drop_orphans(&self.db).map_err(to_io)?;
        {
            let mut st = self
                .db
                .prepare("SELECT page, owner, base, gen FROM logs")
                .map_err(to_io)?;
            let rows = st
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                    ))
                })
                .map_err(to_io)?;
            let mut stale = Vec::new();
            for row in rows {
                let (page, owner, base, gen) = row.map_err(to_io)?;
                if !self
                    .rosters
                    .get(&page)
                    .is_some_and(|r| r.kind == Kind::Page && !r.deleted)
                {
                    stale.push(page);
                    continue;
                }
                // Rows past the base, plus the page's stored batch
                // signatures (`sealedlog::append`).
                let (count, bytes) =
                    sealedlog::stats_from(&self.db, &page, base.max(0) as u64).map_err(to_io)?;
                self.sealed_total += bytes;
                *self.owner_bytes.entry(owner.clone()).or_default() += bytes;
                let mut log = sealed::Log::new(owner);
                log.base = base.max(0) as u64;
                log.gen = gen.max(0) as u64;
                log.count = count;
                log.bytes = bytes;
                self.logs.insert(page, log);
            }
            drop(st);
            for page in stale {
                let _ = sealedlog::drop_page(&self.db, &page);
                let _ = self.db.execute("DELETE FROM logs WHERE page = ?1", [&page]);
            }
            // A page roster whose log row never landed gets a fresh one.
            let missing: Vec<(String, String)> = self
                .rosters
                .values()
                .filter(|r| r.kind == Kind::Page && !r.deleted && !self.logs.contains_key(&r.id))
                .map(|r| (r.id.clone(), creator(r)))
                .collect();
            for (page, owner) in missing {
                self.open_log(&page, &owner);
            }
        }
        {
            // Handles and names re-verify against the replayed rosters,
            // a row whose signer no longer checks out drops.
            let mut st = self.db.prepare("SELECT rec FROM handles").map_err(to_io)?;
            let rows: Vec<String> = st
                .query_map([], |r| r.get(0))
                .map_err(to_io)?
                .filter_map(|r| r.ok())
                .collect();
            drop(st);
            for rec in rows {
                let Ok(h) = serde_json::from_str::<Handle>(&rec) else {
                    continue;
                };
                // A seized handle's tombstone carries no signature.
                if h.sig.is_empty() || names::check_handle(&h, &self.rosters, Mode::Replay).is_ok()
                {
                    self.index_handle(&h);
                    self.handles.insert(h.handle.clone(), h);
                }
            }
            let mut st = self.db.prepare("SELECT rec FROM names").map_err(to_io)?;
            let rows: Vec<String> = st
                .query_map([], |r| r.get(0))
                .map_err(to_io)?
                .filter_map(|r| r.ok())
                .collect();
            for rec in rows {
                let Ok(n) = serde_json::from_str::<Name>(&rec) else {
                    continue;
                };
                if names::check_name(&n, &self.rosters, Mode::Replay).is_ok() {
                    self.names.insert((n.person.clone(), n.name.clone()), n);
                }
            }
        }
        {
            let mut st = self.db.prepare("SELECT k, v FROM meta").map_err(to_io)?;
            let rows = st
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .map_err(to_io)?;
            for row in rows {
                let (k, v) = row.map_err(to_io)?;
                if k == "who" && !v.is_empty() && self.who.is_empty() {
                    self.who = v;
                }
            }
        }
        {
            let mut st = self.db.prepare("SELECT pk FROM accounts").map_err(to_io)?;
            let rows = st.query_map([], |r| r.get::<_, String>(0)).map_err(to_io)?;
            for row in rows {
                self.paid.insert(row.map_err(to_io)?);
            }
            let mut st = self
                .db
                .prepare("SELECT pk, bytes, puts, month, over_at FROM account_use")
                .map_err(to_io)?;
            let rows = st
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                })
                .map_err(to_io)?;
            for row in rows {
                let (pk, bytes, puts, month, over_at) = row.map_err(to_io)?;
                self.usage.insert(
                    pk,
                    Usage {
                        bytes: bytes.max(0) as u64,
                        puts: puts.max(0) as u64,
                        month,
                        over_at,
                    },
                );
            }
        }
        {
            let mut st = self
                .db
                .prepare("SELECT putter, SUM(length(bytes)) FROM vfs_blobs GROUP BY putter")
                .map_err(to_io)?;
            let rows = st
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
                .map_err(to_io)?;
            for row in rows {
                let (p, n) = row.map_err(to_io)?;
                self.vfs_total += n.max(0) as u64;
                self.vfs_bytes.insert(p, n.max(0) as u64);
            }
        }
        self.recheck_all_over();
        {
            // Channel objects re-verify like the other records; the
            // (seq, sig) dedup map and the live-per-person counts
            // rebuild from what checks out.
            let mut st = self.db.prepare("SELECT rec FROM objects").map_err(to_io)?;
            let rows: Vec<String> = st
                .query_map([], |r| r.get(0))
                .map_err(to_io)?
                .filter_map(|r| r.ok())
                .collect();
            drop(st);
            let mut claims: Vec<(i64, String, String)> = Vec::new();
            for rec in rows {
                let Ok(o) = serde_json::from_str::<Obj>(&rec) else {
                    continue;
                };
                if names::check_obj(&o, &self.rosters, Mode::Replay).is_err() {
                    continue;
                }
                if !o.gone {
                    *self.obj_counts.entry(o.person.clone()).or_default() += 1;
                    if let Ok(ext) = dial::check_record(&o.id, &o.chans) {
                        if ext == dial::OPERATOR_EXT && o.person == self.person {
                            self.operator_grant = self.operator_grant_for(&o, now_ms()).ok().flatten();
                        }
                        claims.push((o.at, ext, o.person.clone()));
                    }
                }
                self.obj_seqs.insert(
                    (o.person.clone(), o.id.clone()),
                    (o.seq, o.sig.clone(), o.at, o.gone),
                );
            }
            // The earliest stored claim holds a number, so a store written
            // before the rule settles the same way on every open.
            claims.sort();
            for (_, ext, person) in claims {
                self.dial_owners.entry(ext).or_insert(person);
            }
        }
        self.load_keytrans()?;
        self.backfill_keytrans()?;
        self.load_post_counts()?;
        self.load_ledger()?;
        self.load_moderation()?;
        self.load_gone()?;
        {
            let mut st = self
                .db
                .prepare("SELECT person, at, source FROM arrivals")
                .map_err(to_io)?;
            let rows: Vec<(String, i64, String)> = st
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map_err(to_io)?
                .filter_map(|r| r.ok())
                .collect();
            drop(st);
            for (p, at, src) in rows {
                self.arrivals.insert(p, (at, src));
            }
        }
        Ok(())
    }

    /// Replay the ledger rows through the book's rules (and, for signed
    /// rows, the signer's person roster as it stands). The first row
    /// that no longer accounts freezes the ledger there: what came
    /// before is served, nothing new is taken, and the log says why.
    // r[impl ledger.replay]
    fn load_ledger(&mut self) -> std::io::Result<()> {
        let mut st = self
            .db
            .prepare("SELECT seq, at, tx FROM ledger ORDER BY seq")
            .map_err(to_io)?;
        let rows = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(to_io)?;
        let mut entries = Vec::new();
        let mut stop: Option<(u64, String)> = None;
        for row in rows {
            let (seq, at, tx) = row.map_err(to_io)?;
            let seq = seq.max(0) as u64;
            let Ok(tx) = serde_json::from_str::<Tx>(&tx) else {
                stop = Some((seq, "unreadable row".into()));
                break;
            };
            if !tx.person.is_empty() {
                if let Err(why) = ledger::check_tx(&tx, &self.rosters, Mode::Replay) {
                    stop = Some((seq, why.into()));
                    break;
                }
            }
            entries.push(TxEntry { tx, seq, at });
        }
        drop(st);
        let (book, bad) = Book::replay(&self.person, entries);
        self.book = book;
        if let Some((seq, why)) = bad.map(|(s, w)| (s, w.to_string())).or(stop) {
            eprintln!(
                "keeper: ledger row {seq} no longer accounts ({why}) — the ledger is frozen there"
            );
            self.ledger_frozen = Some(format!("row {seq}: {why}"));
        }
        self.ledger_due = self.book.next_expiry().unwrap_or(i64::MAX);
        Ok(())
    }

    /// Rebuild the inbox tallies from disk without reading a body:
    /// expired notes drop, and the rest re-run the live caps in arrival
    /// order, a db written under looser caps trims back.
    fn load_post_counts(&mut self) -> std::io::Result<()> {
        let now = now_ms();
        self.db
            .execute(
                "DELETE FROM posts WHERE at + ?1 <= ?2",
                rusqlite::params![POST_TTL_MS, now],
            )
            .map_err(to_io)?;
        let mut over: Vec<i64> = Vec::new();
        {
            let mut st = self
                .db
                .prepare("SELECT rowid, to_person, COALESCE(NULLIF(sender, ''), from_dev), length(CAST(body AS BLOB)), src FROM posts ORDER BY rowid")
                .map_err(to_io)?;
            let mut rows = st.query([]).map_err(to_io)?;
            while let Some(r) = rows.next().map_err(to_io)? {
                let rowid: i64 = r.get(0).map_err(to_io)?;
                let to: String = r.get(1).map_err(to_io)?;
                let from: String = r.get(2).map_err(to_io)?;
                let n = r.get::<_, i64>(3).map_err(to_io)?.max(0) as usize;
                let src: String = r.get(4).map_err(to_io)?;
                if self.posts.admit(&to, &from, &src, n) {
                    self.posts.line(&to, &from, &src, n, true);
                } else {
                    over.push(rowid);
                }
            }
        }
        for rowid in over {
            self.db
                .execute("DELETE FROM posts WHERE rowid = ?1", [rowid])
                .map_err(to_io)?;
        }
        Ok(())
    }

    /// Make the host a person like any other: its keycard derives from the
    /// device seed (so it survives without a second secret), its device
    /// is the endpoint key, and it claims its `--name` handle (or
    /// `keeper`) when free. Idempotent.
    pub fn boot(&mut self) {
        let keycard = keeper_keycard(&self.ident.seed());
        let person = keycard.device_id();
        if !self.rosters.contains_key(&person) {
            let bk = BoxKey::mint(0);
            let dev = self.device.device_id();
            let to = [
                Recipient::ed(roster::device_slot(&dev), &dev).expect("own key"),
                Recipient::ed(roster::keycard_slot(&person), &person).expect("own key"),
            ];
            let key = roster::make_epoch(
                &person,
                0,
                bk.secret(),
                Some(bk.public()),
                &to,
                &History::default(),
                false,
            )
            .expect("own epoch");
            let op = roster::Draft::genesis(
                &person,
                now_ms().max(0) as u64,
                Body::Person {
                    keycard: person.clone(),
                    device: dev,
                    name: self.who.chars().take(40).collect(),
                    index: roster::new_id(),
                    key,
                    bot: false,
                    controller: None,
                },
            )
            .sign(
                roster::Signer::Keycard {
                    keycard: person.clone(),
                },
                &keycard,
            );
            match Roster::genesis(&op, &self.rosters, Mode::Replay) {
                Ok(ro) => {
                    self.store_op(&op, Kind::Person);
                    self.index_roster(&ro);
                    self.rosters.insert(person.clone(), ro);
                }
                Err(e) => eprintln!("keeper: own person: {e}"),
            }
        }
        let handle = names::canon_handle(&self.who).or_else(|| names::canon_handle("keeper"));
        if let Some(h) = handle {
            self.claim_own_handle(&h);
        }
        self.flush();
    }

    /// Claim `handle` for the keeper's own person, when it is free or
    /// already this person's. Answers whether the person holds it now.
    /// Boot claims the keeper's name this way, and `--handle` adds more:
    /// the site's pages are addressed under one of them
    /// (`nina.family/nina/<name>`, `host/web/src/addr.ts`). Someone
    /// else's handle stays theirs.
    // r[impl nav.addr.site-owner]
    pub fn claim_own_handle(&mut self, handle: &str) -> bool {
        let Some(h) = names::canon_handle(handle) else {
            return false;
        };
        let person = self.person().to_string();
        let held = self.handles.get(&h).cloned();
        if held
            .as_ref()
            .is_some_and(|c| c.person == person && !c.released)
        {
            return true;
        }
        let seq = held.as_ref().map_or(1, |c| c.seq + 1);
        let as_of = self.rosters.get(&person).map_or(0, Roster::seq);
        let rec = Handle::sign(&h, &person, seq, false, &self.device, as_of);
        // Someone else's handle stays theirs — don't squat.
        if names::admit_handle(held.as_ref(), &rec).is_err() {
            return false;
        }
        self.put_handle(rec);
        self.flush();
        true
    }

    /// Verify the capability a remote push frame carries. A push cap is
    /// deliberately act-shaped, not a portable person credential: exactly
    /// the write right, exactly one page, exactly this remote, and a finite
    /// expiry. Rights are set equality here because `admin` or extra
    /// unrelated rights are wider than the act even when the chain itself
    /// is well formed.
    // r[impl push.cap]
    fn verify_push_frame_cap(&self, capability: &str, now: i64, remote_id: &str) -> Result<cap::Verified, String> {
        let verified = cap::verify_wire(capability, now.max(0) as u64)
            .map_err(|e| format!("capability: {e}"))?;
        if verified.rights.len() != 1 || !verified.grants("write") {
            return Err("push capability must be narrowed to write".into());
        }
        if verified.scope_exact("page").is_none() {
            return Err("push capability is not scoped to a page".into());
        }
        if verified.scope_exact("remote") != Some(self.id()) {
            return Err("push capability is for another remote".into());
        }
        if verified.exp.is_none() {
            return Err("push capability has no expiry".into());
        }
        // A delegation may name the courier device in the generic scope
        // lattice. The transport link is authenticated as that device, so
        // a copied bundle does not fit another courier.
        if verified.scope_exact("holder").is_some_and(|holder| holder != remote_id) {
            return Err("push capability is for another holder".into());
        }
        Ok(verified)
    }

    /// The issuer must hold write or admin on the cap's page in the
    /// destination's inspectable roster state. The frame's own signatures
    /// still decide whether the bot/pusher may write; the capability only
    /// proves the crossing was delegated by someone who could speak for
    /// that page.
    // r[impl push.cap]
    fn check_push_cap_root(&self, verified: &cap::Verified, page: &str, now: i64) -> Result<(), String> {
        let roster = self
            .rosters
            .get(page)
            .filter(|r| r.kind == Kind::Page && !r.deleted)
            .ok_or_else(|| "capability page is unknown here".to_string())?;
        let role = self
            .push_cap_role(&verified.issuer, roster, now.max(0) as u64)
            .ok_or_else(|| "capability issuer is not on the page roster".to_string())?;
        if role < Role::Write {
            return Err("capability issuer cannot grant write".into());
        }
        Ok(())
    }

    fn spend_push_cap_use(&self, verified: &cap::Verified) -> Result<(), String> {
        if let (Some(limit), Some(use_key)) = (verified.uses, verified.use_key.as_deref()) {
            push::spend_use(&self.db, use_key, limit)?;
        }
        Ok(())
    }

    /// A frame labelled as part of a push must carry its capability;
    /// a present-but-empty capability is a malformed act, not an ordinary
    /// write. Without either mark the frame stays the pre-push direct
    /// write shape — the transport alone cannot prove a crossing happened.
    fn push_frame_capability<'a>(capability: Option<&'a str>, push: bool) -> Result<Option<&'a str>, String> {
        if !push && capability.is_none() {
            return Ok(None);
        }
        match capability.filter(|c| !c.is_empty()) {
            Some(c) => Ok(Some(c)),
            None => Err("push capability required".into()),
        }
    }

    /// Blob ciphertext is scope-keyed, so the cap cannot amplify content
    /// authority: it neither reveals nor grants the blob plaintext. What
    /// it authorizes here is the storage/crossing act and its counted use;
    /// the keeper cannot prove which page the ciphertext belongs to
    /// without defeating blob blindness, so the cap's own page scope is
    /// the object authority checked.
    // r[impl push.cap]
    fn check_blob_push_cap(&mut self, capability: &str, now: i64, remote_id: &str) -> Result<(), String> {
        let verified = self.verify_push_frame_cap(capability, now, remote_id)?;
        let page = verified.scope_exact("page").expect("checked").to_string();
        self.check_push_cap_root(&verified, &page, now)?;
        self.spend_push_cap_use(&verified)
    }

    /// Whether `issuer` is `person` or one of their devices in the roster
    /// state already present here. A page genesis has no prior page roster
    /// to scan, so this is the cold-start root check; the person chain the
    /// push carries first is what makes it inspectable.
    fn cap_issuer_is_person(&self, issuer: &str, person: &str) -> bool {
        issuer == person && self.rosters.get(person).is_some_and(|r| r.kind == Kind::Person)
            || self.devices.get(issuer).is_some_and(|p| p == person)
            || self.rosters
                .get(person)
                .is_some_and(|r| r.kind == Kind::Person && r.has_device(issuer))
    }

    /// Check the capability riding one roster frame. Person and group
    /// chains are signer-resolution evidence, not the pushed page object:
    /// they still carry the cap and their own chain cryptography decides
    /// what may land, but the page equality check applies only to the page
    /// roster itself. This is the v1 answer to the enumeration problem —
    /// support chains are evidence, while content mutations stay exactly
    /// page-scoped.
    // r[impl push.cap]
    fn check_roster_push_cap(&mut self, id: &str, ops: &[Op], capability: &str, now: i64, remote_id: &str) -> Result<(), String> {
        let verified = self.verify_push_frame_cap(capability, now, remote_id)?;
        let scoped_page = verified.scope_exact("page").expect("checked").to_string();
        let kind = self.rosters.get(id).map(|r| r.kind).or_else(|| {
            ops.first().and_then(|op| match &op.body {
                Body::Person { .. } => Some(Kind::Person),
                Body::Group { .. } => Some(Kind::Group),
                Body::Page { .. } => Some(Kind::Page),
                _ => None,
            })
        });
        if kind == Some(Kind::Page) {
            if scoped_page != id {
                return Err("push capability is scoped to another page".into());
            }
            match self.rosters.get(id) {
                Some(_) => self.check_push_cap_root(&verified, id, now)?,
                None => match ops.first() {
                    Some(Op { seq: 0, body: Body::Page { admin, .. }, .. })
                        if self.cap_issuer_is_person(&verified.issuer, admin) => {}
                    _ => return Err("capability issuer cannot root this page roster".into()),
                },
            }
        }
        // A replay must stay free: use-count punches are for fresh acts,
        // not for frames the log already proves it admitted.
        if ops.iter().any(|op| !self.op_landed(id, op)) {
            self.spend_push_cap_use(&verified)?;
        }
        Ok(())
    }

    /// Check the capability on one pushed page object mutation (a write or
    /// a name record). Unlike roster evidence, these acts must intersect
    /// the page caveat exactly.
    // r[impl push.cap]
    fn check_page_push_cap(&mut self, page: &str, capability: &str, now: i64, remote_id: &str) -> Result<(), String> {
        let verified = self.verify_push_frame_cap(capability, now, remote_id)?;
        if verified.scope_exact("page") != Some(page) {
            return Err("push capability is scoped to another page".into());
        }
        self.check_push_cap_root(&verified, page, now)?;
        self.spend_push_cap_use(&verified)
    }

    /// The role a capability issuer holds on `page` now. A device signs
    /// for its person, a keycard's id is the person id, and a member link
    /// signs as itself. Public access is deliberately not enough here:
    /// push rows cost the keeper real delivery work, so the issuer must
    /// be on the page's roster, not merely able to read a public page.
    fn push_cap_role(&self, issuer: &str, page: &Roster, now: u64) -> Option<Role> {
        let link = Principal::Link(issuer.to_string());
        if let Some(role) = page.role_now(&link) {
            if page.link_grants(issuer, now) {
                return Some(role);
            }
        }
        let person = self
            .devices
            .get(issuer)
            .cloned()
            .or_else(|| {
                self.rosters
                    .iter()
                    .find(|(_, r)| r.kind == Kind::Person && r.has_device(issuer))
                    .map(|(id, _)| id.clone())
            })
            .or_else(|| {
                self.rosters
                    .get(issuer)
                    .filter(|r| r.kind == Kind::Person)
                    .map(|_| issuer.to_string())
            })?;
        page.member_role_of(&person, &self.rosters)
    }

    /// Store or refresh a browser Web Push subscription (`POST /__push/subscribe`).
    /// The bearer capability must be scoped exactly to this page and carry
    /// `read`; the keeper checks the issuer against the inspectable roster,
    /// never a hidden access list. Counted uses are spent before storage:
    /// a failed write may burn a use, a successful write never skips one.
    // r[impl cap.bearer]
    pub fn push_subscribe(
        &mut self,
        page: &str,
        sub: &push::Subscription,
        agent: &str,
        capability: &str,
    ) -> Result<(), String> {
        if capability.is_empty() {
            return Err("capability required".into());
        }
        let now = now_ms();
        let verified = cap::verify_wire(capability, now.max(0) as u64)
            .map_err(|e| format!("capability: {e}"))?;
        if !verified.grants("read") {
            return Err("capability does not grant read".into());
        }
        if verified.scope_exact("page") != Some(page) {
            return Err("capability is not scoped to this page".into());
        }
        let roster = self
            .rosters
            .get(page)
            .filter(|r| r.kind == Kind::Page)
            .ok_or_else(|| "page capability issuer is unknown here".to_string())?;
        let role = self
            .push_cap_role(&verified.issuer, roster, now.max(0) as u64)
            .ok_or_else(|| "capability issuer is not on the page roster".to_string())?;
        if verified.rights.contains("write") && role < Role::Write {
            return Err("capability issuer cannot grant write".into());
        }
        if verified.rights.contains("admin") && role < Role::Admin {
            return Err("capability issuer cannot grant admin".into());
        }
        if verified.rights.iter().any(|r| r != "read") {
            return Err("subscription capability must be narrowed to read".into());
        }
        if let (Some(limit), Some(use_key)) = (verified.uses, verified.use_key.as_deref()) {
            push::spend_use(&self.db, use_key, limit)?;
        }
        let cap_exp = verified.exp.unwrap_or(0).min(i64::MAX as u64) as i64;
        push::upsert(&self.db, page, sub, agent, now, cap_exp)
    }

    /// Remove one browser Web Push subscription by endpoint.
    pub fn push_unsubscribe(&mut self, endpoint: &str) -> Result<bool, String> {
        push::remove(&self.db, endpoint)
    }

    /// Publish one public MLS key package for a person the host knows. The
    /// package row and the transparency entry for its browser-signed binding
    /// commit atomically: the keeper must not serve a package it cannot account
    /// for in the public chain.
    // r[impl mls.auth-service]
    pub fn mls_keypackage_put(
        &mut self,
        person: &str,
        package: &[u8],
        binding: &mls::KeyPackageBinding,
    ) -> Result<(), String> {
        if !self.rosters.get(person).is_some_and(|r| r.kind == Kind::Person) {
            return Err("unknown person".into());
        }
        let now = now_ms();
        let hash = mls::validate_keypackage_upload(&self.db, person, package, binding)?;
        let binding_json = serde_json::to_string(binding).map_err(|e| e.to_string())?;
        let payload = mls::payload_for_keypackage(binding);
        let objid = format!("mls/{hash}");
        let entry = self.keytrans_payload_entry(payload, now);
        let store = {
            let db = &mut self.db;
            (|| -> rusqlite::Result<()> {
                let tx = db.transaction()?;
                mls::insert_keypackage(&tx, person, package, &hash, &binding_json, now)?;
                tx.execute(
                    "INSERT INTO keytrans (seq, prev, payload, at, hash, person, objid, objseq) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    rusqlite::params![entry.seq as i64, entry.prev, entry.payload, entry.at, entry.hash, person, objid, 1],
                )?;
                tx.commit()
            })()
        };
        store.map_err(|e| e.to_string())?;
        self.note_keytrans_entry(&entry);
        Ok(())
    }

    /// Consume the oldest unpublished MLS key package for `person`, with the
    /// transparency evidence for its signed binding when this is not a legacy
    /// pre-auth row.
    pub fn mls_keypackage_take(
        &mut self,
        person: &str,
    ) -> Result<Option<(mls::KeyPackageRow, Option<keytrans::KeyInclusion>)>, String> {
        let Some(row) = mls::take(&self.db, person)? else {
            return Ok(None);
        };
        let inclusion = if row.hash.is_empty() {
            None
        } else {
            self.key_inclusion_for(person, &format!("mls/{}", row.hash), 1)
        };
        Ok(Some((row, inclusion)))
    }

    /// Append one MLS handshake to the group's totally ordered log.
    // r[impl mls.delivery-order]
    pub fn mls_handshake_append(
        &mut self,
        person: &str,
        group_id: &[u8],
        epoch: u64,
        body: &[u8],
    ) -> Result<(mls::HandshakeRow, bool), String> {
        mls::append_handshake(&mut self.db, person, group_id, epoch, body, now_ms())
    }

    /// Serve one page of a group's totally ordered handshake log.
    // r[impl mls.delivery-order]
    pub fn mls_handshakes_after(
        &self,
        group_id: &[u8],
        since: u64,
        limit: Option<u64>,
    ) -> Result<(Vec<mls::HandshakeRow>, mls::HandshakeState), String> {
        mls::handshakes_after(&self.db, group_id, since, limit)
    }

    /// The host's device id, its iroh endpoint id.
    pub fn id(&self) -> &str {
        self.ident.id()
    }

    /// Seed bytes for `SecretKey::from_bytes`, the endpoint key IS the
    /// host's device key.
    pub fn secret_seed(&self) -> [u8; 32] {
        self.ident.seed()
    }

    /// The person that runs this host (its roster exists after `boot`).
    pub fn person(&self) -> &str {
        &self.person
    }

    pub fn page_ids(&self) -> Vec<String> {
        self.logs.keys().cloned().collect()
    }

    // ── billing ────────────────────────────────────────────────────

    /// Who a link's storage bills to: its person, or the bare device
    /// before it is one.
    fn account_of(&self, remote_id: &str) -> String {
        self.peers
            .get(remote_id)
            .and_then(|p| p.person.clone())
            .unwrap_or_else(|| remote_id.to_string())
    }

    /// `--billing`: blob puts run the fair-use caps against the accounts
    /// table. Off by default: a self-hosted keeper caps each account at
    /// `--blob-cap` instead (`set_blob_limits`).
    pub fn set_billing(&mut self, on: bool) {
        self.billing = on;
        self.recheck_all_over();
    }

    /// `--blob-cap`, `--blob-pool`, `--disk-floor` (billing.rs has the
    /// defaults and why).
    pub fn set_blob_limits(&mut self, cap: u64, pool: u64, floor: u64) {
        self.blob_cap = cap;
        self.blob_pool = pool;
        self.disk_floor = floor;
        self.recheck_all_over();
    }

    /// Install the filesystem probe the disk floor reads.
    pub fn set_disk_probe(&mut self, f: DiskProbe) {
        self.disk = Some(f);
    }

    /// One account's blob byte cap: the paid or free tier with billing
    /// on, `--blob-cap` with it off. r[impl blob.cap]
    fn blob_cap_of(&self, acct: &str) -> u64 {
        if !self.billing {
            self.blob_cap
        } else if self.is_paid(acct) {
            billing::PAID_BLOB_BYTES
        } else {
            billing::FREE_BLOB_BYTES
        }
    }

    /// A `touched` stamp: now, or one past the last stamp when that is
    /// later, so stamps given out in order sort in that order.
    fn stamp(&mut self) -> i64 {
        self.stamp_at = now_ms().max(self.stamp_at + 1);
        self.stamp_at
    }

    /// A devnet host: its hi tells clients that publish means public-read.
    pub fn set_devnet(&mut self, on: bool) {
        self.devnet = on;
    }

    /// Is this device a paid account? The host's own device counts.
    pub fn is_paid(&self, pk: &str) -> bool {
        pk == self.ident.id() || self.paid.contains(pk)
    }

    /// Mark a key paid (`paid`) or not (`unpaid`), persisting the
    /// accounts row. `cust`/`sub` are Stripe's ids when the webhook
    /// wrote it, '' for a manual comp.
    pub fn set_paid(&mut self, pk: &str, paid: bool, cust: &str, sub: &str) {
        if paid {
            self.paid.insert(pk.to_string());
            let _ = self.db.execute(
                "INSERT OR REPLACE INTO accounts (pk, customer, sub, updated) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![pk, cust, sub, now_ms()],
            );
        } else {
            self.paid.remove(pk);
            let _ = self
                .db
                .execute("DELETE FROM accounts WHERE pk = ?1", rusqlite::params![pk]);
        }
        self.recheck_over(pk);
    }

    /// A verified webhook event (billing.rs parsed it): mark the buyer
    /// paid, or lapse the account a deleted subscription maps to. K-9:
    /// events apply in Stripe's `created` order per subscription, and a
    /// deletion matches the subscription alone, never the customer, who
    /// may hold several.
    pub fn apply_billing(&mut self, ev: billing::BillingEvent) {
        let (sub, created, unpaid) = match &ev {
            billing::BillingEvent::Paid { sub, created, .. } => (sub.clone(), *created, false),
            billing::BillingEvent::Unpaid { sub, created } => (sub.clone(), *created, true),
        };
        if !sub.is_empty() {
            let last: Option<(i64, bool)> = self
                .db
                .query_row(
                    "SELECT created, unpaid FROM billing_events WHERE sub = ?1",
                    rusqlite::params![sub],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)? != 0)),
                )
                .ok();
            if !billing::event_applies(created, unpaid, last) {
                return;
            }
            let _ = self.db.execute(
                "INSERT OR REPLACE INTO billing_events (sub, created, unpaid) VALUES (?1, ?2, ?3)",
                rusqlite::params![sub, created, unpaid as i64],
            );
        }
        match ev {
            billing::BillingEvent::Paid { pk, cust, sub, .. } => {
                self.set_paid(&pk, true, &cust, &sub)
            }
            billing::BillingEvent::Unpaid { sub, .. } => {
                let pk: Option<String> = self
                    .db
                    .query_row(
                        "SELECT pk FROM accounts WHERE sub != '' AND sub = ?1",
                        rusqlite::params![sub],
                        |r| r.get(0),
                    )
                    .ok();
                if let Some(pk) = pk {
                    self.set_paid(&pk, false, "", "");
                }
            }
        }
    }

    /// May `pk`'s account bank another blob right now, as far as the
    /// monthly put count goes? The count runs by calendar month: a new
    /// month starts at zero whether or not a put was accepted since, so
    /// an account past its count is never locked out for good. Inside
    /// the month, an account at its count may go on for the grace
    /// window from its first crossing. Byte caps are `blob_full`'s.
    /// r[impl blob.puts.month]
    fn blob_quota_ok(&self, pk: &str, now: i64) -> bool {
        let Some(u) = self.usage.get(pk) else {
            return true;
        };
        if u.month != month_of(now) {
            return true;
        }
        let (puts, cap) = self.puts_of(pk, now);
        puts < cap || u.over_at == 0 || now - u.over_at <= billing::GRACE_MS
    }

    /// Charge a newly-banked blob to `pk`: unique bytes and one put in
    /// the current calendar month. A new month zeroes the count and the
    /// grace stamp. The first put past the monthly count stamps
    /// `over_at`, which starts the grace window.
    fn charge_blob(&mut self, pk: &str, bytes: u64, now: i64) {
        let month = month_of(now);
        let cap_puts = if self.is_paid(pk) {
            billing::PAID_PUTS_PER_MONTH
        } else {
            billing::FREE_PUTS_PER_MONTH
        };
        let u = self.usage.entry(pk.to_string()).or_default();
        if u.month != month {
            u.month = month;
            u.puts = 0;
            u.over_at = 0;
        }
        u.bytes += bytes;
        u.puts += 1;
        if u.puts > cap_puts && u.over_at == 0 {
            u.over_at = now;
        }
        let _ = self.db.execute(
            "INSERT OR REPLACE INTO account_use (pk, bytes, puts, month, over_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![pk, u.bytes as i64, u.puts as i64, u.month.clone(), u.over_at],
        );
    }

    /// Is `acct` an unpaid account over its own byte cap? Keeps
    /// `vfs_over` in step after its bytes, its plan or its cap moved.
    fn recheck_over(&mut self, acct: &str) {
        let used = self.vfs_bytes.get(acct).copied().unwrap_or(0);
        if !self.is_paid(acct) && used > self.blob_cap_of(acct) {
            self.vfs_over.insert(acct.to_string());
        } else {
            self.vfs_over.remove(acct);
        }
    }

    /// `recheck_over` for every account that holds blobs: after a
    /// load, or a change to billing or the caps.
    fn recheck_all_over(&mut self) {
        let accts: Vec<String> = self.vfs_bytes.keys().cloned().collect();
        self.vfs_over.clear();
        for a in accts {
            self.recheck_over(&a);
        }
    }

    // ── links ──────────────────────────────────────────────────────

    /// Our wire hello, both ends open the stream with `hi`; ours names
    /// the person that runs this host. Hue comes from the key so the
    /// keeper has a stable colour.
    pub fn hello(&self) -> Frame {
        Frame::Hi {
            // v3: sealed blob ids (`s` + 64 hex) and `touch`, clients
            // seal media and refresh retention only on a v3 host.
            // v4: `blob` puts may arrive as `part`/`parts` frames; a v3
            // host would read each part as a whole (bad) blob.
            // v5: `tag` echo on lookup/account/post/touch/blob puts with
            // `postok`/`touchok`/`blobok` acks, `deny` seq/at on roster
            // refusals, `rseq`/`rseqs` read watermarks on names/handles,
            // the winner's seq/person on record refusals, and dedup
            // ahead of the rate windows so replays never read as `rate`.
            // v6: channel objects, `obj`/`objok`, `tune`/`untune`, and
            // `objects` backfill (docs/channels.md).
            // v7: `wrote` and a put's `deny` echo the envelope id, put
            // replays dedup ahead of the meters, a stale `nameok` names
            // the stored page, and a roster frame may carry a `wipe`
            // hint. Every field is optional; older bodies ignore them.
            // v8: blob puts are refused, never evicted, when full: the
            // `deny` names the limit with `used`/`cap`; `listblobs`/
            // `blobsof` and `delblobs`/`delblobsok` let an account see
            // and delete its own blobs.
            // v9: `delaccount`/`delaccountok` delete the asking person's
            // account, and a page roster's `delete{}` also drops every
            // name that points at the page (erase.rs).
            // v10: `keytransask`/`keytrans` serve the public key-transparency
            // log, and `#keys` object serves carry inclusion metadata.
            // v11: `span`/`spanok` confirm a sealed-log span's ordered
            // envelope ids for peer-assisted catch-up.
            v: 11,
            who: Who {
                tab: self.ident.id().to_string(),
                name: self.who.clone(),
                hue: (self.ident.id().as_bytes()[0] as f64) * 360.0 / 256.0,
            },
            host: Some(self.person.clone()),
            // r[impl door.publish.default]
            devnet: self.devnet,
            // r[impl sec.suite.hello]
            crypto: Some(literate_seal::suite::CryptoHello::current()),
            // r[impl push.reg.key]
            push: self.vapid_public.clone(),
        }
    }

    /// A device said `hi`. Re-hi on a live link opens a new session:
    /// subs and stamps reset (the client re-subs), but rate windows and
    /// cooldowns persist, or a `hi` replay would reset every bound.
    pub fn on_hi(&mut self, remote_id: &str, who: Who) -> Vec<Out> {
        // Visitor-supplied, keep it a short name and a number.
        let who = Who {
            tab: who.tab.chars().take(64).collect(),
            name: {
                let n: String = who.name.chars().take(40).collect();
                if n.is_empty() {
                    "someone".into()
                } else {
                    n
                }
            },
            hue: if who.hue.is_finite() {
                who.hue % 360.0
            } else {
                0.0
            },
        };
        let person = self.devices.get(remote_id).cloned();
        match self.peers.get_mut(remote_id) {
            Some(p) => {
                p.who = who;
                p.person = person;
                p.subs.clear();
                p.sub_order.clear();
                p.watches.clear();
                p.inbox = false;
                p.tunes.clear();
                p.deny_stamps.clear();
                p.deny_order.clear();
                p.blob_parts.clear();
                p.agent_watch_keycard = None;
            }
            None => {
                self.peers.insert(
                    remote_id.to_string(),
                    Peer {
                        who,
                        person,
                        subs: HashMap::new(),
                        sub_order: VecDeque::new(),
                        watches: HashSet::new(),
                        inbox: false,
                        tunes: HashSet::new(),
                        last_record: None,
                        obj_rate: (0, 0),
                        deny_stamps: HashMap::new(),
                        deny_order: VecDeque::new(),
                        getblob_at: HashMap::new(),
                        blob_parts: HashMap::new(),
                        dgram_at: Instant::now(),
                        dgram_tokens: DGRAM_BURST,
                        source: String::new(),
                        link: 0,
                        heard: now_ms(),
                        agent_watch_keycard: None,
                    },
                );
            }
        }
        vec![]
    }

    /// A device's conn number `link` said `hi`. Conn numbers only grow,
    /// so a `hi` from a conn older than the one that made the entry is a
    /// displaced conn that lost a race to register: it changes nothing
    /// and gets `None`, and the caller closes that conn.
    /// r[impl keeper.link.generation]
    pub fn on_link_hi(&mut self, remote_id: &str, who: Who, link: u64) -> Option<Vec<Out>> {
        if self.peers.get(remote_id).is_some_and(|p| p.link > link) {
            return None;
        }
        let outs = self.on_hi(remote_id, who);
        if let Some(p) = self.peers.get_mut(remote_id) {
            p.link = link;
        }
        Some(outs)
    }

    /// A device's conn number `link` closed. The entry ends only when
    /// that conn made it: a displaced conn's teardown that runs after
    /// its replacement's `hi` leaves the live entry alone, whatever
    /// order the two conns' tasks run in.
    /// r[impl keeper.link.generation]
    pub fn on_link_leave(&mut self, remote_id: &str, link: u64) -> Vec<Out> {
        if self.peers.get(remote_id).is_some_and(|p| p.link == link) {
            return self.on_leave(remote_id);
        }
        vec![]
    }

    /// Link closed, drop the peer's subs, watches, and ephemeral page tunnels.
    // r[impl tunnel.ephemeral.teardown]
    pub fn on_leave(&mut self, remote_id: &str) -> Vec<Out> {
        self.peers.remove(remote_id);
        self.ledger_peers.remove(remote_id);
        self.tx_rate.remove(remote_id);
        let now = now_ms().max(0) as u64;
        self.page_tunnels.teardown_peer(remote_id, now);
        vec![]
    }

    /// Where a link comes from, as the connection layer sees it: the
    /// key of its new-person bucket and the `source` of a person it
    /// creates. Call after `on_hi`.
    /// A link that came through the relay or over WebRTC takes the
    /// address the relay reported for its endpoint, when there is one:
    /// every browser reaches the relay first.
    /// r[impl keeper.newperson.source] r[impl keeper.relay.access]
    pub fn set_source(&mut self, remote_id: &str, source: &str) {
        let via_relay = source.starts_with("relay:") || source == "webrtc";
        let now = now_ms();
        let source = match self.relay_addrs.get(remote_id) {
            Some((ip, at)) if via_relay && now - at < RELAY_ADDR_TTL_MS => ip.clone(),
            _ => source.to_string(),
        };
        if let Some(p) = self.peers.get_mut(remote_id) {
            p.source = source.chars().take(96).collect();
        }
    }

    /// The relay's access check for one endpoint (`POST /__relay/access`,
    /// `deps/iroh/iroh-relay` with `[access] http`). Records the client
    /// address the relay saw, so the endpoint's link to this keeper gets
    /// that address as its source. Refuses a device of a banned person;
    /// admits everyone else, since reading needs no person.
    /// r[impl keeper.relay.access]
    pub fn relay_access(&mut self, endpoint: &str, addr: Option<&str>) -> bool {
        let endpoint = endpoint.trim().to_lowercase();
        if endpoint.is_empty() || endpoint.len() > 128 {
            return false;
        }
        let now = now_ms();
        if let Some(ip) = addr.and_then(|a| a.trim().parse::<std::net::IpAddr>().ok()) {
            if !self.relay_addrs.contains_key(&endpoint) && self.relay_addrs.len() >= MAX_RELAY_ADDRS {
                self.relay_addrs.retain(|_, (_, at)| now - *at < RELAY_ADDR_TTL_MS);
                if self.relay_addrs.len() >= MAX_RELAY_ADDRS {
                    if let Some(oldest) = self.relay_addrs.iter().min_by_key(|(_, v)| v.1).map(|(k, _)| k.clone()) {
                        self.relay_addrs.remove(&oldest);
                    }
                }
            }
            self.relay_addrs.insert(endpoint.clone(), (ip_source(ip), now));
        }
        let banned = self
            .devices
            .get(&endpoint)
            .is_some_and(|p| self.bans.contains(p));
        if banned {
            self.hit_key(&endpoint, "relay-denied");
        }
        !banned
    }

    /// Has this device said `hi` on a live link?
    pub fn peer_known(&self, remote_id: &str) -> bool {
        self.peers.contains_key(remote_id)
    }

    /// A presence datagram, a cursor/hello/bye/here Msg stamped with the
    /// page the sender is on. It goes to that page's other subscribers,
    /// with `id`, `name` and `hue` re-pinned to the link's `who` (unpinned,
    /// a visitor could move or erase another's cursor) and `dev`/`person`
    /// set to the link's device and person. Answers the `(peer
    /// id, bytes)` pairs the connection layer sends back out.
    pub fn on_datagram(&mut self, remote_id: &str, bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
        if bytes.len() > MAX_DGRAM_BYTES || bytes.first() != Some(&b'{') {
            return Vec::new();
        }
        let Ok(mut m) = serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(bytes)
        else {
            return Vec::new();
        };
        // No page, no audience.
        let Some(page) = m.get("page").and_then(|p| p.as_str()).map(str::to_owned) else {
            return Vec::new();
        };
        if !self.can_read(remote_id, &page) || self.banned_link(remote_id) {
            return Vec::new();
        }
        let Some(peer) = self.peers.get_mut(remote_id) else {
            return Vec::new();
        };
        let refill = peer.dgram_at.elapsed().as_secs_f32() / DGRAM_MIN_GAP.as_secs_f32();
        peer.dgram_tokens = (peer.dgram_tokens + refill).min(DGRAM_BURST);
        peer.dgram_at = Instant::now();
        if peer.dgram_tokens < 1.0 || !peer.subs.contains_key(page.as_str()) {
            return Vec::new();
        }
        peer.dgram_tokens -= 1.0;
        m.insert("id".into(), peer.who.tab.clone().into());
        m.insert("name".into(), peer.who.name.clone().into());
        m.insert("hue".into(), peer.who.hue.into());
        // The sending device and its person, as the link proved them,
        // what a member dials for a live link (docs/network.md "Live").
        m.insert("dev".into(), remote_id.into());
        m.insert(
            "person".into(),
            peer.person
                .clone()
                .map(Into::into)
                .unwrap_or(serde_json::Value::Null),
        );
        let Ok(out) = serde_json::to_vec(&serde_json::Value::Object(m)) else {
            return Vec::new();
        };
        // Presence reaches only peers that may read the page now: a link
        // that expired is no roster event, so its sub is still open.
        // r[impl privacy.link.bounds]
        self.peers
            .iter()
            .filter(|(id, p)| id.as_str() != remote_id && p.subs.contains_key(page.as_str()))
            .filter(|(id, _)| self.can_read(id, &page))
            .map(|(id, _)| (id.clone(), out.clone()))
            .collect()
    }

    /// Dispatch a frame from `remote_id`.
    pub fn on_frame(&mut self, remote_id: &str, frame: Frame) -> Vec<Out> {
        self.bulk_out.clear();
        // Reaching here implies this conn sent `hi`, an absent peer can
        // only mean a teardown ghosted us (`on_link_leave` keeps that from
        // happening). Refuse loudly: the client drops the link and dials
        // again on this deny (spec `sync.host.deny-redial`), healing it.
        match self.peers.get_mut(remote_id) {
            Some(p) => p.heard = now_ms(),
            None => return deny(remote_id, "", "not connected"),
        }
        // A banned person's links are refused every frame.
        // r[impl keeper.ban]
        if self.banned_link(remote_id) {
            self.hit(remote_id, "banned");
            return deny(remote_id, "", "banned");
        }
        // A person who deleted their account acts no more.
        // r[impl account.delete.tombstone]
        if self.gone_link(remote_id) {
            return deny(remote_id, "", "account deleted");
        }
        match frame {
            Frame::Roster {
                id,
                ops,
                wipe,
                capability,
                push,
                ..
            } => {
                self.wipe_hint = wipe;
                let out = self.on_roster(remote_id, &id, ops, capability.as_deref(), push);
                self.wipe_hint = None;
                out
            }
            Frame::Watch { ids, from } => self.on_watch(remote_id, ids, &from),
            Frame::Unwatch { ids } => {
                if let Some(p) = self.peers.get_mut(remote_id) {
                    for id in ids {
                        p.watches.remove(&id);
                    }
                }
                vec![]
            }
            Frame::Sub { key, tip, link } => self.on_sub(remote_id, &key, &tip, link),
            Frame::Span {
                key,
                from,
                upto,
                gen,
                hash,
                tag,
            } => self.on_span(remote_id, &key, from, upto, gen, &hash, tag),
            Frame::Put {
                key,
                bytes,
                capability,
                push,
            } => self.on_put(remote_id, &key, &bytes, capability.as_deref(), push),
            Frame::Chat { key, body, .. } => self.on_chat(remote_id, &key, &body),
            Frame::Getblob { hash } => self.on_getblob(remote_id, &hash),
            Frame::Blob {
                hash,
                bytes,
                part,
                parts,
                tag,
                capability,
                push,
            } => self.on_blob(remote_id, &hash, &bytes, part, parts, tag, capability.as_deref(), push),
            Frame::Touch { hashes, tag } => self.on_touch(remote_id, &hashes, tag),
            Frame::ListBlobs { tag } => self.on_listblobs(remote_id, tag),
            Frame::DelBlobs { hashes, tag } => self.on_delblobs(remote_id, &hashes, tag),
            Frame::DelAccount { person, tag } => self.on_delaccount(remote_id, &person, tag),
            Frame::Handle { rec } => self.on_handle(remote_id, rec),
            Frame::Lookup {
                handles,
                persons,
                tag,
            } => self.on_lookup(remote_id, &handles, &persons, tag),
            Frame::Name {
                rec,
                capability,
                push,
            } => self.on_name(remote_id, rec, capability.as_deref(), push),
            Frame::GetNames { person, tag } => self.on_getnames(remote_id, &person, tag),
            Frame::Post { post, tag } => self.on_post(remote_id, post, tag),
            Frame::Inbox { since } => self.on_inbox(remote_id, since),
            Frame::Ack { ids, tag } => self.on_ack(remote_id, &ids, tag),
            Frame::Obj { rec, tag, .. } => self.on_obj(remote_id, rec, tag),
            Frame::Tune { chans, from } => self.on_tune(remote_id, chans, &from),
            Frame::KeyTransAsk { since, tag } => self.on_keytrans(remote_id, since, tag),
            Frame::Untune { chans } => {
                if let Some(p) = self.peers.get_mut(remote_id) {
                    for c in chans {
                        if let Some(c) = names::canon_channel(&c) {
                            p.tunes.remove(&c);
                        }
                    }
                }
                vec![]
            }
            Frame::Tx { rec } => self.on_tx(remote_id, rec),
            Frame::Account { since, tag } => self.on_account(remote_id, since, tag),
            Frame::AgentApprovals {
                keycard,
                agent_id,
                tag,
            } => self.on_agent_approvals(remote_id, &keycard, agent_id.as_deref(), tag),
            Frame::AgentReply {
                keycard,
                approval_id,
                option_id,
                if_user_seq,
                tag,
            } => self.on_agent_reply(
                remote_id,
                &keycard,
                &approval_id,
                &option_id,
                if_user_seq,
                tag,
            ),
            Frame::AgentPublish {
                keycard,
                status,
                prompt,
                tag,
            } => self.on_agent_publish(remote_id, &keycard, status, prompt, tag),
            Frame::TunnelRegister {
                keycard,
                page,
                slug,
                mode,
                ttl_ms,
                preview_html,
                tag,
            } => self.on_tunnel_register(
                remote_id,
                &keycard,
                &page,
                slug.as_deref(),
                mode.as_deref(),
                ttl_ms,
                preview_html,
                tag,
            ),
            Frame::TunnelClose {
                slug,
                keycard,
                rebind_secret,
                tag,
            } => self.on_tunnel_close(
                remote_id,
                &slug,
                keycard.as_deref(),
                rebind_secret.as_deref(),
                tag,
            ),
            // Host-to-client frames a peer has no business sending.
            _ => vec![],
        }
    }

    /// Configure the Keycard root secret guarding `Frame::Agent*` relay calls.
    pub fn set_agent_keycard_secret(&mut self, secret: impl Into<String>) {
        self.agents_relay.set_keycard_secret(secret);
    }

    /// Configure the Keycard root secret guarding ephemeral page tunnels.
    pub fn set_tunnel_keycard_secret(&mut self, secret: impl Into<String>) {
        self.page_tunnels.set_keycard_secret(secret);
    }

    /// Handle an HTTP `/v1/tunnel/*` or `/t/<slug>` request against `page_tunnels`.
    pub fn tunnel_http(
        &mut self,
        method: &str,
        route: &str,
        query: &str,
        head: &str,
        body_bytes: &[u8],
    ) -> Option<page_tunnel::TunnelHttpResponse> {
        let now = now_ms().max(0) as u64;
        page_tunnel::handle_http_route(
            &mut self.page_tunnels,
            method,
            route,
            query,
            head,
            body_bytes,
            now,
        )
    }

    // r[impl tunnel.ephemeral.keycard]
    // r[impl tunnel.ephemeral.routing]
    #[allow(clippy::too_many_arguments)]
    fn on_tunnel_register(
        &mut self,
        remote_id: &str,
        keycard: &str,
        page: &str,
        slug: Option<&str>,
        mode: Option<&str>,
        ttl_ms: Option<u64>,
        preview_html: Option<String>,
        tag: Option<String>,
    ) -> Vec<Out> {
        let now = now_ms().max(0) as u64;
        let mode = page_tunnel::TunnelMode::from_str_lossy(mode.unwrap_or("webhook"));
        match self.page_tunnels.register_session(
            keycard,
            page,
            slug,
            mode,
            remote_id,
            ttl_ms,
            preview_html,
            now,
        ) {
            Ok(rec) => vec![to_peer(
                remote_id,
                Frame::TunnelRegistered {
                    session: rec.session,
                    rebind_secret: rec.rebind_secret,
                    tag,
                },
            )],
            Err(e) => deny(remote_id, "tunnel:register", e.code()),
        }
    }

    // r[impl tunnel.ephemeral.teardown]
    fn on_tunnel_close(
        &mut self,
        remote_id: &str,
        slug: &str,
        keycard: Option<&str>,
        rebind_secret: Option<&str>,
        tag: Option<String>,
    ) -> Vec<Out> {
        let now = now_ms().max(0) as u64;
        match self.page_tunnels.close_session(
            slug,
            keycard,
            rebind_secret,
            Some(remote_id),
            now,
        ) {
            Ok(closed) => vec![to_peer(
                remote_id,
                Frame::TunnelClosed {
                    slug: slug.to_string(),
                    closed,
                    tag,
                },
            )],
            Err(e) => deny(remote_id, "tunnel:close", e.code()),
        }
    }

    // r[impl memex.agents.iroh-relay]
    fn on_agent_approvals(
        &mut self,
        remote_id: &str,
        keycard: &str,
        agent_id: Option<&str>,
        tag: Option<String>,
    ) -> Vec<Out> {
        let now = now_ms().max(0) as u64;
        match self.agents_relay.snapshot(keycard, agent_id, now) {
            Ok((agents, approvals, user_seq)) => {
                if let Some(peer) = self.peers.get_mut(remote_id) {
                    peer.agent_watch_keycard = Some(keycard.to_string());
                }
                vec![to_peer(
                    remote_id,
                    Frame::AgentState {
                        agents,
                        approvals,
                        user_seq,
                        tag,
                    },
                )]
            }
            Err(e) => deny(remote_id, "agent:approvals", e.code()),
        }
    }

    fn on_agent_reply(
        &mut self,
        remote_id: &str,
        keycard: &str,
        approval_id: &str,
        option_id: &str,
        if_user_seq: Option<u64>,
        tag: Option<String>,
    ) -> Vec<Out> {
        let now = now_ms().max(0) as u64;
        match self.agents_relay.answer(
            keycard,
            approval_id,
            option_id,
            if_user_seq,
            remote_id,
            now,
        ) {
            Ok(receipt) => vec![to_peer(
                remote_id,
                Frame::AgentReplyOk {
                    approval_id: receipt.approval_id,
                    ok: true,
                    deduplicated: receipt.deduplicated,
                    user_seq: receipt.user_seq,
                    why: None,
                    tag,
                },
            )],
            Err(e) => vec![to_peer(
                remote_id,
                Frame::AgentReplyOk {
                    approval_id: approval_id.to_string(),
                    ok: false,
                    deduplicated: false,
                    user_seq: self.agents_relay.user_seq(),
                    why: Some(e.code().to_string()),
                    tag,
                },
            )],
        }
    }

    fn on_agent_publish(
        &mut self,
        remote_id: &str,
        keycard: &str,
        status: Option<agents_relay::AgentStatusSummary>,
        prompt: Option<agents_relay::AgentApprovalPrompt>,
        tag: Option<String>,
    ) -> Vec<Out> {
        let now = now_ms().max(0) as u64;
        match self.agents_relay.publish(keycard, status, prompt, now) {
            Ok(pushed_opt) => {
                let mut out = vec![to_peer(
                    remote_id,
                    Frame::AgentReplyOk {
                        approval_id: pushed_opt
                            .as_ref()
                            .map(|p| p.approval_id.clone())
                            .unwrap_or_default(),
                        ok: true,
                        deduplicated: false,
                        user_seq: self.agents_relay.user_seq(),
                        why: None,
                        tag,
                    },
                )];
                if let Some(pushed) = pushed_opt {
                    let watchers: Vec<(String, String)> = self
                        .peers
                        .iter()
                        .filter_map(|(id, p)| {
                            p.agent_watch_keycard
                                .as_ref()
                                .map(|kc| (id.clone(), kc.clone()))
                        })
                        .collect();
                    for (peer_id, kc) in watchers {
                        if self
                            .agents_relay
                            .authorize(
                                &kc,
                                agents_relay::POWER_READ,
                                &pushed.agent_id,
                                Some(&pushed.harness),
                                now,
                            )
                            .is_ok()
                        {
                            out.push(to_peer(
                                &peer_id,
                                Frame::AgentPromptPush {
                                    prompt: pushed.clone(),
                                },
                            ));
                        }
                    }
                }
                out
            }
            Err(e) => deny(remote_id, "agent:publish", e.code()),
        }
    }

    // ── rosters ────────────────────────────────────────────────────

    /// Append `ops` to roster `id`, in order. Each op runs the roster
    /// rules (live: the signer's clock, current devices) plus the host's
    /// own admission, size, rate, the new-person bucket, one person per
    /// device, creation caps. The first refusal stops the batch.
    fn on_roster(&mut self, remote_id: &str, id: &str, ops: Vec<Op>, capability: Option<&str>, push: bool) -> Vec<Out> {
        let now = now_ms();
        let capability = match Self::push_frame_capability(capability, push) {
            Ok(c) => c,
            Err(why) => {
                return vec![to_peer(
                    remote_id,
                    Frame::Deny {
                        key: format!("roster:{id}"),
                        hint: Some(why),
                        seq: ops.first().map(|op| op.seq),
                        at: Some(self.rosters.get(id).map_or(0, Roster::seq)),
                        tag: None,
                        id: None,
                        used: None,
                        cap: None,
                    },
                )];
            }
        };
        if let Some(capability) = capability {
            if let Err(why) = self.check_roster_push_cap(id, &ops, capability, now, remote_id) {
                let at = self.rosters.get(id).map_or(0, Roster::seq);
                let seq = ops.first().map(|op| op.seq);
                return vec![to_peer(
                    remote_id,
                    Frame::Deny {
                        key: format!("roster:{id}"),
                        hint: Some(why),
                        seq,
                        at: Some(at),
                        tag: None,
                        id: None,
                        used: None,
                        cap: None,
                    },
                )];
            }
        }
        let mut out = Vec::new();
        let mut landed: Vec<Op> = Vec::new();
        for op in ops {
            // Idempotency before policy: a replay of an op already in
            // the log is a no-op, never a 'rate' or 'not the next op'.
            // r[impl wire.replay-safe]
            if self.op_landed(id, &op) {
                continue;
            }
            if let Err(why) = self.admit_op(remote_id, id, &op, now) {
                // `roster:`, a page's id is also its roster's, and a
                // refused append mustn't read as a refused write. The
                // deny names the refused op's seq and the head seq it
                // was weighed at, so the signer learns whether to catch
                // up and rebuild (`at >= seq`) or give up (it is ahead).
                // r[impl wire.answered]
                let at = self.rosters.get(id).map_or(0, Roster::seq);
                out.push(to_peer(
                    remote_id,
                    Frame::Deny {
                        key: format!("roster:{id}"),
                        hint: Some(why),
                        seq: Some(op.seq),
                        at: Some(at),
                        tag: None,
                        id: None,
                        used: None,
                        cap: None,
                    },
                ));
                // The ops before the refused one are stored. Watchers
                // must hear them and a member they removed must lose
                // its sub now, as after a whole batch (audit finding 5).
                // r[impl roster.partial-batch]
                out.extend(self.roster_landed(remote_id, id, &landed));
                return out;
            }
            landed.push(op);
        }
        // Every op landed or was already in the log, either way the
        // batch is fully reflected at `seq`, which is what the asker
        // waits on (a pure replay still needs its `rosterok`).
        let seq = self.rosters.get(id).map_or(0, Roster::seq);
        out.push(to_peer(
            remote_id,
            Frame::RosterOk {
                id: id.to_string(),
                seq,
            },
        ));
        out.extend(self.roster_landed(remote_id, id, &landed));
        out
    }

    /// After ops of roster `id` land: end the subs that may no longer
    /// read, and send the landed ops to every other watcher.
    fn roster_landed(&mut self, remote_id: &str, id: &str, landed: &[Op]) -> Vec<Out> {
        let mut out = Vec::new();
        self.revoke_subs(id);
        if landed.is_empty() {
            return out;
        }
        // Everyone else watching hears the new ops.
        let watchers: Vec<String> = self
            .peers
            .iter()
            .filter(|(pid, p)| pid.as_str() != remote_id && p.watches.contains(id))
            .map(|(pid, _)| pid.clone())
            .collect();
        for w in watchers {
            out.extend(
                split::roster_frames(id, landed, FRAME_BUDGET)
                    .into_iter()
                    .map(|f| to_peer(&w, f)),
            );
        }
        out
    }

    /// Roster `id` moved: a sub that may no longer read its page ends now
    ///, a removed member stops getting the page's chat and presence
    /// too, not only its new writes (those are sealed to a key they
    /// never get). Silently: their next `sub` hears the `read` deny. A
    /// group's change can reach any page, so it rechecks every sub.
    fn revoke_subs(&mut self, id: &str) {
        let group = self.rosters.get(id).is_some_and(|r| r.kind == Kind::Group);
        let lost: Vec<(String, String)> = self
            .peers
            .iter()
            .flat_map(|(pid, p)| p.subs.keys().map(move |page| (pid, page)))
            .filter(|(_, page)| group || page.as_str() == id)
            .map(|(pid, page)| (pid.clone(), page.clone()))
            .collect::<Vec<_>>()
            .into_iter()
            .filter(|(pid, page)| !self.can_read(pid, page))
            .collect();
        for (pid, page) in lost {
            if let Some(p) = self.peers.get_mut(&pid) {
                p.subs.remove(&page);
                p.sub_order.retain(|x| *x != page);
            }
        }
    }

    /// The stored op at `op.seq` is this very op, the append already
    /// landed and this frame is a replay. Ops serialize deterministically,
    /// so the stored row's JSON compares equal byte for byte.
    fn op_landed(&self, id: &str, op: &Op) -> bool {
        self.db
            .query_row(
                "SELECT op FROM rosters WHERE id = ?1 AND seq = ?2",
                rusqlite::params![id, op.seq as i64],
                |r| r.get::<_, String>(0),
            )
            .ok()
            .is_some_and(|stored| serde_json::to_string(op).map_or(false, |s| s == stored))
    }

    fn admit_op(&mut self, remote_id: &str, id: &str, op: &Op, now: i64) -> Result<(), String> {
        if op.roster != id {
            return Err("op names another roster".into());
        }
        let size = serde_json::to_vec(op).map_or(usize::MAX, |b| b.len());
        if size > MAX_OP_BYTES {
            return Err("op too big".into());
        }
        // A banned person id takes no op: no genesis, no new device.
        // r[impl keeper.ban]
        if self.bans.contains(id) {
            return Err("banned".into());
        }
        // A deleted account's roster takes no op, and nothing it signs
        // lands anywhere. r[impl account.delete.tombstone]
        if self.is_gone(id) {
            return Err("account deleted".into());
        }
        if let roster::Signer::Device { person, .. } = &op.signer {
            if self.is_gone(person) {
                return Err("account deleted".into());
            }
        }
        if !self.peers.contains_key(remote_id) {
            return Err("not connected".into());
        }
        let over = {
            let signer = match &op.signer {
                roster::Signer::Device { person, .. } => person.clone(),
                roster::Signer::Keycard { keycard } => keycard.clone(),
                roster::Signer::Link { link } => link.clone(),
            };
            if self.roster_rate.len() > 65_536 {
                self.roster_rate.retain(|_, w| now - w.0 < 60_000);
            }
            let w = self.roster_rate.entry(signer).or_insert((now, 0));
            if now - w.0 >= 60_000 {
                *w = (now, 0);
            }
            w.1 += 1;
            w.1 > ROSTER_OPS_PER_MIN
        };
        if over {
            self.hit(remote_id, "roster-rate");
            return Err("rate".into());
        }
        let mode = Mode::Host {
            now: now.max(0) as u64,
        };
        // One person per device: a device another person lists can't
        // join a second.
        let claims_device = match &op.body {
            Body::Person { device, .. } | Body::AddDevice { device, .. } => Some(device.as_str()),
            _ => None,
        };
        if let Some(d) = claims_device {
            if self.devices.get(d).is_some_and(|p| p != id) {
                return Err("device belongs to another person".into());
            }
        }
        // The byte bounds (C2): the owner's share, the host's total and
        // the disk floor, weighed before the op can stick.
        let owner = match self.rosters.get(id) {
            Some(ro) => roster_owner(ro),
            None => match &op.body {
                Body::Group { admin, .. } | Body::Page { admin, .. } => admin.clone(),
                _ => id.to_string(),
            },
        };
        let size = size as u64;
        if owner != self.person {
            let cap = if self.is_paid(&owner) { PAID_OWNER_ROSTER_BYTES } else { OWNER_ROSTER_BYTES };
            if self.roster_bytes.get(&owner).copied().unwrap_or(0) + size > cap {
                self.hit(remote_id, "roster-full");
                return Err("roster full".into());
            }
            if self.roster_total + size > ROSTER_GLOBAL_BYTES {
                self.hit(remote_id, "roster-host-full");
                return Err("host full".into());
            }
        }
        // Blobs stop at the floor, which keeps room for the logs and
        // the rosters; roster ops stop at half of it, so they never fill
        // the disk either.
        if let Some((_, free)) = self.disk.as_ref().and_then(|f| f()) {
            if free < (self.disk_floor / 2).saturating_add(size) {
                return Err("disk".into());
            }
        }
        let ro = match self.rosters.remove(id) {
            Some(mut ro) => {
                let res = ro.append(op.clone(), &self.rosters, mode);
                self.rosters.insert(id.to_string(), ro);
                res.map_err(refusal)?;
                self.rosters.get(id).expect("just put back")
            }
            None => {
                if op.seq != 0 {
                    return Err("unknown roster".into());
                }
                if self.rosters.len() >= MAX_ROSTERS {
                    return Err("host full".into());
                }
                // Creation's own bounds, checked before anything sticks.
                match &op.body {
                    Body::Person { index, .. } => {
                        if self.rosters.contains_key(index) || self.indexes.contains_key(index) {
                            return Err("index page id taken".into());
                        }
                        if !self.take_new_key(remote_id, now) {
                            self.hit(remote_id, "new-person");
                            return Err("rate".into());
                        }
                    }
                    Body::Group { admin, .. } | Body::Page { admin, .. } => {
                        if self.indexes.get(id).is_some_and(|p| p != admin) {
                            return Err("reserved for another person's index".into());
                        }
                        if self.created.get(admin).copied().unwrap_or(0) >= MAX_CREATED_PER_PERSON {
                            return Err("too many rosters".into());
                        }
                    }
                    _ => {}
                }
                let ro = Roster::genesis(op, &self.rosters, mode).map_err(refusal)?;
                self.rosters.insert(id.to_string(), ro);
                self.rosters.get(id).expect("just inserted")
            }
        };
        let kind = ro.kind;
        self.store_op(op, kind);
        *self.roster_bytes.entry(owner).or_default() += size;
        self.roster_total += size;
        if kind == Kind::Person && op.seq == 0 {
            self.note_arrival(id, remote_id, now);
        }
        self.after_op(id, op);
        Ok(())
    }

    /// Record when and through which link a person arrived, for the
    /// operator's `signups` and flood cleanup.
    fn note_arrival(&mut self, person: &str, remote_id: &str, now: i64) {
        let source = self
            .peers
            .get(remote_id)
            .map(|p| p.source.clone())
            .unwrap_or_default();
        let _ = self.db.execute(
            "INSERT OR IGNORE INTO arrivals (person, at, device, source) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![person, now, remote_id, source],
        );
        self.arrivals
            .entry(person.to_string())
            .or_insert((now, source));
    }

    /// One fresh person's token: from the link source's own bucket and
    /// from the host-wide backstop. Both must hold one.
    /// r[impl keeper.newperson.source]
    fn take_new_key(&mut self, remote_id: &str, now: i64) -> bool {
        fn refill((tokens, at): (f64, i64), now: i64, rate: f64, burst: f64) -> f64 {
            (tokens + ((now - at).max(0) as f64) * rate / 60_000.0).min(burst)
        }
        let source = self
            .peers
            .get(remote_id)
            .map(|p| p.source.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "unknown".into());
        if !self.new_key_src.contains_key(&source) && self.new_key_src.len() >= MAX_KEY_SOURCES {
            self.new_key_src
                .retain(|_, b| refill(*b, now, NEW_KEYS_PER_MIN, NEW_KEYS_BURST) < NEW_KEYS_BURST);
            if self.new_key_src.len() >= MAX_KEY_SOURCES {
                if let Some(oldest) = self.new_key_src.iter().min_by_key(|(_, b)| b.1).map(|(k, _)| k.clone()) {
                    self.new_key_src.remove(&oldest);
                }
            }
        }
        let mine = refill(
            self.new_key_src.get(&source).copied().unwrap_or((NEW_KEYS_BURST, now)),
            now,
            NEW_KEYS_PER_MIN,
            NEW_KEYS_BURST,
        );
        let host = refill(self.new_keys, now, NEW_KEYS_HOST_PER_MIN, NEW_KEYS_HOST_BURST);
        let ok = mine >= 1.0 && host >= 1.0;
        let take = if ok { 1.0 } else { 0.0 };
        self.new_key_src.insert(source.clone(), (mine - take, now));
        self.new_keys = (host - take, now);
        if !ok {
            self.hit_key(&format!("source:{source}"), "new-person");
        }
        ok
    }

    fn store_op(&self, op: &Op, kind: Kind) {
        let kind = match kind {
            Kind::Person => "person",
            Kind::Group => "group",
            Kind::Page => "page",
        };
        if let Err(e) = self.db.execute(
            "INSERT OR REPLACE INTO rosters (id, seq, kind, op) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![
                op.roster,
                op.seq as i64,
                kind,
                serde_json::to_string(op).unwrap_or_default()
            ],
        ) {
            eprintln!("keeper: store roster op {}@{}: {e}", op.roster, op.seq);
        }
    }

    /// The host's indexes for one roster: a person's devices, and who
    /// created a group or page.
    fn index_roster(&mut self, ro: &Roster) {
        match ro.kind {
            Kind::Person => {
                self.devices.retain(|_, p| p != &ro.id);
                for d in ro.devices() {
                    self.devices.insert(d.clone(), ro.id.clone());
                }
                if let Some(ix) = ro.index() {
                    self.indexes.insert(ix.to_string(), ro.id.clone());
                }
            }
            Kind::Group | Kind::Page => {
                if ro.seq() == 0 {
                    *self.created.entry(creator(ro)).or_default() += 1;
                }
            }
        }
    }

    /// What an op that landed changes beyond the roster itself.
    fn after_op(&mut self, id: &str, op: &Op) {
        let Some(ro) = self.rosters.get(id) else {
            return;
        };
        let kind = ro.kind;
        match kind {
            Kind::Person => {
                let ro = ro.clone();
                self.index_roster(&ro);
                // Links of this person's devices: re-bind (a removed device
                // loses its person, and with it every read gate).
                for (pid, p) in self.peers.iter_mut() {
                    let now = self.devices.get(pid).cloned();
                    if p.person != now {
                        p.person = now;
                        self.woke.extend(p.subs.keys().cloned());
                    }
                }
                // A person is born once: the welcome jacks, from the
                // issuer, when there is one (the host's own person exists
                // once `boot` ran). r[impl ledger.welcome]
                if op.seq == 0
                    && self.welcome > 0
                    && id != self.person
                    && self.rosters.contains_key(&self.person)
                {
                    if let Err(e) = self.mint(id, self.welcome, "welcome") {
                        eprintln!("keeper: welcome jacks for {id}: {e}");
                    }
                }
            }
            Kind::Group => {
                // Who reaches a page through this group may have changed,
                // let the next tick re-check every sub.
                self.since_sweep = SWEEP_TICKS;
            }
            Kind::Page => {
                if op.seq == 0 {
                    let ro = ro.clone();
                    self.index_roster(&ro);
                    self.open_log(id, &creator(&ro));
                }
                match &op.body {
                    Body::Wipe { before } => self.wipe_log(id, *before),
                    Body::Ban { person } => self.purge_person(id, person),
                    Body::Delete {} => {
                        self.drop_log(id);
                        self.drop_page_names(id);
                    }
                    _ => {}
                }
                self.woke.insert(id.to_string());
            }
        }
    }

    fn open_log(&mut self, page: &str, owner: &str) {
        let log = sealed::Log::new(owner.to_string());
        if let Err(e) = self.db.execute(
            "INSERT OR REPLACE INTO logs (page, owner, base, gen) VALUES (?1, ?2, 0, ?3)",
            rusqlite::params![page, owner, log.gen as i64],
        ) {
            eprintln!("keeper: open log {page}: {e}");
        }
        self.logs.insert(page.to_string(), log);
    }

    /// A roster `wipe{before}`: the frames before it go (forward-looking,
    /// replicas that already merged keep their copy). With the frame's
    /// hint the cut happens only under the generation `before` was
    /// counted in, and never past the compaction's first part, which
    /// the keeper finds by id under its own numbering (audit finding 7).
    // r[impl sync.compact.gen]
    fn wipe_log(&mut self, page: &str, before: u64) {
        let Some(log) = self.logs.get(page) else {
            return;
        };
        let mut before = before;
        if let Some(h) = self.wipe_hint.take() {
            if h.gen != log.gen {
                eprintln!("keeper: wipe {page}: counted under gen {}, the log is at {}, not cut", h.gen, log.gen);
                return;
            }
            if let Some(keep) = h.keep.as_deref() {
                let id: Option<[u8; 32]> = literate_seal::unhex(keep).ok().and_then(|v| v.try_into().ok());
                match id.and_then(|id| sealedlog::seq_of(&self.db, page, &id)) {
                    Some(at) => before = before.min(at),
                    None => {
                        eprintln!("keeper: wipe {page}: the part it keeps is not in the log, not cut");
                        return;
                    }
                }
            }
        }
        let first = before.min(log.end());
        if first <= log.base {
            return;
        }
        match sealedlog::wipe_before(&self.db, page, first) {
            Ok((n, bytes)) => {
                let owner = {
                    let log = self.logs.get_mut(page).expect("checked");
                    log.base = first;
                    log.count = log.count.saturating_sub(n);
                    log.bytes = log.bytes.saturating_sub(bytes);
                    log.owner.clone()
                };
                self.uncharge_sealed(&owner, bytes);
            }
            Err(e) => eprintln!("keeper: wipe {page}: {e}"),
        }
    }

    /// A ban purges the person's frames from the served log and moves
    /// the generation (positions renumber), so every sub replays.
    fn purge_person(&mut self, page: &str, person: &str) {
        let Some(log) = self.logs.get(page) else {
            return;
        };
        let gen = sealed::next_gen(log.gen);
        match sealedlog::purge_writer(&self.db, page, person, log.base, gen) {
            Ok((count, bytes, gone)) if gone => {
                let (owner, freed) = {
                    let log = self.logs.get_mut(page).expect("checked");
                    let freed = log.bytes.saturating_sub(bytes);
                    log.count = count;
                    log.bytes = bytes;
                    log.gen = gen;
                    (log.owner.clone(), freed)
                };
                self.uncharge_sealed(&owner, freed);
                for p in self.peers.values_mut() {
                    if let Some(s) = p.subs.get_mut(page) {
                        s.at = 0;
                        s.answer = true;
                    }
                }
            }
            Ok(_) => {}
            Err(e) => eprintln!("keeper: purge {person} from {page}: {e}"),
        }
    }

    fn drop_log(&mut self, page: &str) {
        if let Some(log) = self.logs.remove(page) {
            self.uncharge_sealed(&log.owner, log.bytes);
        }
        let _ = sealedlog::drop_page(&self.db, page);
        let _ = self.db.execute("DELETE FROM logs WHERE page = ?1", [page]);
        self.chat.remove(page);
    }

    /// Credit `bytes` freed from one of `owner`'s logs.
    fn uncharge_sealed(&mut self, owner: &str, bytes: u64) {
        self.sealed_total = self.sealed_total.saturating_sub(bytes);
        if let Some(n) = self.owner_bytes.get_mut(owner) {
            *n = n.saturating_sub(bytes);
            if *n == 0 {
                self.owner_bytes.remove(owner);
            }
        }
    }

    /// Start hearing rosters: what the link lacks now (after `from[id]`),
    /// then every new op. A roster is readable by anyone who knows its
    /// id, persons publish their box keys there, link holders find
    /// their wraps there, and page ids are unguessable.
    fn on_watch(
        &mut self,
        remote_id: &str,
        ids: Vec<String>,
        from: &BTreeMap<String, u64>,
    ) -> Vec<Out> {
        let mut out = Vec::new();
        for id in ids {
            {
                let Some(p) = self.peers.get_mut(remote_id) else {
                    return out;
                };
                if p.watches.len() >= MAX_WATCHES && !p.watches.contains(&id) {
                    break;
                }
                p.watches.insert(id.clone());
            }
            out.extend(self.roster_out(remote_id, &id, from.get(&id).map(|s| s + 1).unwrap_or(0)));
        }
        out
    }

    /// Roster `id`'s ops from `from` on, as frames for `remote_id`.
    fn roster_out(&self, remote_id: &str, id: &str, from: u64) -> Vec<Out> {
        match self.rosters.get(id) {
            None => vec![to_peer(
                remote_id,
                Frame::Roster {
                    id: id.to_string(),
                    ops: vec![],
                    more: None,
                    missing: Some(true),
                    wipe: None,
                    capability: None,
            push: false,
                },
            )],
            Some(ro) if from > ro.seq() => vec![],
            Some(ro) => split::roster_frames(id, &ro.ops()[from as usize..], FRAME_BUDGET)
                .into_iter()
                .map(|f| to_peer(remote_id, f))
                .collect(),
        }
    }

    // ── pages ──────────────────────────────────────────────────────

    /// May this link read `page`? Its person holds a role there,
    /// directly or through a group, or the page is public, or the sub
    /// reads through a bearer link the page still lists.
    fn can_read(&self, remote_id: &str, page: &str) -> bool {
        if self.withheld_page(page) {
            return false;
        }
        let Some(ro) = self
            .rosters
            .get(page)
            .filter(|r| r.kind == Kind::Page && !r.deleted)
        else {
            return false;
        };
        let peer = self.peers.get(remote_id);
        let by_person = match peer.and_then(|p| p.person.as_deref()) {
            Some(p) => ro.role_of(p, &self.rosters).is_some(),
            None => ro.access_now() >= roster::Access::Read,
        };
        by_person
            || peer
                .and_then(|p| p.subs.get(page))
                .and_then(|s| s.link.as_deref())
                .is_some_and(|l| link_reads(ro, l))
    }

    fn on_sub(
        &mut self,
        remote_id: &str,
        page: &str,
        tip_b64: &str,
        link: Option<LinkProof>,
    ) -> Vec<Out> {
        // A link proof: the link signed this page for this device, and the
        // page lists the link.
        let link = link.filter(|p| {
            self.rosters
                .get(page)
                .is_some_and(|ro| link_reads(ro, &p.link))
                && unb64(&p.sig).ok().is_some_and(|sig| {
                    literate_seal::identity::verify_sig(
                        &p.link,
                        &link_sub_bytes(page, remote_id),
                        &sig,
                    )
                    .is_ok()
                })
        });
        let linked = link.as_ref().map(|p| p.link.clone());
        if !self.can_read(remote_id, page) && linked.is_none() {
            return self.deny_read(remote_id, page);
        }
        if tip_b64.len() > MAX_TIP_B64 {
            return vec![];
        }
        let claimed = unb64(tip_b64).unwrap_or_default();
        let (start, serve) = sealed::claim(&claimed, self.logs.get(page));
        let Some(peer) = self.peers.get_mut(remote_id) else {
            return vec![];
        };
        // Admitted, a later revoke must deny afresh.
        peer.deny_stamps.remove(page);
        // At the cap, drop the oldest sub to make room, a silent refusal
        // leaves the client waiting out a fetch timeout.
        while peer.subs.len() >= MAX_SUBS_PER_VISITOR && !peer.subs.contains_key(page) {
            let Some(oldest) = peer.sub_order.pop_front() else {
                break;
            };
            peer.subs.remove(&oldest);
        }
        let fresh = !peer.subs.contains_key(page);
        if fresh {
            peer.sub_order.push_back(page.to_string());
        }
        // A sub hears the page's roster too.
        if peer.watches.len() < MAX_WATCHES {
            peer.watches.insert(page.to_string());
        }
        // Exactly where the client says, under the serve id it chose: it
        // drops chunks of earlier serves, so rewinding a live sub sends
        // nothing it will misread.
        let sub = peer.subs.entry(page.to_string()).or_insert(Sub {
            at: 0,
            answer: true,
            serve: 0,
            link: None,
        });
        if linked.is_some() {
            sub.link = linked;
        }
        sub.at = start;
        sub.serve = serve;
        sub.answer = true;
        let mut out = self.push(remote_id, page);
        self.note_busy(remote_id, page);
        if fresh {
            out.extend(self.chat_tail(remote_id, page));
        }
        out
    }

    /// Refuse a read, deduped per page: a client re-subbing a page it
    /// can't read hears it once, until the situation changes.
    fn deny_read(&mut self, remote_id: &str, page: &str) -> Vec<Out> {
        let Some(peer) = self.peers.get_mut(remote_id) else {
            return vec![];
        };
        if peer.deny_stamps.contains_key(page) {
            return vec![];
        }
        if peer.deny_stamps.len() >= MAX_DENY_STAMPS {
            while let Some(oldest) = peer.deny_order.pop_front() {
                if peer.deny_stamps.remove(&oldest).is_some() {
                    break;
                }
            }
        }
        peer.deny_order.push_back(page.to_string());
        peer.deny_stamps.insert(page.to_string(), "read".into());
        deny(remote_id, page, "read")
    }

    /// SHA-256 over the exact span preimage the browser computes
    /// (`gossipsync.ts`): a domain separator, length-prefixed page id,
    /// generation, end-exclusive bounds, then each envelope head id in
    /// keeper order.
    fn gossip_span_hash(page: &str, gen: u64, from: u64, upto: u64, ids: &[[u8; 32]]) -> String {
        let mut h = Sha256::new();
        h.update(b"lit/gossip-span/1\0");
        h.update((page.as_bytes().len() as u32).to_le_bytes());
        h.update(page.as_bytes());
        h.update(gen.to_le_bytes());
        h.update(from.to_le_bytes());
        h.update(upto.to_le_bytes());
        for id in ids {
            h.update(id);
        }
        let digest: [u8; 32] = h.finalize().into();
        literate_seal::hex_lower(&digest)
    }

    /// Confirm or reject a gossiped ciphertext span without serving the
    /// ciphertext. Only a current reader may ask: the answer reveals
    /// ordering metadata the ordinary log serve would reveal anyway.
    fn on_span(&mut self, remote_id: &str, page: &str, from: u64, upto: u64, gen: u64, hash: &str, tag: Option<String>) -> Vec<Out> {
        let (base, end, ok) = if !self.can_read(remote_id, page) {
            (0, 0, false)
        } else if let Some(log) = self.logs.get(page) {
            let end = log.end();
            let mut ok = gen == log.gen
                && upto > from
                && upto - from <= MAX_SPAN_CONFIRM
                && from >= log.base
                && upto <= end
                && hash.len() == 64
                && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
            if ok {
                let ids = sealedlog::ids_in(&self.db, page, from, upto);
                ok = ids.len() as u64 == upto - from && Self::gossip_span_hash(page, gen, from, upto, &ids) == hash;
            }
            (log.base, end, ok)
        } else {
            (0, 0, false)
        };
        vec![to_peer(
            remote_id,
            Frame::Spanok {
                key: page.to_string(),
                from,
                upto,
                gen,
                ok,
                base,
                end,
                tag,
            },
        )]
    }

    /// A page write: a replay of a stored envelope answers `wrote` at
    /// once. A new one passes its signature, its cited state against
    /// the rosters (live, the writer may write *now*), the meters and
    /// the quotas, and appends verbatim. Every answer echoes the head
    /// id, and `wrote`'s tip is the log's end after it.
    fn on_put(&mut self, remote_id: &str, page: &str, bytes_b64: &str, capability: Option<&str>, push: bool) -> Vec<Out> {
        // Every put gets an answer, also one with bytes no envelope
        // could be: a writer that pairs by position must not shift.
        // r[impl wire.answered]
        let Ok(bytes) = unb64(bytes_b64) else {
            return deny_put(remote_id, page, "write", None);
        };
        let id = literate_seal::envelope::id_of(&bytes).map(|i| literate_seal::hex_lower(&i));
        if bytes.len() > MAX_SEAL_FRAME {
            return deny_put(remote_id, page, "size", id);
        }
        // Idempotency before policy: a replay of a stored envelope (its
        // signature checks, so it is the writer's own bytes) is never a
        // meter's or a quota's refusal.
        // r[impl wire.replay-safe]
        if let Ok((head, _)) = literate_seal::envelope::check_with(page, &bytes, |person, device, as_of| {
            self.rosters
                .get(person)
                .and_then(|r| r.device_crypto_at(device, as_of))
                .and_then(|k| literate_seal::unhex(&k.mldsa).ok())
        }) {
            if self.logs.contains_key(page) && sealedlog::seen(&self.db, page, &head.id) {
                return self.wrote(remote_id, page, &head.id);
            }
        }
        let now = now_ms();
        if !self.meter_transport(remote_id, bytes.len(), now) {
            self.hit(remote_id, "write-rate");
            return deny_put(remote_id, page, "write", id);
        }
        let head = match self.authorized(page, &bytes, now) {
            Ok(h) => h,
            Err(why) => return deny_put(remote_id, page, why, id),
        };
        let capability = match Self::push_frame_capability(capability, push) {
            Ok(c) => c,
            Err(why) => return deny_put(remote_id, page, &why, id),
        };
        if let Some(capability) = capability {
            if let Err(why) = self.check_page_push_cap(page, capability, now, remote_id) {
                return deny_put(remote_id, page, &why, id);
            }
        }
        let person = head.cite.person.clone();
        let Some(log) = self.logs.get_mut(page) else {
            return deny_put(remote_id, page, "write", id);
        };
        if let Err(why) = log.admit(&person, bytes.len(), now) {
            return deny_put(
                remote_id,
                page,
                if why == "full" { "quota" } else if why == "rate" { "rate" } else { "write" },
                id,
            );
        }
        // The cap and the quotas check the bytes as sent; the charge is
        // what the log stores (`sealedlog::append`), at most that.
        let len = bytes.len() as u64;
        let owner = log.owner.clone();
        if self.owner_bytes.get(&owner).copied().unwrap_or(0) + len > OWNER_SEALED_BYTES
            || self.sealed_total + len > SEALED_GLOBAL_BYTES
        {
            self.hit(remote_id, "sealed-quota");
            return deny_put(remote_id, page, "quota", id);
        }
        let log = self.logs.get_mut(page).expect("checked");
        let end = log.end();
        let charged = match sealedlog::append(&self.db, page, end, &person, &head.id, &bytes) {
            Ok(n) => n,
            Err(e) => {
                eprintln!("keeper: append {page}: {e}");
                return deny_put(remote_id, page, "write", id);
            }
        };
        log.stored(charged as usize);
        self.woke.insert(page.to_string());
        *self.owner_bytes.entry(owner).or_default() += charged;
        self.sealed_total += charged;
        self.wrote(remote_id, page, &head.id)
    }

    /// `wrote` for envelope `id` on `page`: the log end, the envelope's
    /// own position (absent once wiped) and the id.
    fn wrote(&self, remote_id: &str, page: &str, id: &[u8; 32]) -> Vec<Out> {
        let (end, gen) = self.logs.get(page).map_or((0, None), |log| (log.end(), Some(log.gen)));
        // r[impl sync.model.lost]
        let at = sealedlog::seq_of(&self.db, page, id);
        vec![to_peer(
            remote_id,
            Frame::Wrote {
                key: page.to_string(),
                tip: b64(&sealed::frontier(end)),
                at,
                gen,
                id: Some(literate_seal::hex_lower(id)),
            },
        )]
    }

    /// The per-transport meter: a writer cycling persons still crosses
    /// one transport. Stale windows reset on touch; dead entries prune
    /// when the map grows.
    fn meter_transport(&mut self, remote_id: &str, len: usize, now: i64) -> bool {
        if self.ep_rate.len() > 4096 {
            self.ep_rate.retain(|_, (t, _, _)| now - *t < 120_000);
        }
        let w = self
            .ep_rate
            .entry(remote_id.to_string())
            .or_insert((now, 0, 0));
        if now - w.0 >= 60_000 {
            *w = (now, 0, 0);
        }
        w.1 += 1;
        w.2 += len as u64;
        w.1 <= EP_SEAL_WUPDS_PER_MIN && w.2 <= EP_SEAL_BYTES_PER_MIN
    }

    /// Verify an envelope for `page` and check its writer may write now.
    fn authorized(
        &self,
        page: &str,
        bytes: &[u8],
        now: i64,
    ) -> Result<literate_seal::envelope::EnvelopeHead, &'static str> {
        // r[impl keeper.takedown.page]
        if self.withheld_page(page) {
            return Err("removed");
        }
        let ro = self
            .rosters
            .get(page)
            .filter(|r| r.kind == Kind::Page && !r.deleted)
            .ok_or("write")?;
        let (head, _) = literate_seal::envelope::check_with(page, bytes, |person, device, as_of| {
            self.rosters
                .get(person)
                .and_then(|r| r.device_crypto_at(device, as_of))
                .and_then(|k| literate_seal::unhex(&k.mldsa).ok())
        })
        .map_err(|_| "write")?;
        roster::authorize(
            ro,
            &head,
            &self.rosters,
            Mode::Host {
                now: now.max(0) as u64,
            },
        )
        .map_err(|_| "write")?;
        Ok(head)
    }

    /// One subscription's next serve, membership re-checked every push,
    /// so a removal or a ban stops the bytes mid-stream.
    fn push(&mut self, remote_id: &str, page: &str) -> Vec<Out> {
        if !self.can_read(remote_id, page) {
            return vec![];
        }
        self.push_sealed(remote_id, page)
    }

    /// The sealed push, verbatim envelopes from the served position.
    /// K-5: one call serves at most one chunk under `FRAME_BUDGET`, and
    /// only while the link's queue is under `BULK_LOW_WATER`; a longer
    /// log leaves `sub.at` short of the end and `tick` serves the next
    /// chunk once the link drains (`more: true` says so).
    fn push_sealed(&mut self, remote_id: &str, page: &str) -> Vec<Out> {
        let (served, sub_answer, serve) =
            match self.peers.get(remote_id).and_then(|p| p.subs.get(page)) {
                Some(s) => (s.at, s.answer, s.serve),
                None => return vec![],
            };
        let Some(log) = self.logs.get(page) else {
            return vec![];
        };
        let gen = log.gen;
        let fresh = served < log.end();
        if !fresh && !sub_answer {
            return vec![];
        }
        // A served position behind the wiped prefix resumes at the first
        // survivor; a wipe never moves a sub back.
        let start = served.max(log.base).min(log.end());
        let end = log.end();
        let fit = split::chunk_fit(page, SEALED_CHUNK_BUDGET);
        let (pending, skip) = if fresh {
            sealedlog::read_from(&self.db, page, start, &fit)
        } else {
            (Vec::new(), false)
        };
        let n = if skip {
            // Only a frame stored before the ingest cap could be this big
            //, it can never be served; step past it.
            eprintln!(
                "keeper: frame {start} of {page} is {} bytes — over the frame budget, skipped",
                sealedlog::frame_len(&self.db, page, start).unwrap_or(0)
            );
            1
        } else {
            pending.len()
        };
        let raw: usize = pending.iter().map(|f| 4 + f.len()).sum();
        if raw > 0 {
            let queued = self.backlog.as_ref().map_or(0, |f| f(remote_id))
                + self.bulk_out.get(remote_id).copied().unwrap_or(0);
            if queued >= BULK_LOW_WATER {
                // The link is still draining, `tick` retries.
                return vec![];
            }
            *self.bulk_out.entry(remote_id.to_string()).or_default() += split::chunk_len(page, raw);
        }
        self.sealed_chunk_out_bytes = self.sealed_chunk_out_bytes.saturating_add(split::chunk_len(page, raw) as u64);
        let mut body = Vec::with_capacity(raw);
        for f in &pending {
            body.extend_from_slice(&frame_blob(f));
        }
        let upto = if fresh { start + n as u64 } else { end };
        let more = upto < end;
        if let Some(s) = self
            .peers
            .get_mut(remote_id)
            .and_then(|p| p.subs.get_mut(page))
        {
            s.at = upto;
            s.answer = false;
        }
        vec![to_peer(
            remote_id,
            Frame::Chunk {
                key: page.to_string(),
                bytes: b64(&body),
                tip: b64(&sealed::tip(upto, gen, serve)),
                more: more.then_some(true),
            },
        )]
    }

    /// Install the link-queue probe that paces sealed-log serving.
    pub fn set_backlog_probe(&mut self, f: BacklogProbe) {
        self.backlog = Some(f);
    }

    /// The 100ms tick: hourly sweeps, then new frames out to subscribers.
    pub fn tick(&mut self) -> Vec<Out> {
        self.bulk_out.clear();
        let now = now_ms();
        if now - self.swept >= SWEEP_EVERY_MS {
            self.swept = now;
            // No blob sweep: a blob nobody fetches is kept. Only its
            // putter's `delblobs` drops one. r[impl blob.keep]
            self.sweep_posts(now);
            self.sweep_objs(now);
        }
        let mut out = std::mem::take(&mut self.queued);
        out.extend(self.sweep_ledger(now));
        // G-4: only subs that can have anything to send, those of pages
        // that changed since the last tick, and those mid-serve. A full
        // sweep every few seconds backs up anything that forgot to wake.
        self.since_sweep += 1;
        let mut pairs: Vec<(String, String)> = self.busy.drain().collect();
        if self.since_sweep >= SWEEP_TICKS {
            self.since_sweep = 0;
            self.woke.clear();
            pairs = self
                .peers
                .iter()
                .flat_map(|(id, p)| p.subs.keys().map(move |k| (id.clone(), k.clone())))
                .collect();
        } else if !self.woke.is_empty() {
            let woke = std::mem::take(&mut self.woke);
            for (id, p) in &self.peers {
                for k in p.subs.keys().filter(|k| woke.contains(*k)) {
                    pairs.push((id.clone(), k.clone()));
                }
            }
            pairs.sort_unstable();
            pairs.dedup();
        }
        for (id, page) in pairs {
            if self.sub_stale(&id, &page) {
                out.extend(self.push(&id, &page));
                self.note_busy(&id, &page);
            }
        }
        out
    }

    /// Does this sub have anything to send?
    fn sub_stale(&self, id: &str, page: &str) -> bool {
        match self.peers.get(id).and_then(|p| p.subs.get(page)) {
            Some(s) => self
                .logs
                .get(page)
                .is_some_and(|l| s.answer || s.at < l.end()),
            None => false,
        }
    }

    /// After a push: a sub still short of the end stays on the next
    /// tick's list. A sub the read gate refuses drops off, the next
    /// change re-checks it.
    fn note_busy(&mut self, id: &str, page: &str) {
        if self.sub_stale(id, page) && self.can_read(id, page) {
            self.busy.insert((id.to_string(), page.to_string()));
        }
    }

    // ── chat ───────────────────────────────────────────────────────

    /// `chat`, an ephemeral line on a page, an envelope through the
    /// same gate as a write. `from`/`at` are host-stamped. A bounded
    /// tail lets a late sub hear recent context; nothing persists.
    fn on_chat(&mut self, remote_id: &str, page: &str, body: &str) -> Vec<Out> {
        if body.is_empty() || body.len() > MAX_CHAT_BYTES {
            return vec![];
        }
        let Ok(raw) = unb64(body) else {
            return vec![];
        };
        let now = now_ms();
        if self.authorized(page, &raw, now).is_err() {
            return vec![];
        }
        let tail = self.chat.entry(page.to_string()).or_default();
        if tail.len() >= MAX_CHAT_TAIL {
            tail.pop_front();
        }
        tail.push_back((remote_id.to_string(), now, body.to_string()));
        let frame = Frame::Chat {
            key: page.to_string(),
            body: body.to_string(),
            from: Some(remote_id.to_string()),
            at: Some(now),
        };
        // r[impl privacy.link.bounds]
        self.peers
            .iter()
            .filter(|(id, p)| id.as_str() != remote_id && p.subs.contains_key(page))
            .filter(|(id, _)| self.can_read(id, page))
            .map(|(id, _)| to_peer(id, frame.clone()))
            .collect()
    }

    fn chat_tail(&self, remote_id: &str, page: &str) -> Vec<Out> {
        self.chat
            .get(page)
            .map(|q| {
                q.iter()
                    .map(|(from, at, body)| {
                        to_peer(
                            remote_id,
                            Frame::Chat {
                                key: page.to_string(),
                                body: body.clone(),
                                from: Some(from.clone()),
                                at: Some(*at),
                            },
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    // ── handles and names ──────────────────────────────────────────

    /// A record frame's cooldown, `false` once this link wrote one
    /// within the last second.
    fn record_cooled(&mut self, remote_id: &str) -> bool {
        let Some(p) = self.peers.get_mut(remote_id) else {
            return false;
        };
        if p.last_record.is_some_and(|t| t.elapsed() < RECORD_COOLDOWN) {
            self.hit(remote_id, "record-rate");
            return false;
        }
        p.last_record = Some(Instant::now());
        true
    }

    fn on_handle(&mut self, remote_id: &str, rec: Handle) -> Vec<Out> {
        let answer = |ok: bool, why: Option<&str>, held: Option<&Handle>| {
            vec![to_peer(
                remote_id,
                Frame::HandleOk {
                    handle: rec.handle.clone(),
                    ok,
                    why: why.map(str::to_string),
                    seq: held.map(|h| h.seq),
                    person: held.map(|h| h.person.clone()),
                },
            )]
        };
        let held = self.handles.get(&rec.handle).cloned();
        if self.is_gone(&rec.person) {
            return answer(false, Some("account deleted"), held.as_ref());
        }
        // Idempotency before policy: a record stored at this seq or past
        // it needs nothing, 'stale' names the winner so the asker can
        // tell "mine landed" from "someone else holds it", and a replay
        // never burns the record cooldown.
        if held.as_ref().is_some_and(|h| h.seq >= rec.seq) {
            return answer(false, Some("stale"), held.as_ref());
        }
        if !self.record_cooled(remote_id) {
            return answer(false, Some("rate"), held.as_ref());
        }
        let now = now_ms().max(0) as u64;
        if let Err(why) = names::check_handle(&rec, &self.rosters, Mode::Host { now }) {
            return answer(false, Some(why), held.as_ref());
        }
        if let Err(why) = names::admit_handle(held.as_ref(), &rec) {
            return answer(false, Some(why), held.as_ref());
        }
        let already = held
            .as_ref()
            .is_some_and(|h| !h.released && h.person == rec.person);
        // A reserved handle is the host's own person's to claim. A
        // holder's own update still lands. r[impl handle.reserved]
        if !rec.released
            && !already
            && rec.person != self.person
            && names::is_reserved_handle(&rec.handle)
        {
            return answer(false, Some("reserved"), held.as_ref());
        }
        // A fresh claim is ASCII and looks like no handle another person
        // holds. A holder's update of a handle claimed before these
        // rules still lands. r[impl handle.ascii] r[impl handle.confusable]
        if !rec.released && !already {
            if let Err(why) = names::new_handle_ok(&rec.handle) {
                return answer(false, Some(why), held.as_ref());
            }
            if let Some(other) = self.look_alike(&rec.handle, &rec.person) {
                let why = format!("looks like @{other}");
                return answer(false, Some(why.as_str()), held.as_ref());
            }
        }
        if !rec.released && !already {
            let holds = self
                .handles
                .values()
                .filter(|h| !h.released && h.person == rec.person)
                .count();
            if holds >= names::MAX_HANDLES_PER_PERSON {
                return answer(false, Some("too many handles"), held.as_ref());
            }
        }
        self.put_handle(rec.clone());
        answer(true, None, None)
    }

    fn put_handle(&mut self, rec: Handle) {
        let _ = self.db.execute(
            "INSERT OR REPLACE INTO handles (handle, rec) VALUES (?1, ?2)",
            rusqlite::params![rec.handle, serde_json::to_string(&rec).unwrap_or_default()],
        );
        self.index_handle(&rec);
        self.handles.insert(rec.handle.clone(), rec);
    }

    /// Keep `handle_skel` in step with one record: a held handle sits
    /// under its skeleton, a released one does not.
    fn index_handle(&mut self, rec: &Handle) {
        let skel = names::confusable_skeleton(&rec.handle);
        let list = self.handle_skel.entry(skel.clone()).or_default();
        list.retain(|h| *h != rec.handle);
        if !rec.released {
            list.push(rec.handle.clone());
        }
        if list.is_empty() {
            self.handle_skel.remove(&skel);
        }
    }

    /// A held handle of another person that reads like `h`, if any.
    /// `person` is the claimant: their own handles never block them.
    fn look_alike(&self, h: &str, person: &str) -> Option<String> {
        self.handle_skel
            .get(&names::confusable_skeleton(h))?
            .iter()
            .filter(|other| other.as_str() != h)
            .find(|other| {
                self.handles
                    .get(other.as_str())
                    .is_some_and(|r| !r.released && r.person != person)
            })
            .cloned()
    }

    fn on_lookup(
        &mut self,
        remote_id: &str,
        handles: &[String],
        persons: &[String],
        tag: Option<String>,
    ) -> Vec<Out> {
        let mut recs = Vec::new();
        let mut free = Vec::new();
        // A reserved handle is free only to the host's own person.
        let asker = self
            .peers
            .get(remote_id)
            .and_then(|p| p.person.clone())
            .unwrap_or_default();
        let host_asks = asker == self.person;
        // A released record answers too, a new claim must climb past
        // its seq.
        for h in handles.iter().take(MAX_LOOKUP) {
            let Some(c) = names::canon_handle(h) else {
                continue;
            };
            match self.handles.get(&c) {
                // A banned person's handle is withheld: neither a
                // record nor free. r[impl keeper.ban]
                Some(rec) if self.handle_hidden(rec) => {}
                Some(rec) => recs.push(rec.clone()),
                // Free means a claim would land: ASCII, not reserved,
                // and like no handle another person holds.
                None if (host_asks || !names::is_reserved_handle(&c))
                    && names::new_handle_ok(&c).is_ok()
                    && self.look_alike(&c, &asker).is_none() =>
                {
                    free.push(c)
                }
                None => {}
            }
        }
        let persons: HashSet<&String> = persons.iter().take(MAX_LOOKUP).collect();
        if !persons.is_empty() {
            let have: HashSet<String> = recs.iter().map(|r| r.handle.clone()).collect();
            recs.extend(
                self.handles
                    .values()
                    .filter(|h| {
                        !h.released
                            && persons.contains(&h.person)
                            && !have.contains(&h.handle)
                            && !self.handle_hidden(h)
                    })
                    .cloned(),
            );
        }
        // The read watermark: each record's person's roster seq as this
        // answer was made. A record checks out only against a roster at
        // least this fresh, the reader waits rather than weighing it
        // against a torn copy. r[impl wire.read-watermark]
        let mut rseqs = BTreeMap::new();
        for p in recs.iter().map(|r| &r.person).collect::<HashSet<_>>() {
            rseqs.insert(p.clone(), self.rosters.get(p).map_or(0, Roster::seq));
        }
        vec![to_peer(
            remote_id,
            Frame::Handles {
                recs,
                free,
                tag,
                rseqs,
            },
        )]
    }

    /// Admin seizure (`POST /__admin/seize`): free a held handle. The
    /// tombstone keeps its `seq`, so the old holder's records can't
    /// replay; the next claim is first-come.
    pub fn seize(&mut self, handle: &str) -> Option<String> {
        self.seize_by(handle, "http", "POST /__admin/seize")
    }

    fn on_name(&mut self, remote_id: &str, rec: Name, capability: Option<&str>, push: bool) -> Vec<Out> {
        let answer = |ok: bool, why: Option<&str>, seq: Option<u64>| {
            vec![to_peer(
                remote_id,
                Frame::NameOk {
                    person: rec.person.clone(),
                    name: rec.name.clone(),
                    ok,
                    why: why.map(str::to_string),
                    seq,
                    page: None,
                },
            )]
        };
        let key = (rec.person.clone(), rec.name.clone());
        let held = self.names.get(&key).cloned();
        // Idempotency before policy: stored at this seq or past it,
        // a replay answers 'stale' with the stored seq (a publish it
        // covers already landed) and never burns the record cooldown.
        // The stored page tells the asker whether the record is its own
        // replay or another device's (audit finding 6).
        // r[impl name.stale-page]
        if let Some(h) = held.as_ref().filter(|h| h.seq >= rec.seq) {
            return vec![to_peer(
                remote_id,
                Frame::NameOk {
                    person: rec.person.clone(),
                    name: rec.name.clone(),
                    ok: false,
                    why: Some("stale".into()),
                    seq: Some(h.seq),
                    page: Some(h.page.clone()),
                },
            )];
        }
        if self.is_gone(&rec.person) {
            return answer(false, Some("account deleted"), None);
        }
        // A deleted name's older record is a replay. r[impl page.delete.names]
        if held.is_none() {
            if let Some(floor) = self.name_floor(&rec.person, &rec.name).filter(|f| *f >= rec.seq) {
                return answer(false, Some("stale"), Some(floor));
            }
        }
        if !self.record_cooled(remote_id) {
            return answer(false, Some("rate"), None);
        }
        let now = now_ms().max(0) as u64;
        if let Err(why) = names::check_name(&rec, &self.rosters, Mode::Host { now }) {
            return answer(false, Some(why), None);
        }
        // A person names only a page they hold a role on as a member; the
        // public floor does not count. Records already stored are kept
        // (boot replay does not ask), so a stray from before this check
        // needs its own cleanup (🧪/sync-dst finding 5).
        // r[impl name.role]
        if !rec.page.is_empty() {
            let member = self
                .rosters
                .get(&rec.page)
                .filter(|r| r.kind == Kind::Page && !r.deleted)
                .and_then(|r| r.member_role_of(&rec.person, &self.rosters));
            if member.is_none() {
                return answer(false, Some("no role on that page"), held.map(|h| h.seq));
            }
        }
        if let Err(why) = names::admit_name(held.as_ref(), &rec) {
            return answer(false, Some(why), held.map(|h| h.seq));
        }
        // A taken-down name, or a name for a withheld page, stays down:
        // the author's next publish is refused. An unpublish still lands.
        // r[impl keeper.takedown.name]
        if !rec.page.is_empty()
            && (self.taken_down(TdKind::Name, &format!("{}/{}", rec.person, rec.name))
                || self.withheld_page(&rec.page))
        {
            return answer(false, Some("taken down"), held.map(|h| h.seq));
        }
        let capability = match Self::push_frame_capability(capability, push) {
            Ok(c) => c,
            Err(why) => return answer(false, Some(&why), held.map(|h| h.seq)),
        };
        if let Some(capability) = capability {
            let object_page = if rec.page.is_empty() {
                held.as_ref().map(|h| h.page.clone()).unwrap_or_default()
            } else {
                rec.page.clone()
            };
            if object_page.is_empty() {
                return answer(false, Some("push capability has no page to check"), held.map(|h| h.seq));
            }
            if let Err(why) = self.check_page_push_cap(&object_page, capability, now as i64, remote_id) {
                return answer(false, Some(&why), held.map(|h| h.seq));
            }
        }
        let fresh = !held.as_ref().is_some_and(|n| !n.page.is_empty());
        if fresh && !rec.page.is_empty() {
            let have = self
                .names
                .iter()
                .filter(|((p, _), n)| *p == rec.person && !n.page.is_empty())
                .count();
            if have >= names::MAX_NAMES_PER_PERSON {
                return answer(false, Some("too many names"), held.map(|h| h.seq));
            }
        }
        let _ = self.db.execute(
            "INSERT OR REPLACE INTO names (person, name, rec) VALUES (?1, ?2, ?3)",
            rusqlite::params![
                rec.person,
                rec.name,
                serde_json::to_string(&rec).unwrap_or_default()
            ],
        );
        self.names.insert(key, rec.clone());
        answer(true, None, None)
    }

    fn on_getnames(&self, remote_id: &str, person: &str, tag: Option<String>) -> Vec<Out> {
        let recs: Vec<Name> = self
            .names
            .range((person.to_string(), String::new())..)
            .take_while(|((p, _), _)| p == person)
            .filter(|(_, n)| !self.name_hidden(n))
            .map(|(_, n)| n.clone())
            .collect();
        // The read watermark: the person's roster seq as this list was
        // made, a name checks out against a roster at least this fresh.
        let rseq = self.rosters.get(person).map_or(0, Roster::seq);
        vec![to_peer(
            remote_id,
            Frame::Names {
                person: person.to_string(),
                recs,
                rseq,
                tag,
            },
        )]
    }

    // ── standard.site verification (`atproto.rs`) ──────────────────

    /// The person who holds `handle` and may be shown: the record
    /// `lookup` would serve, held, by a person who is not gone. A
    /// banned, released, seized or unknown handle answers `None`.
    fn atproto_holder(&self, handle: &str) -> Option<&Handle> {
        self.handles
            .get(handle)
            .filter(|h| !h.released && !self.handle_hidden(h) && !self.is_gone(&h.person))
    }

    /// The DID `person`'s tie object names: their channel object
    /// `atproto`, public and not taken back, as a `tune` would serve it.
    fn atproto_did(&self, person: &str) -> Option<String> {
        if self.bans.contains(person) {
            return None;
        }
        let json: String = self
            .db
            .query_row(
                "SELECT rec FROM objects WHERE person = ?1 AND id = 'atproto' AND gone = 0",
                rusqlite::params![person],
                |r| r.get(0),
            )
            .ok()?;
        let o: Obj = serde_json::from_str(&json).ok()?;
        (o.to.is_empty() && !o.gone)
            .then(|| atproto::tie_did(&o.value))
            .flatten()
    }

    /// `person`'s published names as `getnames` would serve them, less
    /// the tombstones.
    fn atproto_names<'a>(&'a self, person: &'a str) -> impl Iterator<Item = &'a Name> + 'a {
        self.names
            .range((person.to_string(), String::new())..)
            .take_while(move |((p, _), _)| p == person)
            .filter(|(_, n)| !n.page.is_empty() && !self.name_hidden(n))
            .map(|(_, n)| n)
    }

    /// `GET /.well-known/site.standard.publication/p/<handle>`: the
    /// AT-URI of the publication record the holder of `handle` keeps in
    /// their atproto repo. `None` (a 404) when nobody shown holds the
    /// handle or they linked no account.
    // r[impl atproto.verify.publication]
    pub fn atproto_publication(&self, handle_seg: &str) -> Option<String> {
        let handle = atproto::path_handle(handle_seg)?;
        let h = self.atproto_holder(&handle)?;
        let did = self.atproto_did(&h.person)?;
        Some(atproto::publication_uri(&did, &h.person))
    }

    /// `GET /p/<handle>`: an index of the holder's published names. It
    /// carries the publication link when they linked an account.
    pub fn atproto_index(&self, handle_seg: &str) -> Option<String> {
        let handle = atproto::path_handle(handle_seg)?;
        let h = self.atproto_holder(&handle)?;
        let uri = self
            .atproto_did(&h.person)
            .map(|did| atproto::publication_uri(&did, &h.person));
        let names: Vec<String> = self.atproto_names(&h.person).map(|n| n.name.clone()).collect();
        Some(atproto::index_html(&handle, uri.as_deref(), &names))
    }

    /// `GET /p/<handle>/<path>`: the stub for one published name. It
    /// carries the document link when the holder linked an account, and
    /// sends a browser on to the page in the app.
    // r[impl atproto.verify.document]
    pub fn atproto_document(&self, handle_seg: &str, path: &str) -> Option<String> {
        let handle = atproto::path_handle(handle_seg)?;
        let name = atproto::path_name(path)?;
        let h = self.atproto_holder(&handle)?;
        let n = self
            .names
            .get(&(h.person.clone(), name))
            .filter(|n| !n.page.is_empty() && !self.name_hidden(n))?;
        let uri = self
            .atproto_did(&h.person)
            .map(|did| atproto::document_uri(&did, &n.page));
        Some(atproto::doc_html(&handle, &n.name, uri.as_deref()))
    }

    // ── channel objects ────────────────────────────────────────────

    /// Replay the public key-transparency chain. Corruption is fatal at
    /// open: serving behind a chain the keeper knows does not add up
    /// would make the detection story a decoration.
    // r[impl sec.keys.transparency]
    fn load_keytrans(&mut self) -> std::io::Result<()> {
        let rows: Vec<keytrans::KeyEntry> = (|| -> rusqlite::Result<Vec<keytrans::KeyEntry>> {
            let mut st = self
                .db
                .prepare("SELECT seq, prev, payload, at, hash FROM keytrans ORDER BY seq")?;
            let rows = st.query_map([], |r| {
                Ok(keytrans::KeyEntry {
                    seq: r.get::<_, i64>(0)?.max(0) as u64,
                    prev: r.get(1)?,
                    payload: r.get(2)?,
                    at: r.get(3)?,
                    hash: r.get(4)?,
                })
            })?;
            rows.collect()
        })()
        .map_err(to_io)?;
        let mut expect = 1u64;
        let mut prev = keytrans::ZERO_HASH.to_string();
        for e in rows {
            if e.seq != expect || e.prev != prev || e.hash != keytrans::entry_hash_of(&e) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("key-transparency chain does not replay at entry {expect}"),
                ));
            }
            prev = e.hash;
            expect += 1;
        }
        self.keytrans_tip = prev;
        self.keytrans_seq = expect - 1;
        Ok(())
    }

    /// Pre-v10 `#keys` objects enter the log once, in store-stamp order.
    /// This is a migration for records the keeper already served, not
    /// evidence of their original ordering; the devlog names that limit.
    fn backfill_keytrans(&mut self) -> std::io::Result<()> {
        let rows: Vec<String> = (|| -> rusqlite::Result<Vec<String>> {
            let mut st = self.db.prepare(
                "SELECT o.rec FROM obj_chans c JOIN objects o ON o.person = c.person AND o.id = c.id                  WHERE c.chan = 'keys' ORDER BY o.at, o.person, o.id",
            )?;
            let rows = st.query_map([], |r| r.get::<_, String>(0))?;
            rows.collect()
        })()
        .map_err(to_io)?;
        for json in rows {
            let Ok(rec) = serde_json::from_str::<Obj>(&json) else {
                continue;
            };
            let have = self
                .db
                .query_row(
                    "SELECT 1 FROM keytrans WHERE person = ?1 AND objid = ?2 AND objseq = ?3",
                    rusqlite::params![rec.person, rec.id, rec.seq as i64],
                    |_| Ok(()),
                )
                .is_ok();
            if !have {
                self.append_keytrans(&rec, rec.at).map_err(to_io)?;
            }
        }
        Ok(())
    }

    /// Build the next chain entry for `rec` without advancing the chain.
    fn keytrans_entry(&self, rec: &Obj, at: i64) -> keytrans::KeyEntry {
        keytrans::entry_for(self.keytrans_seq + 1, &self.keytrans_tip, rec, at)
    }

    /// Build the next chain entry for a non-channel-object public key payload.
    /// MLS key packages use this so their binding and object registrations share
    /// one fork-evident history rather than two unrelated transparency logs.
    fn keytrans_payload_entry(&self, payload: String, at: i64) -> keytrans::KeyEntry {
        keytrans::entry_for_payload(self.keytrans_seq + 1, &self.keytrans_tip, payload, at)
    }

    /// Advance the in-memory chain after its row is durable.
    fn note_keytrans_entry(&mut self, e: &keytrans::KeyEntry) {
        self.keytrans_tip = e.hash.clone();
        self.keytrans_seq = e.seq;
    }

    /// Append one entry by itself (migration and tests). Object puts use
    /// the same row shape inside the object's store transaction instead.
    fn append_keytrans(&mut self, rec: &Obj, at: i64) -> rusqlite::Result<keytrans::KeyEntry> {
        let e = self.keytrans_entry(rec, at);
        self.db.execute(
            "INSERT INTO keytrans (seq, prev, payload, at, hash, person, objid, objseq) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            rusqlite::params![e.seq as i64, e.prev, e.payload, e.at, e.hash, rec.person, rec.id, rec.seq as i64],
        )?;
        self.note_keytrans_entry(&e);
        Ok(e)
    }

    /// The current signed head. `at` is the signing time; the chain
    /// position and hash are the comparative evidence.
    pub fn keytrans_head(&self) -> keytrans::KeyHead {
        keytrans::sign_head(&self.device, self.keytrans_seq, &self.keytrans_tip, now_ms())
    }

    /// The stored chain entry for one payload key, plus the current head.
    fn key_inclusion_for(&self, person: &str, objid: &str, objseq: u64) -> Option<keytrans::KeyInclusion> {
        let row = self
            .db
            .query_row(
                "SELECT seq, prev, payload, at, hash FROM keytrans WHERE person = ?1 AND objid = ?2 AND objseq = ?3",
                rusqlite::params![person, objid, i64::try_from(objseq).ok()?],
                |r| {
                    Ok(keytrans::KeyEntry {
                        seq: r.get::<_, i64>(0)?.max(0) as u64,
                        prev: r.get(1)?,
                        payload: r.get(2)?,
                        at: r.get(3)?,
                        hash: r.get(4)?,
                    })
                },
            )
            .ok()?;
        Some(keytrans::KeyInclusion {
            entry: row,
            head: self.keytrans_head(),
        })
    }

    /// The stored chain entry for one key object, plus the current head.
    fn key_inclusion(&self, rec: &Obj) -> Option<keytrans::KeyInclusion> {
        if !keytrans::is_key_obj(rec) {
            return None;
        }
        self.key_inclusion_for(&rec.person, &rec.id, rec.seq)
    }

    /// Inclusion metadata for one batch, keyed as `person/id/seq`.
    fn key_inclusions(&self, recs: &[Obj]) -> BTreeMap<String, keytrans::KeyInclusion> {
        recs.iter()
            .filter_map(|r| self.key_inclusion(r).map(|kt| (keytrans::obj_key(r), kt)))
            .collect()
    }

    /// Public tail endpoint shared by the wire and HTTP surfaces:
    /// entries after `since`, one bounded page, plus the current head.
    // r[impl sec.keys.transparency]
    pub fn keytrans_tail(&self, since: u64) -> (Vec<keytrans::KeyEntry>, keytrans::KeyHead, bool) {
        let mut rows: Vec<keytrans::KeyEntry> = (|| -> rusqlite::Result<Vec<keytrans::KeyEntry>> {
            let mut st = self.db.prepare(
                "SELECT seq, prev, payload, at, hash FROM keytrans WHERE seq > ?1 ORDER BY seq LIMIT ?2",
            )?;
            let since_i64 = i64::try_from(since).unwrap_or(i64::MAX);
            let rows = st.query_map(rusqlite::params![since_i64, (keytrans::TAIL_PAGE + 1) as i64], |r| {
                Ok(keytrans::KeyEntry {
                    seq: r.get::<_, i64>(0)?.max(0) as u64,
                    prev: r.get(1)?,
                    payload: r.get(2)?,
                    at: r.get(3)?,
                    hash: r.get(4)?,
                })
            })?;
            rows.collect()
        })()
        .unwrap_or_default();
        let more = rows.len() > keytrans::TAIL_PAGE;
        if more {
            rows.truncate(keytrans::TAIL_PAGE);
        }
        (rows, self.keytrans_head(), more)
    }

    fn on_keytrans(&mut self, remote_id: &str, since: Option<u64>, tag: Option<String>) -> Vec<Out> {
        let since = since.unwrap_or(0);
        let (entries, head, more) = self.keytrans_tail(since);
        vec![to_peer(
            remote_id,
            Frame::KeyTrans {
                since,
                entries,
                head,
                more,
                tag,
            },
        )]
    }

    /// A channel-object put (v6, `docs/channels.md`). One person's
    /// record at (person, id): a higher `seq` replaces it wholesale,
    /// its channels re-index, `gone` tombstones, and peers tuning any
    /// of its channels hear it live. The host stores metadata and
    /// (possibly sealed) bytes; the record stands by its signature.
    /// r[impl chan.object] r[impl chan.blind]
    fn on_obj(&mut self, remote_id: &str, mut rec: Obj, tag: Option<String>) -> Vec<Out> {
        let answer = |id: &str, ok: bool, why: Option<&str>, seq: Option<u64>, at: Option<i64>| {
            vec![to_peer(
                remote_id,
                Frame::ObjOk {
                    id: id.to_string(),
                    ok,
                    why: why.map(str::to_string),
                    seq,
                    at,
                    tag: tag.clone(),
                    pushed: false,
                },
            )]
        };
        let k = (rec.person.clone(), rec.id.clone());
        let held = self.obj_seqs.get(&k).cloned();
        // Idempotency before policy: a replay of the record already
        // stored answers `ok` with its first stamp and adds nothing; any
        // other record at-or-under the stored seq is stale, `seq` names
        // the winner so the sender can rebuild past it.
        if let Some((seq, sig, at, _)) = &held {
            if sig == &rec.sig {
                // A copied signature on altered routing metadata is not a retry.
                if dial::ext_of(&rec.id) == Some(dial::OPERATOR_EXT)
                    && names::check_obj(&rec, &self.rosters, Mode::Replay).is_err()
                {
                    return answer(&rec.id, false, Some("bad signature"), None, None);
                }
                return answer(&rec.id, true, None, Some(*seq), Some(*at));
            }
            if *seq >= rec.seq {
                return answer(&rec.id, false, Some("stale"), Some(*seq), Some(*at));
            }
        }
        if serde_json::to_string(&rec).map_or(usize::MAX, |j| j.len()) > MAX_OBJ_REC
            || rec.value.len() > MAX_OBJ_VALUE
        {
            return answer(&rec.id, false, Some("size"), None, None);
        }
        let now = now_ms();
        {
            let Some(p) = self.peers.get_mut(remote_id) else {
                return vec![];
            };
            if now - p.obj_rate.0 >= 60_000 {
                p.obj_rate = (now, 0);
            }
            if p.obj_rate.1 >= OBJ_PUTS_PER_MIN {
                return answer(&rec.id, false, Some("rate"), None, None);
            }
            p.obj_rate.1 += 1;
        }
        if let Err(why) = names::check_obj(
            &rec,
            &self.rosters,
            Mode::Host {
                now: now.max(0) as u64,
            },
        ) {
            return answer(&rec.id, false, Some(why), None, None);
        }
        // A push registration names where the device can be woken. The
        // keeper keeps it in its own table and never serves it on a
        // channel, the endpoint and its keys let anyone push to the device.
        if ringpush::is_reg_id(&rec.id) {
            return match self.on_push_reg(&rec, now) {
                Ok(seq) => answer(&rec.id, true, None, Some(seq), Some(now)),
                Err((why, seq)) => answer(&rec.id, false, Some(why), seq, None),
            };
        }
        // A dial directory record is unique across persons: the first
        // claim holds the number, reserved numbers are the host's.
        // r[impl dial.ext.claim] r[impl dial.ext.reserved]
        let dial_ext = if dial::ext_of(&rec.id).is_some() {
            match dial::check_record(&rec.id, &rec.chans) {
                Ok(ext) => Some(ext),
                Err(why) => return answer(&rec.id, false, Some(why), None, None),
            }
        } else {
            None
        };
        if let (Some(ext), false) = (&dial_ext, rec.gone) {
            let holder = self.dial_owners.get(ext).map(String::as_str);
            let held = self
                .dial_owners
                .iter()
                .filter(|(e, p)| *p == &rec.person && *e != ext)
                .count();
            if let Err(why) = dial::admit_claim(ext, &rec.person, holder, held, rec.person == self.person) {
                return answer(&rec.id, false, Some(why), None, None);
            }
        }
        let operator = dial_ext.as_deref() == Some(dial::OPERATOR_EXT);
        let grant = if operator {
            match self.operator_grant_for(&rec, now) {
                Ok(grant) => grant,
                Err(why) => return answer(&rec.id, false, Some(why), None, None),
            }
        } else {
            None
        };
        // A live object counts against its person's caps; a tombstone
        // frees the slot (a revive counts fresh).
        let was_live = held.as_ref().is_some_and(|(_, _, _, gone)| !*gone);
        if !rec.gone {
            if !was_live
                && self.obj_counts.get(&rec.person).copied().unwrap_or(0) >= MAX_OBJS_PER_PERSON
            {
                return answer(&rec.id, false, Some("too many objects"), None, None);
            }
            for c in &rec.chans {
                let have: i64 = self
                    .db
                    .query_row(
                        "SELECT COUNT(*) FROM obj_chans WHERE chan = ?1 AND person = ?2 AND id != ?3",
                        rusqlite::params![c, rec.person, rec.id],
                        |r| r.get(0),
                    )
                    .unwrap_or(0);
                if have >= MAX_OBJS_PER_CHAN_PERSON as i64 {
                    return answer(&rec.id, false, Some("channel full"), None, None);
                }
            }
        }
        rec.at = now;
        let json = serde_json::to_string(&rec).unwrap_or_default();
        // A `#keys` object and its transparency entry commit or roll
        // back together. Serving a key the log cannot account for is
        // exactly the failure this log exists to expose.
        // r[impl sec.keys.transparency]
        let key_entry = keytrans::is_key_obj(&rec).then(|| self.keytrans_entry(&rec, now));
        let store = {
            let db = &mut self.db;
            (|| -> rusqlite::Result<()> {
                let tx = db.transaction()?;
                tx.execute(
                    "INSERT OR REPLACE INTO objects (person, id, seq, at, gone, rec) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    rusqlite::params![rec.person, rec.id, rec.seq as i64, rec.at, rec.gone, json],
                )?;
                tx.execute(
                    "DELETE FROM obj_chans WHERE person = ?1 AND id = ?2",
                    rusqlite::params![rec.person, rec.id],
                )?;
                for c in &rec.chans {
                    tx.execute(
                        "INSERT OR REPLACE INTO obj_chans (chan, person, id, at) VALUES (?1, ?2, ?3, ?4)",
                        rusqlite::params![c, rec.person, rec.id, rec.at],
                    )?;
                }
                if let Some(e) = &key_entry {
                    tx.execute(
                        "INSERT INTO keytrans (seq, prev, payload, at, hash, person, objid, objseq) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                        rusqlite::params![e.seq as i64, e.prev, e.payload, e.at, e.hash, rec.person, rec.id, rec.seq as i64],
                    )?;
                }
                tx.commit()
            })()
        };
        if let Err(e) = store {
            eprintln!("keeper: obj {}:{}: {e}", rec.person, rec.id);
            return answer(&rec.id, false, Some("store"), None, None);
        }
        if let Some(e) = &key_entry {
            self.note_keytrans_entry(e);
        }
        match (was_live, rec.gone) {
            (false, false) => *self.obj_counts.entry(rec.person.clone()).or_default() += 1,
            (true, true) => {
                let n = self.obj_counts.entry(rec.person.clone()).or_default();
                *n = n.saturating_sub(1);
            }
            _ => {}
        }
        self.obj_seqs
            .insert(k, (rec.seq, rec.sig.clone(), rec.at, rec.gone));
        if operator {
            self.operator_grant = grant;
        }
        if let Some(ext) = dial_ext {
            if !rec.gone {
                self.dial_owners.insert(ext, rec.person.clone());
            } else if self.dial_owners.get(&ext) == Some(&rec.person) {
                self.dial_owners.remove(&ext);
            }
        }
        let pushed = !rec.gone && self.note_ring(remote_id, &rec, now);
        let mut out = if tag.is_some() {
            answer(&rec.id, true, None, Some(rec.seq), Some(rec.at))
        } else {
            vec![]
        };
        // r[impl push.ring.wait]
        if let Some(Out { frame: Frame::ObjOk { pushed: p, .. }, .. }) = out.first_mut() {
            *p = pushed;
        }
        // Live push to every link tuning one of its channels, the
        // sender's own ok already tells it the put landed.
        let rec_kt = self.key_inclusion(&rec);
        for (id, p) in &self.peers {
            if id == remote_id {
                continue;
            }
            if rec.chans.iter().any(|c| p.tunes.contains(c)) {
                out.push(to_peer(
                    id,
                    Frame::Obj {
                        rec: rec.clone(),
                        tag: None,
                        kt: rec_kt.clone(),
                    },
                ));
            }
        }
        out
    }

    /// Store or revoke a device's `push.<device>` registration. The
    /// signature and the device's roster membership are already checked.
    /// `Ok(seq)`: the registration now held. `Err((why, held seq))`.
    // r[impl push.reg.record] r[impl push.reg.revoke]
    fn on_push_reg(&mut self, rec: &Obj, now: i64) -> Result<u64, (&'static str, Option<u64>)> {
        let held = ringpush::held(&self.db, &rec.person, &rec.device).map_err(|_| ("store", None))?;
        if let Some(h) = held.filter(|h| h.seq >= rec.seq) {
            // The same registration again is a replay. Anything else at
            // or under the held seq is stale, `seq` names the winner.
            let same = !rec.gone
                && h.seq == rec.seq
                && ringpush::check_reg(&rec.id, &rec.device, &rec.value).is_ok_and(|r| r == h.reg);
            return if same { Ok(h.seq) } else { Err(("stale", Some(h.seq))) };
        }
        if rec.gone {
            ringpush::revoke(&self.db, &rec.person, &rec.device, rec.seq).map_err(|_| ("store", None))?;
            return Ok(rec.seq);
        }
        if !rec.to.is_empty() {
            return Err(("push registration must be plaintext", None));
        }
        let reg = ringpush::check_reg(&rec.id, &rec.device, &rec.value).map_err(|why| (why, None))?;
        match ringpush::upsert(&self.db, &rec.person, &rec.device, rec.seq, &reg, now) {
            Ok(_) => Ok(rec.seq),
            Err(e) if e.contains("too many") => Err(("too many push devices", None)),
            Err(_) => Err(("store", None)),
        }
    }

    // r[impl dial.operator.delegate]
    // Called only after check_obj verifies the signer against its roster.
    fn operator_grant_for(&self, rec: &Obj, now: i64) -> Result<Option<dial::Grant>, &'static str> {
        if rec.person != self.person {
            return Err("reserved");
        }
        if rec.seq == 0 || rec.seq > 9_007_199_254_740_991 {
            return Err("bad Operator sequence");
        }
        let grant = dial::Grant::read(rec)?;
        if let Some(g) = &grant {
            if self.is_gone(&g.person) || !self.rosters.get(&g.person).is_some_and(|r| r.kind == Kind::Person) {
                return Err("unknown Operator");
            }
            if !g.active(now) {
                return Err("expired Operator grant");
            }
        }
        Ok(grant)
    }

    fn operator_at(&self, now: i64) -> &str {
        self.operator_grant.as_ref().filter(|g| g.active(now) && !self.is_gone(&g.person))
            .map_or(self.person.as_str(), |g| g.person.as_str())
    }

    /// A ring on `dial:ring:<N>` that no device of the number's owner
    /// heard lately becomes a ring push to the owner's registered
    /// devices. Operator 0 with no claim belongs to the keeper's person.
    /// Whether the ring became a ring push.
    // r[impl push.ring.when]
    fn note_ring(&mut self, from: &str, rec: &Obj, now: i64) -> bool {
        let Some(ext) = rec
            .chans
            .iter()
            .find_map(|c| c.strip_prefix(ringpush::RING_CHAN_PREFIX))
            .and_then(dial::canon_ext)
        else {
            return false;
        };
        let owner = if ext == dial::OPERATOR_EXT && !self.person.is_empty() {
            self.operator_at(now).to_owned()
        } else if let Some(person) = self.dial_owners.get(&ext) {
            person.clone()
        } else {
            return false;
        };
        let chan = format!("{}{ext}", ringpush::RING_CHAN_PREFIX);
        let live = self.peers.iter().any(|(id, p)| {
            id != from
                && p.person.as_deref() == Some(owner.as_str())
                && p.tunes.contains(&chan)
                && now - p.heard < ringpush::LIVE_MS
        });
        if live {
            return false;
        }
        self.ring_seen.retain(|_, at| now - *at < ringpush::RING_DEDUPE_MS);
        let key = (rec.person.clone(), rec.id.clone());
        if self.ring_seen.contains_key(&key) {
            return false;
        }
        let sent = self.ring_sent.entry(owner.clone()).or_default();
        while sent.front().is_some_and(|t| now - *t >= 60_000) {
            sent.pop_front();
        }
        if sent.len() >= ringpush::RINGS_PER_MIN {
            return false;
        }
        let roster = self.rosters.get(&owner);
        let devices: Vec<ringpush::Device> = ringpush::devices_of(&self.db, &owner)
            .unwrap_or_default()
            .into_iter()
            .filter(|d| roster.is_some_and(|r| r.has_device(&d.device)))
            .collect();
        if devices.is_empty() {
            return false;
        }
        sent.push_back(now);
        self.ring_seen.insert(key, now);
        self.ring_pushes.push(ringpush::RingPush {
            payload: ringpush::ring_payload(&ext, now),
            owner,
            ext,
            devices,
        });
        true
    }

    /// Ring pushes owed since the last call, for the IO shell to send.
    pub fn take_ring_pushes(&mut self) -> Vec<ringpush::RingPush> {
        std::mem::take(&mut self.ring_pushes)
    }

    /// Subscribe this link to channels and backfill each: every stored
    /// object stamped after `from[chan]` (absent, from the start),
    /// oldest first, split into `objects` frames under the budget.
    /// Re-tuning a channel re-answers the backlog, that's the catch-up
    /// after a relink. r[impl chan.tune]
    fn on_tune(
        &mut self,
        remote_id: &str,
        chans: Vec<String>,
        from: &BTreeMap<String, i64>,
    ) -> Vec<Out> {
        let mut fresh = Vec::new();
        {
            let Some(p) = self.peers.get_mut(remote_id) else {
                return vec![];
            };
            for c in chans.iter().take(MAX_TUNES) {
                let Some(c) = names::canon_channel(c) else {
                    continue;
                };
                if p.tunes.len() >= MAX_TUNES && !p.tunes.contains(&c) {
                    continue;
                }
                fresh.push(c.clone());
                p.tunes.insert(c);
            }
        }
        let mut out = Vec::new();
        for c in fresh {
            let rows: Vec<Obj> = (|| -> rusqlite::Result<Vec<Obj>> {
                let mut st = self.db.prepare_cached(
                    "SELECT o.rec FROM obj_chans c JOIN objects o ON o.person = c.person AND o.id = c.id \
                     WHERE c.chan = ?1 AND o.at > ?2 ORDER BY o.at",
                )?;
                let rows = st.query_map(rusqlite::params![c, from.get(&c).copied().unwrap_or(i64::MIN)], |r| {
                    r.get::<_, String>(0)
                })?;
                Ok(rows.filter_map(|r| r.ok()).filter_map(|j| serde_json::from_str(&j).ok()).collect())
            })()
            .unwrap_or_default()
            .into_iter()
            .filter(|o: &Obj| !self.bans.contains(&o.person))
            .collect();
            let mut batch = Vec::new();
            let mut size = 0usize;
            for o in rows {
                let n = o.value.len() + 512;
                if size + n > FRAME_BUDGET && !batch.is_empty() {
                    let kts = self.key_inclusions(&batch);
                    out.push(to_peer(
                        remote_id,
                        Frame::Objects {
                            chan: c.clone(),
                            recs: std::mem::take(&mut batch),
                            more: Some(true),
                            kts,
                        },
                    ));
                    size = 0;
                }
                size += n;
                batch.push(o);
            }
            let kts = self.key_inclusions(&batch);
            out.push(to_peer(
                remote_id,
                Frame::Objects {
                    chan: c,
                    recs: batch,
                    more: None,
                    kts,
                },
            ));
        }
        out
    }

    /// Drop swept tombstones, a `gone` object outlives its TTL only as
    /// long as a late replay of it still deserves a `stale` answer.
    fn sweep_objs(&mut self, now: i64) {
        let gone: Vec<(String, String)> = (|| -> rusqlite::Result<Vec<(String, String)>> {
            let mut st = self
                .db
                .prepare("SELECT person, id FROM objects WHERE gone != 0 AND at + ?1 <= ?2")?;
            let rows = st.query_map(rusqlite::params![OBJ_GONE_TTL_MS, now], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
            rows.collect()
        })()
        .unwrap_or_default();
        for (person, id) in gone {
            // A deleted assignment must still defeat replay of a signed
            // open grant. Keep this single sequence even after the TTL.
            if person == self.person && dial::ext_of(&id) == Some(dial::OPERATOR_EXT) {
                continue;
            }
            let _ = self.db.execute(
                "DELETE FROM objects WHERE person = ?1 AND id = ?2 AND gone != 0",
                rusqlite::params![person, id],
            );
            let _ = self.db.execute(
                "DELETE FROM obj_chans WHERE person = ?1 AND id = ?2",
                rusqlite::params![person, id],
            );
            self.obj_seqs.remove(&(person, id));
        }
    }

    // ── inboxes ────────────────────────────────────────────────────

    /// The deny hint for a note an inbox cap refused: which cap, how
    /// full, and when the oldest note holding it back expires. Notes
    /// leave only by expiring; reading an inbox frees nothing, so the
    /// hint says so instead of letting a sender guess "ask them to read".
    fn full_hint(&self, kind: &str, what: &str, to: &str, from: &str) -> String {
        let (sql, params): (&str, Vec<&str>) = match kind {
            "box" => ("SELECT MIN(at) FROM posts WHERE to_person = ?1", vec![to]),
            "pair" => ("SELECT MIN(at) FROM posts WHERE to_person = ?1 AND COALESCE(NULLIF(sender, ''), from_dev) = ?2", vec![to, from]),
            "sender-bytes" => ("SELECT MIN(at) FROM posts WHERE COALESCE(NULLIF(sender, ''), from_dev) = ?1", vec![from]),
            _ => ("SELECT MIN(at) FROM posts", vec![]),
        };
        let oldest: Option<i64> = self
            .db
            .query_row(sql, rusqlite::params_from_iter(params), |r| r.get(0))
            .ok()
            .flatten();
        let frees = match oldest {
            Some(at) => {
                let mins = ((at + POST_TTL_MS - now_ms()) / 60_000).max(0);
                format!("; the oldest expires in {}h {}m", mins / 60, mins % 60)
            }
            None => String::new(),
        };
        format!(
            "full ({kind}): {what}{frees}. A note leaves when its recipient acks it (`ack` by note id) \
             or a week after sending. Put the rest in a card and send one note that points to it."
        )
    }

    /// A note to a person: stored for a week (each of their devices reads
    /// it), and delivered live to their devices listening now. The body
    /// is sealed by the sender; the host stamps `from`/`at`. A `tag` is
    /// the put's idempotency key, stored with the row, a replay finds
    /// it and answers `postok` with the first stamp, adding nothing.
    /// Why the recipient's note policy refuses a post from this device,
    /// or `None` when it takes it. A person always reaches their own
    /// devices; a device with no person reaches only `anyone` policies.
    fn note_refusal(&self, to: &str, remote_id: &str) -> Option<String> {
        let g = self.rosters.get(to)?.notes_from.as_ref()?;
        let sender = self.devices.get(remote_id);
        if sender.map(String::as_str) == Some(to) {
            return None;
        }
        let member = sender.is_some_and(|p| {
            self.rosters
                .get(g)
                .is_some_and(|gr| gr.role_of(p, &self.rosters).is_some())
        });
        if member {
            None
        } else {
            Some(format!(
                "notes: this person takes notes only from members of roster {}",
                &g[..g.len().min(12)]
            ))
        }
    }

    fn on_post(&mut self, remote_id: &str, post: Post, tag: Option<String>) -> Vec<Out> {
        if let Some(tag) = &tag {
            if let Ok(at) = self.db.query_row(
                "SELECT at FROM posts WHERE from_dev = ?1 AND tag = ?2",
                rusqlite::params![remote_id, tag],
                |r| r.get::<_, i64>(0),
            ) {
                return vec![to_peer(
                    remote_id,
                    Frame::PostOk {
                        to: post.to.clone(),
                        at,
                        tag: tag.clone(),
                    },
                )];
            }
        }
        if post.body.is_empty() || post.body.len() > MAX_POST_BYTES {
            return deny_tagged(remote_id, &post.to, "size", tag);
        }
        // A note needs a person behind it: a bare device key costs
        // nothing, so eight of them used to fill an inbox and 32 the
        // host's note pool (audit 2026-12-04 C3). A report to the host's
        // own person stays open to anyone; `file_report` bounds those.
        // The caps count the sending person, whatever device it uses.
        let sender = match self.devices.get(remote_id) {
            Some(p) => p.clone(),
            None if post.to == self.person => remote_id.to_string(),
            None => return deny_tagged(remote_id, &post.to, "no person", tag),
        };
        let src = self.peers.get(remote_id).map(|p| p.source.clone()).unwrap_or_default();
        if self.is_gone(&post.to)
            || !self
                .rosters
                .get(&post.to)
                .is_some_and(|r| r.kind == Kind::Person)
        {
            return deny_tagged(remote_id, &post.to, "unknown person", tag);
        }
        // 🔒/open-door layer 0: a person may take notes only from one
        // roster's members. The keeper resolves the sender's person from
        // the device and never reads the post.
        // r[impl door.notes.policy]
        if let Some(why) = self.note_refusal(&post.to, remote_id) {
            return deny_tagged(remote_id, &post.to, &why, tag);
        }
        // A report to the host's own person also goes to the durable
        // queue the operator reads (`keeper admin reports`).
        // r[impl keeper.reports]
        let report = if post.to == self.person {
            self.open_report(&post.body)
        } else {
            None
        };
        if let Some(r) = &report {
            if let Err(why) = self.file_report(remote_id, r, tag.as_deref()) {
                return deny_tagged(remote_id, &post.to, why, tag);
            }
        }
        if let Some((kind, what)) = self.posts.refuse(&post.to, &sender, &src, post.body.len()) {
            // The report is kept; the inbox copy is only a convenience.
            if report.is_some() {
                return tag
                    .map(|tag| {
                        to_peer(
                            remote_id,
                            Frame::PostOk {
                                to: post.to.clone(),
                                at: now_ms(),
                                tag,
                            },
                        )
                    })
                    .into_iter()
                    .collect();
            }
            return deny_tagged(remote_id, &post.to, &self.full_hint(kind, &what, &post.to, &sender), tag);
        }
        let at = now_ms();
        if let Err(e) = self.db.execute(
            "INSERT INTO posts (to_person, from_dev, body, at, tag, sender, src) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                post.to,
                remote_id,
                post.body,
                at,
                tag.as_deref().unwrap_or(""),
                sender,
                src
            ],
        ) {
            eprintln!("keeper: post to {}: {e}", post.to);
            return deny_tagged(remote_id, &post.to, "full", tag);
        }
        let id = self.db.last_insert_rowid();
        self.posts.line(&post.to, &sender, &src, post.body.len(), true);
        let note = Post {
            to: post.to.clone(),
            body: post.body,
            from: Some(remote_id.to_string()),
            at: Some(at),
            person: self.devices.get(remote_id).cloned(),
            id: Some(id),
        };
        let mut out: Vec<Out> = self
            .peers
            .iter()
            .filter(|(id, p)| {
                p.inbox && p.person.as_deref() == Some(post.to.as_str()) && id.as_str() != remote_id
            })
            .map(|(id, _)| {
                to_peer(
                    id,
                    Frame::Post {
                        post: note.clone(),
                        tag: None,
                    },
                )
            })
            .collect();
        if let Some(tag) = tag {
            out.push(to_peer(
                remote_id,
                Frame::PostOk {
                    to: post.to,
                    at,
                    tag,
                },
            ));
        }
        out
    }

    /// The link's person's notes after `since`, then live ones.
    fn on_inbox(&mut self, remote_id: &str, since: i64) -> Vec<Out> {
        let Some(person) = self.peers.get(remote_id).and_then(|p| p.person.clone()) else {
            return deny(remote_id, "", "no person");
        };
        if let Some(p) = self.peers.get_mut(remote_id) {
            p.inbox = true;
        }
        let rows: Vec<Post> = (|| -> rusqlite::Result<Vec<Post>> {
            let mut st = self.db.prepare_cached(
                "SELECT from_dev, body, at, rowid FROM posts WHERE to_person = ?1 AND at > ?2 ORDER BY at",
            )?;
            let rows = st.query_map(rusqlite::params![person, since], |r| {
                Ok(Post {
                    to: person.clone(),
                    from: Some(r.get(0)?),
                    body: r.get(1)?,
                    at: Some(r.get(2)?),
                    person: None,
                    id: Some(r.get(3)?),
                })
            })?;
            rows.collect()
        })()
        .unwrap_or_default();
        let rows: Vec<Post> = rows
            .into_iter()
            .map(|mut p| {
                p.person = p.from.as_ref().and_then(|d| self.devices.get(d).cloned());
                p
            })
            .collect();
        // Whole notes per frame, under the budget.
        let mut out = Vec::new();
        let mut batch = Vec::new();
        let mut size = 0usize;
        for p in rows {
            let n = p.body.len() + 256;
            if size + n > FRAME_BUDGET && !batch.is_empty() {
                out.push(to_peer(
                    remote_id,
                    Frame::Posts {
                        posts: std::mem::take(&mut batch),
                    },
                ));
                size = 0;
            }
            size += n;
            batch.push(p);
        }
        out.push(to_peer(remote_id, Frame::Posts { posts: batch }));
        out
    }

    /// The link's person handled these notes: delete them now and free
    /// their room in the caps. Only rows addressed to that person go;
    /// an id that is someone else's, or already gone, is skipped.
    fn on_ack(&mut self, remote_id: &str, ids: &[i64], tag: Option<String>) -> Vec<Out> {
        let Some(person) = self.peers.get(remote_id).and_then(|p| p.person.clone()) else {
            return deny(remote_id, "", "no person");
        };
        let mut removed = Vec::new();
        for &id in ids.iter().take(MAX_POSTS_PER_PERSON) {
            let row: Option<(String, i64, String)> = self
                .db
                .query_row(
                    "SELECT COALESCE(NULLIF(sender, ''), from_dev), length(CAST(body AS BLOB)), src FROM posts WHERE rowid = ?1 AND to_person = ?2",
                    rusqlite::params![id, person],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .ok();
            let Some((from, n, src)) = row else { continue };
            if self.db.execute("DELETE FROM posts WHERE rowid = ?1", [id]).is_ok() {
                self.posts.line(&person, &from, &src, n.max(0) as usize, false);
                removed.push(id);
            }
        }
        vec![to_peer(remote_id, Frame::AckOk { ids: removed, tag })]
    }

    /// Drop notes past the TTL, hourly from `tick`.
    fn sweep_posts(&mut self, now: i64) {
        let gone: Vec<(String, String, i64, String)> = (|| -> rusqlite::Result<Vec<(String, String, i64, String)>> {
            let mut st = self
                .db
                .prepare("SELECT to_person, COALESCE(NULLIF(sender, ''), from_dev), length(CAST(body AS BLOB)), src FROM posts WHERE at + ?1 <= ?2")?;
            let rows = st.query_map(rusqlite::params![POST_TTL_MS, now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            rows.collect()
        })()
        .unwrap_or_default();
        if gone.is_empty() {
            return;
        }
        if let Err(e) = self.db.execute(
            "DELETE FROM posts WHERE at + ?1 <= ?2",
            rusqlite::params![POST_TTL_MS, now],
        ) {
            eprintln!("keeper: sweep posts: {e}");
            return;
        }
        for (to, from, n, src) in gone {
            self.posts.line(&to, &from, &src, n.max(0) as usize, false);
        }
    }

    // ── blobs ──────────────────────────────────────────────────────

    /// A stored blob's bytes, unless an operator withholds it.
    fn vfs_blob(&self, hash: &str) -> Option<Vec<u8>> {
        let (bytes, putter): (Vec<u8>, String) = self
            .db
            .query_row(
                "SELECT bytes, putter FROM vfs_blobs WHERE hash = ?1",
                rusqlite::params![hash],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok()?;
        (!self.blob_withheld(hash, &putter)).then_some(bytes)
    }

    fn vfs_unbank(&mut self, putter: &str, n: u64) {
        self.vfs_total = self.vfs_total.saturating_sub(n);
        if let Some(b) = self.vfs_bytes.get_mut(putter) {
            *b = b.saturating_sub(n);
            if *b == 0 {
                self.vfs_bytes.remove(putter);
            }
        }
        self.recheck_over(putter);
    }

    /// The bytes that count toward the unpaid pool: the running total
    /// less the (few) paid accounts' shares, and less what each unpaid
    /// account holds past its own cap. So a lapsed paid account counts
    /// only its free share, and one former paid person can't fill the
    /// pool for every free person. That account puts nothing new until
    /// it is under its own cap (`blob_full`'s `quota`). Never a scan.
    /// r[impl blob.pool.lapsed]
    fn vfs_free_bytes(&self) -> u64 {
        let paid: u64 = self
            .paid
            .iter()
            .map(String::as_str)
            .chain((!self.paid.contains(self.ident.id())).then_some(self.ident.id()))
            .filter_map(|p| self.vfs_bytes.get(p))
            .sum();
        let past_cap: u64 = self
            .vfs_over
            .iter()
            .map(|a| {
                self.vfs_bytes
                    .get(a)
                    .copied()
                    .unwrap_or(0)
                    .saturating_sub(self.blob_cap_of(a))
            })
            .sum();
        self.vfs_total.saturating_sub(paid).saturating_sub(past_cap)
    }

    /// A `blob` frame, whole, or one `part`/`parts` slice of a put too
    /// big for the wire ceiling (proto.rs `Blob`). Parts join in order
    /// per (link, hash); the completed string takes the usual put path.
    fn on_blob(
        &mut self,
        remote_id: &str,
        hash: &str,
        bytes: &str,
        part: Option<u32>,
        parts: Option<u32>,
        tag: Option<String>,
        capability: Option<&str>,
        push: bool,
    ) -> Vec<Out> {
        let capability = match Self::push_frame_capability(capability, push) {
            Ok(c) => c,
            Err(why) => return deny(remote_id, &format!("blob:{hash}"), &why),
        };
        // A blob account is a person. A bare device key costs nothing,
        // so 25 of them filled the unpaid pool for good, blobs never
        // expiring (audit 2026-12-04 H1). A remote-push courier carries
        // a member's capability instead, checked below.
        if capability.is_none() && !self.devices.contains_key(remote_id) {
            self.hit(remote_id, "blob-no-person");
            return deny(remote_id, &format!("blob:{hash}"), "no person");
        }
        if let Some(capability) = capability {
            let held = self
                .db
                .query_row(
                    "SELECT 1 FROM vfs_blobs WHERE hash = ?1",
                    rusqlite::params![hash],
                    |_| Ok(()),
                )
                .is_ok();
            // A completed blob replays free; fresh wire frames each spend
            // one use, including parts, because v1 has no batch act id.
            if !held {
                if let Err(why) = self.check_blob_push_cap(capability, now_ms(), remote_id) {
                    return deny(remote_id, &format!("blob:{hash}"), &why);
                }
            }
        }
        match (part, parts) {
            (None, None) => self.on_blob_put(remote_id, hash, bytes, tag),
            (Some(part), Some(parts)) => {
                self.on_blob_part(remote_id, hash, bytes, part, parts, tag)
            }
            // Exactly one of the pair set is malformed, not a part.
            _ => vec![],
        }
    }

    /// One `part` of a parted `blob` put. An assembly opens at part 0
    /// and must arrive in order; a stale, out-of-order, or over-budget
    /// one drops (the sender's `INSERT OR IGNORE` semantics make a retry
    /// idempotent, first whole write wins). r[impl blob.parts]
    fn on_blob_part(
        &mut self,
        remote_id: &str,
        hash: &str,
        bytes: &str,
        part: u32,
        parts: u32,
        tag: Option<String>,
    ) -> Vec<Out> {
        if !is_blob_id(hash) || parts < 2 || parts > MAX_BLOB_PARTS || part >= parts {
            return vec![];
        }
        let now = Instant::now();
        // Stale assemblies are dead, everyone's, drop them before counting.
        for p in self.peers.values_mut() {
            p.blob_parts
                .retain(|_, a| now.duration_since(a.at) < BLOB_ASM_STALE);
        }
        // Every link's buffered parts together (audit 2026-12-04 C1:
        // the per-link bound alone let one link hold 2 GiB of base64).
        let total: usize = self
            .peers
            .values()
            .flat_map(|p| p.blob_parts.values())
            .map(|a| a.size)
            .sum();
        let Some(peer) = self.peers.get(remote_id) else { return vec![] };
        let existing = peer.blob_parts.get(hash).map(|a| a.size);
        if part == 0 || existing.is_none() {
            if part != 0 {
                return vec![]; // a tail whose head we never saw
            }
            if peer.blob_parts.len() >= MAX_BLOB_ASMS && existing.is_none() {
                return vec![];
            }
        }
        // A part 0 restarts the assembly: what it held stops counting.
        let held_before = if part == 0 { 0 } else { existing.unwrap_or(0) };
        let size = held_before + bytes.len();
        let others = total - existing.unwrap_or(0);
        if size > MAX_BLOB_ASM_BYTES || others + size > MAX_BLOB_ASM_TOTAL {
            if let Some(p) = self.peers.get_mut(remote_id) {
                p.blob_parts.remove(hash);
            }
            return vec![];
        }
        // An account with no room for what has arrived so far is refused
        // now, not after the whole blob crossed the wire into RAM (C1).
        let held = self
            .db
            .query_row(
                "SELECT 1 FROM vfs_blobs WHERE hash = ?1",
                rusqlite::params![hash],
                |_| Ok(()),
            )
            .is_ok();
        if !held {
            let acct = self.account_of(remote_id);
            let decoded = (size / 4 * 3) as u64;
            if let Some(out) = self.blob_full(remote_id, &acct, hash, decoded, now_ms()) {
                if let Some(p) = self.peers.get_mut(remote_id) {
                    p.blob_parts.remove(hash);
                }
                self.hit_key(&acct, "blob-full");
                return out;
            }
        }
        let Some(peer) = self.peers.get_mut(remote_id) else { return vec![] };
        if part == 0 || existing.is_none() {
            peer.blob_parts.insert(
                hash.to_string(),
                BlobAsm {
                    parts,
                    next: 0,
                    size: 0,
                    pieces: Vec::with_capacity(parts as usize),
                    at: now,
                },
            );
        }
        let Some(asm) = peer.blob_parts.get_mut(hash) else {
            return vec![];
        };
        if part != asm.next || parts != asm.parts {
            peer.blob_parts.remove(hash);
            return vec![];
        }
        asm.size += bytes.len();
        asm.pieces.push(bytes.to_string());
        asm.next += 1;
        asm.at = now;
        if asm.next < asm.parts {
            return vec![];
        }
        let joined = asm.pieces.concat();
        peer.blob_parts.remove(hash);
        self.on_blob_put(remote_id, hash, &joined, tag)
    }

    /// A `blob` put. The bytes must hash to the name. A put that would
    /// take the account past its cap, the unpaid accounts past the pool,
    /// or the disk under its floor is refused with a `deny` naming the
    /// limit, what is used and the cap; nothing is evicted to make room.
    /// Billing on, a put-rate-abusing account past grace is refused too.
    /// A tagged put gets `blobok` once the bytes are held, a put of a
    /// blob already held answers the same, so a replay is a no-op that
    /// still confirms.
    fn on_blob_put(
        &mut self,
        remote_id: &str,
        hash: &str,
        bytes_b64: &str,
        tag: Option<String>,
    ) -> Vec<Out> {
        let now = now_ms();
        let acct = self.account_of(remote_id);
        let acct = acct.as_str();
        // A plaintext blob must hash to its name. A sealed one (`s` + 64
        // hex, docs/warc.md D9) can't be checked here: its id derives
        // from the plaintext's hash, which this host never sees, and the
        // reader authenticates on open. The first put is kept, and
        // clients send blobs before the page write that names them, so
        // honest bytes land first.
        let Some(bytes) = unb64(bytes_b64).ok().filter(|b| {
            !b.is_empty()
                && b.len() <= MAX_BLOB_BYTES
                && (is_sealed_id(hash) || blake3::hash(b).to_hex().as_str() == hash)
        }) else {
            return vec![];
        };
        // A taken-down blob stays down: its put is refused until an
        // operator restores it. r[impl keeper.takedown.blob]
        if self.taken_down(TdKind::Blob, hash) {
            return deny(remote_id, &format!("blob:{hash}"), "removed");
        }
        let held = self
            .db
            .query_row(
                "SELECT 1 FROM vfs_blobs WHERE hash = ?1",
                rusqlite::params![hash],
                |_| Ok(()),
            )
            .is_ok();
        if !held {
            if let Some(out) = self.blob_full(remote_id, acct, hash, bytes.len() as u64, now) {
                let acct = acct.to_string();
                self.hit_key(&acct, "blob-full");
                return out;
            }
            let stamp = self.stamp();
            let n = self
                .db
                .execute(
                    "INSERT OR IGNORE INTO vfs_blobs (hash, bytes, putter, touched) VALUES (?1, ?2, ?3, ?4)",
                    rusqlite::params![hash, bytes, acct, stamp],
                )
                .unwrap_or(0);
            if n == 1 {
                *self.vfs_bytes.entry(acct.to_string()).or_default() += bytes.len() as u64;
                self.vfs_total += bytes.len() as u64;
                self.recheck_over(acct);
                if self.billing {
                    self.charge_blob(acct, bytes.len() as u64, now);
                }
            }
        }
        // Whether this put stored it or found it already held, the blob
        // is durable, the tagged asker gets its ack.
        tag.map(|_| {
            to_peer(
                remote_id,
                Frame::BlobOk {
                    hash: hash.to_string(),
                },
            )
        })
        .into_iter()
        .collect()
    }

    /// The `deny` for a new blob of `len` bytes that does not fit, or
    /// None when it fits: the put rate (billing on), the account's cap,
    /// the unpaid pool, then the disk floor. r[impl blob.full]
    fn blob_full(&self, remote_id: &str, acct: &str, hash: &str, len: u64, now: i64) -> Option<Vec<Out>> {
        if self.billing && !self.blob_quota_ok(acct, now) {
            let (puts, cap) = self.puts_of(acct, now);
            return Some(deny_full(remote_id, hash, "puts", puts, cap));
        }
        let used = self.vfs_bytes.get(acct).copied().unwrap_or(0);
        let cap = self.blob_cap_of(acct);
        if used + len > cap {
            return Some(deny_full(remote_id, hash, "quota", used, cap));
        }
        if !self.is_paid(acct) {
            let pool = self.vfs_free_bytes();
            if pool + len > self.blob_pool {
                return Some(deny_full(remote_id, hash, "pool", pool, self.blob_pool));
            }
            // One source's unpaid persons together hold at most a share
            // of the pool: persons are cheap to mint from one address
            // (audit 2026-12-04 H1). `used`/`cap` are the source's.
            if let Some(src) = self.arrivals.get(acct).map(|a| a.1.as_str()).filter(|s| !s.is_empty()) {
                let used: u64 = self
                    .vfs_bytes
                    .iter()
                    .filter(|(a, _)| !self.is_paid(a))
                    .filter(|(a, _)| self.arrivals.get(*a).is_some_and(|x| x.1 == src))
                    .map(|(_, b)| *b)
                    .sum();
                let cap = self.blob_pool / SOURCE_POOL_SHARES;
                if used + len > cap {
                    return Some(deny_full(remote_id, hash, "pool", used, cap));
                }
            }
        }
        // r[impl blob.disk-floor]
        if let Some((size, free)) = self.disk.as_ref().and_then(|f| f()) {
            if free < self.disk_floor.saturating_add(len) {
                let cap = size.saturating_sub(self.disk_floor);
                return Some(deny_full(remote_id, hash, "disk", size.saturating_sub(free), cap));
            }
        }
        None
    }

    /// An account's puts this calendar month and its monthly put cap.
    /// A count stored under an earlier month is zero now.
    fn puts_of(&self, acct: &str, now: i64) -> (u64, u64) {
        let cap = if self.is_paid(acct) {
            billing::PAID_PUTS_PER_MONTH
        } else {
            billing::FREE_PUTS_PER_MONTH
        };
        let month = month_of(now);
        let puts = self
            .usage
            .get(acct)
            .filter(|u| u.month == month)
            .map_or(0, |u| u.puts);
        (puts, cap)
    }

    /// A `touch`: stamp each held blob named, in the order named, each
    /// stamp later than the one before. The sender's pages still name
    /// them; the stamp is last-access stats, nothing is evicted by it. A
    /// tagged one answers `touchok`, the refresh is idempotent, so a
    /// replay confirms the same thing. r[impl blob.touch]
    /// r[impl blob.touch.order]
    fn on_touch(&mut self, remote_id: &str, hashes: &[String], tag: Option<String>) -> Vec<Out> {
        for h in hashes.iter().take(MAX_TOUCH).filter(|h| is_blob_id(h)) {
            let stamp = self.stamp();
            let _ = self.db.execute(
                "UPDATE vfs_blobs SET touched = ?2 WHERE hash = ?1",
                rusqlite::params![h, stamp],
            );
        }
        tag.map(|tag| to_peer(remote_id, Frame::TouchOk { tag }))
            .into_iter()
            .collect()
    }

    /// A `listblobs`: the asking account's blobs, biggest first, with
    /// what it uses and its cap. r[impl blob.list]
    fn on_listblobs(&mut self, remote_id: &str, tag: String) -> Vec<Out> {
        let acct = self.account_of(remote_id);
        let mut rows: Vec<(String, u64, i64)> = self
            .db
            .prepare_cached(
                "SELECT hash, LENGTH(bytes), touched FROM vfs_blobs WHERE putter = ?1 \
                 ORDER BY LENGTH(bytes) DESC LIMIT ?2",
            )
            .and_then(|mut s| {
                s.query_map(rusqlite::params![acct, MAX_BLOB_LIST as i64 + 1], |r| {
                    Ok((r.get(0)?, r.get::<_, i64>(1)?.max(0) as u64, r.get(2)?))
                })?
                .collect()
            })
            .unwrap_or_default();
        let more = rows.len() > MAX_BLOB_LIST;
        rows.truncate(MAX_BLOB_LIST);
        vec![to_peer(
            remote_id,
            Frame::BlobsOf {
                tag,
                used: self.vfs_bytes.get(&acct).copied().unwrap_or(0),
                cap: self.blob_cap_of(&acct),
                rows,
                more,
            },
        )]
    }

    /// A `delblobs`: delete the named blobs this account put. Another
    /// account's blob, or one not held, is left alone. r[impl blob.delete]
    fn on_delblobs(&mut self, remote_id: &str, hashes: &[String], tag: String) -> Vec<Out> {
        let acct = self.account_of(remote_id);
        let mut n = 0;
        for h in hashes.iter().take(MAX_TOUCH).filter(|h| is_blob_id(h)) {
            let len: Option<i64> = self
                .db
                .query_row(
                    "SELECT LENGTH(bytes) FROM vfs_blobs WHERE hash = ?1 AND putter = ?2",
                    rusqlite::params![h, acct],
                    |r| r.get(0),
                )
                .ok();
            let Some(len) = len else { continue };
            if self
                .db
                .execute(
                    "DELETE FROM vfs_blobs WHERE hash = ?1 AND putter = ?2",
                    rusqlite::params![h, acct],
                )
                .unwrap_or(0)
                == 1
            {
                let len = len.max(0) as u64;
                self.vfs_unbank(&acct, len);
                self.release_blob(&acct, len);
                n += 1;
            }
        }
        vec![to_peer(
            remote_id,
            Frame::DelBlobsOk {
                tag,
                n,
                used: self.vfs_bytes.get(&acct).copied().unwrap_or(0),
            },
        )]
    }

    /// Credit a deleted blob's bytes back to the account that put it.
    fn release_blob(&mut self, putter: &str, bytes: u64) {
        if putter.is_empty() {
            return;
        }
        // The put count stays: a delete does not undo a put. Only the
        // byte figure moves.
        let Some(u) = self.usage.get_mut(putter) else {
            return;
        };
        u.bytes = u.bytes.saturating_sub(bytes);
        let _ = self.db.execute(
            "INSERT OR REPLACE INTO account_use (pk, bytes, puts, month, over_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![putter, u.bytes as i64, u.puts as i64, u.month.clone(), u.over_at],
        );
    }

    /// A `getblob` asks for the blob named `hash`. The 256-bit hash is
    /// the capability, the host can't read which pages name it. A serve
    /// refreshes `touched` (last-access stats). r[impl blob.touch]
    fn on_getblob(&mut self, remote_id: &str, hash: &str) -> Vec<Out> {
        if !is_blob_id(hash) {
            return vec![];
        }
        {
            let Some(peer) = self.peers.get_mut(remote_id) else {
                return vec![];
            };
            let now = Instant::now();
            if peer
                .getblob_at
                .get(hash)
                .is_some_and(|t| now.duration_since(*t) < BWANT_COOLDOWN)
            {
                return vec![];
            }
            if peer.getblob_at.len() >= MAX_BLOB_WANTS && !peer.getblob_at.contains_key(hash) {
                if let Some(oldest) = peer.getblob_at.keys().next().cloned() {
                    peer.getblob_at.remove(&oldest);
                }
            }
            peer.getblob_at.insert(hash.to_string(), now);
        }
        if let Some(bytes) = self
            .vfs_blob(hash)
            .filter(|b| !b.is_empty() && b.len() <= MAX_BLOB_BYTES)
        {
            let stamp = self.stamp();
            let _ = self.db.execute(
                "UPDATE vfs_blobs SET touched = ?2 WHERE hash = ?1",
                rusqlite::params![hash, stamp],
            );
            return blob_frames(remote_id, hash, &bytes);
        }
        vec![to_peer(
            remote_id,
            Frame::Noblob {
                hash: hash.to_string(),
            },
        )]
    }

    // ── persistence ────────────────────────────────────────────────

    /// Rosters, logs, handles, names and posts write through as they
    /// change; this flushes the rest (the display name).
    pub fn flush(&mut self) {
        if !self.meta_dirty {
            return;
        }
        match self.db.execute(
            "INSERT OR REPLACE INTO meta (k, v) VALUES ('who', ?1)",
            rusqlite::params![self.who],
        ) {
            Ok(_) => self.meta_dirty = false,
            Err(e) => eprintln!("keeper: flush meta: {e}"),
        }
    }
    // ── the ledger ─────────────────────────────────────────────────

    /// A signed transaction off the wire. The link must belong to the
    /// signer's person; the record is checked against that person's
    /// roster, both parties must be persons this host knows, and the
    /// book's rules decide the rest. Admitted, it is stored, applied,
    /// stamped back to the sender, and pushed to every listening device
    /// of both persons. A repeat of an admitted record answers with
    /// its first stamp and moves nothing.
    // r[impl ledger.scope]
    fn on_tx(&mut self, remote_id: &str, rec: Tx) -> Vec<Out> {
        let answer = |ok: bool, why: Option<&str>, seq: Option<u64>, at: Option<i64>| {
            vec![to_peer(
                remote_id,
                Frame::TxOk {
                    id: rec.id.clone(),
                    ok,
                    why: why.map(str::to_string),
                    seq,
                    at,
                },
            )]
        };
        // Idempotency before policy: a record already in the ledger
        // re-answers its first stamp, before the rate window, before
        // re-checking, so a replay is a no-op that still confirms.
        // r[impl wire.replay-safe]
        if let Some((seq, at)) = self.seen_tx(&rec.id) {
            return answer(true, None, Some(seq), Some(at));
        }
        let now = now_ms();
        if !self.tx_cooled(remote_id, now) {
            return answer(false, Some("rate"), None, None);
        }
        if self.ledger_frozen.is_some() {
            return answer(false, Some("frozen"), None, None);
        }
        if let Err(why) = ledger::check_tx(
            &rec,
            &self.rosters,
            Mode::Host {
                now: now.max(0) as u64,
            },
        ) {
            return answer(false, Some(why), None, None);
        }
        if self.peers.get(remote_id).and_then(|p| p.person.as_deref()) != Some(rec.person.as_str())
        {
            return answer(false, Some("not your record"), None, None);
        }
        if [&rec.from, &rec.to]
            .iter()
            .any(|p| !self.rosters.get(*p).is_some_and(|r| r.kind == Kind::Person))
        {
            return answer(false, Some("unknown person"), None, None);
        }
        match self.book.admit(&rec, now) {
            Err(why) => answer(false, Some(why), None, None),
            Ok(ledger::Admit::Same { seq, at }) => answer(true, None, Some(seq), Some(at)),
            Ok(ledger::Admit::New) => {
                let e = TxEntry {
                    tx: rec.clone(),
                    seq: self.book.seq() + 1,
                    at: now,
                };
                if !self.store_entry(&e) {
                    return answer(false, Some("full"), None, None);
                }
                let mut out = answer(true, None, Some(e.seq), Some(e.at));
                out.extend(self.tell_parties(&e, Some(remote_id)));
                out
            }
        }
    }

    /// The stamp a record already in the ledger carries, if it's there.
    fn seen_tx(&self, id: &str) -> Option<(u64, i64)> {
        self.db
            .query_row(
                "SELECT seq, at FROM ledger WHERE id = ?1",
                rusqlite::params![id],
                |r| {
                    Ok((
                        r.get::<_, i64>(0).map(|s| s.max(0) as u64)?,
                        r.get::<_, i64>(1)?,
                    ))
                },
            )
            .ok()
    }

    /// `MAX_TX_PER_MIN` per link, in one-minute windows.
    fn tx_cooled(&mut self, remote_id: &str, now: i64) -> bool {
        let (start, n) = self
            .tx_rate
            .entry(remote_id.to_string())
            .or_insert((now, 0));
        if now - *start >= 60_000 {
            *start = now;
            *n = 0;
        }
        if *n >= MAX_TX_PER_MIN {
            return false;
        }
        *n += 1;
        true
    }

    /// The row first, then the book, the table is the ledger of record.
    fn store_entry(&mut self, e: &TxEntry) -> bool {
        let Ok(tx) = serde_json::to_string(&e.tx) else {
            return false;
        };
        if let Err(err) = self.db.execute(
            "INSERT INTO ledger (seq, id, at, pfrom, pto, tx) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![e.seq as i64, e.tx.id, e.at, e.tx.from, e.tx.to, tx],
        ) {
            eprintln!("keeper: ledger {}: {err}", e.tx.id);
            return false;
        }
        if let Err(why) = self.book.apply(e) {
            eprintln!(
                "keeper: ledger {} stored but not applied ({why}) — frozen",
                e.tx.id
            );
            self.ledger_frozen = Some(format!("row {}: {why}", e.seq));
            return false;
        }
        self.ledger_due = self.book.next_expiry().unwrap_or(i64::MAX);
        true
    }

    /// An entry, to every listening device of the two persons it names
    /// (less `skip`, the sender's own link, which has its `txok`).
    fn tell_parties(&self, e: &TxEntry, skip: Option<&str>) -> Vec<Out> {
        self.peers
            .iter()
            .filter(|(id, p)| {
                self.ledger_peers.contains(*id)
                    && skip != Some(id.as_str())
                    && p.person
                        .as_deref()
                        .is_some_and(|me| me == e.tx.from || me == e.tx.to)
            })
            .map(|(id, _)| {
                to_peer(
                    id,
                    Frame::Txs {
                        recs: vec![e.clone()],
                        more: None,
                    },
                )
            })
            .collect()
    }

    /// The link's person's balance, their entries after `since`, and
    /// every new one while the link stays up. A device with no person
    /// has no account.
    // r[impl ledger.scope]
    fn on_account(&mut self, remote_id: &str, since: u64, tag: Option<String>) -> Vec<Out> {
        let Some(person) = self.peers.get(remote_id).and_then(|p| p.person.clone()) else {
            return deny(remote_id, "", "no person");
        };
        self.ledger_peers.insert(remote_id.to_string());
        let b = self.book.balance(&person);
        let mut out = vec![to_peer(
            remote_id,
            Frame::Balance {
                person: person.clone(),
                posted: b.posted,
                held: b.held,
                seq: self.book.seq(),
                tag,
            },
        )];
        let rows: Vec<TxEntry> = (|| -> rusqlite::Result<Vec<TxEntry>> {
            let mut st = self.db.prepare_cached(
                "SELECT seq, at, tx FROM ledger WHERE seq > ?1 AND (pfrom = ?2 OR pto = ?2) ORDER BY seq",
            )?;
            let rows = st.query_map(rusqlite::params![since as i64, person], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?))
            })?;
            Ok(rows
                .filter_map(Result::ok)
                .filter_map(|(seq, at, tx)| {
                    serde_json::from_str::<Tx>(&tx).ok().map(|tx| TxEntry { tx, seq: seq.max(0) as u64, at })
                })
                .collect())
        })()
        .unwrap_or_default();
        // Whole entries per frame, under the budget.
        let mut batch = Vec::new();
        let mut size = 0usize;
        let mut frames = Vec::new();
        for e in rows {
            let n = e.tx.memo.len() + 512;
            if size + n > FRAME_BUDGET && !batch.is_empty() {
                frames.push(std::mem::take(&mut batch));
                size = 0;
            }
            size += n;
            batch.push(e);
        }
        frames.push(batch);
        let last = frames.len() - 1;
        for (i, recs) in frames.into_iter().enumerate() {
            if recs.is_empty() {
                continue;
            }
            out.push(to_peer(
                remote_id,
                Frame::Txs {
                    recs,
                    more: (i < last).then_some(true),
                },
            ));
        }
        out
    }

    /// Void every open hold whose timeout passed by `now`, the host's
    /// own entries, pushed to both parties' listening devices. Called
    /// from `tick`; cheap until the earliest hold is due.
    // r[impl ledger.hold]
    pub fn sweep_ledger(&mut self, now: i64) -> Vec<Out> {
        if now < self.ledger_due || self.ledger_frozen.is_some() {
            return vec![];
        }
        let mut out = Vec::new();
        for id in self.book.expired(now) {
            let Some(x) = self.book.expiry(&id) else {
                continue;
            };
            let e = TxEntry {
                tx: x,
                seq: self.book.seq() + 1,
                at: now,
            };
            if !self.store_entry(&e) {
                break;
            }
            out.extend(self.tell_parties(&e, None));
        }
        self.ledger_due = self.book.next_expiry().unwrap_or(i64::MAX);
        out
    }

    /// The operator mints: a `pay` from the host's own person, signed by
    /// its device, the one balance that may run negative. The entry
    /// reaches the recipient's listening devices on the next tick.
    // r[impl ledger.jack]
    pub fn mint(&mut self, to: &str, amount: u64, memo: &str) -> Result<TxEntry, String> {
        if let Some(why) = &self.ledger_frozen {
            return Err(format!("frozen: {why}"));
        }
        if !self.rosters.get(to).is_some_and(|r| r.kind == Kind::Person) {
            return Err("unknown person".into());
        }
        let now = now_ms();
        let as_of = self.rosters.get(&self.person).map_or(0, Roster::seq);
        let id = uuid::Uuid::new_v4().simple().to_string();
        let tx = Tx::sign(
            &id,
            ledger::Kind::Pay,
            &self.person,
            to,
            amount,
            "",
            0,
            memo,
            &self.person,
            &self.device,
            as_of,
        );
        ledger::check_tx(
            &tx,
            &self.rosters,
            Mode::Host {
                now: now.max(0) as u64,
            },
        )?;
        match self.book.admit(&tx, now)? {
            ledger::Admit::Same { .. } => Err("exists".into()),
            ledger::Admit::New => {
                let e = TxEntry {
                    tx,
                    seq: self.book.seq() + 1,
                    at: now,
                };
                if !self.store_entry(&e) {
                    return Err("full".into());
                }
                let told = self.tell_parties(&e, None);
                self.queued.extend(told);
                Ok(e)
            }
        }
    }

    /// A person's standing in the book — for the operator's listener.
    pub fn balance(&self, person: &str) -> ledger::Balance {
        self.book.balance(person)
    }

    /// Jacks each new person starts with (`--welcome N`).
    pub fn set_welcome(&mut self, n: u64) {
        self.welcome = n;
    }
}

/// Does `ro` list bearer link `link` as a member that still grants:
/// live, not expired, not used up (privacy G5, `Roster::link_grants`).
// r[impl privacy.link.bounds]
fn link_reads(ro: &Roster, link: &str) -> bool {
    ro.link_grants(link, now_ms().max(0) as u64)
}

/// `#t=<kind>.<payload>`, a ticket in the app's fragment format
/// (`web/src/session.ts` `ticketString`): base64url JSON.
fn ticket_fragment(t: &serde_json::Value) -> String {
    let kind = t["k"].as_str().unwrap_or_default();
    format!(
        "#t={kind}.{}",
        data_encoding::BASE64URL_NOPAD.encode(t.to_string().as_bytes())
    )
}

/// A host ticket: opening it visits this keeper, its person's published
/// pages. `addr` is the endpoint-addr ticket when the keeper knows its
/// own (it always does, printed as `keeper: ticket`): visitors dial it
/// and skip the pkarr lookup a bare `h` costs on every cold connect.
pub fn host_ticket(endpoint: &str, addr: &str) -> String {
    ticket_fragment(&serde_json::json!({ "k": "host", "h": endpoint, "a": addr }))
}

/// The keeper's keycard as a ticket, from its state dir alone. Opening it in
/// a browser makes that browser a device of the keeper's person — how an
/// operator writes the front door: the pages that person publishes are
/// what a visit lists. It is the person's root key: print it on the box,
/// never into a log.
pub fn keycard_ticket(dir: &Path) -> std::io::Result<String> {
    let ident = Identity::load_or_create(dir)?;
    let keycard = keeper_keycard(&ident.seed());
    Ok(ticket_fragment(&serde_json::json!({
        "k": "keycard",
        "h": ident.id(),
        "r": keycard.device_id(),
        "s": literate_seal::hex_lower(&keycard.seed_bytes()),
    })))
}

/// The keeper's keycard: derived from the device seed, so the host is a
/// person without holding a second secret.
fn keeper_keycard(seed: &[u8; 32]) -> IdentityKey {
    IdentityKey::from_seed(&hmac_sha256::HMAC::mac(b"lit/keeper-keycard/1", seed))
}

/// The person a group or page roster charges: its genesis admin.
/// Who a roster's bytes are charged to: the person for their own
/// roster, the creator for a group or page.
fn roster_owner(ro: &Roster) -> String {
    match ro.kind {
        Kind::Person => ro.id.clone(),
        _ => creator(ro),
    }
}

fn creator(ro: &Roster) -> String {
    match ro.ops().first().map(|o| &o.body) {
        Some(Body::Group { admin, .. } | Body::Page { admin, .. }) => admin.clone(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests;
