//! The MCP stdio half — JSON-RPC over stdin/stdout, one message per
//! line. initialize/ping/tools/list/tools/call, resources list+read+
//! subscribe (the push form of memex_watch over the bound bridge's
//! /agent/watch when this instance is a proxy).

use crate::auth::{self, Auth};
use crate::inspect::get_json;
use crate::state::Bridge;
use crate::tools;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::Write;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::Mutex;

/// Protocol versions this server speaks (agent-mcp.ts VERSIONS).
const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Memex is a live page app running in the user's window; these tools act inside it.
Start with memex_status: it says whether a window is attached and what your keycard (MEMEX_KEY) covers.
Read pages with memex_read (no navigation) or subscribe to nina:// resources; memex_watch long-polls the
same changes. Edits land live and undoable (memex_edit undo). memex_see snapshot shows you the page as
an image. memex_share mints links, sends a page to a circle and publishes a frozen snapshot. A key scoped
below `all` names the page in every call. Social acts (messages, friend requests, party, status) speak as
the user and need a key with scope all. memex_ui_find reads the page's semantic UI tree (the one screen
readers read); memex_ui_act does one action on one node by id, and refuses with user_intervened when you
send the if_user_seq you read and the person used the page since then. memex_tweak_list lists a code card's
tunable values (sizes with units, colours, eases, choices, words); memex_tweak_apply writes one as an exact
splice, live with done:false, and one gesture is one undo step; memex_tweak_final commits or reverts it.
memex_prof_query asks a profile trace one question (frames, hitches, top, jit, util, timeline) and answers
compact text, finding first; a trace cut by a crash reads to its last whole record; memex_prof_diff
compares a baseline trace with a candidate.";

const RESOURCES: &[(&str, &str, &str, &str)] = &[
    ("nina://pages", "pages", "Pages", "The workspace's pages (name, id, open)."),
    ("nina://focus", "focus", "Focus", "Where the user's hands are: open page, focused card, caret."),
    ("nina://peers", "peers", "Peers", "Everyone on the page with the user: cursors, focused cards, typing, bots."),
    ("nina://social", "social", "Friends", "Friends and their status, requests, party, chats with unread counts."),
    ("nina://trophies", "trophies", "Trophies", "The user's trophies and the leaderboards across their friends."),
    ("nina://game", "game", "Game", "The running game: frames, recent log, last error."),
];

const TEMPLATES: &[(&str, &str, &str, &str)] = &[
    ("nina://page/{name}", "page", "A page", "Its cards (kind, text, rect) and own source — read without opening it."),
    ("nina://chat/{thread}", "chat", "A chat", "A thread's messages, newest last."),
    ("nina://trophies/{who}", "their trophies", "Someone's trophies", "A person's claims and how each replays."),
];

/// The MCP session: bound bridge or stdio proxy for one.
pub struct Mcp {
    /// Serving :PORT ourselves (None = proxy to the bound bridge). A
    /// proxy publishes its own bridge here when a dead holder's port
    /// frees — agent-mcp.ts's tryBind promotion.
    bridge: Mutex<Option<Bridge>>,
    pub port: u16,
    pub started_unix_ms: u64,
    pub subscribed: Mutex<HashSet<String>>,
    /// Proxy-mode: notify subscriptions by following /agent/watch.
    pub following: std::sync::atomic::AtomicBool,
    /// The keycard gate this process serves with.
    pub auth: Auth,
    /// This agent's keycard (`$MEMEX_KEY`): every tool call runs under it.
    pub key: Option<String>,
    /// Coalesced dirty uris → the stdout writer task.
    notify_tx: tokio::sync::mpsc::UnboundedSender<Value>,
    notify_rx: Mutex<Option<tokio::sync::mpsc::UnboundedReceiver<Value>>>,
}

impl Mcp {
    pub fn new(bridge: Option<Bridge>, port: u16, auth: Auth, key: Option<String>) -> Self {
        let (notify_tx, notify_rx) = tokio::sync::mpsc::unbounded_channel();
        Mcp {
            auth,
            key: key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty()),
            bridge: Mutex::new(bridge),
            port,
            started_unix_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
            subscribed: Mutex::new(HashSet::new()),
            following: std::sync::atomic::AtomicBool::new(false),
            notify_tx,
            notify_rx: Mutex::new(Some(notify_rx)),
        }
    }

    pub async fn bridge(&self) -> Option<Bridge> {
        self.bridge.lock().await.clone()
    }

    /// A proxy's promotion: the port freed and we bound it.
    pub async fn set_bridge(&self, b: Bridge) {
        *self.bridge.lock().await = Some(b);
    }

    /// agent-mcp.ts's tryBind: a proxy takes :PORT when it frees. The
    /// bridge lock serializes attempts — two refused fetches see one
    /// promotion, and the second caller finds the bridge set.
    pub async fn try_promote(self: &Arc<Self>) -> bool {
        let mut guard = self.bridge.lock().await;
        if guard.is_some() {
            return true;
        }
        let Ok(listener) = tokio::net::TcpListener::bind(("127.0.0.1", self.port)).await else {
            return false;
        };
        let b = Bridge::new(self.port);
        *guard = Some(b.clone());
        drop(guard);
        eprintln!("[agent-mcp] :{} bound — promoted from proxy to bridge", self.port);
        let auth = self.auth.clone();
        tokio::spawn(async move {
            let _ = crate::serve(listener, b, auth).await;
        });
        true
    }
}

/// A tool result: plain data as JSON text, or `{__image:{data,mime},…}`
/// as image content.
pub fn tool_content(result: &Value) -> Value {
    if let Some(img) = result.get("__image") {
        let meta: serde_json::Map<String, Value> = result
            .as_object()
            .map(|m| m.iter().filter(|(k, _)| k.as_str() != "__image").map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        return json!([
            { "type": "image", "data": img.get("data"), "mimeType": img.get("mime") },
            { "type": "text", "text": serde_json::to_string_pretty(&Value::Object(meta)).unwrap_or_default() },
        ]);
    }
    json!([{ "type": "text", "text": serde_json::to_string_pretty(result).unwrap_or_default() }])
}

impl Mcp {
    /// Issue an op — locally against our bridge, or forwarded to the
    /// bound bridge's /agent/issue when we're a proxy. A refused conn
    /// means the holder died: take the port and serve the call, same
    /// as agent-mcp.ts's issueOp.
    // r[impl app.agent-mcp.keycard]
    pub async fn issue_op(self: &Arc<Self>, op: &str, args: Value, ms: Option<u64>) -> Result<Value, String> {
        if let Some(b) = self.bridge().await {
            return self.issue_bound(&b, op, args, ms).await;
        }
        let url = format!("http://127.0.0.1:{}/agent/issue", self.port);
        let (status, r) = match crate::inspect::req_json(
            "POST",
            &url,
            Some(&json!({"op": op, "args": args, "ms": ms})),
            ms.unwrap_or(90_000) + 5_000,
        )
        .await
        {
            Ok(pair) => pair,
            Err(e) => {
                // Refused or timed out — the bound bridge may be dead.
                if self.try_promote().await {
                    if let Some(b) = self.bridge().await {
                        return self.issue_bound(&b, op, args, ms).await;
                    }
                }
                return Err(e);
            }
        };
        if status == 404 {
            // The port is held by something without /agent/issue —
            // almost always a stale bridge predating the endpoint.
            let h = self.bridge_info().await;
            return Err(format!(
                ":{} is held by a stale bridge lacking /agent/issue ({}) — kill it so a current bridge can bind",
                self.port,
                Self::holder_line(h.as_ref())
            ));
        }
        if !(200..300).contains(&status) {
            // A keycard refusal is 401 or 403 with its reason in `error`.
            return Err(match r.get("error").and_then(Value::as_str) {
                Some(why) => why.to_string(),
                None => format!("bridge :{} HTTP {status}", self.port),
            });
        }
        match r.get("ok").and_then(Value::as_bool) {
            Some(true) => Ok(r.get("result").cloned().unwrap_or(Value::Null)),
            _ => Err(r.get("error").and_then(Value::as_str).unwrap_or("bridge refused").to_string()),
        }
    }

    /// Issue against our own bridge: the stdio half is a caller like any
    /// other, so its key passes the same gate the HTTP half serves.
    async fn issue_bound(&self, b: &Bridge, op: &str, mut args: Value, ms: Option<u64>) -> Result<Value, String> {
        let pass = self.auth.authorize(self.key.as_deref(), op, &args).map_err(|r| r.message)?;
        auth::stamp_args(&mut args, &pass);
        b.issue(op, args, ms).await
    }

    /// What `memex_status` says about the gate and this agent's key.
    fn key_report(&self) -> Value {
        match self.auth.verify(self.key.as_deref()) {
            Ok(pass) => json!({"auth": self.auth.mode(), "key": pass.stamp()}),
            Err(r) => json!({"auth": self.auth.mode(), "key": Value::Null, "refused": r.message}),
        }
    }

    /// The bound bridge's /agent/health, for holder lines and the
    /// proxy's connected check.
    pub async fn bridge_info(&self) -> Option<Value> {
        get_json(&format!("http://127.0.0.1:{}/agent/health", self.port), 5_000).await.ok()
    }

    pub fn holder_line(h: Option<&Value>) -> String {
        match h {
            Some(v) if v.get("pid").is_some() => format!(
                "pid {}{}{}",
                v["pid"],
                v.get("uptimeS").map(|u| format!(", up {u}s")).unwrap_or_default(),
                v.get("version").map(|v| format!(", v{v}")).unwrap_or_default(),
            ),
            Some(v) if v.get("ok").is_some() => {
                "an older agent-mcp (health predates pid reporting — no pid to kill by)".into()
            }
            _ => "an unknown process (not this bridge protocol)".into(),
        }
    }

    /// connected(): our bridge's app_live, or the bound bridge's
    /// health.connected as a proxy. A holder that stopped answering
    /// is a bind opening (agent-mcp.ts: connected() tryBinds).
    async fn connected(self: &Arc<Self>) -> bool {
        if let Some(b) = self.bridge().await {
            return b.app_live().await;
        }
        match self.bridge_info().await {
            Some(h) => h.get("connected").and_then(Value::as_bool).unwrap_or(false),
            None => self.try_promote().await && self.bridge().await.unwrap().app_live().await,
        }
    }

    /// Proxy-mode event follow: poll /agent/watch and feed resource
    /// notifications while anything is subscribed.
    async fn follow_events(self: &Arc<Self>) {
        if self.following.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let mut after: u64 = get_json(
            &format!("http://127.0.0.1:{}/agent/watch?after={}&ms=100", self.port, u64::MAX),
            5_000,
        )
        .await
        .ok()
        .and_then(|r| r.get("cursor").and_then(Value::as_u64))
        .unwrap_or(0);
        while !self.subscribed.lock().await.is_empty() {
            let url = format!("http://127.0.0.1:{}/agent/watch?after={after}&ms=30000", self.port);
            match get_json(&url, 35_000).await {
                Ok(r) => {
                    after = r.get("cursor").and_then(Value::as_u64).unwrap_or(after);
                    let events = r.get("events").and_then(Value::as_array).cloned().unwrap_or_default();
                    self.note_events(&events).await;
                }
                Err(_) => {
                    // The holder died — take the port and our own
                    // /agent/watch answers the next round.
                    self.try_promote().await;
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                }
            }
        }
        self.following.store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// App events → resource notifications, coalesced over 250 ms.
    async fn note_events(&self, list: &[Value]) {
        let mut list_changed = false;
        let mut dirty = Vec::new();
        {
            let sub = self.subscribed.lock().await;
            for e in list {
                if e.get("type").and_then(Value::as_str) == Some("pages")
                    || (e.get("type").and_then(Value::as_str) == Some("chat")
                        && e.get("fresh").and_then(Value::as_bool).unwrap_or(false))
                {
                    list_changed = true;
                }
                for u in uris_of(e) {
                    if sub.contains(&u) {
                        dirty.push(u);
                    }
                }
            }
        }
        for u in dirty {
            let _ = self.notify_tx.send(json!({
                "jsonrpc": "2.0",
                "method": "notifications/resources/updated",
                "params": {"uri": u},
            }));
        }
        if list_changed {
            let _ = self.notify_tx.send(json!({
                "jsonrpc": "2.0",
                "method": "notifications/resources/list_changed",
            }));
        }
    }
}

/// Resource URIs an app event touches (agent-mcp.ts urisOf).
fn uris_of(e: &Value) -> Vec<String> {
    let ty = e.get("type").and_then(Value::as_str).unwrap_or("");
    let page = e
        .get("page")
        .and_then(Value::as_str)
        .map(|p| format!("nina://page/{}", crate::http::percent_encode_path(p)));
    match ty {
        "edit" | "doc" => page.into_iter().collect(),
        "caret" | "focus" | "page" | "attach" => vec!["nina://focus".into()],
        "pages" => vec!["nina://pages".into()],
        "peers" => vec!["nina://peers".into()],
        "social" => vec!["nina://social".into()],
        "chat" => {
            let mut v = vec!["nina://social".into()];
            if let Some(t) = e.get("thread").and_then(Value::as_str) {
                v.push(format!("nina://chat/{t}"));
            }
            v
        }
        "trophies" => {
            let mut v = vec!["nina://trophies".into()];
            if let Some(p) = e.get("person").and_then(Value::as_str) {
                v.push(format!("nina://trophies/{p}"));
            }
            v
        }
        "game" => vec!["nina://game".into()],
        _ => vec![],
    }
}

/// The stdio JSON-RPC loop.
pub async fn run(mcp: Arc<Mcp>) {
    // Notifications coalesce here and flush to stdout on a 250 ms beat
    // (agent-mcp.ts's noteTimer).
    if let Some(mut notify_rx) = mcp.notify_rx.lock().await.take() {
        tokio::spawn(async move {
            let out = std::io::stdout();
            while let Some(m) = notify_rx.recv().await {
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                let mut batch = vec![m];
                while let Ok(m) = notify_rx.try_recv() {
                    batch.push(m);
                }
                let mut w = out.lock();
                for m in batch {
                    let _ = writeln!(w, "{}", serde_json::to_string(&m).unwrap_or_default());
                }
                let _ = w.flush();
            }
        });
    }

    // Bound mode: subscriptions push off our own event ring — the
    // bound half of agent-mcp.ts's postEvents → noteEvents, which the
    // proxy follow doesn't cover when we serve :PORT ourselves.
    if let Some(b) = mcp.bridge().await {
        let m = mcp.clone();
        tokio::spawn(async move {
            let mut after = b.ev_cursor();
            loop {
                let r = b.watch(after, 30_000, None, None).await;
                after = r.get("cursor").and_then(Value::as_u64).unwrap_or(after);
                let mut events = r.get("events").and_then(Value::as_array).cloned().unwrap_or_default();
                // A notification says which page changed: only for pages
                // this agent's key can read.
                match m.auth.verify(m.key.as_deref()) {
                    Ok(pass) => events.retain(|e| pass.sees_event(e)),
                    Err(_) => events.clear(),
                }
                if !events.is_empty() {
                    m.note_events(&events).await;
                }
            }
        });
    }

    let stdin = tokio::io::stdin();
    let mut lines = BufReader::new(stdin).lines();
    let out = std::io::stdout();
    let send = |msg: &Value| {
        let mut w = out.lock();
        let _ = writeln!(w, "{}", serde_json::to_string(msg).unwrap_or_default());
        let _ = w.flush();
    };

    while let Ok(Some(line)) = lines.next_line().await {
        if line.trim().is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let Some(id) = msg.get("id").cloned() else { continue };
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("").to_string();
        let params = msg.get("params").cloned().unwrap_or(json!({}));
        let reply = |result: Value| send(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
        let fail = |message: String| send(&json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000, "message": message}}));
        match method.as_str() {
            "initialize" => {
                let want = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
                reply(json!({
                    "protocolVersion": if VERSIONS.contains(&want) { want } else { VERSIONS[1] },
                    "capabilities": { "tools": {}, "resources": { "subscribe": true, "listChanged": true } },
                    "serverInfo": { "name": "memex", "title": "Memex", "version": crate::VERSION },
                    "instructions": INSTRUCTIONS,
                }));
            }
            "ping" => reply(json!({})),
            "tools/list" => reply(json!({"tools": tools::tools()})),
            "resources/list" => {
                let mut list: Vec<Value> = RESOURCES
                    .iter()
                    .map(|(uri, name, title, description)| json!({
                        "uri": uri, "name": name, "title": title,
                        "description": description, "mimeType": "application/json",
                    }))
                    .collect();
                if mcp.connected().await {
                    if let Ok(Value::Array(extra)) = mcp.issue_op("resources", json!({}), Some(8_000)).await {
                        list.extend(extra);
                    }
                }
                reply(json!({"resources": list}));
            }
            "resources/templates/list" => {
                reply(json!({"resourceTemplates": TEMPLATES.iter().map(|(t, name, title, d)| json!({
                    "uriTemplate": t, "name": name, "title": title,
                    "description": d, "mimeType": "application/json",
                })).collect::<Vec<_>>()}));
            }
            "resources/read" => {
                let uri = params.get("uri").and_then(Value::as_str).unwrap_or("").to_string();
                match mcp.issue_op("resource", json!({"uri": uri}), None).await {
                    Ok(r) => reply(json!({"contents": [{
                        "uri": uri,
                        "mimeType": r.get("mimeType").cloned().unwrap_or(json!("application/json")),
                        "text": r.get("text").cloned().unwrap_or(Value::Null),
                    }]})),
                    Err(e) => fail(e),
                }
            }
            "resources/subscribe" => {
                let uri = params.get("uri").and_then(Value::as_str).unwrap_or("").to_string();
                mcp.subscribed.lock().await.insert(uri);
                if mcp.bridge().await.is_none() {
                    let m = mcp.clone();
                    tokio::spawn(async move { m.follow_events().await });
                }
                reply(json!({}));
            }
            "resources/unsubscribe" => {
                let uri = params.get("uri").and_then(Value::as_str).unwrap_or("").to_string();
                mcp.subscribed.lock().await.remove(&uri);
                reply(json!({}));
            }
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                match tool_call(&mcp, &name, &args).await {
                    Ok(content) => reply(json!({"content": content})),
                    Err(e) => fail(e),
                }
            }
            other => {
                send(&json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("method not found: {other}")}}));
            }
        }
    }
}

async fn tool_call(mcp: &Arc<Mcp>, name: &str, args: &Value) -> Result<Value, String> {
    if tools::is_code_tool(name) {
        // The code graph reads the repository, not the app. A bound
        // bridge still asks for a live key; a proxy has no gate of its own.
        if mcp.bridge().await.is_some() {
            mcp.auth.verify(mcp.key.as_deref()).map_err(|r| r.message)?;
        }
        if let Some(res) = crate::code_graph::maybe_call(name, args).await {
            return res.map(|v| tool_content(&v));
        }
    }
    if name == "memex_status" {
        // Disconnected is an answer, not a wait; only issue the
        // app-side status when a tab is actually live. A proxy reports
        // the bound bridge's pid/uptime so a stale holder is killable.
        let live = mcp.connected().await;
        let (sess, bridge) = match mcp.bridge().await {
            Some(b) => {
                let h = b.health(mcp.port, crate::VERSION).await;
                (h.get("session").cloned().unwrap_or(Value::Null), h)
            }
            None => match mcp.bridge_info().await {
                Some(h) => (h.get("session").cloned().unwrap_or(Value::Null), h),
                None => (Value::Null, json!("unreachable")),
            },
        };
        // The page list is cut to a count and the first names: on a dev
        // tab the whole list was 112 KB, the first thing an agent read.
        let app = if live {
            mcp.issue_op("status", args.clone(), Some(8_000))
                .await
                .map(tools::status_for_mcp)
                .unwrap_or_else(|e| json!({"error": e}))
        } else {
            Value::Null
        };
        return Ok(tool_content(&json!({
            "connected": live,
            "session": if live { sess } else { Value::Null },
            "proxy": mcp.bridge().await.is_none(),
            "bridge": bridge,
            "keycard": mcp.key_report(),
            "app": app,
        })));
    }
    if name == "memex_watch" {
        let after = args.get("after").and_then(Value::as_u64).unwrap_or(0);
        let ms = args
            .get("timeout_ms")
            .and_then(Value::as_u64)
            .unwrap_or(30_000)
            .clamp(100, 60_000);
        let kinds = args
            .get("kinds")
            .and_then(Value::as_str)
            .map(|k| k.split(',').filter(|s| !s.is_empty()).map(str::to_string).collect::<Vec<_>>());
        let card = args
            .get("card")
            .or_else(|| args.get("cell"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let data = match mcp.bridge().await {
            Some(b) => {
                let pass = mcp.auth.verify(mcp.key.as_deref()).map_err(|r| r.message)?;
                let mut r = b.watch(after, ms, kinds, card).await;
                if let Some(evs) = r.get_mut("events").and_then(Value::as_array_mut) {
                    evs.retain(|e| pass.sees_event(e));
                }
                r
            }
            None => {
                let mut url = format!("http://127.0.0.1:{}/agent/watch?after={after}&ms={ms}", mcp.port);
                if let Some(k) = &kinds {
                    url.push_str(&format!("&kinds={}", k.join(",")));
                }
                if let Some(c) = &card {
                    url.push_str(&format!("&card={}", crate::http::percent_encode_path(c)));
                }
                match crate::inspect::req_json("GET", &url, None, ms + 5_000).await {
                    Ok((st, v)) if (200..300).contains(&st) => v,
                    Ok((st, _)) => {
                        let h = mcp.bridge_info().await;
                        json!({"cursor": after, "events": [], "error": format!("bridge :{} HTTP {st} ({}) — stale holder?", mcp.port, Mcp::holder_line(h.as_ref()))})
                    }
                    Err(e) => {
                        if mcp.try_promote().await {
                            if let Some(b) = mcp.bridge().await {
                                let pass = mcp.auth.verify(mcp.key.as_deref()).map_err(|r| r.message)?;
                                let mut r = b.watch(after, ms, kinds, card).await;
                                if let Some(evs) = r.get_mut("events").and_then(Value::as_array_mut) {
                                    evs.retain(|e| pass.sees_event(e));
                                }
                                return Ok(tool_content(&r));
                            }
                        }
                        json!({"cursor": after, "events": [], "error": format!("bridge :{} {e} — stale holder?", mcp.port)})
                    }
                }
            }
        };
        return Ok(tool_content(&data));
    }
    if name == "memex_act" {
        return act(mcp, args).await.map(|v| tool_content(&v));
    }
    let (op, op_args) = tools::route(name, args)?;
    let result = mcp.issue_op(&op, op_args, None).await?;
    // A `user_intervened` refusal keeps its shape and gains the next step.
    // r[impl a11y.tree.if-user-seq]
    let result = if crate::ui::is_ui_tool(name) {
        crate::ui::shape(name, result)
    } else if crate::tweak::is_tweak_tool(name) {
        // r[impl tweak.if-user-seq]
        crate::tweak::shape(name, result)
    } else if crate::prof::is_prof_tool(name) {
        // r[impl prof.agent-tools]
        crate::prof::shape(name, result)
    } else {
        result
    };
    Ok(tool_content(&result))
}

/// `memex_act`: one change, then the page's check report, so a single
/// call edits and verifies. `set` reads the page, rewrites the one line
/// that binds the name, and writes that card back.
async fn act(mcp: &Arc<Mcp>, a: &Value) -> Result<Value, String> {
    let op = a.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    let page = a
        .get("page")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .ok_or("memex_act: name the page: page: \"name\"")?
        .to_string();
    let (first, first_args) = tools::route("memex_act", a)?;
    let done = if op == "set" {
        let read = mcp.issue_op(&first, first_args, None).await?;
        let value = match a.get("value") {
            Some(Value::String(s)) => s.clone(),
            Some(v) if !v.is_null() => v.to_string(),
            _ => String::new(),
        };
        let name = a.get("name").and_then(Value::as_str).unwrap_or("");
        let (card, text) = tools::set_binding(&read, name, &value)?;
        mcp.issue_op("write", json!({"page": page, "card": card, "text": text}), None).await?
    } else {
        mcp.issue_op(&first, first_args, None).await?
    };
    if op == "check" {
        return Ok(done);
    }
    let check = mcp
        .issue_op("check", json!({"page": page}), None)
        .await
        .unwrap_or_else(|e| json!({"error": e}));
    Ok(json!({"ok": true, "op": op, "page": page, "result": done, "check": check}))
}
