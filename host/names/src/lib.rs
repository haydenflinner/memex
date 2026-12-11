//! Handles and page names. The human layer over rosters
//! (`docs/network.md`, *Handles*).
//!
//! A **handle** is a name a person claims, `@alice`. A host keeps a
//! first-come registry: the first person to claim a free handle holds
//! it until they release it (or the operator seizes it). A **name**
//! binds a page under a person's namespace: `@alice/garden` → a page
//! id. Both are records signed by one of the person's devices, citing
//! the person-roster seq it signed under, so a reader checks them
//! against the person roster exactly as it checks a page write. The
//! host orders records but can't mint one.
//!
//! Signed bytes:
//!   lit/handle/1\0<handle>\0<person>\0<seq>\0<released 0|1>
//!   lit/name/3\0<person>\0<name>\0<page>\0<seq>
//!   lit/obj/1\0<person>\0<id>\0<chans›,›\0<to>\0<epoch>\0<seq>\0<gone>\0<value>
//!
//! Strings are capped in UTF-16 code units (JS `slice` semantics) so
//! the browser's display helpers and this crate agree on every cut.
//! The keeper links this crate natively; the browser reaches it
//! through `seal-wasm`.
//!
//! Channel objects (`Obj`) are the commons namespace. See
//! `docs/channels.md`. A **channel** is an unowned name (`#ink:<page>`,
//! `#trophies`): nobody administers it, objects name the channels they
//! appear in, and readers `tune` a channel to hear every object posted
//! to it. Unlike a page there is no roster, no write gate and no merge
//! — the only access question is `to`, which seals the object's value
//! to a roster's key (`""` = public plaintext).

use literate_seal::identity::{verify_sig, IdentityKey};
use literate_seal::roster::{device_of, Mode, Resolve};
use serde::{Deserialize, Serialize};

pub const MAX_HANDLE: usize = 48;
pub const MAX_NAME: usize = 80;
/// Handles one person may hold at once.
pub const MAX_HANDLES_PER_PERSON: usize = 4;
/// Published names per person. A million: a person's shipped site (the
/// nina.family bundle is about 540 pages) must never meet this.
pub const MAX_NAMES_PER_PERSON: usize = 1_000_000;

// ── canonical forms ────────────────────────────────────────────────

/// First `n` UTF-16 code units of `s` (JS `s.slice(0, n)`). A cut
/// through a surrogate pair leaves U+FFFD, as `TextEncoder` encodes a
/// lone surrogate, so sign bytes agree with the browser either way.
pub fn slice16(s: &str, n: usize) -> String {
    let units: Vec<u16> = s.encode_utf16().take(n).collect();
    String::from_utf16_lossy(&units)
}

/// `trim` + cap to `n` UTF-16 code units (JS `s.trim().slice(0, n)`).
pub fn cap16(s: &str, n: usize) -> String {
    slice16(s.trim(), n)
}

/// Charset of a name part: a letter/number (Unicode `Alphabetic` or
/// `Numeric`, JS `[\p{Alphabetic}\p{N}]`) first, then those and
/// `. _ ~ ' -`. `space` additionally admits interior spaces (page
/// names only: `my page` publishes like `my-page`; handles stay
/// single-word). No slashes.
fn part_ok(s: &str, space: bool) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_alphanumeric() {
        return false;
    }
    chars.all(|c| {
        c.is_alphanumeric() || matches!(c, '.' | '_' | '~' | '\'' | '-') || (space && c == ' ')
    })
}

/// A 64-hex id, lowercase. A person, page or device.
pub fn is_id(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Canonical handle: trim, cap, lowercase, charset, no leading `@`.
/// The cap sits under an id's 64 chars, so a handle never reads as one.
pub fn canon_handle(h: &str) -> Option<String> {
    let h = cap16(h.trim().trim_start_matches('@'), MAX_HANDLE).to_lowercase();
    (!h.is_empty() && part_ok(&h, false)).then_some(h)
}

/// Handles a public host keeps for its own person: staff roles a
/// stranger could pose as, the site's own name, and words the app or
/// the web gives a meaning. Compared by skeleton (`handle_skeleton`).
///
/// A page's address is a path, `nina.family/<handle>/<name>`
/// (`host/web/src/addr.ts`), so the first segments the site serves
/// itself (`/assets`, `/privacy`, `/world`, …) are reserved too:
/// `host/web/test/addr.test.ts` checks every one of them is here. The
/// list also holds names a site gives a meaning sooner or later
/// (`login`, `settings`, `feed`, `robots`, `null`), so a later route
/// does not meet a person who already holds its name. The site's own
/// pages need no name of their own here: they are published under
/// `nina`. A handle claimed before the rule keeps working, and its
/// pages keep the old `/#/handle/name` address.
// r[impl nav.addr.reserved]
pub use reserved::RESERVED_HANDLES;
pub mod reserved;
/// A canonical handle without its separators (`. _ ~ ' -`), so
/// `nina.family`, `nina_family` and `n-i-n-a` meet the reserved list as
/// `ninafamily` and `nina`.
pub fn handle_skeleton(h: &str) -> String {
    h.chars()
        .filter(|c| !matches!(c, '.' | '_' | '~' | '\'' | '-'))
        .collect()
}

/// Whether a canonical handle is one only the host's own person may
/// claim. The match is by confusable skeleton, so `adm1n` and `rnod`
/// meet `admin` and `mod`.
pub fn is_reserved_handle(h: &str) -> bool {
    // The list is long (`reserved.rs`), so its look-alike skeletons are
    // made once and not on every claim.
    static SKELETONS: std::sync::OnceLock<std::collections::HashSet<String>> = std::sync::OnceLock::new();
    let set = SKELETONS.get_or_init(|| RESERVED_HANDLES.iter().map(|r| confusable_skeleton(r)).collect());
    set.contains(&confusable_skeleton(h))
}

/// Whether a canonical handle may be claimed fresh. A new handle is
/// ASCII only: a lowercase letter `a-z` or a digit `0-9` first, then
/// those and the separators `. _ ~ ' -`. `canon_handle` still accepts
/// any Unicode letter, so a handle claimed before this rule keeps
/// checking out for its holder and for every reader.
/// r[impl handle.ascii]
pub fn new_handle_ok(h: &str) -> Result<(), &'static str> {
    let mut chars = h.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let rest_ok = chars.all(|c| {
        c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '~' | '\'' | '-')
    });
    if first_ok && rest_ok {
        Ok(())
    } else {
        Err("a new handle uses only a-z, 0-9 and . _ ~ ' -")
    }
}

/// A handle's look-alike class. Two handles with one skeleton read the
/// same at a glance, so a host gives the skeleton to one holder only.
///
/// The steps, in order:
/// 1. Letters from other scripts that look like a Latin letter fold to
///    it (Cyrillic `і` to `i`, Greek `ο` to `o`). New handles are
///    ASCII, but a handle claimed before that rule may not be.
/// 2. The separators `. _ ~ ' -` drop, as in `handle_skeleton`.
/// 3. Pairs that read as one letter fold: `rn` to `m`, `vv` to `w`.
/// 4. Single look-alikes fold to one class: `0` to `o`, and `1`, `i`
///    and `l` to `l`.
///
/// r[impl handle.confusable]
pub fn confusable_skeleton(h: &str) -> String {
    let folded: String = h
        .chars()
        .flat_map(char::to_lowercase)
        .map(fold_script)
        .filter(|c| !matches!(c, '.' | '_' | '~' | '\'' | '-'))
        .collect();
    let folded = folded.replace("rn", "m").replace("vv", "w");
    folded
        .chars()
        .map(|c| match c {
            '0' => 'o',
            '1' | 'i' | 'l' => 'l',
            c => c,
        })
        .collect()
}

/// A Cyrillic or Greek letter that looks like a Latin one, as that
/// Latin letter. Everything else stays.
fn fold_script(c: char) -> char {
    match c {
        'а' | 'α' => 'a',
        'ь' => 'b',
        'с' | 'ϲ' => 'c',
        'ԁ' => 'd',
        'е' | 'ε' => 'e',
        'ɡ' => 'g',
        'һ' => 'h',
        'і' | 'ι' | 'ı' => 'i',
        'ј' => 'j',
        'κ' | 'к' => 'k',
        'ӏ' => 'l',
        'м' => 'm',
        'η' | 'п' => 'n',
        'о' | 'ο' | 'σ' => 'o',
        'р' | 'ρ' => 'p',
        'ԛ' => 'q',
        'г' => 'r',
        'ѕ' => 's',
        'т' | 'τ' => 't',
        'υ' => 'u',
        'ν' => 'v',
        'ԝ' | 'ω' => 'w',
        'х' | 'χ' => 'x',
        'у' | 'γ' => 'y',
        c => c,
    }
}

/// Canonical page name: page charset (interior spaces allowed), page
/// length.
pub fn canon_name(name: &str) -> Option<String> {
    let n = cap16(name, MAX_NAME).to_lowercase();
    (!n.is_empty() && part_ok(&n, true)).then_some(n)
}

/// A page reference as written: `@alice/garden`, `@<person>/garden`, or
/// a bare `garden` (resolved same-person-first by the reader).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Wire {
    /// The handle or person id; `""` for a bare name.
    pub ns: String,
    pub name: String,
    /// `ns` is a person id, not a handle.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub abs: bool,
}

pub fn parse_wire(s: &str) -> Option<Wire> {
    let s = s.trim();
    let Some(rest) = s.strip_prefix('@') else {
        return Some(Wire {
            ns: String::new(),
            name: canon_name(s)?,
            abs: false,
        });
    };
    let (ns, name) = rest.split_once('/')?;
    let name = canon_name(name)?;
    let low = ns.to_lowercase();
    if is_id(&low) {
        return Some(Wire {
            ns: low,
            name,
            abs: true,
        });
    }
    Some(Wire {
        ns: canon_handle(ns)?,
        name,
        abs: false,
    })
}

pub fn wire_string(w: &Wire) -> String {
    if w.ns.is_empty() {
        w.name.clone()
    } else {
        format!("@{}/{}", w.ns, w.name)
    }
}

// ── records ────────────────────────────────────────────────────────

/// A handle claim or release.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Handle {
    pub handle: String,
    pub person: String,
    /// Climbs with every record for this handle, a replayed old record
    /// never applies.
    pub seq: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub released: bool,
    /// The signing device and the person seq it signed under.
    pub device: String,
    pub as_of: u64,
    pub sig: String,
}

/// A page's cached picture, riding its name record: the blob hash of
/// a webp raster plus the composite's size in page units (the live
/// canvas runs one pixel per unit, so `w`/`h` are the sheet rect the
/// picture covers). Advisory only, unsigned on purpose: folding it
/// into the signed bytes would fail `check_name` under every peer
/// built before the field existed (a refused publish, a dropped
/// name), so it rides like a host's `at` stamp. A reader treats it
/// as a hint: the blob verifies by hash on arrival, and the painted
/// snapshot is transient under the live page either way.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thumb {
    /// Content blob hash (blake3, 64-hex) of the webp picture.
    pub b: String,
    pub w: u32,
    pub h: u32,
}

/// A page name under a person's namespace; `page: ""` unpublishes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Name {
    pub person: String,
    pub name: String,
    pub page: String,
    pub seq: u64,
    /// The writer's published snapshot of this page (see `Thumb`).
    /// Peers that predate the field ignore it on read and drop it on
    /// store — a name through an old host carries no picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb: Option<Thumb>,
    pub device: String,
    pub as_of: u64,
    pub sig: String,
}

fn domain(tag: &str, parts: &[&str]) -> Vec<u8> {
    let mut v = tag.as_bytes().to_vec();
    for p in parts {
        v.push(0);
        v.extend_from_slice(p.as_bytes());
    }
    v
}

pub fn handle_bytes(handle: &str, person: &str, seq: u64, released: bool) -> Vec<u8> {
    domain(
        "lit/handle/1",
        &[
            handle,
            person,
            &seq.to_string(),
            if released { "1" } else { "0" },
        ],
    )
}

pub fn name_bytes(person: &str, name: &str, page: &str, seq: u64) -> Vec<u8> {
    domain("lit/name/3", &[person, name, page, &seq.to_string()])
}

impl Handle {
    pub fn sign(
        handle: &str,
        person: &str,
        seq: u64,
        released: bool,
        device: &IdentityKey,
        as_of: u64,
    ) -> Handle {
        let sig = data_encoding::BASE64.encode(
            &device
                .sign(&handle_bytes(handle, person, seq, released))
                .to_bytes(),
        );
        Handle {
            handle: handle.to_string(),
            person: person.to_string(),
            seq,
            released,
            device: device.device_id(),
            as_of,
            sig,
        }
    }
}

impl Name {
    pub fn sign(
        person: &str,
        name: &str,
        page: &str,
        seq: u64,
        device: &IdentityKey,
        as_of: u64,
    ) -> Name {
        let sig = data_encoding::BASE64
            .encode(&device.sign(&name_bytes(person, name, page, seq)).to_bytes());
        Name {
            person: person.to_string(),
            name: name.to_string(),
            page: page.to_string(),
            seq,
            thumb: None,
            device: device.device_id(),
            as_of,
            sig,
        }
    }
}

fn sig_ok(device: &str, bytes: &[u8], sig: &str) -> bool {
    data_encoding::BASE64
        .decode(sig.as_bytes())
        .ok()
        .is_some_and(|s| verify_sig(device, bytes, &s).is_ok())
}

/// Is `h` a well-formed record signed by a device of its person? (The
/// person's roster comes from `r`; a live host also wants the device
/// current, `mode`.)
pub fn check_handle(h: &Handle, r: &dyn Resolve, mode: Mode) -> Result<(), &'static str> {
    if canon_handle(&h.handle).as_deref() != Some(h.handle.as_str()) {
        return Err("not a canonical handle");
    }
    if !is_id(&h.person) || !is_id(&h.device) {
        return Err("bad ids");
    }
    if !sig_ok(
        &h.device,
        &handle_bytes(&h.handle, &h.person, h.seq, h.released),
        &h.sig,
    ) {
        return Err("bad signature");
    }
    device_of(r, &h.person, &h.device, h.as_of, mode).map_err(|_| "not that person's device")
}

/// The first-come rule: may `h` replace `held` (the record the registry
/// has for that handle, if any)? A free or released handle goes to the
/// first claim; a held one changes only by its holder, with a higher
/// `seq` (so old records can't replay).
pub fn admit_handle(held: Option<&Handle>, h: &Handle) -> Result<(), &'static str> {
    match held {
        None if h.released => Err("not held"),
        None => Ok(()),
        Some(cur) if h.seq <= cur.seq => Err("stale"),
        Some(cur) if !cur.released && cur.person != h.person => Err("taken"),
        Some(cur) if cur.released && h.released => Err("not held"),
        Some(_) => Ok(()),
    }
}

/// Is `n` a well-formed record signed by a device of its person?
pub fn check_name(n: &Name, r: &dyn Resolve, mode: Mode) -> Result<(), &'static str> {
    if canon_name(&n.name).as_deref() != Some(n.name.as_str()) {
        return Err("not a canonical name");
    }
    if !is_id(&n.person) || !is_id(&n.device) || !(n.page.is_empty() || is_id(&n.page)) {
        return Err("bad ids");
    }
    if !sig_ok(
        &n.device,
        &name_bytes(&n.person, &n.name, &n.page, n.seq),
        &n.sig,
    ) {
        return Err("bad signature");
    }
    device_of(r, &n.person, &n.device, n.as_of, mode).map_err(|_| "not that person's device")
}

/// May `n` replace `held` (the person's current record for that name)?
pub fn admit_name(held: Option<&Name>, n: &Name) -> Result<(), &'static str> {
    match held {
        Some(cur) if n.seq <= cur.seq => Err("stale"),
        None if n.page.is_empty() => Err("not published"),
        _ => Ok(()),
    }
}

// ── channel objects ────────────────────────────────────────────────

/// A channel name, stored without the `#` (like a handle without `@`):
/// lowercase, a letter/number first, then those and `. _ ~ - : /`.
/// `:` and `/` name structured channels, `ink:<page>`, `trophy:<game>`.
pub const MAX_CHAN: usize = 128;
/// An object id under its person, `ink`, `tr.a.<game>.<name>`.
pub const MAX_OBJ_ID: usize = 128;
/// Channels one object may name.
pub const MAX_OBJ_CHANS: usize = 8;

fn chan_ok(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_alphanumeric() {
        return false;
    }
    chars.all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '~' | '-' | ':' | '/'))
}

/// Canonical channel: trim, strip `#`s, cap, lowercase, charset.
pub fn canon_channel(s: &str) -> Option<String> {
    let c = cap16(s.trim().trim_start_matches('#'), MAX_CHAN).to_lowercase();
    (!c.is_empty() && chan_ok(&c)).then_some(c)
}

/// Canonical object id: the channel charset, case kept (the actor's
/// own keys differ in case legitimately, `tr.a.Foo.x` ≠ `tr.a.foo.x`).
pub fn canon_obj_id(s: &str) -> Option<String> {
    let c = cap16(s.trim(), MAX_OBJ_ID);
    (!c.is_empty() && chan_ok(&c)).then_some(c)
}

/// A channel object: one person's signed entry discoverable by every
/// channel it names. Same id + higher `seq` updates it; `gone` is the
/// tombstone (deletion is an update, not an absence, a reader tuning
/// late still learns the author took it back). `value` is plaintext
/// when `to` is empty, else sealed under `to`'s key at `epoch`. The
/// roster is the `allowed` list, so the audience moves with its
/// membership without rewriting the object. `at` is the host's store
/// stamp. Unsigned, like a post's `from`/`at`.
/// r[impl chan.object]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Obj {
    pub person: String,
    pub id: String,
    pub chans: Vec<String>,
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub epoch: u32,
    pub seq: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub at: i64,
    pub device: String,
    pub as_of: u64,
    pub sig: String,
}

pub fn obj_bytes(o: &Obj) -> Vec<u8> {
    domain(
        "lit/obj/1",
        &[
            o.person.as_str(),
            o.id.as_str(),
            o.chans.join(",").as_str(),
            o.to.as_str(),
            o.epoch.to_string().as_str(),
            o.seq.to_string().as_str(),
            if o.gone { "1" } else { "0" },
            o.value.as_str(),
        ],
    )
}

impl Obj {
    #[allow(clippy::too_many_arguments)]
    pub fn sign(
        person: &str,
        id: &str,
        chans: &[String],
        to: &str,
        epoch: u32,
        seq: u64,
        gone: bool,
        value: &str,
        device: &IdentityKey,
        as_of: u64,
    ) -> Obj {
        let mut o = Obj {
            person: person.to_string(),
            id: id.to_string(),
            chans: chans.to_vec(),
            to: to.to_string(),
            epoch,
            seq,
            gone,
            value: value.to_string(),
            at: 0,
            device: device.device_id(),
            as_of,
            sig: String::new(),
        };
        o.sig = data_encoding::BASE64.encode(&device.sign(&obj_bytes(&o)).to_bytes());
        o
    }
}

/// Is `o` a well-formed object signed by a device of its person?
/// Channel and id canonicality is checked too. The commons has no
/// admin to clean up after sloppy spellings.
pub fn check_obj(o: &Obj, r: &dyn Resolve, mode: Mode) -> Result<(), &'static str> {
    if canon_obj_id(&o.id).as_deref() != Some(o.id.as_str()) {
        return Err("not a canonical id");
    }
    if o.chans.is_empty()
        || o.chans.len() > MAX_OBJ_CHANS
        || o.chans
            .iter()
            .any(|c| canon_channel(c).as_deref() != Some(c.as_str()))
    {
        return Err("bad channels");
    }
    if !is_id(&o.person) || !is_id(&o.device) || !(o.to.is_empty() || is_id(&o.to)) {
        return Err("bad ids");
    }
    if !sig_ok(&o.device, &obj_bytes(o), &o.sig) {
        return Err("bad signature");
    }
    device_of(r, &o.person, &o.device, o.as_of, mode).map_err(|_| "not that person's device")
}

/// May `o` replace `held` (the stored record for (person, id))? Only a
/// higher `seq`. A replayed or older record never applies.
pub fn admit_obj(held: Option<&Obj>, o: &Obj) -> Result<(), &'static str> {
    match held {
        Some(cur) if o.seq <= cur.seq => Err("stale"),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;
pub mod translog;
