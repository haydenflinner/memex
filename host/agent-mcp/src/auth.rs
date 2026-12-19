//! The keycard gate on the live bridge.
//!
//! A request that issues an op, follows the event feed or reads the
//! inspect report carries a keycard: the scoped agent key that
//! `tools/memex key mint` and the Keycard Minting Bench make
//! (`literate_seal::keycard`). The bridge verifies the chain against the
//! root secret in the keycard store, reads the revoked ids on every
//! request, and maps the op to a power and a page before it queues the
//! command. An op the key does not cover never reaches the app.
//!
//! Three powers, as on the keycard: `read`, `append`, `edit`. An op that
//! adds without changing what is there (a new card, a new page, a table
//! row) needs `append` or `edit`. An op that changes or removes needs
//! `edit`. An op that changes who can open a page needs `edit` on that
//! page. An op that speaks or acts as the person (a chat message, an app
//! command, `eval`) needs `edit` on scope `all`.
//!
//! A key whose scope is not `all` names the page in every call. The
//! bridge refuses a call that leaves the page to "whatever is open".
//!
//! Development and tests turn the gate off with `MEMEX_DEV_NO_AUTH=1` or
//! `--dev-no-auth`. Nothing else turns it off.
// r[impl app.agent-mcp.keycard]

use literate_seal::keycard::{self, Keycard};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// The agent's keycard, in its environment and its MCP config.
pub const KEY_ENV: &str = "MEMEX_KEY";
/// Set to `1` to serve without keycards: local development and tests.
pub const DEV_ENV: &str = "MEMEX_DEV_NO_AUTH";
/// The keycard store `tools/memex key` writes (default `~/.memex/keycards`).
pub const STORE_ENV: &str = "MEMEX_KEYCARDS_DIR";

/// How the bridge treats a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Auth {
    /// Explicit development or test mode: every request passes.
    Open,
    /// A request needs a keycard minted from the root in `store`.
    Keyed { store: PathBuf },
}

/// Why a request does not pass, and the HTTP status that says so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// 401: no key, or a key that does not verify. 403: a live key that
    /// does not cover the call.
    pub status: u16,
    /// `key_required`, `key_invalid` or `key_scope`.
    pub code: &'static str,
    pub message: String,
}

impl Refusal {
    fn new(status: u16, code: &'static str, message: impl Into<String>) -> Self {
        Refusal { status, code, message: message.into() }
    }

    pub fn json(&self) -> Value {
        json!({"ok": false, "error": self.message, "code": self.code})
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// A request that passed. `key` is `None` only in [`Auth::Open`].
#[derive(Clone, Debug)]
pub struct Pass {
    pub key: Option<Keycard>,
    pub(crate) sso: bool,
}

impl Pass {
    /// What the app learns about the key: enough for a receipt, never
    /// the token.
    pub fn stamp(&self) -> Option<Value> {
        let g = self.key.as_ref()?.effective();
        Some(json!({
            "id": g.id, "label": g.label, "scope": g.scope, "powers": g.powers, "exp": g.exp,
            "delegate": g.delegate,
        }))
    }

    /// May the holder see an event from the app's feed? A key scoped
    /// below `all` sees only events that name a page it can read.
    pub fn sees_event(&self, e: &Value) -> bool {
        let Some(k) = &self.key else { return true };
        if covers_all(k, Power::Read) {
            return true;
        }
        match e.get("page").and_then(Value::as_str) {
            Some(p) => (!self.sso || canonical_target(p)) && covers_page(k, Power::Read, p),
            None => false,
        }
    }
}

fn canonical_target(page: &str) -> bool {
    !page.contains(['\\', '%']) && page.split('/').all(|part| {
        !matches!(part, "" | "." | "..") && part.trim() == part && !part.chars().any(char::is_control)
    })
}

/// A keycard power, widest last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Read,
    Append,
    Edit,
}

impl Power {
    fn word(self) -> &'static str {
        match self {
            Power::Read => "read",
            Power::Append => "append",
            Power::Edit => "edit",
        }
    }

    /// The keycard powers that satisfy this need. `edit` implies `read`
    /// on the keycard itself; here it also covers an append.
    fn granted_by(self) -> &'static [&'static str] {
        match self {
            Power::Read => &["read"],
            Power::Append => &["append", "edit"],
            Power::Edit => &["edit"],
        }
    }
}

/// Where an op acts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// The whole account: no single page bounds the op.
    All,
    /// The page of this name.
    Page(String),
    /// A page op that names no page, so it acts on the open one.
    OpenPage,
}

/// One thing a call needs from the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Need {
    pub power: Power,
    pub target: Target,
}

fn need(power: Power, target: Target) -> Need {
    Need { power, target }
}

/// The page a call names under one of `keys`, trimmed.
fn named(a: &Value, keys: &[&str]) -> Target {
    for k in keys {
        if let Some(s) = a.get(*k).and_then(Value::as_str) {
            let s = s.trim();
            if !s.is_empty() {
                return Target::Page(s.to_string());
            }
        }
    }
    Target::OpenPage
}

fn sub(a: &Value) -> &str {
    a.get("op").or_else(|| a.get("action")).and_then(Value::as_str).unwrap_or("")
}

/// `nina://page/{name}` and `memex://page/{name}` name a page.
fn resource_page(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("nina://page/").or_else(|| uri.strip_prefix("memex://page/"))?;
    let name = percent_decode(rest);
    (!name.trim().is_empty()).then(|| name.trim().to_string())
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What an app op needs from a keycard. An op this table does not know
/// needs `edit` on `all`: a new op is closed until someone classifies it.
// r[impl app.agent-mcp.keycard.ops]
pub fn needs(op: &str, a: &Value) -> Vec<Need> {
    use Power::{Append, Edit, Read};
    let page = || named(a, &["page"]);
    match op {
        // Nothing of the person's is read or changed.
        "help" | "typeset" | "noop" => vec![],
        // A hash of text the caller sent reads nothing. Without `text`
        // it hashes a page's source, and that is a read of the page.
        "hash" if !a.get("text").map_or(true, Value::is_null) => vec![],
        "hash" => vec![need(Read, page())],

        // A page, read.
        "read" | "readpage" | "read_page" | "peek" | "source" | "check" | "env" | "live" | "export"
        | "strokes" | "read_ink" | "table_query" | "getblob" => vec![need(Read, page())],
        "see" => match a.get("target").and_then(Value::as_str).unwrap_or("page") {
            "page" => vec![need(Read, page())],
            _ => vec![need(Read, Target::All)],
        },
        // The UI tree: finding and diffing read the page; an action on a
        // node can press a button or set a field's text, so it edits.
        // r[impl a11y.tree.agent-tools]
        "ui_find" | "ui_diff" => vec![need(Read, page())],
        "ui_act" => vec![need(Edit, page())],
        // Value tweaks: listing and diffing read the card; applying or
        // finishing a gesture writes its source.
        // r[impl tweak.agent-tools]
        "tweak_list" | "tweak_diff" => vec![need(Read, page())],
        "tweak_apply" | "tweak_final" => vec![need(Edit, page())],
        // Profile queries and diffs read a trace and change nothing.
        // r[impl prof.agent-tools]
        "prof_query" | "prof_diff" => vec![need(Read, page())],
        "prompt" => vec![need(if sub(a) == "read" || sub(a).is_empty() { Read } else { Edit }, page())],
        "paper" => vec![need(if a.get("paper").map_or(true, Value::is_null) { Read } else { Edit }, page())],
        "theme" => vec![need(if a.get("theme").map_or(true, Value::is_null) { Read } else { Edit }, page())],
        "resource" => match a.get("uri").and_then(Value::as_str).and_then(resource_page) {
            Some(p) => vec![need(Read, Target::Page(p))],
            None => vec![need(Read, Target::All)],
        },

        // A page, added to.
        "insert" | "insert_card" | "insert_once" | "table_append" | "putblob" | "draw" | "report" => {
            vec![need(Append, page())]
        }
        "create" => vec![need(Append, named(a, &["name", "page"]))],
        "goto" => {
            let to = named(a, &["name", "page"]);
            if a.get("create").and_then(Value::as_bool).unwrap_or(false) {
                vec![need(Append, to)]
            } else {
                vec![need(Read, to)]
            }
        }
        "copy" => vec![need(Read, named(a, &["page", "from"])), need(Append, named(a, &["name"]))],
        "copy_card" => vec![need(Read, named(a, &["from", "page"])), need(Append, page())],

        // A page, changed.
        "write" | "write_card" | "splice" | "rekind" | "delete" | "move" | "prop" | "delete_strokes"
        | "record" | "flip" | "relayout" | "undo" | "redo" | "project" => vec![need(Edit, page())],
        "batch" => {
            let mut out = vec![];
            for s in a.get("ops").and_then(Value::as_array).into_iter().flatten() {
                let mut one = s.clone();
                if one.get("page").map_or(true, Value::is_null) {
                    if let Some(p) = a.get("page") {
                        one["page"] = p.clone();
                    }
                }
                let sop = s.get("op").and_then(Value::as_str).unwrap_or("");
                // A batch inside a batch, or an op that is not a page
                // write, is not something the app's batch runs.
                let inner = if sop == "batch" { vec![need(Edit, Target::All)] } else { needs(sop, &one) };
                for n in inner {
                    if !out.contains(&n) {
                        out.push(n);
                    }
                }
            }
            if out.is_empty() {
                out.push(need(Edit, page()));
            }
            out
        }

        // Who can open a page. Reading the roster is a read. Reading the
        // person's circles is a read of the account. Every change is an
        // edit of that page.
        "share" => match sub(a) {
            "" | "members" | "state" => vec![need(Read, page())],
            "circles" => vec![need(Read, Target::All)],
            _ => vec![need(Edit, page())],
        },
        "access" | "yield" | "revoke" => vec![need(Edit, page())],
        "grants" => vec![need(Read, page())],

        // The account, read.
        "status" | "pages" | "resources" | "peers" | "social" | "messages" | "inbox" | "trophies"
        | "checksrc" | "focus" | "watch" | "inspect" => vec![need(Read, Target::All)],
        "self" if matches!(sub(a), "" | "status") => vec![need(Read, Target::All)],

        // Everything else acts as the person, or runs code that can:
        // eval, app commands, chat, friends, parties, the game and world
        // docks, identity, pushes. Unknown ops land here too.
        _ => vec![need(Edit, Target::All)],
    }
}

/// Does the op let someone else open a page: a person, a circle, a
/// link, everyone, or a published name? Such an op passes the holder's
/// access on, so the key must carry `delegate`, the same word that lets
/// the holder shrink the key and hand it to another agent. An op that
/// only narrows the audience needs no more than `edit`.
// r[impl app.agent-mcp.keycard.delegate]
pub fn passes_access_on(op: &str, a: &Value) -> bool {
    // `public` and `access` take the floor as `access` or `anyone`.
    let closes = || ["access", "anyone"].iter().any(|k| a.get(*k).and_then(Value::as_str) == Some("none"));
    match op {
        "share" => match sub(a) {
            "share" | "link" | "circle" => true,
            "public" => !closes(),
            "publish" => a.get("on").and_then(Value::as_bool).unwrap_or(true),
            _ => false,
        },
        "access" => !closes(),
        "yield" => true,
        "batch" => a.get("ops").and_then(Value::as_array).into_iter().flatten().any(|s| {
            passes_access_on(s.get("op").and_then(Value::as_str).unwrap_or(""), s)
        }),
        _ => false,
    }
}

fn has_power(g: &keycard::Grant, p: Power) -> bool {
    let have: Vec<&str> = g.powers.split(',').map(str::trim).collect();
    p.granted_by().iter().any(|w| have.contains(w))
}

/// Every block is scope `all` and grants the power.
fn covers_all(k: &Keycard, p: Power) -> bool {
    k.chain.iter().all(|g| g.scope == "all" && has_power(g, p))
}

/// Every block grants the power on this page.
fn covers_page(k: &Keycard, p: Power, page: &str) -> bool {
    k.chain.iter().all(|g| has_power(g, p) && scope_covers(g, page))
}

/// Does one block's scope reach this page, whatever its powers? A
/// `sqlite:` scope opens a database and no page.
fn scope_covers(g: &keycard::Grant, page: &str) -> bool {
    if g.scope == "all" {
        return true;
    }
    if let Some(body) = g.scope.strip_prefix("shelf:") {
        return body.split(',').map(str::trim).filter(|p| !p.is_empty()).any(|p| keycard::pat_covers_path(p, page));
    }
    match g.scope.strip_prefix("page:") {
        Some(body) => body == page,
        None => false,
    }
}

fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl Auth {
    /// The gate this process serves with. `dev_flag` is `--dev-no-auth`.
    pub fn from_env(dev_flag: bool) -> Auth {
        let dev = dev_flag || std::env::var(DEV_ENV).map(|v| v == "1" || v == "true").unwrap_or(false);
        let store = store_dir();
        if dev && !store.join("sso.json").exists() && !store.join("sso-ledger.json").exists() {
            return Auth::Open;
        }
        Auth::Keyed { store }
    }

    pub fn is_open(&self) -> bool {
        matches!(self, Auth::Open)
    }

    /// One word for `/agent/health`.
    pub fn mode(&self) -> &'static str {
        match self {
            Auth::Open => "open",
            Auth::Keyed { .. } => "keycard",
        }
    }

    /// Verify a token: authentic, unrevoked, unexpired, and without a
    /// guard this bridge cannot run.
    pub fn verify(&self, token: Option<&str>) -> Result<Pass, Refusal> {
        self.verify_at(token, unix_ms())
    }

    pub fn verify_at(&self, token: Option<&str>, now_ms: u64) -> Result<Pass, Refusal> {
        let Auth::Keyed { store } = self else {
            return Ok(Pass { key: None, sso: false });
        };
        match crate::sso::verify(store, token, now_ms) {
            Ok(Some(k)) => return Ok(Pass { key: Some(k), sso: true }),
            Ok(None) => {}
            Err(reason) => return Err(Refusal::new(
                401, "sso_required", format!("{reason}. Sign in at /sso/oidc/start or /sso/saml/start"),
            )),
        }
        let token = token.map(str::trim).filter(|t| !t.is_empty()).ok_or_else(|| {
            Refusal::new(
                401,
                "key_required",
                format!(
                    "this bridge needs a keycard: send `authorization: Bearer <key>` or set {KEY_ENV}. \
                     Mint one with `tools/memex key mint --scope page:NAME --power read,edit --expires 24h`. \
                     For local development start the bridge with {DEV_ENV}=1"
                ),
            )
        })?;
        let root = std::fs::read_to_string(store.join("root.key")).map(|s| s.trim().to_string()).unwrap_or_default();
        // This machine's root first, then the roots pairing copied from
        // the person's other devices (`crate::pair`).
        let roots: Vec<String> = std::iter::once(root).filter(|r| !r.is_empty()).chain(crate::pair::roots(store)).collect();
        if roots.is_empty() {
            return Err(Refusal::new(
                401,
                "key_invalid",
                format!(
                    "no keycard root in {}: mint a key on this machine with `tools/memex key mint`, or pair the bench",
                    store.display()
                ),
            ));
        }
        let revoked = revoked_ids(store);
        let mut why: Option<String> = None;
        let mut found = None;
        for r in &roots {
            match keycard::verify(token, r, &revoked, now_ms) {
                Ok(k) => {
                    found = Some(k);
                    break;
                }
                // A key that fails under its own root (revoked, expired)
                // says so, not "bad signature" from another root.
                Err(e) => {
                    let e = e.to_string();
                    if why.as_ref().map_or(true, |w| w.contains("bad signature")) {
                        why = Some(e);
                    }
                }
            }
        }
        let k = found.ok_or_else(|| {
            Refusal::new(401, "key_invalid", format!("keycard refused: {}", why.unwrap_or_default()))
        })?;
        if !k.guards().is_empty() {
            return Err(Refusal::new(
                403,
                "key_scope",
                "keycard carries a Lina guard, and the bridge cannot run Lina, so it refuses",
            ));
        }
        Ok(Pass { key: Some(k), sso: false })
    }

    /// Verify the token and check that it covers the op.
    pub fn authorize(&self, token: Option<&str>, op: &str, args: &Value) -> Result<Pass, Refusal> {
        self.authorize_at(token, op, args, unix_ms())
    }

    pub fn authorize_at(&self, token: Option<&str>, op: &str, args: &Value, now_ms: u64) -> Result<Pass, Refusal> {
        let pass = self.verify_at(token, now_ms)?;
        let Some(k) = &pass.key else { return Ok(pass) };
        for n in needs(op, args) {
            let ok = match &n.target {
                Target::All => covers_all(k, n.power),
                Target::Page(p) => (!pass.sso || canonical_target(p)) && covers_page(k, n.power, p),
                Target::OpenPage => covers_all(k, n.power),
            };
            if ok {
                continue;
            }
            let g = k.effective();
            let what = match &n.target {
                Target::All => format!("{} on the whole account (scope all)", n.power.word()),
                Target::Page(p) => format!("{} on page {p}", n.power.word()),
                Target::OpenPage => {
                    format!("{} on the open page: this key is scoped, so name the page in `page`", n.power.word())
                }
            };
            return Err(Refusal::new(
                403,
                "key_scope",
                format!("key {} ({}; {}) does not allow `{op}`: it needs {what}", g.id, g.scope, g.powers),
            ));
        }
        if passes_access_on(op, args) && !k.effective().delegate {
            let g = k.effective();
            return Err(Refusal::new(
                403,
                "key_scope",
                format!(
                    "key {} ({}; {}) cannot pass access on, and `{op}` lets someone else open the page: \
                     mint the key with --delegate",
                    g.id, g.scope, g.powers
                ),
            ));
        }
        Ok(pass)
    }
}

/// `$MEMEX_KEYCARDS_DIR`, else `~/.memex/keycards`: where `tools/memex
/// key` keeps `root.key` and `keys.tsv`.
pub fn store_dir() -> PathBuf {
    match std::env::var_os(STORE_ENV).filter(|d| !d.is_empty()) {
        Some(d) => PathBuf::from(d),
        None => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".memex").join("keycards"),
    }
}

/// The revoked ids in `keys.tsv`: one key per line, the block payload,
/// a tab, then `1` when revoked. Read on every request, so a revocation
/// holds from the next call.
pub(crate) fn revoked_ids(store: &std::path::Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    // Revocations from `tools/memex key` and from pairing both hold.
    let text = [store.join("keys.tsv"), store.join(crate::pair::KEYS_FILE)]
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .collect::<Vec<_>>()
        .join("\n");
    for line in text.lines() {
        let mut cells = line.split('\t');
        let (Some(payload), Some(flag)) = (cells.next(), cells.next()) else { continue };
        if flag.trim() != "1" {
            continue;
        }
        if let Ok(g) = keycard::parse_payload(payload) {
            out.insert(g.id);
        }
    }
    out
}

/// Put the key's public face on the args and drop any `__key` the
/// caller sent: only the bridge may say which key a call ran under.
pub fn stamp_args(args: &mut Value, pass: &Pass) {
    if let Some(o) = args.as_object_mut() {
        o.remove("__key");
        if let Some(s) = pass.stamp() {
            if pass.sso || o.get("__by").and_then(Value::as_str).map_or(true, str::is_empty) {
                if let Some(label) = s.get("label").and_then(Value::as_str).filter(|l| !l.is_empty()) {
                    o.insert("__by".into(), json!(label));
                }
            }
            o.insert("__key".into(), s);
        }
    }
}

#[cfg(test)]
pub(crate) mod testkit {
    use super::*;
    use literate_seal::keycard::Grant;

    pub const ROOT: &str = "bridge-test-root-secret";
    pub const NOW: u64 = 1_765_400_000_000;

    /// A fresh keycard store holding `ROOT` and no keys.
    pub fn store(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("memex-bridge-auth-{tag}-{}-{}", std::process::id(), unix_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("root.key"), format!("{ROOT}\n")).unwrap();
        dir
    }

    pub fn grant(id: &str, scope: &str, powers: &str, exp: u64) -> Grant {
        Grant {
            id: id.into(),
            parent: String::new(),
            label: format!("test {id}"),
            scope: scope.into(),
            powers: powers.into(),
            delegate: true,
            ttl: if exp == 0 { "never".into() } else { "24h".into() },
            exp,
            fx: String::new(),
            budget: 0,
            guard: String::new(),
            iat: NOW,
        }
    }

    pub fn mint(id: &str, scope: &str, powers: &str) -> String {
        keycard::mint(ROOT, &grant(id, scope, powers, 0)).unwrap()
    }

    /// Mark `g` revoked in the store, the way `tools/memex key revoke` does.
    pub fn revoke(store: &std::path::Path, g: &Grant) {
        std::fs::write(store.join("keys.tsv"), format!("{}\t1\n", keycard::payload(g))).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::testkit::*;
    use super::*;

    fn keyed(tag: &str) -> Auth {
        Auth::Keyed { store: store(tag) }
    }

    fn refusal(a: &Auth, token: Option<&str>, op: &str, args: Value) -> Refusal {
        a.authorize_at(token, op, &args, NOW + 1).expect_err(&format!("{op} {args} must be refused"))
    }

    fn passes(a: &Auth, token: &str, op: &str, args: Value) {
        if let Err(r) = a.authorize_at(Some(token), op, &args, NOW + 1) {
            panic!("{op} {args} must pass: {r}");
        }
    }

    // r[verify app.agent-mcp.keycard]
    #[test]
    fn a_request_without_a_key_is_refused_outside_dev_mode() {
        let a = keyed("nokey");
        let r = refusal(&a, None, "status", json!({}));
        assert_eq!((r.status, r.code), (401, "key_required"));
        assert!(r.message.contains("MEMEX_KEY") && r.message.contains("MEMEX_DEV_NO_AUTH"), "{}", r.message);
        // An empty header is no key.
        assert_eq!(refusal(&a, Some("  "), "status", json!({})).code, "key_required");
        // Dev mode asks for nothing.
        assert!(Auth::Open.authorize_at(None, "eval", &json!({"src": "1"}), NOW).unwrap().key.is_none());
    }

    // r[verify app.agent-mcp.keycard]
    #[test]
    fn a_key_from_another_root_an_altered_key_and_a_missing_root_are_refused() {
        let a = keyed("forged");
        let other = keycard::mint("someone-elses-root", &grant("kx", "all", "read,edit", 0)).unwrap();
        let r = refusal(&a, Some(&other), "status", json!({}));
        assert_eq!((r.status, r.code), (401, "key_invalid"));
        assert!(r.message.contains("bad signature"), "{}", r.message);
        // A holder who rewrites the scope keeps the old tag, which no longer fits.
        let page = mint("kp", "page:garden", "read");
        let k = keycard::parse(&page).unwrap();
        let wide = keycard::append_unchecked(&k, &Grant { parent: "kp".into(), ..grant("kw", "all", "read,edit", 0) }).unwrap();
        let r = refusal(&a, Some(&wide), "status", json!({}));
        assert_eq!(r.code, "key_invalid");
        assert!(r.message.contains("widens"), "{}", r.message);
        // A machine that never minted a key has no root to verify against.
        let empty = Auth::Keyed { store: std::env::temp_dir().join("memex-bridge-auth-no-such-store") };
        let r = refusal(&empty, Some(&page), "read", json!({"page": "garden"}));
        assert_eq!(r.code, "key_invalid");
        assert!(r.message.contains("no keycard root"), "{}", r.message);
    }

    use literate_seal::keycard::Grant;

    // r[verify app.agent-mcp.keycard]
    #[test]
    fn an_expired_key_and_a_revoked_key_are_refused() {
        let Auth::Keyed { store } = keyed("expiry") else { unreachable!() };
        let a = Auth::Keyed { store: store.clone() };
        let g = grant("ke", "all", "read,edit", NOW + 1_000);
        let tok = keycard::mint(ROOT, &g).unwrap();
        assert!(a.authorize_at(Some(&tok), "status", &json!({}), NOW + 999).is_ok());
        let r = a.authorize_at(Some(&tok), "status", &json!({}), NOW + 1_000).unwrap_err();
        assert_eq!((r.status, r.code), (401, "key_invalid"));
        assert!(r.message.contains("expired"), "{}", r.message);
        // Revocation is read on every request: the same token stops at once.
        let live = grant("kr", "all", "read,edit", 0);
        let tok = keycard::mint(ROOT, &live).unwrap();
        assert!(a.authorize_at(Some(&tok), "status", &json!({}), NOW).is_ok());
        revoke(&store, &live);
        let r = a.authorize_at(Some(&tok), "status", &json!({}), NOW).unwrap_err();
        assert!(r.message.contains("revoked"), "{}", r.message);
    }

    // r[verify app.agent-mcp.keycard.ops]
    #[test]
    fn a_read_key_reads_and_cannot_append_or_edit() {
        let a = keyed("read");
        let k = mint("k1", "page:garden", "read");
        passes(&a, &k, "readpage", json!({"page": "garden"}));
        passes(&a, &k, "check", json!({"page": "garden"}));
        passes(&a, &k, "share", json!({"op": "members", "page": "garden"}));
        for (op, args) in [
            ("insert", json!({"page": "garden", "kind": "code", "text": "1"})),
            ("write", json!({"page": "garden", "card": 0, "text": "x"})),
            ("delete", json!({"page": "garden", "card": 0})),
            ("share", json!({"op": "link", "page": "garden", "role": "write"})),
            ("share", json!({"op": "publish", "page": "garden", "name": "garden"})),
        ] {
            let r = refusal(&a, Some(&k), op, args);
            assert_eq!((r.status, r.code), (403, "key_scope"), "{op}");
        }
    }

    // r[verify a11y.tree.agent-tools]
    #[test]
    fn a_read_key_finds_and_diffs_the_ui_tree_and_cannot_act_on_it() {
        let a = keyed("uitree");
        let read = mint("ku1", "page:garden", "read");
        let find = json!({"page": "garden", "q": "role=button"});
        passes(&a, &read, "ui_find", find);
        passes(&a, &read, "ui_diff", json!({"page": "garden", "mark": "a"}));
        let press = json!({"page": "garden", "node": "#2", "action": "press"});
        let r = refusal(&a, Some(&read), "ui_act", press);
        assert_eq!((r.status, r.code), (403, "key_scope"));
        let edit = mint("ku2", "page:garden", "read,edit");
        let guarded = json!({"page": "garden", "node": "#2", "if_user_seq": 3});
        passes(&a, &edit, "ui_act", guarded);
        // Another page's tree is out of a page key's reach.
        let r = refusal(&a, Some(&edit), "ui_find", json!({"page": "diary"}));
        assert_eq!(r.code, "key_scope");
        let want = vec![need(Power::Edit, Target::Page("garden".into()))];
        assert_eq!(needs("ui_act", &json!({"page": "garden"})), want);
    }

    // r[verify tweak.agent-tools]
    #[test]
    fn a_read_key_lists_and_diffs_tweaks_and_cannot_apply_them() {
        let a = keyed("tweak");
        let read = mint("kt1", "page:lab", "read");
        passes(&a, &read, "tweak_list", json!({"page": "lab"}));
        let diff = json!({"page": "lab", "card": "c1"});
        passes(&a, &read, "tweak_diff", diff);
        for op in ["tweak_apply", "tweak_final"] {
            let call = json!({"page": "lab", "site": "Button.pad", "value": "14"});
            let r = refusal(&a, Some(&read), op, call);
            assert_eq!((r.status, r.code), (403, "key_scope"), "{op}");
        }
        let edit = mint("kt2", "page:lab", "read,edit");
        let live = json!({"page": "lab", "site": "Button.pad", "value": "14", "done": false, "if_user_seq": 2});
        passes(&a, &edit, "tweak_apply", live);
        let revert = json!({"page": "lab", "action": "revert"});
        passes(&a, &edit, "tweak_final", revert);
        // Another page's values are out of a page key's reach.
        let r = refusal(&a, Some(&edit), "tweak_list", json!({"page": "diary"}));
        assert_eq!(r.code, "key_scope");
        let want = vec![need(Power::Edit, Target::Page("lab".into()))];
        assert_eq!(needs("tweak_apply", &json!({"page": "lab"})), want);
    }

    // r[verify prof.agent-tools]
    #[test]
    fn a_read_key_queries_and_diffs_profiles() {
        let a = keyed("prof");
        let read = mint("kp1", "page:lab", "read");
        passes(
            &a,
            &read,
            "prof_query",
            json!({"page": "lab", "kind": "hitches"}),
        );
        passes(&a, &read, "prof_diff", json!({"page": "lab"}));
        // Another page's traces are out of a page key's reach.
        let r = refusal(&a, Some(&read), "prof_query", json!({"page": "diary"}));
        assert_eq!(r.code, "key_scope");
        let want = vec![need(Power::Read, Target::Page("lab".into()))];
        assert_eq!(needs("prof_diff", &json!({"page": "lab"})), want);
    }

    // r[verify app.agent-mcp.keycard.ops]
    #[test]
    fn an_append_key_adds_and_cannot_change_what_is_there() {
        let a = keyed("append");
        let k = mint("k2", "page:log", "read,append");
        passes(&a, &k, "insert", json!({"page": "log", "kind": "prose", "text": "entry"}));
        passes(&a, &k, "table_append", json!({"page": "log", "rows": [[1]]}));
        passes(&a, &k, "batch", json!({"page": "log", "ops": [{"op": "insert", "text": "a"}, {"op": "insert", "text": "b"}]}));
        assert_eq!(refusal(&a, Some(&k), "write", json!({"page": "log", "card": 0, "text": "x"})).code, "key_scope");
        assert_eq!(refusal(&a, Some(&k), "delete", json!({"page": "log", "card": 0})).code, "key_scope");
        // One write inside a batch makes the whole batch an edit.
        let mixed = json!({"page": "log", "ops": [{"op": "insert", "text": "a"}, {"op": "delete", "card": 0}]});
        assert_eq!(refusal(&a, Some(&k), "batch", mixed).code, "key_scope");
        // An edit key covers the append too.
        let e = mint("k3", "page:log", "read,edit");
        passes(&a, &e, "insert", json!({"page": "log", "text": "entry"}));
        passes(&a, &e, "write", json!({"page": "log", "card": 0, "text": "x"}));
    }

    // r[verify app.agent-mcp.keycard.ops]
    #[test]
    fn a_page_or_shelf_key_stops_at_its_scope() {
        let a = keyed("scope");
        let page = mint("k4", "page:garden", "read,edit");
        passes(&a, &page, "write", json!({"page": "garden", "card": 0, "text": "x"}));
        passes(&a, &page, "share", json!({"op": "link", "page": "garden", "role": "write"}));
        let r = refusal(&a, Some(&page), "write", json!({"page": "diary", "card": 0, "text": "x"}));
        assert!(r.message.contains("page diary") && r.message.contains("page:garden"), "{}", r.message);
        // A batch cannot carry a write to another page past the gate.
        let smuggle = json!({"page": "garden", "ops": [{"op": "write", "page": "diary", "card": 0, "text": "x"}]});
        assert_eq!(refusal(&a, Some(&page), "batch", smuggle).code, "key_scope");
        // A copy reads its source and adds its target.
        assert_eq!(refusal(&a, Some(&page), "copy", json!({"page": "diary", "name": "garden"})).code, "key_scope");
        assert_eq!(refusal(&a, Some(&page), "copy", json!({"page": "garden", "name": "diary-2"})).code, "key_scope");
        // A resource uri names its page.
        passes(&a, &page, "resource", json!({"uri": "nina://page/garden"}));
        assert_eq!(refusal(&a, Some(&page), "resource", json!({"uri": "nina://page/diary"})).code, "key_scope");
        assert_eq!(refusal(&a, Some(&page), "resource", json!({"uri": "nina://social"})).code, "key_scope");

        let shelf = mint("k5", "shelf:work/*", "read,edit");
        passes(&a, &shelf, "write", json!({"page": "work/plan", "card": 0, "text": "x"}));
        passes(&a, &shelf, "create", json!({"name": "work/new-page"}));
        assert_eq!(refusal(&a, Some(&shelf), "write", json!({"page": "home/plan", "card": 0, "text": "x"})).code, "key_scope");
        assert_eq!(refusal(&a, Some(&shelf), "create", json!({"name": "home/new-page"})).code, "key_scope");
    }

    // r[verify app.agent-mcp.keycard.ops]
    #[test]
    fn a_scoped_key_must_name_the_page_and_cannot_act_as_the_person() {
        let a = keyed("open");
        let page = mint("k6", "page:garden", "read,edit");
        // "Whatever page is open" is outside a page key.
        let r = refusal(&a, Some(&page), "check", json!({}));
        assert!(r.message.contains("name the page"), "{}", r.message);
        assert_eq!(refusal(&a, Some(&page), "undo", json!({})).code, "key_scope");
        // The account, and everything that acts as the person, need scope all.
        for (op, args) in [
            ("status", json!({})),
            ("pages", json!({})),
            ("eval", json!({"src": "ws::call(\"share\", ...)"})),
            ("send", json!({"to": "@maya", "text": "hi"})),
            ("command", json!({"id": "page.find"})),
            ("self", json!({"op": "claim", "handle": "x"})),
            ("share", json!({"op": "circles"})),
            ("an_op_nobody_classified", json!({"page": "garden"})),
        ] {
            assert_eq!(refusal(&a, Some(&page), op, args).code, "key_scope", "{op}");
        }
        // A read-only key on all may read the account and not run code.
        let ro = mint("k7", "all", "read");
        passes(&a, &ro, "status", json!({}));
        passes(&a, &ro, "check", json!({}));
        passes(&a, &ro, "share", json!({"op": "circles"}));
        assert_eq!(refusal(&a, Some(&ro), "eval", json!({"src": "1"})).code, "key_scope");
        assert_eq!(refusal(&a, Some(&ro), "an_op_nobody_classified", json!({})).code, "key_scope");
        // The owner's full key does everything.
        let full = mint("k8", "all", "read,append,edit");
        for (op, args) in [("eval", json!({"src": "1"})), ("undo", json!({})), ("send", json!({"to": "@maya"}))] {
            passes(&a, &full, op, args);
        }
    }

    // r[verify app.agent-mcp.keycard]
    #[test]
    fn a_shrunk_key_keeps_the_narrower_scope_and_a_guard_is_refused() {
        let a = keyed("chain");
        let parent = mint("k9", "shelf:work/*", "read,append,edit");
        let child = keycard::shrink(&parent, &Grant { parent: "k9".into(), delegate: false, ..grant("k10", "page:work/plan", "read", 0) }).unwrap();
        passes(&a, &child, "readpage", json!({"page": "work/plan"}));
        assert_eq!(refusal(&a, Some(&child), "readpage", json!({"page": "work/other"})).code, "key_scope");
        assert_eq!(refusal(&a, Some(&child), "write", json!({"page": "work/plan", "card": 0, "text": "x"})).code, "key_scope");
        // The bridge cannot run Lina, so it must not skip a guard.
        let guarded = keycard::mint(
            ROOT,
            &Grant { guard: "fn guard(req: Req) -> bool { true }".into(), ..grant("k11", "all", "read,edit", 0) },
        )
        .unwrap();
        let r = refusal(&a, Some(&guarded), "status", json!({}));
        assert_eq!((r.status, r.code), (403, "key_scope"));
        assert!(r.message.contains("guard"), "{}", r.message);
    }

    // r[verify app.agent-mcp.keycard.delegate]
    #[test]
    fn only_a_delegate_key_widens_who_opens_a_page() {
        let a = keyed("delegate");
        let plain = keycard::mint(ROOT, &Grant { delegate: false, ..grant("k20", "page:garden", "read,edit", 0) }).unwrap();
        // It edits the page and reads its roster.
        passes(&a, &plain, "write", json!({"page": "garden", "card": 0, "text": "x"}));
        passes(&a, &plain, "share", json!({"op": "members", "page": "garden"}));
        // Every op that lets someone else in is refused.
        for args in [
            json!({"op": "share", "page": "garden", "who": "@maya"}),
            json!({"op": "link", "page": "garden", "role": "write"}),
            json!({"op": "circle", "page": "garden", "to": "Close Friends"}),
            json!({"op": "public", "page": "garden", "access": "read"}),
            json!({"op": "publish", "page": "garden", "frozen": true}),
        ] {
            let r = refusal(&a, Some(&plain), "share", args.clone());
            assert_eq!((r.status, r.code), (403, "key_scope"), "{args}");
            assert!(r.message.contains("--delegate"), "{}", r.message);
        }
        // Taking access away needs only edit.
        for args in [
            json!({"op": "unshare", "page": "garden", "principal": "p:x"}),
            json!({"op": "revoke", "page": "garden", "link": "l1"}),
            json!({"op": "uncircle", "page": "garden", "to": "Friends"}),
            json!({"op": "public", "page": "garden", "access": "none"}),
            json!({"op": "publish", "page": "garden", "on": false}),
        ] {
            passes(&a, &plain, "share", args);
        }
        // The same key with delegate may widen, and the stamp says so.
        let wide = mint("k21", "page:garden", "read,edit");
        let pass = a.authorize_at(Some(&wide), "share", &json!({"op": "link", "page": "garden"}), NOW).unwrap();
        assert_eq!(pass.stamp().unwrap()["delegate"], true);
    }

    // r[verify app.agent-mcp.keycard]
    #[test]
    fn the_stamp_names_the_key_and_a_caller_cannot_forge_one() {
        let a = keyed("stamp");
        let k = mint("k12", "page:garden", "read,edit");
        let pass = a.authorize_at(Some(&k), "write", &json!({"page": "garden"}), NOW).unwrap();
        let mut args = json!({"page": "garden", "__key": {"id": "forged", "scope": "all"}});
        stamp_args(&mut args, &pass);
        assert_eq!(args["__key"]["id"], "k12");
        assert_eq!(args["__key"]["scope"], "page:garden");
        assert_eq!(args["__by"], "test k12");
        assert!(args["__key"].get("token").is_none());
        // Dev mode has no key, and a forged stamp is still removed.
        let open = Auth::Open.authorize_at(None, "write", &json!({}), NOW).unwrap();
        let mut args = json!({"__key": {"id": "forged"}, "__by": "me"});
        stamp_args(&mut args, &open);
        assert!(args.get("__key").is_none());
        assert_eq!(args["__by"], "me");
    }

    // r[verify app.agent-mcp.keycard]
    #[test]
    fn a_scoped_key_sees_only_its_pages_events() {
        let a = keyed("events");
        let k = mint("k13", "page:garden", "read");
        let pass = a.verify_at(Some(&k), NOW).unwrap();
        assert!(pass.sees_event(&json!({"type": "edit", "page": "garden", "text": "x"})));
        assert!(!pass.sees_event(&json!({"type": "edit", "page": "diary", "text": "secret"})));
        assert!(!pass.sees_event(&json!({"type": "chat", "thread": "t", "text": "secret"})));
        let all = mint("k14", "all", "read");
        assert!(a.verify_at(Some(&all), NOW).unwrap().sees_event(&json!({"type": "chat"})));
        assert!(Auth::Open.verify_at(None, NOW).unwrap().sees_event(&json!({"type": "chat"})));
    }
}
