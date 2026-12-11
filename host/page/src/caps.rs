//! The page's capability ledger — grants in the Cap'n Web sense:
//! possessing one is the authority to use it.
//!
//! Records live in the doc's `caps` list, one `LoroMap` per grant,
//! `{id, right, target, holder, state, …}`. Structured entries, not
//! card text: they merge per-key under concurrent edits, and a record
//! grows new fields (`by`, `at`, `expires`, …) without a grammar
//! version. Nothing here is positional. The renderer shows dense
//! icons; the audit trail is the document.
//!
//! Lifecycle: `open` → `consumed` (a one-shot grant was exercised),
//! `released` (the holder handed it back, the "program drags its cap
//! out of the box" vouch), or `revoked` (the granter withdrew it).
//! Standing grants like `deposit … any` stay `open` and accumulate
//! exercises. A `// msg cap:cN` reply names the cap it used.
//!
//! Honest scope: doc-resident caps are soft. A peer that syncs the
//! page could write a `// msg` without the affordance. The gate is the
//! serving replica's own code: the app checks the ledger before it
//! honors a `publish`/`deposit`, and a sealed host can't gate on a
//! ledger it can't read. Enforcement lives where the plaintext is.
//!
//! # Signatures. The UCAN-lite step
//!
//! A grant record may carry `iss` (the endpoint id, or
//! `ed25519.<base64url-pub>` local identity, of the key that minted
//! it) and `sig` (base64 ed25519 signature over [`payload`]). The first
//! stamp also writes `meta.owner` in the doc: the ledger's root issuer.
//! The ledger is *signed-by-construction*: [`permits`],
//! [`publish_allows`], [`publish_any_open`], and [`deposit_for`] honor
//! only records whose signature verifies (and, once `meta.owner` is
//! pinned, whose `iss` equals it). Unsigned, forged, or rewritten
//! grants fail closed (never satisfy) and surface through
//! `Page::caps_forged`/`Page::caps_unsigned` for logging. A grant with
//! no stamp is un-minted: minting always pairs `caps_add` with
//! `caps_stamp` (the app's `capSign`).
//!
//! Every field that decides what a grant grants is signed: `until`,
//! `uses`, and, on a `lit/cap/2` record, `state`, `burned`, and a
//! revision `rev` that each change bumps (`caps_set_state`,
//! `caps_consume`, `caps_set_until`, `caps_set_uses`). A changed
//! record verifies again only once the owner restamps it, so a member
//! flipping `revoked` back to `open`, or zeroing `burned`, leaves a
//! forged row that satisfies nothing. A legacy `lit/cap/1` record (no
//! `rev`) signs only the mint fields; its first state change moves it
//! to `/2`. Replaying an old signed row is what `rev` is for: the
//! owner's sealed derive keeps the highest revision it saw per grant.
//!
//! The canonical signed form is [`payload`]: `lit/cap/2\n` (or
//! `lit/cap/1\n` for a legacy record) followed by one JSON object,
//! keys sorted, no whitespace, minimal escaping (`\"`, `\\`, `\u00xx`
//! for controls), absent optional fields omitted. One form per
//! version, no alternatives. The signature is only as good as the
//! encoding's determinism.
//!
//! Delegation is deliberately not wired: a `key:`/`peer:` holder
//! minting an attenuated sub-grant wants `iss` ≠ owner plus a `prf`
//! chain to the parent grant. The UCAN shape from
//! `docs/network.md` step 3. Until then a non-owner `iss` fails
//! verification anyway, so a delegated write that mints or rewrites a
//! grant reads as forged and satisfies nothing.

use ed25519_dalek::{Signature, VerifyingKey};
use loro::{LoroMap, LoroValue, ValueOrContainer};

/// Where a cap sits in its lifecycle.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CapState {
    /// Granted and exercisable.
    Open,
    /// A one-shot grant that was used.
    Consumed,
    /// The holder gave it back unprompted.
    Released,
    /// The granter withdrew it.
    Revoked,
}

impl CapState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Consumed => "consumed",
            Self::Released => "released",
            Self::Revoked => "revoked",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        Some(match s {
            "open" => Self::Open,
            "consumed" => Self::Consumed,
            "released" => Self::Released,
            "revoked" => Self::Revoked,
            _ => return None,
        })
    }
}

/// One grant. A row in the doc's `caps` list.
#[derive(Clone, PartialEq, Debug)]
pub struct Cap {
    pub id: String,
    /// What the holder may do: `deposit`, `sync`, `read`, `call`, …
    pub right: String,
    /// What it applies to: `vm:<hash8>`, `self`, `page:<name>`, …
    pub target: String,
    /// Who holds it: `any`, `ticket:<h8>`, a peer key, `bot:<name>`.
    pub holder: String,
    pub state: CapState,
    /// Unix-ms deadline, a lease, not a state: the record stays
    /// `open` and lapsed at read time, so expiry needs no writer to
    /// fire (each node's own clock decides) and `until` can still be
    /// pushed out by extending the field.
    pub until: Option<i64>,
    /// Exercises granted at mint, a punch card's *budget*, a signed
    /// field. `None` is a standing grant; `Some(0)` is dead on
    /// arrival. Spend rides in `burned` (unsigned): [`spent`] is
    /// `uses - burned <= 0`, and the consume path flipping the record
    /// to `consumed` is for display, the counts alone already stop
    /// satisfying `permits`. seL4's reply cap is the shape: a
    /// capability good for exactly one invocation.
    pub uses: Option<i64>,
    /// Exercises spent, the punch card's unsigned runtime half.
    /// `uses` is signed (it names the minted budget), so consumption
    /// can't live in it: the keeper decrements on admission without
    /// holding the owner's key, and a write to a signed field would
    /// invalidate the record. [`uses_left`] is the count callers show.
    pub burned: Option<i64>,
    /// Revision of a `lit/cap/2` record: every state change bumps it
    /// and the owner restamps. A record without it is a legacy
    /// `lit/cap/1` grant (revision 0) whose `state`/`burned` aren't
    /// signed. The owner's sealed derive remembers the highest
    /// revision it saw per grant and refuses an older one, a member
    /// can write a stale row back, history keeps every old signature.
    pub rev: Option<i64>,
    /// The minting key, an endpoint id (`<64-hex>`) or a durable
    /// local identity (`ed25519.<base64url-pub>`). Signed field: with
    /// `sig` present it must equal the ledger's `meta.owner`.
    pub iss: Option<String>,
    /// Base64 ed25519 signature over [`payload`], the owner's
    /// attestation that this grant, with these fields, was minted.
    pub sig: Option<String>,
}

/// A string field of a cap record.
pub fn field(map: &LoroMap, key: &str) -> Option<String> {
    match map.get(key) {
        Some(ValueOrContainer::Value(LoroValue::String(s))) => Some(s.to_string()),
        _ => None,
    }
}

/// Read a record. `None` when a required field is missing or mistyped.
pub fn cap_from_map(map: &LoroMap) -> Option<Cap> {
    let until = match map.get("until") {
        Some(ValueOrContainer::Value(LoroValue::I64(n))) => Some(n),
        Some(ValueOrContainer::Value(LoroValue::Double(n))) => Some(n as i64),
        Some(ValueOrContainer::Value(LoroValue::String(s))) => s.parse().ok(),
        _ => None,
    };
    let uses = match map.get("uses") {
        Some(ValueOrContainer::Value(LoroValue::I64(n))) => Some(n),
        Some(ValueOrContainer::Value(LoroValue::Double(n))) => Some(n as i64),
        Some(ValueOrContainer::Value(LoroValue::String(s))) => s.parse().ok(),
        _ => None,
    };
    let burned = match map.get("burned") {
        Some(ValueOrContainer::Value(LoroValue::I64(n))) => Some(n),
        Some(ValueOrContainer::Value(LoroValue::Double(n))) => Some(n as i64),
        Some(ValueOrContainer::Value(LoroValue::String(s))) => s.parse().ok(),
        _ => None,
    };
    let rev = match map.get("rev") {
        Some(ValueOrContainer::Value(LoroValue::I64(n))) => Some(n),
        Some(ValueOrContainer::Value(LoroValue::Double(n))) => Some(n as i64),
        Some(ValueOrContainer::Value(LoroValue::String(s))) => s.parse().ok(),
        _ => None,
    };
    Some(Cap {
        id: field(map, "id")?,
        right: field(map, "right")?,
        target: field(map, "target")?,
        holder: field(map, "holder")?,
        state: CapState::from_str(&field(map, "state")?)?,
        until,
        uses,
        burned,
        rev,
        iss: field(map, "iss"),
        sig: field(map, "sig"),
    })
}

/// `open` in name only. The lease ran out. `now` is the caller's
/// clock (unix ms); every node evaluates the same predicate against
/// its own time, which is the honest semantics for a replicated doc.
pub fn lapsed(c: &Cap, now: i64) -> bool {
    c.until.is_some_and(|u| u <= now)
}

/// `open` in name only. The punch card is empty. Unlike `lapsed`
/// this needs a writer: the authority bumps `burned` on each admitted
/// exercise, so a spent record is one the ledger has already updated,
/// no clock involved.
pub fn spent(c: &Cap) -> bool {
    uses_left(c).is_some_and(|u| u <= 0)
}

/// Exercises remaining on a punch card: `uses - burned`. `None` is a
/// standing grant, no card at all.
pub fn uses_left(c: &Cap) -> Option<i64> {
    c.uses.map(|u| u - c.burned.unwrap_or(0))
}

// ----- signatures: UCAN-lite attestation on the mint record -----

/// JSON string escape. `"`, `\`, and control chars (`\u00xx`); all
/// else verbatim UTF-8. Deterministic, which is all the canonical
/// form asks of it.
fn json_str(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// The canonical signed bytes for a grant record minted by `iss`.
/// A `lit/cap/2` record (one carrying `rev`) signs every field that
/// decides what it grants: `lit/cap/2\n` + a compact JSON object
/// `{"burned":…,"holder":…,"id":…,"iss":…,"rev":…,"right":…,"state":…,
/// "target":…,"until":…,"uses":…}` (`burned`/`until`/`uses` only when
/// present). A legacy record (no `rev`) signs `lit/cap/1\n` +
/// `{"holder":…,"id":…,"iss":…,"right":…,"target":…}` plus
/// `"until"`/`"uses"`, its `state`/`burned` ride unsigned. Keys
/// sorted, no whitespace, minimal escaping, this exact string is what
/// `sig` covers, so there is no second spelling of the same grant.
///
/// `iss` rides as a parameter rather than reading `c.iss` so the mint
/// path can ask "what would this record sign as under this key"
/// before the record carries the fields.
/// r[impl caps.signed]
pub fn payload(c: &Cap, iss: &str) -> Vec<u8> {
    let mut s = String::from(if c.rev.is_some() {
        "lit/cap/2\n{"
    } else {
        "lit/cap/1\n{"
    });
    let mut first = true;
    let mut kv = |k: &str, v: &str| {
        if !first {
            s.push(',');
        }
        first = false;
        json_str(k, &mut s);
        s.push(':');
        s.push_str(v); // callers pass pre-encoded values: raw numbers stay bare
    };
    let js = |v: &str| {
        let mut t = String::new();
        json_str(v, &mut t);
        t
    };
    // Numbers go in bare, the same `"until":1234` everywhere, no
    // second spelling ("1234" vs 1234) to argue about.
    if let (Some(_), Some(b)) = (c.rev, c.burned) {
        kv("burned", &b.to_string());
    }
    kv("holder", &js(&c.holder));
    kv("id", &js(&c.id));
    kv("iss", &js(iss));
    if let Some(r) = c.rev {
        kv("rev", &r.to_string());
    }
    kv("right", &js(&c.right));
    if c.rev.is_some() {
        kv("state", &js(c.state.as_str()));
    }
    kv("target", &js(&c.target));
    if let Some(u) = c.until {
        kv("until", &u.to_string());
    }
    if let Some(u) = c.uses {
        kv("uses", &u.to_string());
    }
    s.push('}');
    s.into_bytes()
}

/// Parse an `iss` field into its ed25519 public key bytes: either a
/// bare 64-hex endpoint id (what `Endpoint.id` prints) or the durable
/// local identity form `ed25519.<base64url-pub>` (secrets.ts).
fn iss_pubkey(iss: &str) -> Option<[u8; 32]> {
    if let Some(rest) = iss.strip_prefix("ed25519.") {
        return data_encoding::BASE64URL_NOPAD
            .decode(rest.as_bytes())
            .ok()?
            .try_into()
            .ok();
    }
    data_encoding::HEXLOWER_PERMISSIVE
        .decode(iss.as_bytes())
        .ok()?
        .try_into()
        .ok()
}

/// Is `sig_b64` a valid ed25519 signature of `msg` under the key `iss`
/// names? `false` on any malformed input, a forged record never
/// verifies.
pub fn verify_signature(iss: &str, msg: &[u8], sig_b64: &str) -> bool {
    let Some(pk) = iss_pubkey(iss) else {
        return false;
    };
    let Ok(vk) = VerifyingKey::from_bytes(&pk) else {
        return false;
    };
    let Ok(raw) =
        data_encoding::BASE64_NOPAD.decode(sig_b64.trim().trim_end_matches('=').as_bytes())
    else {
        return false;
    };
    let Ok(sig) = Signature::from_slice(&raw) else {
        return false;
    };
    vk.verify_strict(msg, &sig).is_ok()
}

/// A record's standing under the ledger's pinned owner (`meta.owner`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SigState {
    /// No `iss`/`sig`, an un-minted record (or one awaiting its
    /// stamp). It never satisfies a gate.
    Unsigned,
    /// `iss` is the owner and `sig` verifies over [`payload`].
    Valid,
    /// Bad signature, half-signed fields, or an `iss` that isn't the
    /// owner, a forged record. It never satisfies a gate.
    Forged,
}

pub fn sig_state(c: &Cap, owner: Option<&str>) -> SigState {
    match (&c.iss, &c.sig) {
        (None, None) => SigState::Unsigned,
        (Some(iss), Some(sig)) => {
            if owner.is_some_and(|o| o != iss) || !verify_signature(iss, &payload(c, iss), sig) {
                SigState::Forged
            } else {
                SigState::Valid
            }
        }
        _ => SigState::Forged,
    }
}

/// May this record back an admission? The signature check every gate
/// applies before looking at right/holder/etc: only [`SigState::Valid`]
/// holds, the ledger is signed-by-construction, so an unsigned record
/// is un-minted, not grandfathered.
/// r[impl caps.signed] r[impl caps.lifecycle]
pub fn grant_holds(c: &Cap, owner: Option<&str>) -> bool {
    sig_state(c, owner) == SigState::Valid
}

/// The ids of every forged record in the ledger, call-site logging
/// for the fail-closed path (a record that *looks* like a grant but
/// fails verification is worth a line, not silence). Unsigned records
/// count once the ledger is stamped: signed-by-construction means an
/// unattested row can't satisfy, same as a bad sig.
pub fn forged<'a>(caps: &'a [Cap], owner: Option<&str>) -> Vec<&'a Cap> {
    caps.iter()
        .filter(|c| match sig_state(c, owner) {
            SigState::Forged => true,
            SigState::Unsigned => owner.is_some(),
            SigState::Valid => false,
        })
        .collect()
}

/// `c<N+1>` after the highest `c<N>` in the ledger, ids are page-local
/// and human-sized; a concurrent mint collision is harmless (the box
/// would show two `c1`s until someone edits) and `cap:cN` refs resolve
/// to the first match.
pub fn next_id(caps: &[Cap]) -> String {
    let mut n = 0u32;
    for c in caps {
        if let Some(d) = c.id.strip_prefix('c').and_then(|s| s.parse::<u32>().ok()) {
            n = n.max(d);
        }
    }
    format!("c{}", n + 1)
}

/// What a `// vm` greeting's deposit cap targets — the recorded clip's
/// blob hash, so a re-recorded greeting is a different grant surface.
pub fn vm_target(payload_data: &str) -> String {
    let hash = payload_data.strip_prefix("blob:").unwrap_or(payload_data);
    format!("vm:{}", &hash[..8.min(hash.len())])
}

/// The outstanding `deposit` cap a greeting offers, if any, what a
/// visitor's ✉ reply consumes. `owner` is the ledger's pinned issuer
/// (`Page::caps_owner`); forged records are skipped like absent ones.
/// r[impl caps.enforcement] r[impl caps.rights]
pub fn deposit_for<'a>(
    caps: &'a [Cap],
    owner: Option<&str>,
    payload_data: &str,
) -> Option<&'a Cap> {
    let t = vm_target(payload_data);
    caps.iter().find(|c| {
        grant_holds(c, owner) && c.right == "deposit" && c.state == CapState::Open && c.target == t
    })
}

/// `// msg cap:cN — …` → `cN` — which cap a reply exercised, if the
/// reply names one.
pub fn msg_cap_id(text: &str) -> Option<String> {
    let l = text
        .lines()
        .next()?
        .trim_start()
        .strip_prefix("//")?
        .trim_start();
    let mut it = l.split_ascii_whitespace();
    if it.next() != Some("msg") {
        return None;
    }
    it.next()?.strip_prefix("cap:").map(str::to_string)
}

/// Does `holder` admit this request? `any`/`public` admit every
/// identified peer; `peer:<endpoint-id>` (or the bare id) admits
/// exactly that peer; `key:<token>` admits whoever *presents* the
/// token, a bearer credential that travels in the request, not an
/// identity. `peer` is the requester's wire identity, an iroh
/// endpoint id; `key` is the token they chose to offer.
pub fn holder_satisfied(holder: &str, peer: &str, key: Option<&str>) -> bool {
    match holder.strip_prefix("key:") {
        Some(tok) => return !tok.is_empty() && key == Some(tok),
        None => {}
    }
    // An unidentified requester covers nothing, a gate at the wire
    // boundary always names who it's serving.
    if peer.is_empty() {
        return false;
    }
    match holder {
        "any" | "public" => true,
        h => h.strip_prefix("peer:").unwrap_or(h) == peer,
    }
}

/// Identity-only form of [`holder_satisfied`], no bearer token
/// presented.
pub fn holder_covers(holder: &str, peer: &str) -> bool {
    holder_satisfied(holder, peer, None)
}

/// The open, unlapsed grant of `right` on `target` that this request
/// may exercise, if the ledger names one. `now` is unix ms, expired
/// leases answer as if revoked without anyone writing the doc.
/// `owner` is the ledger's pinned issuer (`meta.owner`): records that
/// fail [`grant_holds`] (forged, mis-issued, or unsigned) answer as
/// absent (fails closed; see [`forged`] to log them).
/// r[impl caps.enforcement]
pub fn permits<'a>(
    caps: &'a [Cap],
    owner: Option<&str>,
    right: &str,
    target: &str,
    peer: &str,
    key: Option<&str>,
    now: i64,
) -> Option<&'a Cap> {
    caps.iter().find(|c| {
        grant_holds(c, owner)
            && c.right == right
            && c.target == target
            && c.state == CapState::Open
            && !lapsed(c, now)
            && !spent(c)
            && holder_satisfied(&c.holder, peer, key)
    })
}

/// May this request read the doc? The publish rule the eye writes:
/// no `publish self` grants at all → open (the default). Once the
/// ledger holds any, a satisfied `open` unlapsed unspent one is
/// required, `publish self → public revoked` hides from everyone,
/// `peer:x open` shows to x alone, `key:abc open` to whoever presents
/// `abc`. Rights are orthogonal here: a `write` grant is a blind pen,
/// not sight, a drop box takes your mark without showing the page
/// (Fuchsia's WRITE-without-READ; KeyKOS's deposit-only segment). If
/// the pen should also see, mint a `publish` grant under the same
/// token, two rights, one key, revocable apart.
/// `owner` pins the ledger's issuer, records failing [`grant_holds`]
/// don't count as `publish` grants at all: a forged `publish …
/// revoked` can't seal a page (it's skipped, not honored), and a
/// forged `publish … open` can't unlock one.
/// Does this row take the page out of the open default? A row that
/// doesn't verify still does, forged, or unsigned on a ledger already
/// pinned to an owner (a stamp that failed, or a key since lost), it
/// closes the page rather than falling back to "open to all". Only an
/// unsigned row on an unpinned ledger (never minted under any key) is
/// no grant at all.
fn governs(c: &Cap, owner: Option<&str>) -> bool {
    owner.is_some() || sig_state(c, owner) != SigState::Unsigned
}
/// r[impl caps.enforcement] r[impl caps.rights]
pub fn publish_allows(
    caps: &[Cap],
    owner: Option<&str>,
    peer: &str,
    key: Option<&str>,
    now: i64,
) -> bool {
    let mut any = false;
    for c in caps {
        if c.right != "publish" || c.target != "self" {
            continue;
        }
        any |= governs(c, owner);
        if !grant_holds(c, owner) {
            continue;
        }
        if c.state == CapState::Open
            && !lapsed(c, now)
            && !spent(c)
            && holder_satisfied(&c.holder, peer, key)
        {
            return true;
        }
    }
    !any
}

/// Does the doc have *wire business at all*, an open `publish self`
/// grant exists, or none were ever minted? This is the relay-serve
/// gate: a room host holds the replica and re-checks each reader
/// against `publish_allows`, so `key:`-scoped docs still reach the
/// relay even though the relay itself can't satisfy the grant.
/// `write` counts too, not because it implies sight (it doesn't),
/// but because the relay is the write path's courier: a drop-box page
/// has no readers yet must still reach the host to take `wupd`s.
pub fn publish_any_open(caps: &[Cap], owner: Option<&str>, now: i64) -> bool {
    let mut any = false;
    for c in caps {
        if !matches!(c.right.as_str(), "publish" | "write") || c.target != "self" {
            continue;
        }
        any |= governs(c, owner);
        if !grant_holds(c, owner) {
            continue;
        }
        if c.state == CapState::Open && !lapsed(c, now) && !spent(c) {
            return true;
        }
    }
    !any
}

#[cfg(test)]
mod tests {
    use super::*;

    // The gates' `owner` arg is the ledger's pin. `None` exercises
    // signature verification without a pin. Fixtures are signed
    // (`signed`): the ledger is signed-by-construction, so unsigned
    // records never satisfy.
    fn permits<'a>(
        caps: &'a [Cap],
        right: &str,
        target: &str,
        peer: &str,
        key: Option<&str>,
        now: i64,
    ) -> Option<&'a Cap> {
        super::permits(caps, None, right, target, peer, key, now)
    }
    fn publish_allows(caps: &[Cap], peer: &str, key: Option<&str>, now: i64) -> bool {
        super::publish_allows(caps, None, peer, key, now)
    }
    fn publish_any_open(caps: &[Cap], now: i64) -> bool {
        super::publish_any_open(caps, None, now)
    }
    fn deposit_for<'a>(caps: &'a [Cap], payload_data: &str) -> Option<&'a Cap> {
        super::deposit_for(caps, None, payload_data)
    }

    fn cap(id: &str, right: &str, target: &str, state: CapState) -> Cap {
        signed(Cap {
            id: id.into(),
            right: right.into(),
            target: target.into(),
            holder: "any".into(),
            state,
            until: None,
            uses: None,
            burned: None,
            rev: None,
            iss: None,
            sig: None,
        })
    }

    /// A valid owner stamp on `c`, the mint flow's tail end.
    fn signed(mut c: Cap) -> Cap {
        let (sk, iss) = signer(1);
        c.iss = Some(iss.clone());
        let p = payload(&c, &iss);
        use ed25519_dalek::Signer;
        c.sig = Some(data_encoding::BASE64.encode(&sk.sign(&p).to_bytes()));
        c
    }

    #[test]
    fn next_id_climbs() {
        assert_eq!(next_id(&[]), "c1");
        assert_eq!(
            next_id(&[
                cap("c2", "deposit", "vm:x", CapState::Open),
                cap("c10", "read", "self", CapState::Released),
            ]),
            "c11"
        );
    }

    #[test]
    fn deposit_for_matches_open_target() {
        let caps = vec![
            cap("c1", "deposit", "vm:ab12cd34", CapState::Open),
            cap("c2", "deposit", "vm:ff00ee11", CapState::Revoked),
        ];
        assert_eq!(deposit_for(&caps, "blob:ab12cd34ffff").unwrap().id, "c1");
        assert!(deposit_for(&caps, "blob:ff00ee11aaaa").is_none());
        assert!(deposit_for(&caps, "blob:nonexistent").is_none());
    }

    #[test]
    fn msg_cap_reads_the_tag() {
        assert_eq!(
            msg_cap_id("// msg cap:c3 — hi mom\nvideo x y\n"),
            Some("c3".into())
        );
        assert_eq!(msg_cap_id("// msg — hi mom\n"), None);
        assert_eq!(msg_cap_id("// vm — hello\n"), None);
    }

    #[test]
    fn doc_lifecycle() {
        let (sk, iss) = signer(1);
        let mut page = crate::Page::new().unwrap();
        // mint on record, then stamp, signed-by-construction
        let id = page
            .caps_mint_deposit("blob:aaaa1111bbbb2222", None)
            .unwrap();
        stamp(&mut page, &sk, &iss, &id);
        assert_eq!(id, "c1");
        assert_eq!(page.caps()[0].target, "vm:aaaa1111");
        assert_eq!(page.caps()[0].state, CapState::Open);
        // re-record withdraws the old clip's invite, mints the new
        let id2 = page
            .caps_mint_deposit("blob:ffff99990000", Some("blob:aaaa1111bbbb2222"))
            .unwrap();
        stamp(&mut page, &sk, &iss, &id2);
        assert_eq!(id2, "c2");
        assert_eq!(page.caps()[0].state, CapState::Revoked);
        assert_eq!(page.caps()[1].state, CapState::Open);
        // the reply gate reads the ledger
        assert_eq!(
            deposit_for(&page.caps(), "blob:ffff99990000").unwrap().id,
            "c2"
        );
        assert!(deposit_for(&page.caps(), "blob:aaaa1111bbbb2222").is_none());
        // revoke + unknown ids
        assert!(page.caps_set_state("c2", CapState::Revoked).unwrap());
        assert!(!page.caps_set_state("zzz", CapState::Revoked).unwrap());
        // unrelated grants ride alongside
        let id3 = page.caps_add("sync", "self", "ticket:zz99yy").unwrap();
        stamp(&mut page, &sk, &iss, &id3);
        assert_eq!(page.caps()[2].right, "sync");
        assert_eq!(page.caps()[2].holder, "ticket:zz99yy");
    }

    #[test]
    fn holder_covers_public_and_peers() {
        assert!(holder_covers("any", "abc123"));
        assert!(holder_covers("public", "abc123"));
        assert!(holder_covers("peer:abc123", "abc123"));
        assert!(holder_covers("abc123", "abc123"));
        assert!(!holder_covers("peer:def456", "abc123"));
        assert!(!holder_covers("ticket:zz99yy", "abc123"));
        assert!(!holder_covers("any", ""));
    }

    #[test]
    fn holder_satisfied_bearer_keys() {
        // A `key:` holder ignores identity entirely, possession of
        // the token is the credential, whoever presents it.
        assert!(holder_satisfied("key:s3cret", "", Some("s3cret")));
        assert!(holder_satisfied("key:s3cret", "whoever", Some("s3cret")));
        assert!(!holder_satisfied("key:s3cret", "whoever", Some("wrong")));
        assert!(!holder_satisfied("key:s3cret", "whoever", None));
        assert!(!holder_satisfied("key:", "whoever", Some("")));
        // Other holders don't consult the token at all, a presented
        // key can't widen an identity grant.
        assert!(!holder_satisfied("peer:abc", "def", Some("s3cret")));
        assert!(holder_satisfied("any", "abc", Some("anything")));
    }

    #[test]
    fn permits_needs_an_open_covering_grant() {
        let grants: Vec<Cap> = vec![
            Cap {
                id: "c1".into(),
                right: "read".into(),
                target: "self".into(),
                holder: "peer:abc123".into(),
                state: CapState::Open,
                until: None,
                uses: None,
                burned: None,
                rev: None,
                iss: None,
                sig: None,
            },
            Cap {
                id: "c2".into(),
                right: "read".into(),
                target: "self".into(),
                holder: "any".into(),
                state: CapState::Revoked,
                until: None,
                uses: None,
                burned: None,
                rev: None,
                iss: None,
                sig: None,
            },
            Cap {
                id: "c3".into(),
                right: "read".into(),
                target: "self".into(),
                holder: "key:opensesame".into(),
                state: CapState::Open,
                until: None,
                uses: None,
                burned: None,
                rev: None,
                iss: None,
                sig: None,
            },
        ]
        .into_iter()
        .map(signed)
        .collect();
        assert_eq!(
            permits(&grants, "read", "self", "abc123", None, 0)
                .unwrap()
                .id,
            "c1"
        );
        assert!(permits(&grants, "read", "self", "someoneelse", None, 0).is_none());
        assert!(permits(&grants, "write", "self", "abc123", None, 0).is_none());
        // The bearer key: any requester holding it is c3's holder.
        assert_eq!(
            permits(
                &grants,
                "read",
                "self",
                "someoneelse",
                Some("opensesame"),
                0
            )
            .unwrap()
            .id,
            "c3"
        );
        assert!(permits(&grants, "read", "self", "someoneelse", Some("nope"), 0).is_none());
    }

    #[test]
    fn publish_allows_defaults_open_then_scopes() {
        let cap = |right: &str, holder: &str, state: CapState| {
            signed(Cap {
                id: "cN".into(),
                right: right.into(),
                target: "self".into(),
                holder: holder.into(),
                state,
                until: None,
                uses: None,
                burned: None,
                rev: None,
                iss: None,
                sig: None,
            })
        };
        // No publish grant at all, the eye's default is open.
        assert!(publish_allows(&[], "anyone", None, 0));
        assert!(publish_allows(
            &[cap("deposit", "any", CapState::Open)],
            "anyone",
            None,
            0
        ));
        // public open → everyone; public revoked → nobody.
        assert!(publish_allows(
            &[cap("publish", "public", CapState::Open)],
            "anyone",
            None,
            0
        ));
        assert!(!publish_allows(
            &[cap("publish", "public", CapState::Revoked)],
            "anyone",
            None,
            0
        ));
        // A peer grant alone: that peer sees, others don't.
        let one = vec![cap("publish", "peer:abc", CapState::Open)];
        assert!(publish_allows(&one, "abc", None, 0));
        assert!(!publish_allows(&one, "zzz", None, 0));
        // Scoped grant + public revocation: only the named peer.
        let scoped = vec![
            cap("publish", "peer:abc", CapState::Open),
            cap("publish", "public", CapState::Revoked),
        ];
        assert!(publish_allows(&scoped, "abc", None, 0));
        assert!(!publish_allows(&scoped, "zzz", None, 0));
        // A key grant: whoever presents it reads; revocation of just
        // that grant doesn't touch other open grants.
        let keyed = vec![
            cap("publish", "key:abc123", CapState::Open),
            cap("publish", "public", CapState::Revoked),
        ];
        assert!(!publish_allows(&keyed, "zzz", None, 0));
        assert!(publish_allows(&keyed, "zzz", Some("abc123"), 0));
        let keyed_out = vec![
            cap("publish", "key:abc123", CapState::Revoked),
            cap("publish", "peer:abc", CapState::Open),
            cap("publish", "public", CapState::Revoked),
        ];
        assert!(!publish_allows(&keyed_out, "zzz", Some("abc123"), 0));
        assert!(publish_allows(&keyed_out, "abc", None, 0));
        // A write grant is blind, it does not imply sight: the pen
        // key writes on a page it can't read (the drop box). To give
        // the pen its page back, mint `publish` under the same token.
        let penned = vec![
            cap("write", "key:pen", CapState::Open),
            cap("publish", "public", CapState::Revoked),
        ];
        assert!(!publish_allows(&penned, "zzz", Some("pen"), 0));
        let seeing_pen = vec![
            cap("write", "key:pen", CapState::Open),
            cap("publish", "key:pen", CapState::Open),
            cap("publish", "public", CapState::Revoked),
        ];
        assert!(publish_allows(&seeing_pen, "zzz", Some("pen"), 0));
        assert!(!publish_allows(&seeing_pen, "zzz", None, 0));
        // …and a write grant alone never narrows the default-open page.
        assert!(publish_allows(
            &[cap("write", "key:pen", CapState::Open)],
            "zzz",
            None,
            0
        ));
    }

    #[test]
    fn lapsed_grants_answer_as_revoked() {
        let lease = |until: Option<i64>| {
            signed(Cap {
                id: "c1".into(),
                right: "write".into(),
                target: "self".into(),
                holder: "key:pen".into(),
                state: CapState::Open,
                until,
                uses: None,
                burned: None,
                rev: None,
                iss: None,
                sig: None,
            })
        };
        // Before the deadline the key writes; at/after it, it doesn't,
        // nobody wrote anything; the clock did.
        let caps = vec![lease(Some(1_000))];
        assert!(permits(&caps, "write", "self", "anyone", Some("pen"), 999).is_some());
        assert!(permits(&caps, "write", "self", "anyone", Some("pen"), 1_000).is_none());
        // Sight lapses the same way, lease a `publish` grant on a
        // scoped page and the deadline shuts the door. (A `write`
        // lease never implied sight in the first place.)
        let scoped = vec![
            signed(Cap {
                id: "c2".into(),
                right: "publish".into(),
                target: "self".into(),
                holder: "key:pen".into(),
                state: CapState::Open,
                until: Some(1_000),
                uses: None,
                burned: None,
                rev: None,
                iss: None,
                sig: None,
            }),
            signed(Cap {
                id: "c3".into(),
                right: "publish".into(),
                target: "self".into(),
                holder: "public".into(),
                state: CapState::Revoked,
                until: None,
                uses: None,
                burned: None,
                rev: None,
                iss: None,
                sig: None,
            }),
        ];
        assert!(publish_allows(&scoped, "anyone", Some("pen"), 500));
        assert!(!publish_allows(&scoped, "anyone", Some("pen"), 2_000));
        assert!(!publish_any_open(&scoped, 2_000));
        // A blind write lease keeps the doc servable until it lapses,
        // the relay is the write path's courier even with no readers.
        let dropbox = vec![
            lease(Some(1_000)),
            signed(Cap {
                id: "c4".into(),
                right: "publish".into(),
                target: "self".into(),
                holder: "public".into(),
                state: CapState::Revoked,
                until: None,
                uses: None,
                burned: None,
                rev: None,
                iss: None,
                sig: None,
            }),
        ];
        assert!(publish_any_open(&dropbox, 500));
        assert!(!publish_any_open(&dropbox, 2_000));
        // No `until`, never lapses.
        let open = vec![lease(None)];
        assert!(permits(&open, "write", "self", "anyone", Some("pen"), i64::MAX).is_some());
        // A lapsed *peer* grant expires identically (holder is signed,
        // a changed holder re-stamps).
        let mut p = lease(Some(10));
        p.holder = "peer:x".into();
        let p = signed(p);
        assert!(permits(&[p.clone()], "write", "self", "x", None, 9).is_some());
        assert!(permits(&[p], "write", "self", "x", None, 10).is_none());
    }

    #[test]
    fn spent_grants_answer_as_consumed() {
        let punch = |uses: Option<i64>| {
            signed(Cap {
                id: "c1".into(),
                right: "write".into(),
                target: "self".into(),
                holder: "key:pen".into(),
                state: CapState::Open,
                until: None,
                uses,
                burned: None,
                rev: None,
                iss: None,
                sig: None,
            })
        };
        // One exercise left → admits; empty card → doesn't, even while
        // the record still reads `open` (the decrement arrives first,
        // the `consumed` flip is for display).
        assert!(permits(&[punch(Some(1))], "write", "self", "x", Some("pen"), 0).is_some());
        assert!(permits(&[punch(Some(0))], "write", "self", "x", Some("pen"), 0).is_none());
        // A consumed record is dead regardless of the leftover count.
        let mut dead = punch(Some(3));
        dead.state = CapState::Consumed;
        assert!(permits(&[dead], "write", "self", "x", Some("pen"), 0).is_none());
        // And on a scoped page a spent write grant stops holding the
        // courier open, same as revoke.
        let scoped = vec![
            punch(Some(0)),
            signed(Cap {
                id: "c2".into(),
                right: "publish".into(),
                target: "self".into(),
                holder: "public".into(),
                state: CapState::Revoked,
                until: None,
                uses: None,
                burned: None,
                rev: None,
                iss: None,
                sig: None,
            }),
        ];
        assert!(!publish_allows(&scoped, "x", Some("pen"), 0));
        assert!(!publish_any_open(&scoped, 0));
    }

    #[test]
    fn page_consume_burns_then_closes() {
        let (sk, iss) = signer(1);
        let mut page = crate::Page::new().unwrap();
        let id = page.caps_add("write", "self", "key:pen").unwrap();
        page.caps_set_uses(&id, Some(2)).unwrap();
        stamp(&mut page, &sk, &iss, &id);
        assert!(page
            .caps_permits("write", "self", "x", Some("pen"), 0)
            .is_some());
        assert!(page.caps_consume(&id).unwrap());
        // The spend moves the record's revision; the authority restamps.
        stamp(&mut page, &sk, &iss, &id);
        // `uses` is the minted budget, consumption rides in `burned`.
        assert_eq!(page.caps()[0].uses, Some(2));
        assert_eq!(page.caps()[0].burned, Some(1));
        assert_eq!(uses_left(&page.caps()[0]), Some(1));
        assert_eq!(page.caps()[0].state, CapState::Open);
        assert!(page
            .caps_permits("write", "self", "x", Some("pen"), 0)
            .is_some());
        assert!(page.caps_consume(&id).unwrap());
        assert_eq!(page.caps()[0].burned, Some(2));
        assert_eq!(page.caps()[0].state, CapState::Consumed);
        assert!(page
            .caps_permits("write", "self", "x", Some("pen"), 0)
            .is_none());
        // Standing grants don't consume; unknown ids don't either.
        let id2 = page.caps_add("write", "self", "key:ever").unwrap();
        stamp(&mut page, &sk, &iss, &id2);
        assert!(!page.caps_consume(&id2).unwrap());
        assert!(!page.caps_consume("zzz").unwrap());
    }

    #[test]
    fn publish_any_open_is_the_relay_gate() {
        let cap = |holder: &str, state: CapState| {
            signed(Cap {
                id: "cN".into(),
                right: "publish".into(),
                target: "self".into(),
                holder: holder.into(),
                state,
                until: None,
                uses: None,
                burned: None,
                rev: None,
                iss: None,
                sig: None,
            })
        };
        assert!(publish_any_open(&[], 0));
        assert!(publish_any_open(&[cap("key:abc", CapState::Open)], 0));
        assert!(publish_any_open(&[cap("peer:x", CapState::Open)], 0));
        assert!(!publish_any_open(&[cap("public", CapState::Revoked)], 0));
        assert!(!publish_any_open(&[cap("key:abc", CapState::Revoked)], 0));
        // An open `write` grant means the doc is servable to its
        // holder, the relay lists it locked for everyone else.
        let mut w = cap("key:pen", CapState::Open);
        w.right = "write".into(); // signed field, re-stamp
        let mut w = signed(w);
        assert!(publish_any_open(
            &[w.clone(), cap("public", CapState::Revoked)],
            0
        ));
        w.state = CapState::Revoked;
        assert!(!publish_any_open(&[w, cap("public", CapState::Revoked)], 0));
    }

    // ----- the signed ledger -----

    /// A fixed signing key, `from_bytes` needs no rng, so tests get
    /// deterministic signers. Returns `(key, iss)` where `iss` is the
    /// endpoint-id form (hex pubkey).
    fn signer(seed: u8) -> (ed25519_dalek::SigningKey, String) {
        let sk = ed25519_dalek::SigningKey::from_bytes(&[seed; 32]);
        let iss = data_encoding::HEXLOWER.encode(sk.verifying_key().as_bytes());
        (sk, iss)
    }

    /// `Endpoint.sign` under a test key: sign `page`'s payload for
    /// `id` and stamp it, the whole mint flow.
    fn stamp(page: &mut crate::Page, sk: &ed25519_dalek::SigningKey, iss: &str, id: &str) {
        use ed25519_dalek::Signer;
        let payload = page.caps_sign_payload(id, iss).unwrap();
        let sig = data_encoding::BASE64.encode(&sk.sign(&payload).to_bytes());
        assert!(page.caps_stamp(id, iss, &sig).unwrap());
    }

    #[test]
    fn signed_grants_hold() {
        let (sk, iss) = signer(1);
        let mut page = crate::Page::new().unwrap();
        let id = page.caps_add("read", "self", "peer:alice").unwrap();
        stamp(&mut page, &sk, &iss, &id);
        // The stamp pins the ledger's owner into the doc.
        assert_eq!(page.caps_owner().as_deref(), Some(iss.as_str()));
        let c = &page.caps()[0];
        assert_eq!(c.iss.as_deref(), Some(iss.as_str()));
        assert!(c.sig.is_some());
        assert_eq!(sig_state(c, Some(&iss)), SigState::Valid);
        assert!(page
            .caps_permits("read", "self", "alice", None, 0)
            .is_some());
        assert!(page
            .caps_permits("read", "self", "mallory", None, 0)
            .is_none());
    }

    #[test]
    fn forged_records_never_satisfy() {
        let (_, iss) = signer(1);
        let owner = Some(iss.as_str());
        let good = {
            let (_, _) = signer(1);
            let mut page = crate::Page::new().unwrap();
            let id = page.caps_add("write", "self", "key:pen").unwrap();
            stamp(
                &mut page,
                &ed25519_dalek::SigningKey::from_bytes(&[1; 32]),
                &iss,
                &id,
            );
            page.caps().remove(0)
        };
        assert!(
            super::permits(&[good.clone()], owner, "write", "self", "x", Some("pen"), 0).is_some()
        );
        // Bad signature, same iss, garbage sig.
        let mut bad_sig = good.clone();
        bad_sig.sig = Some(data_encoding::BASE64.encode(&[0u8; 64]));
        assert_eq!(sig_state(&bad_sig, owner), SigState::Forged);
        assert!(super::permits(&[bad_sig], owner, "write", "self", "x", Some("pen"), 0).is_none());
        // Wrong issuer, a valid signature under someone else's key.
        let (other_sk, other_iss) = signer(2);
        let mut wrong_iss = good.clone();
        wrong_iss.iss = Some(other_iss.clone());
        let p = payload(&wrong_iss, &other_iss);
        use ed25519_dalek::Signer;
        wrong_iss.sig = Some(data_encoding::BASE64.encode(&other_sk.sign(&p).to_bytes()));
        assert_eq!(sig_state(&wrong_iss, owner), SigState::Forged);
        assert!(super::permits(
            &[wrong_iss.clone()],
            owner,
            "write",
            "self",
            "x",
            Some("pen"),
            0
        )
        .is_none());
        // The same record is fine on a ledger pinned to *its* owner.
        assert_eq!(sig_state(&wrong_iss, Some(&other_iss)), SigState::Valid);
        // Half-signed, iss without sig (or vice versa) is forged, never unsigned.
        let mut half = good.clone();
        half.sig = None;
        assert_eq!(sig_state(&half, owner), SigState::Forged);
        let mut half2 = good.clone();
        half2.iss = None;
        assert_eq!(sig_state(&half2, owner), SigState::Forged);
        // A tampered signed field, `until` was extended post-mint.
        let mut tampered = good.clone();
        tampered.until = Some(9_999_999);
        assert_eq!(sig_state(&tampered, owner), SigState::Forged);
        // Forged `publish` grants count for *nothing*: on a sealed
        // page a forged `open` can't unlock sight, and a forged
        // `revoked` can't seal an open page (skipped, not honored).
        let mut page = crate::Page::new().unwrap();
        let pid = page.caps_add("publish", "self", "peer:alice").unwrap();
        stamp(
            &mut page,
            &ed25519_dalek::SigningKey::from_bytes(&[1; 32]),
            &iss,
            &pid,
        );
        let sealed = page.caps();
        assert!(!super::publish_allows(&sealed, owner, "mallory", None, 0));
        let mut fake_open = sealed[0].clone();
        fake_open.holder = "any".into(); // the sig no longer covers it
        assert!(!super::publish_allows(
            &[sealed[0].clone(), fake_open],
            owner,
            "mallory",
            None,
            0
        ));
        // A forged row governs: it never opens the page, and it never
        // falls back to the open default either.
        let mut fake_revoked = sealed[0].clone();
        fake_revoked.state = CapState::Revoked;
        fake_revoked.sig = Some(data_encoding::BASE64.encode(&[7u8; 64]));
        assert!(!super::publish_allows(
            &[fake_revoked],
            owner,
            "anyone",
            None,
            0
        ));
    }

    #[test]
    fn stamping_flips_the_ledger_signed() {
        let (sk, iss) = signer(1);
        let mut page = crate::Page::new().unwrap();
        let id = page.caps_add("read", "self", "peer:alice").unwrap();
        // Unstamped is un-minted, the record satisfies nothing yet.
        assert!(page
            .caps_permits("read", "self", "alice", None, 0)
            .is_none());
        assert_eq!(page.caps_unsigned(), vec![id.clone()]);
        stamp(&mut page, &sk, &iss, &id);
        // A grant minted *after* stamping without a stamp of its own
        // fails closed, the ledger is signed-by-construction now.
        let id2 = page.caps_add("read", "self", "peer:bob").unwrap();
        assert!(page.caps_permits("read", "self", "bob", None, 0).is_none());
        assert!(page
            .caps_permits("read", "self", "alice", None, 0)
            .is_some());
        stamp(&mut page, &sk, &iss, &id2);
        assert!(page.caps_permits("read", "self", "bob", None, 0).is_some());
        // Another key can't stamp, the ledger belongs to its owner.
        let (sk2, iss2) = signer(2);
        let payload = page.caps_sign_payload(&id2, &iss2).unwrap();
        use ed25519_dalek::Signer;
        let sig = data_encoding::BASE64.encode(&sk2.sign(&payload).to_bytes());
        assert!(page.caps_stamp(&id2, &iss2, &sig).is_err());
        // And a bad sig under the right issuer is refused, not stored.
        assert!(!page
            .caps_stamp(&id2, &iss, &data_encoding::BASE64.encode(&[0u8; 64]))
            .unwrap());
    }

    #[test]
    fn stamped_records_still_burn_and_revoke() {
        let (sk, iss) = signer(1);
        let mut page = crate::Page::new().unwrap();
        let id = page.caps_add("write", "self", "key:pen").unwrap();
        page.caps_set_uses(&id, Some(2)).unwrap();
        stamp(&mut page, &sk, &iss, &id);
        // A spend is a signed change: it waits on the owner's restamp.
        assert!(page.caps_consume(&id).unwrap());
        assert_eq!(sig_state(&page.caps()[0], Some(&iss)), SigState::Forged);
        stamp(&mut page, &sk, &iss, &id);
        let c = &page.caps()[0];
        assert_eq!(sig_state(c, Some(&iss)), SigState::Valid);
        assert_eq!(uses_left(c), Some(1));
        assert_eq!(c.rev, Some(3)); // mint, set_uses, consume (stamps don't bump
                                    // Revocation closes at once) stamped or not, a revoked row
                                    // never permits.
        page.caps_set_state(&id, CapState::Revoked).unwrap();
        assert!(page
            .caps_permits("write", "self", "x", Some("pen"), 0)
            .is_none());
        stamp(&mut page, &sk, &iss, &id);
        assert_eq!(sig_state(&page.caps()[0], Some(&iss)), SigState::Valid);
        assert!(page
            .caps_permits("write", "self", "x", Some("pen"), 0)
            .is_none());
        // Editing `until` breaks it too, until restamped.
        page.caps_set_until(&id, Some(1234)).unwrap();
        assert_eq!(page.caps_forged(), vec![id.clone()]);
        stamp(&mut page, &sk, &iss, &id);
        assert!(page.caps_forged().is_empty());
    }

    #[test]
    fn iss_accepts_the_local_identity_form() {
        // `ed25519.<base64url-pub>`, secrets.ts's durable identity.
        let (sk, _) = signer(9);
        let iss = format!(
            "ed25519.{}",
            data_encoding::BASE64URL_NOPAD.encode(sk.verifying_key().as_bytes())
        );
        let mut page = crate::Page::new().unwrap();
        let id = page.caps_add("publish", "self", "public").unwrap();
        stamp(&mut page, &sk, &iss, &id);
        assert!(page.caps_publish_allows("anyone", None, 0));
    }

    #[test]
    fn the_canonical_form_is_what_it_says() {
        let c = Cap {
            id: "c1".into(),
            right: "write".into(),
            target: "self".into(),
            holder: "key:pen".into(),
            state: CapState::Open,
            until: Some(1234),
            uses: Some(2),
            burned: Some(1), // legacy record: unsigned, not in the payload
            rev: None,
            iss: Some("ignored-here".into()),
            sig: None,
        };
        // iss comes from the parameter; `state`/`burned` stay out.
        let got = String::from_utf8(payload(&c, "ISSUER")).unwrap();
        assert_eq!(
            got,
            "lit/cap/1\n{\"holder\":\"key:pen\",\"id\":\"c1\",\"iss\":\"ISSUER\",\"right\":\"write\",\"target\":\"self\",\"until\":1234,\"uses\":2}"
        );
        // Same grant, fewer fields → a different document.
        let mut c2 = c.clone();
        c2.until = None;
        assert_ne!(payload(&c2, "ISSUER"), payload(&c, "ISSUER"));
        // A `/2` record signs its state, spend and revision too.
        let mut v2 = c.clone();
        v2.rev = Some(3);
        assert_eq!(
            String::from_utf8(payload(&v2, "ISSUER")).unwrap(),
            "lit/cap/2\n{\"burned\":1,\"holder\":\"key:pen\",\"id\":\"c1\",\"iss\":\"ISSUER\",\"rev\":3,\"right\":\"write\",\"state\":\"open\",\"target\":\"self\",\"until\":1234,\"uses\":2}"
        );
        let mut revoked = v2.clone();
        revoked.state = CapState::Revoked;
        assert_ne!(payload(&revoked, "ISSUER"), payload(&v2, "ISSUER"));
    }

    /// A-5: a replica flipping `revoked` back to `open`, or refilling a
    /// punch card, leaves a row that no longer verifies.
    #[test]
    fn state_and_spend_are_signed() {
        let (sk, iss) = signer(7);
        let mut page = crate::Page::new().unwrap();
        let id = page.caps_add("publish", "self", "public").unwrap();
        stamp(&mut page, &sk, &iss, &id);
        assert!(page.caps_publish_allows("anyone", None, 0));
        // The owner revokes and restamps: closed, and still attested.
        page.caps_set_state(&id, CapState::Revoked).unwrap();
        stamp(&mut page, &sk, &iss, &id);
        assert!(!page.caps_publish_allows("anyone", None, 0));
        assert!(page.caps_forged().is_empty());
        // A member writes it back to open without the key: forged, and
        // a forged publish row still governs, the page stays closed.
        let list = page.caps_list();
        let Some(ValueOrContainer::Container(loro::Container::Map(m))) = list.get(0) else {
            panic!()
        };
        m.insert("state", "open").unwrap();
        assert!(!page.caps_publish_allows("anyone", None, 0));
        assert_eq!(page.caps_forged(), vec![id.clone()]);

        // Punch card: a spend moves the revision; zeroing `burned`
        // without the owner's key breaks the stamp.
        let card = page.caps_add("write", "self", "key:pen").unwrap();
        page.caps_set_uses(&card, Some(1)).unwrap();
        stamp(&mut page, &sk, &iss, &card);
        assert!(page.caps_consume(&card).unwrap());
        stamp(&mut page, &sk, &iss, &card);
        let list = page.caps_list();
        let Some(ValueOrContainer::Container(loro::Container::Map(m))) = list.get(1) else {
            panic!()
        };
        m.insert("burned", 0i64).unwrap();
        m.insert("state", "open").unwrap();
        assert!(page.caps_forged().contains(&card));
    }

    /// A-4: no verifiable publish row is not "open to all" when rows
    /// exist, an unsigned or forged publish row keeps the page closed.
    #[test]
    fn an_unverifiable_publish_row_closes() {
        let (sk, iss) = signer(3);
        let mut page = crate::Page::new().unwrap();
        // Pin the ledger with some other grant, then a publish row whose
        // stamp never landed (the key it would sign under is lost).
        let dep = page.caps_add("deposit", "vm:x", "any").unwrap();
        stamp(&mut page, &sk, &iss, &dep);
        page.caps_add("publish", "self", "public").unwrap();
        assert!(!page.caps_publish_allows("anyone", None, 0));
        assert!(!page.caps_publish_any_open(0));
        // A forged row closes an unpinned ledger too.
        let mut loose = crate::Page::new().unwrap();
        let id = loose.caps_add("publish", "self", "public").unwrap();
        stamp(&mut loose, &sk, &iss, &id);
        loose.caps_set_state(&id, CapState::Open).unwrap(); // rev moves, stamp stale
        assert!(!loose.caps_publish_allows("anyone", None, 0));
        // No publish row at all, or only never-minted rows on an
        // unpinned ledger: the eye's default stays open.
        let empty = crate::Page::new().unwrap();
        assert!(empty.caps_publish_allows("anyone", None, 0));
        let mut draft = crate::Page::new().unwrap();
        draft.caps_add("publish", "self", "peer:abc").unwrap();
        assert!(draft.caps_publish_allows("anyone", None, 0));
    }

    // The concept page `parts/concept-caps` runs a Nina model of this
    // gate (host/web/lessons/caps-kit.mimas). This test builds the
    // page's demo ledger with real owner stamps and asks the real
    // `permits` the page's questions; the page's checks pin the same
    // answers. Hours on the page are hours of unix ms here.
    #[test]
    fn concept_page_ledger_answers_like_the_page() {
        let (_, owner) = signer(1);
        let h = 3_600_000i64;
        let grant = |id: &str, right: &str, target: &str, holder: &str| Cap {
            id: id.into(),
            right: right.into(),
            target: target.into(),
            holder: holder.into(),
            state: CapState::Open,
            until: None,
            uses: None,
            burned: None,
            rev: Some(1),
            iss: None,
            sig: None,
        };
        let ledger = |burned: i64| {
            let c1 = signed(grant("c1", "read", "page:garden", "peer:ana"));
            // spend: `burned` and `rev` are signed on a /2 record, the
            // owner restamps each use
            let c2 = signed(Cap { uses: Some(3), burned: Some(burned), rev: Some(1 + burned), ..grant("c2", "write", "page:garden", "key:tulip") });
            // revoked and restamped at rev 2, then flipped back to open
            // by someone without the owner's key
            let c5 = Cap { state: CapState::Open, ..signed(Cap { state: CapState::Revoked, rev: Some(2), ..grant("c5", "write", "page:garden", "peer:bob") }) };
            let c4 = signed(Cap { until: Some(2 * h), ..grant("c4", "deposit", "vm:9f3a", "any") });
            vec![c1, c2, c5, c4]
        };
        let ask = |burned: i64, right: &str, target: &str, peer: &str, key: Option<&str>, hour: i64| {
            super::permits(&ledger(burned), Some(&owner), right, target, peer, key, hour * h).map(|c| c.id.clone())
        };
        assert_eq!(ask(0, "read", "page:garden", "ana", None, 0).as_deref(), Some("c1"));
        assert_eq!(sig_state(&ledger(0)[2], Some(&owner)), SigState::Forged);
        assert_eq!(ask(0, "write", "page:garden", "bob", None, 0), None);
        assert_eq!(ask(2, "write", "page:garden", "", Some("tulip"), 0).as_deref(), Some("c2"));
        assert_eq!(ask(3, "write", "page:garden", "", Some("tulip"), 0), None);
        assert_eq!(ask(0, "deposit", "vm:9f3a", "carl", None, 1).as_deref(), Some("c4"));
        assert_eq!(ask(0, "deposit", "vm:9f3a", "carl", None, 2), None);
        assert_eq!(ask(0, "read", "page:garden", "", None, 0), None);
    }
}
