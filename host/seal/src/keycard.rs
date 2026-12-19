//! Keycards: scoped agent keys in the macaroon shape, verified here.
//!
//! The Keycard Minting Bench (`host/web/memex/keycards.lina`), `tools/memex
//! key` and pages (`host/web/lessons/keycards-kit.lina`) mint these. This
//! module is the Rust verifier that a keeper, a serving replica or
//! `literate-sqlite-repo` runs before it honours a request. All three
//! implementations share one wire form and one containment algebra, and
//! `keycard_fixtures.txt` holds tokens the Lina engine minted, so a drift
//! between them fails a test.
//!
//! Wire form:
//!
//! ```text
//! vcap_1.<b64url block 0>[.<b64url block i>...].<tag hex>
//! ```
//!
//! `tag0 = HMAC-SHA-256(root secret, "vcap/1/root." + seg0)` and
//! `tagi = HMAC-SHA-256(tag(i-1) as hex text, "vcap/1/block." + segi)`.
//! The HMAC key is the UTF-8 text of the secret (and of the previous tag's
//! hex), which is what Lina's `std::crypto::hmac_sha256` takes.
//!
//! How this relates to [`crate::cap`]: `lit/cap/1/ed25519` is the
//! public-key chain for device-to-device grants. Keycards are the
//! account owner's agent keys, minted by Lina code that has HMAC but no
//! Ed25519, and verified by the same owner that holds the root secret.
//! The algebra is the same idea: every block is a meet, so no block can
//! widen the chain. Here each block is a whole grant and [`widens`]
//! refuses a block that is wider than the block before it, so a holder
//! who appends a wider block by hand (they have the tag) still fails.
//!
//! Block payload: `k=v` pairs joined by `;` in a fixed order. Free text
//! (`label`, `guard`) is hex, so it cannot collide with the framing. The
//! signed bytes are the base64url segments themselves; nothing is
//! re-serialised before checking.

use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::collections::BTreeSet;

pub const PREFIX: &str = "vcap_1";
const TTLS: [&str; 5] = ["2h", "24h", "7d", "1mo", "never"];

/// A keycard error, in words a person can act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeycardError(pub String);

impl std::fmt::Display for KeycardError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for KeycardError {}

fn err<T>(msg: impl Into<String>) -> Result<T, KeycardError> {
    Err(KeycardError(msg.into()))
}

/// One block of a keycard chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub id: String,
    pub parent: String,
    pub label: String,
    /// `all`, `shelf:<p>[,<p>]`, `page:<path>`, `sqlite:<db>:<t>[,<t>]`,
    /// `agent:<id|*>`, `harness:<claude|codex|antigravity|devin|acp|*>`,
    /// or `worktree:<repo>:<branch>`.
    pub scope: String,
    /// Canonical, comma separated, from `read`, `append`, `edit`,
    /// `agent.read`, `agent.approve`, `agent.steer`, `agent.spawn`, `agent.bypass`.
    pub powers: String,
    pub delegate: bool,
    pub ttl: String,
    /// Unix ms; 0 means it does not expire.
    pub exp: u64,
    /// Canonical, comma separated, from `net`, `inference`; empty is pure.
    pub fx: String,
    /// Inference cap in cents.
    pub budget: u64,
    /// Lina source of an optional pure guard.
    pub guard: String,
    pub iat: u64,
}

/// A parsed keycard.
#[derive(Debug, Clone)]
pub struct Keycard {
    pub chain: Vec<Grant>,
    segs: Vec<String>,
    tag: String,
}

impl Keycard {
    /// The grant the keycard carries now: its last block.
    pub fn effective(&self) -> &Grant {
        self.chain.last().expect("a parsed keycard has a block")
    }

    /// Every id in the chain, root first.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.chain.iter().map(|g| g.id.as_str())
    }
}

fn list(s: &str) -> Vec<&str> {
    s.split(',').map(str::trim).filter(|t| !t.is_empty()).collect()
}

fn hmac_hex(key: &str, msg: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(key.as_bytes()).expect("hmac takes any key");
    mac.update(msg.as_bytes());
    crate::hex_lower(&mac.finalize().into_bytes())
}

fn ct_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn root_tag(secret: &str, seg: &str) -> String {
    hmac_hex(secret, &format!("vcap/1/root.{seg}"))
}

fn block_tag(prev: &str, seg: &str) -> String {
    hmac_hex(prev, &format!("vcap/1/block.{seg}"))
}

fn ttl_rank(ttl: &str) -> usize {
    TTLS.iter().position(|t| *t == ttl).unwrap_or(TTLS.len())
}

fn scope_kind(scope: &str) -> &str {
    if scope == "all" {
        "all"
    } else {
        scope.split(':').next().unwrap_or("")
    }
}

fn scope_body(scope: &str) -> &str {
    let k = scope_kind(scope);
    if k == "all" {
        ""
    } else {
        scope.get(k.len() + 1..).unwrap_or("")
    }
}

fn name_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && !s.contains([';', '=', ',', ' ', '\t', '\n'])
}

fn check_scope(scope: &str) -> Result<(), KeycardError> {
    let body = scope_body(scope);
    match scope_kind(scope) {
        "all" => Ok(()),
        "shelf" => {
            let pats = list(body);
            if pats.is_empty() {
                return err("shelf scope needs at least one shelf name or pattern");
            }
            for p in pats {
                if !name_ok(p) || (p.contains('*') && !p.ends_with('*')) || p.contains(':') {
                    return err(format!("bad shelf pattern '{p}'"));
                }
            }
            Ok(())
        }
        "page" if name_ok(body) && !body.contains(['*', ':']) => Ok(()),
        "sqlite" => {
            let parts: Vec<&str> = body.split(':').collect();
            if parts.len() != 2 || !name_ok(parts[0]) {
                return err(format!("bad sqlite scope '{scope}'"));
            }
            let ts = list(parts[1]);
            if ts.is_empty() || ts.iter().any(|t| !name_ok(t) || (t.contains('*') && *t != "*")) {
                return err(format!("bad sqlite tables in '{scope}'"));
            }
            Ok(())
        }
        "agent" => {
            if body == "*" || (name_ok(body) && !body.contains(['*', ':'])) {
                Ok(())
            } else {
                err(format!("bad agent scope '{scope}'"))
            }
        }
        "harness" => {
            if matches!(
                body,
                "*" | "claude" | "codex" | "antigravity" | "devin" | "acp"
            ) {
                Ok(())
            } else {
                err(format!("bad harness scope '{scope}'"))
            }
        }
        "worktree" => {
            let parts: Vec<&str> = body.split(':').collect();
            if parts.len() != 2 || !name_ok(parts[0]) || parts[0].contains('*') {
                return err(format!("bad worktree scope '{scope}'"));
            }
            let branch = parts[1];
            if !name_ok(branch) || (branch.contains('*') && !branch.ends_with('*')) {
                return err(format!("bad worktree branch pattern '{scope}'"));
            }
            Ok(())
        }
        _ => err(format!("bad scope '{scope}'")),
    }
}

/// Does shelf pattern `p` cover the path `x` (a shelf or `shelf/page`)?
pub fn pat_covers_path(p: &str, x: &str) -> bool {
    match p.strip_suffix('*') {
        Some(prefix) => x.starts_with(prefix),
        None => x == p || x.starts_with(&format!("{p}/")),
    }
}

fn pat_covers_pat(p: &str, q: &str) -> bool {
    match (p.strip_suffix('*'), q.strip_suffix('*')) {
        (Some(pp), Some(qp)) => qp.starts_with(pp),
        (None, Some(_)) => false,
        _ => pat_covers_path(p, q),
    }
}

/// Why `child` opens more than `parent`, if it does.
pub fn scope_widens(parent: &str, child: &str) -> Option<String> {
    let (pk, ck) = (scope_kind(parent), scope_kind(child));
    let (pb, cb) = (scope_body(parent), scope_body(child));
    let no = || Some(format!("scope widens: {parent} does not cover {child}"));
    match (pk, ck) {
        ("all", _) => None,
        (_, "all") => no(),
        ("shelf", "shelf") => {
            let ps = list(pb);
            list(cb)
                .into_iter()
                .find(|q| !ps.iter().any(|p| pat_covers_pat(p, q)))
                .map(|q| format!("scope widens: {parent} does not cover shelf {q}"))
        }
        ("shelf", "page") => {
            if list(pb).iter().any(|p| pat_covers_path(p, cb)) {
                None
            } else {
                no()
            }
        }
        ("page", "page") if pb == cb => None,
        ("sqlite", "sqlite") => {
            let (pdb, pts) = pb.split_once(':').unwrap_or((pb, ""));
            let (cdb, cts) = cb.split_once(':').unwrap_or((cb, ""));
            if pdb != cdb {
                return Some(format!("scope widens: database {cdb} is not {pdb}"));
            }
            let pt = list(pts);
            if pt.contains(&"*") {
                return None;
            }
            list(cts)
                .into_iter()
                .find(|t| !pt.contains(t))
                .map(|t| format!("scope widens: table {t} is not in {pts}"))
        }
        ("agent", "agent") => {
            if pb == "*" || pb == cb {
                None
            } else {
                no()
            }
        }
        ("harness", "harness") => {
            if pb == "*" || pb == cb {
                None
            } else {
                no()
            }
        }
        ("worktree", "worktree") => {
            let (prepo, pbranch) = pb.split_once(':').unwrap_or((pb, ""));
            let (crepo, cbranch) = cb.split_once(':').unwrap_or((cb, ""));
            if prepo != crepo {
                return Some(format!("scope widens: repo {crepo} is not {prepo}"));
            }
            if pat_covers_pat(pbranch, cbranch) {
                None
            } else {
                Some(format!("scope widens: branch {pbranch} does not cover {cbranch}"))
            }
        }
        _ => no(),
    }
}

const AGENT_POWERS: [&str; 5] = [
    "agent.read",
    "agent.approve",
    "agent.steer",
    "agent.spawn",
    "agent.bypass",
];

fn norm_powers(raw: &str) -> Result<String, KeycardError> {
    let ps = list(raw);
    if let Some(p) = ps
        .iter()
        .find(|p| !matches!(**p, "read" | "append" | "edit") && !AGENT_POWERS.contains(p))
    {
        return err(format!(
            "power must be read, append, edit, or agent.{{read,approve,steer,spawn,bypass}} (got '{p}')"
        ));
    }
    let mut out = Vec::new();
    if ps.contains(&"read") || ps.contains(&"edit") {
        out.push("read");
    }
    if ps.contains(&"append") {
        out.push("append");
    }
    if ps.contains(&"edit") {
        out.push("edit");
    }
    // Agent powers are strictly explicit: `agent.bypass` is never implied by `agent.steer`.
    for ap in AGENT_POWERS {
        if ps.contains(&ap) {
            out.push(ap);
        }
    }
    Ok(out.join(","))
}

/// Signed as one effect so legacy grants remain byte identical.
// r[impl x402.cap]
pub struct Pay<'a> {
    pub limit: u64,
    pub total: u64,
    pub networks: Vec<&'a str>,
    pub assets: Vec<&'a str>,
}

impl<'a> Pay<'a> {
    pub fn read(fx: &'a str) -> Option<Self> {
        let mut entries = fx.split(',').filter(|p| p.starts_with("pay/"));
        let fields = entries.next()?.split('/').collect::<Vec<_>>();
        let [_, limit, total, nets, assets] = fields.as_slice() else { return None };
        let decimal = |s: &str| {
            let n = s.parse::<u64>().ok()?;
            (n > 0 && s.len() <= 15 && n.to_string() == s).then_some(n)
        };
        let p = Self { limit: decimal(limit)?, total: decimal(total)?,
            networks: nets.split('|').collect(), assets: assets.split('|').collect() };
        if entries.next().is_some() || p.limit > p.total
            || p.networks.iter().any(|n| n.strip_prefix("eip155:").and_then(decimal).is_none())
            || p.assets.iter().any(|a| a.len() != 42 || !a.starts_with("0x")
                || !a[2..].bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
        { return None }
        Some(p)
    }

    fn covers(&self, other: &Pay<'_>) -> bool {
        self.limit >= other.limit && self.total >= other.total
            && other.networks.iter().all(|n| self.networks.contains(n))
            && other.assets.iter().all(|a| self.assets.contains(a))
    }
}

fn norm_fx(raw: &str) -> Result<String, KeycardError> {
    let ps = list(raw);
    if let Some(p) = ps.iter().find(|p| !p.starts_with("pay/") && !matches!(**p, "pure" | "net" | "inference")) {
        return err(format!("effect must be pure, net or inference (got '{p}')"));
    }
    let mut out = Vec::new();
    if ps.contains(&"net") {
        out.push("net");
    }
    if ps.contains(&"inference") {
        out.push("inference");
    }
    if let Some(pay) = ps.iter().find(|f| f.starts_with("pay/")) {
        if Pay::read(raw).is_none() { return err("invalid +Pay limits"); }
        out.push(*pay);
    }
    Ok(out.join(","))
}

/// Validate a grant the way `kc_grant_check` does. A block that is not
/// already canonical is refused: the minters only write canonical blocks.
pub fn check_grant(g: &Grant) -> Result<(), KeycardError> {
    check_scope(&g.scope)?;
    let powers = norm_powers(&g.powers)?;
    if powers.is_empty() {
        return err("a key needs at least one power");
    }
    if powers != g.powers {
        return err("powers are not canonical");
    }
    // r[impl admin.keycard-scope]
    // A sqlite key may carry append or edit: a server's own tables take
    // writes. A read-only mount refuses them, whatever the key says.
    let fx = norm_fx(&g.fx)?;
    if fx != g.fx {
        return err("effects are not canonical");
    }
    if ttl_rank(&g.ttl) == TTLS.len() {
        return err(format!("bad expiry '{}'", g.ttl));
    }
    let inference = list(&fx).contains(&"inference");
    if inference && g.budget == 0 {
        return err("+inference needs a spend cap above $0.00");
    }
    if !inference && g.budget != 0 {
        return err("a spend cap without +inference");
    }
    if !g.guard.is_empty() && !g.guard.contains("fn guard(") {
        return err("a guard defines fn guard(req: Req) -> bool");
    }
    Ok(())
}

fn money(cents: u64) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}

/// Every way `child` is wider than `parent`; empty means it fits.
pub fn widens(parent: &Grant, child: &Grant) -> Vec<String> {
    let mut out = Vec::new();
    if !parent.delegate {
        out.push("re-sharing is off on the parent key: it cannot be shrunk and passed on".into());
    }
    if let Some(s) = scope_widens(&parent.scope, &child.scope) {
        out.push(s);
    }
    let pp = list(&parent.powers);
    for p in list(&child.powers) {
        if !pp.contains(&p) {
            out.push(format!("power widens: {p} is not granted by the parent ({})", parent.powers));
        }
    }
    if (parent.exp != 0 && (child.exp == 0 || child.exp > parent.exp))
        || ttl_rank(&child.ttl) > ttl_rank(&parent.ttl)
    {
        out.push(format!("expiry widens: {} outlives the parent ({})", child.ttl, parent.ttl));
    }
    let pf = list(&parent.fx);
    let cf = list(&child.fx);
    for f in &cf {
        if f.starts_with("pay/") {
            if !Pay::read(&parent.fx).zip(Pay::read(&child.fx)).is_some_and(|(p,c)| p.covers(&c)) {
                out.push("+Pay widens".into());
            }
        } else if !pf.contains(f) {
            out.push(format!("effects widen: +{f} is not granted by the parent"));
        }
    }
    if pf.contains(&"inference") && cf.contains(&"inference") && child.budget > parent.budget {
        out.push(format!(
            "inference cap widens: {} is more than {}",
            money(child.budget),
            money(parent.budget)
        ));
    }
    out
}

fn hex(s: &str) -> String {
    crate::hex_lower(s.as_bytes())
}

fn unhex(s: &str) -> Result<String, KeycardError> {
    let bytes = data_encoding::HEXLOWER_PERMISSIVE
        .decode(s.as_bytes())
        .map_err(|_| KeycardError("keycard text field is not hex".into()))?;
    String::from_utf8(bytes).map_err(|_| KeycardError("keycard text field is not UTF-8".into()))
}

/// The signed block text, byte for byte what `kc_payload` writes.
pub fn payload(g: &Grant) -> String {
    let parent = if g.parent.is_empty() { "-" } else { &g.parent };
    format!(
        "v=1;id={};parent={parent};label={};scope={};powers={};delegate={};ttl={};exp={};fx={};budget={};guard={};iat={}",
        g.id,
        hex(&g.label),
        g.scope,
        g.powers,
        if g.delegate { "1" } else { "0" },
        g.ttl,
        g.exp,
        g.fx,
        g.budget,
        hex(&g.guard),
        g.iat
    )
}

const FIELDS: [&str; 13] = [
    "v", "id", "parent", "label", "scope", "powers", "delegate", "ttl", "exp", "fx", "budget",
    "guard", "iat",
];

/// Parse one block. Fields must come in the fixed order, so one block
/// has exactly one encoding.
pub fn parse_payload(p: &str) -> Result<Grant, KeycardError> {
    let mut vals = Vec::with_capacity(FIELDS.len());
    let kvs: Vec<&str> = p.split(';').collect();
    if kvs.len() != FIELDS.len() {
        return err("keycard block has the wrong number of fields");
    }
    for (kv, want) in kvs.iter().zip(FIELDS) {
        match kv.split_once('=') {
            Some((k, v)) if k == want && !v.contains('=') => vals.push(v),
            _ => return err(format!("keycard block field '{want}' is missing or out of order")),
        }
    }
    if vals[0] != "1" {
        return err("unknown keycard version");
    }
    let num = |i: usize| -> Result<u64, KeycardError> {
        vals[i].parse().map_err(|_| KeycardError(format!("keycard field {} is not a number", FIELDS[i])))
    };
    let delegate = match vals[6] {
        "1" => true,
        "0" => false,
        _ => return err("keycard field delegate is not 0 or 1"),
    };
    Ok(Grant {
        id: vals[1].into(),
        parent: if vals[2] == "-" { String::new() } else { vals[2].into() },
        label: unhex(vals[3])?,
        scope: vals[4].into(),
        powers: vals[5].into(),
        delegate,
        ttl: vals[7].into(),
        exp: num(8)?,
        fx: vals[9].into(),
        budget: num(10)?,
        guard: unhex(vals[11])?,
        iat: num(12)?,
    })
}

/// Parse a token without checking its tag.
pub fn parse(token: &str) -> Result<Keycard, KeycardError> {
    let parts: Vec<&str> = token.trim().split('.').collect();
    if parts.len() < 3 || parts[0] != PREFIX {
        return err("not a keycard: it starts with vcap_1.");
    }
    if parts.len() > 2 + 64 {
        return err("keycard chain is longer than 64 blocks");
    }
    let mut chain = Vec::new();
    let mut segs = Vec::new();
    for seg in &parts[1..parts.len() - 1] {
        let raw = crate::unb64u(seg).map_err(|_| KeycardError("keycard block is not base64url".into()))?;
        let text = String::from_utf8(raw).map_err(|_| KeycardError("keycard block is not UTF-8".into()))?;
        chain.push(parse_payload(&text)?);
        segs.push(seg.to_string());
    }
    Ok(Keycard { chain, segs, tag: parts[parts.len() - 1].to_string() })
}

fn token(segs: &[String], tag: &str) -> String {
    format!("{PREFIX}.{}.{tag}", segs.join("."))
}

/// Mint a root keycard for `g` (which must already carry its id, iat
/// and absolute expiry).
pub fn mint(secret: &str, g: &Grant) -> Result<String, KeycardError> {
    check_grant(g)?;
    if !g.parent.is_empty() {
        return err("a root keycard has no parent");
    }
    let seg = crate::b64u(payload(g).as_bytes());
    let tag = root_tag(secret, &seg);
    Ok(token(&[seg], &tag))
}

/// Append `child` offline with only the token, refusing any widening.
pub fn shrink(tok: &str, child: &Grant) -> Result<String, KeycardError> {
    let k = parse(tok)?;
    check_grant(child)?;
    let why = widens(k.effective(), child);
    if !why.is_empty() {
        return err(format!("refused, the child would be wider: {}", why.join("; ")));
    }
    append_unchecked(&k, child)
}

/// Append a block without the containment check: what a hostile holder
/// can do with the tag they hold. [`verify`] must still refuse a wider
/// block; the tests use this to prove it.
pub fn append_unchecked(k: &Keycard, child: &Grant) -> Result<String, KeycardError> {
    let seg = crate::b64u(payload(child).as_bytes());
    let tag = block_tag(&k.tag, &seg);
    let mut segs = k.segs.clone();
    segs.push(seg);
    Ok(token(&segs, &tag))
}

/// Verify a keycard against the root secret, the revoked ids and the
/// clock. On success the chain is authentic, each block fits inside the
/// block before it, nothing in it is revoked and nothing has expired.
pub fn verify(
    tok: &str,
    secret: &str,
    revoked: &BTreeSet<String>,
    now_ms: u64,
) -> Result<Keycard, KeycardError> {
    let k = parse(tok)?;
    let mut tag = root_tag(secret, &k.segs[0]);
    for seg in &k.segs[1..] {
        tag = block_tag(&tag, seg);
    }
    if !ct_eq(&tag, &k.tag) {
        return err("bad signature: this keycard was not minted by this account, or was altered");
    }
    for (i, g) in k.chain.iter().enumerate() {
        check_grant(g)?;
        if revoked.contains(&g.id) {
            return err(format!("revoked: key {}", g.id));
        }
        if i > 0 {
            let prev = &k.chain[i - 1];
            if g.parent != prev.id {
                return err(format!("block {i} does not name its parent {}", prev.id));
            }
            let why = widens(prev, g);
            if !why.is_empty() {
                return err(format!("block {i} widens its parent: {}", why.join("; ")));
            }
        }
        if g.exp != 0 && now_ms >= g.exp {
            return err(format!("expired: key {}", g.id));
        }
    }
    Ok(k)
}

fn allows_one(g: &Grant, action: &str, target: &str) -> bool {
    if !list(&g.powers).contains(&action) {
        return false;
    }
    let (k, body) = (scope_kind(&g.scope), scope_body(&g.scope));
    if let Some(rest) = target.strip_prefix("sqlite:") {
        let Some((db, table)) = rest.split_once(':') else {
            return false;
        };
        return match k {
            "all" => action == "read",
            "sqlite" => {
                let (gdb, ts) = body.split_once(':').unwrap_or((body, ""));
                let ts = list(ts);
                gdb == db && (ts.contains(&"*") || ts.contains(&table))
            }
            _ => false,
        };
    }
    if let Some(agent_id) = target.strip_prefix("agent:") {
        return match k {
            "all" => true,
            "agent" => body == "*" || body == agent_id,
            _ => false,
        };
    }
    if let Some(harness) = target.strip_prefix("harness:") {
        return match k {
            "all" => true,
            "harness" => body == "*" || body == harness,
            _ => false,
        };
    }
    if let Some(rest) = target.strip_prefix("worktree:") {
        let Some((repo, branch)) = rest.split_once(':') else {
            return false;
        };
        return match k {
            "all" => true,
            "worktree" => {
                let (grepo, gbranch) = body.split_once(':').unwrap_or((body, ""));
                grepo == repo && pat_covers_path(gbranch, branch)
            }
            _ => false,
        };
    }
    match k {
        "all" => true,
        "shelf" => list(body).iter().any(|p| pat_covers_path(p, target)),
        "page" => target == body,
        _ => false,
    }
}

/// May the keycard do `action` (`read`, `append`, `edit`) at `target`
/// (`shelf/page` or `sqlite:<db>:<table>`)? Every block must allow it.
/// A keycard with a guard needs a Lina evaluator as well; this check
/// covers the scope and powers only, see [`Keycard::guards`].
pub fn allows(k: &Keycard, action: &str, target: &str) -> bool {
    k.chain.iter().all(|g| allows_one(g, action, target))
}

impl Keycard {
    /// Guards anywhere in the chain. A verifier that cannot run Lina must
    /// refuse a keycard whose guard list is not empty.
    pub fn guards(&self) -> Vec<&str> {
        self.chain.iter().map(|g| g.guard.as_str()).filter(|g| !g.is_empty()).collect()
    }

    /// For a `sqlite:<db>:<tables>` (or `all`) keycard, the tables it may
    /// read in `db`, lowercased: `None` means every table the mount
    /// allows. `Err` when the keycard does not open `db` for reading.
    pub fn sqlite_tables(&self, db: &str) -> Result<Option<BTreeSet<String>>, KeycardError> {
        let mut out: Option<BTreeSet<String>> = None;
        for g in &self.chain {
            if !list(&g.powers).contains(&"read") {
                return err("keycard does not grant read");
            }
            let (k, body) = (scope_kind(&g.scope), scope_body(&g.scope));
            match k {
                "all" => {}
                "sqlite" => {
                    let (gdb, ts) = body.split_once(':').unwrap_or((body, ""));
                    if gdb != db {
                        return err(format!("keycard opens database {gdb}, not {db}"));
                    }
                    let ts = list(ts);
                    if !ts.contains(&"*") {
                        let set: BTreeSet<String> = ts.iter().map(|t| t.to_ascii_lowercase()).collect();
                        out = Some(match out {
                            Some(prev) => prev.intersection(&set).cloned().collect(),
                            None => set,
                        });
                    }
                }
                _ => return err(format!("keycard scope {} does not open a database", g.scope)),
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "fixture-root-secret";
    const NOW: u64 = 1_765_400_000_000;

    fn fixture(name: &str) -> String {
        include_str!("keycard_fixtures.txt")
            .lines()
            .find_map(|l| l.strip_prefix(&format!("{name}=")))
            .unwrap_or_else(|| panic!("no fixture {name}"))
            .to_string()
    }

    fn none() -> BTreeSet<String> {
        BTreeSet::new()
    }

    fn grant(id: &str, parent: &str, scope: &str, powers: &str, delegate: bool, ttl: &str, exp: u64) -> Grant {
        Grant {
            id: id.into(),
            parent: parent.into(),
            label: "test".into(),
            scope: scope.into(),
            powers: powers.into(),
            delegate,
            ttl: ttl.into(),
            exp,
            fx: String::new(),
            budget: 0,
            guard: String::new(),
            iat: NOW,
        }
    }

    // The Lina engine minted these; the Rust verifier must agree on the
    // tag, the parse, and the containment of every block.
    #[test]
    fn lina_minted_chain_verifies() {
        for name in ["FULL", "GLOB", "PAGE", "SQL2", "SQL1"] {
            let k = verify(&fixture(name), SECRET, &none(), NOW + 1).unwrap_or_else(|e| panic!("{name}: {e}"));
            check_grant(k.effective()).unwrap();
        }
        let page = verify(&fixture("PAGE"), SECRET, &none(), NOW).unwrap();
        assert_eq!(page.chain.len(), 3);
        assert_eq!(page.chain[0].scope, "all");
        assert_eq!(page.chain[1].scope, "shelf:work/*");
        assert_eq!(page.effective().scope, "page:work/q4/plan");
        assert_eq!(page.chain[0].label, "Trusted agent — full access");
    }

    #[test]
    fn payload_round_trips_byte_for_byte() {
        let k = parse(&fixture("PAGE")).unwrap();
        for (g, seg) in k.chain.iter().zip(&k.segs) {
            assert_eq!(crate::b64u(payload(g).as_bytes()), *seg);
        }
    }

    #[test]
    fn wrong_secret_and_tampering_fail() {
        assert!(verify(&fixture("FULL"), "another-secret", &none(), NOW).is_err());
        let t = fixture("GLOB");
        let mut parts: Vec<&str> = t.split('.').collect();
        // drop the middle block: the tag no longer matches
        parts.remove(2);
        assert!(verify(&parts.join("."), SECRET, &none(), NOW).is_err());
    }

    #[test]
    fn scope_containment_all_glob_shelf_page() {
        assert_eq!(scope_widens("all", "shelf:work/*"), None);
        assert_eq!(scope_widens("shelf:work/*", "shelf:work/q4"), None);
        assert_eq!(scope_widens("shelf:work/q4", "page:work/q4/plan"), None);
        assert_eq!(scope_widens("shelf:work/*", "page:work/q4/plan"), None);
        assert_eq!(scope_widens("shelf:cs101/*,agent-sandbox", "shelf:cs101/hw1,agent-sandbox"), None);
        assert!(scope_widens("shelf:work/q4", "shelf:work/*").is_some());
        assert!(scope_widens("shelf:work/*", "shelf:home").is_some());
        assert!(scope_widens("shelf:work/*", "all").is_some());
        assert!(scope_widens("page:work/q4/plan", "page:work/q4/other").is_some());
        assert!(scope_widens("page:work/q4/plan", "shelf:work/q4").is_some());
    }

    #[test]
    fn sqlite_table_containment() {
        assert_eq!(scope_widens("sqlite:db:*", "sqlite:db:orders,customers"), None);
        assert_eq!(scope_widens("sqlite:db:orders,customers", "sqlite:db:orders"), None);
        assert!(scope_widens("sqlite:db:orders", "sqlite:db:orders,payroll").is_some());
        assert!(scope_widens("sqlite:db:orders", "sqlite:other:orders").is_some());
        assert!(scope_widens("sqlite:db:orders", "sqlite:db:*").is_some());
        assert_eq!(scope_widens("all", "sqlite:db:orders"), None);
    }

    #[test]
    fn widening_is_refused_by_shrink() {
        let root = grant("k_root", "", "shelf:work/*", "read,edit", true, "7d", NOW + 7 * 86_400_000);
        let t = mint(SECRET, &root).unwrap();
        let ok = grant("k_kid", "k_root", "shelf:work/q4", "read", false, "24h", NOW + 86_400_000);
        let kid = shrink(&t, &ok).unwrap();
        verify(&kid, SECRET, &none(), NOW).unwrap();

        let cases = [
            ("scope", grant("k_w", "k_root", "shelf:home", "read", false, "24h", NOW + 1)),
            ("power", grant("k_w", "k_root", "shelf:work/q4", "read,append", false, "24h", NOW + 1)),
            ("expiry", grant("k_w", "k_root", "shelf:work/q4", "read", false, "never", 0)),
            ("expiry", grant("k_w", "k_root", "shelf:work/q4", "read", false, "1mo", NOW + 30 * 86_400_000)),
        ];
        for (what, g) in cases {
            let e = shrink(&t, &g).unwrap_err();
            assert!(e.0.contains(&format!("{what} widens")), "{what}: {e}");
        }
        // delegate=false forbids any child at all
        let e = shrink(&kid, &grant("k_g", "k_kid", "shelf:work/q4", "read", false, "2h", NOW + 1)).unwrap_err();
        assert!(e.0.contains("re-sharing is off"), "{e}");
    }

    #[test]
    fn effects_and_inference_cap_only_shrink() {
        let mut root = grant("k_root", "", "shelf:lab", "read", true, "7d", NOW + 1_000_000);
        root.fx = "inference".into();
        root.budget = 200;
        let t = mint(SECRET, &root).unwrap();
        let mut net = grant("k_n", "k_root", "shelf:lab", "read", false, "24h", NOW + 1);
        net.fx = "inference,net".into();
        net.fx = norm_fx(&net.fx).unwrap();
        net.budget = 100;
        assert!(shrink(&t, &net).unwrap_err().0.contains("effects widen: +net"));
        let mut more = grant("k_m", "k_root", "shelf:lab", "read", false, "24h", NOW + 1);
        more.fx = "inference".into();
        more.budget = 1000;
        assert!(shrink(&t, &more).unwrap_err().0.contains("inference cap widens"));
        let mut less = more.clone();
        less.budget = 50;
        verify(&shrink(&t, &less).unwrap(), SECRET, &none(), NOW).unwrap();
        let pure = grant("k_p", "k_root", "shelf:lab", "read", false, "24h", NOW + 1);
        verify(&shrink(&t, &pure).unwrap(), SECRET, &none(), NOW).unwrap();
    }

    // A holder has the tag, so they can append any block by hand. The
    // verifier still refuses a block that is wider than its parent.
    #[test]
    fn hand_appended_wider_block_fails_verify() {
        let k = parse(&fixture("PAGE")).unwrap();
        let wider = grant("k_evil", &k.effective().id, "all", "read,append,edit", true, "never", 0);
        let forged = append_unchecked(&k, &wider).unwrap();
        let e = verify(&forged, SECRET, &none(), NOW).unwrap_err();
        assert!(e.0.contains("widens its parent"), "{e}");
    }

    #[test]
    fn revocation_takes_down_the_subtree() {
        let page = fixture("PAGE");
        let k = parse(&page).unwrap();
        let root_id = k.chain[0].id.clone();
        let mid_id = k.chain[1].id.clone();
        let revoked: BTreeSet<String> = [mid_id].into();
        assert!(verify(&page, SECRET, &revoked, NOW).unwrap_err().0.starts_with("revoked"));
        // the root itself is still good
        verify(&fixture("FULL"), SECRET, &revoked, NOW).unwrap();
        let revoked_root: BTreeSet<String> = [root_id].into();
        assert!(verify(&fixture("GLOB"), SECRET, &revoked_root, NOW).is_err());
    }

    #[test]
    fn expiry_is_enforced() {
        let k = verify(&fixture("PAGE"), SECRET, &none(), NOW).unwrap();
        let exp = k.effective().exp;
        assert!(exp > NOW);
        assert!(verify(&fixture("PAGE"), SECRET, &none(), exp).unwrap_err().0.starts_with("expired"));
        // the wider parent outlives it
        verify(&fixture("GLOB"), SECRET, &none(), exp).unwrap();
    }

    #[test]
    fn requests_follow_the_chain() {
        let page = verify(&fixture("PAGE"), SECRET, &none(), NOW).unwrap();
        assert!(allows(&page, "read", "work/q4/plan"));
        assert!(!allows(&page, "edit", "work/q4/plan"));
        assert!(!allows(&page, "read", "work/q5/plan"));
        let glob = verify(&fixture("GLOB"), SECRET, &none(), NOW).unwrap();
        assert!(allows(&glob, "edit", "work/q5/plan"));
        assert!(!allows(&glob, "read", "home/notes"));
        let sql = verify(&fixture("SQL1"), SECRET, &none(), NOW).unwrap();
        assert!(allows(&sql, "read", "sqlite:analytics:orders"));
        assert!(!allows(&sql, "read", "sqlite:analytics:customers"));
        assert_eq!(sql.sqlite_tables("analytics").unwrap(), Some(["orders".to_string()].into()));
        assert!(sql.sqlite_tables("other").is_err());
        assert!(page.sqlite_tables("analytics").is_err());
    }

    // r[verify admin.keycard-scope]
    // A sqlite key may carry edit for a server's own tables. It still
    // opens only the tables it names.
    #[test]
    fn a_sqlite_key_may_edit_its_tables() {
        let g = grant("k_db", "", "sqlite:shop:orders,customers", "read,append,edit", false, "24h", NOW + 86_400_000);
        check_grant(&g).unwrap();
        let tok = mint(SECRET, &g).unwrap();
        let k = verify(&tok, SECRET, &none(), NOW).unwrap();
        assert!(allows(&k, "edit", "sqlite:shop:orders"));
        assert!(allows(&k, "append", "sqlite:shop:customers"));
        assert!(!allows(&k, "edit", "sqlite:shop:payroll"));
        assert!(!allows(&k, "edit", "sqlite:other:orders"));
        let reader = mint(SECRET, &grant("k_r", "", "sqlite:shop:*", "read", false, "24h", NOW + 86_400_000)).unwrap();
        let r = verify(&reader, SECRET, &none(), NOW).unwrap();
        assert!(allows(&r, "read", "sqlite:shop:payroll"));
        assert!(!allows(&r, "edit", "sqlite:shop:payroll"));
        assert!(!allows(&r, "append", "sqlite:shop:payroll"));
    }

    // r[verify memex.agents.keycard-scope]
    #[test]
    fn agent_scopes_and_powers_narrow_without_implicit_bypass() {
        assert_eq!(scope_widens("agent:*", "agent:ag-1"), None);
        assert!(scope_widens("agent:ag-1", "agent:ag-2").is_some());
        assert_eq!(scope_widens("harness:*", "harness:devin"), None);
        assert!(scope_widens("harness:claude", "harness:codex").is_some());
        assert_eq!(
            scope_widens("worktree:dsa:feat/*", "worktree:dsa:feat/p1a"),
            None
        );
        assert!(scope_widens("worktree:dsa:feat/*", "worktree:other:feat/p1a").is_some());
        assert!(scope_widens("worktree:dsa:feat/*", "worktree:dsa:main").is_some());
        assert_eq!(scope_widens("all", "agent:ag-1"), None);
        assert!(scope_widens("agent:*", "all").is_some());

        let g = grant(
            "k_ag",
            "",
            "agent:*",
            "agent.read,agent.approve,agent.steer,agent.spawn",
            true,
            "24h",
            NOW + 86_400_000,
        );
        check_grant(&g).unwrap();
        let tok = mint(SECRET, &g).unwrap();
        let k = verify(&tok, SECRET, &none(), NOW).unwrap();
        assert!(allows(&k, "agent.steer", "agent:ag-1"));
        assert!(allows(&k, "agent.spawn", "agent:ag-1"));
        assert!(!allows(&k, "agent.bypass", "agent:ag-1"));

        let bypass_child = grant(
            "k_bypass",
            "k_ag",
            "agent:ag-1",
            "agent.steer,agent.bypass",
            false,
            "2h",
            NOW + 7_200_000,
        );
        let err = shrink(&tok, &bypass_child).unwrap_err();
        assert!(err.0.contains("power widens: agent.bypass"), "{err}");

        let ok_child = grant(
            "k_narrow",
            "k_ag",
            "agent:ag-1",
            "agent.read,agent.approve",
            false,
            "2h",
            NOW + 7_200_000,
        );
        let child_tok = shrink(&tok, &ok_child).unwrap();
        let child_k = verify(&child_tok, SECRET, &none(), NOW).unwrap();
        assert!(allows(&child_k, "agent.approve", "agent:ag-1"));
        assert!(!allows(&child_k, "agent.approve", "agent:ag-2"));
        assert!(!allows(&child_k, "agent.steer", "agent:ag-1"));
    }
}
