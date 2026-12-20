//! The host wire (`docs/network.md`): one bidirectional stream per
//! connection, each frame a `u32`-big-endian length prefix followed by a
//! JSON object tagged `t`. Field names and value shapes must match the
//! browser side byte-for-byte.

use crate::keytrans::{KeyEntry, KeyHead, KeyInclusion};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const ALPN: &[u8] = b"lit/page-sync/1";
/// The stream frame ceiling, both directions. MUST equal the browser
/// transport's `MAX_FRAME` (`host/net/src/lib.rs`), which refuses any
/// longer frame on `recv` and fails the link. Inbound, nothing a
/// client sends can exceed it (net's `send` checks the same bound);
/// outbound, `write_frame` refuses to send past it rather than kill
/// the client's link (it would just reconnect and re-ask). The
/// `max_frame_matches_net` test pins the two together. (The web
/// host's JS-level `maxInboundBytes` is a separate, per-role filter
/// on top of this.)
pub const MAX_FRAME: u32 = 16 * 1024 * 1024;
/// What the keeper packs into one outbound frame. The encoded JSON,
/// not the raw payload. `MAX_FRAME` less 1 MiB of headroom: splitting
/// measures each element's own encoding, and the margin absorbs the
/// envelope fields (`t`, `key`, `tip`, `part`/`parts`) so a packed
/// frame can never cross the transport ceiling.
pub const FRAME_BUDGET: usize = MAX_FRAME as usize - (1 << 20);

pub fn b64(bytes: &[u8]) -> String {
    data_encoding::BASE64.encode(bytes)
}

pub fn unb64(s: &str) -> Result<Vec<u8>, data_encoding::DecodeError> {
    data_encoding::BASE64.decode(s.trim().as_bytes())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Who {
    /// Per-tab presence label, a session id, not an identity (the
    /// transport's remote_id is the verified endpoint).
    #[serde(default)]
    pub tab: String,
    pub name: String,
    #[serde(default)]
    pub hue: f64,
}

pub use literate_names::{Handle, Name, Obj};
pub use literate_seal::roster::Op;

/// A note in a person's inbox — `body` is sealed to the person's box
/// key by the sender; the host stamps who sent it and when. `from` is
/// the sending device; `person` is the person that device belongs to
/// by the host's person-roster index (absent for a device with no
/// person), so a reader can name the sender and answer the person.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Post {
    pub to: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
    /// The host's id for this stored note: a sequence number only the
    /// host assigns. The recipient frees a handled note by sending it
    /// back in an `ack`. Absent on a client's outgoing post.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
}

/// A link's proof that it reads `page` for one device.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LinkProof {
    pub link: String,
    pub sig: String,
}

/// What a link signs to read a page for a device.
pub fn link_sub_bytes(page: &str, device: &str) -> Vec<u8> {
    format!("lit/sub/2\0{page}\0{device}").into_bytes()
}

/// What a compaction's `wipe{before}` was counted against (v7). The
/// keeper cuts only under the generation `gen` names, and never past
/// the frame whose head id is `keep` (the compaction's first part), so
/// a ban purge between the parts and the wipe cannot make it cut the
/// snapshot (audit finding 7).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WipeHint {
    pub gen: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Frame {
    /// Both ends open the stream with `hi`. The host's names the person
    /// that runs it.
    #[serde(rename = "hi")]
    Hi {
        v: u32,
        who: Who,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host: Option<String>,
        /// The host's own hi only: a devnet, where publishing a page
        /// makes it public-read by default. Absent on a public host,
        /// where a published page stays members-only until someone
        /// grants more (🔒/open-door layer 0).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        devnet: bool,
        /// crypto-agility advertisement: the suite ids this endpoint
        /// implements. Absent means a pre-agility endpoint, not no crypto.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        crypto: Option<literate_seal::suite::CryptoHello>,
        /// The host's own hi only: its VAPID public key (base64url), the
        /// application server key a browser subscribes to Web Push with.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        push: Option<String>,
    },
    /// Roster ops. Client → host: ops to append, in order, to roster
    /// `id` (the first may be its genesis). Host → client: ops of a
    /// roster the link watches, consecutive from where the client
    /// stood; `more` marks all but the last frame of a long catch-up,
    /// `missing` says the host holds no such roster.
    #[serde(rename = "roster")]
    Roster {
        id: String,
        ops: Vec<Op>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        more: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        missing: Option<bool>,
        /// Client → host, beside a `wipe` op: what its `before` was
        /// counted against. The hint can only make the keeper cut less,
        /// so it rides unsigned. Absent on older clients.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wipe: Option<WipeHint>,
        /// Client → host, on a remote push: the act's narrowed bearer
        /// capability. It rides every mutable frame rather than ambient
        /// link state; the destination verifies it locally.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        capability: Option<String>,
        /// Client → host: this frame is part of an explicit remote-push
        /// act. The label is not authority — the capability is — but it
        /// makes a capless push frame distinguishable from an ordinary
        /// direct write.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        push: bool,
    },
    /// Host → client: the appends landed; `seq` is the roster's head.
    #[serde(rename = "rosterok")]
    RosterOk { id: String, seq: u64 },
    /// Send me these rosters from the seq after `from[id]` (absent: from
    /// genesis), and every op appended to them while I watch.
    #[serde(rename = "watch")]
    Watch {
        ids: Vec<String>,
        #[serde(default)]
        from: BTreeMap<String, u64>,
    },
    #[serde(rename = "unwatch")]
    Unwatch { ids: Vec<String> },
    #[serde(rename = "sub")]
    Sub {
        key: String,
        /// The requester's position in the sealed log and a serve id:
        /// `u64le(position) ‖ u64le(gen) ‖ u64le(serve)`. The position
        /// (from its last chunk's tip, kept with its replica) is honored
        /// exactly within the log under the current generation;
        /// otherwise ('' included) the serve starts at the log's base.
        /// Every chunk of the serve echoes the id.
        tip: String,
        /// A bearer link reading for a device that isn't a member: the
        /// link's id and its signature over `lit/sub/2 ‖ page ‖ device`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        link: Option<LinkProof>,
    },
    /// Client → host (v11): does the sealed log's exact sequence of
    /// envelope head ids over `[from, upto)` hash to `hash`? Peer gossip
    /// uses this small authoritative check before importing ciphertext
    /// peers served. Positions are end-exclusive.
    #[serde(rename = "span")]
    Span {
        key: String,
        from: u64,
        upto: u64,
        gen: u64,
        hash: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// Host → client: the answer to `span`, with the keeper's current
    /// authoritative bounds (`base`, `end`). `ok` means the generation,
    /// bounds, row count and ordered head-id hash all matched.
    #[serde(rename = "spanok")]
    Spanok {
        key: String,
        from: u64,
        upto: u64,
        gen: u64,
        ok: bool,
        base: u64,
        end: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// A `sub`, `put`, roster append, or blob put was refused. `hint`
    /// says why when the refusal is the requester's to fix; an absent
    /// page and an unreadable one are deliberately indistinguishable.
    /// For a `roster:` refusal (v5): `seq` is the refused op's seq and
    /// `at` the roster's head seq when it was weighed — 'not the next
    /// op' with `at >= seq` means another op took the seq: catch up to
    /// `at` and rebuild; `at < seq` means the signer is ahead and the
    /// op can never land as written. `tag` echoes the refused request's
    /// (a tagged `post` refusal reaches its asker, not a timeout).
    ///
    /// For a `put` (v7), `id` echoes the envelope's head id (hex), so
    /// a writer pairs the refusal with its put, not by position. Older
    /// bodies ignore it.
    #[serde(rename = "deny")]
    Deny {
        key: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hint: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seq: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        /// A full blob put (v8): `hint` names the limit (`quota` the
        /// account's bytes, `pool` the unpaid accounts' bytes together,
        /// `disk` the free-space floor, `puts` the monthly put count),
        /// `used` what it holds now and `cap` the limit. For `disk`,
        /// `used` is the filesystem's used bytes and `cap` its size less
        /// the floor.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        used: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cap: Option<u64>,
    },
    /// Host → subscriber: a chunk of the sealed log, `bytes` is
    /// concatenated envelopes, `tip` the served position
    /// (`u64le(position) ‖ u64le(gen) ‖ u64le(serve)`; the generation
    /// moves when a ban purge renumbers the log; the serve id is the
    /// requesting `sub`'s). A log too big for one frame is served as
    /// several chunks of whole envelopes, each with its own `tip`;
    /// `more: true` marks every chunk but the last of one serve.
    #[serde(rename = "chunk")]
    Chunk {
        key: String,
        bytes: String,
        tip: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        more: Option<bool>,
    },
    /// Either direction: "serve me the content blob named `hash`". The
    /// 256-bit hash is the capability.
    #[serde(rename = "getblob")]
    Getblob { hash: String },
    /// Answers `getblob` (or puts one): the bytes, base64. `noblob`
    /// means nothing here holds `hash`.
    ///
    /// A blob too big for one frame travels as `part`/`parts` frames
    /// back to back on the link, the `bytes` strings concatenate, same
    /// as the client's `frameparts.ts` assembler. `part` is 0-based;
    /// `parts` is the count. Both are absent on a frame that fits.
    #[serde(rename = "blob")]
    Blob {
        hash: String,
        bytes: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parts: Option<u32>,
        /// A put `tag` (v5) asks for a `blobok` once the whole blob is
        /// stored, 'first put wins' makes the replay free.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
        /// Client → host, on a remote push: the act's narrowed bearer
        /// capability. The ciphertext's scope keying remains the content
        /// protection; this authorizes the storage act and makes the
        /// crossing countable.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        capability: Option<String>,
        /// Client → host: this blob put is part of an explicit push act.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        push: bool,
    },
    /// Host → client (v5): a tagged `blob` put is stored (or already
    /// was. `INSERT OR IGNORE` dedups, so a replay answers the same).
    #[serde(rename = "blobok")]
    BlobOk { hash: String },
    #[serde(rename = "noblob")]
    Noblob { hash: String },
    /// Client → host (protocol v3): these blobs are still named by pages
    /// the sender holds, refresh their `touched` stamp (last-access
    /// stats; nothing is evicted by it, docs/warc.md D9). The keeper
    /// stamps the hashes in the order sent, each later than the one
    /// before, so a client sends its least recently used first. At most
    /// `MAX_TOUCH` hashes; ones the host doesn't hold are ignored. A
    /// `tag` (v5) gets a `touchok` back, without one the put is silent
    /// (sent to a host whose `hi` says `v >= 3`; an older host drops the
    /// link on a frame it can't parse).
    #[serde(rename = "touch")]
    Touch {
        hashes: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// Host → client (v5): the `touch` carrying `tag` landed.
    #[serde(rename = "touchok")]
    TouchOk { tag: String },
    /// Client → host (v8): list the blobs this account put. Answered by
    /// `blobsof` with the same `tag`.
    #[serde(rename = "listblobs")]
    ListBlobs { tag: String },
    /// Host → client (v8): the asking account's blobs, biggest first,
    /// as `[id, bytes, touched]` rows, at most `MAX_BLOB_LIST`; `more`
    /// says rows were left out. `used` is the account's blob bytes and
    /// `cap` its limit.
    #[serde(rename = "blobsof")]
    BlobsOf {
        tag: String,
        used: u64,
        cap: u64,
        rows: Vec<(String, u64, i64)>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        more: bool,
    },
    /// Client → host (v8): delete these blobs. Only blobs the asking
    /// account put are deleted; other ids are ignored. At most
    /// `MAX_TOUCH` ids. Answered by `delblobsok`.
    #[serde(rename = "delblobs")]
    DelBlobs { hashes: Vec<String>, tag: String },
    /// Host → client (v8): `n` blobs deleted; `used` is the account's
    /// blob bytes after.
    #[serde(rename = "delblobsok")]
    DelBlobsOk { tag: String, n: u64, used: u64 },
    /// Client → host (v9): delete the asking link's person and what only
    /// they made (erase.rs). `person` must be that person's id, so a
    /// stray frame deletes nothing. Answered by `delaccountok`.
    #[serde(rename = "delaccount")]
    DelAccount { person: String, tag: String },
    /// Host → client (v9): `ok` once deleted; `why` says why not, or
    /// `linked` when the person roster stayed because other people's
    /// rosters or page logs name it. `detail` holds counts only.
    #[serde(rename = "delaccountok")]
    DelAccountOk {
        tag: String,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
        #[serde(default)]
        detail: serde_json::Value,
    },
    /// A page write, `bytes` is a b64 envelope; its signature and cited
    /// roster state are the credential, not the link.
    #[serde(rename = "put")]
    Put {
        key: String,
        bytes: String,
        /// Client → host, on a remote push: the act's narrowed bearer
        /// capability for this page write.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        capability: Option<String>,
        /// Client → host: this write is part of an explicit push act.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        push: bool,
    },
    /// Host → writer: the `put` landed; `tip` is the log's end after it.
    /// `at` is the envelope's own position, also on a retried put, so a
    /// writer can tell where its write sits when others wrote between
    /// its parts (a compaction's wipe). Absent from older keepers, and
    /// when the envelope was already wiped. `id` (v7) echoes the
    /// envelope's head id (hex): a writer pairs the answer with its put
    /// by it. Older bodies ignore it and pair by position.
    #[serde(rename = "wrote")]
    Wrote {
        key: String,
        tip: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<u64>,
        /// The log generation `at` belongs to (v11). A writer caches its
        /// own acknowledged ciphertext for gossip only under this generation.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gen: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// Claim or release a handle.
    #[serde(rename = "handle")]
    Handle { rec: Handle },
    /// `ok` admits the claim. On a refusal (v5), `person`/`seq` name the
    /// record the host stored instead, a 'stale' whose `person` is the
    /// asker's own means their claim landed already; another's means
    /// it's genuinely held.
    #[serde(rename = "handleok")]
    HandleOk {
        handle: String,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seq: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        person: Option<String>,
    },
    /// Who holds these handles, and which handles do these persons hold?
    /// `tag` (v5) is echoed in the answer so it pairs with its ask, not
    /// its position.
    #[serde(rename = "lookup")]
    Lookup {
        #[serde(default)]
        handles: Vec<String>,
        #[serde(default)]
        persons: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// Answers `lookup`: every record found (a released one still names
    /// the seq a new claim must beat), and the asked-for handles nobody
    /// ever claimed. `rseqs` (v5) is the read watermark: the roster seq
    /// each record's person stood at when this answer was made, wait
    /// until your copy reaches it before weighing a record, or a valid
    /// one reads as unverifiable.
    #[serde(rename = "handles")]
    Handles {
        recs: Vec<Handle>,
        #[serde(default)]
        free: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        rseqs: BTreeMap<String, u64>,
    },
    /// Publish (or, `page: ""`, unpublish) a page name.
    #[serde(rename = "name")]
    Name {
        rec: Name,
        /// Client → host, on a remote push: the act's narrowed bearer
        /// capability for the page this record publishes or unpublishes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        capability: Option<String>,
        /// Client → host: this name record is part of an explicit push act.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        push: bool,
    },
    #[serde(rename = "nameok")]
    NameOk {
        person: String,
        name: String,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
        /// The seq the host stores for this name (v5), a 'stale'
        /// refusal whose stored seq meets or beats the ask's is a
        /// replayed record that already landed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seq: Option<u64>,
        /// The page the stored record names (v7). On a 'stale' refusal
        /// it tells a replay of the asker's own record (same page) from
        /// another device's record of the same person (another page).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        page: Option<String>,
    },
    /// A person's names, asked for and answered, unpublished ones stay
    /// as `page: ""` tombstones (a republish must beat their seq).
    /// `rseq` (v5) is the read watermark: the person's roster seq when
    /// this list was made, records check out only once the reader's
    /// roster copy reaches it. `tag` (v5) pairs the answer to its ask.
    #[serde(rename = "getnames")]
    GetNames {
        person: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    #[serde(rename = "names")]
    Names {
        person: String,
        recs: Vec<Name>,
        #[serde(default)]
        rseq: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// A note to a person's inbox (client → host), or one delivered to
    /// a device of that person (host → client). `tag` (v5) is the put's
    /// idempotency key: the host stores it with the row and answers
    /// `postok`, a replay answers with the first stamp and adds nothing.
    #[serde(rename = "post")]
    Post {
        post: Post,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// Host → client (v5): the tagged `post` is stored; `at` is its stamp.
    #[serde(rename = "postok")]
    PostOk { to: String, at: i64, tag: String },
    /// Send me my person's posts stamped after `since` (ms), then every
    /// new one while the link stays up.
    #[serde(rename = "inbox")]
    Inbox {
        #[serde(default)]
        since: i64,
    },
    #[serde(rename = "posts")]
    Posts { posts: Vec<Post> },
    /// Client → host: these notes to my person are handled; delete them.
    /// `ids` are the host's own note ids (`Post::id`), never timestamps:
    /// a clock stamp cannot name a note that arrived late. Only notes
    /// addressed to the acking link's person are removed.
    #[serde(rename = "ack")]
    Ack {
        ids: Vec<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// Host → client: the ids that were removed (a stranger's or an
    /// already-freed id is simply absent).
    #[serde(rename = "ackok")]
    AckOk {
        ids: Vec<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// A channel object (protocol v6, `docs/channels.md`). Client →
    /// host: store `rec` (signed by a device of `rec.person`; the same
    /// (person, id) at a higher `seq` replaces, `gone` tombstones).
    /// `tag` asks for an `objok`. Host → client: a live push to a link
    /// tuning one of `rec.chans`.
    #[serde(rename = "obj")]
    Obj {
        rec: Obj,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
        /// Host → client (v10): when `rec` is a `#keys` object, the
        /// transparency entry and signed head it must check against the
        /// public chain. Never part of the author's signed record.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kt: Option<KeyInclusion>,
    },
    /// Host → client (v6): the tagged `obj` is stored (or already was,
    /// a stale re-send of the same record answers `ok` again). On a
    /// refusal `why` says why and `seq` names the stored seq, so a
    /// 'stale' sender can rebuild at `seq + 1`.
    #[serde(rename = "objok")]
    ObjOk {
        id: String,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seq: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
        /// Host → client: the stored object is a ring that no device of
        /// the owner hears live, so the keeper sent it as a ring push. The
        /// caller then waits longer for the woken device to answer.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pushed: bool,
    },
    /// Client → host (v6): subscribe this link to these channels,
    /// every object stored to one while the link is up arrives as an
    /// `obj` push, and answer each channel's backlog newer than
    /// `from[chan]` (a host `at` stamp; absent = from the start) as
    /// `objects` frames. Channels canonicalize; malformed or empty
    /// names are dropped.
    #[serde(rename = "tune")]
    Tune {
        chans: Vec<String>,
        #[serde(default)]
        from: BTreeMap<String, i64>,
    },
    /// Client → host (v6): drop these channels from the link's
    /// subscriptions; the backlog already sent stands.
    #[serde(rename = "untune")]
    Untune { chans: Vec<String> },
    /// Host → client (v6): a batch of `chan`'s stored objects, oldest
    /// first; `more` marks all but the last frame of a long answer.
    #[serde(rename = "objects")]
    Objects {
        chan: String,
        recs: Vec<Obj>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        more: Option<bool>,
        /// Host → client (v10): inclusion metadata keyed as
        /// `person/id/seq` for the `#keys` records in `recs`.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        kts: BTreeMap<String, KeyInclusion>,
    },
    /// Client → host (v10): ask for the signed key-transparency head,
    /// and optionally the entries after `since` (absent = head only).
    /// Anyone may ask: the log is public audit evidence.
    #[serde(rename = "keytransask")]
    KeyTransAsk {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        since: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// Host → client (v10): a page of the public key-transparency log.
    #[serde(rename = "keytrans")]
    KeyTrans {
        since: u64,
        entries: Vec<KeyEntry>,
        head: KeyHead,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        more: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// A chat line on a page, `body` is a b64 envelope through the same
    /// gate as a write. The sender omits `from`/`at`; the host stamps
    /// them and fans out to the page's subscribers.
    #[serde(rename = "chat")]
    Chat {
        key: String,
        body: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<i64>,
    },
    /// A signed jacks transaction (client → host): `pay`, `hold`, `post`
    /// or `void`, checked against the signer's person roster and the
    /// book (`literate-ledger`), sent by a device of the signer.
    /// Answered by `txok`.
    #[serde(rename = "tx")]
    Tx { rec: literate_ledger::Tx },
    /// The transaction's fate: admitted (`seq`/`at` are its stamp, a
    /// repeat of an admitted record gets its first stamp again and
    /// moves nothing) or refused with `why`.
    #[serde(rename = "txok")]
    TxOk {
        id: String,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seq: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<i64>,
    },
    /// Send me my person's balance and every ledger entry naming my
    /// person after `since` (a seq), then each new one live while the
    /// link stays up. `tag` (v5) is echoed in the `balance` so the
    /// answer pairs with its ask, not its position.
    #[serde(rename = "account")]
    Account {
        #[serde(default)]
        since: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// Host → client: the link's person's balance as of ledger `seq`.
    #[serde(rename = "balance")]
    Balance {
        person: String,
        posted: i64,
        held: u64,
        seq: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// Host → client: ledger entries naming the link's person, in seq
    /// order; `more` marks all but the last frame of a long answer.
    #[serde(rename = "txs")]
    Txs {
        recs: Vec<literate_ledger::Entry>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        more: Option<bool>,
    },
    /// Peer → host (`memex.agents.v1` over `iroh` 1.6.0): subscribe to live
    /// Story Deck approval prompts and fetch authorized status snapshots.
    // r[impl memex.agents.iroh-relay]
    #[serde(rename = "agent_approvals")]
    AgentApprovals {
        keycard: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// Host → peer: authorized agent statuses and pending Story Deck prompts.
    #[serde(rename = "agent_state")]
    AgentState {
        agents: Vec<crate::agents_relay::AgentStatusSummary>,
        approvals: Vec<crate::agents_relay::AgentApprovalPrompt>,
        user_seq: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// Host → subscribed peer: live push of a newly opened Story Deck prompt.
    #[serde(rename = "agent_prompt")]
    AgentPromptPush {
        prompt: crate::agents_relay::AgentApprovalPrompt,
    },
    /// Peer → host: approve, deny, or answer a Story Deck prompt idempotently.
    #[serde(rename = "agent_reply")]
    AgentReply {
        keycard: String,
        approval_id: String,
        option_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        if_user_seq: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// Host → peer: outcome of `agent_reply` (idempotent on duplicate `approval_id`).
    #[serde(rename = "agent_reply_ok")]
    AgentReplyOk {
        approval_id: String,
        ok: bool,
        #[serde(default)]
        deduplicated: bool,
        user_seq: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// Desktop daemon → host: publish a live agent status or approval prompt.
    #[serde(rename = "agent_publish")]
    AgentPublish {
        keycard: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<crate::agents_relay::AgentStatusSummary>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt: Option<crate::agents_relay::AgentApprovalPrompt>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// Peer → host: register a Keycard-gated ephemeral page tunnel session over `iroh`.
    // r[impl tunnel.ephemeral.keycard]
    #[serde(rename = "tunnel_register")]
    TunnelRegister {
        keycard: String,
        page: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slug: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ttl_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        preview_html: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// Host → peer: confirmation of a live ephemeral tunnel registration.
    #[serde(rename = "tunnel_registered")]
    TunnelRegistered {
        session: crate::page_tunnel::TunnelSessionSummary,
        rebind_secret: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// Peer ↔ host: forward an inbound webhook/WebSocket/stream event to a live page session.
    // r[impl tunnel.ephemeral.routing]
    #[serde(rename = "tunnel_forward")]
    TunnelForward {
        slug: String,
        delivery: crate::page_tunnel::TunnelDelivery,
    },
    /// Peer → host: 1-click teardown of an ephemeral tunnel session.
    // r[impl tunnel.ephemeral.teardown]
    #[serde(rename = "tunnel_close")]
    TunnelClose {
        slug: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keycard: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rebind_secret: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// Host → peer: acknowledgement that an ephemeral tunnel session closed.
    #[serde(rename = "tunnel_closed")]
    TunnelClosed {
        slug: String,
        closed: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// Anything a newer peer sends that this build doesn't know.
    #[serde(other)]
    Unknown,
}

impl Frame {
    pub fn encode(&self) -> serde_json::Result<Vec<u8>> {
        serde_json::to_vec(self)
    }

    pub fn decode(buf: &[u8]) -> serde_json::Result<Self> {
        serde_json::from_slice(buf)
    }
}

/// Read one length-prefixed frame. Returns `Ok(None)` at a clean close
/// (zero bytes) or on an error after partial read the caller treats the
/// link as dead.
pub async fn read_frame(recv: &mut iroh::endpoint::RecvStream) -> Result<Option<Frame>, ReadError> {
    let mut len = [0u8; 4];
    match recv.read_exact(&mut len).await {
        Ok(()) => {}
        Err(_) => return Ok(None),
    }
    let n = u32::from_be_bytes(len);
    if n > MAX_FRAME {
        return Err(ReadError::TooBig(n));
    }
    let mut buf = vec![0u8; n as usize];
    match recv.read_exact(&mut buf).await {
        Ok(()) => {}
        Err(_) => return Ok(None),
    }
    Ok(Some(Frame::decode(&buf).map_err(ReadError::BadJson)?))
}

/// Write one length-prefixed frame. A frame over `MAX_FRAME` is
/// refused before a byte hits the stream (`WriteError::TooBig`) (the
/// browser would reject it and drop the link) so the stream stays
/// usable and the caller can log and move on.
pub async fn write_frame(
    send: &mut iroh::endpoint::SendStream,
    f: &Frame,
) -> Result<(), WriteError> {
    let body = encode_bounded(f)?;
    write_raw(send, &body).await
}

/// Write one already-encoded frame body (from `encode_bounded`) with
/// its length prefix.
pub async fn write_raw(
    send: &mut iroh::endpoint::SendStream,
    body: &[u8],
) -> Result<(), WriteError> {
    if body.len() > MAX_FRAME as usize {
        return Err(WriteError::TooBig(body.len()));
    }
    send.write_all(&(body.len() as u32).to_be_bytes())
        .await
        .map_err(|_| WriteError::Closed)?;
    send.write_all(body).await.map_err(|_| WriteError::Closed)
}

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("frame declares {0} bytes; ceiling is {MAX_FRAME}")]
    TooBig(u32),
    #[error("malformed frame: {0}")]
    BadJson(#[from] serde_json::Error),
}

/// Encode `f`, refusing anything the client's transport won't accept.
pub fn encode_bounded(f: &Frame) -> Result<Vec<u8>, WriteError> {
    let body = f.encode().map_err(WriteError::Encode)?;
    if body.len() > MAX_FRAME as usize {
        return Err(WriteError::TooBig(body.len()));
    }
    Ok(body)
}

#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    #[error("encode: {0}")]
    Encode(serde_json::Error),
    /// Not sent — the stream is untouched and still usable.
    #[error("frame is {0} bytes; ceiling is {MAX_FRAME} — dropped")]
    TooBig(usize),
    #[error("stream closed")]
    Closed,
}
