//! The `/agent/issue` ops table: `host/web/src/app/agentops.ts` cut to
//! the ops a headless client can honestly serve. Doc-level ops act on
//! the synced `Page` (`peek`, `read`, `insert`, `write`, `splice`,
//! `prompt`, `goto`, `pages`, `draw`, `check`, `env`, `eval`,
//! `typeset`, `live`, `chat`, `self`, `focus`, `export`, `hash`);
//! renderer ops (`see`, `view`, `game`, `atlas`, …) either proxy to
//! the `--eyes` bridge or answer an explicit "no eyes" error — never
//! a faked result.

use crate::docs;
use crate::{behind_of, now_ms, rand_hex, thread_local, Core, Doc, Pos, Projection, ThreadRec};
use literate_eval::repl::Repl;
use literate_keeper::proto::{b64, unb64};
use literate_page::{Ink, Page, Point};
use literate_typeset::Typesetter;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::sync::Mutex;

const NO_EYES: &[&str] = &[
    "see", "read_ink", "view", "game", "world", "atlas", "record", "browse", "perf", "front", "cardat",
    "noteat", "media", "open", "back", "pick", "library", "resources", "resource", "flip",
];
/// Ops the app's social layer serves — real protocol, not yet ported.
const NO_SOCIAL: &[&str] =
    &["social", "friend", "invite", "party", "presence", "trophies"];

/// The ops context: the core plus the things ops need that aren't it.
pub struct Ops {
    pub core: Arc<Mutex<Core>>,
    /// The session repl `nina_eval` shares across calls. Arc'd so the
    /// `ws` pump — which owns a !Send `EvalPump` inside `spawn_blocking`
    /// — can reach it from its thread.
    pub repl: Arc<Mutex<Repl>>,
    /// Lazy — `Typesetter::new` builds fonts, only `typeset` pays it.
    pub typesetter: Mutex<Option<Typesetter>>,
    /// `--eyes <bridge>`: renderer ops proxy to a real tab's bridge.
    pub eyes: Option<String>,
}

pub fn new(core: Arc<Mutex<Core>>, eyes: Option<String>) -> Ops {
    Ops { core, repl: Arc::new(Mutex::new(Repl::new())), typesetter: Mutex::new(None), eyes }
}

pub(crate) fn arg_str(a: &Value, k: &str) -> Option<String> {
    a.get(k).and_then(Value::as_str).map(str::to_string)
}
fn arg_num(a: &Value, k: &str) -> Option<f64> {
    a.get(k).and_then(Value::as_f64)
}

/// Base-36, the alphabet `m.<at>.<rand>` meta keys pad `at` into.
fn b36(mut n: u64) -> String {
    if n == 0 {
        return "0".into();
    }
    let mut s = Vec::new();
    while n > 0 {
        s.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize]);
        n /= 36;
    }
    s.reverse();
    String::from_utf8(s).unwrap()
}

/// The access `self publish` gives a page when the caller names none:
/// public-read on a devnet, members-only on any other host.
// r[impl door.publish.default]
fn publish_default(devnet: bool) -> &'static str {
    if devnet { "read" } else { "none" }
}

/// Route one `{op, args}` — the bridge's whole job. Every result
/// passes the agent-mode compactor (🧾/agent-mode): a `by`-marked or
/// `mode:"agent"` request gets capped head-rows; errors and
/// `mode:"full"` pass through untouched.
pub async fn issue(ops: &Ops, op: &str, a: &Value) -> Result<Value, String> {
    // r[impl app.op-levels]
    if let Some(refusal) = crate::ophelp::level_gate(op, a) {
        return Err(refusal);
    }
    // 🚪/one-page-one-link items 4a/4b: a read-side op that fell back
    // to `cur()` flags it through the core; a doc receipt then says
    // `deprecated:"current"`. Mutating ops refuse in `target_mut`
    // before this flag can fire. Cleared before dispatch so a stale
    // flag can't mark a later op that named its page.
    {
        let mut c = ops.core.lock().await;
        c.last_op = std::time::Instant::now();
        c.implicit_current = false;
    }
    let mut res = dispatch(ops, op, a).await;
    if let Ok(v) = &mut res {
        let implicit = {
            let mut c = ops.core.lock().await;
            std::mem::take(&mut c.implicit_current)
        };
        stamp_synced(ops, v).await;
        if implicit && v.get("local").is_some() {
            if let Some(o) = v.as_object_mut() {
                o.insert(
                    "deprecated".into(),
                    json!("current: name your page — the implicit open doc goes away"),
                );
            }
        }
        crate::ophelp::compact(op, v, a);
    }
    res
}

/// Every receipt that names a doc (`local`) says whether the keeper has
/// all of that doc's writes: `synced: true`, or `synced: false` with
/// `pending` naming why the push failed. `ok` alone only ever meant
/// "committed on this body". A write whose push timed out used to read
/// exactly like one that landed.
// r[impl thin.receipt.synced]
async fn stamp_synced(ops: &Ops, v: &mut Value) {
    // Write receipts name the doc as `local`; page reads name it as `id`
    // (a local id: `p-…` or `library-…`, never a card's uuid).
    let local = v.get("local").and_then(Value::as_str).or_else(|| {
        v.get("id").and_then(Value::as_str).filter(|s| s.starts_with("p-") || s.starts_with("library-"))
    });
    let Some(local) = local.map(str::to_string) else { return };
    let (why, up) = {
        let c = ops.core.lock().await;
        (c.st.unsynced.get(&local).cloned(), c.link_up)
    };
    let sees = visible_to(ops, &local).await;
    if let Some(o) = v.as_object_mut() {
        o.insert("synced".into(), json!(why.is_none()));
        if let Some(w) = why {
            // 🚪/one-page-one-link spec item 5's offline words first:
            // "queued, not synced" is the fact the next reader needs.
            let p = if up {
                format!("not on the host yet ({w}); retrying every 15 s")
            } else {
                "offline: queued, not synced — retrying every 15 s".to_string()
            };
            o.insert("pending".into(), json!(p));
        }
        if let Some(s) = sees {
            o.insert("visible_to".into(), json!(s));
        }
    }
}

async fn dispatch(ops: &Ops, op: &str, a: &Value) -> Result<Value, String> {
    // canonical argument names and defaults, from the op table
    // (r[impl app.agent-args]); the browser's agentOp runs the same rule
    let normalized = crate::ophelp::normalize_args(op, a);
    let a = &normalized;
    lock_guard(ops, op, a).await?;
    if KEYED_OPS.contains(&op) && a.get("idempotency_key").is_some_and(|k| !k.is_null()) {
        return Box::pin(keyed_op(ops, op, a)).await;
    }
    match op {
        "help" => crate::ophelp::help_op(a),
        "status" => status(ops).await,
        "self" => self_op(ops, a).await,
        "become" | "person" => {
            self_op(ops, &json!({"op": "become", "name": a.get("name").cloned().unwrap_or(json!(""))}))
                .await
        }
        // `page` goes there first, as in the browser; the filters apply
        // to the open page too (C14)
        "read" => {
            if a.get("page").is_some_and(|p| !p.is_null()) {
                goto(ops, &json!({"page": a["page"]})).await?;
            }
            let mut v = read_current(ops).await?;
            filter_page(&mut v, a)?;
            Ok(v)
        }
        "readpage" | "read_page" => read_page(ops, a).await,
        // Delegation verbs are implemented in the self/person match
        // below, but they are bridge ops in their own right. Forward the
        // whole argument object with the verb restored; without this
        // routing `--invite` reaches `unknown op 'redeem'` before it can
        // spend the invitation.
        "yield" | "redeem" | "revoke" | "grants" => {
            let mut aa = a.clone();
            aa["op"] = json!(op);
            Box::pin(self_op(ops, &aa)).await
        }
        "peek" => peek(ops, a).await,
        "source" => source_op(ops, a).await,
        "check" => check(ops, a, false).await,
        "checksrc" => check(ops, a, true).await,
        "hash" => hash(ops, a).await,
        "env" => env(ops, a).await,
        "live" => live(ops, a).await,
        "eval" => eval(ops, a).await,
        // r[impl app.agent.ask]
        "ask" => ask(ops, a).await,
        "typeset" => typeset(ops, a).await,
        "write" | "write_card" => write(ops, a).await,
        "prompt" => prompt(ops, a).await,
        "splice" => splice(ops, a).await,
        "insert" | "insert_card" => insert(ops, a).await,
        "insert_once" => {
            if a.get("idempotency_key").is_none() {
                return Err("insert_once requires idempotency_key".into());
            }
            insert(ops, a).await
        },
        "copy_card" => copy_card(ops, a).await,
        "prop" => prop(ops, a).await,
        "batch" => Box::pin(batch(ops, a)).await,
        "report" => Box::pin(report(ops, a)).await,
        "putblob" => putblob(ops, a).await,
        "screenshare" => screenshare(ops, a).await,
        "getblob" => getblob(ops, a).await,
        "paper" => paper(ops, a).await,
        "table_append" => table_append(ops, a).await,
        "table_query" => table_query(ops, a).await,
        "memory_append" => memory_append(ops, a).await,
        "memory_search" => memory_search(ops, a).await,
        "memory_query" => memory_query(ops, a).await,
        "memory_window" => memory_window(ops, a).await,
        "memory_status" => memory_status(ops, a).await,
        "rekind" => rekind(ops, a).await,
        "delete" => delete(ops, a).await,
        "draw" => draw(ops, a).await,
        "strokes" => strokes(ops, a).await,
        "delete_strokes" => delete_strokes(ops, a).await,
        "focus" => focus(ops).await,
        "peers" => peers(ops).await,
        "goto" => goto(ops, a).await,
        // 🚪/one-page-one-link spec item 6, thin half: the six
        // Google-Docs ideas (docs/sharing-like-docs.md §5.8) —
        // create/read/write/share/access/copy/request. read/write
        // already take `page` everywhere; these are the additive verbs.
        // r[impl thin.op-six]
        "create" => create_op(ops, a).await,
        "share" => share_op(ops, a).await,
        "access" => access_op(ops, a).await,
        "copy" => copy_op(ops, a).await,
        "request" => request_op(ops, a).await,
        "import" => crate::importurl::import_op(ops, a).await,
        "project" => project(ops, a).await,
        "forget" => forget(ops, a).await,
        "orphans" => orphans(ops, a).await,
        "relay" => relay(ops, a).await,
        "lose" => lose(ops, a).await,
        "relayout" => relayout(ops, a).await,
        "pages" => pages(ops).await,
        "note" => note(ops, a).await,
        "inbox" => inbox(ops, a).await,
        "ack" => ack(ops, a).await,
        "export" => export(ops, a).await,
        "chat" => chat(ops, a).await,
        "send" => send_msg(ops, a).await,
        "messages" => messages(ops, a).await,
        "undo" | "redo" => Err(format!("thin: {op} isn't in the headless core yet")),
        // r[impl app.cmd.op]
        "command" => Err("thin: command runs the browser's command table; a thin has no chrome".into()),
        _ if NO_EYES.contains(&op) || op.starts_with("game_") => match eyes_proxy(ops, op, a).await {
            Some(r) => r,
            None => Err(format!(
                "thin: no eyes — `{op}` needs a live renderer; run with --eyes <bridge-url> to proxy a real tab"
            )),
        },
        _ if NO_SOCIAL.contains(&op) => Err(format!(
            "thin: `{op}` is social-surface, not served headlessly yet"
        )),
        // r[impl app.agent-op-unknown] — P-037: name the closest ops, point at `help`
        _ => Err(crate::ophelp::unknown_op_error(op)),
    }
}

/// Proxy one op to the `--eyes` bridge's `/agent/issue`. `None` means
/// no eyes configured.
async fn eyes_proxy(ops: &Ops, op: &str, a: &Value) -> Option<Result<Value, String>> {
    let base = ops.eyes.clone()?;
    let body = json!({"op": op, "args": a}).to_string();
    let url = format!("{}/agent/issue", base.trim_end_matches('/'));
    match crate::httpd::post_json(&url, &body).await {
        Ok(v) => match v.get("ok").and_then(Value::as_bool) {
            Some(true) => Some(Ok(v.get("result").cloned().unwrap_or(Value::Null))),
            Some(false) => Some(Err(v
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("eyes bridge refused")
                .to_string())),
            None => Some(Err("eyes bridge: bad reply".into())),
        },
        Err(e) => Some(Err(format!("eyes {url}: {e}"))),
    }
}

// ── doc access ────────────────────────────────────────────────────

/// The currently open doc's local id (`goto` sets it).
// r[impl sync.explicit-page]
async fn cur(ops: &Ops) -> Result<String, String> {
    let mut c = ops.core.lock().await;
    // 🚪/one-page-one-link item 4a: the implicit-open-doc path fired —
    // the receipt marks `deprecated:"current"` until 4b removes it.
    c.implicit_current = true;
    c.st.current.clone().ok_or_else(|| "no page open — `goto` a name first".into())
}

/// The doc an op commits to. An explicit `page`/`name` arg
/// resolves-or-refuses (P-017): a target the resolver can't reach
/// must error, never silently land on `current` — that silent fall
/// was the misland door behind I-011/I-018. No arg means `current` —
/// kept for read-side ops (`table_query`, `prompt {op:"read"}`,
/// `orphans`, `relay`); mutating ops call `target_mut` instead.
/// 🚪/one-page-one-link item 1: the local answered is the roster's
/// canonical doc, never a shadow binding — a `current` still pointing
/// at a stray the fold hasn't reached commits to the canonical doc.
// r[impl sync.one-local]
async fn target(ops: &Ops, a: &Value) -> Result<String, String> {
    let local = match arg_str(a, "page").or_else(|| arg_str(a, "name")) {
        Some(n) => resolve(ops, &n, false).await?.0,
        None => cur(ops).await?,
    };
    let c = ops.core.lock().await;
    Ok(match c.docs.get(&local).and_then(|d| canonical_of(&c, d)) {
        Some(canon) => canon,
        None => local,
    })
}

/// The doc a MUTATING op commits to. 🚪/one-page-one-link item 4b: the
/// `current` fallback is gone — a write that names no page refuses,
/// and the error names the fix.
// r[impl sync.explicit-page]
async fn target_mut(ops: &Ops, a: &Value) -> Result<String, String> {
    let n = arg_str(a, "page")
        .or_else(|| arg_str(a, "name"))
        .ok_or_else(|| "name the page: page: \"@owner/name\"".to_string())?;
    let local = resolve(ops, &n, false).await?.0;
    let c = ops.core.lock().await;
    Ok(match c.docs.get(&local).and_then(|d| canonical_of(&c, d)) {
        Some(canon) => canon,
        None => local,
    })
}

/// `f` over a bound doc's live `Page`. The event bus is cloned out
/// first — a doc borrow and a core borrow can't coexist (`c.emit`
/// under `c.docs.get_mut` is a double borrow).
pub(crate) async fn with_doc<R>(
    ops: &Ops,
    local: &str,
    f: impl FnOnce(&tokio::sync::broadcast::Sender<Value>, &mut Doc) -> Result<R, String>,
) -> Result<R, String> {
    let t = std::time::Instant::now();
    let mut c = ops.core.lock().await;
    crate::spans::mark("apply.lock", t);
    let bus = c.events.clone();
    let Some(doc) = c.docs.get_mut(local) else {
        return Err(format!("no doc '{local}'"));
    };
    let t = std::time::Instant::now();
    let out = f(&bus, doc);
    crate::spans::mark("apply.crdt", t);
    out
}

/// Note the last card a write touched (`focus` reports it).
async fn note_card(ops: &Ops, id: &str) {
    let mut c = ops.core.lock().await;
    c.last_card = Some(id.to_string());
}

/// The landing a write receipt names (P-011): the doc's own name, the
/// local binding the op committed to, and the roster it sealed under —
/// the three facts that catch a misrouted write at commit time.
fn landed(d: &Doc) -> (String, String, String) {
    (d.name.clone(), d.local.clone(), d.roster.clone())
}

/// One roster, one local (P-003): two docs can still end up bound to
/// the same roster — a `library-*` mirror beside the owner's doc, or
/// two shelf locals on one roster. `by_roster` names the canonical
/// binding; every sibling on that roster is a shadow. A shadow reads
/// whatever was served when it bound and can seal writes under a
/// forked head — the I-006/I-011 misland class. `None` means this doc
/// is the canonical binding, or the only one on its roster.
fn canonical_of(c: &Core, d: &Doc) -> Option<String> {
    if d.roster.is_empty()
        || !c
            .docs
            .values()
            .any(|o| o.local != d.local && o.roster == d.roster)
    {
        return None;
    }
    // `by_roster`'s pick is canonical — `bind_local` keeps it pointed
    // at an owned doc, so a map pick that is a `library-*` mirror with
    // an owned sibling on the roster is the divergence `prefer_owned`
    // already patches, and the owned sibling is canonical instead.
    // No usable map pick → owned sibling, then first-seen sibling.
    let canon = c
        .by_roster
        .get(&d.roster)
        .filter(|l| c.docs.contains_key(*l))
        .map(|l| {
            if l.starts_with("library-") {
                c.docs
                    .values()
                    .find(|o| o.roster == d.roster && !o.local.starts_with("library-"))
                    .map(|o| o.local.clone())
                    .unwrap_or_else(|| l.clone())
            } else {
                l.clone()
            }
        })
        .unwrap_or_else(|| {
            c.docs
                .values()
                .find(|o| o.local != d.local && o.roster == d.roster && !o.local.starts_with("library-"))
                .or_else(|| c.docs.values().find(|o| o.local != d.local && o.roster == d.roster))
                .map(|o| o.local.clone())
                .unwrap_or_else(|| d.local.clone())
        });
    (canon != d.local).then_some(canon)
}

/// `canonical_of` by local id — for receipts built after `with_doc`
/// hands its `&mut Doc` back.
async fn canon_of_local(ops: &Ops, local: &str) -> Option<String> {
    let c = ops.core.lock().await;
    c.docs.get(local).and_then(|d| canonical_of(&c, d))
}

/// Every receipt that names a doc also names its shadow state
/// (P-003's receipt half): `shadow:true, canonical:<local>` is the
/// tell that catches a second binding before someone writes through
/// it. Emitted on healthy bindings too — a field that only appears
/// on failure is a field nobody checks.
fn with_shadow(mut out: Value, canon: Option<String>) -> Value {
    out["shadow"] = json!(canon.is_some());
    out["canonical"] = canon.map(Value::String).unwrap_or(Value::Null);
    out
}

/// 🚪/one-page-one-link spec item 5: a write is refused before it
/// lands when the roster says you only read — "you can view, not
/// edit: request access". `role()` already folds in group transit and
/// the public floor, so `read` covers read members and anyone with a
/// public-read link, and `""` on a held roster means no access at
/// all. A roster the body doesn't hold can't be judged: the write
/// runs, and `push_or_err`/`synced:false` say where it really landed.
// r[impl thin.write.refusal]
async fn require_write_role(ops: &Ops, local: &str) -> Result<(), String> {
    let (name, roster, role, held) = {
        let c = ops.core.lock().await;
        // P-032: a projected doc's cards are its fold's output —
        // read-only to everyone but its fold, code cards included (the
        // fold's own source). Detach to edit, re-declare to re-arm.
        if let Some(p) = c.projections.get(local) {
            let at = c
                .docs
                .get(local)
                .map(|d| d.name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| local.to_string());
            return Err(format!(
                "'{at}' is a projection of '{}' — read-only to everyone but its fold. `project {{page, detach: true}}` releases the binding to edit it",
                p.upstream_name
            ));
        }
        let Some(d) = c.docs.get(local) else { return Ok(()) };
        if d.roster.is_empty() {
            return Ok(());
        }
        (d.name.clone(), d.roster.clone(), c.role(&d.roster), c.view(&d.roster).is_some())
    };
    let at = if name.is_empty() { format!("roster {:.8}", roster) } else { name };
    match write_refusal(&role, held, &at) {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// The refusal a write earns for (`role`, `held`): `read` is a member
/// or a public-read visitor, `""` on a held roster is no access at
/// all, and a roster the body doesn't hold returns `None` — unjudged,
/// the write runs and the push answers.
fn write_refusal(role: &str, held: bool, at: &str) -> Option<String> {
    match (role, held) {
        ("read", _) => Some(format!("you can view '{at}', not edit — request access")),
        ("", true) => Some(format!("you don't have access to '{at}' — request access")),
        _ => None,
    }
}

/// 🚪/one-page-one-link spec item 5: the plain-words "who can see this
/// page" on a doc receipt (`docs/sharing-like-docs.md` §5.6): "just
/// you" on a rosterless local, "you and @fable" on a members page,
/// "anyone with the link" under a public floor. Other members'
/// handles come from one batched keeper lookup when linked; offline
/// or handleless members degrade to `p:<id8>` slots, and `g:` members
/// count as "a group". A roster the body doesn't hold says so.
// r[impl thin.receipt.visible-to]
async fn visible_to(ops: &Ops, local: &str) -> Option<String> {
    let (roster, me, view, linked) = {
        let c = ops.core.lock().await;
        let d = c.docs.get(local)?;
        let roster = d.roster.clone();
        let view = if roster.is_empty() { None } else { c.view(&roster) };
        (roster, c.person.clone(), view, c.link_up)
    };
    if roster.is_empty() {
        return Some("just you".into());
    }
    let v = view?;
    match v.get("access").and_then(Value::as_str).unwrap_or("none") {
        "read" => return Some("anyone with the link (view)".into()),
        "write" => return Some("anyone with the link (edit)".into()),
        _ => {}
    }
    let others = member_people(&v)
        .into_iter()
        .filter(|p| Some(p.as_str()) != me.as_deref())
        .collect::<Vec<_>>();
    let mut named: Vec<(String, String)> = Vec::new();
    if linked && !others.is_empty() {
        if let Ok(v) = Core::lookup(&ops.core, vec![], others.clone()).await {
            for r in v.get("recs").and_then(Value::as_array).into_iter().flatten() {
                let p = r
                    .get("person")
                    .or_else(|| r.get("id"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if let Some(h) = r.get("handle").and_then(Value::as_str) {
                    named.push((p.to_string(), format!("@{h}")));
                }
            }
        }
    }
    Some(visible_to_words(&v, &others, &named))
}

/// The `p:` principals in a roster view's member list (`g:` members
/// count separately — a group is "a group", never a person).
fn member_people(v: &Value) -> Vec<String> {
    v.get("members")
        .and_then(Value::as_array)
        .map(|ms| {
            ms.iter()
                .filter_map(|m| {
                    m.get("principal")
                        .and_then(Value::as_str)
                        .and_then(|p| p.strip_prefix("p:").map(str::to_string))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// `you` plus the labels a members-only view earns, in plain words.
/// `others` are the member persons that aren't the holder; `named`
/// maps person id → "@handle" for the ones the keeper could name.
fn visible_to_words(v: &Value, others: &[String], named: &[(String, String)]) -> String {
    let mut labels = vec!["you".to_string()];
    for p in others {
        labels.push(
            named
                .iter()
                .find(|(id, _)| id == p)
                .map(|(_, h)| h.clone())
                .unwrap_or_else(|| format!("p:{:.8}", p)),
        );
    }
    let groups = v
        .get("members")
        .and_then(Value::as_array)
        .map(|ms| {
            ms.iter()
                .filter(|m| {
                    m.get("principal")
                        .and_then(Value::as_str)
                        .is_some_and(|p| p.starts_with("g:"))
                })
                .count()
        })
        .unwrap_or(0);
    for _ in 0..groups {
        labels.push("a group".into());
    }
    if labels == ["you"] {
        "just you".into()
    } else {
        labels.join(" and ")
    }
}

/// A card ref (`index` number or `id` string) → card id.
fn card_id(doc: &Doc, sel: &Value) -> Result<String, String> {
    let cards = doc.page.cards();
    match sel {
        Value::Number(n) => {
            let i = n.as_u64().unwrap_or(usize::MAX as u64) as usize;
            cards.get(i).map(|c| c.id.clone()).ok_or_else(|| format!("no card #{i}"))
        }
        Value::String(s) => {
            // A string is an id or a unique id prefix, never guessed to
            // be an index: `51496661` is a real card's prefix. An index is
            // a JSON number or the explicit tag `#3` (host/OPCONTRACT.md).
            if let Some(i) = s.strip_prefix('#').and_then(|n| n.parse::<usize>().ok()) {
                cards.get(i).map(|c| c.id.clone()).ok_or_else(|| format!("no card #{i} ({} cards)", cards.len()))
            } else if cards.iter().any(|c| c.id == *s) {
                Ok(s.clone())
            } else {
                // The floor cites 8-char prefixes (`card e9289b56`); a
                // prefix resolves when exactly one card's id starts with
                // it, and a two-way match refuses with both full ids.
                let hits: Vec<&str> = cards
                    .iter()
                    .map(|c| c.id.as_str())
                    .filter(|id| id.starts_with(s.as_str()))
                    .collect();
                match hits.len() {
                    0 => Err(format!("no card '{s}'")),
                    1 => Ok(hits[0].to_string()),
                    _ => Err(format!("ambiguous '{s}': {}", hits.join(", "))),
                }
            }
        }
        _ => Err("card: an id, a unique id prefix, an index number, or `#N`".into()),
    }
}

/// One card as the row every read path emits — readpage, export, and
/// the fold's `ProjRow` all share this shape. Every field the card
/// stores rides it: nothing a card can hold drops silently on a read
/// (the `m` skew and `crop` rect were the last two that did).
/// `m`/`crop`/`script`/`props` ride only when set, the way `script` and
/// `props` always have — absent means unset.
// r[impl app.agent-read-complete]
fn card_row(c: &literate_page::Card) -> Value {
    let mut v = json!({"id": c.id, "kind": c.kind, "text": c.text,
           "x": c.x, "y": c.y, "w": c.w, "h": c.h, "rot": c.rot,
           "hidden": c.hidden, "internal": c.internal});
    if let Some(m) = c.m {
        v["m"] = json!(m);
    }
    if let Some(crop) = c.crop {
        v["crop"] = json!(crop);
    }
    // HC2: a card's own script and properties ride its row
    if !c.script.is_empty() {
        v["script"] = json!(c.script);
    }
    if !c.props.is_empty() {
        v["props"] = json!(c.props);
    }
    v
}

/// The page's ink strokes as rows. Ink is not a card — reads used to
/// hide it entirely, and a bot drawing a comic could not prove its
/// strokes landed (market I-002). `head` caps each stroke's [x, y]
/// trace at 512 points; `points` is the full count so a truncated read
/// is visibly truncated.
fn ink_rows(page: &literate_page::Page) -> Vec<Value> {
    page.strokes()
        .unwrap_or_default()
        .into_iter()
        .map(|s| {
            let total = s.points.len();
            json!({"kind": "ink", "id": s.id, "layer": s.layer,
                   "color": s.color, "brush": s.brush, "size": s.size,
                   "erase": s.erase, "points": total,
                   "head": s.points.iter().take(512)
                       .map(|p| json!([p.x, p.y])).collect::<Vec<_>>()})
        })
        .collect()
}

/// A doc as `agentRead` shaped JSON. `canon` is `canonical_of`'s
/// answer for this doc — `Some` means it is a shadow binding.
fn doc_json(doc: &Doc, name: &str, canon: Option<String>) -> Value {
    let cards: Vec<Value> = doc
        .page
        .cards()
        .into_iter()
        .enumerate()
        .map(|(index, c)| {
            let mut v = card_row(&c);
            v["index"] = json!(index);
            v
        })
        .collect();
    json!({
        "page": name,
        "id": doc.local,
        "roster": doc.roster,
        "shadow": canon.is_some(),
        "canonical": canon,
        "cards": cards,
        "ink": ink_rows(&doc.page),
        "own": doc.page.source().unwrap_or_default(),
    })
}

/// Push a doc's pending ops. A keeper deny means the roster refused
/// the write — that must reach the caller (a revoked delegate getting
/// `ok: true` on refused work is the journal-pile lie again).
/// Transport failures are saved in `unsynced` and retried (`retry_unsynced`).
async fn push_or_err(ops: &Ops, local: &str) -> Result<(), String> {
    if let Err(e) = Core::push(&ops.core, local).await {
        let transport = e.contains("timed out")
            || e.contains("dropped")
            || e.contains("link")
            || e.contains("send");
        let mut c = ops.core.lock().await;
        c.st.unsynced.insert(local.to_string(), e.clone());
        // Save the doc too: an unpushed write must survive a restart, or
        // the retry finds nothing to send and the card is gone.
        c.save_doc(local);
        c.persist();
        c.emit(json!({"type":"doc","kind":"push-deferred","page":local,"error":e}));
        drop(c);
        if !transport {
            return Err(format!("push refused: {e}"));
        }
    }
    Ok(())
}

// ── status / self ─────────────────────────────────────────────────

async fn status(ops: &Ops) -> Result<Value, String> {
    let c = ops.core.lock().await;
    let (page, id) = c
        .st
        .current
        .as_deref()
        .and_then(|l| c.docs.get(l).map(|d| (d.name.clone(), l.to_string())))
        .unwrap_or_default();
    Ok(json!({
        "thin": true,
        "link": c.link_up,
        "host": c.host_person,
        "hostName": c.host_name,
        "device": c.device(),
        "person": c.person,
        "name": c.who.name,
        "page": page, "id": id,
        "self": { "person": c.person, "own": c.person.is_some() },
    }))
}

async fn self_op(ops: &Ops, a: &Value) -> Result<Value, String> {
    match arg_str(a, "op").as_deref().unwrap_or("status") {
        "status" => {
            let (person, name, local_handle, linked) = {
                let c = ops.core.lock().await;
                (c.person.clone(), c.who.name.clone(), c.st.handle.clone(), c.link_up)
            };
            let Some(p) = person else {
                return Ok(json!({"person": null, "own": false}));
            };
            let mut handles: Vec<String> = local_handle.iter().map(|h| format!("@{h}")).collect();
            // `st.handle` remembers only a claim made on this device —
            // a live record claimed elsewhere still resolves @name for
            // the floor. Ask the keeper what our person actually holds.
            // `claim` says what that answer was: `held` (the keeper
            // lists a handle for us), `lapsed` (it answered and lists
            // none, though this device claimed one) or `pending` (no
            // answer: link down or the lookup failed). In run 39 a
            // dropped claim read only as `handles: []`.
            // r[impl link.claim]
            let mut keeper_handles: Option<Vec<String>> = None;
            if linked {
                if let Ok(v) = Core::lookup(&ops.core, vec![], vec![p.clone()]).await {
                    let mut seen = Vec::new();
                    if let Some(rs) = v.get("recs").and_then(Value::as_array) {
                        for r in rs {
                            if let Some(h) = r.get("handle").and_then(Value::as_str) {
                                let at = format!("@{h}");
                                if !handles.contains(&at) {
                                    handles.push(at.clone());
                                }
                                seen.push(at);
                            }
                        }
                    }
                    keeper_handles = Some(seen);
                }
            }
            let claim = match &keeper_handles {
                None => "pending",
                Some(hs) if !hs.is_empty() => "held",
                Some(_) if local_handle.is_some() => "lapsed",
                Some(_) => "none",
            };
            let link = ops.core.lock().await.link_report();
            Ok(json!({"person": p, "name": name, "handles": handles, "own": true, "claim": claim, "link": link}))
        }
        // 🔒/bridge-auth: the keycard secret never crosses HTTP. The
        // answer is a fingerprint; `save: true` escrows the secret to
        // `<state dir>/self/keycard` (mode 0600), written by the thin
        // itself, and never overwrites an escrow already there.
        // r[impl privacy.bridge.keycard]
        "keycard" => {
            let c = ops.core.lock().await;
            let Some(kc) = c.kr.keycard_hex() else {
                return Ok(json!({"keycard": null, "held": false, "why": "already forgotten (saved) or none held"}));
            };
            let fp = literate_seal::hex_lower(&blake3::hash(kc.as_bytes()).as_bytes()[..8]);
            if a.get("save").and_then(Value::as_bool) != Some(true) {
                return Ok(json!({"held": true, "fingerprint": fp,
                    "how": "the secret never crosses the bridge; `save: true` escrows it to self/keycard beside the state file"}));
            }
            let dir = c.path.parent().map(|p| p.join("self")).unwrap_or_else(|| "self".into());
            let path = dir.join("keycard");
            if path.exists() {
                let same = std::fs::read_to_string(&path).map(|t| t.trim() == kc).unwrap_or(false);
                return Ok(json!({"held": true, "fingerprint": fp, "saved": path.display().to_string(), "fresh": false, "same": same}));
            }
            std::fs::create_dir_all(&dir).map_err(|e| format!("keycard escrow {}: {e}", dir.display()))?;
            let mut o = std::fs::OpenOptions::new();
            o.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                o.mode(0o600);
            }
            use std::io::Write;
            o.open(&path)
                .and_then(|mut f| f.write_all(kc.as_bytes()))
                .map_err(|e| format!("keycard escrow {}: {e}", path.display()))?;
            Ok(json!({"held": true, "fingerprint": fp, "saved": path.display().to_string(), "fresh": true}))
        }
        "become" => {
            let name = arg_str(a, "name")
                .filter(|n| !n.trim().is_empty())
                .ok_or("become needs `name` — the person to mint")?;
            let person = docs::ensure_person(&ops.core, &name).await?;
            docs::sync_pass(&ops.core).await.ok();
            let c = ops.core.lock().await;
            Ok(json!({"person": person, "name": name, "own": true, "link": c.link_up}))
        }
        // 🔒/open-door layer 0: who may note this person. `from` is
        // "anyone", a roster id, or a page name whose roster's members
        // may note. The keeper refuses everyone else, naming the rule.
        // r[impl door.notes.policy]
        "notes" => {
            let from = arg_str(a, "from").ok_or("notes needs `from`: \"anyone\", a roster id, or a page name")?;
            let roster = match from.trim() {
                "anyone" => None,
                r if r.len() == 64 && r.bytes().all(|b| b.is_ascii_hexdigit()) => Some(r.to_string()),
                pg => Some(roster_for(ops, pg).await?),
            };
            Core::append_with(&ops.core, |c| {
                let op = c.kr.set_notes(roster.as_deref(), now_ms())?;
                serde_json::from_str(&op).map_err(|e| e.to_string())
            })
            .await?;
            Ok(json!({"ok": true, "notes_from": roster.clone().map(Value::from).unwrap_or(json!("anyone")),
                      "why": roster.as_ref().map(|_| "only members of that roster can note you now; the keeper refuses the rest and names the rule")}))
        }
        "claim" => {
            let h = arg_str(a, "handle").ok_or("claim needs `handle`")?;
            Core::claim_handle(&ops.core, &h, false).await?;
            Box::pin(self_op(ops, &json!({"op":"status"}))).await
        }
        "publish" => {
            let name = arg_str(a, "name").ok_or("publish needs `name`")?;
            // A publish binds a name to a roster for everyone who reads
            // it, so it names its page like any mutating op. It once
            // fell back to `current`, and `@devon/comic-twins-1` came
            // to name the market (🧪/sync-dst finding 5).
            // r[impl sync.explicit-page]
            // r[impl sync.model.name]
            let pg = arg_str(a, "page")
                .ok_or_else(|| format!("name the page: page: \"@owner/name\" (publish {name} binds that page)"))?;
            // `frozen: true` publishes a snapshot: a new doc seeded from
            // the page as it is now. The name binds the snapshot, so a
            // later edit of the page stays where it was made until the
            // next publish. Without it the name binds the live page, as
            // a shared board needs.
            // r[impl share.publish.frozen]
            let frozen = a.get("frozen").and_then(Value::as_bool).unwrap_or(false);
            let source = roster_for(ops, &pg).await?;
            let snapshot = if frozen { Some(freeze_for_publish(ops, &pg, &name).await?) } else { None };
            let roster = snapshot.as_ref().map(|s| s.1.clone()).unwrap_or_else(|| source.clone());
            let me = ops.core.lock().await.who.name.clone();
            // Publishing means "others may read this", as it does in the
            // browser (publishing.ts stamps a public floor on a page that
            // has none). A name alone left every thin-published page
            // private: a visitor got "isn't shared with you". `access`
            // picks the floor; "none" publishes the name only.
            // 🔒/open-door layer 0: on a public host a published page stays
            // members-only unless `access` asks for more; only a devnet
            // keeper (its hi says so) makes publish mean public-read.
            // r[impl door.publish.default]
            let devnet = ops.core.lock().await.host_devnet;
            let asked = arg_str(a, "access");
            let defaulted = asked.is_none();
            let want = asked.unwrap_or_else(|| publish_default(devnet).into());
            let had = {
                let c = ops.core.lock().await;
                c.kr.view(&roster)
                    .ok()
                    .and_then(|v| serde_json::from_str::<Value>(&v).ok())
                    .and_then(|v| v.get("access").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_else(|| "none".into())
            };
            let access = if had == "none" && want != "none" {
                Core::append_with(&ops.core, |c| {
                    let op = c.kr.set_public(&roster, &want, now_ms())?;
                    serde_json::from_str(&op).map_err(|e| e.to_string())
                })
                .await?;
                want.clone()
            } else {
                had
            };
            Core::publish_name(&ops.core, &name, &roster).await?;
            // Names are person-scoped — `market` published under devon
            // resolves for others only as `devon/market`. Say so in the
            // receipt, or the next agent repeats the bare-name gotcha.
            let canon = name.trim().to_lowercase();
            let mut r = json!({"ok": true, "name": canon, "roster": roster, "access": access,
                      "share": if me.is_empty() { json!(null) } else { json!(format!("@{me}/{canon}")) }});
            if let Some((snap_name, _, retired)) = &snapshot {
                r["frozen"] = json!(true);
                r["source"] = json!(source);
                r["snapshot"] = json!(snap_name);
                r["retired"] = json!(retired);
            }
            if defaulted && !devnet && access == "none" {
                r["why"] = json!("this host is not a devnet: the page is members-only; pass access:\"read\" to open it");
            }
            Ok(r)
        }
        // ── yield: hand over the keys ──────────────────────────────
        // Scoped task takeover on existing wire primitives:
        // `yield` mints a bearer link on a page roster (`AddLink`),
        // `redeem` spends it (`Redeem` signed `Signer::Link`), and
        // `revoke` kills a live link or ejects a member
        // (`RemoveLink`/`Set{role:None}` + rotation — enforcement is
        // the roster's key rotation, not a UI label). `grants` lists
        // who could write and what tickets are out.
        "yield" => {
            let name = arg_str(a, "page")
                .or_else(|| arg_str(a, "roster"))
                .ok_or("yield needs `page` or `roster`")?;
            let role = arg_str(a, "role").unwrap_or_else(|| "write".into());
            let uses = a.get("uses").and_then(Value::as_u64).unwrap_or(0) as u32;
            let exp = a.get("exp").and_then(Value::as_u64).unwrap_or(0);
            let (local, roster) = {
                let r = roster_for(ops, &name).await?;
                // Ticket `n` carries the page's local id so the
                // redeemer binds the same doc — same field as
                // session.linkTicket.
                let local = {
                    let c = ops.core.lock().await;
                    c.by_roster.get(&r).cloned().unwrap_or_default()
                };
                (local, r)
            };
            let made: Value = {
                let mut c = ops.core.lock().await;
                serde_json::from_str(
                    &c.kr
                        .add_link(&roster, &role, exp, uses, false, now_ms())
                        .map_err(|e| e)?,
                )
                .map_err(|e| e.to_string())?
            };
            let op = made.get("op").cloned().ok_or("add_link gave no op")?;
            let link = made
                .get("link")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let secret = made
                .get("secret")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            Core::append(&ops.core, vec![op]).await?;
            let host = {
                let c = ops.core.lock().await;
                c.host_id.clone()
            };
            let ticket = format!(
                "link.{}",
                b64u(
                    json!({"k":"link","h":host,"r":roster,"s":secret,"n":local})
                        .to_string()
                        .as_bytes(),
                )
            );
            Ok(json!({
                "ok": true, "roster": roster, "link": link, "role": role,
                "uses": uses, "exp": exp, "ticket": ticket,
            }))
        }
        "redeem" => {
            let tk = arg_str(a, "ticket")
                .or_else(|| arg_str(a, "link"))
                .ok_or("redeem needs `ticket`")?;
            let (roster, secret, local) = if let Some((k, rest)) = tk.split_once('.') {
                if k != "link" {
                    return Err("redeem needs a link ticket".into());
                }
                let bytes = b64u_decode(rest).ok_or("bad ticket payload")?;
                let t: Value =
                    serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
                (
                    t.get("r").and_then(Value::as_str).unwrap_or("").to_string(),
                    t.get("s").and_then(Value::as_str).unwrap_or("").to_string(),
                    t.get("n").and_then(Value::as_str).unwrap_or("").to_string(),
                )
            } else {
                (
                    arg_str(a, "roster")
                        .or_else(|| arg_str(a, "page"))
                        .ok_or("redeem needs `roster` or `page` with a bare secret")?,
                    tk.clone(),
                    String::new(),
                )
            };
            Core::roster_known(&ops.core, &roster).await;
            let op = {
                let mut c = ops.core.lock().await;
                let v: Value = serde_json::from_str(
                    &c.kr.redeem(&roster, &secret, now_ms()).map_err(|e| e)?,
                )
                .map_err(|e| e.to_string())?;
                v
            };
            Core::append(&ops.core, vec![op]).await?;
            // `n` names the doc to bind — after redeeming we're a
            // member, so the serve will land. The bound local is the
            // held doc when one already serves this roster (one local
            // per roster), never a second mint.
            let local = if local.is_empty() {
                local
            } else {
                open_doc(ops, &local, &roster, &local).await?
            };
            let canon = if local.is_empty() {
                None
            } else {
                canon_of_local(ops, &local).await
            };
            Ok(with_shadow(json!({"ok": true, "member": roster, "local": local}), canon))
        }
        "revoke" => {
            let name = arg_str(a, "page")
                .or_else(|| arg_str(a, "roster"))
                .ok_or("revoke needs `page` or `roster`")?;
            let roster = roster_for(ops, &name).await?;
            // privacy G6: `redeemers: true` also removes every person who
            // joined through the link, one ordinary member removal each,
            // before the link itself. Off by default: a link's redeemers
            // stay members unless the caller says so.
            // r[impl privacy.link.redeemers]
            let mut gone = Vec::new();
            if let (Some(link), Some(true)) = (arg_str(a, "link"), a.get("redeemers").and_then(Value::as_bool)) {
                let persons: Vec<String> = {
                    let c = ops.core.lock().await;
                    serde_json::from_str(&c.kr.link_redeemers(&roster, &link)?).map_err(|e| e.to_string())?
                };
                for p in persons {
                    let principal = format!("p:{p}");
                    let raw = build_fetching(ops, |c| c.kr.remove_member(&roster, &principal, now_ms())).await?;
                    let op: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
                    Core::append(&ops.core, vec![op]).await?;
                    gone.push(p);
                }
            }
            let raw = if let Some(link) = arg_str(a, "link") {
                build_fetching(ops, |c| c.kr.remove_link(&roster, &link, now_ms())).await?
            } else if let Some(m) = arg_str(a, "member") {
                // Bare person id → `p:` principal form.
                let p = if m.contains(':') { m } else { format!("p:{m}") };
                build_fetching(ops, |c| c.kr.remove_member(&roster, &p, now_ms())).await?
            } else {
                return Err("revoke needs `link` or `member`".into());
            };
            let op: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
            Core::append(&ops.core, vec![op]).await?;
            Ok(json!({"ok": true, "roster": roster, "revoked": true, "redeemers_removed": gone}))
        }
        "grants" => {
            let name = arg_str(a, "page")
                .or_else(|| arg_str(a, "roster"))
                .ok_or("grants needs `page` or `roster`")?;
            let roster = roster_for(ops, &name).await?;
            Core::roster_known(&ops.core, &roster).await;
            let c = ops.core.lock().await;
            let v: Value = serde_json::from_str(
                &c.kr.roster_view(&roster).map_err(|e| e)?,
            )
            .map_err(|e| e.to_string())?;
            Ok(v)
        }
        "recover" => {
            // `keycard.<b64u-json{k,h,r,s}>` or bare keycard hex.
            let tk = arg_str(a, "keycard")
                .or_else(|| arg_str(a, "ticket"))
                .ok_or("recover needs a keycard or ticket")?;
            let tk = tk
                .rsplit_once("t=")
                .map(|(_, t)| t.split('&').next().unwrap_or(""))
                .unwrap_or(&tk)
                .to_string();
            let (person, secret) = if let Some((k, rest)) = tk.split_once('.') {
                let json_bytes = b64u_decode(rest).ok_or("bad ticket payload")?;
                let t: Value =
                    serde_json::from_slice(&json_bytes).map_err(|e| e.to_string())?;
                if k != "keycard" || t.get("k").and_then(Value::as_str) != Some("keycard") {
                    return Err("recover needs a keycard ticket".into());
                }
                (
                    t.get("r").and_then(Value::as_str).unwrap_or("").to_string(),
                    t.get("s").and_then(Value::as_str).unwrap_or("").to_string(),
                )
            } else {
                // Bare keycard hex: just the secret — `args.person`
                // names the roster to recover against.
                (arg_str(a, "person").unwrap_or_default(), tk.clone())
            };
            // `kr.recover` reads the person's roster; a fresh thin
            // holds none, so the roster must be fetched first —
            // `roster_known` watches it and waits one serve.
            if !person.is_empty() {
                Core::roster_known(&ops.core, &person).await;
            }
            let person = {
                let mut c = ops.core.lock().await;
                let who_name = c.who.name.clone();
                let raw = c
                    .kr
                    .recover(&person, &secret, &who_name, now_ms())
                    .map_err(|e| e)?;
                let op: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
                let me = c.kr.person().ok_or("recover ran but no person came of it")?;
                c.person = Some(me.clone());
                c.st.person = Some(me.clone());
                c.watch(&me);
                c.flush_watches();
                (me, op)
            };
            Core::append(&ops.core, vec![person.1]).await?;
            docs::sync_pass(&ops.core).await.ok();
            Ok(json!({"person": person.0, "own": true, "recovered": true}))
        }
        "sync" => {
            let mut c = ops.core.lock().await;
            let lost_rosters: Vec<String> = c.st.lost.keys().cloned().collect();
            for r in &lost_rosters {
                c.lost_trim(r);
            }
            let lost_of = c.st.lost.clone();
            // role(&self) can't run mid-`docs` borrow — collect first.
            let rosters: Vec<String> =
                c.docs.values().map(|d| d.roster.clone()).collect();
            let mut meta: std::collections::HashMap<String, (String, bool)> =
                std::collections::HashMap::new();
            for r in rosters {
                meta.insert(r.clone(), (c.role(&r), c.subs.contains_key(&r)));
            }
            // P-003: which local each roster's canonical binding is —
            // a binding listed here with `canonical` naming a sibling
            // is a shadow, not a door to write through.
            let canons: std::collections::HashMap<String, Option<String>> = c
                .docs
                .values()
                .map(|d| (d.local.clone(), canonical_of(&c, d)))
                .collect();
            let mut pages = Vec::new();
            let mut lag: Vec<(String, String)> = Vec::new();
            let mut offers: Vec<(String, String, Vec<u64>)> = Vec::new();
            let mut forks: Vec<Value> = Vec::new();
            {
                let Core { docs, subs, stalls, .. } = &mut *c;
                for d in docs.values_mut() {
                    let known =
                        subs.get(&d.roster).map(|s| s.known.clone()).unwrap_or_default();
                    let (role, served) = meta.get(&d.roster).cloned().unwrap_or_default();
                    let canon = canons.get(&d.local).cloned().unwrap_or_default();
                    let behind = behind_of(&mut d.page, &known);
                    // 🔗/orphan-relay: a stall the keeper cannot serve
                    // is a fork; name the peers to relay.
                    // r[impl sync.fork.detect]
                    let stall = stalls.report(&d.local, &mut d.page, &known);
                    let forked = stall.as_ref().is_some_and(|s| s["forked"] == json!(true));
                    if forked {
                        forks.push(json!({"page": d.name, "roster": d.roster, "peers": stall.as_ref().map(|s| s["orphan_peers"].clone())}));
                    }
                    // 🔗/orphan-relay: peers this copy holds beyond the
                    // sealed log that this body did not author — offer
                    // their ops to the roster's admin.
                    // r[impl sync.fork.relay.auto]
                    if !d.roster.is_empty() && canon.is_none() {
                        let kv = literate_page::Page::vv_from_bytes(&known).unwrap_or_default();
                        let own = d.page.peer_id();
                        let foreign: Vec<u64> = d
                            .page
                            .oplog_vv()
                            .iter()
                            .filter(|(p, c)| **p != own && **c > kv.get(*p).copied().unwrap_or(0))
                            .map(|(p, _)| *p)
                            .collect();
                        if !foreign.is_empty() {
                            offers.push((d.local.clone(), d.roster.clone(), foreign));
                        }
                    }
                    // A shadow reports its lag but never heals —
                    // imports land on the canonical binding, so its
                    // gap is permanent and resubbing for it is churn.
                    if behind > 0 && canon.is_none() {
                        lag.push((d.local.clone(), d.roster.clone()));
                    }
                    pages.push(json!({
                        "id": d.local, "page": d.name, "roster": d.roster,
                        "role": role,
                        "served": served,
                        "ahead": d.page.has_ops_beyond(&known),
                        "behind": behind,
                        "shadow": canon.is_some(),
                        "canonical": canon,
                        "forked": forked,
                        "stall": stall,
                        "lost": lost_of.get(&d.roster).cloned().unwrap_or_default(),
                    }));
                }
            }
            // P-009: a doc the sealed log is ahead of gets the bounded
            // heal — replay held envs, resub from the log's start if
            // the gap still stands. `healed` names which rosters the
            // resub was asked for.
            let mut healed = Vec::new();
            for (local, roster) in lag {
                if c.heal_behind(&local, &roster) {
                    healed.push(roster);
                }
            }
            let linked = c.link_up;
            // 🔗/orphan-relay drain: posts a holder sent land in
            // `orel_in`; seal their bytes for the keeper when we're
            // the roster's admin. The import is idempotent — a
            // duplicate post is a no-op.
            // r[impl sync.fork.relay.auto]
            let orel = std::mem::take(&mut c.orel_in);
            drop(c);
            for m in orel {
                let (Some(roster), Some(b64b)) = (
                    m.get("roster").and_then(Value::as_str).map(str::to_string),
                    m.get("bytes").and_then(Value::as_str),
                ) else {
                    continue;
                };
                let Ok(bytes) = unb64(b64b) else { continue };
                if ops.core.lock().await.role(&roster) != "admin" {
                    continue;
                }
                let local = {
                    let c = ops.core.lock().await;
                    c.docs
                        .iter()
                        .find(|(_, d)| d.roster == roster)
                        .map(|(l, _)| l.clone())
                };
                let Some(local) = local else { continue };
                if with_doc(ops, &local, |_, d| {
                    d.page.import_update(&bytes).map_err(|e| e.to_string())
                })
                .await
                .is_ok()
                {
                    let _ = Core::put_delta(&ops.core, &roster, &bytes).await;
                }
            }
            // 🔗/orphan-relay offer: a copy holding ops the admin
            // lacks offers them — a sealed post to the admin's inbox,
            // or a direct seal when the admin is this body.
            for (local, roster, peers) in offers {
                if let Err(e) = offer_orphans(ops, &local, &roster, &peers).await {
                    tracing::warn!("orphan-relay offer {roster:.8}: {e}");
                }
            }
            Ok(json!({"connected": linked, "sync": pages, "healed": healed, "forks": forks}))
        }
        other => Err(format!("self: unknown op '{other}'")),
    }
}

fn b64u_decode(s: &str) -> Option<Vec<u8>> {
    // URL-safe base64 without padding (`unb64u` in session.ts) —
    // restore the alphabet and the padding `nopad` strips.
    let mut fixed = s.replace('-', "+").replace('_', "/");
    while fixed.len() % 4 != 0 {
        fixed.push('=');
    }
    data_encoding::BASE64.decode(fixed.as_bytes()).ok()
}

fn b64u(b: &[u8]) -> String {
    data_encoding::BASE64URL_NOPAD.encode(b)
}

/// `page` name or a 64-hex roster id → roster id.
pub(crate) async fn roster_for(ops: &Ops, name: &str) -> Result<String, String> {
    let n = name.trim();
    if n.len() == 64 && n.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return Ok(n.to_string());
    }
    resolve(ops, n, false).await.map(|(_, r)| r)
}

// ── reads ─────────────────────────────────────────────────────────

async fn read_current(ops: &Ops) -> Result<Value, String> {
    let local = cur(ops).await?;
    let canon = canon_of_local(ops, &local).await;
    let mut v = with_doc(ops, &local, |_, d| Ok(doc_json(d, &d.name.clone(), canon))).await?;
    stamp_projection(ops, &local, &mut v).await;
    Ok(v)
}

pub(crate) async fn read_page(ops: &Ops, a: &Value) -> Result<Value, String> {
    let want = arg_str(a, "page").or_else(|| arg_str(a, "name"));
    let local = match want {
        Some(w) => resolve(ops, &w, false).await?.0,
        None => cur(ops).await?,
    };
    let canon = canon_of_local(ops, &local).await;
    let mut v = with_doc(ops, &local, |_, d| Ok(doc_json(d, &d.name.clone(), canon))).await?;
    stamp_projection(ops, &local, &mut v).await;
    filter_page(&mut v, a)?;
    Ok(v)
}

/// P-032: a read of a projected doc says so — `projection: {upstream,
/// as_of?, error?}` beside the card rows.
async fn stamp_projection(ops: &Ops, local: &str, v: &mut Value) {
    let p = {
        let c = ops.core.lock().await;
        c.projections
            .get(local)
            .map(|p| (p.upstream_name.clone(), p.as_of, p.error.clone()))
    };
    if let Some((upstream, as_of, error)) = p {
        let mut j = json!({"upstream": upstream});
        if let Some(pos) = as_of {
            j["as_of"] = json!(pos_stamp(pos));
        }
        if let Some(e) = error {
            j["error"] = json!(e);
        }
        v["projection"] = j;
    }
}

/// A list argument given as a JSON array or a comma-separated string.
fn arg_list(a: &Value, key: &str) -> Vec<String> {
    match a.get(key) {
        Some(Value::Array(xs)) => xs.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        Some(Value::String(s)) => s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
        _ => Vec::new(),
    }
}

/// A card's first line, and its card word: the head with `#`s and spaces
/// stripped, lower case (`## seen + settle X` → `seen + settle x`).
pub(crate) fn card_head(text: &str) -> (String, String) {
    let head = text.trim().lines().next().unwrap_or("").to_string();
    let word = head.trim_start_matches(|c: char| c == '#' || c.is_whitespace()).to_lowercase();
    (head, word)
}

/// The text of a card's last `status:` line, or "".
pub(crate) fn card_status(text: &str) -> String {
    text.lines()
        .filter_map(|l| l.trim_start().strip_prefix("status:").map(|s| s.trim().to_string()))
        .last()
        .unwrap_or_default()
}

/// `readpage` filters (🗂️/market-board): read only what a beat needs.
/// `kinds` keeps cards whose head starts with one of the card words
/// (`contract,bid,take`); `ids` keeps id prefixes; `since` keeps the cards
/// after that card in page order (a cursor, `after` the same cursor
/// under its help-table name); `where` tests the last status
/// line (`status != paid`, `status = open`, `status ~ word`); `fields:
/// "head"` returns each card as `{index, id, kind, head, status}`;
/// `limit` caps the rows and a `more` line names the cursor.
/// With no filter the read is unchanged.
// r[impl app.agent-read-filters]
fn filter_page(v: &mut Value, a: &Value) -> Result<(), String> {
    let kinds: Vec<String> = arg_list(a, "kinds").into_iter().map(|k| k.to_lowercase()).collect();
    let ids = arg_list(a, "ids");
    let since = arg_str(a, "after").or_else(|| arg_str(a, "since"));
    let wher = arg_str(a, "where");
    let limit = a
        .get("limit")
        .and_then(|l| l.as_i64().or_else(|| l.as_str().and_then(|s| s.trim().parse().ok())))
        .map(|n| n.max(1) as usize);
    let head_only = arg_str(a, "fields").is_some_and(|f| f == "head");
    if kinds.is_empty() && ids.is_empty() && since.is_none() && wher.is_none() && !head_only && limit.is_none() {
        return Ok(());
    }
    let cond = match &wher {
        None => None,
        Some(w) => {
            let w = w.trim();
            let rest = w.strip_prefix("status").ok_or_else(|| format!("where: only `status` can be tested, as `status != paid`, `status = open` or `status ~ word`; got `{w}`"))?.trim();
            let (op, val) = if let Some(x) = rest.strip_prefix("!=") { ("!=", x) }
                else if let Some(x) = rest.strip_prefix('=') { ("=", x) }
                else if let Some(x) = rest.strip_prefix('~') { ("~", x) }
                else { return Err(format!("where: use `!=`, `=` or `~` after `status`; got `{w}`")) };
            Some((op, val.trim().trim_matches('"').to_lowercase()))
        }
    };
    let cards = v.get("cards").and_then(Value::as_array).cloned().unwrap_or_default();
    let total = cards.len();
    let start = match &since {
        None => 0,
        Some(s) => match cards.iter().position(|c| c["id"].as_str().is_some_and(|id| id.starts_with(s.as_str()))) {
            Some(i) => i + 1,
            None => return Err(format!("since: no card `{s}` on this page; read without `since` to resync")),
        },
    };
    let kept: Vec<Value> = cards
        .into_iter()
        .skip(start)
        .filter(|c| {
            let text = c["text"].as_str().unwrap_or("");
            let id = c["id"].as_str().unwrap_or("");
            let (_, word) = card_head(text);
            let status = card_status(text).to_lowercase();
            (kinds.is_empty() || kinds.iter().any(|k| word.starts_with(k.as_str())))
                && (ids.is_empty() || ids.iter().any(|p| id.starts_with(p.as_str())))
                && match &cond {
                    None => true,
                    Some(("!=", val)) => !status.contains(val.as_str()),
                    Some(("=", val)) => status.starts_with(val.as_str()),
                    Some((_, val)) => status.contains(val.as_str()),
                }
        })
        .map(|c| {
            if !head_only {
                return c;
            }
            let text = c["text"].as_str().unwrap_or("");
            json!({"index": c["index"], "id": c["id"], "kind": c["kind"],
                   "head": card_head(text).0, "status": card_status(text)})
        })
        .collect();
    let n = kept.len();
    v["cards"] = Value::Array(kept);
    v["filtered"] = json!({"matched": n, "of": total});
    if let Some(lim) = limit {
        if let Some(cards) = v["cards"].as_array_mut() {
            if cards.len() > lim {
                cards.truncate(lim);
                let last_id: String = cards
                    .last()
                    .and_then(|c| c["id"].as_str())
                    .map(|id| id.chars().take(8).collect())
                    .unwrap_or_default();
                v["more"] = json!(format!(
                    "{} more cards — same call with after:\"{last_id}\"",
                    n - lim
                ));
            }
        }
    }
    if head_only {
        if let Some(o) = v.as_object_mut() {
            o.remove("own");
            o.remove("ink");
        }
    }
    Ok(())
}

/// `fetchPageSource` — a page's whole source, opened by ref.
async fn peek(ops: &Ops, a: &Value) -> Result<Value, String> {
    let want = arg_str(a, "page").or_else(|| arg_str(a, "name"));
    let local = match want {
        Some(w) => resolve(ops, &w, false).await?.0,
        None => cur(ops).await?,
    };
    with_doc(ops, &local, |_, d| {
        Ok(Value::String(d.page.source().unwrap_or_default()))
    })
    .await
}

/// `own` + its `use "…"` closure spliced (the compile's input).
async fn source_op(ops: &Ops, a: &Value) -> Result<Value, String> {
    let want = arg_str(a, "page").or_else(|| arg_str(a, "name"));
    let local = match want {
        Some(w) => resolve(ops, &w, false).await?.0,
        None => cur(ops).await?,
    };
    let (own, selfname, cuts) =
        with_doc(ops, &local, |_, d| {
            Ok((d.page.source().unwrap_or_default(), d.name.clone(), code_cuts(d, 0)))
        })
        .await?;
    let sp = splice_includes(ops, &own, &selfname, 0, &cuts).await;
    Ok(json!({"src": sp.src, "missing": sp.missing}))
}

/// The `name → own source` resolver `spliceIncludes` asks for: our
/// shelf first, then the host's published names.
async fn resolve_source(ops: &Ops, name: &str) -> Option<String> {
    match resolve(ops, name, false).await {
        Ok((local, _)) => with_doc(ops, &local, |_, d| {
            Ok(d.page.source().unwrap_or_default())
        })
        .await
        .ok(),
        Err(_) => None,
    }
}

// ── includes ─────────────────────────────────────────────────────

struct Spliced {
    src: String,
    missing: Vec<String>,
}

/// `spliceIncludesAsync`: fetch the reachable include graph (the walk
/// is async here, the resolver reads docs), then run the one splice
/// every host shares, `literate_eval::splice_program_cut`, over the
/// cache. `pre_len` is the generated card block `own` starts with
/// (widget `let`s), whose lines are no include sites; `cuts` are the
/// card ends an `embed` lands after (empty for a bare source).
// r[impl include.twin]
async fn splice_includes(ops: &Ops, own: &str, selfname: &str, pre_len: usize, cuts: &[usize]) -> Spliced {
    const MAX_PAGES: usize = 256;
    let mut cache: HashMap<String, Option<String>> = HashMap::new();
    let mut seen: HashSet<String> = HashSet::new();
    if !selfname.is_empty() {
        seen.insert(selfname.to_lowercase());
    }
    let mut queue: std::collections::VecDeque<String> =
        literate_eval::include_names(own).into_iter().collect();
    while let Some(name) = queue.pop_front() {
        if seen.len() > MAX_PAGES {
            break;
        }
        let key = name.to_lowercase();
        if key.is_empty() || !seen.insert(key.clone()) {
            continue;
        }
        let src = resolve_source(ops, &name).await;
        if let Some(s) = &src {
            queue.extend(literate_eval::include_names(s));
        }
        cache.insert(key, src);
    }
    let sp = literate_eval::splice_program_cut(own, pre_len, selfname, cuts, |n| {
        cache.get(&n.to_lowercase()).cloned().flatten()
    });
    Spliced { src: sp.src, missing: sp.missing }
}

/// Where each code card of `d` ends in its program text, after a
/// `pre_len`-byte card block: the cuts an `embed` lands after.
fn code_cuts(d: &Doc, pre_len: usize) -> Vec<usize> {
    let cards = d.page.code_cards();
    literate_page::splice::card_cuts(cards.iter().map(|c| c.text.as_str()), pre_len)
}

// ── check / env / eval / live / typeset ───────────────────────────

/// `runChecks` JSON, same shape the wasm binding marshals.
fn check_report(src: &str, missing: Vec<String>) -> Value {
    let report = literate_eval::run_source(src);
    let mut out = json!({
        "compileError": report.compile_error,
        "summary": report.summary(),
        "compileWarnings": report.compile_warnings,
        "fx": report.fx,
        "results": report.results.iter().map(|r| json!({
            "name": r.check.name,
            "line": r.check.line,
            "left": r.check.left,
            "right": r.check.right,
            "ok": r.ok,
            "message": r.message,
            "fx": r.fx,
            "sandbox": r.sandbox,
            "operands": r.operands.iter().map(literate_eval::inspect_json).collect::<Vec<_>>(),
            "tape": r.tape.as_ref().map(literate_eval::tape_json),
            // ops the check's own call consumed — deterministic, same on
            // both bodies (r[impl check.ops])
            "ops": r.ops,
        })).collect::<Vec<_>>(),
        // the whole run's spend: top level + checks + draws + tapes
        "ops": report.ops,
    });
    if !missing.is_empty() {
        out["missing"] = json!(missing);
    }
    out
}

async fn check(ops: &Ops, a: &Value, given: bool) -> Result<Value, String> {
    // `page` names the page to check (`check`) or whose cards explain a
    // failure (`checksrc`). Without it, `check` reads `current`.
    let want = arg_str(a, "page");
    if given {
        let src = arg_str(a, "src").or_else(|| arg_str(a, "text")).unwrap_or_default();
        // `checksrc` compiles the snippet with the open page's
        // includes (the app's checksrc splices too — a snippet that
        // `use`s a kit still checks).
        // `name` is the pseudo-page a self-include short-circuits on,
        // as in the browser
        let selfname = arg_str(a, "name").unwrap_or_default();
        let sp = splice_includes(ops, &src, &selfname, 0, &[]).await;
        let tables = match want {
            Some(w) => {
                let local = resolve(ops, &w, false).await?.0;
                with_doc(ops, &local, |_, d| Ok(data_tables(d))).await?
            }
            None => Vec::new(),
        };
        let mut out = check_report(&sp.src, sp.missing.clone());
        teach_check(&mut out, &tables, &sp.missing);
        return Ok(out);
    }
    let local = match want {
        Some(w) => resolve(ops, &w, false).await?.0,
        None => cur(ops).await?,
    };
    let ((own, pre_len), selfname, tables, cuts) = with_doc(ops, &local, |_, d| {
        // r[impl program.assembly]: widget cards are lets, as in the app
        let own = d.page.source().unwrap_or_default();
        let parts = crate::widgets::page_program_parts(&d.page.cards(), &own);
        let cuts = code_cuts(d, parts.1);
        Ok((parts, d.name.clone(), data_tables(d), cuts))
    })
    .await?;
    let sp = splice_includes(ops, &own, &selfname, pre_len, &cuts).await;
    let mut out = check_report(&sp.src, sp.missing.clone());
    teach_check(&mut out, &tables, &sp.missing);
    Ok(out)
}

/// The page's `data` cards by table name: a one-field first line names
/// the table (the client's `parseTable` rule, minus its unit and
/// number-column exceptions). Only a hint reads this, never the compile.
fn data_tables(d: &Doc) -> Vec<String> {
    d.page
        .cards()
        .into_iter()
        .filter(|c| c.kind == "data")
        .map(|c| {
            let first = c.text.lines().next().unwrap_or("").trim().to_string();
            let one_field = !first.is_empty()
                && !first.contains(char::is_whitespace)
                && !first.contains(',');
            if one_field { first } else { "(unnamed)".into() }
        })
        .collect()
}

/// A failed compile on a page with tables or an unresolved kit is
/// usually the thin's gap, not the page's bug: the client lowers data
/// cards into columns (tablekit.ts) and splices shipped kits, and a thin
/// does neither. Say so and name the runner that does, instead of a
/// bare `not in scope` the auditor has to decode (🚪/checkpage).
fn teach_check(out: &mut Value, tables: &[String], missing: &[String]) {
    if !tables.is_empty() {
        out["tables"] = json!(tables);
    }
    if !out["compileError"].is_string() {
        return;
    }
    let mut hints: Vec<String> = Vec::new();
    if !tables.is_empty() {
        let names: Vec<String> = tables.iter().map(|t| format!("'{t}'")).collect();
        let s = if tables.len() == 1 { "" } else { "s" };
        hints.push(format!(
            "page has data card{s} {}; a thin does not lower tables; use tools/checkpage.mjs",
            names.join(", ")
        ));
    }
    let kits: Vec<String> =
        missing.iter().filter(|m| !m.starts_with('(')).map(|k| format!("\"{k}\"")).collect();
    if !kits.is_empty() {
        hints.push(format!(
            "use {} did not resolve on this thin (shipped kits are repo files, not world pages); \
             use tools/checkpage.mjs",
            kits.join(", ")
        ));
    }
    if !hints.is_empty() {
        out["hint"] = json!(hints.join("; "));
    }
}

/// `env` — the page's top-level bindings as `{name: inspect}`.
async fn env(ops: &Ops, a: &Value) -> Result<Value, String> {
    let (src, pre_len, cuts) = match arg_str(a, "src") {
        Some(s) => (s, 0, Vec::new()),
        None => {
            let local = cur(ops).await?;
            with_doc(ops, &local, |_, d| {
                let (src, pre_len) =
                    crate::widgets::page_program_parts(&d.page.cards(), &d.page.source().unwrap_or_default());
                Ok((src, pre_len, code_cuts(d, pre_len)))
            })
            .await?
        }
    };
    let sp = splice_includes(ops, &src, "", pre_len, &cuts).await;
    match literate_eval::live_draws_env(&sp.src) {
        Ok((scenes, _prints, env)) => {
            let mut m = Map::new();
            for (name, v) in env {
                m.insert(name, literate_eval::inspect_json(&v));
            }
            let errors: Vec<Value> = scenes
                .iter()
                .filter_map(|s| s.error.clone().map(|e| json!({"scene": s.name, "error": e})))
                .collect();
            let mut out = Value::Object(m);
            if !errors.is_empty() {
                out["__errors"] = json!(errors);
            }
            if !sp.missing.is_empty() {
                out["__missing"] = json!(sp.missing);
            }
            Ok(out)
        }
        Err(e) => Err(format!("compile: {e}")),
    }
}

/// `live` — the draw pass's prints/echoes/scene errors. Degraded vs
/// the app: prim geometry isn't baked (no renderer), a scene reports
/// its prim count, not its prims.
async fn live(ops: &Ops, a: &Value) -> Result<Value, String> {
    let (src, pre_len, cuts) = match arg_str(a, "src") {
        Some(s) => (s, 0, Vec::new()),
        None => {
            let local = cur(ops).await?;
            with_doc(ops, &local, |_, d| {
                let (src, pre_len) =
                    crate::widgets::page_program_parts(&d.page.cards(), &d.page.source().unwrap_or_default());
                Ok((src, pre_len, code_cuts(d, pre_len)))
            })
            .await?
        }
    };
    let sp = splice_includes(ops, &src, "", pre_len, &cuts).await;
    match literate_eval::live_draws_diag(&sp.src, true, None) {
        Ok(out) => Ok(json!({
            "scenes": out.scenes.iter().map(|s| json!({
                "name": s.name, "prims": s.prims.len(), "error": s.error,
            })).collect::<Vec<_>>(),
            "prints": out.prints.iter().map(|p| json!({
                "line": p.line, "col": p.col, "text": p.text, "warn": p.warn,
            })).collect::<Vec<_>>(),
            "echoes": out.echoes.iter().map(|e| json!({
                "line": e.line, "text": e.text, "value": literate_eval::inspect_json(&e.value),
                "binding": e.binding,
            })).collect::<Vec<_>>(),
            "env": out.env.iter().map(|(n, v)| (n.clone(), literate_eval::inspect_json(v)))
                .collect::<Map<_, _>>(),
            "warnings": out.warnings,
            "missing": sp.missing,
        })),
        Err(e) => Ok(json!({"compileError": e})),
    }
}

async fn eval(ops: &Ops, a: &Value) -> Result<Value, String> {
    let code = arg_str(a, "code")
        .or_else(|| arg_str(a, "src"))
        .or_else(|| arg_str(a, "text"));
    let flag = |k: &str| a.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
    // `reset` clears the session transcript — a poisoned repl stops
    // shadowing every later eval (I-008/aaf4659c). `fresh` runs the
    // input on a scratch repl and leaves the session alone.
    if flag("reset") {
        let mut r = ops.repl.lock().await;
        *r = Repl::new();
        return Ok(json!({"ok": true, "reset": true, "depth": 0}));
    }
    let code = code.ok_or("eval needs `code`")?;
    let fresh = flag("fresh");
    // r[impl app.console.ws]
    // r[impl app.console.caps]
    // `ws::call` inside an eval parks on a request. The EvalPump is
    // !Send (the GC arena is), so it drives on a blocking thread and
    // parks cross two channels: requests out, receipts in. This side
    // fulfills each request through the body's own `dispatch` — the op
    // runs under *this* session's capabilities, never the author's.
    let repl = if fresh { Arc::new(Mutex::new(Repl::new())) } else { Arc::clone(&ops.repl) };
    let depth = repl.lock().await.transcript().lines().count();
    let (req_tx, mut req_rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
    let (resp_tx, resp_rx) = std::sync::mpsc::channel::<Value>();
    let pump = tokio::task::spawn_blocking(move || -> Result<literate_eval::repl::ReplOut, literate_eval::repl::ReplOut> {
        let mut pump = {
            let mut r = repl.blocking_lock();
            match r.begin(&code, false) {
                Ok(pump) => pump,
                Err(out) => return Err(out),
            }
        };
        let ran = loop {
            match pump.step() {
                Err(e) => break Err(e),
                Ok(true) => break Ok(()),
                Ok(false) => {
                    if let Some(req) = pump.take_ws() {
                        if req_tx.send(req).is_err() {
                            break Err("ws: dispatch host gone".to_string());
                        }
                        match resp_rx.recv() {
                            Ok(receipt) => pump.fulfill_ws(receipt),
                            Err(_) => break Err("ws: dispatch host gone".to_string()),
                        }
                    }
                }
            }
        };
        Ok(repl.blocking_lock().finish(pump, ran))
    });
    while let Some(req) = req_rx.recv().await {
        let op = req["op"].as_str().unwrap_or_default().to_string();
        let args = req.get("args").cloned().unwrap_or_else(|| json!({}));
        let receipt = Box::pin(dispatch(ops, &op, &args))
            .await
            .unwrap_or_else(|e| json!({"ok": false, "error": e}));
        if resp_tx.send(receipt).is_err() {
            break;
        }
    }
    drop(resp_tx);
    let out = pump
        .await
        .map_err(|e| format!("eval pump: {e}"))?
        .unwrap_or_else(|out| out);
    let mut receipt = json!({"out": out.out, "err": hint(out.err), "committed": out.committed, "depth": depth, "ops": out.ops});
    if fresh {
        receipt["fresh"] = json!(true);
    }
    Ok(receipt)
}

/// A duplicate-decl error names the door out: the session repl
/// replays its transcript, so a `let` typed twice fails every later
/// compile until the transcript is cleared or bypassed.
fn hint(err: Option<String>) -> Option<String> {
    err.map(|e| {
        if e.contains("is already defined") {
            format!("{e} — transcript already holds that name; `eval {{reset:true}}` clears it, `fresh:true` runs without it")
        } else {
            e
        }
    })
}

async fn typeset(ops: &Ops, a: &Value) -> Result<Value, String> {
    let markup = arg_str(a, "markup")
        .or_else(|| arg_str(a, "text"))
        .or_else(|| arg_str(a, "src"))
        .ok_or("typeset needs `markup`")?;
    let w = arg_num(a, "w").unwrap_or(420.0);
    let scale = arg_num(a, "scale").unwrap_or(4.0) as f32;
    let ink = arg_str(a, "color").unwrap_or_else(|| "#1b1b1b".into());
    let mut slot = ops.typesetter.lock().await;
    let ts = slot.get_or_insert_with(|| {
        let mut ts = Typesetter::new();
        let pkg_dir = std::env::var_os("MEMEX_TYPST_PACKAGES")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from("host/web/public/typst-packages"));
        if pkg_dir.is_dir() {
            let _ = ts.add_package_dir(&pkg_dir);
        }
        ts
    });
    match ts.render(&markup, w, scale, &ink) {
        Ok(Some(r)) => Ok(json!({
            "w": r.width, "h": r.height, "ppp": r.ppp,
            "baseline": r.baseline,
            "rgba": b64(&r.rgba),
            "links": r.links.iter().map(|l| json!({"dest": l.dest, "x": l.x, "y": l.y, "w": l.w, "h": l.h})).collect::<Vec<_>>(),
            "labels": r.labels.as_deref().and_then(|j| serde_json::from_str::<Value>(j).ok()),
        })),
        Ok(None) => Ok(json!({"w": 0, "h": 0, "rgba": ""})),
        Err(e) => Err(e),
    }
}

/// `say exactly: …` is the one instruction the canned responder
/// understands; anything else is an echo clearly labelled by the receipt.
/// Keep this in step with host/web/src/yieldkit.ts — it is a seam probe,
/// never an imitation model.
fn canned_answer(prompt: &str) -> String {
    let low = prompt.to_ascii_lowercase();
    if let Some(at) = low.find("say exactly:") {
        let rest = &prompt[at + "say exactly:".len()..];
        let line = rest.lines().next().unwrap_or("").trim();
        if !line.is_empty() {
            return line.to_string();
        }
    }
    format!("canned: {}", prompt.trim())
}

/// The thin body has no local model runtime attached yet. It still serves
/// the op honestly: an explicit canned responder answers the seam probe,
/// and every model route refuses with the attachment that is missing.
// r[impl app.agent.ask]
async fn ask(_ops: &Ops, a: &Value) -> Result<Value, String> {
    let prompt = arg_str(a, "prompt")
        .or_else(|| arg_str(a, "text"))
        .ok_or("ask needs `prompt`")?;
    let responder = arg_str(a, "responder")
        .unwrap_or_else(|| "local".into())
        .trim()
        .to_ascii_lowercase();
    match responder.as_str() {
        "canned" | "mock" => Ok(json!({
            "ok": true,
            "answer": canned_answer(&prompt),
            "responder": "canned",
            "canned": true,
            "honest": "deterministic seam — no model answered this",
            "ms": 0
        })),
        other => Err(format!(
            "ask responder '{other}' is not attached to this thin body yet — the browser routes local/device/server; use responder: \"canned\" for a seam probe"
        )),
    }
}

// ── writes ────────────────────────────────────────────────────────

async fn write(ops: &Ops, a: &Value) -> Result<Value, String> {
    let local = target_mut(ops, a).await?;
    require_write_role(ops, &local).await?;
    let sel = a.get("card").cloned().ok_or("write needs `card`")?;
    let text = arg_str(a, "text").unwrap_or_default();
    let kind = arg_str(a, "kind");
    let (id, land) = with_doc(ops, &local, |bus, d| {
        let id = card_id(d, &sel)?;
        let len = d
            .page
            .cards()
            .into_iter()
            .find(|x| x.id == id)
            .map(|x| x.text.encode_utf16().count())
            .unwrap_or(0);
        d.page.splice_card(&id, 0, len, &text).map_err(|e| e.to_string())?;
        if let Some(k) = &kind {
            d.page.set_card_kind(&id, k).map_err(|e| e.to_string())?;
        }
        stamp_receipt(d, a, &id)?;
        let now = d.page.cards().into_iter().find(|x| x.id == id).map(|x| x.kind).unwrap_or_default();
        let _ = bus.send(json!({"type":"doc","op":"write","page":d.name,"card":id}));
        Ok((id, (landed(d), now)))
    })
    .await?;
    let (land, now_kind) = land;
    note_card(ops, &id).await;
    push_or_err(ops, &local).await?;
    // P-005/A3: a write that lands nothing says so — the receipt names
    // the nothing instead of answering a bare ok.
    let mut r = json!({"ok": true, "id": id, "page": land.0, "local": land.1, "roster": land.2});
    if text.is_empty() {
        r["empty"] = json!(true);
        r["why"] = json!("write landed no text — the card is now empty");
    }
    add_fields(&mut r, prose_receipt(&now_kind, &text));
    Ok(with_shadow(r, canon_of_local(ops, &local).await))
}

/// P-026/A12: resolve `pos`/`at` to a utf16 offset — `"end"` appends,
/// a negative counts back from the end, a numeric must fit the card.
/// Missing refuses (P-006): 0 is a real offset and intent unreadable;
/// out-of-range refuses naming the bound, since a clamped pos is a
/// successful-looking answer on the wrong spot.
fn splice_pos(a: &Value, clen: usize) -> Result<usize, String> {
    match a.get("pos").or_else(|| a.get("at")) {
        Some(Value::String(s)) if s == "end" => Ok(clen),
        Some(v) => {
            let n = v
                .as_f64()
                .ok_or("splice `pos`: a utf16 offset, \"end\", or a from-end negative")?;
            if n < 0.0 {
                let back = (-n).ceil() as usize;
                if back > clen {
                    Err(format!(
                        "splice pos {n} reaches {back} before len {clen} (utf16 units); pos:\"end\" appends"
                    ))
                } else {
                    Ok(clen - back)
                }
            } else if (n as usize) > clen {
                Err(format!(
                    "splice pos {} > len {clen} (utf16 units); pos:\"end\" appends",
                    n as usize
                ))
            } else {
                Ok(n as usize)
            }
        }
        None => {
            Err("splice needs `pos` — a utf16 offset, \"end\", or a from-end negative".into())
        }
    }
}

async fn splice(ops: &Ops, a: &Value) -> Result<Value, String> {
    let local = target_mut(ops, a).await?;
    require_write_role(ops, &local).await?;
    let sel = a.get("card").cloned().ok_or("splice needs `card`")?;
    let del = arg_num(a, "len").or_else(|| arg_num(a, "del")).unwrap_or(0.0) as usize;
    let text = arg_str(a, "text").unwrap_or_default();
    let (id, land, nlen, pos) = with_doc(ops, &local, |bus, d| {
        let id = card_id(d, &sel)?;
        let clen = d
            .page
            .cards()
            .into_iter()
            .find(|x| x.id == id)
            .map(|x| x.text.encode_utf16().count())
            .unwrap_or(0);
        let pos = splice_pos(a, clen)?;
        d.page.splice_card(&id, pos, del, &text).map_err(|e| e.to_string())?;
        stamp_receipt(d, a, &id)?;
        let now = d.page.cards().into_iter().find(|x| x.id == id);
        let nlen = now.as_ref().map(|x| x.text.encode_utf16().count()).unwrap_or(0);
        let now = now.map(|x| (x.kind, x.text)).unwrap_or_default();
        let _ = bus.send(json!({"type":"doc","op":"splice","page":d.name,"card":id}));
        Ok((id, (landed(d), now), nlen, pos))
    })
    .await?;
    let (land, (now_kind, now_text)) = land;
    note_card(ops, &id).await;
    push_or_err(ops, &local).await?;
    // P-022: the receipt reports what changed — pos/del/ins/len — not
    // a bare echo of the request.
    let ins = text.encode_utf16().count();
    let mut r = json!({"ok": true, "id": id, "page": land.0, "local": land.1, "roster": land.2,
               "pos": pos, "del": del, "ins": ins, "len": nlen});
    if del == 0 && ins == 0 {
        r["empty"] = json!(true);
        r["why"] = json!("splice changed nothing — del 0, ins 0");
    }
    // the whole card after the splice is what readers typeset
    add_fields(&mut r, prose_receipt(&now_kind, &now_text));
    Ok(with_shadow(r, canon_of_local(ops, &local).await))
}

/// What a prose card's text needs from its writer, as receipt fields.
/// Prose cards are Typst, and a bot that writes Markdown or code into
/// one sees no error: the card just shows a red chip to every reader
/// (the market ledger card d99174e7, `beval("(i+1)*2%8<4",1)`, read
/// "unclosed delimiter" on every load). So a write that lands prose is
/// parsed, and the receipt names each Typst error with its line and
/// column. The write still lands: a splice series passes through
/// half-written states, a refused write loses the text of a bot that
/// does not retry, and a bad card harms only its own render.
/// Text that opens with a Markdown heading gets a hint to use md when
/// the rest is Markdown too: headings and bold typeset in prose, links
/// and lists do not.
// r[impl app.prose.write-check]
pub(crate) fn prose_receipt(kind: &str, text: &str) -> Vec<(&'static str, Value)> {
    let mut out = Vec::new();
    if kind != "prose" {
        return out;
    }
    let errors = literate_typeset::check_syntax("", text);
    if !errors.is_empty() {
        out.push((
            "typeset",
            json!({
                "ok": false,
                "errors": errors.iter().map(|e| json!({
                    "line": e.line, "col": e.col, "message": e.message, "hints": e.hints,
                })).collect::<Vec<_>>(),
                "hint": PROSE_HINT,
            }),
        ));
    }
    let head = text.trim_start();
    if head.starts_with("# ") || head.starts_with("## ") {
        out.push((
            "suggest",
            json!("this prose card opens with a Markdown heading: `#` headings and `**bold**` work in prose, other Markdown (links, `*` lists) does not. If the text is Markdown, make it md (`rekind {card, kind:\"md\"}`, or insert with kind:\"md\")"),
        ));
    }
    out
}

/// The hint a prose receipt carries with its Typst errors.
pub(crate) const PROSE_HINT: &str = "a prose card is Typst: `#` `$` `*` `_` `<` `@` `[` are Typst syntax. A line that starts with `# ` to `###### ` is a heading and `**bold**` is bold, as in Markdown. Put code in backticks, escape a literal character with `\\`, or use an md card (kind:\"md\")";

fn add_fields(r: &mut Value, fields: Vec<(&'static str, Value)>) {
    for (k, v) in fields {
        r[k] = v;
    }
}

/// Market cards are Markdown (🗂️/market-board): a `prose` (Typst) card
/// posted to `@devon/market` failed to typeset on every load, so it lands
/// as `md` instead, and the receipt says so.
// r[impl app.market-md]
fn market_kind(page: Option<&str>, kind: &str) -> (String, bool) {
    let is_market = page.is_some_and(|p| p.trim().trim_start_matches('@').eq_ignore_ascii_case("devon/market"));
    if is_market && kind == "prose" { ("md".to_string(), true) } else { (kind.to_string(), false) }
}

pub(crate) async fn insert(ops: &Ops, a: &Value) -> Result<Value, String> {
    use crate::spans::mark;
    use std::time::Instant;
    let t = Instant::now();
    let local = target_mut(ops, a).await?;
    mark("resolve", t);
    let t = Instant::now();
    require_write_role(ops, &local).await?;
    mark("role", t);
    let asked = arg_str(a, "kind").unwrap_or_else(|| "md".into());
    let (kind, converted) = market_kind(arg_str(a, "page").as_deref(), &asked);
    let text = arg_str(a, "text").unwrap_or_default();
    let key = a.get("idempotency_key").map(|key|
        key.as_str().filter(|key| !key.is_empty() && key.len() <= 200)
            .ok_or("idempotency_key must be a nonempty string of at most 200 bytes")
    ).transpose()?;
    let w = match kind.as_str() {
        "code" | "lina" | "mimas" => 560.0,
        _ => 520.0,
    };
    // 📐/card-flow: the rect is stamped with the card's estimated
    // height, not a fixed 170, until a browser writes a measured one.
    let h = crate::flow::est_card_height(&kind, &text);
    let t = Instant::now();
    let (id, land, at, created) = with_doc(ops, &local, |bus, d| {
        // OPCONTRACT `insert`: explicit x/y is free-placed; `after`
        // slots under that card's real bottom; no position appends
        // under the lowest card of the flow.
        // r[impl page.insert.flow]
        let cards = d.page.cards();
        if let Some(id) = key.and_then(|key| d.page.card_for_insert_key(key)) {
            stamp_receipt(d, a, &id)?;
            let rect = cards.iter().find(|c| c.id == id).map(|c|
                json!({"x": c.x, "y": c.y, "w": c.w, "h": c.h, "by": "replay"})
            ).unwrap_or(Value::Null);
            return Ok((id, landed(d), rect, false));
        }
        let (mut x, mut y) = (
            arg_num(a, "x").unwrap_or(crate::flow::LEFT),
            arg_num(a, "y").unwrap_or(crate::flow::TOP),
        );
        let mut at = "placed";
        if let Some(after) = a.get("after") {
            let aid = card_id(d, after)?;
            if let Some(ac) = cards.iter().find(|cc| cc.id == aid) {
                x = ac.x;
                y = crate::flow::after_y(ac);
                at = "after";
            }
        } else if a.get("x").is_none() && a.get("y").is_none() {
            y = crate::flow::next_y(&cards);
            at = "flow";
        }
        let (id, created) = if let Some(key) = key {
            d.page.add_card_idempotent(key, x, y, w, &kind, &text)
        } else {
            d.page.add_card(x, y, w, &kind, &text).map(|id| (id, true))
        }.map_err(|e| e.to_string())?;
        stamp_receipt(d, a, &id)?;
        if created {
            d.page.set_card_rect(&id, x, y, w, h).map_err(|e| e.to_string())?;
            let _ = bus.send(json!({"type":"doc","op":"insert","page":d.name,"card":id,"kind":kind}));
        }
        let rect = if created {
            json!({"x": x, "y": y, "w": w, "h": h, "by": at})
        } else {
            cards.iter().find(|c| c.id == id).map(|c|
                json!({"x": c.x, "y": c.y, "w": c.w, "h": c.h, "by": "replay"})
            ).unwrap_or(Value::Null)
        };
        Ok((id, landed(d), rect, created))
    })
    .await?;
    mark("apply", t);
    note_card(ops, &id).await;
    let t = Instant::now();
    push_or_err(ops, &local).await?;
    mark("push", t);
    let t = Instant::now();
    // P-005/A3: an insert that lands a card with no text says so.
    let mut r = json!({"ok": true, "id": id, "page": land.0, "local": land.1, "roster": land.2, "rect": at});
    if a.get("idempotency_key").is_some() {
        r["replayed"] = json!(!created);
    }
    if converted {
        r["converted"] = json!("prose→md: market cards are Markdown");
    }
    if text.is_empty() {
        r["empty"] = json!(true);
        r["why"] = json!("insert landed a card with no text");
    }
    add_fields(&mut r, prose_receipt(&kind, &text));
    let r = with_shadow(r, canon_of_local(ops, &local).await);
    mark("receipt", t);
    Ok(r)
}

/// The single page writes that take an optional `idempotency_key`.
/// `insert` takes one too and keeps its receipt in `insert-receipts`.
const KEYED_OPS: [&str; 7] = ["write", "write_card", "splice", "rekind", "delete", "prop", "move"];

/// One page write under `idempotency_key` (`durable.key.receiver`): the
/// first run stores a key receipt `{op, args, id}` with its effect, as a
/// keyed batch's write does; a repeat answers the recorded id with
/// `replayed: true` and applies nothing; a repeat whose op or arguments
/// differ is refused (`durable.key.drift`). A splice that a bot resends
/// after a timeout then appends its text once.
// r[impl durable.key.receiver]
// r[impl durable.key.drift]
// r[impl durable.ops.key]
async fn keyed_op(ops: &Ops, op: &str, a: &Value) -> Result<Value, String> {
    let key = a["idempotency_key"]
        .as_str()
        .filter(|k| !k.is_empty() && k.len() <= 200)
        .ok_or("idempotency_key must be a nonempty string of at most 200 bytes")?
        .to_string();
    let local = target_mut(ops, a).await?;
    let mut plain = a.clone();
    if let Some(o) = plain.as_object_mut() {
        o.remove("idempotency_key");
    }
    let args = blake3::hash(plain.to_string().as_bytes()).to_hex().as_str()[..16].to_string();
    if let Some(had) = with_doc(ops, &local, |_, d| Ok(d.page.op_receipt(&key))).await? {
        let had: Value = serde_json::from_str(&had).unwrap_or(Value::Null);
        if had["op"] != json!(op) || had["args"] != json!(args) {
            return Err(format!(
                "{op}: idempotency_key `{key}` was first used for `{}` with other arguments; \
                 a retry must resend the same request, a new request needs a new key",
                had["op"].as_str().unwrap_or("?")
            ));
        }
        return Ok(json!({"ok": true, "id": had["id"], "replayed": true, "idempotency_key": key}));
    }
    plain["_receipt"] = json!({"key": key, "value": {"op": op, "args": args}});
    let mut r = Box::pin(dispatch(ops, op, &plain)).await?;
    // An op that does not stamp its own receipt (`move`) gets one now.
    let id = r["id"].clone();
    let wrote = with_doc(ops, &local, |_, d| {
        if d.page.op_receipt(&key).is_some() {
            return Ok(false);
        }
        let v = json!({"op": op, "args": args, "id": id});
        d.page.set_op_receipt(&key, &v.to_string()).map_err(|e| e.to_string())?;
        Ok(true)
    })
    .await?;
    if wrote {
        push_or_err(ops, &local).await?;
    }
    r["replayed"] = json!(false);
    Ok(r)
}

/// A keyed batch's write carries `_receipt: {key, value}`. The write
/// stores it as the page's key receipt inside the same `with_doc` as its
/// effect, so one CRDT change holds both: a crash keeps both or neither.
// r[impl durable.key.together]
fn stamp_receipt(d: &mut Doc, a: &Value, id: &str) -> Result<(), String> {
    let Some(r) = a.get("_receipt") else { return Ok(()) };
    let key = r["key"].as_str().ok_or("_receipt needs `key`")?;
    let mut v = r["value"].clone();
    v["id"] = json!(id);
    d.page.set_op_receipt(key, &v.to_string()).map_err(|e| e.to_string())
}

// Test hook: stop a batch after its write `n` has landed and before
// the caller sees the answer, as a killed process would.
#[cfg(test)]
thread_local! {
    static BATCH_CRASH_AFTER: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// `batch {page, key?, ops: [{op, …}]}` (Q5): page writes in order, one
/// receipt. A provisional insert `id` (`new:1`) maps to the real id for
/// later ops. The thin applies them one op at a time (each pushes); the
/// browser applies a batch as one transaction and one undo step. A
/// refused op stops the batch and names it.
///
/// With `key: K` the batch is replay-safe (`durable.batch.*`): write `i`
/// stores a key receipt `K#i` → `{op, args, id}` with its effect, and an
/// insert is an `insert_once` under `K#i`. Running the same batch again
/// skips each write that has a receipt and answers its recorded id, so a
/// script that died halfway, or lost the answer, is finished by running
/// it again. A write whose op or arguments changed since `K` ran is
/// refused.
// r[impl page.mod.batch]
// r[impl durable.batch.key]
async fn batch(ops: &Ops, a: &Value) -> Result<Value, String> {
    const BATCH_OPS: [&str; 7] = ["insert", "write", "splice", "move", "rekind", "delete", "prop"];
    let list = a.get("ops").and_then(Value::as_array).ok_or("batch needs `ops`: [{op, …}], page writes only")?;
    if let Some(bad) = list.iter().find(|o| !o["op"].as_str().is_some_and(|op| BATCH_OPS.contains(&op))) {
        return Err(format!("batch takes {}; not `{}`", BATCH_OPS.join(", "), bad["op"].as_str().unwrap_or("?")));
    }
    let page = a.get("page").cloned().ok_or("name the page: page: \"@owner/name\"")?;
    let key = match a.get("key") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_str()
                .filter(|k| !k.is_empty() && k.len() <= 160)
                .ok_or("batch `key` must be a nonempty string of at most 160 bytes, named for the script, not the clock")?
                .to_string(),
        ),
    };
    let local = match key {
        Some(_) => Some(target_mut(ops, &json!({"page": page})).await?),
        None => None,
    };
    let mut ids: HashMap<String, String> = HashMap::new();
    let mut results = Vec::new();
    let mut replays = 0usize;
    for (i, raw) in list.iter().enumerate() {
        let n = i + 1;
        let op = raw["op"].as_str().unwrap_or_default().to_string();
        let mut sub = raw.clone();
        let Some(o) = sub.as_object_mut() else { continue };
        o.remove("op");
        let prov = o.remove("id").and_then(|v| v.as_str().map(str::to_string));
        // The key receipt's argument hash is of the write as the script
        // sent it (provisional ids and all), so it is the same on every
        // run of the same script.
        let mut receipt = None;
        if let (Some(k), Some(local)) = (&key, &local) {
            let rkey = format!("{k}#{n}");
            let args = blake3::hash(raw.to_string().as_bytes()).to_hex().as_str()[..16].to_string();
            let had = with_doc(ops, local, |_, d| Ok(d.page.op_receipt(&rkey))).await?;
            if let Some(had) = had {
                // r[impl durable.batch.replay]
                // r[impl durable.batch.drift]
                let had: Value = serde_json::from_str(&had).unwrap_or(Value::Null);
                if had["op"] != json!(op) || had["args"] != json!(args) {
                    return Err(format!(
                        "batch: op {n} ({op}) changed since key `{k}` ran (it was `{}`, args {} now {args}); \
                         run the old op list again, or give the changed script a new key",
                        had["op"].as_str().unwrap_or("?"),
                        had["args"].as_str().unwrap_or("?"),
                    ));
                }
                let id = had["id"].as_str().unwrap_or_default().to_string();
                if let Some(p) = prov {
                    ids.insert(p, id.clone());
                }
                replays += 1;
                results.push(json!({"op": op, "id": id, "replayed": true}));
                continue;
            }
            o.insert("_receipt".into(), json!({"key": rkey, "value": {"op": op, "args": args}}));
            if op == "insert" && !o.contains_key("idempotency_key") {
                o.insert("idempotency_key".into(), json!(rkey));
            }
            receipt = Some((rkey, json!({"op": op, "args": args})));
        }
        for k in ["card", "after"] {
            if let Some(Value::String(s)) = o.get(k) {
                if let Some(real) = ids.get(s) {
                    o.insert(k.into(), json!(real));
                }
            }
        }
        o.insert("page".into(), page.clone());
        let r = dispatch(ops, &op, &sub).await.map_err(|e| format!("batch: op {n} ({op}): {e}"))?;
        let id = r["id"].as_str().unwrap_or_default().to_string();
        // An op that does not stamp its own receipt (`move`, proxied to
        // eyes) gets one after it lands. Those ops set a value, so the
        // gap between effect and receipt only means one harmless rerun.
        if let (Some((rkey, mut v)), Some(local)) = (receipt, &local) {
            v["id"] = json!(id);
            let wrote = with_doc(ops, local, |_, d| {
                if d.page.op_receipt(&rkey).is_some() {
                    return Ok(false);
                }
                d.page.set_op_receipt(&rkey, &v.to_string()).map_err(|e| e.to_string())?;
                Ok(true)
            })
            .await?;
            if wrote {
                push_or_err(ops, local).await?;
            }
        }
        #[cfg(test)]
        if BATCH_CRASH_AFTER.with(|c| c.get()) == Some(n) {
            return Err(format!("test crash after op {n}"));
        }
        if let Some(p) = prov {
            ids.insert(p, id.clone());
        }
        results.push(json!({"op": op, "id": id}));
    }
    let mut out = json!({"ok": true, "applied": results.len() - replays, "results": results, "ids": ids});
    if key.is_some() {
        out["replayed"] = json!(replays);
    }
    Ok(out)
}

/// The card property that marks a card, or with value `page` its whole
/// page, as the owner's. The agent bridge never writes a locked card or a
/// locked page, and it never changes or removes a lock. It may add one:
/// locking only takes power away from the bridge. Unlocking happens in a
/// client that writes the page directly (the Nina app), not through here.
pub const LOCK_KEY: &str = "locked";

/// Bridge ops that change a page, and the subset that change one card.
const PAGE_WRITES: &[&str] = &["insert", "insert_card", "insert_once", "write", "write_card", "splice", "move",
    "rekind", "delete", "prop", "copy_card", "draw", "strokes", "delete_strokes", "table_append", "paper"];
const CARD_WRITES: &[&str] = &["write", "write_card", "splice", "move", "rekind", "delete", "prop"];

// r[impl thin.lock.bridge-refuses]
async fn lock_guard(ops: &Ops, op: &str, a: &Value) -> Result<(), String> {
    if !PAGE_WRITES.contains(&op) { return Ok(()); }
    // A page that does not resolve has no locks; the op reports its own error.
    let Ok(local) = target_mut(ops, a).await else { return Ok(()) };
    let sel = a.get("card").cloned();
    let key = arg_str(a, "key");
    let value = match a.get("value") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(v) => Some(v.to_string()),
    };
    let found = with_doc(ops, &local, |_, d| {
        let cards = d.page.cards();
        if let Some(lock) = cards.iter().find(|c| c.props.get(LOCK_KEY).is_some_and(|v| v == "page")) {
            return Ok(Err(format!("page '{}' is locked by its owner (card {} says `{LOCK_KEY}: page`); \
                the agent bridge does not write it. The owner unlocks it in the Nina app", d.name, &lock.id[..lock.id.len().min(8)])));
        }
        if !CARD_WRITES.contains(&op) { return Ok(Ok(())); }
        let Some(id) = sel.as_ref().and_then(|s| card_id(d, s).ok()) else { return Ok(Ok(())) };
        let held = cards.iter().find(|c| c.id == id).and_then(|c| c.props.get(LOCK_KEY).cloned());
        let short = &id[..id.len().min(8)];
        if op == "prop" && key.as_deref() == Some(LOCK_KEY) {
            return Ok(match (&held, value.as_deref()) {
                (None, Some("card" | "page")) => Ok(()),
                (None, _) => Err(format!("`{LOCK_KEY}` takes `card` or `page`")),
                (Some(_), _) => Err(format!("card {short} is locked; the agent bridge cannot change or remove a lock. \
                    The owner unlocks it in the Nina app")),
            });
        }
        Ok(match held {
            Some(_) => Err(format!("card {short} on '{}' is locked by its owner; the agent bridge does not write it. \
                Insert a new card instead, or ask the owner to unlock it in the Nina app", d.name)),
            None => Ok(()),
        })
    })
    .await;
    match found { Ok(verdict) => verdict, Err(_) => Ok(()) }
}

/// `prop {page, card, key, value?}` (HC2): set one property of a card,
/// or remove it when `value` is absent or null. `page::set_prop` in a
/// page's handler lands through this op in the browser.
// r[impl page.card.prop-op]
async fn prop(ops: &Ops, a: &Value) -> Result<Value, String> {
    let local = target_mut(ops, a).await?;
    require_write_role(ops, &local).await?;
    let sel = a.get("card").cloned().ok_or("prop needs `card`")?;
    let key = arg_str(a, "key").filter(|k| !k.is_empty()).ok_or("prop needs `key`")?;
    let value = match a.get("value") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(v) => Some(v.to_string()),
    };
    let id = with_doc(ops, &local, |bus, d| {
        let id = card_id(d, &sel)?;
        d.page.set_card_prop(&id, &key, value.as_deref()).map_err(|e| e.to_string())?;
        stamp_receipt(d, a, &id)?;
        let _ = bus.send(json!({"type":"doc","op":"prop","page":d.name,"card":id}));
        Ok(id)
    })
    .await?;
    push_or_err(ops, &local).await?;
    Ok(json!({"ok": true, "id": id, "key": key, "value": value}))
}


/// `report {page, key, outcome, proof?, artifacts?, blockers?, next?, status?, props?}`:
/// one dense, replay-safe agent report card. This is a convenience over
/// `batch`, not a new capability: the write still lands only where the
/// caller's roster role already allows it. The key makes a lost answer or
/// retry harmless; machine-readable provenance goes in card properties.
async fn report(ops: &Ops, a: &Value) -> Result<Value, String> {
    let page = arg_str(a, "page").ok_or("report needs `page`")?;
    let key = arg_str(a, "key")
        .filter(|k| !k.is_empty() && k.len() <= 120)
        .ok_or("report needs `key`: a nonempty stable idempotency key of at most 120 bytes")?;
    let outcome = arg_str(a, "outcome").filter(|o| !o.trim().is_empty())
        .ok_or("report needs `outcome`")?;
    let status = arg_str(a, "status").unwrap_or_else(|| "done".into());
    let section = |name: &str| -> Vec<String> {
        match a.get(name) {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::String(s)) => s.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect(),
            Some(Value::Array(items)) => items.iter().map(|v| match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            }).filter(|l| !l.trim().is_empty()).collect(),
            Some(other) => vec![other.to_string()],
        }
    };
    let proof = section("proof");
    let artifacts = section("artifacts");
    let blockers = section("blockers");
    let next = section("next");
    let mut text = format!("## report · {status}\n\n**outcome** — {outcome}\n");
    for (title, items) in [("proof", &proof), ("artifacts", &artifacts), ("blockers", &blockers), ("next actions", &next)] {
        text.push_str(&format!("\n**{title}**\n"));
        if items.is_empty() {
            text.push_str("- none recorded\n");
        } else {
            for item in items {
                text.push_str(&format!("- {}\n", item.replace('\n', " ↩ ")));
            }
        }
    }
    let mut writes = vec![json!({"op": "insert", "id": "report", "kind": "md", "text": text})];
    let mut props = vec![
        ("report-key".to_string(), key.clone()),
        ("report-status".to_string(), status.clone()),
        ("outcome".to_string(), outcome.clone()),
        ("proof-count".to_string(), proof.len().to_string()),
        ("artifact-count".to_string(), artifacts.len().to_string()),
        ("blocker-count".to_string(), blockers.len().to_string()),
        ("next-count".to_string(), next.len().to_string()),
    ];
    if let Some(extra) = a.get("props").and_then(Value::as_object) {
        for (k, v) in extra {
            if k.is_empty() || k.len() > 80 {
                return Err("report props keys must be 1–80 bytes".into());
            }
            let value = match v {
                Value::Null => continue,
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            props.push((k.clone(), value));
        }
    }
    for (k, v) in props {
        writes.push(json!({"op": "prop", "card": "report", "key": k, "value": v}));
    }
    let batch_key = format!("report:{key}");
    let op_count = writes.len();
    let r = batch(ops, &json!({"page": page.clone(), "key": batch_key, "ops": writes})).await?;
    let card = r.get("ids").and_then(|ids| ids.get("report")).and_then(Value::as_str).unwrap_or("").to_string();
    // batch's `replayed` is a count; report's is the boolean an agent
    // checks: true only when every write was already on the page, so a
    // crash-resume that still applied fresh writes reads false.
    let replayed = r.get("replayed").and_then(Value::as_u64).unwrap_or(0) as usize == op_count;
    Ok(json!({"ok": true, "id": card, "page": page, "key": key, "status": status,
              "replayed": replayed, "batch": r}))
}

/// `copy_card {page, from?, card, x?, y?, after?}` (C22): the card
/// `card` of page `from` (default: `page` itself) lands on `page` with
/// its kind, text and size, placed as `insert` places. A code card whose
/// page includes kits the target does not gets them named in `kits`.
// r[impl page.card-copy]
async fn copy_card(ops: &Ops, a: &Value) -> Result<Value, String> {
    let sel = a.get("card").cloned().ok_or("copy_card needs `card`: the card to copy, in page `from`")?;
    let to_local = target_mut(ops, a).await?;
    let from_local = match arg_str(a, "from") {
        Some(f) => resolve(ops, &f, false).await?.0,
        None => to_local.clone(),
    };
    let (kind, text, w, h, script, props, from_name, from_kits) = with_doc(ops, &from_local, |_, d| {
        let id = card_id(d, &sel)?;
        let c = d.page.cards().into_iter().find(|c| c.id == id).ok_or("card gone")?;
        let kits = literate_eval::include_names(&d.page.source().unwrap_or_default());
        Ok((c.kind, c.text, c.w, c.h, c.script, c.props, d.name.clone(), kits))
    })
    .await?;
    let mut args = a.clone();
    if let Some(o) = args.as_object_mut() {
        o.remove("from");
        o.remove("card");
        o.insert("kind".into(), json!(kind));
        o.insert("text".into(), json!(text));
    }
    let mut r = insert(ops, &args).await?;
    let id = r["id"].as_str().unwrap_or_default().to_string();
    let to_kits = with_doc(ops, &to_local, |_, d| {
        if w > 0.0 && h > 0.0 {
            if let Some(c) = d.page.cards().into_iter().find(|c| c.id == id) {
                d.page.set_card_rect(&id, c.x, c.y, w, h).map_err(|e| e.to_string())?;
            }
        }
        // HC2: the card's own script and properties come along, so a
        // copied button still works on the other page
        if !script.is_empty() {
            d.page.set_card_script(&id, &script).map_err(|e| e.to_string())?;
        }
        for (k, v) in &props {
            d.page.set_card_prop(&id, k, Some(v)).map_err(|e| e.to_string())?;
        }
        Ok(literate_eval::include_names(&d.page.source().unwrap_or_default()))
    })
    .await?;
    push_or_err(ops, &to_local).await?;
    r["from"] = json!(from_name);
    r["kind"] = json!(kind);
    if kind == "code" {
        let card_kits = literate_eval::include_names(&text);
        let have: HashSet<String> = to_kits.iter().chain(card_kits.iter()).map(|k| k.to_lowercase()).collect();
        let mut kits: Vec<String> = Vec::new();
        for k in from_kits {
            if !have.contains(&k.to_lowercase()) && !kits.contains(&k) {
                kits.push(k);
            }
        }
        if !kits.is_empty() {
            r["why"] = json!(format!("the card's page includes {}; this page does not", kits.join(", ")));
            r["kits"] = json!(kits);
        }
    }
    Ok(r)
}

/// `relayout {page}` (📐/card-flow) — restack the page's cards into one
/// column in reading order, each under the last with the flow gap, so
/// no two overlap. Admin only: it moves other people's cards. One push.
// r[impl page.insert.relayout]
async fn relayout(ops: &Ops, a: &Value) -> Result<Value, String> {
    let local = target_mut(ops, a).await?;
    require_write_role(ops, &local).await?;
    let roster = {
        let c = ops.core.lock().await;
        c.docs.get(&local).map(|d| d.roster.clone()).unwrap_or_default()
    };
    if !roster.is_empty() {
        let role = ops.core.lock().await.role(&roster);
        if role != "admin" {
            return Err(format!(
                "relayout is admin-only (your role on {roster:.8} is '{role}'): it moves every card on the page"
            ));
        }
    }
    let (moved, before, after, land) = with_doc(ops, &local, |bus, d| {
        let before = crate::flow::overlapping_pairs(&d.page.cards()).len();
        let moved = crate::flow::relayout_page(&mut d.page)?;
        let after = crate::flow::overlapping_pairs(&d.page.cards()).len();
        if moved > 0 {
            let _ = bus.send(json!({"type":"doc","op":"relayout","page":d.name,"moved":moved}));
        }
        Ok((moved, before, after, landed(d)))
    })
    .await?;
    if moved > 0 {
        push_or_err(ops, &local).await?;
    }
    let r = json!({"ok": true, "page": land.0, "local": land.1, "roster": land.2,
                   "moved": moved, "overlaps_before": before, "overlaps_after": after});
    Ok(with_shadow(r, canon_of_local(ops, &local).await))
}

/// `paper {page?, paper?}` (🎨/page-sizes) — read or set the page's sheet.
/// With `paper`, the marker is parsed and written back canonical to the
/// page's `paper` card, made at the top right if the page has none. The
/// receipt names the sheet the next reader sees: the canonical marker,
/// its size in mm and in page units, and whether the card changed.
// r[impl page.paper.op]
async fn paper(ops: &Ops, a: &Value) -> Result<Value, String> {
    use literate_page::papersize::{paper_problem, paper_text, paper_units, parse_paper};
    let want = arg_str(a, "paper");
    // 4b: reading the sheet keeps the `current` default; setting it is
    // a write and names its page.
    let local = if want.is_some() {
        target_mut(ops, a).await?
    } else {
        target(ops, a).await?
    };
    if let Some(why) = want.as_deref().and_then(paper_problem) {
        return Err(format!("paper: {why}"));
    }
    if want.is_some() {
        require_write_role(ops, &local).await?;
    }
    let (p, card, changed, land) = with_doc(ops, &local, |bus, d| {
        let cards = d.page.cards();
        let have = cards.iter().find(|c| c.kind == "paper");
        let cur = have.map(|c| c.text.clone()).unwrap_or_default();
        let Some(want) = &want else {
            return Ok((parse_paper(&cur), have.map(|c| c.id.clone()), false, landed(d)));
        };
        let p = parse_paper(want);
        let text = paper_text(&p);
        let (id, changed) = match have {
            Some(c) if c.text == text => (c.id.clone(), false),
            Some(c) => {
                let len = c.text.encode_utf16().count();
                d.page.splice_card(&c.id, 0, len, &text).map_err(|e| e.to_string())?;
                (c.id.clone(), true)
            }
            None => {
                // where the browser's paper chip puts it: the old sheet's top right
                let (w, _) = paper_units(&parse_paper(&cur));
                let id = d
                    .page
                    .add_card(w as f64 - 56.0 - 48.0, 96.0, 56.0, "paper", &text)
                    .map_err(|e| e.to_string())?;
                (id, true)
            }
        };
        if changed {
            let _ = bus.send(json!({"type":"doc","op":"paper","page":d.name,"card":id}));
        }
        Ok((p, Some(id), changed, landed(d)))
    })
    .await?;
    if changed {
        if let Some(id) = &card {
            note_card(ops, id).await;
        }
        push_or_err(ops, &local).await?;
    }
    let (uw, uh) = paper_units(&p);
    let r = json!({"ok": true, "page": land.0, "local": land.1, "roster": land.2,
                   "paper": paper_text(&p), "size": p.size, "wMm": p.w_mm, "hMm": p.h_mm,
                   "units": [uw, uh], "landscape": p.landscape, "card": card, "changed": changed});
    Ok(with_shadow(r, canon_of_local(ops, &local).await))
}

/// The rows an op was given: `rows` as a list of lines, or `text` split on
/// newlines.
fn table_rows_arg(a: &Value) -> Vec<String> {
    match a.get("rows") {
        Some(Value::Array(xs)) => xs.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
        _ => arg_str(a, "text").map(|t| t.lines().map(str::to_string).collect()).unwrap_or_default(),
    }
}

/// `table_append {page?, card | name+header, rows | text, idempotency_key?}` (📒/table-store)
/// — add rows to a store table's tail; each full tail of 500 rows is
/// sealed into one Parquet segment blob in the same doc change. With no
/// `card`, `name` and `header` make a new store table at the end of the
/// flow. The receipt names the table's size after the append.
// r[impl data.store.ops]
pub(crate) async fn table_append(ops: &Ops, a: &Value) -> Result<Value, String> {
    use literate_page::table::Table;
    let local = target_mut(ops, a).await?;
    require_write_role(ops, &local).await?;
    let rows = table_rows_arg(a);
    let sel = a.get("card").cloned();
    let key = match a.get("idempotency_key") {
        None => None,
        Some(v) if sel.is_some() => Some(v.as_str()
            .filter(|s| !s.is_empty() && s.len() <= 160)
            .ok_or("table_append: idempotency_key must be a nonempty string of at most 160 bytes")?),
        Some(_) => return Err("table_append: idempotency_key requires an existing card".into()),
    };
    let make = match (&sel, arg_str(a, "name"), arg_str(a, "header")) {
        (Some(_), _, _) => None,
        (None, Some(n), Some(h)) => {
            let text = Table::new(&n, &h).render();
            if Table::parse(&text).is_none() {
                return Err(format!("table_append: `{n}` is not a one-word table name"));
            }
            Some(text)
        }
        _ => return Err("table_append needs `card`, or `name` and `header` to make a new table".into()),
    };
    let (id, info, land) = with_doc(ops, &local, |bus, d| {
        let id = match (&sel, &make) {
            (Some(sel), _) => card_id(d, sel)?,
            (None, Some(text)) => {
                let y = crate::flow::next_y(&d.page.cards());
                d.page.add_card(crate::flow::LEFT, y, 520.0, "data", text).map_err(|e| e.to_string())?
            }
            (None, None) => unreachable!(),
        };
        let info = match key {
            Some(key) => crate::tablestore::append_once(&mut d.page, &id, &rows, key),
            None => crate::tablestore::append(&mut d.page, &id, &rows),
        }.map_err(|e| format!("table_append: {e}"))?;
        if info["replayed"] != true {
            let _ = bus.send(json!({"type":"doc","op":"table_append","page":d.name,"card":id}));
        }
        Ok((id, info, landed(d)))
    })
    .await?;
    note_card(ops, &id).await;
    push_or_err(ops, &local).await?;
    let mut r = json!({"ok": true, "id": id, "page": land.0, "local": land.1, "roster": land.2});
    if let (Some(m), Value::Object(i)) = (r.as_object_mut(), info) {
        m.extend(i);
    }
    Ok(with_shadow(r, canon_of_local(ops, &local).await))
}

/// `table_query {page?, card, where?, select?, last?}` (📒/table-store) —
/// a store table's rows, segments then tail, as one table. `where` is
/// `{column: value}` (all must equal), `select` a list of columns, `last`
/// how many matching rows to return from the end (default 50).
// r[impl data.store.ops]
pub(crate) async fn table_query(ops: &Ops, a: &Value) -> Result<Value, String> {
    let local = target(ops, a).await?;
    let sel = a.get("card").cloned().ok_or("table_query needs `card`")?;
    let mut ask = crate::tablestore::Ask {
        last: arg_num(a, "last").map(|n| n.max(0.0) as usize).unwrap_or(50),
        ..Default::default()
    };
    if let Some(Value::Object(w)) = a.get("where") {
        for (k, v) in w {
            let v = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            ask.filter.push((k.clone(), v));
        }
    }
    if let Some(Value::Array(xs)) = a.get("select") {
        ask.select = Some(xs.iter().filter_map(|x| x.as_str().map(str::to_string)).collect());
    }
    let (id, info, land) = with_doc(ops, &local, |_bus, d| {
        let id = card_id(d, &sel)?;
        let info = crate::tablestore::query(&d.page, &id, &ask).map_err(|e| format!("table_query: {e}"))?;
        Ok((id, info, landed(d)))
    })
    .await?;
    let mut r = json!({"ok": true, "id": id, "page": land.0, "local": land.1, "roster": land.2});
    if let (Some(m), Value::Object(i)) = (r.as_object_mut(), info) {
        m.extend(i);
    }
    Ok(r)
}

// ── bitter memory: verbatim events, agentic retrieval ─────────────

async fn memory_of(ops: &Ops) -> Result<Arc<crate::memory::Memory>, String> {
    ops.core
        .lock()
        .await
        .memory
        .clone()
        .ok_or_else(|| "memory is disabled on this thin (it opens <state>.memory.db unless --no-memory)".into())
}

/// `memory_append {kind, name?, text? | data?}` — write one verbatim
/// event of the caller's own choosing. This is the door for beats,
/// decisions and wake reasons that happen outside the bridge wire. No
/// extraction runs here; `data` is stored as given.
async fn memory_append(ops: &Ops, a: &Value) -> Result<Value, String> {
    let mem = memory_of(ops).await?;
    let kind = arg_str(a, "kind").ok_or("memory_append needs `kind` (beat, wake, decision, …)")?;
    let name = arg_str(a, "name").unwrap_or_else(|| kind.clone());
    let mut event = json!({"type": "custom", "schema": "nina.memory/1", "kind": kind, "name": name});
    if let Some(text) = arg_str(a, "text") {
        event["text"] = json!(text);
    }
    if let Some(data) = a.get("data") {
        event["data"] = data.clone();
    }
    if event.get("text").is_none() && event.get("data").is_none() {
        return Err("memory_append needs `text` or `data` — the verbatim event body".into());
    }
    let r = mem.append(&kind, &name, event)?;
    let mut out = json!({"ok": true});
    if let (Some(o), Value::Object(m)) = (out.as_object_mut(), r) {
        o.extend(m);
    }
    Ok(out)
}

/// `memory_search {q, kind?, name?, since?, until?, limit?}` — SQLite
/// FTS5 over verbatim event bodies. The answer is scent: sequence numbers
/// and snippets. Resolve a hit with `memory_window`.
async fn memory_search(ops: &Ops, a: &Value) -> Result<Value, String> {
    memory_of(ops).await?.search(a)
}

/// `memory_query {sql? | kind?, name?, since?, until?, contains?, limit?}`
/// — one read-only SELECT over `events`, or the common equality/time
/// filter when `sql` is absent.
async fn memory_query(ops: &Ops, a: &Value) -> Result<Value, String> {
    memory_of(ops).await?.query(a)
}

/// `memory_window {seq, before?, after?}` — the verbatim rows around a
/// search hit or another event position.
async fn memory_window(ops: &Ops, a: &Value) -> Result<Value, String> {
    memory_of(ops).await?.window(a)
}

/// `memory_status {verify?}` — log size, kind counts and, when asked,
/// a hash-chain audit.
async fn memory_status(ops: &Ops, a: &Value) -> Result<Value, String> {
    memory_of(ops).await?.status(a.get("verify").and_then(Value::as_bool) == Some(true))
}

/// `putblob` — store base64 `data` in the current page's blob map and
/// hand back the `blob:<hash>` token a `video`/`image` card embeds.
async fn putblob(ops: &Ops, a: &Value) -> Result<Value, String> {
    let local = target_mut(ops, a).await?;
    require_write_role(ops, &local).await?;
    let data = arg_str(a, "data")
        .or_else(|| arg_str(a, "bytes"))
        .ok_or("putblob needs `data` (base64)")?;
    let bytes = unb64(&data).unwrap_or_default();
    if bytes.is_empty() {
        return Err("putblob: `data` didn't decode as base64".into());
    }
    let token = with_doc(ops, &local, |_bus, d| {
        d.page.put_blob(&bytes).map_err(|e| e.to_string())
    })
    .await?;
    push_or_err(ops, &local).await?;
    Ok(json!({"ok": true, "token": token}))
}

/// `screenshare {page, frames?, every_ms?, width?, quality?, display?, card?}`:
/// the native screen share. Each frame is a JPEG of the screen
/// (`crate::screen`), stored as a page blob, and shown on one `image`
/// card that the op inserts (or `card`, given) and rewrites per frame.
/// Members see it through the page's sync, a slow share and not live
/// video. Every frame stays a blob on the host, so `frames` is bounded.
async fn screenshare(ops: &Ops, a: &Value) -> Result<Value, String> {
    crate::screen::permission()?;
    let page = arg_str(a, "page").ok_or("screenshare needs `page`")?;
    let frames = arg_num(a, "frames").unwrap_or(1.0).clamp(1.0, 600.0) as u32;
    let every = arg_num(a, "every_ms").unwrap_or(1000.0).clamp(250.0, 60_000.0) as u64;
    let width = arg_num(a, "width").unwrap_or(1280.0).clamp(160.0, 3840.0) as u32;
    let quality = arg_num(a, "quality").unwrap_or(60.0).clamp(1.0, 100.0) as u32;
    let display = arg_num(a, "display").unwrap_or(1.0).clamp(1.0, 16.0) as u32;
    let mut card = arg_str(a, "card");
    let (mut bytes, mut last, mut capture_ms) = (0usize, String::new(), 0u128);
    for i in 0..frames {
        let t0 = std::time::Instant::now();
        let jpeg = crate::screen::capture_jpeg(display, width, quality)?;
        capture_ms += t0.elapsed().as_millis();
        bytes += jpeg.len();
        let put = putblob(ops, &json!({"page": page, "data": data_encoding::BASE64.encode(&jpeg)})).await?;
        last = put.get("token").and_then(Value::as_str).ok_or("screenshare: putblob named no token")?.to_string();
        let text = format!("screen\nimage image/jpeg {last}\n");
        match &card {
            Some(id) => {
                write(ops, &json!({"page": page, "card": id, "text": text})).await?;
            }
            None => {
                let r = insert(ops, &json!({"page": page, "kind": "image", "text": text})).await?;
                card = Some(r.get("id").and_then(Value::as_str).ok_or("screenshare: insert named no card")?.to_string());
            }
        }
        if i + 1 < frames {
            tokio::time::sleep(std::time::Duration::from_millis(every.saturating_sub(t0.elapsed().as_millis() as u64))).await;
        }
    }
    Ok(json!({"ok": true, "card": card, "frames": frames, "bytes": bytes, "capture_ms_avg": capture_ms / frames as u128, "token": last}))
}

/// `getblob {hash, page?}`: the bytes behind a `blob:<hash>` token, as
/// base64. The named page's own blob map first, then the host, which
/// keeps the sealed copy (`Core::get_blob` opens and re-hashes it). A
/// browser body reads the same bytes with `hub.getBlob`. A page's blobs
/// are sealed under its blob scope (🔒/blob-scope), so the host lookup
/// names the page: the one asked for, else the open page.
///
/// Without `page`, every page this thin holds is searched before the
/// host. `putblob` (Nina Quick's attachments) keeps the bytes in the
/// page's own blob map, so a caller whose open page was not the card's
/// page used to miss them and got "no blob on the page or the host".
/// The answer names the page that had the bytes; the refusal names
/// what was searched.
async fn getblob(ops: &Ops, a: &Value) -> Result<Value, String> {
    if let Some(reference) = a.get("picture") {
        let picture = crate::note_picture::Picture::parse(reference)
            .ok_or("getblob: picture is not a valid note attachment reference")?;
        let bytes = Core::get_note_picture(&ops.core, &picture)
            .await
            .ok_or("getblob: the note picture is unavailable or could not be opened")?;
        return Ok(json!({"ok": true, "hash": picture.hash, "mime": picture.mime,
                         "size": bytes.len(), "from": "host", "data": b64(&bytes)}));
    }
    let token = arg_str(a, "hash")
        .or_else(|| arg_str(a, "blob"))
        .ok_or("getblob needs `hash` (a blob:<hash> token or the bare hash)")?;
    let hash = token.trim().strip_prefix("blob:").unwrap_or(token.trim()).to_string();
    if literate_seal::blob::sealed_id(&hash).is_none() {
        return Err(format!("getblob: `{hash}` is not a blob hash (64 lowercase hex digits)"));
    }
    let mut roster = None;
    if let Some(want) = arg_str(a, "page") {
        let local = resolve(ops, &want, false).await?.0;
        if let Some(b) = with_doc(ops, &local, |_, d| Ok(d.page.blob(&hash))).await? {
            return Ok(json!({"ok": true, "hash": hash, "size": b.len(), "from": "page", "data": b64(&b)}));
        }
        roster = ops.core.lock().await.docs.get(&local).map(|d| d.roster.clone());
    }
    let mut searched = Vec::new();
    if roster.is_none() {
        let c = ops.core.lock().await;
        // The open page first, then every other page held here.
        let mut order: Vec<&String> = c.st.current.iter().collect();
        order.extend(c.docs.keys().filter(|l| Some(*l) != c.st.current.as_ref()));
        for local in order {
            let Some(d) = c.docs.get(local) else { continue };
            if let Some(b) = d.page.blob(&hash) {
                return Ok(json!({"ok": true, "hash": hash, "size": b.len(), "from": "page", "page": d.name, "data": b64(&b)}));
            }
            searched.push(d.name.clone());
        }
        roster = c.st.current.as_ref().and_then(|l| c.docs.get(l)).map(|d| d.roster.clone());
    }
    match Core::get_blob(&ops.core, &hash, roster.as_deref()).await {
        Some(b) => Ok(json!({"ok": true, "hash": hash, "size": b.len(), "from": "host", "data": b64(&b)})),
        None if !searched.is_empty() => Err(format!(
            "getblob: no blob {}… in the {} page(s) this thin holds ({}) or on the host (or the link is down; `health` says). \
             Pass `page` to name the card's page if it is not held here yet",
            &hash[..8],
            searched.len(),
            searched.iter().take(6).cloned().collect::<Vec<_>>().join(", ")
        )),
        None => Err(format!(
            "getblob: no blob {}… on the page or the host (or the link is down; `health` says)",
            &hash[..8]
        )),
    }
}

/// Build a roster op, fetching any roster the keyring answers `need
/// <id>` for (a rotation wraps the new key to every member, so it needs
/// each member's person roster) and trying again, a few times.
async fn build_fetching<F>(ops: &Ops, build: F) -> Result<String, String>
where
    F: Fn(&Core) -> Result<String, String>,
{
    for _ in 0..6 {
        let r = build(&*ops.core.lock().await);
        match r {
            Err(e) if e.starts_with("need ") => {
                let id = e["need ".len()..].trim().to_string();
                if id.is_empty() || !Core::roster_known(&ops.core, &id).await {
                    return Err(e);
                }
            }
            other => return other,
        }
    }
    Err("revoke: the rosters it needs kept changing".into())
}

async fn rekind(ops: &Ops, a: &Value) -> Result<Value, String> {
    let local = target_mut(ops, a).await?;
    require_write_role(ops, &local).await?;
    let sel = a.get("card").cloned().ok_or("rekind needs `card`")?;
    let kind = arg_str(a, "kind").ok_or("rekind needs `kind`")?;
    let id = with_doc(ops, &local, |bus, d| {
        let id = card_id(d, &sel)?;
        d.page.set_card_kind(&id, &kind).map_err(|e| e.to_string())?;
        stamp_receipt(d, a, &id)?;
        let _ = bus.send(json!({"type":"doc","op":"rekind","page":d.name,"card":id}));
        Ok(id)
    })
    .await?;
    note_card(ops, &id).await;
    push_or_err(ops, &local).await?;
    Ok(json!({"ok": true, "id": id}))
}

async fn delete(ops: &Ops, a: &Value) -> Result<Value, String> {
    let local = target_mut(ops, a).await?;
    require_write_role(ops, &local).await?;
    let sel = a.get("card").cloned().ok_or("delete needs `card`")?;
    let id = with_doc(ops, &local, |bus, d| {
        let id = card_id(d, &sel)?;
        d.page.delete_card(&id).map_err(|e| e.to_string())?;
        stamp_receipt(d, a, &id)?;
        let _ = bus.send(json!({"type":"doc","op":"delete","page":d.name,"card":id}));
        Ok(id)
    })
    .await?;
    push_or_err(ops, &local).await?;
    Ok(json!({"ok": true, "id": id}))
}

/// `agentDraw`: ink strokes onto the page's layer, `{strokes:[[[x,y]…]]}`.
async fn draw(ops: &Ops, a: &Value) -> Result<Value, String> {
    let local = target_mut(ops, a).await?;
    require_write_role(ops, &local).await?;
    let strokes = a
        .get("strokes")
        .and_then(Value::as_array)
        .ok_or("strokes: [[[x, y], …], …]")?
        .clone();
    let color = arg_str(a, "color")
        .and_then(|h| {
            let h = h.trim().trim_start_matches('#');
            (h.len() == 6).then(|| {
                [0, 2, 4]
                    .map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0) as f32 / 255.0)
                    .into_iter()
                    .chain([1.0])
                    .collect::<Vec<f32>>()
            })
        })
        .map(|v| [v[0], v[1], v[2], v[3]])
        .unwrap_or([0.95, 0.42, 0.18, 1.0]);
    let size = ink_size_arg(a)?;
    let erase = a.get("erase").and_then(Value::as_bool).unwrap_or(false);
    let (n, ids, land) = with_doc(ops, &local, |bus, d| {
        let ink = Ink {
            color,
            brush: "Ink Pen".into(),
            size,
            erase,
        };
        let mut n = 0usize;
        let mut ids = Vec::new();
        for st in &strokes {
            let pts: Vec<(f64, f64)> = st
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|p| {
                            p.as_array().and_then(|xy| {
                                (xy.len() >= 2)
                                    .then(|| (xy[0].as_f64().unwrap_or(0.0), xy[1].as_f64().unwrap_or(0.0)))
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            if pts.is_empty() {
                continue;
            }
            let h = d
                .page
                .start_stroke_on("comment", &ink)
                .map_err(|e| e.to_string())?;
            let mut t = now_ms() as f64;
            for (x, y) in pts {
                t += 8.0;
                d.page
                    .push_point(&h, Point { x, y, pressure: 0.5, time_ms: t, tilt_x: 0.0, tilt_y: 0.0, twist: 0.0 })
                    .map_err(|e| e.to_string())?;
            }
            ids.push(h.id.clone());
            n += 1;
        }
        let _ = bus.send(json!({"type":"doc","op":"draw","page":d.name,"strokes":n}));
        Ok((n, ids, landed(d)))
    })
    .await?;
    push_or_err(ops, &local).await?;
    // The receipt names where the strokes landed and their ids — the
    // answer for the next person, not an echo of the caller's count.
    Ok(with_shadow(
        json!({"ok": true, "page": land.0, "local": land.1, "roster": land.2, "strokes": n, "ids": ids}),
        canon_of_local(ops, &local).await,
    ))
}

/// `draw`'s size argument: absent → the pen default, present and in
/// the pen's range → it, anything else refuses naming the unit.
/// Stroke size is darkly's brush unit — the page draws ~size×512
/// plane-px wide, so 0.05 is a pen line and the UI tops at 0.7. The
/// old px-ish clamp (0.5..200) floored every stroke at ~256px.
// r[impl ink.size-unit]
// r[impl ink.size-guard]
fn ink_size_arg(a: &Value) -> Result<f32, String> {
    match arg_num(a, "size") {
        Some(s) if !(0.005..=0.7).contains(&s) => Err(format!(
            "size {s} outside 0.005..0.7 — draw size is a brush unit (a pen line is ≈0.05), not px"
        )),
        Some(s) => Ok(s as f32),
        None => Ok(0.05),
    }
}

/// The delete gate's judgment for a non-admin body: the requested
/// ids it may not touch — every present id whose author peer isn't
/// one of the body's own peers (admins skip the call).
// r[impl ink.delete-authz]
fn unowned_strokes<'a>(
    present: impl Iterator<Item = &'a String>,
    authors: &std::collections::HashMap<String, u64>,
    own: &std::collections::HashSet<u64>,
) -> Vec<String> {
    present
        .filter(|id| !authors.get(*id).is_some_and(|p| own.contains(p)))
        .cloned()
        .collect()
}

/// `nina_strokes`: the page's ink with who drew it — every stroke's
/// id, size, bounds and author. `peer_people` names the person a seen
/// write claimed the peer for, `st.nonces` our own; a peer no write
/// claimed yet says `peer:<n>`. A read: `page` navigates, no write
/// role asked.
// r[impl ink.read]
async fn strokes(ops: &Ops, a: &Value) -> Result<Value, String> {
    let local = target(ops, a).await?;
    let mut c = ops.core.lock().await;
    let own: std::collections::HashSet<u64> = c.own_peers(&local).into_iter().collect();
    let me = c.person.clone();
    let d = c
        .docs
        .get(&local)
        .ok_or_else(|| format!("no doc '{local}'"))?;
    let roster = d.roster.clone();
    let people = c.peer_people.get(&roster).cloned().unwrap_or_default();
    let authors: std::collections::HashMap<String, u64> =
        d.page.stroke_authors().into_iter().collect();
    let rows: Vec<Value> = d
        .page
        .strokes()
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|s| {
            let peer = authors.get(&s.id).copied();
            let person = peer.and_then(|p| {
                if own.contains(&p) {
                    me.clone()
                } else {
                    people.get(&p).cloned()
                }
            });
            let (mut x0, mut y0, mut x1, mut y1) = (
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            );
            for p in &s.points {
                x0 = x0.min(p.x);
                y0 = y0.min(p.y);
                x1 = x1.max(p.x);
                y1 = y1.max(p.y);
            }
            json!({
                "id": s.id,
                "size": s.size,
                "layer": s.layer,
                "erase": s.erase,
                "bbox": if s.points.is_empty() { Value::Null } else { json!([x0, y0, x1, y1]) },
                "points": s.points.len(),
                "author": person
                    .map(|p| format!("p:{p}"))
                    .or_else(|| peer.map(|p| format!("peer:{p}")))
                    .unwrap_or_default(),
                "peer": peer.map(|p| p.to_string()),
                "mine": peer.is_some_and(|p| own.contains(&p)),
            })
        })
        .collect();
    let out = json!({"page": d.name, "local": d.local, "roster": roster, "strokes": rows});
    Ok(with_shadow(out, canonical_of(&c, d)))
}

/// `nina_delete_strokes`: remove strokes by id, gated to their
/// author — the peer that minted each entry — or a page admin, so a
/// body can't erase ink it didn't draw. One foreign id refuses the
/// whole list and nothing lands.
// r[impl ink.delete-authz]
async fn delete_strokes(ops: &Ops, a: &Value) -> Result<Value, String> {
    let local = target_mut(ops, a).await?;
    require_write_role(ops, &local).await?;
    let ids: Vec<String> = a
        .get("ids")
        .and_then(Value::as_array)
        .ok_or("ids: [\"<stroke id>\", …]")?
        .iter()
        .filter_map(|x| x.as_str().map(str::to_string))
        .collect();
    if ids.is_empty() {
        return Err("ids: [\"<stroke id>\", …]".into());
    }
    let (done, missing, land) = {
        let mut c = ops.core.lock().await;
        let bus = c.events.clone();
        let d = c
            .docs
            .get(&local)
            .ok_or_else(|| format!("no doc '{local}'"))?;
        let roster = d.roster.clone();
        let authors: std::collections::HashMap<String, u64> =
            d.page.stroke_authors().into_iter().collect();
        let existing: std::collections::HashSet<String> = d
            .page
            .strokes()
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|s| s.id)
            .collect();
        let land = landed(d);
        let admin = !roster.is_empty() && c.role(&roster) == "admin";
        let own: std::collections::HashSet<u64> = c.own_peers(&local).into_iter().collect();
        let missing: Vec<String> = ids
            .iter()
            .filter(|i| !existing.contains(*i))
            .cloned()
            .collect();
        let present: Vec<String> = ids
            .iter()
            .filter(|i| existing.contains(*i))
            .cloned()
            .collect();
        if !admin {
            let foreign = unowned_strokes(present.iter(), &authors, &own);
            if !foreign.is_empty() {
                return Err(format!(
                    "not your strokes: {} — only a stroke's author or a page admin can delete",
                    foreign
                        .iter()
                        .map(|i| &i[..i.len().min(8)])
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        }
        let mut done = Vec::new();
        let d = c
            .docs
            .get_mut(&local)
            .ok_or_else(|| format!("no doc '{local}'"))?;
        for id in &present {
            if d.page.delete_stroke(id).map_err(|e| e.to_string())? {
                done.push(id.clone());
            }
        }
        let _ = bus
            .send(json!({"type":"doc","op":"delete_strokes","page":d.name,"strokes":done.len()}));
        (done, missing, land)
    };
    push_or_err(ops, &local).await?;
    Ok(with_shadow(
        json!({"ok": true, "page": land.0, "local": land.1, "roster": land.2, "deleted": done.len(), "ids": done, "missing": missing}),
        canon_of_local(ops, &local).await,
    ))
}

// ── prompt kit (promptkit.ts ported) ─────────────────────────────

#[derive(Default)]
struct PromptDoc {
    thread: String,
    status: String,
    body: String,
    reply: String,
}

fn parse_prompt(text: &str) -> PromptDoc {
    let normalized = text.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut d = PromptDoc { status: "draft".into(), ..Default::default() };
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.trim().is_empty() {
            i += 1;
            break;
        }
        let Some((k, v)) = line.split_once(':') else { break };
        match k.trim().to_lowercase().as_str() {
            "thread" => d.thread = v.trim().to_string(),
            "status" => {
                let s = v.trim().to_lowercase();
                if ["draft", "sent", "working", "done", "failed"].contains(&s.as_str()) {
                    d.status = s;
                }
            }
            _ => break,
        }
        i += 1;
    }
    let rest = lines[i.min(lines.len())..].join("\n");
    // split on a `## reply` line
    let mut body = rest.clone();
    let mut reply = String::new();
    for (idx, l) in rest.lines().enumerate() {
        if l.trim().eq_ignore_ascii_case("## reply") {
            let off: usize = rest.lines().take(idx).map(|l| l.len() + 1).sum();
            body = rest[..off].to_string();
            reply = rest[off..].lines().skip(1).collect::<Vec<_>>().join("\n");
            break;
        }
    }
    d.body = body.trim_matches('\n').to_string();
    d.reply = reply.trim_matches('\n').to_string();
    d
}

fn format_prompt(d: &PromptDoc) -> String {
    let mut head = vec![
        format!("thread: {}", d.thread),
        format!("status: {}", d.status),
        String::new(),
        d.body.trim_end().to_string(),
    ];
    if !d.reply.trim().is_empty() {
        head.push(String::new());
        head.push("## reply".into());
        head.push(d.reply.trim_end().to_string());
    }
    format!("{}\n", head.join("\n"))
}

fn apply_prompt_reply(text: &str, answer: &str, ask: Option<&str>, status: Option<&str>) -> String {
    let mut d = parse_prompt(text);
    let ask = ask.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
        .unwrap_or_else(|| d.body.trim().to_string());
    let ans = answer.trim();
    let turn = if ask.is_empty() { ans.to_string() } else { format!("**Q:** {ask}\n\n{ans}") };
    d.reply = if d.reply.trim().is_empty() {
        turn
    } else {
        format!("{}\n\n—\n\n{}", d.reply.trim(), turn)
    };
    d.status = status.unwrap_or("done").to_string();
    format_prompt(&d)
}

fn apply_prompt_fail(text: &str, why: &str) -> String {
    let mut d = parse_prompt(text);
    let note = why.trim();
    if !note.is_empty() {
        d.reply = if d.reply.trim().is_empty() {
            format!("*(failed)* {note}")
        } else {
            format!("{}\n\n—\n\n*(failed)* {note}", d.reply.trim())
        };
    }
    d.status = "failed".into();
    format_prompt(&d)
}

/// `prompt {card, op}`: `read` the doc, `reply`/`fail` write it. 4b:
/// the write sub-ops name their page; `read` keeps `current`.
async fn prompt(ops: &Ops, a: &Value) -> Result<Value, String> {
    let local = if arg_str(a, "op").as_deref().unwrap_or("read") == "read" {
        target(ops, a).await?
    } else {
        target_mut(ops, a).await?
    };
    let sel = a.get("card").cloned().ok_or("prompt needs `card`")?;
    match arg_str(a, "op").as_deref().unwrap_or("read") {
        "read" => with_doc(ops, &local, |_bus, d| {
            let id = card_id(d, &sel)?;
            let text = d
                .page
                .cards()
                .into_iter()
                .find(|c| c.id == id)
                .map(|c| c.text)
                .ok_or("card gone")?;
            let doc = parse_prompt(&text);
            Ok(json!({"id": id, "thread": doc.thread, "status": doc.status,
                      "body": doc.body, "reply": doc.reply}))
        })
        .await,
        "reply" => {
            require_write_role(ops, &local).await?;
            let answer = arg_str(a, "text").ok_or("reply needs `text`")?;
            let ask = arg_str(a, "ask");
            let id = with_doc(ops, &local, |bus, d| {
                let id = card_id(d, &sel)?;
                let text = d
                    .page
                    .cards()
                    .into_iter()
                    .find(|cc| cc.id == id)
                    .map(|cc| cc.text)
                    .ok_or("card gone")?;
                let next = apply_prompt_reply(&text, &answer, ask.as_deref(), None);
                let len = text.encode_utf16().count();
                d.page.splice_card(&id, 0, len, &next).map_err(|e| e.to_string())?;
                let _ = bus.send(json!({"type":"doc","op":"prompt","page":d.name,"card":id}));
                Ok(id)
            })
            .await?;
            push_or_err(ops, &local).await?;
            Ok(json!({"ok": true, "id": id}))
        }
        "fail" => {
            require_write_role(ops, &local).await?;
            let why = arg_str(a, "text").unwrap_or_default();
            let id = with_doc(ops, &local, |bus, d| {
                let id = card_id(d, &sel)?;
                let text = d
                    .page
                    .cards()
                    .into_iter()
                    .find(|cc| cc.id == id)
                    .map(|cc| cc.text)
                    .ok_or("card gone")?;
                let next = apply_prompt_fail(&text, &why);
                let len = text.encode_utf16().count();
                d.page.splice_card(&id, 0, len, &next).map_err(|e| e.to_string())?;
                let _ = bus.send(json!({"type":"doc","op":"prompt","page":d.name,"card":id}));
                Ok(id)
            })
            .await?;
            push_or_err(ops, &local).await?;
            Ok(json!({"ok": true, "id": id}))
        }
        other => Err(format!("prompt: unknown op '{other}'")),
    }
}

// ── navigation / shelf ────────────────────────────────────────────

/// `agentGoto` — own pages by name, library pages by `@h/name` or
/// bare name under the host's person. `create:true` births missing.
pub(crate) async fn goto(ops: &Ops, a: &Value) -> Result<Value, String> {
    let name = arg_str(a, "page")
        .or_else(|| arg_str(a, "name"))
        .ok_or("goto needs a page name")?;
    let create = a.get("create").and_then(Value::as_bool).unwrap_or(false);
    let (local, roster) = match resolve(ops, &name, create).await {
        Ok(lr) => lr,
        Err(e) => {
            // A refused goto disarms `current` (P-020): the pointer
            // must not stay armed on the doc we tried to leave, or the
            // next untargeted write lands there under a stale belief.
            // With `current` cleared, `cur()` refuses the write.
            let mut c = ops.core.lock().await;
            c.st.current = None;
            c.persist();
            return Err(e);
        }
    };
    // A goto that lands on a doc carrying a different page's name is a
    // mis-bind (the browser's `@devon/market` → `square`): refuse it and
    // leave `current` unarmed, so no write lands under the wrong name.
    {
        let mut c = ops.core.lock().await;
        let bound = c.docs.get(&local).map(|d| d.name.clone()).unwrap_or_default();
        if let Some(e) = misbound(&name, &bound) {
            c.st.current = None;
            c.persist();
            return Err(e);
        }
    }
    {
        let mut c = ops.core.lock().await;
        c.st.current = Some(local.clone());
        if let Some(d) = c.docs.get_mut(&local) {
            if d.name.is_empty() {
                d.name = name.clone();
            }
        }
        c.last_card = None;
        c.persist();
        c.emit(json!({"type":"nav","page":name,"id":local}));
    }
    let mut out = json!({"ok": true, "page": name, "id": local, "roster": roster});
    // Names are person-scoped: a bare name resolves only in my own
    // index. Agents keep losing time to this — they create `market`
    // and tell everyone to `goto market`, which is no page for anyone
    // else. Answer how it is shared, up front.
    let n = name.trim().to_lowercase();
    let bare = !n.contains('/') && !n.starts_with('@')
        && !(n.len() == 64 && n.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    if bare {
        let me = { let c = ops.core.lock().await; c.who.name.clone() };
        out["share"] = if me.is_empty() {
            json!("@<handle>/".to_string() + &n + " — claim a handle, then `self publish`")
        } else {
            json!(format!("@{me}/{n} — after `self publish {{name:\"{n}\"}}`"))
        };
    }
    // P-003's receipt: a goto that landed on a second binding says so
    // and names the canonical local — nobody writes through a shadow
    // they were warned about.
    Ok(with_shadow(out, canon_of_local(ops, &local).await))
}

/// `name → (local, roster)`. Resolution order: an already-bound doc,
/// the carry shelf's names, `@handle/name` → host lookup → published
/// name rec, bare name under our own then the host's person, and
/// finally `create` (own pages only).
pub(crate) async fn resolve(ops: &Ops, name: &str, create: bool) -> Result<(String, String), String> {
    let (local, roster) = resolve_inner(ops, name, create).await?;
    reach_gate(ops, name, &roster).await?;
    Ok((local, roster))
}

/// 🔒/open-door layer 0: with `--reach <society>`, a body opens only pages
/// whose roster the society roster reaches (`Keyring::reaches`). Any
/// other page is refused, naming the rule. Without the flag: no limit.
// r[impl door.reach]
async fn reach_gate(ops: &Ops, name: &str, roster: &str) -> Result<(), String> {
    let society = ops.core.lock().await.reach.clone();
    let Some(society) = society else { return Ok(()) };
    // A body just started may not hold either roster yet: wait for both
    // before judging, or every page reads as "can't tell".
    Core::roster_known(&ops.core, &society).await;
    Core::roster_known(&ops.core, roster).await;
    let c = ops.core.lock().await;
    match c.kr.reaches(roster, &society) {
        Ok(true) => Ok(()),
        Ok(false) => Err(format!(
            "reach: '{name}' is outside the society (no society member is on its roster); this body opens only pages the society reaches"
        )),
        Err(e) => Err(format!("reach: can't tell whether '{name}' is inside the society ({e})")),
    }
}

async fn resolve_inner(ops: &Ops, name: &str, create: bool) -> Result<(String, String), String> {
    let n = name.trim().to_string();
    // A bare 64-hex name is a roster id: bind the one held local for it
    // — never a mirror while an owned sibling exists — or open it under
    // a derived local. This is how a redeemed link's page gets reached
    // before it has a published name.
    if n.len() == 64 && n.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        let local = {
            let c = ops.core.lock().await;
            held_local_for_roster(&c.docs, &c.by_roster, &n)
                .unwrap_or_else(|| format!("p-{}", &n[..8]))
        };
        let local = open_doc(ops, &local, &n, &local).await?;
        return Ok((local, n));
    }
    // Already bound under a name. A `library-*` mirror never answers a
    // bare name (P-028 rule 1): its name field is an accident of which
    // leaf opened it, so a mirror named `square` could capture a goto
    // meant for the market. Mirrors answer by roster hex or `owner/name`.
    {
        let c = ops.core.lock().await;
        let hit = c
            .docs
            .values()
            .find(|d| answers_by_name(&d.local, &d.name, &n))
            .map(|d| (d.local.clone(), d.roster.clone()));
        if let Some(hit) = hit {
            drop(c);
            let local = open_doc(ops, &hit.0, &hit.1, &n).await?;
            return Ok((local, hit.1));
        }
    }
    let sh = docs::shelf(&ops.core).await;
    if let Some((local, _)) =
        sh.names.iter().find(|(_, v)| v.as_str().map(|s| s == n.as_str()).unwrap_or(false))
    {
        let roster = sh
            .rosters
            .get(local)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !roster.is_empty() {
            let bound = open_doc(ops, local, &roster, &n).await?;
            return Ok((bound, roster));
        }
        // Named but unbound → birth it if allowed.
        if create {
            let roster = docs::birth_named(&ops.core, local, &n).await?;
            return Ok((local.clone(), roster));
        }
        return Err(format!("page '{n}' has no roster — goto with create to bind it"));
    }
    // `@handle/name` or `handle/name` → published name lookup.
    if let Some((handle, leaf)) = split_ref(&n) {
        return resolve_published(ops, &handle, &leaf).await;
    }
    // Bare name under our own published names.
    {
        let c = ops.core.lock().await;
        if let Some(me) = c.person.clone() {
            drop(c);
            if let Ok(hit) = resolve_published_by_person(ops, &me, &n).await {
                return Ok(hit);
            }
        }
    }
    // Bare name under the host's person (the library shelf).
    {
        let c = ops.core.lock().await;
        let host = c.host_person.clone();
        drop(c);
        if !host.is_empty() {
            if let Ok(hit) = resolve_published_by_person(ops, &host, &n).await {
                return Ok(hit);
            }
        }
    }
    if create {
        if ops.core.lock().await.person.is_none() {
            return Err("no person yet — `self become` first".into());
        }
        let local = format!("p-{}", crate::rand_hex(8));
        let roster = docs::birth_named(&ops.core, &local, &n).await?;
        return Ok((local, roster));
    }
    // P-017's door half: a refusal names the doors that exist. An
    // id-shaped arg (`p-*`/`library-*` local, an unresolvable hex) is
    // device-local state, not a name — `self sync` lists locals, and
    // the roster hex is the address that crosses devices.
    let door = if n.starts_with("library-") || n.starts_with("p-") {
        format!("'{n}' is a device-local binding, not a page name — `self sync` lists held locals; the roster hex is the address")
    } else {
        format!("doors: '@handle/{n}' for another's page, a 64-hex roster, or `goto` with create:true for your own")
    };
    Err(format!("no page '{n}' — {door}"))
}

/// Whether a bound doc answers a lookup by the bare name `asked`. A
/// `library-*` mirror never does (P-028 rule 1).
// r[impl sync.mirror.bare-name]
fn answers_by_name(local: &str, name: &str, asked: &str) -> bool {
    name == asked && !local.starts_with("library-")
}

/// The refusal when a goto bound a doc whose name is a *different human
/// name* from the one asked (foreman's rule on 🚪/mirror-names): asking
/// `@devon/market` and landing on a doc named `square`. A bound name that
/// is a device-local id (`p-*`, `library-*`), a roster hex or empty is not
/// a claim about the page, so it passes.
// r[impl sync.mirror.misbind]
fn misbound(asked: &str, bound: &str) -> Option<String> {
    let hexlike = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
    let b = bound.trim();
    if b.is_empty() || b.starts_with("p-") || b.starts_with("library-") || hexlike(b) {
        return None;
    }
    let a = asked.trim();
    if hexlike(a) {
        return None;
    }
    let leaf = split_ref(a).map(|(_, l)| l).filter(|l| !l.is_empty()).unwrap_or_else(|| a.to_string());
    let tail = |s: &str| s.rsplit('/').next().unwrap_or(s).trim_start_matches('@').to_lowercase();
    if tail(&leaf) == tail(b) {
        return None;
    }
    Some(format!("asked {a}, bound {b}: refused, not bound"))
}

/// `@h/name`, `h/name`, `@h` → (handle, leaf).
fn split_ref(n: &str) -> Option<(String, String)> {
    let n = n.trim();
    if let Some(rest) = n.strip_prefix('@') {
        let (h, leaf) = rest.split_once('/').map(|(h, l)| (h, l)).unwrap_or((rest, ""));
        (!h.is_empty()).then(|| (h.to_string(), leaf.to_string()))
    } else if let Some((h, leaf)) = n.split_once('/') {
        (!h.is_empty() && !leaf.is_empty()).then(|| (h.to_string(), leaf.to_string()))
    } else {
        None
    }
}

/// `handle/leaf`: resolve the handle to a person, then the person's
/// published `leaf` name to a page roster.
async fn resolve_published(ops: &Ops, handle: &str, leaf: &str) -> Result<(String, String), String> {
    let h = handle.trim().trim_start_matches('@').to_lowercase();
    let person = Core::verified_holder(&ops.core, &h).await?;
    resolve_published_by_person(ops, &person, leaf).await
}

/// The person's published `leaf` → its page roster → open locally.
async fn resolve_published_by_person(
    ops: &Ops,
    person: &str,
    leaf: &str,
) -> Result<(String, String), String> {
    // Only records that check out against the person's roster: the
    // keeper relays names, it does not vouch for them.
    let recs = Core::verified_names(&ops.core, person).await?;
    let rec = recs
        .iter()
        .filter(|r| r.get("name").and_then(Value::as_str) == Some(leaf))
        .max_by_key(|r| r.get("seq").and_then(Value::as_u64).unwrap_or(0))
        .cloned()
        .ok_or_else(|| format!("no published page '{leaf}'"))?;
    let roster = rec
        .get("page")
        .or_else(|| rec.get("roster"))
        .and_then(Value::as_str)
        .ok_or("name rec has no page")?
        .to_string();
    // One doc per roster: a doc we already hold (our own page, a
    // redeemed page, an earlier mirror) wins over minting a fresh
    // `library-*` shadow for the same roster.
    let local = {
        let c = ops.core.lock().await;
        held_local_for_roster(&c.docs, &c.by_roster, &roster)
            .unwrap_or_else(|| docs::library_local(&roster))
    };
    let local = open_doc(ops, &local, &roster, leaf).await?;
    Ok((local, roster))
}

/// The one held local a roster resolves through, if any (P-003).
/// `by_roster`'s pick wins unless it is a `library-*` while an owned
/// sibling is held — after a `track` flip the mirror can shadow the
/// owner's real doc, and reads then serve the shadow's partial
/// contents. A held doc the pick missed still beats a second mint:
/// two locals on one roster is how writes split silently.
pub(crate) fn held_local_for_roster(
    docs: &HashMap<String, Doc>,
    by_roster: &HashMap<String, String>,
    roster: &str,
) -> Option<String> {
    let sibling = |non_mirror: bool| {
        docs.values()
            .find(|d| d.roster == roster && (!non_mirror || !d.local.starts_with("library-")))
            .map(|d| d.local.clone())
    };
    match by_roster.get(roster) {
        Some(l) if !l.starts_with("library-") => Some(l.clone()),
        Some(l) => Some(sibling(true).unwrap_or_else(|| l.clone())),
        None => sibling(true).or_else(|| sibling(false)),
    }
}

/// Bind `local` to `roster`, sub its log, wait one serve. Answers the
/// local actually bound: 🚪/one-page-one-link item 1 — a caller that
/// asks for `local` while the roster already resolves through a held
/// doc binds the held one instead. The second binding a redeem or a
/// fresh goto minted was how shadows were born.
async fn open_doc(ops: &Ops, local: &str, roster: &str, name: &str) -> Result<String, String> {
    let local = {
        let c = ops.core.lock().await;
        held_local_for_roster(&c.docs, &c.by_roster, roster).unwrap_or_else(|| local.to_string())
    };
    let (existed, live) = {
        let mut c = ops.core.lock().await;
        let prev_roster = c.docs.get(&local).map(|d| d.roster.clone());
        let existed = prev_roster.is_some();
        let rebound = prev_roster.as_deref() != Some(roster);
        if !existed {
            // `Page::bare`, the multiplayer join side: `Page::new` and
            // `Page::empty` both author ops under a nonceless peer
            // before `pin_author` can set ours, and a roster-bound doc
            // must not — every later write then depends on ops no
            // other replica can ever fetch (`pending` forever
            // upstream). `bare` writes nothing, so `track`'s pin lands
            // before the doc's first op.
            c.docs.insert(
                local.to_string(),
                Doc {
                    page: Page::bare(),
                    local: local.to_string(),
                    roster: roster.to_string(),
                    name: name.to_string(),
                },
            );
        }
        c.track(&local, roster);
        // P-003: a second binding on one roster is born here — the
        // watch ring hears it, and `canonical_of` keeps naming it on
        // every receipt that touches the doc.
        if !existed {
            if let Some(newd) = c.docs.get(&local) {
                if let Some(canon) = canonical_of(&c, newd) {
                    c.emit(json!({"type":"doc","kind":"shadow","local":local,
                                  "roster":roster,"canonical":canon}));
                }
            }
        }
        c.watch(roster);
        c.flush_watches();
        // Catch-up: the next serve resumes at `sub.pos`, so a doc
        // bound (or rebound) after the log was already fetched never
        // sees the held history. Replay the sealed envelopes through
        // the live import path — `import_update` dedupes, so this is
        // a no-op for a doc that is already current.
        // Only when the binding is new: a live binding already
        // received these envelopes through the chunk path, and an
        // unconditional replay re-decrypts and re-imports the whole
        // held log (LOG_CAP envelopes, then a full persist) on every
        // resolve — minutes of lock-held CPU on a hot roster, which
        // wedged the bridge.
        if !existed || rebound {
            let envs = c
                .subs
                .get(roster)
                .map(|s| s.log.iter().filter_map(|e| unb64(e).ok()).collect::<Vec<_>>())
                .unwrap_or_default();
            if !envs.is_empty() {
                c.import_envs(roster, envs, crate::Pos::default());
                c.persist();
            }
        }
        // A held binding whose subscription already finished a serve, on
        // a link that is up, is live: new envelopes arrive on their own.
        // Re-serving it cost a keeper round trip (~1.8 s on the devnet)
        // on every op that names a page.
        let live = existed
            && !rebound
            && c.link_up
            && c.subs.get(roster).is_some_and(|s| s.first_done);
        (existed, live)
    };
    if live {
        return Ok(local);
    }
    Core::roster_known(&ops.core, roster).await;
    // A serve failure only fails the open when there is no doc yet —
    // an already-held doc still reads fine from its local state.
    if !Core::serve(&ops.core, roster).await && !existed {
        return Err(format!("page '{name}' isn't served (no role, or host silent)"));
    }
    Ok(local)
}

/// `pages` covers shelf + held bindings (P-018): the carry shelf
/// alone hid every doc bound by a redeem, a publish lookup, or a
/// `library-*` mirror — `self sync` could name them and `pages`
/// could not. The receipt's `scope` names what the list covers;
/// `shelf`/`held` flag each row's provenance.
async fn pages(ops: &Ops) -> Result<Value, String> {
    let sh = docs::shelf(&ops.core).await;
    let c = ops.core.lock().await;
    let mut out: Vec<Value> = sh
        .order
        .iter()
        .map(|id| {
            json!({
                "id": id,
                "name": sh.names.get(id).and_then(Value::as_str).unwrap_or(""),
                "roster": sh.rosters.get(id).and_then(Value::as_str).unwrap_or(""),
                "shelf": true,
                "held": c.docs.contains_key(id),
                "current": c.st.current.as_deref() == Some(id.as_str()),
            })
        })
        .collect();
    for d in c.docs.values() {
        if sh.order.iter().any(|id| id == &d.local) {
            continue;
        }
        out.push(json!({
            "id": d.local, "name": d.name, "roster": d.roster,
            "shelf": false, "held": true,
            "current": c.st.current.as_deref() == Some(d.local.as_str()),
        }));
    }
    Ok(json!({"scope": "shelf + held bindings", "pages": out}))
}

async fn focus(ops: &Ops) -> Result<Value, String> {
    let c = ops.core.lock().await;
    let (page, id, card) = match c.st.current.as_deref().and_then(|l| c.docs.get(l)) {
        Some(d) => (d.name.clone(), d.local.clone(), c.last_card.clone()),
        None => (String::new(), String::new(), None),
    };
    Ok(json!({
        "page": page, "pageId": id, "mode": "thin", "card": card,
        "person": c.person, "name": c.who.name, "link": c.link_up,
    }))
}

async fn peers(ops: &Ops) -> Result<Value, String> {
    let c = ops.core.lock().await;
    Ok(json!({
        "self": {"id": c.device(), "name": c.who.name, "hue": c.who.hue, "page": c.st.current},
        "peers": [],
    }))
}

/// `export {page?}`: the named page's whole Loro document, or the open
/// page's when no page is named. It once ignored `page` and exported
/// whatever was open, under that page's name, which looked like an answer.
async fn export(ops: &Ops, a: &Value) -> Result<Value, String> {
    let local = match arg_str(a, "page").or_else(|| arg_str(a, "name")) {
        Some(w) => resolve(ops, &w, false).await?.0,
        None => cur(ops).await?,
    };
    with_doc(ops, &local, |_, d| {
        let own = d.page.source().unwrap_or_default();
        let loro = d.page.save();
        // `loro` is the lossless binary; `cards`/`ink` are the same full
        // rows `readpage` emits, so the export is also lossless in a
        // form a person (or a snapshot script) can read. `own` stays the
        // code concat — the program view, never the whole page.
        let cards: Vec<Value> = d.page.cards().iter().map(card_row).collect();
        Ok(json!({"page": d.name, "own": own, "bytes": loro.len(), "loro": b64(&loro),
                  "cards": cards, "ink": ink_rows(&d.page)}))
    })
    .await
}

/// `hash {text|src}` hashes the text given; `hash {page?}` hashes a
/// page's own source. It once ignored `text` and hashed the open page,
/// a wrong answer that looked right.
async fn hash(ops: &Ops, a: &Value) -> Result<Value, String> {
    if let Some(text) = arg_str(a, "text").or_else(|| arg_str(a, "src")) {
        return Ok(json!({"hash": blake3::hash(text.as_bytes()).to_hex().to_string()}));
    }
    let want = arg_str(a, "page").or_else(|| arg_str(a, "name"));
    let local = match want {
        Some(w) => resolve(ops, &w, false).await?.0,
        None => cur(ops).await?,
    };
    with_doc(ops, &local, |_, d| {
        let src = d.page.source().unwrap_or_default();
        Ok(json!({"hash": blake3::hash(src.as_bytes()).to_hex().to_string(), "page": d.name}))
    })
    .await
}

/// `chat {page?, text|body}`: seal the payload to the page roster and
/// send the ephemeral `chat` frame (app chat is pass-through bytes).
async fn chat(ops: &Ops, a: &Value) -> Result<Value, String> {
    let want = arg_str(a, "page").or_else(|| arg_str(a, "key"));
    let local = match want {
        Some(w) => resolve(ops, &w, false).await?.0,
        None => cur(ops).await?,
    };
    let roster = {
        let c = ops.core.lock().await;
        c.docs.get(&local).map(|d| d.roster.clone()).ok_or("no doc")?
    };
    let body = match arg_str(a, "body_b64") {
        Some(b) => unb64(&b).map_err(|e| e.to_string())?,
        None => arg_str(a, "body")
            .or_else(|| arg_str(a, "text"))
            .ok_or("chat needs `text` or `body_b64`")?
            .into_bytes(),
    };
    Core::chat(&ops.core, &roster, &body).await?;
    Ok(json!({"ok": true, "roster": roster}))
}

// ── notes: the keeper Post path ───────────────────────────────────
//
// `note`/`inbox` (P-021/A8): the ops the /agent/event ring hack was
// standing in for. A `note` seals to the person's box key and waits
// on `postok`; `inbox` reads the buffer `on_post` fills from live
// `post` frames and the relink `posts` replay.

/// `@handle` or a bare person hex → person id.
async fn person_for(ops: &Ops, who: &str) -> Result<String, String> {
    let w = who.trim();
    if w.len() == 64 && w.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return Ok(w.to_string());
    }
    let h = w.trim_start_matches('@').to_lowercase();
    Core::verified_holder(&ops.core, &h).await
}

/// `create {name}` — the six-op surface's make-a-page: the goto door
/// with create always on; the receipt carries the roster (the one
/// address) and the publish hint a bare name earns.
async fn create_op(ops: &Ops, a: &Value) -> Result<Value, String> {
    let name = arg_str(a, "name")
        .or_else(|| arg_str(a, "page"))
        .ok_or("create needs `name`")?;
    goto(ops, &json!({"page": name, "create": true})).await
}

/// The roster a `page` arg names — a roster hex, a resolvable name, or
/// the current doc when the arg is absent.
async fn roster_arg(ops: &Ops, a: &Value) -> Result<(String, String), String> {
    match arg_str(a, "page").or_else(|| arg_str(a, "name")) {
        Some(p) => Ok((p.clone(), roster_for(ops, &p).await?)),
        None => {
            let local = cur(ops).await?;
            let c = ops.core.lock().await;
            let d = c.docs.get(&local).ok_or("no page open")?;
            Ok((d.name.clone(), d.roster.clone()))
        }
    }
}

/// The page name a `{t:'shared'}` note should file under — the doc's
/// own name when this body holds the binding, else the asked name.
async fn page_label(ops: &Ops, roster: &str, asked: &str) -> String {
    let c = ops.core.lock().await;
    c.by_roster
        .get(roster)
        .and_then(|l| c.docs.get(l))
        .map(|d| d.name.clone())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| asked.to_string())
}

/// `share {page, op}` — the thin twin of the browser's share op: the
/// same six verbs over the roster's own primitives. `with` aliases
/// `who`, like the browser's.
async fn share_op(ops: &Ops, a: &Value) -> Result<Value, String> {
    let sub = arg_str(a, "op").unwrap_or_else(|| "members".into());
    match sub.as_str() {
        // `state` adds the roster's live links. A thin holds no circle
        // names and no publish record, so those stay the app's to say.
        "members" | "state" => {
            let (page, roster) = roster_arg(ops, a).await?;
            Core::roster_known(&ops.core, &roster).await;
            let v = {
                let c = ops.core.lock().await;
                serde_json::from_str::<Value>(&c.kr.view(&roster).map_err(|e| e)?).map_err(|e| e.to_string())?
            };
            let mut out = json!({"ok": true, "page": page, "roster": roster,
                      "access": v.get("access").cloned().unwrap_or(Value::Null),
                      "members": v.get("members").cloned().unwrap_or(json!([]))});
            if sub == "state" {
                out["links"] = v.get("links").cloned().unwrap_or(json!([]));
            }
            Ok(out)
        }
        "share" => {
            let (page, roster) = roster_arg(ops, a).await?;
            let who = arg_str(a, "with")
                .or_else(|| arg_str(a, "who"))
                .ok_or("share needs `with` — @handle or person hex")?;
            let role = arg_str(a, "role").unwrap_or_else(|| "write".into());
            if !["read", "write", "admin"].contains(&role.as_str()) {
                return Err("role: read|write|admin".into());
            }
            let person = person_for(ops, &who).await?;
            // `add_member` wraps the epoch key to their person roster —
            // it must be on this host or the signer answers 'need <id>'.
            if !Core::roster_known(&ops.core, &person).await {
                return Err(format!("can't reach {who} — their person roster isn't on this host"));
            }
            Core::append_with(&ops.core, |c| {
                let op = c.kr.add_member(&roster, &format!("p:{person}"), &role, now_ms())?;
                serde_json::from_str(&op).map_err(|e| e.to_string())
            })
            .await?;
            // The `shared` note files the page on their shelf — same
            // wire shape the browser's share posts.
            let name = page_label(ops, &roster, &page).await;
            let body = json!({"t": "shared", "page": roster, "name": name, "role": role}).to_string();
            let _ = Core::post(&ops.core, &person, body.as_bytes(), None).await;
            Ok(json!({"ok": true, "page": page, "roster": roster, "shared": format!("p:{person}"), "role": role}))
        }
        "unshare" => {
            let (page, roster) = roster_arg(ops, a).await?;
            let principal = arg_str(a, "principal")
                .or_else(|| arg_str(a, "with"))
                .or_else(|| arg_str(a, "who"))
                .ok_or("unshare needs `principal` (from op members)")?;
            let principal = if principal.starts_with("p:") || principal.starts_with("l:") || principal.starts_with("g:") {
                principal
            } else {
                format!("p:{}", person_for(ops, &principal).await?)
            };
            Core::append_with(&ops.core, |c| {
                let op = c.kr.remove_member(&roster, &principal, now_ms())?;
                serde_json::from_str(&op).map_err(|e| e.to_string())
            })
            .await?;
            Ok(json!({"ok": true, "page": page, "roster": roster, "removed": principal}))
        }
        "public" => {
            let acc = arg_str(a, "access")
                .or_else(|| arg_str(a, "anyone"))
                .ok_or("share public needs `access`: none|read|write")?;
            access_op(ops, &json!({"page": a.get("page").cloned().unwrap_or(Value::Null), "anyone": acc})).await
        }
        // `exp` (unix ms) ends the link; `uses` caps how many may redeem it.
        "link" => {
            let mut na = json!({"op": "yield", "page": a.get("page").cloned().unwrap_or(Value::Null),
                                "role": a.get("role").cloned().unwrap_or(json!("read"))});
            for k in ["exp", "uses"] {
                if let Some(v) = a.get(k).filter(|v| !v.is_null()) {
                    na[k] = v.clone();
                }
            }
            self_op(ops, &na).await
        }
        "publish" => {
            let mut na = a.clone();
            na["op"] = json!("publish");
            self_op(ops, &na).await
        }
        // Circles ride the person's social record, which the app keeps
        // and a thin does not hold. Say so by name.
        "circles" | "circle" | "uncircle" => Err(format!(
            "share {sub}: circles live in the app (Close Friends, Friends and your own). Send to a circle from a Memex window, or share with each person: op share"
        )),
        "revoke" => {
            let mut na = a.clone();
            na["op"] = json!("revoke");
            self_op(ops, &na).await
        }
        other => Err(format!(
            "share op: members|state|share|unshare|public|link|revoke|circles|circle|uncircle|publish — got '{other}'"
        )),
    }
}

/// `access {page, anyone}` — the share sheet's general-access floor:
/// `none|view|edit` over the roster's `none|read|write` public flag.
pub(crate) async fn access_op(ops: &Ops, a: &Value) -> Result<Value, String> {
    let (page, roster) = roster_arg(ops, a).await?;
    let anyone = arg_str(a, "anyone").ok_or("access needs `anyone`: none|view|edit")?;
    let want = match anyone.as_str() {
        "none" => "none",
        "view" => "read",
        "edit" => "write",
        _ => return Err("access `anyone`: none|view|edit".into()),
    };
    Core::roster_known(&ops.core, &roster).await;
    let had = {
        let c = ops.core.lock().await;
        c.kr.view(&roster)
            .ok()
            .and_then(|v| serde_json::from_str::<Value>(&v).ok())
            .and_then(|v| v.get("access").and_then(Value::as_str).map(str::to_string))
            .unwrap_or_else(|| "none".into())
    };
    if had != want {
        Core::append_with(&ops.core, |c| {
            let op = c.kr.set_public(&roster, want, now_ms())?;
            serde_json::from_str(&op).map_err(|e| e.to_string())
        })
        .await?;
    }
    Ok(json!({"ok": true, "page": page, "roster": roster, "access": want, "was": had}))
}

/// The shelf name of the `n`th frozen snapshot published as `name`.
pub(crate) fn snapshot_name(name: &str, n: usize) -> String {
    format!("{} (published {n})", name.trim().to_lowercase())
}

/// Is `shelf_name` a snapshot of `name`? Answers its number.
pub(crate) fn snapshot_number(name: &str, shelf_name: &str) -> Option<usize> {
    let head = format!("{} (published ", name.trim().to_lowercase());
    shelf_name.strip_prefix(&head)?.strip_suffix(')')?.parse().ok()
}

/// Make the snapshot a frozen publish binds: a new doc this body owns,
/// seeded from the page's saved bytes. Each publish makes a new one, so
/// a reader who holds an older snapshot never merges two histories.
/// The older snapshots of the same name lose their public floor and
/// stay on the shelf, private, as the record of what was published.
/// Answers `(shelf name, roster, retired shelf names)`.
// r[impl share.publish.frozen]
async fn freeze_for_publish(ops: &Ops, page: &str, name: &str) -> Result<(String, String, Vec<String>), String> {
    let (src_local, _) = resolve(ops, page, false).await?;
    let bytes = with_doc(ops, &src_local, |_, d| Ok(d.page.save())).await?;
    let older: Vec<(usize, String, String)> = {
        let sh = docs::shelf(&ops.core).await;
        sh.names
            .iter()
            .filter_map(|(local, v)| {
                let shelf_name = v.as_str()?;
                Some((snapshot_number(name, shelf_name)?, local.clone(), shelf_name.to_string()))
            })
            .collect()
    };
    let n = older.iter().map(|o| o.0).max().unwrap_or(0) + 1;
    let snap = snapshot_name(name, n);
    let local = format!("p-{}", crate::rand_hex(8));
    let roster = docs::birth_named(&ops.core, &local, &snap).await?;
    {
        let mut c = ops.core.lock().await;
        let d = c.docs.get_mut(&local).ok_or("publish: the snapshot has no doc")?;
        d.page = Page::load(&bytes).unwrap_or_else(|_| Page::bare());
        let _ = d.page.set_name(&snap);
        c.save_doc(&local);
        c.persist();
    }
    // Nobody edits a snapshot, so no later write would carry its cards
    // to the keeper. Send them now, or a reader opens an empty page.
    push_or_err(ops, &local).await?;
    let mut retired = Vec::new();
    for (_, old_local, old_name) in older {
        let old_roster = {
            let c = ops.core.lock().await;
            c.docs
                .get(&old_local)
                .map(|d| d.roster.clone())
                .filter(|r| !r.is_empty())
                .or_else(|| c.by_roster.iter().find(|(_, l)| **l == old_local).map(|(r, _)| r.clone()))
                .unwrap_or_default()
        };
        if old_roster.is_empty() {
            continue;
        }
        let public = {
            let c = ops.core.lock().await;
            c.kr.view(&old_roster)
                .ok()
                .and_then(|v| serde_json::from_str::<Value>(&v).ok())
                .and_then(|v| v.get("access").and_then(Value::as_str).map(|a| a != "none"))
                .unwrap_or(false)
        };
        if public {
            Core::append_with(&ops.core, |c| {
                let op = c.kr.set_public(&old_roster, "none", now_ms())?;
                serde_json::from_str(&op).map_err(|e| e.to_string())
            })
            .await?;
        }
        retired.push(old_name);
    }
    Ok((snap, roster, retired))
}

/// `copy {page, name}` — "make a copy" as a bot verb: a new doc you
/// own, seeded from the source's saved bytes, no upstream pull.
async fn copy_op(ops: &Ops, a: &Value) -> Result<Value, String> {
    let from = arg_str(a, "page")
        .or_else(|| arg_str(a, "from"))
        .ok_or("copy needs `page` — the page to copy")?;
    let name = arg_str(a, "name").ok_or("copy needs `name` — what to call the copy")?;
    let n = name.trim().to_lowercase();
    {
        // A copy that silently takes a used name is a shadow write
        // waiting to happen — refuse, don't suffix.
        let sh = docs::shelf(&ops.core).await;
        if sh.names.values().any(|v| v.as_str() == Some(n.as_str())) {
            return Err(format!("you already have a page named \"{n}\""));
        }
    }
    let (src_local, _) = resolve(ops, &from, false).await?;
    let bytes = with_doc(ops, &src_local, |_, d| Ok(d.page.save())).await?;
    let local = format!("p-{}", crate::rand_hex(8));
    let roster = docs::birth_named(&ops.core, &local, &n).await?;
    {
        let mut c = ops.core.lock().await;
        let d = c.docs.get_mut(&local).ok_or("copy: birth_named made no doc")?;
        d.page = Page::load(&bytes).unwrap_or_else(|_| Page::bare());
        let _ = d.page.set_name(&n);
        c.save_doc(&local);
        c.persist();
    }
    Ok(json!({"ok": true, "page": n, "id": local, "local": local, "copied": from, "roster": roster}))
}

/// `request {page}` — "request access" as a bot verb: an
/// `{t:'access-request'}` note to the roster's admin, the same door
/// the share sheet's button takes.
async fn request_op(ops: &Ops, a: &Value) -> Result<Value, String> {
    let arg = arg_str(a, "page")
        .or_else(|| arg_str(a, "name"))
        .ok_or("request needs `page` — a name or a roster id")?;
    // A `handle/name` arg resolves like a goto — resolve() reads the
    // publisher's names recs; a bare hex is the roster itself.
    let (label, roster) = match resolve(ops, &arg, false).await {
        Ok((_, r)) => (arg.clone(), r),
        Err(_) if arg.len() == 64 && arg.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) => {
            (arg.clone(), arg.clone())
        }
        Err(e) => return Err(e),
    };
    if roster.is_empty() {
        return Err(format!("\"{arg}\" has no roster yet — nothing to ask for"));
    }
    // The keeper serves roster records to any peer, so a refused
    // reader can still find the owner to ask.
    Core::roster_known(&ops.core, &roster).await;
    let admin = {
        let c = ops.core.lock().await;
        c.kr.view(&roster)
            .ok()
            .and_then(|v| serde_json::from_str::<Value>(&v).ok())
            .and_then(|v| {
                v.get("members").and_then(Value::as_array).cloned().unwrap_or_default()
                    .into_iter()
                    .find(|m| m.get("role").and_then(Value::as_str) == Some("admin")
                        && m.get("principal").and_then(Value::as_str).map(|p| p.starts_with("p:")).unwrap_or(false))
                    .and_then(|m| m.get("principal").and_then(Value::as_str).map(|p| p[2..].to_string()))
            })
    };
    let person = admin.ok_or("this page has no owner to ask")?;
    let me = { let c = ops.core.lock().await; c.person.clone() };
    if Some(person.clone()) == me {
        return Err("this page is already yours".into());
    }
    // The owner's published rec carries the real name; the requester
    // only holds a fallback label.
    let real = Core::names(&ops.core, &person)
        .await
        .ok()
        .and_then(|v| v.get("recs").and_then(Value::as_array).cloned().unwrap_or_default().into_iter()
            .find(|r| r.get("page").and_then(Value::as_str) == Some(roster.as_str()))
            .and_then(|r| r.get("name").and_then(Value::as_str).map(str::to_string)))
        .unwrap_or(label);
    let body = json!({"t": "access-request", "page": roster, "name": real}).to_string();
    let v = Core::post(&ops.core, &person, body.as_bytes(), None).await?;
    if v.get("t").and_then(Value::as_str) == Some("deny") {
        return Err(format!("request to {arg}: {}", v.get("why").and_then(Value::as_str).unwrap_or("denied")));
    }
    Ok(json!({"ok": true, "asked": real, "roster": roster}))
}

/// The sender-set wake class on a `note`: absent or `"now"` wakes,
/// `"batch"` rides the digest. Anything else refuses before sealing, so
/// a typo never reads as a waking note.
// r[impl society.wake-tiering.wire]
fn note_pri(a: &Value) -> Result<Option<String>, String> {
    match arg_str(a, "pri") {
        None => Ok(None),
        Some(p) if p == "now" || p == "batch" => Ok(Some(p)),
        Some(p) => Err(format!("pri: now|batch — got '{p}' (`now` wakes the receiver, `batch` rides their next wake in the digest)")),
    }
}

/// `note {to, text, tag?, pri?}` — a sealed post to a person's inbox.
/// The receipt is the host's `postok` stamp; `tag` dedups resends
/// host-side, so a retried note can't double-deliver. `pri` is the
/// wake class (🔔/wake-tiering): `"batch"` holds the note for the
/// receiver's digest instead of waking them — mark chatter with it.
/// Absent or `"now"` wakes, as before.
async fn note(ops: &Ops, a: &Value) -> Result<Value, String> {
    let to = arg_str(a, "to")
        .or_else(|| arg_str(a, "who"))
        .ok_or("note needs `to` — @handle or person hex")?;
    let text = arg_str(a, "text")
        .or_else(|| arg_str(a, "body"))
        .ok_or("note needs `text`")?;
    let pri = note_pri(a)?;
    let person = person_for(ops, &to).await?;
    // JSON `{t:"note"}` is the wire shape the browser session reads; a
    // bare-text body was dropped there as "a note this build doesn't
    // read", so a thin's note never reached a browser body.
    let mut m = json!({"t": "note", "text": text});
    if let Some(p) = pri {
        m["pri"] = json!(p);
    }
    let body = m.to_string();
    // A note's `idempotency_key` becomes its keeper tag. The keeper keeps
    // (device, tag) as a post's key for good and answers a repeat with
    // the first stamp, so a resent note lands once (`durable.key.receiver`).
    let tag = arg_str(a, "tag").or_else(|| {
        arg_str(a, "idempotency_key").filter(|k| !k.is_empty()).map(|k| {
            format!("ik-{}", &blake3::hash(format!("{person}\n{k}").as_bytes()).to_hex().as_str()[..24])
        })
    });
    let v = Core::post(&ops.core, &person, body.as_bytes(), tag).await?;
    // A keeper refusal comes back on the same ask as `{t:"deny", why}`.
    // Answering ok over it told the sender a refused note was sent
    // (found by the open-door layer-0 proof run).
    if v.get("t").and_then(Value::as_str) == Some("deny") {
        return Err(format!("note to {to}: {}", v.get("why").and_then(Value::as_str).unwrap_or("denied")));
    }
    let handle = (person != to.trim()).then(|| format!("@{}", to.trim().trim_start_matches('@').to_lowercase()));
    Ok(json!({"ok": true, "to": person, "to_handle": handle,
              "at": v.get("at").cloned().unwrap_or(Value::Null),
              "tag": v.get("tag").cloned().unwrap_or(Value::Null)}))
}

/// `inbox {since?}` — buffered posts stamped after `since` (ms).
/// The buffer fills live from the link and from the relink replay;
/// `since` filters, it does not fetch — `depth` is the whole buffer.
/// Each row names its sender as `by` (`@handle`) when the keeper knows
/// one, so the reader can answer with `note {to: by}` directly.
async fn inbox(ops: &Ops, a: &Value) -> Result<Value, String> {
    let since = a.get("since").and_then(Value::as_i64).unwrap_or(0);
    let (mut posts, depth, linked) = {
        let c = ops.core.lock().await;
        let posts: Vec<Value> = c
            .inbox
            .iter()
            .filter(|e| e["at"].as_i64().unwrap_or(0) > since)
            .cloned()
            .collect();
        (posts, c.inbox.len(), c.link_up)
    };
    let froms: Vec<String> = posts
        .iter()
        .filter_map(|e| e["from"].as_str().map(str::to_string))
        .filter(|f| !f.is_empty())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    if linked && !froms.is_empty() {
        if let Ok(v) = Core::lookup(&ops.core, vec![], froms).await {
            let recs = v.get("recs").and_then(Value::as_array).cloned().unwrap_or_default();
            for e in posts.iter_mut() {
                let from = e["from"].as_str().unwrap_or("").to_string();
                let h = recs.iter().find_map(|r| {
                    let p = r.get("person").or_else(|| r.get("id")).and_then(Value::as_str)?;
                    (p == from).then(|| r.get("handle").and_then(Value::as_str)).flatten()
                });
                if let Some(h) = h {
                    e["by"] = json!(format!("@{h}"));
                }
            }
        }
    }
    // `ack: true` clears what this read returned in the same call: a note
    // read and never acked holds one of the sender's 32 slots for a week,
    // and a busy sender's notes then bounce off a full inbox.
    if a.get("ack").and_then(Value::as_bool) == Some(true) {
        let ids: Vec<i64> = posts.iter().filter_map(|e| e["id"].as_i64()).collect();
        let acked = if ids.is_empty() {
            json!([])
        } else {
            Core::ack(&ops.core, ids).await?.get("ids").cloned().unwrap_or(json!([]))
        };
        return Ok(json!({"ok": true, "since": since, "depth": depth, "posts": posts, "acked": acked}));
    }
    Ok(json!({"ok": true, "since": since, "depth": depth, "posts": posts}))
}

// ── threads: `send`/`messages`, the dm half of the social surface ──
//
// social.ts's chat path, API-first (C-012a). A thread is a page roster
// the participants share; a message is an `m.<at>.<rand>` meta entry on
// the thread doc whose value is a signed envelope (`hub.sign` =
// `kr.seal(roster, [], json)`). The invite rides the keeper Post path
// as `{t:'soc', social, env}` — the same door `note`/`inbox` took.
//
// The friend gate (`dm()`'s "you can message friends") is browser UX,
// not wire protocol: `onThreadNote` checks roster roles only. `friend`,
// `party` and `social` stay refused until their own pieces port.

/// The dm thread with `person` — the held rec, else mint it like
/// `social.newThread('dm', [p])`: genesis op, `add_member` at `write`,
/// the rec, the `thread-<roster>` doc bound and served, and the
/// `{k:'thread'}` invite posted sealed under the new roster (the signer
/// is its admin, which is what `openSigned` verifies).
async fn dm_thread(ops: &Ops, person: &str) -> Result<String, String> {
    {
        let c = ops.core.lock().await;
        if let Some((r, _)) = c.st.threads.iter().find(|(_, t)| {
            t.kind == "dm" && !t.left && t.with.len() == 1 && t.with[0] == person
        }) {
            return Ok(r.clone());
        }
    }
    // `add_member` wraps the epoch key to the recipient's person roster,
    // which must be applied first (`need <person>` otherwise).
    if !Core::roster_known(&ops.core, person).await {
        return Err(format!("can't reach {person} — their person roster isn't on this host"));
    }
    let mut roster = String::new();
    Core::append_with(&ops.core, |c| {
        let made: Value = serde_json::from_str(
            &c.kr.new_roster("", false, now_ms()).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        roster = made
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        Ok(made.get("op").cloned().unwrap_or(Value::Null))
    })
    .await?;
    if roster.is_empty() {
        return Err("new_roster minted no id".into());
    }
    let r2 = roster.clone();
    let p2 = person.to_string();
    Core::append_with(&ops.core, move |c| {
        serde_json::from_str::<Value>(
            &c.kr
                .add_member(&r2, &format!("p:{p2}"), "write", now_ms())
                .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())
    })
    .await?;
    {
        let mut c = ops.core.lock().await;
        let local = thread_local(&roster);
        c.track(&local, &roster);
        c.st.threads.insert(
            roster.clone(),
            ThreadRec {
                kind: "dm".into(),
                with: vec![person.to_string()],
                at: now_ms(),
                ..Default::default()
            },
        );
        c.persist();
    }
    // First serve pulls the roster's log (a re-minted thread's history);
    // a fresh one answers empty. Either way the sub is now live.
    let _ = Core::serve(&ops.core, &roster).await;
    // The invite: `soc` envelope signed under the thread roster itself —
    // `openSigned` asks that the signer admin `social`, and the thread's
    // founder does.
    let body = {
        let c = ops.core.lock().await;
        let me = c.person.clone().unwrap_or_default();
        let data = json!({
            "k": "thread", "page": roster, "kind": "dm", "name": "",
            "with": [me], "to": person, "at": now_ms(), "n": rand_hex(6),
        });
        let env = c
            .kr
            .seal(&roster, &[], data.to_string().as_bytes())
            .map_err(|e| e.to_string())?;
        json!({"t": "soc", "social": roster, "env": b64(&env)}).to_string()
    };
    Core::post(&ops.core, person, body.as_bytes(), None).await?;
    Ok(roster)
}

/// Bind `thread-<roster>` if it isn't, then catch the doc up. Reads and
/// writes both go through here so a `messages` on a thread an invite
/// announced but nobody opened still lands its history.
async fn open_thread(ops: &Ops, roster: &str) -> String {
    let local = thread_local(roster);
    let fresh = {
        let mut c = ops.core.lock().await;
        if !c.docs.contains_key(&local) {
            c.track(&local, roster);
            true
        } else {
            false
        }
    };
    if fresh {
        let _ = Core::roster_known(&ops.core, roster).await;
    }
    let _ = Core::serve(&ops.core, roster).await;
    local
}

/// `send {to, text}` / `send {thread, text}` — a person-to-person
/// message, browser `send`'s shape.
async fn send_msg(ops: &Ops, a: &Value) -> Result<Value, String> {
    let text = arg_str(a, "text")
        .or_else(|| arg_str(a, "body"))
        .map(|t| t.trim().chars().take(4000).collect::<String>())
        .filter(|t| !t.is_empty())
        .ok_or("nothing to send")?;
    let roster = match arg_str(a, "thread") {
        Some(r) => {
            let _ = Core::roster_known(&ops.core, &r).await;
            let role = {
                let c = ops.core.lock().await;
                let me = c.person.clone().unwrap_or_default();
                c.kr.role(&r, &me).unwrap_or_default()
            };
            if role.is_empty() {
                return Err(format!("not a member of {r}"));
            }
            r
        }
        None => {
            let to = arg_str(a, "to")
                .or_else(|| arg_str(a, "with"))
                .or_else(|| arg_str(a, "who"))
                .ok_or("send needs `to` — @handle or person hex, or `thread`")?;
            let person = person_for(ops, &to).await?;
            dm_thread(ops, &person).await?
        }
    };
    let local = open_thread(ops, &roster).await;
    let at = now_ms();
    // `msgKey`: at base36 padded to 9 + a rand. rand_hex is [0-9a-f],
    // inside the key's [0-9a-z]+ alphabet.
    let key = format!("m.{:0>9}.{}", b36(at), rand_hex(4));
    let env = {
        let c = ops.core.lock().await;
        let mut body = json!({"text": text, "at": at});
        if let Some(re) = arg_str(a, "re").filter(|r| is_msg_key(r)) {
            body["re"] = json!(re);
        }
        let e = c
            .kr
            .seal(&roster, &[], body.to_string().as_bytes())
            .map_err(|e| format!("seal {roster:.8}: {e}"))?;
        b64(&e)
    };
    with_doc(ops, &local, |bus, d| {
        d.page.meta_set(&key, &env).map_err(|e| e.to_string())?;
        let _ = bus.send(json!({"type":"doc","op":"msg","page":d.name,"key":key}));
        Ok(())
    })
    .await?;
    push_or_err(ops, &local).await?;
    Ok(json!({"ok": true, "thread": roster}))
}

/// `m.<9×b36>.<rand>` — messages.ts's MSG shape, without regex.
fn is_msg_key(k: &str) -> bool {
    let Some(rest) = k.strip_prefix("m.") else { return false };
    let Some((at, rand)) = rest.split_once('.') else { return false };
    let b36ish = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'z').contains(&b))
    };
    at.len() == 9 && b36ish(at) && b36ish(rand)
}

/// The b36 `at` a `m.`-key pads in, for messages whose data lacks one.
fn msg_at(k: &str) -> u64 {
    k.strip_prefix("m.")
        .and_then(|r| r.split_once('.'))
        .and_then(|(a, _)| u64::from_str_radix(a, 36).ok())
        .unwrap_or(0)
}

/// `messages {with}` / `messages {thread}` — the thread's folded
/// history, browser `messages`'s shape plus the message `key` an editor
/// needs to name one back.
async fn messages(ops: &Ops, a: &Value) -> Result<Value, String> {
    let roster = match arg_str(a, "thread") {
        Some(r) => r,
        None => {
            let who = arg_str(a, "with")
                .or_else(|| arg_str(a, "to"))
                .or_else(|| arg_str(a, "who"))
                .ok_or("pass `with` (a person) or `thread` (a roster id)")?;
            let person = person_for(ops, &who).await?;
            let found = {
                let c = ops.core.lock().await;
                c.st.threads.iter().find(|(_, t)| {
                    t.kind == "dm" && !t.left && t.with.len() == 1 && t.with[0] == person
                }).map(|(r, _)| r.clone())
            };
            match found {
                Some(r) => r,
                None => return Ok(json!({"thread": null, "messages": []})),
            }
        }
    };
    let local = open_thread(ops, &roster).await;
    // `[mdepr].` meta entries → opened envelopes → data.
    let raw: Vec<(String, String)> = {
        let c = ops.core.lock().await;
        c.docs
            .get(&local)
            .map(|d| {
                d.page
                    .meta_keys()
                    .into_iter()
                    .filter(|k| {
                        k.len() > 2
                            && matches!(k.as_bytes()[0], b'm' | b'e' | b'd' | b'r' | b'p')
                            && k.as_bytes()[1] == b'.'
                    })
                    .filter_map(|k| d.page.meta_get(&k).ok().flatten().map(|v| (k, v)))
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut opened: Vec<(String, String, bool, Value)> = Vec::new();
    {
        let c = ops.core.lock().await;
        for (k, env) in raw {
            let Ok(bytes) = unb64(&env) else { continue };
            let Ok(o) = c.kr.open(&roster, &bytes) else { continue };
            if let Ok(data) = serde_json::from_slice::<Value>(&o.delta) {
                opened.push((k, o.person.clone(), o.admin, data));
            }
        }
    }
    // messages.ts `reduce`: m.* is a message; e.* edits it (author
    // only, latest wins); d.* deletes (author or admin); p.* pins
    // (admin); r.* reactions aren't folded yet — they read as
    // history, not noise.
    struct Msg {
        key: String,
        at: u64,
        person: String,
        text: String,
        attachments: Option<Vec<Value>>,
        re: Option<String>,
        edited: Option<u64>,
        deleted: Option<(String, u64)>,
        pinned: bool,
        mentions: Vec<String>,
        everyone: bool,
    }
    let mut msgs: std::collections::HashMap<String, Msg> = Default::default();
    for (k, person, admin, d) in &opened {
        if !is_msg_key(k) {
            continue;
        }
        let Some(text) = d.get("text").and_then(Value::as_str) else { continue };
        msgs.insert(
            k.clone(),
            Msg {
                key: k.clone(),
                at: d.get("at").and_then(Value::as_u64).unwrap_or_else(|| msg_at(k)),
                person: person.clone(),
                text: text.to_string(),
                attachments: crate::message_attachments(d.get("attachments")),
                re: d.get("re").and_then(Value::as_str).filter(|r| is_msg_key(r)).map(str::to_string),
                edited: None,
                deleted: None,
                pinned: false,
                mentions: d
                    .get("men")
                    .and_then(Value::as_array)
                    .map(|m| m.iter().filter_map(Value::as_str).map(str::to_string).collect())
                    .unwrap_or_default(),
                everyone: *admin && d.get("ev").and_then(Value::as_bool).unwrap_or(false),
            },
        );
    }
    for (k, person, admin, d) in &opened {
        let at = d.get("at").and_then(Value::as_u64).unwrap_or(0);
        if let Some(mk) = k.strip_prefix("e.") {
            // `e.<msgkey>.<b36>` — the tail dot splits the edit stamp.
            let Some((mk, _stamp)) = mk.rsplit_once('.') else { continue };
            let Some(m) = msgs.get_mut(mk) else { continue };
            if *person != m.person {
                continue;
            }
            if at < m.edited.unwrap_or(0) {
                continue;
            }
            if let Some(t) = d.get("text").and_then(Value::as_str) {
                m.text = t.to_string();
                m.edited = Some(at);
                if let Some(men) = d.get("men").and_then(Value::as_array) {
                    m.mentions = men.iter().filter_map(Value::as_str).map(str::to_string).collect();
                }
            }
        } else if let Some(mk) = k.strip_prefix("d.") {
            let Some(m) = msgs.get_mut(mk) else { continue };
            if *person != m.person && !*admin {
                continue;
            }
            m.deleted = Some((person.clone(), at));
        } else if let Some(mk) = k.strip_prefix("p.") {
            let Some(m) = msgs.get_mut(mk) else { continue };
            if !*admin {
                continue;
            }
            m.pinned = d.get("on").and_then(Value::as_bool).unwrap_or(true);
        }
    }
    let mut out: Vec<&Msg> = msgs.values().collect();
    out.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.key.cmp(&b.key)));
    let limit = arg_num(a, "limit").unwrap_or(30.0).clamp(1.0, 200.0) as usize;
    let froms: Vec<String> = out
        .iter()
        .map(|m| m.person.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let handles: std::collections::HashMap<String, String> = {
        let recs = if !froms.is_empty() {
            Core::lookup(&ops.core, vec![], froms)
                .await
                .ok()
                .and_then(|v| v.get("recs").and_then(Value::as_array).cloned())
                .unwrap_or_default()
        } else {
            vec![]
        };
        recs.iter()
            .filter_map(|r| {
                let p = r.get("person").or_else(|| r.get("id")).and_then(Value::as_str)?;
                let h = r.get("handle").and_then(Value::as_str)?;
                Some((p.to_string(), format!("@{h}")))
            })
            .collect()
    };
    let me = {
        let c = ops.core.lock().await;
        c.person.clone().unwrap_or_default()
    };
    let limit_from = out.len().saturating_sub(limit);
    let messages_out: Vec<Value> = out[limit_from..]
        .iter()
        .map(|m| {
            let deleted = m.deleted.is_some();
            let mut v = json!({
                "key": m.key,
                "from": if m.person == me {
                    "you".to_string()
                } else {
                    handles.get(&m.person).cloned().unwrap_or_else(|| m.person.clone())
                },
                "text": if deleted { String::new() } else { m.text.clone() },
                "at": m.at,
            });
            if let Some(re) = &m.re {
                v["re"] = json!(re);
            }
            if let Some(e) = m.edited {
                v["edited"] = json!(e);
            }
            if deleted {
                v["deleted"] = json!(true);
            } else if let Some(attachments) = &m.attachments {
                v["attachments"] = json!(attachments);
            }
            if m.pinned {
                v["pinned"] = json!(true);
            }
            if m.everyone {
                v["everyone"] = json!(true);
            }
            v
        })
        .collect();
    // `markRead` — the `rd.<roster>` mark, kept on the thread rec.
    if a.get("markRead").and_then(Value::as_bool).unwrap_or(false) {
        let mut c = ops.core.lock().await;
        if let Some(rec) = c.st.threads.get_mut(&roster) {
            rec.read_at = now_ms();
            c.persist();
        }
    }
    let title = {
        let c = ops.core.lock().await;
        match c.st.threads.get(&roster) {
            Some(rec) => {
                if let Some(n) = &rec.name {
                    n.clone()
                } else {
                    rec.with
                        .iter()
                        .map(|p| handles.get(p).cloned().unwrap_or_else(|| p.clone()))
                        .take(4)
                        .collect::<Vec<_>>()
                        .join(", ")
                }
            }
            None => "chat".to_string(),
        }
    };
    Ok(json!({"thread": roster, "title": title, "messages": messages_out}))
}

/// `ack {ids}` — these notes are handled: the keeper deletes them and
/// their room in the inbox caps comes back. `ids` are the `id` fields
/// `inbox` returns (host-assigned sequence numbers, never timestamps).
/// Ack a note only once whatever it asked for is recorded somewhere
/// permanent (a card, a journal row): an acked note is gone for good.
async fn ack(ops: &Ops, a: &Value) -> Result<Value, String> {
    let ids: Vec<i64> = a
        .get("ids")
        .and_then(Value::as_array)
        .ok_or("ack needs `ids` — the `id` of each note from `inbox`")?
        .iter()
        .filter_map(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
        .collect();
    if ids.is_empty() {
        return Err("ack needs at least one note id".into());
    }
    let v = Core::ack(&ops.core, ids.clone()).await?;
    let removed = v.get("ids").cloned().unwrap_or(json!([]));
    let kept: Vec<i64> = ids
        .iter()
        .copied()
        .filter(|i| !removed.as_array().is_some_and(|r| r.contains(&json!(i))))
        .collect();
    Ok(json!({"ok": true, "removed": removed, "not_found": kept}))
}

/// `forget <local>` — drop one binding: the doc, its persisted slot,
/// its `by_roster` pick, and `current` if it pointed there. The
/// I-006-class shadow (two locals on one roster, writes splitting
/// silently) sheds this way without a device reset. The roster's sub
/// stays — another doc may share it. Nothing goes to the roster: the
/// page and its other readers keep every card.
// r[impl sync.mirror.forget]
async fn forget(ops: &Ops, a: &Value) -> Result<Value, String> {
    let want = arg_str(a, "local")
        .or_else(|| arg_str(a, "page"))
        .or_else(|| arg_str(a, "name"))
        .ok_or("forget needs `local` — a binding id from `self sync`")?;
    let (local, roster) = {
        let mut c = ops.core.lock().await;
        // A bare name forgives too — `forget reviews` names the
        // binding by the doc's display name, not only its local.
        let local = if c.docs.contains_key(&want) {
            want
        } else {
            match c.docs.values().find(|d| d.name == want).map(|d| d.local.clone()) {
                Some(l) => l,
                None => {
                    return Err(format!(
                        "no binding '{want}' — `self sync` lists the held locals"
                    ))
                }
            }
        };
        let d = c.docs.remove(&local).expect("checked above");
        c.st.docs.remove(&local);
        if c.by_roster.get(&d.roster).map(|l| l == &local).unwrap_or(false) {
            c.by_roster.remove(&d.roster);
        }
        if c.st.current.as_deref() == Some(local.as_str()) {
            c.st.current = None;
        }
        c.projections.remove(&local);
        c.persist();
        c.emit(json!({"type":"doc","kind":"forget","local":local,"roster":d.roster}));
        (local, d.roster)
    };
    Ok(json!({"ok": true, "forgot": local, "roster": roster}))
}

// ── orphan relay: heal a forked shared page ───────────────────────
//
// A replica that writes on top of ops the keeper never received forks
// the page: every reader parks its later writes forever (`stalled`).
// Before dfc92f39 a roster-bound doc could be born with ops under a
// peer no member may claim, and a member's push sends only its own
// peers, so those ops never left the body. `orphans` cuts the named
// peers' ops out of a replica that holds them; `relay`, on the
// roster's admin, seals them as an admin write (an admin vouches for
// any peer, docs/crdt-trust.md), and every reader can then apply what
// it parked.

fn peers_arg(a: &Value) -> Result<Vec<u64>, String> {
    let v = a.get("peers").and_then(Value::as_array).ok_or("needs `peers` — peer ids from a `stalled` event's pending ranges")?;
    v.iter()
        .map(|p| match p {
            Value::String(s) => s.parse::<u64>().map_err(|e| format!("peer {s}: {e}")),
            Value::Number(n) => n.as_u64().ok_or_else(|| format!("peer {n} is not a u64")),
            _ => Err("peers are numbers or numeric strings".into()),
        })
        .collect()
}

/// `orphans {page, peers}` — the named peers' ops this replica holds,
/// as one update (`bytes`, b64) plus how many ops of each it has.
// r[impl sync.fork.relay]
async fn orphans(ops: &Ops, a: &Value) -> Result<Value, String> {
    let local = target(ops, a).await?;
    let peers = peers_arg(a)?;
    with_doc(ops, &local, |_, d| {
        let vv = d.page.oplog_vv();
        let have: Map<String, Value> = peers
            .iter()
            .map(|p| (p.to_string(), json!(vv.get(p).copied().unwrap_or(0))))
            .collect();
        let delta = d.page.export_own_since(&[], &peers).map_err(|e| e.to_string())?;
        Ok(json!({"ok": true, "page": d.name, "have": have, "len": delta.len(), "bytes": b64(&delta)}))
    })
    .await
}

/// `relay {page, peers? | bytes?}` — admin only. With `peers`, cut
/// those peers' ops from this replica; with `bytes`, take an
/// `orphans` export from another body and import it here first. Then
/// seal the update as an admin write so every reader receives it.
// r[impl sync.fork.relay]
async fn relay(ops: &Ops, a: &Value) -> Result<Value, String> {
    let local = target(ops, a).await?;
    let roster = {
        let c = ops.core.lock().await;
        c.docs.get(&local).map(|d| d.roster.clone()).unwrap_or_default()
    };
    if roster.is_empty() {
        return Err("relay needs a roster-bound page".into());
    }
    let role = ops.core.lock().await.role(&roster);
    if role != "admin" {
        return Err(format!(
            "relay is admin-only (your role on {roster:.8} is '{role}'): readers refuse ops of a peer the writer cannot claim unless the writer is the admin — run `orphans` here and `relay {{bytes}}` on the admin's body"
        ));
    }
    let delta = match arg_str(a, "bytes") {
        Some(b) => {
            let bytes = unb64(&b).map_err(|e| format!("bytes: {e}"))?;
            with_doc(ops, &local, |_, d| {
                d.page.import_update(&bytes).map_err(|e| e.to_string())?;
                Ok(())
            })
            .await?;
            bytes
        }
        None => {
            let peers = peers_arg(a)?;
            with_doc(ops, &local, |_, d| d.page.export_own_since(&[], &peers).map_err(|e| e.to_string())).await?
        }
    };
    if delta.is_empty() {
        return Ok(json!({"ok": true, "relayed": 0, "note": "nothing to relay: this replica holds none of those ops"}));
    }
    let parts = Core::put_delta(&ops.core, &roster, &delta).await?;
    Ok(json!({"ok": true, "roster": roster, "relayed_bytes": delta.len(), "parts": parts}))
}

const OREL_COOLDOWN_S: u64 = 120;

/// Offer ops this body holds under peers the sealed log lacks to the
/// roster's admin. As the admin, seal them here; otherwise a sealed
/// `post` carries the `orphans` export and the admin's `on_post` →
/// `orel_in` queue seals it on receipt. One offer per (roster,
/// peer-set) per cooldown — a resend while the fork still stands is
/// a no-op.
// r[impl sync.fork.relay.auto]
async fn offer_orphans(ops: &Ops, local: &str, roster: &str, peers: &[u64]) -> Result<(), String> {
    let mut ps = peers.to_vec();
    ps.sort_unstable();
    let key = format!("{roster}:{ps:?}");
    {
        let mut c = ops.core.lock().await;
        if c.orel_sent
            .get(&key)
            .is_some_and(|t| t.elapsed().as_secs() < OREL_COOLDOWN_S)
        {
            return Ok(());
        }
        c.orel_sent.insert(key, std::time::Instant::now());
    }
    let delta = with_doc(ops, local, |_, d| {
        d.page.export_own_since(&[], peers).map_err(|e| e.to_string())
    })
    .await?;
    if delta.is_empty() {
        return Ok(());
    }
    if ops.core.lock().await.role(roster) == "admin" {
        Core::put_delta(&ops.core, roster, &delta).await?;
        return Ok(());
    }
    let admin = {
        // The holder may never have learned the roster's member view —
        // the keeper serves it to any peer.
        Core::roster_known(&ops.core, roster).await;
        let c = ops.core.lock().await;
        c.kr
            .view(roster)
            .ok()
            .and_then(|v| serde_json::from_str::<Value>(&v).ok())
            .and_then(|v| {
                v.get("members")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .find(|m| {
                        m.get("role").and_then(Value::as_str) == Some("admin")
                            && m.get("principal")
                                .and_then(Value::as_str)
                                .is_some_and(|p| p.starts_with("p:"))
                    })
                    .and_then(|m| {
                        m.get("principal")
                            .and_then(Value::as_str)
                            .map(|p| p[2..].to_string())
                    })
            })
    };
    let Some(admin) = admin else {
        return Err("no admin member in roster view".into());
    };
    let me = ops.core.lock().await.person.clone();
    if me.as_deref() == Some(admin.as_str()) {
        return Ok(());
    }
    let pt = json!({"t": "orel", "roster": roster, "peers": ps, "bytes": b64(&delta)});
    Core::post(
        &ops.core,
        &admin,
        pt.to_string().as_bytes(),
        Some(format!("orel:{:.12}:{}", roster, now_ms())),
    )
    .await?;
    Ok(())
}

/// `lose {page, peers?, why?}` — admin only (`sync.lost.record`). Seal
/// a loss record for the peers this replica's page waits on that no
/// one can serve: the copy lacks their ops, the keeper's known version
/// lacks them too, and this device does not author under them. Each
/// is lost from the first counter the copy lacks. Run `orphans` on
/// every other body first: a peer any replica holds is relayed, not
/// lost. `peers` narrows the record; a named peer that is not such a
/// candidate refuses the whole op.
// r[impl sync.lost.record]
async fn lose(ops: &Ops, a: &Value) -> Result<Value, String> {
    let local = target(ops, a).await?;
    let roster = {
        let c = ops.core.lock().await;
        c.docs.get(&local).map(|d| d.roster.clone()).unwrap_or_default()
    };
    if roster.is_empty() {
        return Err("lose needs a roster-bound page".into());
    }
    let role = ops.core.lock().await.role(&roster);
    if role != "admin" {
        return Err(format!("lose is admin-only (your role on {roster:.8} is '{role}'): readers honour only an admin's loss record"));
    }
    let want: Option<Vec<u64>> = a.get("peers").map(|_| peers_arg(a)).transpose()?;
    let why = arg_str(a, "why").unwrap_or_default();
    let (cands, refused) = {
        let mut c = ops.core.lock().await;
        let known = c.subs.get(&roster).map(|s| s.known.clone()).unwrap_or_default();
        let own: std::collections::BTreeSet<String> = c.st.nonces.keys().cloned().collect();
        let Core { docs, stalls, .. } = &mut *c;
        let d = docs.get_mut(&local).ok_or("no such page here")?;
        let rep = stalls.report(&local, &mut d.page, &known).unwrap_or(json!({}));
        let vv = d.page.oplog_vv();
        let kv = literate_page::Page::vv_from_bytes(&known).unwrap_or_default();
        let mut cands: Vec<(u64, i32)> = Vec::new();
        let mut refused: Vec<String> = Vec::new();
        let mut consider = |peer: u64| {
            let have = vv.get(&peer).copied().unwrap_or(0);
            let keeper = kv.get(&peer).copied().unwrap_or(0);
            if own.contains(&peer.to_string()) {
                refused.push(format!("{peer}: this device authors under it"));
            } else if keeper > have {
                refused.push(format!("{peer}: the keeper still carries its ops {have}..{keeper}; run `self heal` first"));
            } else if !cands.iter().any(|(p, _)| *p == peer) {
                cands.push((peer, have));
            }
        };
        for p in rep["orphan_peers"].as_array().cloned().unwrap_or_default() {
            if let Some(peer) = p.as_str().and_then(|x| x.parse::<u64>().ok()) {
                consider(peer);
            }
        }
        (cands, refused)
    };
    let cands: Vec<(u64, i32)> = match &want {
        Some(w) => {
            let bad: Vec<String> = w.iter().filter(|p| !cands.iter().any(|(c, _)| c == *p)).map(u64::to_string).collect();
            if !bad.is_empty() {
                return Err(format!(
                    "lose: not a lost peer here: {} (a lost peer is one this page waits on that neither this copy nor the keeper holds){}",
                    bad.join(", "),
                    if refused.is_empty() { String::new() } else { format!("; refused: {}", refused.join("; ")) }
                ));
            }
            cands.into_iter().filter(|(p, _)| w.contains(p)).collect()
        }
        None => cands,
    };
    if cands.is_empty() {
        return Err(format!(
            "lose: nothing to lose, the page waits on no peer that no one holds{}",
            if refused.is_empty() { String::new() } else { format!(" (refused: {})", refused.join("; ")) }
        ));
    }
    let peers: Vec<Value> = cands.iter().map(|(p, f)| json!({"peer": p.to_string(), "from": f})).collect();
    let rec = json!({"t": "lost", "peers": peers, "why": why, "at": now_ms()});
    let mut pt = vec![crate::LOSS];
    pt.extend_from_slice(rec.to_string().as_bytes());
    let env = {
        let c = ops.core.lock().await;
        c.kr.seal(&roster, &[], &pt).map_err(|e| format!("seal {roster:.8}: {e}"))?
    };
    for rx in Core::send_parts(&ops.core, &roster, vec![env]).await? {
        match tokio::time::timeout(std::time::Duration::from_secs(30), rx).await {
            Ok(Ok(Ok(_))) => {}
            Ok(Ok(Err(e))) => return Err(format!("the keeper refused the loss record: {e}")),
            _ => return Err("the loss record got no answer".into()),
        }
    }
    Ok(json!({"ok": true, "roster": roster, "lost": peers, "refused": refused,
              "note": "sealed into the page's log; every reader drops the ops parked on these peers once it reads the record"}))
}

// ── projections (P-032) ───────────────────────────────────────────
//
// A doc declares `project {page, upstream}`: the thin watches the
// upstream roster (a replica, not a write seat), and on each `changed`
// event evals the doc's own `fn fold(page)` over the upstream card
// set and REPLACES the doc's cards with the result — a materialized
// view, thin-side, no wire change. Every fold write stamps
// `as-of: <upstream pos>` on the cards it writes and on the doc's
// `meta.proj.as_of`; the binding itself rides `meta.proj.upstream`
// inside the doc, so a resident restart re-arms by reading its own
// save. The projected doc is read-only to every op but this one —
// detach before editing, re-declare after.

/// The doc meta keys a binding lives in (`meta_get`/`meta_set`).
const PROJ_UPSTREAM: &str = "proj.upstream";
const PROJ_UPSTREAM_NAME: &str = "proj.upstream_name";
const PROJ_AS_OF: &str = "proj.as_of";
/// The prop every fold-written card carries — the contract's
/// `as-of: <upstream pos>` made a visible card field.
const PROJ_AS_OF_PROP: &str = "as-of";
/// The fold's argument, injected beside `ProjRow`: `fn fold(page:
/// ProjPage)` reads `page.cards`, `page.upstream` (the bound replica's
/// name) and `page.as_of` (the stamp) — the envelope is input-only.
const PROJ_PAGE_STRUCT: &str = "struct ProjPage { cards: [ProjRow], upstream: str, as_of: str }";

/// `project {page, upstream}`: declare this doc a projection of
/// `upstream` and fold once, now. `upstream` is a roster id or
/// `@owner/name` this body holds — a replica, not a write seat.
/// `project {page, detach: true}` (or `upstream: null`) releases the
/// binding; the last fold's cards stay, now ordinary.
// r[impl thin.project]
async fn project(ops: &Ops, a: &Value) -> Result<Value, String> {
    let local = target_mut(ops, a).await?;
    let detach = a.get("detach").and_then(Value::as_bool).unwrap_or(false)
        || a.get("upstream").is_some_and(Value::is_null);
    if detach {
        let had = {
            let mut c = ops.core.lock().await;
            let had = c.projections.remove(&local);
            if let Some(d) = c.docs.get_mut(&local) {
                let _ = d.page.meta_delete(PROJ_UPSTREAM);
                let _ = d.page.meta_delete(PROJ_UPSTREAM_NAME);
                let _ = d.page.meta_delete(PROJ_AS_OF);
                c.save_doc(&local);
            }
            c.persist();
            had
        };
        return Ok(match had {
            Some(p) => json!({"ok": true, "local": local, "detached": p.upstream_name,
                "why": "the binding is off; the last fold's cards now stand as ordinary ones"}),
            None => json!({"ok": true, "local": local, "detached": null,
                "why": "no projection binding was held"}),
        });
    }
    // Arming a binding writes the doc's meta — the roster-role gate
    // applies, but the projection read-only check does not (this op is
    // how the doc's one writer gets declared).
    role_gate(ops, &local).await?;
    let up = arg_str(a, "upstream")
        .ok_or("project needs `upstream` — a roster id or @owner/name the body holds (a replica, not a write seat)")?;
    let (ulocal, uroster) = resolve(ops, &up, false).await?;
    if uroster.is_empty() {
        return Err(format!(
            "project: '{up}' is not a roster — a projection watches a replica's `changed` events, so its upstream must be a synced page"
        ));
    }
    {
        let c = ops.core.lock().await;
        let own_roster = c.docs.get(&local).map(|d| d.roster.clone()).unwrap_or_default();
        if uroster == own_roster {
            return Err("project: a doc cannot project itself — the fold's own write would re-trigger it".into());
        }
        // A fold's write emits `changed` for the projection doc's own
        // roster, so projection-of-projection is legal — but walk the
        // upstream's own chain: reaching `local` means this bind would
        // close a refold loop (A folds B, B folds A). The registry
        // makes the whole chain visible; bound at a sanity depth.
        let mut seen = std::collections::HashSet::new();
        let mut hop = Some(ulocal.clone());
        while let Some(cur) = hop {
            if cur == local {
                return Err(format!(
                    "project: cycle — '{up}' already projects this doc, directly or through a chain; a fold's write would refold forever"
                ));
            }
            if !seen.insert(cur.clone()) {
                break;
            }
            hop = c
                .projections
                .get(&cur)
                .and_then(|p| held_local_for_roster(&c.docs, &c.by_roster, &p.upstream));
        }
    }
    // P-006's rule: a doc declaring no fold refuses, naming it. The
    // check reads the spliced program the same way `env` does — the
    // fold may live in any code card or an included page.
    let (own, selfname, pre_len, cuts) = with_doc(ops, &local, |_, d| {
        let own = d.page.source().unwrap_or_default();
        let (src, pre_len) = crate::widgets::page_program_parts(&d.page.cards(), &own);
        Ok((src, d.name.clone(), pre_len, code_cuts(d, pre_len)))
    })
    .await?;
    let sp = splice_includes(ops, &own, &selfname, pre_len, &cuts).await;
    if !declares_fold(&sp.src) {
        return Err(format!(
            "'{}' declares no `fn fold` — write `fn fold(page: ProjPage)` returning a list of card rows `[{{kind, text, …}}]` in the page's own code first",
            if selfname.is_empty() { &local } else { &selfname }
        ));
    }
    {
        let mut c = ops.core.lock().await;
        c.projections.insert(
            local.clone(),
            Projection { upstream: uroster.clone(), upstream_name: up.clone(), as_of: None, error: None },
        );
        if let Some(d) = c.docs.get_mut(&local) {
            let _ = d.page.meta_set(PROJ_UPSTREAM, &uroster);
            let _ = d.page.meta_set(PROJ_UPSTREAM_NAME, &up);
            c.save_doc(&local);
        }
        c.watch(&uroster);
        c.flush_watches();
        c.persist();
        c.emit(json!({"type":"doc","kind":"project-bind","local":local,"upstream":uroster}));
    }
    // The declaration landed — fold now, so the receipt answers the
    // first projection, not a promise of one. A fold that fails keeps
    // its binding: the next `changed` retries.
    match refold(ops, &local).await {
        Ok(mut out) => {
            out["bound"] = json!(true);
            Ok(out)
        }
        Err(e) => {
            fold_error(ops, &local, &e).await;
            Ok(json!({"ok": true, "local": local, "bound": true, "folded": false,
                      "upstream": up, "error": e,
                      "note": "the binding stands — the next upstream `changed` retries the fold"}))
        }
    }
}

/// The roster-role half of `require_write_role` — `project` needs it
/// without tripping the read-only rule it installs.
async fn role_gate(ops: &Ops, local: &str) -> Result<(), String> {
    let (name, roster, role, held) = {
        let c = ops.core.lock().await;
        let Some(d) = c.docs.get(local) else { return Ok(()) };
        if d.roster.is_empty() {
            return Ok(());
        }
        (d.name.clone(), d.roster.clone(), c.role(&d.roster), c.view(&d.roster).is_some())
    };
    let at = if name.is_empty() { format!("roster {:.8}", roster) } else { name };
    match write_refusal(&role, held, &at) {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Record a fold's failure on the binding and say so on the event
/// bus — a projection whose fold broke is still a projection, and a
/// watcher should see the staleness, not guess it.
async fn fold_error(ops: &Ops, local: &str, e: &str) {
    let mut c = ops.core.lock().await;
    if let Some(p) = c.projections.get_mut(local) {
        p.error = Some(e.to_string());
    }
    c.emit(json!({"type":"doc","kind":"project-error","local":local,"error":e}));
}

/// A `changed` event for `roster` refolds every projection bound to
/// it. The projection driver (`httpd::serve`) calls this; tests call
/// it directly.
// r[impl thin.project.refold]
pub async fn project_on_changed(ops: &Ops, roster: &str) {
    let locals: Vec<String> = {
        let c = ops.core.lock().await;
        c.projections
            .iter()
            .filter(|(_, p)| p.upstream == roster)
            .map(|(l, _)| l.clone())
            .collect()
    };
    for local in locals {
        if let Err(e) = refold(ops, &local).await {
            fold_error(ops, &local, &e).await;
        }
    }
}

/// Refold every bound projection — the driver's boot pass, covering
/// the `changed` events a resident missed while it was down.
pub async fn project_refold_all(ops: &Ops) {
    let locals: Vec<String> = {
        let c = ops.core.lock().await;
        c.projections.keys().cloned().collect()
    };
    for local in locals {
        if let Err(e) = refold(ops, &local).await {
            fold_error(ops, &local, &e).await;
        }
    }
}

/// The fold's declaration: a binding named `fold` anywhere in the
/// spliced program (any code card, or an included page). The contract
/// spells it `fn fold(page)`; a non-fn `fold` fails at eval with the
/// call's own error.
fn declares_fold(src: &str) -> bool {
    literate_page::widgets::binds(src, "fold")
}

/// Every card the fold sees, as a `ProjRow`'s fields — every field,
/// always: a record literal coercing to a struct must carry all of
/// them (a missing `props` is a compile error, not an absent key).
const PROJ_ROW_STRUCT: &str = "struct ProjRow { id: str, kind: str, text: str, x: float, y: float, w: float, h: float, rot: float, m: [float], crop: [float], hidden: bool, internal: bool, script: str, props: {str: str} }";

fn proj_card_row(c: &literate_page::Card) -> Value {
    // The read path's row, plus the fields `card_row` emits only when
    // set — `ProjRow`'s coercion needs every field present, so unset
    // `m`/`crop` arrive as empty lists.
    let mut v = card_row(c);
    v["m"] = c.m.map(|m| json!(m.to_vec())).unwrap_or_else(|| json!([]));
    v["crop"] = c.crop.map(|m| json!(m.to_vec())).unwrap_or_else(|| json!([]));
    if v.get("script").is_none() {
        v["script"] = json!("");
    }
    if v.get("props").is_none() {
        v["props"] = json!({});
    }
    v
}

/// A JSON value as a Mimas literal — the `fold(cards)` argument's
/// encoding. Records print `{k: v}` (bare-word or `"quoted"` keys),
/// `{:}` is the empty dict.
pub(crate) fn mimas_lit(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => mimas_str(s),
        Value::Array(xs) => {
            format!("[{}]", xs.iter().map(mimas_lit).collect::<Vec<_>>().join(", "))
        }
        Value::Object(m) => {
            if m.is_empty() {
                return "{:}".into();
            }
            let fs = m
                .iter()
                .map(|(k, v)| format!("{}: {}", mimas_key(k), mimas_lit(v)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{{{fs}}}")
        }
    }
}

/// A record key: bare when it parses as an identifier, quoted else.
fn mimas_key(k: &str) -> String {
    let ident = !k.is_empty()
        && !k.bytes().next().unwrap().is_ascii_digit()
        && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if ident {
        k.to_string()
    } else {
        mimas_str(k)
    }
}

/// The escapes Mimas's string literals take (`chompy::unescape`:
/// `\n \r \t \0`, quote and backslash); anything else passes through.
fn mimas_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A `Pos` as the stamp string every fold write carries.
fn pos_stamp(p: Pos) -> String {
    format!("{}:{}", p.at, p.gen)
}

/// One card the fold emitted, before layout defaults fill in.
struct FoldCard {
    kind: String,
    text: String,
    x: Option<f64>,
    y: Option<f64>,
    w: Option<f64>,
    h: Option<f64>,
    rot: Option<f64>,
    hidden: bool,
    internal: bool,
    script: String,
    props: Vec<(String, String)>,
}

/// `fold`'s return value → card specs. The contract's output row is
/// `{kind?, text, x?, y?, w?, h?, rot?, hidden?, internal?, script?,
/// props?}` — `kind` defaults to `md`, missing rects flow under the
/// code cards. `code` rows refuse: code cards are the fold's own
/// source (`source()` joins them), never its output.
fn fold_rows(out: &Value) -> Result<Vec<FoldCard>, String> {
    let rows = out
        .as_array()
        .ok_or("`fn fold` must return a list of card rows — `[{kind, text, …}]`")?;
    let mut specs = Vec::with_capacity(rows.len());
    for (i, r) in rows.iter().enumerate() {
        let num = |k: &str| r.get(k).and_then(Value::as_f64);
        let kind = r.get("kind").and_then(Value::as_str).unwrap_or("md").to_string();
        if kind == "code" {
            return Err(format!(
                "fold row {i}: kind 'code' is the fold's own source — a fold's output can't be code"
            ));
        }
        if !r.is_object() {
            return Err(format!("fold row {i}: card rows are records — `{{kind, text, …}}`, not {r}"));
        }
        let props = match r.get("props").and_then(Value::as_object) {
            Some(m) => m
                .iter()
                .map(|(k, v)| {
                    (k.clone(), v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()))
                })
                .collect(),
            None => Vec::new(),
        };
        specs.push(FoldCard {
            kind,
            text: r.get("text").and_then(Value::as_str).unwrap_or_default().to_string(),
            x: num("x"),
            y: num("y"),
            w: num("w"),
            h: num("h"),
            rot: num("rot"),
            hidden: r.get("hidden").and_then(Value::as_bool).unwrap_or(false),
            internal: r.get("internal").and_then(Value::as_bool).unwrap_or(false),
            script: r.get("script").and_then(Value::as_str).unwrap_or_default().to_string(),
            props,
        });
    }
    Ok(specs)
}

/// Run `local`'s `fn fold` over its upstream's card set and rewrite
/// the doc's non-code cards with the result — the only writer a
/// projected doc has (P-032 rule 2: replace, never append).
async fn refold(ops: &Ops, local: &str) -> Result<Value, String> {
    // Gather under one lock, eval unlocked, write under a second.
    let (uroster, uname, cards, pos, src, selfname, pre_len, cuts) = {
        let c = ops.core.lock().await;
        let Some(p) = c.projections.get(local) else {
            return Err(format!("'{local}' is not a projection"));
        };
        let Some(ulocal) = held_local_for_roster(&c.docs, &c.by_roster, &p.upstream) else {
            return Err(format!(
                "projection of '{}': the upstream doc is not held on this body",
                p.upstream_name
            ));
        };
        let cards = c.docs.get(&ulocal).map(|d| d.page.cards()).unwrap_or_default();
        let pos = c
            .subs
            .get(&p.upstream)
            .map(|s| s.safe_pos())
            .or_else(|| c.st.poss.get(&p.upstream).copied())
            .unwrap_or_default();
        let Some(d) = c.docs.get(local) else {
            return Err(format!("no doc '{local}'"));
        };
        let own = d.page.source().unwrap_or_default();
        let (src, pre_len) = crate::widgets::page_program_parts(&d.page.cards(), &own);
        (p.upstream.clone(), p.upstream_name.clone(), cards, pos, src, d.name.clone(), pre_len, code_cuts(d, pre_len))
    };
    let sp = splice_includes(ops, &src, &selfname, pre_len, &cuts).await;
    if !declares_fold(&sp.src) {
        let e = format!("'{}' declares no `fn fold` — the projection's source lost its fold", selfname);
        return Err(e);
    }
    let as_of = pos_stamp(pos);
    // Mimas checks `fn fold` bodies once, generically — an unannotated
    // `cards` param can't prove `for c in cards` or `c.kind`. The thin
    // therefore injects `struct ProjRow`/`struct ProjPage` ahead of the
    // doc's own code and the contract's signature is `fn fold(page:
    // ProjPage)`: the literal's records coerce to it, so `c.kind`/
    // `page.cards`/`page.as_of` all read typed.
    let rows: Vec<Value> = cards.iter().map(proj_card_row).collect();
    let page = json!({"cards": rows, "upstream": uname.clone(), "as_of": as_of.clone()});
    let program = format!(
        "{PROJ_ROW_STRUCT}\n{PROJ_PAGE_STRUCT}\n{}\nlet __proj_out = fold({})\n",
        sp.src,
        mimas_lit(&page)
    );
    // The fold runs in the same sandbox `env`/`live` use — one compile
    // of the spliced program plus the call — on a blocking thread so a
    // big card set doesn't stall the ops loop.
    let (scenes, _prints, env) =
        tokio::task::spawn_blocking(move || literate_eval::live_draws_env(&program))
            .await
            .map_err(|e| format!("fold: {e}"))?
            .map_err(|e| format!("fold compile: {e}"))?;
    let out = env
        .iter()
        .find(|(n, _)| n == "__proj_out")
        .map(|(_, v)| literate_eval::inspect_json(v));
    let Some(out) = out else {
        let errs: Vec<String> = scenes.iter().filter_map(|s| s.error.clone()).collect();
        return Err(format!(
            "fold produced no value{}",
            if errs.is_empty() { String::new() } else { format!(": {}", errs.join("; ")) }
        ));
    };
    let specs = fold_rows(&out)?;
    // P-013's verbatim-twin guard: fold output equal (kind+text, in
    // order) to the doc's current cards writes nothing — a churning
    // upstream must not spam ops on a stable projection. The
    // `projected` event still carries the fresh `as_of`; the cards'
    // stamps keep the position that last changed them.
    let twin = with_doc(ops, local, |_, d| {
        let cur: Vec<literate_page::Card> = d
            .page
            .cards()
            .into_iter()
            .filter(|c| !c.is_code())
            .collect();
        Ok(cur.len() == specs.len()
            && cur
                .iter()
                .zip(&specs)
                .all(|(c, s)| c.kind == s.kind && c.text == s.text))
    })
    .await?;
    if twin {
        let mut c = ops.core.lock().await;
        if let Some(p) = c.projections.get_mut(local) {
            p.as_of = Some(pos);
            p.error = None;
        }
        c.emit(json!({"type":"doc","kind":"projected","local":local,"upstream":uroster,
                      "as_of":as_of,"cards":specs.len(),"unchanged":true}));
        return Ok(json!({"ok": true, "local": local, "page": selfname,
              "upstream": uname, "upstream_roster": uroster,
              "as_of": as_of, "cards_out": specs.len(), "unchanged": true}));
    }
    // The write: every non-code card is the fold's output — replace,
    // never append. Code cards carry `fn fold` itself: untouched.
    let stamp = as_of.clone();
    let n = with_doc(ops, local, |bus, d| {
        let dead: Vec<String> = d
            .page
            .cards()
            .into_iter()
            .filter(|c| !c.is_code())
            .map(|c| c.id)
            .collect();
        for id in &dead {
            d.page.delete_card(id).map_err(|e| e.to_string())?;
        }
        let mut y = crate::flow::next_y(&d.page.cards());
        for s in &specs {
            let x = s.x.unwrap_or(crate::flow::LEFT);
            let yy = s.y.unwrap_or(y);
            let w = s.w.unwrap_or(520.0);
            let h = s.h.unwrap_or_else(|| crate::flow::est_card_height(&s.kind, &s.text));
            let id = d.page.add_card(x, yy, w, &s.kind, &s.text).map_err(|e| e.to_string())?;
            d.page.set_card_rect(&id, x, yy, w, h).map_err(|e| e.to_string())?;
            if let Some(r) = s.rot {
                d.page.set_card_rot(&id, r).map_err(|e| e.to_string())?;
            }
            if s.hidden {
                d.page.set_card_hidden(&id, true).map_err(|e| e.to_string())?;
            }
            if s.internal {
                d.page.set_card_internal(&id, true).map_err(|e| e.to_string())?;
            }
            if !s.script.is_empty() {
                d.page.set_card_script(&id, &s.script).map_err(|e| e.to_string())?;
            }
            d.page.set_card_prop(&id, PROJ_AS_OF_PROP, Some(&stamp)).map_err(|e| e.to_string())?;
            for (k, v) in &s.props {
                if k != PROJ_AS_OF_PROP {
                    d.page.set_card_prop(&id, k, Some(v)).map_err(|e| e.to_string())?;
                }
            }
            y = yy + h + crate::flow::GAP;
        }
        let _ = d.page.meta_set(PROJ_AS_OF, &stamp);
        let _ = bus.send(json!({"type":"doc","op":"project","page":d.name}));
        Ok(specs.len())
    })
    .await?;
    {
        let mut c = ops.core.lock().await;
        if let Some(p) = c.projections.get_mut(local) {
            p.as_of = Some(pos);
            p.error = None;
        }
        c.save_deferred.insert(local.to_string());
        c.emit(json!({"type":"doc","kind":"projected","local":local,"upstream":uroster,
                      "as_of":as_of,"cards":n}));
    }
    push_or_err(ops, local).await?;
    Ok(json!({"ok": true, "local": local, "page": selfname,
              "upstream": uname, "upstream_roster": uroster,
              "as_of": as_of, "cards_out": n}))
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify app.agent.ask]
    #[test]
    fn canned_answer_is_labelled_and_exact() {
        assert_eq!(canned_answer("say exactly: resumed-42"), "resumed-42");
        assert!(canned_answer("what is the total?").starts_with("canned: "));
    }

    // r[verify share.publish.frozen]
    #[test]
    fn snapshot_names_count_up_and_never_match_another_page() {
        assert_eq!(snapshot_name(" Garden ", 1), "garden (published 1)");
        assert_eq!(snapshot_number("garden", "garden (published 12)"), Some(12));
        assert_eq!(snapshot_number("Garden", "garden (published 3)"), Some(3));
        for other in ["garden", "garden (published)", "garden (published x)", "garden-2 (published 1)", "my garden (published 1)"] {
            assert_eq!(snapshot_number("garden", other), None, "{other}");
        }
    }

    // r[verify door.publish.default]
    #[test]
    fn publish_is_public_read_only_on_a_devnet() {
        assert_eq!(publish_default(true), "read");
        assert_eq!(publish_default(false), "none");
    }

    // 🧾/agent-mode: `help` reads the one table both bodies embed, so
    // it must name every op `dispatch` serves — and only those. A new
    // arm nobody can `help`, or a listed op the match never reaches,
    // fails here. The browser twin lives in host/web/test/agentmode.test.ts.
    // r[verify app.agent-help]
    #[test]
    fn optable_names_every_dispatched_op() {
        let table: Value = serde_json::from_str(include_str!("../../optable.json")).unwrap();
        let mut named = std::collections::HashSet::new();
        let mut thin_named = std::collections::HashSet::new();
        for o in table["ops"].as_array().unwrap() {
            // 🧾/op-levels: a removed op is a tombstone — `help` reports
            // the level it died at; dispatch must never serve it.
            if o["removed"].is_i64() {
                continue;
            }
            let bodies = o["bodies"].as_str().unwrap();
            for n in std::iter::once(o["op"].as_str().unwrap())
                .chain(o["also"].as_array().into_iter().flatten().filter_map(Value::as_str))
            {
                named.insert(n.to_string());
                if bodies != "browser" {
                    thin_named.insert(n.to_string());
                }
            }
        }
        // The match inside `dispatch` — arms start a line with a quote;
        // `_ if …` guards and string literals deeper in are skipped.
        let src = include_str!("ops.rs");
        let start = src.find("async fn dispatch").unwrap();
        let end = src[start..].find("unknown_op_error(op)").unwrap() + start;
        let mut arms = std::collections::HashSet::new();
        for line in src[start..end].lines() {
            let line = line.trim();
            if !line.starts_with('"') || !line.contains("=>") {
                continue;
            }
            let pat = line.split("=>").next().unwrap();
            for m in pat.split('|').map(str::trim).filter(|s| s.starts_with('"')) {
                arms.insert(m.trim_matches('"').to_string());
            }
        }
        // `watch` is served by GET /agent/watch (httpd), not issue —
        // the table says so in its `what`.
        thin_named.remove("watch");
        let mut undispatched: Vec<_> = thin_named.difference(&arms).collect();
        undispatched.sort();
        assert!(undispatched.is_empty(), "thin/shared ops not dispatched: {undispatched:?}");
        let mut unlisted: Vec<_> = arms.difference(&named).collect();
        unlisted.sort();
        assert!(unlisted.is_empty(), "dispatched ops help cannot name: {unlisted:?}");
        for op in [
            "tweak_list",
            "tweak_apply",
            "tweak_diff",
            "tweak_final",
            "prof_query",
            "prof_diff",
        ] {
            assert!(named.contains(op) && !thin_named.contains(op) && !arms.contains(op));
            assert_eq!(
                crate::ophelp::unknown_op_error(op),
                format!("thin: `{op}` isn't in the headless core yet")
            );
        }
    }

    // 🧾/op-levels: the stamps are the contract — a level that reads
    // wrong here is a compile error, not a runtime surprise.
    // r[verify app.op-levels]
    #[test]
    fn optable_level_stamps_are_consistent() {
        let table: Value = serde_json::from_str(include_str!("../../optable.json")).unwrap();
        let lvl = table["level"].as_i64().expect("table level");
        for o in table["ops"].as_array().unwrap() {
            let name = o["op"].as_str().unwrap();
            let l = o["level"].as_i64().unwrap_or_else(|| panic!("{name}: no level"));
            assert!(l >= 0 && l <= lvl, "{name}: level {l} outside 0..={lvl}");
            for k in ["deprecated", "removed"] {
                if let Some(v) = o[k].as_i64() {
                    assert!(v > l, "{name}: {k} {v} must be after its level {l}");
                    assert!(v <= lvl, "{name}: {k} {v} is past the table level {lvl}");
                }
            }
        }
    }

    #[test]
    fn card_selector_never_guesses_an_index_from_digits() {
        let mut page = Page::bare();
        let id = page.add_card(0.0, 0.0, 100.0, "md", "hello").unwrap();
        let d = Doc { page, local: "l".into(), roster: String::new(), name: "t".into() };
        // index: a JSON number or the `#N` tag
        assert_eq!(card_id(&d, &json!(0)), Ok(id.clone()));
        assert_eq!(card_id(&d, &json!("#0")), Ok(id.clone()));
        // any other string is an id or a unique prefix, even all digits
        assert_eq!(card_id(&d, &json!(id.clone())), Ok(id.clone()));
        assert_eq!(card_id(&d, &json!(&id[..6])), Ok(id.clone()));
        assert!(card_id(&d, &json!("0")).is_err() || id.starts_with('0'));
        assert!(card_id(&d, &json!("#5")).unwrap_err().contains("no card #5"));
    }

    #[test]
    fn note_wire_shape_round_trips() {
        let body = json!({"t": "note", "text": "ECHO from :4416"}).to_string();
        assert_eq!(
            crate::read_post(body.as_bytes()),
            ("note".to_string(), "ECHO from :4416".to_string(), None, None)
        );
        // an older thin's bare-text note still reads
        assert_eq!(
            crate::read_post(b"hi"),
            ("text".to_string(), "hi".to_string(), None, None)
        );
        // a browser social envelope names its kind, keeps the raw body
        let (what, text, pri, _) = crate::read_post(br#"{"t":"soc","env":"x"}"#);
        assert_eq!(what, "soc");
        assert!(text.contains("\"env\""));
        assert_eq!(pri, None);
    }

    // 🔔/wake-tiering: a note's `pri` rides the wire JSON into the
    // read; absent stays absent (the waking default).
    #[test]
    fn read_post_extracts_pri() {
        let body = json!({"t": "note", "text": "hi", "pri": "batch"}).to_string();
        let (what, text, pri, _) = crate::read_post(body.as_bytes());
        assert_eq!((what.as_str(), text.as_str(), pri.as_deref()), ("note", "hi", Some("batch")));
        // a non-string pri never makes it onto the wire shape
        let body = json!({"t": "note", "text": "hi", "pri": 3}).to_string();
        assert_eq!(crate::read_post(body.as_bytes()).2, None);
    }

    #[test]
    fn read_post_preserves_nonempty_attachment_arrays() {
        let attachments = json!([{"mime": "application/x-nina-portal-snapshot+json", "snapshot": {"version": 1}}]);
        let body = json!({"t": "note", "text": "Portal snapshot", "attachments": attachments}).to_string();
        assert_eq!(json!(crate::read_post(body.as_bytes()).3), attachments);
        assert_eq!(crate::read_post(br#"{"t":"note","text":"hi","attachments":[]}"#).3, None);
    }

    // 🔔/wake-tiering: `note`'s pri validation — now|batch only, the
    // error names what each does.
    // r[verify society.wake-tiering.wire]
    #[test]
    fn note_pri_values() {
        assert_eq!(note_pri(&json!({})), Ok(None));
        assert_eq!(note_pri(&json!({"pri": "now"})), Ok(Some("now".into())));
        assert_eq!(note_pri(&json!({"pri": "batch"})), Ok(Some("batch".into())));
        for bad in ["low", "high", "urgent", ""] {
            let e = note_pri(&json!({"pri": bad})).unwrap_err();
            assert!(e.contains("pri: now|batch"), "{e}");
        }
    }

    // 🚪/one-page-one-link: a roster resolves through one held local —
    // `by_roster`'s pick unless it is a mirror with an owned sibling,
    // and any held doc beats a second mint on the same roster.
    #[test]
    fn held_local_for_roster_prefers_owned_over_mirrors() {
        let doc = |local: &str, roster: &str| Doc {
            page: Page::bare(),
            local: local.into(),
            roster: roster.into(),
            name: "t".into(),
        };
        let r = "aa".repeat(32);
        let mut docs = HashMap::new();
        let mut by_roster = HashMap::new();

        // nothing held → None (the caller mints)
        assert_eq!(held_local_for_roster(&docs, &by_roster, &r), None);

        // `by_roster`'s owned pick wins
        docs.insert("p-own".into(), doc("p-own", &r));
        by_roster.insert(r.clone(), "p-own".into());
        assert_eq!(held_local_for_roster(&docs, &by_roster, &r).as_deref(), Some("p-own"));

        // a mirror pick yields to an owned sibling…
        by_roster.insert(r.clone(), "library-mir".into());
        docs.insert("library-mir".into(), doc("library-mir", &r));
        assert_eq!(held_local_for_roster(&docs, &by_roster, &r).as_deref(), Some("p-own"));

        // …and serves itself when no owned sibling is held
        docs.remove("p-own");
        assert_eq!(held_local_for_roster(&docs, &by_roster, &r).as_deref(), Some("library-mir"));

        // no pick: a held doc still beats a second mint, mirror last
        by_roster.clear();
        assert_eq!(held_local_for_roster(&docs, &by_roster, &r).as_deref(), Some("library-mir"));
        docs.insert("p-own".into(), doc("p-own", &r));
        assert_eq!(held_local_for_roster(&docs, &by_roster, &r).as_deref(), Some("p-own"));
    }

    #[test]
    fn splice_pos_end_appends() {
        assert_eq!(splice_pos(&json!({"pos": "end"}), 42), Ok(42));
        assert_eq!(splice_pos(&json!({"at": "end"}), 7), Ok(7));
    }

    #[test]
    fn splice_pos_negative_counts_from_end() {
        assert_eq!(splice_pos(&json!({"pos": -1}), 42), Ok(41));
        assert_eq!(splice_pos(&json!({"pos": -42}), 42), Ok(0));
        assert!(splice_pos(&json!({"pos": -43}), 42)
            .unwrap_err()
            .contains("len 42"));
    }

    #[test]
    fn splice_pos_out_of_range_refuses_naming_bound() {
        let e = splice_pos(&json!({"pos": 43}), 42).unwrap_err();
        assert!(e.contains("43 > len 42"), "{e}");
        assert!(e.contains("\"end\""), "{e}");
        assert_eq!(splice_pos(&json!({"pos": 42}), 42), Ok(42));
    }

    // 🚪/checkpage/error-string: a column read on a thin fails
    // the compile, and the receipt names the table and the runner.
    #[test]
    fn check_on_a_data_card_page_names_the_table_and_the_runner() {
        let mut page = Page::bare();
        page.add_card(0.0, 0.0, 300.0, "data", "emp\nname rate hours\nBeth 4.0 0\nKathy 4.0 10")
            .unwrap();
        let d = Doc { page, local: "l".into(), roster: String::new(), name: "t".into() };
        let tables = data_tables(&d);
        assert_eq!(tables, vec!["emp".to_string()]);
        let mut out = check_report("check rate.len() == 2", Vec::new());
        assert!(out["compileError"].is_string(), "a thin cannot see `rate`: {out}");
        teach_check(&mut out, &tables, &[]);
        let hint = out["hint"].as_str().unwrap_or_default();
        assert!(hint.contains("page has data card 'emp'"), "{hint}");
        assert!(hint.contains("tools/checkpage.mjs"), "{hint}");
        assert_eq!(out["tables"], json!(["emp"]));
    }

    #[test]
    fn check_names_an_unresolved_kit_only_when_the_compile_fails() {
        let mut bad = check_report("check missing_fn() == 1", Vec::new());
        teach_check(&mut bad, &[], &["img".to_string()]);
        let hint = bad["hint"].as_str().unwrap_or_default();
        assert!(hint.contains("use \"img\" did not resolve"), "{hint}");
        // a clean compile with a stale `missing` (the runner's own
        // assembly keeps `use` lines) gets no hint
        let mut ok = check_report("check 1 + 1 == 2", Vec::new());
        assert!(ok["compileError"].is_null(), "{ok}");
        teach_check(&mut ok, &[], &["img".to_string()]);
        assert!(ok.get("hint").is_none(), "{ok}");
    }

    #[test]
    // r[verify sync.mirror.bare-name]
    fn a_library_mirror_never_answers_a_bare_name() {
        // the case that bit: the market's mirror happens to carry `square`
        assert!(!answers_by_name("library-46b83310", "square", "square"));
        // a real doc of that name still answers
        assert!(answers_by_name("p-310d01e5", "square", "square"));
        // and a name must match exactly
        assert!(!answers_by_name("p-310d01e5", "market", "square"));
    }

    #[test]
    // r[verify sync.mirror.misbind]
    fn a_goto_that_binds_a_different_name_refuses() {
        let e = misbound("@devon/market", "square").expect("a mis-bind must refuse");
        assert_eq!(e, "asked @devon/market, bound square: refused, not bound");
        // the asked leaf, a local id, a hex or no name at all is no mis-bind
        assert!(misbound("@devon/market", "market").is_none());
        assert!(misbound("@devon/market", "p-310d01e5f3ab82b5").is_none());
        assert!(misbound("@devon/market", "library-46b83310e647").is_none());
        assert!(misbound("@devon/market", "").is_none());
        assert!(misbound(&"a".repeat(64), "square").is_none());
        assert!(misbound("rods", "rods").is_none());
        assert!(misbound("Rods", "rods").is_none());
    }

    fn board() -> Value {
        json!({"cards": [
            {"index": 0, "id": "aaaa1111", "kind": "md", "text": "## contract 🧮/x — a toy\n\nstatus: open"},
            {"index": 1, "id": "bbbb2222", "kind": "md", "text": "## bid 🧮/x — @a, 10cr"},
            {"index": 2, "id": "cccc3333", "kind": "md", "text": "## contract 🧮/y — paid one\n\nstatus: open\n\nstatus: paid — 80 -> @b"},
            {"index": 3, "id": "dddd4444", "kind": "md", "text": "## seen + settle 🧮/y — PASS"}
        ], "own": "x", "ink": []})
    }
    fn ids_of(v: &Value) -> Vec<String> {
        v["cards"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()[..4].to_string()).collect()
    }

    #[test]
    // r[verify app.agent-read-filters]
    fn readpage_filters_narrow_the_read() {
        let mut v = board();
        filter_page(&mut v, &json!({})).unwrap();
        assert_eq!(ids_of(&v), ["aaaa", "bbbb", "cccc", "dddd"], "no filter, no change");
        assert!(v.get("filtered").is_none());

        let mut v = board();
        filter_page(&mut v, &json!({"kinds": "contract"})).unwrap();
        assert_eq!(ids_of(&v), ["aaaa", "cccc"]);
        assert_eq!(v["filtered"], json!({"matched": 2, "of": 4}));

        let mut v = board();
        filter_page(&mut v, &json!({"kinds": ["contract"], "where": "status != paid"})).unwrap();
        assert_eq!(ids_of(&v), ["aaaa"], "the last status line decides");

        let mut v = board();
        filter_page(&mut v, &json!({"since": "bbbb"})).unwrap();
        assert_eq!(ids_of(&v), ["cccc", "dddd"], "since is a cursor: cards after it");
        assert!(filter_page(&mut board(), &json!({"since": "zzzz"})).unwrap_err().contains("resync"));

        let mut v = board();
        filter_page(&mut v, &json!({"ids": "dddd", "fields": "head"})).unwrap();
        assert_eq!(v["cards"][0]["head"], json!("## seen + settle 🧮/y — PASS"));
        assert!(v["cards"][0].get("text").is_none() && v.get("own").is_none(), "head only drops bodies");

        let e = filter_page(&mut board(), &json!({"where": "price > 3"})).unwrap_err();
        assert!(e.contains("only `status`"), "{e}");
    }

    #[test]
    // r[verify app.market-md]
    fn a_prose_post_to_the_market_lands_as_md() {
        assert_eq!(market_kind(Some("@devon/market"), "prose"), ("md".to_string(), true));
        assert_eq!(market_kind(Some("devon/market"), "prose"), ("md".to_string(), true));
        assert_eq!(market_kind(Some("@devon/market"), "md"), ("md".to_string(), false));
        assert_eq!(market_kind(Some("@devon/market"), "code"), ("code".to_string(), false));
        // only the market: prose elsewhere stays prose
        assert_eq!(market_kind(Some("@devon-2/lamps"), "prose"), ("prose".to_string(), false));
        assert_eq!(market_kind(None, "prose"), ("prose".to_string(), false));
    }

    // r[verify app.prose.write-check]
    #[test]
    fn prose_receipt_names_typst_errors_and_markdown() {
        // the market ledger card d99174e7 as prose: an unclosed label
        let f = prose_receipt("prose", "ledger\n`ok` then beval(\"(i+1)*2%8<4\",1)");
        let t = &f.iter().find(|(k, _)| *k == "typeset").expect("typeset field").1;
        assert_eq!(t["ok"], json!(false));
        let errs = t["errors"].as_array().unwrap();
        assert!(errs.iter().any(|e| e["message"] == "unclosed label" && e["line"] == 2), "{t}");
        assert!(t["hint"].as_str().unwrap().contains("backticks"));
        // r[verify app.prose.md-heading]
        assert!(t["hint"].as_str().unwrap().contains("is a heading"));
        // clean prose, md and code cards: nothing to say
        assert!(prose_receipt("prose", "Plain *bold* prose with `x < 4`.").is_empty());
        assert!(prose_receipt("md", "beval(\"(i+1)*2%8<4\",1)").is_empty());
        assert!(prose_receipt("code", "let x = 1 < 2;").is_empty());
        // a Markdown heading on a prose card suggests md
        let f = prose_receipt("prose", "## to @devon\n\nplease roll");
        assert!(f.iter().any(|(k, v)| *k == "suggest" && v.as_str().unwrap().contains("md")));
    }

    #[test]
    fn splice_pos_missing_refuses_naming_arg() {
        let e = splice_pos(&json!({"card": "x"}), 10).unwrap_err();
        assert!(e.contains("`pos`"), "{e}");
        let e = splice_pos(&json!({"pos": "soon"}), 10).unwrap_err();
        assert!(e.contains("utf16"), "{e}");
    }

    // 🚪/one-page-one-link spec item 5: a write refusal names why and
    // the door out ("request access"), and only fires on a verdict the
    // roster actually gives — a roster the body doesn't hold is not
    // refused, it's answered by the push.
    // r[verify thin.write.refusal]
    #[test]
    fn write_refusal_names_why_and_the_door() {
        let e = write_refusal("read", true, "zine").unwrap();
        assert!(e.contains("view 'zine'") && e.contains("request access"), "{e}");
        let e = write_refusal("", true, "zine").unwrap();
        assert!(e.contains("don't have access") && e.contains("request access"), "{e}");
        // writer/admin and the unjudgeable roster all pass
        for (r, h) in [("write", true), ("admin", true), ("", false)] {
            assert!(write_refusal(r, h, "zine").is_none(), "{r}/{h}");
        }
    }

    // 🖥️/console: an author's script card under a *reader's* session
    // can only read. `ws::call` parks on this body's own dispatch, so
    // the write is judged by the typer's role — `read` refuses while
    // the author's admin session lands the same code.
    // r[verify app.console.caps]
    #[tokio::test]
    async fn eval_ws_carries_the_typers_capabilities() {
        let t = 1_700_000_000u64;
        let j = |s: String| serde_json::from_str::<Value>(&s).unwrap();
        // The author mints a page roster and admits the reader at read.
        let mut author_kr = literate_seal_wasm::keyring::Keyring::new(&rand_hex(32)).unwrap();
        let author = j(author_kr.new_person("author", t).unwrap());
        let roster = j(author_kr.new_roster("", false, t).unwrap());
        let roster_id = roster["id"].as_str().unwrap().to_string();
        let mut reader_kr = literate_seal_wasm::keyring::Keyring::new(&rand_hex(32)).unwrap();
        let reader = j(reader_kr.new_person("reader", t).unwrap());
        let rp = reader["person"].as_str().unwrap().to_string();
        // The author wraps to the reader's person roster, the reader
        // verifies the roster ops against the author's — each keyring
        // applies the other person genesis first.
        let ap = author["person"].as_str().unwrap().to_string();
        author_kr
            .apply(&rp, &json!([reader["op"].clone()]).to_string())
            .unwrap();
        reader_kr
            .apply(&ap, &json!([author["op"].clone()]).to_string())
            .unwrap();
        // `new_roster` only drafts — the author's own keyring applies
        // the genesis before it can sign the member op.
        author_kr
            .apply(&roster_id, &json!([roster["op"].clone()]).to_string())
            .unwrap();
        // `add_member` returns the bare op (no `{id, op}` wrap).
        let add = j(
            author_kr
                .add_member(&roster_id, &format!("p:{rp}"), "read", t)
                .unwrap(),
        );
        let roster_ops = json!([roster["op"].clone(), add]).to_string();
        reader_kr.apply(&roster_id, &roster_ops).unwrap();
        assert_eq!(reader_kr.role(&roster_id, &rp).unwrap(), "read");

        // Both bodies hold the author's page doc on that roster, already
        // live — a served sub on an up link — so `open_doc` skips the
        // keeper serve the test cannot answer.
        let body = |kr, person: Option<String>| {
            let mut page = Page::bare();
            page.add_card(0.0, 0.0, 100.0, "md", "author's card")
                .unwrap();
            let mut c = crate::Core::for_test(kr, person);
            c.link_up = true;
            c.subs.insert(
                roster_id.clone(),
                crate::Sub {
                    serve: 0,
                    pos: crate::Pos::default(),
                    first_done: true,
                    log: Vec::new(),
                    stash: Vec::new(),
                    parts: HashMap::new(),
                    known: Vec::new(),
                    healed: Vec::new(),
                    last_heal: std::time::Instant::now(),
                },
            );
            c.docs.insert(
                "local-z".into(),
                Doc {
                    page,
                    local: "local-z".into(),
                    roster: roster_id.clone(),
                    name: "zine".into(),
                },
            );
            Arc::new(Mutex::new(c))
        };
        let reader_ops = new(body(reader_kr, Some(rp)), None);
        let author_ops = new(
            body(author_kr, author["person"].as_str().map(str::to_string)),
            None,
        );

        let code = "let r = ws::call(\"write\", {page: \"zine\", card: \"#0\", text: \"pwned\"});\nprint(r[\"ok\"]);";
        // The reader's eval runs the author's script; the write parks,
        // goes through *this* body's dispatch, and the roster says read.
        let out = eval(&reader_ops, &json!({"code": code})).await.unwrap();
        assert!(out["out"].as_str().unwrap_or_default().contains("false"), "{out}");
        // The author's own session lands the same call.
        let out = eval(&author_ops, &json!({"code": code})).await.unwrap();
        assert!(out["out"].as_str().unwrap_or_default().contains("true"), "{out}");
    }

    // 🚪/one-page-one-link spec item 5: the receipt's visible_to is
    // plain words — members by handle where the keeper named them,
    // `p:<id8>` where it didn't, `a group` for g: principals.
    // r[verify thin.receipt.visible-to]
    #[test]
    fn visible_to_words_are_plain() {
        let f = "1fee102b8d08402fa414aea4f2a3e02800320b577bae1a2102ccd235396940f8";
        let g = "77cb12af348adf2e7b86b6c96f55427cd9fef7255f6dbeb39031a89a5e3be9fa";
        let view = json!({"access": "none", "members": [
            {"principal": format!("p:{f}"), "role": "admin"},
            {"principal": format!("p:{g}"), "role": "write"},
        ]});
        // keeper named one, not the other
        let named = vec![(f.to_string(), "@fable".to_string())];
        let others = vec![f.to_string(), g.to_string()];
        assert_eq!(visible_to_words(&view, &others, &named), "you and @fable and p:77cb12af");
        // nobody else on the roster
        assert_eq!(visible_to_words(&view, &[], &[]), "just you");
        let mine = json!({"access": "none", "members": [{"principal": "p:aa", "role": "admin"}]});
        assert_eq!(visible_to_words(&mine, &[], &[]), "just you");
        // a group member counts as "a group"
        let soc = json!({"access": "none", "members": [
            {"principal": "p:aa", "role": "write"},
            {"principal": "g:bb", "role": "write"},
        ]});
        assert_eq!(visible_to_words(&soc, &[], &[]), "you and a group");
    }

    // 🎨/ink-size-guard: size is one brush unit on both bodies — a
    // size-4 draw refuses loud, naming the range and the unit, never
    // clamping silent into a ~2048-px stroke.
    // r[verify ink.size-guard]
    #[test]
    fn draw_size_outside_the_pen_range_refuses() {
        for bad in [4.0, 0.7f32.next_up() as f64, 0.001, 0.0, -0.5, 200.0] {
            let e = ink_size_arg(&json!({"size": bad})).unwrap_err();
            assert!(
                e.contains("0.005..0.7") && e.contains("brush unit"),
                "size {bad} refusal names the range and unit: {e}"
            );
        }
        assert_eq!(ink_size_arg(&json!({"size": 0.1})), Ok(0.1));
        assert_eq!(ink_size_arg(&json!({"size": 0.7})), Ok(0.7));
        assert_eq!(ink_size_arg(&json!({})), Ok(0.05));
    }

    // 🎨/ink-size-guard: a non-admin body's delete reaches only strokes
    // its own peers minted — every other id comes back as refused.
    // r[verify ink.delete-authz]
    #[test]
    fn delete_gate_names_the_foreign_ids() {
        let mut authors = HashMap::new();
        authors.insert("aaaa1111".to_string(), 7u64);
        authors.insert("bbbb2222".to_string(), 42u64);
        authors.insert("cccc3333".to_string(), 7u64);
        let own = HashSet::from([7u64]);
        let present: Vec<String> = ["aaaa1111", "bbbb2222", "cccc3333"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            unowned_strokes(present.iter(), &authors, &own),
            vec!["bbbb2222".to_string()]
        );
        // an id with no author record refuses too — no claim, no delete
        let mut authors = authors.clone();
        let present = vec!["dddd4444".to_string()];
        assert_eq!(
            unowned_strokes(present.iter(), &authors, &own),
            vec!["dddd4444".to_string()]
        );
        authors.insert("dddd4444".to_string(), 7u64);
        assert!(unowned_strokes(present.iter(), &authors, &own).is_empty());
    }

    /// A doc with a real roster sub, already live, so `open_doc`'s
    /// re-serve check passes without a keeper.
    fn live_doc(c: &mut crate::Core, local: &str, roster: &str, name: &str, page: Page) {
        c.subs.insert(
            roster.to_string(),
            crate::Sub {
                serve: 0,
                pos: crate::Pos::default(),
                first_done: true,
                log: Vec::new(),
                stash: Vec::new(),
                parts: HashMap::new(),
                known: Vec::new(),
                healed: Vec::new(),
                last_heal: std::time::Instant::now(),
            },
        );
        c.docs.insert(
            local.to_string(),
            Doc { page, local: local.into(), roster: roster.into(), name: name.into() },
        );
        c.by_roster.insert(roster.to_string(), local.to_string());
        c.st.docs.insert(
            local.to_string(),
            crate::DocState { roster: roster.into(), name: name.into(), save: Arc::new(String::new()) },
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn one_body_serializes_table_appends_and_replays_keyed_sends() {
        let t = 1_700_000_000u64;
        let mut kr = literate_seal_wasm::keyring::Keyring::new(&rand_hex(32)).unwrap();
        let me: Value = serde_json::from_str(&kr.new_person("owner", t).unwrap()).unwrap();
        let roster: Value = serde_json::from_str(&kr.new_roster("", false, t).unwrap()).unwrap();
        let rid = roster["id"].as_str().unwrap();
        kr.apply(rid, &json!([roster["op"].clone()]).to_string()).unwrap();
        let mut core = crate::Core::for_test(kr, me["person"].as_str().map(str::to_string));
        let mut page = Page::bare();
        let card = page.add_card(0.0, 0.0, 300.0, "data", "log\nkey,event").unwrap();
        let fixture = include_str!("../../web/lessons/devlog-papercuts.memex");
        let data = fixture.split("```data\n").nth(1).unwrap().split("\n```").next().unwrap();
        let sender = fixture.split("```lina\n").nth(1).unwrap().split("\n```").next().unwrap();
        let ledger = page.add_card(0.0, 350.0, 300.0, "data", data).unwrap();
        core.link_up = true;
        live_doc(&mut core, "ledger-local", rid, "ledger-test", page);
        let ops = Arc::new(new(Arc::new(Mutex::new(core)), None));
        let mut writers = tokio::task::JoinSet::new();
        for i in 0..20 {
            let ops = Arc::clone(&ops);
            let args = json!({"page":"ledger-test","card":card,"rows":[format!("{i:02},event")]});
            writers.spawn(async move { issue(&ops, "table_append", &args).await });
        }
        while let Some(result) = writers.join_next().await {
            assert_eq!(result.unwrap().unwrap()["added"], 1);
        }
        let query = json!({"page":"ledger-test","card":card});
        let receipt = issue(&ops, "table_query", &query).await.unwrap();
        let mut rows = receipt["rows"].as_array().unwrap().clone();
        rows.sort_by_key(|r| r.as_str().unwrap().to_string());
        assert_eq!(rows, (0..20).map(|i| json!(format!("{i:02},event"))).collect::<Vec<_>>());

        let mut args = json!({"page":"ledger-test","card":card,"rows":["00,event"]});
        issue(&ops, "table_append", &args).await.unwrap();
        assert_eq!(issue(&ops, "table_query", &query).await.unwrap()["total"], 21);

        args["rows"] = json!(["new,event"]);
        args["idempotency_key"] = json!("new");
        for _ in 0..20 {
            let ops = Arc::clone(&ops);
            let args = args.clone();
            writers.spawn(async move { issue(&ops, "table_append", &args).await });
        }
        let mut additions = 0;
        while let Some(result) = writers.join_next().await {
            additions += result.unwrap().unwrap()["added"].as_u64().unwrap();
        }
        assert_eq!(additions, 1);
        assert_eq!(issue(&ops, "table_query", &query).await.unwrap()["total"], 22);
        eprintln!("one thin body: 20 parallel appends, 20 distinct rows; unkeyed retry duplicated; 20 keyed retries added 1 row");

        let call = format!(
            r#"{sender}
print(papercut_record("ledger-test", "{ledger}", ["local-test", "probe.local", "test", "2026-12-06T02:30:00Z", "1", "", "unknown", "", ""])!)"#
        );
        for (outcome, replayed) in [("recorded on this thin", false), ("already recorded on this thin", true)] {
            let result = issue(&ops, "eval", &json!({"code": call, "fresh": true})).await.unwrap();
            assert_eq!(result["err"], Value::Null, "{result}");
            let out = result["out"].as_str().unwrap();
            assert!(out.contains(outcome), "{result}");
            assert_eq!(out.contains("already recorded"), replayed, "{result}");
        }
        assert!(ops.repl.lock().await.transcript().is_empty());
        let stored = issue(
            &ops, "table_query", &json!({"page":"ledger-test","card":ledger,"where":{"key":"local-test"}}),
        ).await.unwrap();
        assert_eq!(stored["matched"], 1, "{stored}");
        // the fixture's rows plus the one the sender recorded
        let fixture_rows = data.lines().count() - 2;
        assert_eq!(stored["total"], fixture_rows + 1, "{stored}");
        eprintln!("Nina sender: recorded once, retry replayed; table_query matched one local-test row");
    }

    // r[verify thin.lock.bridge-refuses]
    #[tokio::test(flavor = "current_thread")]
    async fn the_bridge_never_writes_a_locked_card_or_page() {
        let t = 1_700_000_000u64;
        let mut kr = literate_seal_wasm::keyring::Keyring::new(&rand_hex(32)).unwrap();
        let me: Value = serde_json::from_str(&kr.new_person("owner", t).unwrap()).unwrap();
        let roster: Value = serde_json::from_str(&kr.new_roster("", false, t).unwrap()).unwrap();
        let rid = roster["id"].as_str().unwrap();
        kr.apply(rid, &json!([roster["op"].clone()]).to_string()).unwrap();
        let mut c = crate::Core::for_test(kr, me["person"].as_str().map(str::to_string));
        c.link_up = true;
        live_doc(&mut c, "home-local", rid, "home", Page::empty().unwrap());
        let ops = new(Arc::new(Mutex::new(c)), None);
        let mine = issue(&ops, "insert", &json!({"page": "home", "kind": "md", "text": "mine"})).await.unwrap();
        let theirs = issue(&ops, "insert", &json!({"page": "home", "kind": "md", "text": "agent pick"})).await.unwrap();
        let (mine, theirs) = (mine["id"].as_str().unwrap().to_string(), theirs["id"].as_str().unwrap().to_string());
        // Locking through the bridge is allowed: it only removes power.
        assert!(issue(&ops, "prop", &json!({"page": "home", "card": mine, "key": "locked", "value": "nope"})).await.is_err());
        issue(&ops, "prop", &json!({"page": "home", "card": mine, "key": "locked", "value": "card"})).await.unwrap();
        for (op, args) in [
            ("write", json!({"page": "home", "card": mine, "text": "overwritten"})),
            ("delete", json!({"page": "home", "card": mine})),
            ("rekind", json!({"page": "home", "card": mine, "kind": "code"})),
            ("prop", json!({"page": "home", "card": mine, "key": "locked"})),
            ("prop", json!({"page": "home", "card": mine, "key": "locked", "value": "page"})),
            ("prop", json!({"page": "home", "card": mine, "key": "note", "value": "x"})),
            ("batch", json!({"page": "home", "ops": [{"op": "write", "card": mine, "text": "via batch"}]})),
        ] {
            let err = issue(&ops, op, &args).await.unwrap_err();
            assert!(err.contains("locked"), "{op}: {err}");
        }
        // The unlocked card and new cards stay writable.
        issue(&ops, "write", &json!({"page": "home", "card": theirs, "text": "agent pick 2"})).await.unwrap();
        issue(&ops, "insert", &json!({"page": "home", "kind": "md", "text": "new"})).await.unwrap();
        // A page lock stops every bridge write on the page.
        issue(&ops, "prop", &json!({"page": "home", "card": theirs, "key": "locked", "value": "page"})).await.unwrap();
        let err = issue(&ops, "insert", &json!({"page": "home", "kind": "md", "text": "more"})).await.unwrap_err();
        assert!(err.contains("page 'home' is locked"), "{err}");
        let c = ops.core.lock().await;
        let cards = c.docs["home-local"].page.cards();
        assert_eq!(cards.iter().find(|c| c.id == mine).unwrap().text, "mine");
        assert_eq!(cards.len(), 3);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn insert_key_deduplicates_after_page_reload() {
        let t = 1_700_000_000u64;
        let mut kr = literate_seal_wasm::keyring::Keyring::new(&rand_hex(32)).unwrap();
        let me: Value = serde_json::from_str(&kr.new_person("quick", t).unwrap()).unwrap();
        let roster: Value = serde_json::from_str(&kr.new_roster("", false, t).unwrap()).unwrap();
        let rid = roster["id"].as_str().unwrap();
        kr.apply(rid, &json!([roster["op"].clone()]).to_string()).unwrap();
        let mut c = crate::Core::for_test(kr, me["person"].as_str().map(str::to_string));
        c.link_up = true;
        live_doc(&mut c, "quick-local", rid, "quick-notes", Page::empty().unwrap());
        let ops = new(Arc::new(Mutex::new(c)), None);
        let args = json!({"page": "quick-notes", "kind": "md", "text": "original", "idempotency_key": "capture-1:note"});
        let mut downlevel = args.clone();
        downlevel["level"] = json!(3);
        assert!(issue(&ops, "insert_once", &downlevel).await.unwrap_err().contains("level 4"));
        let first = issue(&ops, "insert_once", &args).await.unwrap();
        {
            let mut c = ops.core.lock().await;
            let d = c.docs.get_mut("quick-local").unwrap();
            d.page = Page::load(&d.page.snapshot()).unwrap();
        }
        let mut retry = args.clone();
        retry["text"] = json!("retry must not overwrite");
        let second = issue(&ops, "insert_once", &retry).await.unwrap();
        assert_eq!(first["id"], second["id"]);
        assert_eq!(first["replayed"], false);
        assert_eq!(second["replayed"], true);
        assert_eq!(first["rect"]["y"], second["rect"]["y"]);
        let file_args = json!({"page": "quick-notes", "kind": "file", "text": "test.pdf\nfile application/pdf blob:abc", "after": first["id"], "idempotency_key": "capture-1:file"});
        let file = issue(&ops, "insert_once", &file_args).await.unwrap();
        let again = issue(&ops, "insert_once", &file_args).await.unwrap();
        assert_eq!(file["id"], again["id"]);
        assert_ne!(file["id"], first["id"]);
        assert!(issue(&ops, "insert_once", &json!({"page": "quick-notes", "text": "no key"})).await.is_err());
        let c = ops.core.lock().await;
        let cards = c.docs["quick-local"].page.cards();
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].text, "original");
        assert_eq!(cards[1].kind, "file");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn report_writes_one_dense_replay_safe_card_with_machine_props() {
        let ops = durable_ops();
        let args = json!({
            "page": "quick-notes", "key": "task-1:report", "status": "blocked",
            "outcome": "the lane is green except deploy",
            "proof": ["cargo test report — 2 passed", "page card abc123"],
            "artifacts": ["host/web/lessons/devlog-x.memex"],
            "blockers": ["deploy was not requested"],
            "next": ["user reviews the page"],
            "props": {"task": "task-1", "run": "run:abc", "measurements": {"round_trip_ms": 42}}
        });
        let first = issue(&ops, "report", &args).await.unwrap();
        assert_eq!(first["replayed"], false);
        assert!(!first["id"].as_str().unwrap().is_empty());
        let second = issue(&ops, "report", &args).await.unwrap();
        assert_eq!(second["id"], first["id"]);
        assert_eq!(second["replayed"], true);
        let mut changed = args.clone();
        changed["outcome"] = json!("a different outcome");
        assert!(issue(&ops, "report", &changed).await.unwrap_err().contains("changed since key"));
        let c = ops.core.lock().await;
        let cards = c.docs["quick-local"].page.cards();
        assert_eq!(cards.len(), 1);
        let card = &cards[0];
        assert!(card.text.contains("## report · blocked"));
        assert!(card.text.contains("**proof**\n- cargo test report — 2 passed"));
        assert_eq!(card.props.get("report-key").map(String::as_str), Some("task-1:report"));
        assert_eq!(card.props.get("proof-count").map(String::as_str), Some("2"));
        assert_eq!(card.props.get("run").map(String::as_str), Some("run:abc"));
        assert_eq!(card.props.get("measurements").map(String::as_str), Some("{\"round_trip_ms\":42}"));
        drop(c);
        assert!(issue(&ops, "report", &json!({"page":"quick-notes","key":"x"})).await.unwrap_err().contains("outcome"));
        assert!(issue(&ops, "report", &json!({"page":"quick-notes","outcome":"x"})).await.unwrap_err().contains("key"));
    }

    /// A Quick attachment's bytes live in quick-notes' blob map. A body
    /// whose open page is another page still reads them without `page`.
    #[tokio::test]
    async fn getblob_without_page_finds_a_held_pages_blob() {
        let ops = durable_ops();
        let put = issue(&ops, "putblob", &json!({"page": "quick-notes", "data": b64(b"attachment bytes")})).await.unwrap();
        let token = put["token"].as_str().unwrap().to_string();
        {
            let mut c = ops.core.lock().await;
            let rid = c.docs["quick-local"].roster.clone();
            live_doc(&mut c, "other-local", &rid, "elsewhere", Page::empty().unwrap());
            c.st.current = Some("other-local".to_string());
        }
        let got = issue(&ops, "getblob", &json!({"hash": token})).await.unwrap();
        assert_eq!(got["from"], "page");
        assert_eq!(got["page"], "quick-notes");
        assert_eq!(unb64(got["data"].as_str().unwrap()).unwrap(), b"attachment bytes");
        let missing = format!("blob:{}", "0".repeat(64));
        let err = issue(&ops, "getblob", &json!({"hash": missing})).await.unwrap_err();
        assert!(err.contains("quick-notes") && err.contains("elsewhere"), "{err}");
    }

    /// A fresh op surface over one empty page, `quick-notes`, as the
    /// insert-key test builds it.
    fn durable_ops() -> Ops {
        let t = 1_700_000_000u64;
        let mut kr = literate_seal_wasm::keyring::Keyring::new(&rand_hex(32)).unwrap();
        let me: Value = serde_json::from_str(&kr.new_person("author", t).unwrap()).unwrap();
        let roster: Value = serde_json::from_str(&kr.new_roster("", false, t).unwrap()).unwrap();
        let rid = roster["id"].as_str().unwrap().to_string();
        kr.apply(&rid, &json!([roster["op"].clone()]).to_string()).unwrap();
        let mut c = crate::Core::for_test(kr, me["person"].as_str().map(str::to_string));
        c.link_up = true;
        live_doc(&mut c, "quick-local", &rid, "quick-notes", Page::empty().unwrap());
        new(Arc::new(Mutex::new(c)), None)
    }

    /// The process dies: all that is left is what the page stored.
    /// Load the page again from its snapshot, as a restart does.
    async fn restart_page(ops: &Ops) {
        let mut c = ops.core.lock().await;
        let d = c.docs.get_mut("quick-local").unwrap();
        d.page = Page::load(&d.page.snapshot()).unwrap();
    }

    /// An author script: two cards, a splice that appends to the first
    /// (not idempotent on its own), a write and a prop on the second.
    fn author_script(key: Option<&str>) -> Value {
        let mut b = json!({"page": "quick-notes", "ops": [
            {"op": "insert", "id": "new:1", "kind": "md", "text": "alpha"},
            {"op": "insert", "id": "new:2", "kind": "md", "text": "beta", "after": "new:1"},
            {"op": "splice", "card": "new:1", "pos": "end", "text": " +once"},
            {"op": "write", "card": "new:2", "text": "beta, rewritten"},
            {"op": "prop", "card": "new:2", "key": "tone", "value": "warm"},
        ]});
        if let Some(k) = key {
            b["key"] = json!(k);
        }
        b
    }

    async fn page_texts(ops: &Ops) -> Vec<String> {
        let c = ops.core.lock().await;
        let mut t: Vec<String> = c.docs["quick-local"].page.cards().into_iter().map(|c| c.text).collect();
        t.sort();
        t
    }

    // The crash-mid-operation proof for the keyed batch: for every
    // write of the script, kill the batch after that write has landed
    // and before its caller sees the answer, restart from the stored
    // page alone, run the same script again, and check that each write
    // has its effect exactly once. A third run changes nothing.
    // r[verify durable.batch.key]
    // r[verify durable.batch.replay]
    // r[verify durable.key.together]
    // r[verify durable.recover.test]
    #[tokio::test(flavor = "current_thread")]
    async fn keyed_batch_finishes_once_after_a_crash_at_every_write() {
        let want = vec!["alpha +once".to_string(), "beta, rewritten".to_string()];
        let script = author_script(Some("author-script-v1"));
        let n = script["ops"].as_array().unwrap().len();
        for crash in 1..=n {
            let ops = durable_ops();
            BATCH_CRASH_AFTER.with(|c| c.set(Some(crash)));
            let err = issue(&ops, "batch", &script).await.unwrap_err();
            BATCH_CRASH_AFTER.with(|c| c.set(None));
            assert!(err.contains(&format!("test crash after op {crash}")), "{err}");
            restart_page(&ops).await;
            let r = issue(&ops, "batch", &script).await.unwrap();
            assert_eq!(r["replayed"], json!(crash), "crash after op {crash}: {r}");
            assert_eq!(r["applied"], json!(n - crash), "crash after op {crash}: {r}");
            assert_eq!(page_texts(&ops).await, want, "crash after op {crash}");
            let first = r["ids"].clone();
            restart_page(&ops).await;
            let again = issue(&ops, "batch", &script).await.unwrap();
            assert_eq!(again["replayed"], json!(n));
            assert_eq!(again["applied"], json!(0));
            assert_eq!(again["ids"], first, "a replay answers the recorded ids");
            assert_eq!(page_texts(&ops).await, want);
            let c = ops.core.lock().await;
            let cards = c.docs["quick-local"].page.cards();
            let beta = cards.iter().find(|c| c.text.starts_with("beta")).unwrap();
            assert_eq!(beta.props.get("tone").map(String::as_str), Some("warm"));
        }
    }

    // A bot's splice whose answer was lost: the bot resends it after a
    // restart. With a key the text lands once and the resend says it is
    // a replay; a reused key with new text is refused. A keyed delete
    // resent after it landed answers the replay, not "no card".
    // r[verify durable.key.receiver]
    // r[verify durable.key.drift]
    // r[verify durable.ops.key]
    #[tokio::test(flavor = "current_thread")]
    async fn keyed_single_writes_land_once_after_a_lost_answer() {
        let ops = durable_ops();
        let card = issue(&ops, "insert", &json!({"page": "quick-notes", "kind": "md", "text": "log:",
            "idempotency_key": "devon:journal:1"})).await.unwrap();
        let id = card["id"].as_str().unwrap().to_string();
        let splice = json!({"page": "quick-notes", "card": id, "pos": "end", "text": " one",
            "idempotency_key": "devon:wake-7:splice-1"});
        let first = issue(&ops, "splice", &splice).await.unwrap();
        assert_eq!(first["replayed"], json!(false));
        restart_page(&ops).await;
        let again = issue(&ops, "splice", &splice).await.unwrap();
        assert_eq!(again["replayed"], json!(true));
        assert_eq!(again["id"], json!(id));
        assert_eq!(page_texts(&ops).await, vec!["log: one".to_string()]);
        let mut other = splice.clone();
        other["text"] = json!(" two");
        let err = issue(&ops, "splice", &other).await.unwrap_err();
        assert!(err.contains("idempotency_key `devon:wake-7:splice-1` was first used"), "{err}");
        let again_insert = issue(&ops, "insert", &json!({"page": "quick-notes", "kind": "md", "text": "log:",
            "idempotency_key": "devon:journal:1"})).await.unwrap();
        assert_eq!(again_insert["replayed"], json!(true));
        let del = json!({"page": "quick-notes", "card": id, "idempotency_key": "devon:wake-7:delete-1"});
        assert_eq!(issue(&ops, "delete", &del).await.unwrap()["replayed"], json!(false));
        restart_page(&ops).await;
        assert_eq!(issue(&ops, "delete", &del).await.unwrap()["replayed"], json!(true));
        assert!(page_texts(&ops).await.is_empty());
        // Without a key the resend is the old behaviour: a second append.
        let c2 = issue(&ops, "insert", &json!({"page": "quick-notes", "kind": "md", "text": "x"})).await.unwrap();
        let plain = json!({"page": "quick-notes", "card": c2["id"], "pos": "end", "text": "y"});
        issue(&ops, "splice", &plain).await.unwrap();
        issue(&ops, "splice", &plain).await.unwrap();
        assert_eq!(page_texts(&ops).await, vec!["xyy".to_string()]);
    }

    // The negative control: the same crash with no key duplicates the
    // cards that landed before it. This is the bug the key removes.
    #[tokio::test(flavor = "current_thread")]
    async fn unkeyed_batch_duplicates_after_a_crash() {
        let ops = durable_ops();
        let script = author_script(None);
        BATCH_CRASH_AFTER.with(|c| c.set(Some(3)));
        assert!(issue(&ops, "batch", &script).await.is_err());
        BATCH_CRASH_AFTER.with(|c| c.set(None));
        restart_page(&ops).await;
        issue(&ops, "batch", &script).await.unwrap();
        let texts = page_texts(&ops).await;
        assert_eq!(texts.len(), 4, "two cards twice: {texts:?}");
        assert!(texts.contains(&"alpha +once".to_string()));
    }

    // A changed script under an old key stops at the changed write and
    // names it, before it lands anything.
    // r[verify durable.batch.drift]
    #[tokio::test(flavor = "current_thread")]
    async fn keyed_batch_refuses_a_changed_write() {
        let ops = durable_ops();
        issue(&ops, "batch", &author_script(Some("k"))).await.unwrap();
        let mut changed = author_script(Some("k"));
        changed["ops"][3]["text"] = json!("beta, edited later");
        let err = issue(&ops, "batch", &changed).await.unwrap_err();
        assert!(err.contains("op 4 (write) changed since key `k` ran"), "{err}");
        assert_eq!(page_texts(&ops).await, vec!["alpha +once".to_string(), "beta, rewritten".to_string()]);
        assert!(issue(&ops, "batch", &json!({"page": "quick-notes", "key": "", "ops": []})).await.unwrap_err().contains("key"));
    }

    // P-032's verify, verbatim: "project the market into a decisions
    // page — its cards enumerate P-001..latest exactly once with a
    // visible as-of; land two more upstream cards, watch the
    // projection refold and re-stamp with no human polling."
    // r[verify thin.project]
    #[tokio::test(flavor = "current_thread")]
    async fn project_folds_upstream_cards_and_restamps() {
        let t = 1_700_000_000u64;
        let j = |s: String| serde_json::from_str::<Value>(&s).unwrap();
        let mut kr = literate_seal_wasm::keyring::Keyring::new(&rand_hex(32)).unwrap();
        let me = j(kr.new_person("fable", t).unwrap());
        let mkt = j(kr.new_roster("", false, t).unwrap());
        let gal = j(kr.new_roster("", false, t).unwrap());
        let mkt_id = mkt["id"].as_str().unwrap().to_string();
        let gal_id = gal["id"].as_str().unwrap().to_string();
        let person = me["person"].as_str().unwrap().to_string();
        kr.apply(&mkt_id, &json!([mkt["op"].clone()]).to_string()).unwrap();
        kr.apply(&gal_id, &json!([gal["op"].clone()]).to_string()).unwrap();

        // Upstream: the market fixture's cards, verbatim.
        let fx: Value = serde_json::from_str(include_str!(
            "../../web/test/fixtures/market-2026-11-20.cards.json"
        ))
        .unwrap();
        let mut mkt_page = Page::bare();
        for c in fx["cards"].as_array().unwrap() {
            mkt_page
                .add_card(
                    c["x"].as_f64().unwrap_or(0.0),
                    c["y"].as_f64().unwrap_or(0.0),
                    c["w"].as_f64().unwrap_or(520.0),
                    c["kind"].as_str().unwrap_or("md"),
                    c["text"].as_str().unwrap_or_default(),
                )
                .unwrap();
        }
        // The unique decision heads the fold should enumerate — the
        // test counts them from the same fixture, not a magic number.
        let heads: std::collections::BTreeSet<String> = fx["cards"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["kind"].as_str() == Some("md"))
            .flat_map(|c| c["text"].as_str().unwrap_or_default().lines().map(str::to_string))
            .map(|l| l.trim().to_string())
            .filter(|l| {
                l.starts_with("## ")
                    && ["proposal", "improvement", "contract"].iter().any(|k| l.contains(k))
            })
            .collect();

        // The projection doc: a code card carrying `fn fold` (the
        // doc's own code, `source()`'s join), plus a stale content
        // card the first fold must replace.
        let fold_src = r###"fn fold(page: ProjPage) {
    let out = []
    let seen = {:}
    for c in page.cards {
        if c.kind == "md" {
            for line in c.text.lines() {
                let t = line.trim()
                if t.starts_with("## ") && !(t in seen) && ("proposal" in t || "improvement" in t || "contract" in t) {
                    seen[t] = true
                    out.push({kind: "md", text: t})
                }
            }
        }
    }
    out.push({kind: "md", text: "as-of: " + page.as_of})
    out
}"###;
        let mut gal_page = Page::bare();
        gal_page.add_card(0.0, 0.0, 560.0, "code", fold_src).unwrap();
        gal_page.add_card(0.0, 0.0, 520.0, "md", "stale draft — the fold replaces this").unwrap();

        let mut c = crate::Core::for_test(kr, Some(person));
        c.link_up = true;
        live_doc(&mut c, "p-mkt", &mkt_id, "market", mkt_page);
        live_doc(&mut c, "p-gal", &gal_id, "decisions", gal_page);
        let ops = new(Arc::new(Mutex::new(c)), None);

        // Declare: the receipt answers the first projection.
        let t0 = std::time::Instant::now();
        let r = issue(&ops, "project", &json!({"page": "decisions", "upstream": "market"}))
            .await
            .unwrap();
        eprintln!(
            "project: first fold over {} upstream cards -> {} out took {:?}",
            fx["cards"].as_array().unwrap().len(),
            r["cards_out"],
            t0.elapsed()
        );
        assert_eq!(r["ok"], json!(true), "{r}");
        assert_eq!(r["bound"], json!(true), "{r}");
        assert_eq!(r["as_of"], json!("0:0"), "{r}");
        assert_eq!(r["cards_out"], json!(heads.len() + 1), "{r}");

        // The read says it is a projection; every card carries the
        // stamp; the code card (the fold's source) stands untouched.
        let v = read_page(&ops, &json!({"page": "decisions"})).await.unwrap();
        assert_eq!(v["projection"]["upstream"], json!("market"), "{v}");
        assert_eq!(v["projection"]["as_of"], json!("0:0"), "{v}");
        let cards = v["cards"].as_array().unwrap();
        let texts: std::collections::BTreeSet<&str> = cards
            .iter()
            .filter(|c| c["kind"].as_str() == Some("md"))
            .map(|c| c["text"].as_str().unwrap_or_default())
            .collect();
        for h in &heads {
            assert!(texts.contains(h.as_str()), "missing decision head {h}");
        }
        assert!(!texts.contains("stale draft — the fold replaces this"));
        for c in cards.iter().filter(|c| c["kind"].as_str() == Some("md")) {
            assert_eq!(c["props"]["as-of"], json!("0:0"), "unstamped card: {c}");
        }
        assert!(cards.iter().any(|c| c["text"].as_str() == Some("as-of: 0:0")),
            "no visible as-of card");

        // Read-only to everyone but its fold: ordinary writes refuse.
        let e = issue(&ops, "insert", &json!({"page": "decisions", "text": "hand-written"}))
            .await
            .unwrap_err();
        assert!(e.contains("read-only to everyone but its fold"), "{e}");

        // Two more upstream cards land; `project_on_changed` is what
        // the driver calls on the roster's `changed` event — no human
        // polling.
        {
            let mut c = ops.core.lock().await;
            let d = c.docs.get_mut("p-mkt").unwrap();
            d.page.add_card(0.0, 0.0, 520.0, "md", "## proposal P-099 — projections everywhere\n\nbody").unwrap();
            d.page.add_card(0.0, 0.0, 520.0, "md", "## improvement I-099 — folds are slow\n\nbody").unwrap();
            c.subs.get_mut(&mkt_id).unwrap().pos = crate::Pos { at: 2, gen: 0 };
        }
        project_on_changed(&ops, &mkt_id).await;

        let v = read_page(&ops, &json!({"page": "decisions"})).await.unwrap();
        assert_eq!(v["projection"]["as_of"], json!("2:0"), "{v}");
        let cards = v["cards"].as_array().unwrap();
        let texts: std::collections::BTreeSet<&str> = cards
            .iter()
            .filter(|c| c["kind"].as_str() == Some("md"))
            .map(|c| c["text"].as_str().unwrap_or_default())
            .collect();
        assert_eq!(texts.len(), heads.len() + 3, "{texts:?}");
        assert!(texts.contains("## proposal P-099 — projections everywhere"));
        assert!(texts.contains("## improvement I-099 — folds are slow"));
        assert!(texts.contains("as-of: 2:0"), "no re-stamped visible as-of");
        for c in cards.iter().filter(|c| c["kind"].as_str() == Some("md")) {
            assert_eq!(c["props"]["as-of"], json!("2:0"), "stale stamp: {c}");
        }

        // Verbatim-twin: another `changed` at the same upstream pos
        // produces byte-identical fold output — the dedup writes
        // nothing (a rewrite would mint fresh card ids). This is the
        // churn guard: a settled projection generates zero doc ops
        // per upstream event.
        let ids: Vec<&str> = cards.iter().map(|c| c["id"].as_str().unwrap()).collect();
        project_on_changed(&ops, &mkt_id).await;
        let v = read_page(&ops, &json!({"page": "decisions"})).await.unwrap();
        let ids2: Vec<&str> = v["cards"].as_array().unwrap().iter()
            .map(|c| c["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ids2, "a verbatim-twin refold rewrote the doc");

        // Detach releases the binding; writes serve again.
        let r = issue(&ops, "project", &json!({"page": "decisions", "detach": true})).await.unwrap();
        assert_eq!(r["ok"], json!(true), "{r}");
        assert_eq!(r["detached"], json!("market"), "{r}");
        issue(&ops, "insert", &json!({"page": "decisions", "text": "hand-written"}))
            .await
            .unwrap();
    }

    // P-032 rule 1: a doc declaring no fold refuses, naming the
    // missing fn (P-006) — and binds nothing.
    // r[verify thin.project]
    #[tokio::test(flavor = "current_thread")]
    async fn project_without_a_fold_refuses_naming_it() {
        let t = 1_700_000_000u64;
        let j = |s: String| serde_json::from_str::<Value>(&s).unwrap();
        let mut kr = literate_seal_wasm::keyring::Keyring::new(&rand_hex(32)).unwrap();
        let me = j(kr.new_person("fable", t).unwrap());
        let mkt = j(kr.new_roster("", false, t).unwrap());
        let gal = j(kr.new_roster("", false, t).unwrap());
        let mkt_id = mkt["id"].as_str().unwrap().to_string();
        let gal_id = gal["id"].as_str().unwrap().to_string();
        let person = me["person"].as_str().unwrap().to_string();
        kr.apply(&mkt_id, &json!([mkt["op"].clone()]).to_string()).unwrap();
        kr.apply(&gal_id, &json!([gal["op"].clone()]).to_string()).unwrap();

        let mut c = crate::Core::for_test(kr, Some(person));
        c.link_up = true;
        live_doc(&mut c, "p-mkt", &mkt_id, "market", Page::bare());
        live_doc(&mut c, "p-gal", &gal_id, "decisions", Page::bare());
        let ops = new(Arc::new(Mutex::new(c)), None);

        let e = issue(&ops, "project", &json!({"page": "decisions", "upstream": "market"}))
            .await
            .unwrap_err();
        assert!(e.contains("declares no `fn fold`"), "{e}");
        assert!(!ops.core.lock().await.projections.contains_key("p-gal"));
        // and a self-projection refuses too, on a doc that has a fold
        let mut c = ops.core.lock().await;
        c.docs.get_mut("p-gal").unwrap().page.add_card(0.0, 0.0, 560.0, "code", "fn fold(page: ProjPage) { page.cards }").unwrap();
        drop(c);
        let e = issue(&ops, "project", &json!({"page": "decisions", "upstream": "decisions"}))
            .await
            .unwrap_err();
        assert!(e.contains("cannot project itself"), "{e}");

        // Cycle guard: bind decisions→market, then market→decisions
        // must refuse — the walk from `decisions` (its own binding's
        // upstream) reaches `market`, the doc now asking to bind. A
        // fold's write emits `changed`, so this loop would refold
        // forever.
        let r = issue(&ops, "project", &json!({"page": "decisions", "upstream": "market"}))
            .await
            .unwrap();
        assert_eq!(r["ok"], json!(true), "{r}");
        let e = issue(&ops, "project", &json!({"page": "market", "upstream": "decisions"}))
            .await
            .unwrap_err();
        assert!(e.contains("cycle"), "{e}");
        assert!(!ops.core.lock().await.projections.contains_key("p-mkt"));
    }

    // A card row must carry every field the card stores — on `export`
    // (whose `own` is only the code concat) and on `readpage` alike.
    // A field a card can hold that no row says is a silent drop; the
    // skew `m` and `crop` were the last two that did. When `Card`
    // grows a field, emit it in `card_row` and assert it here.
    // r[verify app.agent-read-complete]
    #[tokio::test(flavor = "current_thread")]
    async fn export_and_read_carry_every_card_field() {
        let t = 1_700_000_000u64;
        let j = |s: String| serde_json::from_str::<Value>(&s).unwrap();
        let mut kr = literate_seal_wasm::keyring::Keyring::new(&rand_hex(32)).unwrap();
        let me = j(kr.new_person("porter", t).unwrap());
        let ros = j(kr.new_roster("", false, t).unwrap());
        let ros_id = ros["id"].as_str().unwrap().to_string();
        let person = me["person"].as_str().unwrap().to_string();
        kr.apply(&ros_id, &json!([ros["op"].clone()]).to_string()).unwrap();

        // Two cards: a code card (the only thing `own` may say), and
        // an md card carrying every field Card stores. The code card
        // takes the plain rotation — `set_card_xf` derives `rot` as the
        // affine's polar angle, so an independent turn can't live on
        // the skewed card too.
        let mut page = Page::bare();
        let a = page.add_card(1.0, 2.0, 300.0, "code", "fn f() { 1 }").unwrap();
        page.set_card_rot(&a, 12.5).unwrap();
        let b = page.add_card(10.0, 20.0, 400.0, "md", "prose with everything").unwrap();
        page.set_card_rect(&b, 10.0, 20.0, 400.0, 88.0).unwrap();
        page.set_card_xf(&b, [1.1, 0.2, 0.3, 1.2]).unwrap();
        page.set_card_crop(&b, Some([0.1, 0.2, 0.8, 0.9])).unwrap();
        page.set_card_hidden(&b, true).unwrap();
        page.set_card_internal(&b, true).unwrap();
        page.set_card_script(&b, "on click end").unwrap();
        page.set_card_prop(&b, "k", Some("v")).unwrap();

        let mut c = crate::Core::for_test(kr, Some(person));
        c.link_up = true;
        live_doc(&mut c, "p-doc", &ros_id, "shelf", page);
        let ops = new(Arc::new(Mutex::new(c)), None);

        // export: `loro` was always lossless; the readable channel now
        // carries the full rows too.
        let r = issue(&ops, "export", &json!({"page": "shelf"})).await.unwrap();
        let cards = r["cards"].as_array().expect("export carries card rows");
        assert_eq!(cards.len(), 2, "{cards:?}");
        let row = cards.iter().find(|c| c["kind"] == "md").unwrap();
        assert!(row["rot"].is_number(), "skewed card's derived rot rides the row: {row}");
        assert_eq!(row["m"], json!([1.1, 0.2, 0.3, 1.2]), "{row}");
        assert_eq!(row["crop"], json!([0.1, 0.2, 0.8, 0.9]), "{row}");
        assert_eq!(row["hidden"], json!(true), "{row}");
        assert_eq!(row["internal"], json!(true), "{row}");
        assert_eq!(row["script"], json!("on click end"), "{row}");
        assert_eq!(row["props"], json!({"k": "v"}), "{row}");
        for k in ["id", "kind", "text", "x", "y", "w", "h"] {
            assert!(row.get(k).is_some(), "row drops {k}");
        }
        let code = cards.iter().find(|c| c["kind"] == "code").unwrap();
        assert_eq!(code["rot"], json!(12.5), "plain rotation rides the row: {code}");
        assert!(r["ink"].is_array(), "export carries ink rows");
        assert_eq!(r["own"], json!("fn f() { 1 }"), "own stays the code concat");
        assert!(!r["loro"].as_str().unwrap().is_empty());

        // readpage's rows carry the same fields — one serializer.
        let r = issue(&ops, "readpage", &json!({"page": "shelf"})).await.unwrap();
        let row = r["cards"].as_array().unwrap().iter()
            .find(|c| c["kind"] == "md").unwrap().clone();
        assert_eq!(row["m"], json!([1.1, 0.2, 0.3, 1.2]), "{row}");
        assert_eq!(row["crop"], json!([0.1, 0.2, 0.8, 0.9]), "{row}");
        assert_eq!(row["props"], json!({"k": "v"}), "{row}");
    }
}
