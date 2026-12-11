//! The MCP tool table and `route()` — grouped tools whose `op` maps
//! onto the app's granular ops. Ported verbatim from agent-mcp.ts;
//! old one-op-per-tool names keep answering through LEGACY.

use serde_json::{json, Value};

/// `nina_run`'s sub-ops: each is the app op of the same name.
const RUN_OPS: &[&str] = &["check", "checksrc", "live", "env", "source", "eval", "hash", "typeset"];

// Each grouped tool's `op` values. The schema's enum and `route()`'s
// check read the same list, so a value the schema offers always routes
// (nina_self once listed claim and keycard, and route refused both).
const EDIT_OPS: &[&str] = &["write", "splice", "insert", "rekind", "delete", "undo", "redo", "move", "batch", "theme"];
const PROMPT_OPS: &[&str] = &["reply", "fail", "read"];
const NAV_OPS: &[&str] = &["goto", "view", "atlas"];
const SEE_OPS: &[&str] = &["snapshot", "read_ink", "record_start", "record_stop"];
const GAME_OPS: &[&str] = &["start", "stop", "state", "press", "hold", "click"];
const SHARE_OPS: &[&str] = &["members", "share", "unshare", "public", "link", "publish"];
const PEOPLE_OPS: &[&str] = &[
    "list", "add", "accept", "decline", "remove", "favorite", "unfavorite", "block", "unblock", "report", "presence",
];
const CHAT_OPS: &[&str] = &["read", "send"];
const PARTY_OPS: &[&str] = &["start", "invite", "call", "join", "leave", "kick", "invite_here", "ask", "join_page"];
const SELF_OPS: &[&str] = &["status", "become", "claim", "keycard"];

/// How many page names `nina_status` lists. A dev tab holds about 2,000
/// pages, and the whole list was 112 KB (about 30k tokens) before an
/// agent did anything. `nina_read` with `uri: "nina://pages"` lists all.
pub const STATUS_PAGES: usize = 20;

pub fn tools() -> Value {
    json!([
        {
            "name": "run",
            "description": "Run Mimas source in the app's persistent agent REPL — computing, not editing. Inside it, `ws::call` dispatches an app op {op, args} under this body's session, so `run` is the one command surface for everything the grouped tools below do. The nina_* tools are the transition surface; old one-op tool names still answer until callers migrate.",
            "inputSchema": { "type": "object", "required": ["src"], "properties": {
                "src": str("Mimas source to evaluate"),
            }},
        },
        {
            "name": "nina_status",
            "description": "Bridge + app health: whether a live Nina tab is attached, the open page, mode, who the agent is acting as, and the workspace's pages: `pageCount` and the first 20 names in `pages` (`nina_read` with uri nina://pages lists them all). Call first — everything else needs a connected app (open http://localhost:5173/?agent=4311).",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "nina_read",
            "description": "Read a page — its cards in spatial order ({index,id,kind,text,x,y,w,h}) plus its own source — WITHOUT opening it (default: the open page). Or pass `uri` to read any nina:// resource (nina://pages, nina://focus, nina://peers, nina://social, nina://chat/{thread}, nina://trophies, nina://game). Clients with resource support can subscribe to the same URIs instead of polling.",
            "inputSchema": { "type": "object", "properties": {
                "page": str("page name, or name@hash for a pinned blob"),
                "uri": str("a nina:// resource uri"),
            }},
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "nina_edit",
            "description": "Edit a page — live document edits the user sees land (undoable, persisted, synced). Pass `page`, the page's name as the goto receipt gives it: every op but undo, redo and a theme read needs it, a call without it is refused, and a page that is not open opens first. `op`: write (replace `card`'s text; optional `kind`) | splice (insert `text` at `pos`, deleting `del` — type ahead of the user without moving their caret) | insert (new card of `kind` with `text`, below `after` or at x/y — reports `clamped` when the position hit the page bound) | move (reposition `card` to `x`/`y`, optional `w`/`h` — how you un-stick overlapping cards) | rekind (`card` → `kind`) | delete (`card`) | undo | redo | batch (`ops`: [{op, card, …}] of write/splice/insert/move/rekind/delete/prop, applied as one step with one flow pass after — lay out several cards with one batch of moves, since each single move settles on its own and the flow pushes overlapping half-done states apart) | theme (the page's own theme: `theme` light|dark for every reader, reader to follow each reader's choice; no `theme` reads it — the dark theme turns ink's lightness over, a picture that paints its own ground keeps its colours).",
            "inputSchema": {
                "type": "object", "required": ["op"],
                "properties": {
                    "op": { "type": "string", "enum": EDIT_OPS },
                    "page": page_ref(),
                    "card": card_ref(),
                    "text": str(Value::Null),
                    "kind": str("code|prose|data|chart|widget|container|…"),
                    "pos": num("splice: offset in the stored text"),
                    "del": num("splice: chars to delete after pos"),
                    "after": card_ref(),
                    "x": num(Value::Null), "y": num(Value::Null),
                    "w": num("move: card width"), "h": num("move: card height"),
                    "theme": { "type": "string", "enum": ["light", "dark", "reader"], "description": "theme: the page's own theme" },
                    "ops": { "type": "array", "items": { "type": "object" }, "description": "batch: the page writes, each {op, …} as its own call would take" },
                },
            },
        },
        {
            "name": "nina_prompt",
            "description": "Close a `prompt` card that woke a BB thread. Pass `page`, the page that holds the card: reply and fail are refused without it. `op`: reply (append a **Q:**/answer turn under ## reply, set status done — pass the wake's `card` id and your `text` answer; optional `ask` overrides the Q body) | fail (status failed; `text` is why) | read (parse thread/status/body/reply). Prefer this over hand-editing the card with nina_edit.",
            "inputSchema": {
                "type": "object", "required": ["op", "card"],
                "properties": {
                    "op": { "type": "string", "enum": PROMPT_OPS },
                    "page": page_ref(),
                    "card": card_ref(),
                    "text": str("reply answer, or fail reason"),
                    "ask": str("optional Q text; default is the card body"),
                },
            },
        },
        {
            "name": "nina_run",
            "description": "Run or inspect Mimas. `op` (old name `what`, still accepted): check (compile the open page + run its checks — the in-app ▶) | checksrc (checks on arbitrary `src`, `use` lines resolving against this workspace; `name` names the pseudo-page) | live (the page's live fns: scenes, prints, errors) | env (top-level bindings) | source (the assembled program) | eval (`src` in a persistent agent REPL — computing, not editing) | hash (BLAKE3 of `text`) | typeset (`markup` through Typst at width `w`).",
            "inputSchema": {
                "type": "object", "required": ["op"],
                "properties": {
                    "op": { "type": "string", "enum": RUN_OPS },
                    "what": { "type": "string", "enum": RUN_OPS, "description": "old name for `op`" },
                    "src": str(Value::Null), "name": str(Value::Null), "text": str(Value::Null),
                    "markup": str(Value::Null), "w": num(Value::Null),
                },
            },
        },
        {
            "name": "nina_export",
            "description": "Export a page: its whole Loro document (history included) as base64 `loro`, its byte count, and its own source `own`. `page` defaults to the open page. This is how a page authored in the app reaches the repo: decode `loro` into a .loro asset.",
            "inputSchema": { "type": "object", "properties": {
                "page": str("page name (default: the open page)"),
            }},
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "nina_nav",
            "description": "Move around. `op`: goto (open page `name`; strict — `create: true` to make one) | view (camera to plane point x,y and zoom z) | atlas (lay out the workspace's [[link]] graph as a navigable `atlas` page).",
            "inputSchema": {
                "type": "object", "required": ["op"],
                "properties": {
                    "op": { "type": "string", "enum": NAV_OPS },
                    "name": str(Value::Null), "create": bool_(Value::Null),
                    "x": num(Value::Null), "y": num(Value::Null), "z": num(Value::Null),
                },
            },
        },
        {
            "name": "nina_see",
            "description": "Look. `op`: snapshot (an image: `target` page — the open page or `page`, its cards, typeset prose, code, images, ink, live drawing and the pictures its values draw — beside their `let` and in `#fig` holes, named in the receipt's `pictures`; the whole page fit-scaled, or a `view` rect at full scale — or game (the running game's canvas) or world (a 3D world card)) | read_ink (handwriting OCR over the page's ink; positioned text clusters, no card needed; `view` limits the plane rect) | record_start (screen-record `target` game|world|page into an mp4) | record_stop (finalize into a `video` card; `caption`, `loop`, `download`). For record_start and record_stop pass `page`, the page the recording belongs to: they are refused without it.",
            "inputSchema": {
                "type": "object", "required": ["op"],
                "properties": {
                    "op": { "type": "string", "enum": SEE_OPS },
                    "target": { "type": "string", "enum": ["page", "game", "world"] },
                    "page": str("snapshot: another page by name, not opened. record_start/record_stop: the page the recording belongs to (required; the tab opens it)"),
                    "view": {
                        "type": "object",
                        "description": "snapshot: bake only this rect `{x0,y0,x1,y1}` at full scale; read_ink: read only ink touching the rect; without it the whole page",
                        "properties": { "x0": num(Value::Null), "y0": num(Value::Null), "x1": num(Value::Null), "y1": num(Value::Null) },
                        "required": ["x0", "y0", "x1", "y1"],
                    },
                    "caption": str(Value::Null), "loop": bool_(Value::Null), "download": bool_(Value::Null),
                },
            },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "nina_draw",
            "description": "Ink on a page — real strokes in the page's ink layer (undoable, synced). Pass `page`, the page's name: a call without it is refused, and a page that is not open opens first. `strokes` is a list of polylines, each a list of [x, y] page-plane points; `color` '#rrggbb', `size` a brush unit (a pen line is ≈0.05, the sane range 0.005..0.7 — a size outside refuses), `erase` to rub out instead.",
            "inputSchema": {
                "type": "object", "required": ["page", "strokes"],
                "properties": {
                    "page": page_ref(),
                    "strokes": { "type": "array", "items": { "type": "array", "items": { "type": "array", "items": { "type": "number" } } } },
                    "color": str(Value::Null), "size": num(Value::Null), "erase": bool_(Value::Null),
                },
            },
        },
        {
            "name": "nina_game",
            "description": "Play the open page's game. `op`: start | stop | state (running?, frames, recent log — sfx, unlocks — last error) | press (`keys` down then up after `ms`, default 120) | hold (`keys` down for `ms`) | click (game coords x,y). Unlocks the game makes (game::achieve) become the user's trophies like any live play.",
            "inputSchema": {
                "type": "object", "required": ["op"],
                "properties": {
                    "op": { "type": "string", "enum": GAME_OPS },
                    "keys": { "type": "array", "items": { "type": "string" }, "description": "key names as the game sees them: 'w', 'arrowup', ' '" },
                    "ms": num(Value::Null), "x": num(Value::Null), "y": num(Value::Null),
                },
            },
        },
        {
            "name": "nina_world",
            "description": "Drive a mounted `world` card (the page's room — three.js + rapier). `action`: state | spawn {kind: ball|box|blob, x,y,z} | poke {x,y,z} | tp {x,y,z} | look {yaw,pitch} | grab {id?} | release | reset | pen {x,y} / penTo {x,y} / penUp (ink on the sheet wall). `card` picks an instance. The real world (every page has a spot on Earth, `#/@lat,lon`): open {lat,lon,alt?,yaw?,page?,visit?} | where | go {lat,lon,alt?} | look {yaw,pitch} | place {page, lat?,lon?,alt?,yaw?,pitch?,roll?,w?,mount?} | commit | cancel | drive | find {q} | goto {q} | anchor | building | edit {what: select|height|delete|colour|add|revert|done, h?} | pose {what: handles|carry|mode|handle, mode?: move|turn|size|local, axis?} | leave.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": str(Value::Null), "kind": str(Value::Null), "id": str(Value::Null),
                    "x": num(Value::Null), "y": num(Value::Null), "z": num(Value::Null),
                    "yaw": num(Value::Null), "pitch": num(Value::Null), "card": str(Value::Null),
                    "lat": num(Value::Null), "lon": num(Value::Null), "alt": num(Value::Null),
                    "roll": num(Value::Null), "w": num(Value::Null), "mount": str(Value::Null),
                    "page": str(Value::Null), "q": str(Value::Null),
                    "visit": str("a page name: open the world in front of its poster"),
                    "what": str(Value::Null), "h": num(Value::Null),
                    "exact": { "type": "boolean" }, "mode": str(Value::Null), "axis": str(Value::Null),
                },
            },
        },
        {
            "name": "nina_share",
            "description": "Who can use the open page. `op`: members (the roster) | share (`who` at `role` read|write|admin — lands in their inbox) | unshare (`principal` from members) | public (`access` none|read|write — anyone) | link (a bearer link at `role` read|write) | publish (`name` — the page under the user's handle, e.g. @alice/garden; `on:false` unpublishes). Changing access asks the user first.",
            "inputSchema": {
                "type": "object", "required": ["op"],
                "properties": {
                    "op": { "type": "string", "enum": SHARE_OPS },
                    "who": who(), "role": str(Value::Null), "principal": str(Value::Null),
                    "access": str(Value::Null), "name": str(Value::Null), "on": bool_(Value::Null),
                },
            },
        },
        {
            "name": "nina_people",
            "description": "The user's friends. `op`: list (who they are, friends — online first, status, the page/party they're in — requests, recent players) | add (send a request) | accept | decline | remove | favorite | unfavorite | block | unblock | report (`why`) | presence (what friends see: `shown` online|away|busy|invisible, `msg`, `lfg`). Anything another person sees asks the user first.",
            "inputSchema": {
                "type": "object", "required": ["op"],
                "properties": {
                    "op": { "type": "string", "enum": PEOPLE_OPS },
                    "who": who(), "why": str(Value::Null),
                    "shown": str(Value::Null), "msg": str(Value::Null), "lfg": str(Value::Null),
                },
            },
        },
        {
            "name": "nina_chat",
            "description": "Chats — direct, group, party. `op`: read (the direct chat `with` a person, or a `thread`; newest last, `limit` default 30, `markRead` to clear unread) | send (`text` to `with` a friend — made on first use — or a `thread`; asks the user first).",
            "inputSchema": {
                "type": "object", "required": ["op"],
                "properties": {
                    "op": { "type": "string", "enum": CHAT_OPS },
                    "with": who(), "thread": str("thread roster id (nina_people list / nina://social)"),
                    "text": str(Value::Null), "limit": num(Value::Null), "markRead": bool_(Value::Null),
                },
            },
        },
        {
            "name": "nina_party",
            "description": "Together. `op`: start (a party — voice with friends that follows the user between pages — optionally with `who`) | invite `who` | call `who` (rings them) | join `roster` | leave | kick `who` | invite_here (`who` to the open page) | ask (to be let into the page `who` is on) | join_page (open the page `who` is on). Starting or joining turns on the user's mic — asks first.",
            "inputSchema": {
                "type": "object", "required": ["op"],
                "properties": {
                    "op": { "type": "string", "enum": PARTY_OPS },
                    "who": who(), "roster": str(Value::Null),
                },
            },
        },
        {
            "name": "nina_trophies",
            "description": "Trophies — achievements and scores games post (game::achieve/score), each proven by replaying the player's inputs against the game's code. `who`'s claims (default the user) and the boards across the user and their friends; `verify: true` replays unchecked claims and reports ok · official/modded, or why not.",
            "inputSchema": { "type": "object", "properties": { "who": who(), "verify": bool_(Value::Null) } },
        },
        {
            "name": "nina_self",
            "description": "Who the agent is. `op`: status (the person this tab is — the user's own, or the agent's) | become (make this tab the agent's OWN person: `name`, optional `handle` — for a dedicated agent tab, e.g. a second browser profile on its own ?agent=PORT; its edits are then signed by its own device, friends see it as a bot, and acting as itself needs no prompts). Refused on a tab that's already a person. | claim (take `handle` for the tab's person — the @name chat and publish resolve by) | keycard (the keycard hex for the tab's OWN person only — escrow it on disk; refuses on the user's person).",
            "inputSchema": {
                "type": "object", "required": ["op"],
                "properties": {
                    "op": { "type": "string", "enum": SELF_OPS },
                    "name": str(Value::Null), "handle": str(Value::Null),
                },
            },
        },
        {
            "name": "nina_watch",
            "description": "Long-poll the app's live event feed — user keystrokes ({type:'edit', card, text, caret}), caret moves, focus, page nav, peers, social (requests, messages, invites, rings), doc (remote edits), game. Blocks until events arrive or timeout_ms (default 30s, max 60s); pass the last `n` back as `after`. Filter: `kinds` (csv), `card`. Clients with resource subscriptions get the same changes as notifications.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "after": num("resume cursor — the last event `n` you saw"),
                    "timeout_ms": num(Value::Null),
                    "kinds": str("csv — edit,caret,focus,page,peers,social,chat,doc,pages,trophies,game"),
                    "card": str(Value::Null),
                },
            },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "nina_code_search",
            "description": "3-way hybrid search (Exact/Prefix + FTS5 BM25 + Vector Space Cosine + Graph Centrality RRF) over the repository (Rust, Mimas, .memex, TS/JS/Svelte, Spec). Returns compact source-grounded slices (path:line, signature, vector_score, callers/callees, linked spec rules, tsgen links) without needing a live browser tab.",
            "inputSchema": {
                "type": "object",
                "required": ["query"],
                "properties": {
                    "query": str("search query (symbol name, concept, path, or spec rule)"),
                    "lang": str("optional language filter: rust|mimas|lit|ts|js|svelte|typst"),
                    "subsystem": str("optional subsystem filter, e.g. host/eval, web/src, mimas/vm"),
                    "limit": num("max hits (default 10, max 30)"),
                },
            },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "nina_code_affected",
            "description": "Multi-hop cross-language reverse blast radius for a symbol, file path, or spec rule. Traces Rust/Mimas -> tsgen -> TS/Svelte -> tests/e2e and tracey spec rules.",
            "inputSchema": {
                "type": "object",
                "required": ["target"],
                "properties": {
                    "target": str("symbol name, repo-relative file path (or suffix), or spec rule id"),
                    "depth": num("max traversal hops (default 3, max 6)"),
                },
            },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "nina_code_map",
            "description": "Repository architecture rollup: subsystems (files, LOC, symbols, language mix), quarantined corpus counts, cross-language boundaries, top blast-radius hubs, inter-subsystem links, and direct + transitive spec coverage.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "subsystem": str("optional subsystem to drill into, e.g. host/eval, web/memex, mimas/vm"),
                },
            },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "nina_code_dupes",
            "description": "Vector-space near-duplicate file mining (same or cross-language, excluding known tsgen pairs and quarantined py1000 corpus) plus the structured refactor manifest (TS shims and repeated Mimas extern stubs).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "min_sim": num("minimum lexical cosine similarity 0.5-0.99 (default 0.80)"),
                    "cross_lang": bool_("if true, return only cross-language overlaps (e.g. mimas vs ts)"),
                    "limit": num("max duplicate pairs (default 20, max 50)"),
                },
            },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "nina_code_drift",
            "description": "Detect subsystem drift outliers in vector space (files closer to another subsystem centroid than their own) and propose internal module splits for god files.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": num("max drift outliers (default 15, max 40)"),
                    "god_loc": num("minimum LOC threshold for god-file split proposals (default 2500)"),
                },
            },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "nina_code_suggest_spec",
            "description": "Find uncovered #r(...) spec rules (respecting transitive spec_refines coverage) and propose nearest-neighbor r[impl] and r[verify] candidate files in vector space.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "chapter": str("optional spec chapter or rule-id prefix, e.g. grades, sync, offline"),
                    "limit": num("max uncovered rules to return (default 15, max 40)"),
                },
            },
            "annotations": { "readOnlyHint": true },
        },
    ])
}

fn str(d: impl Into<Value>) -> Value {
    let d = d.into();
    if d.is_null() {
        json!({ "type": "string" })
    } else {
        json!({ "type": "string", "description": d })
    }
}
fn num(d: impl Into<Value>) -> Value {
    let d = d.into();
    if d.is_null() {
        json!({ "type": "number" })
    } else {
        json!({ "type": "number", "description": d })
    }
}
fn bool_(d: impl Into<Value>) -> Value {
    let d = d.into();
    if d.is_null() {
        json!({ "type": "boolean" })
    } else {
        json!({ "type": "boolean", "description": d })
    }
}
fn card_ref() -> Value {
    json!({ "type": ["number", "string"], "description": "card index (from nina_read) or id" })
}
/// The `page` a write names. The app refuses a write without one
/// (agentops.ts `WRITE_RECEIPT_OPS`), so every tool that routes to a
/// write lists it; `every_write_tool_lists_page` holds them to that.
// r[impl sync.explicit-page]
fn page_ref() -> Value {
    json!({ "type": "string", "description": "the page to change, by name, e.g. \"@owner/name\" or the `page` a goto receipt gives. Required for a write: the app refuses one without it, and opens the page first when it is not open" })
}
fn who() -> Value {
    json!({ "type": "string", "description": "@handle, a friend's label, or a person id" })
}

/// Name the app op's sub-op. The app reads it from `op` and folds the
/// alias `action` into `op` only when `op` is absent (opargs.ts), so the
/// tool's own op name must not stay behind in `op`.
// r[impl app.agent-args]
fn sub_op(a: &mut Value, sub: &str) {
    a["op"] = json!(sub);
    if let Some(o) = a.as_object_mut() {
        o.remove("action");
    }
}

/// The app's `status` answer as `nina_status` shows it: `pages` keeps the
/// first STATUS_PAGES names, `pageCount` counts all of them, and
/// `pagesMore` says where the rest are. `pages` stays a list of names,
/// so a caller that reads it still works. The app's own `status` op is
/// unchanged: `/agent/issue` and `ws::call` callers get every name.
pub fn status_for_mcp(mut app: Value) -> Value {
    let Some(names) = app.get("pages").and_then(Value::as_array).cloned() else {
        return app;
    };
    let n = names.len();
    app["pageCount"] = json!(n);
    if n > STATUS_PAGES {
        app["pages"] = Value::Array(names[..STATUS_PAGES].to_vec());
        app["pagesMore"] = json!(format!(
            "{} more: nina_read {{\"uri\": \"nina://pages\"}} lists every page",
            n - STATUS_PAGES
        ));
    }
    app
}

/// The pre-grouping one-op-per-tool names.
const LEGACY: &[&str] = &[
    "pages", "source", "peek", "check", "checksrc", "hash", "live", "env", "eval", "write", "insert",
    "rekind", "delete", "move", "goto", "typeset", "view", "atlas", "splice", "focus", "peers", "record",
    "social", "messages", "send", "friend", "invite", "presence", "note", "inbox", "ack",
    "strokes", "delete_strokes", "export",
];

/// A grouped tool call → the app op (and args) that runs it.
pub fn route(name: &str, a: &Value) -> Result<(String, Value), String> {
    // `cell` was the card param's name, old agents still send it.
    let mut a = a.clone();
    if a.get("card").is_none() {
        if let Some(c) = a.get("cell").cloned() {
            a["card"] = c;
        }
    }
    let op = a.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    let pick = |ops: &[&str], what: &str| -> Result<(), String> {
        if ops.contains(&op.as_str()) {
            Ok(())
        } else {
            Err(format!("{name} op: {} (got {}) — {what}", ops.join("|"), json!(op)))
        }
    };
    let s = |k: &str| a.get(k).and_then(Value::as_str).map(str::to_string);
    match name {
        "run" => Ok(("eval".into(), json!({"src": a.get("src").cloned().unwrap_or(Value::Null)}))),
        "nina_read" => Ok(if a.get("uri").is_some() {
            ("resource".into(), json!({"uri": a["uri"], "data": true}))
        } else {
            ("readpage".into(), json!({"page": a.get("page").cloned().unwrap_or(Value::Null)}))
        }),
        "nina_edit" => {
            pick(EDIT_OPS, "what to change")?;
            Ok((op, a))
        }
        "nina_prompt" => {
            pick(PROMPT_OPS, "prompt card")?;
            Ok(("prompt".into(), a))
        }
        "nina_run" => {
            // r[impl app.agent-args]: a sub-op argument is `op`, like
            // every other grouped tool; `what` was this tool's own name
            // for it and stays an alias (app.agent-alias), `op` first.
            let w = s("op").filter(|o| !o.is_empty()).or_else(|| s("what")).unwrap_or_default();
            if !RUN_OPS.contains(&w.as_str()) {
                return Err(format!("nina_run op: {} (got {})", RUN_OPS.join("|"), json!(w)));
            }
            if let Some(o) = a.as_object_mut() {
                o.remove("op");
                o.remove("what");
            }
            Ok((w, a))
        }
        // r[impl app.agent-mcp.export]
        "nina_export" => Ok(("export".into(), json!({"page": a.get("page").cloned().unwrap_or(Value::Null)}))),
        "nina_nav" => {
            pick(NAV_OPS, "where to go")?;
            Ok((op, a))
        }
        "nina_see" => {
            pick(SEE_OPS, "what to look at")?;
            Ok(if op == "snapshot" {
                ("see".into(), a)
            } else if op == "read_ink" {
                ("read_ink".into(), a)
            } else {
                // The app reads the sub-op from `op`, and folds `action`
                // into it only when `op` is absent (opargs.ts): with
                // `op: "record_start"` left in, the app refused the call.
                sub_op(&mut a, if op == "record_start" { "start" } else { "stop" });
                ("record".into(), a)
            })
        }
        "nina_draw" => Ok(("draw".into(), a)),
        "nina_game" => {
            pick(GAME_OPS, "what to do")?;
            Ok(("game".into(), a))
        }
        "nina_world" => Ok(("world".into(), a)),
        "nina_share" => {
            pick(SHARE_OPS, "what to change")?;
            Ok(("share".into(), a))
        }
        "nina_people" => {
            pick(PEOPLE_OPS, "friends")?;
            Ok(match op.as_str() {
                "list" => ("social".into(), json!({})),
                "presence" => ("presence".into(), a),
                _ => {
                    a["action"] = json!(op);
                    ("friend".into(), a)
                }
            })
        }
        "nina_chat" => {
            pick(CHAT_OPS, "chats")?;
            Ok(if op == "read" {
                ("messages".into(), a)
            } else {
                a["to"] = a.get("with").cloned().unwrap_or(Value::Null);
                ("send".into(), a)
            })
        }
        "nina_party" => {
            pick(PARTY_OPS, "together")?;
            Ok(match op.as_str() {
                // The page-invite op reads `op` too (see nina_see above).
                "invite_here" => {
                    sub_op(&mut a, "invite");
                    ("invite".into(), a)
                }
                "ask" => {
                    sub_op(&mut a, "ask");
                    ("invite".into(), a)
                }
                "join_page" => {
                    sub_op(&mut a, "join");
                    ("invite".into(), a)
                }
                _ => {
                    a["action"] = json!(op);
                    ("party".into(), a)
                }
            })
        }
        "nina_trophies" => Ok(("trophies".into(), a)),
        "nina_self" => {
            pick(SELF_OPS, "identity")?;
            Ok(("self".into(), a))
        }
        _ => {
            let legacy = name.strip_prefix("nina_").unwrap_or(name);
            if LEGACY.contains(&legacy) {
                Ok((legacy.to_string(), a))
            } else {
                Err(format!("no tool {name}"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(name: &str) -> Value {
        tools().as_array().unwrap().iter().find(|t| t["name"] == name).cloned().unwrap_or(Value::Null)
    }

    /// Tools that mcp.rs `tool_call` answers itself, before `route()`.
    const ANSWERED_BY_MCP: &[&str] = &[
        "nina_status",
        "nina_watch",
        "nina_code_search",
        "nina_code_affected",
        "nina_code_map",
        "nina_code_dupes",
        "nina_code_drift",
        "nina_code_suggest_spec",
    ];

    /// The app ops that refuse a call without `page`, read from the app's
    /// own source (agentops.ts `WRITE_RECEIPT_OPS`), so the bridge's
    /// schemas are held to the rule itself, not to a copy of it.
    fn app_write_ops() -> Vec<String> {
        let mut path = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/src/app/agentops.ts");
        let mut src = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
        if !src.contains("const WRITE_RECEIPT_OPS = new Set([") {
            path = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/src/app/agentops.gen.ts");
            src = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
        }
        let at = src
            .find("const WRITE_RECEIPT_OPS = new Set([")
            .unwrap_or_else(|| panic!("{path} has no `const WRITE_RECEIPT_OPS = new Set([`"));
        let set = &src[at..];
        let set = &set[..set.find("]);").expect("WRITE_RECEIPT_OPS has an end")];
        set.split('\'').skip(1).step_by(2).map(str::to_string).collect()
    }

    /// One call per value of the tool's `op` enum, or one bare call.
    fn calls(t: &Value) -> Vec<Value> {
        match t["inputSchema"]["properties"]["op"]["enum"].as_array() {
            Some(ops) => ops.iter().map(|o| json!({ "op": o })).collect(),
            None => vec![json!({})],
        }
    }

    // A tool whose call reaches a write must offer `page`, and say so:
    // nina_edit, nina_draw and nina_prompt did not, so an agent's first
    // edit made from the schema always failed with "name the page".
    // r[verify sync.explicit-page]
    #[test]
    fn every_write_tool_lists_page() {
        let writes = app_write_ops();
        for w in ["insert", "write", "draw", "prompt", "record"] {
            assert!(writes.iter().any(|x| x == w), "parsed WRITE_RECEIPT_OPS without {w}: {writes:?}");
        }
        let all = tools();
        let mut checked = Vec::new();
        for t in all.as_array().unwrap() {
            let name = t["name"].as_str().unwrap();
            for args in calls(t) {
                let Ok((op, _)) = route(name, &args) else { continue };
                if !writes.contains(&op) {
                    continue;
                }
                assert!(
                    t["inputSchema"]["properties"]["page"].is_object(),
                    "{name} {args} reaches the write op `{op}`, and its schema has no `page`"
                );
                let d = t["description"].as_str().unwrap().to_lowercase();
                assert!(d.contains("pass `page`"), "{name}'s description does not say to pass `page`");
                checked.push(name);
            }
        }
        for name in ["nina_edit", "nina_draw", "nina_prompt", "nina_see"] {
            assert!(checked.contains(&name), "{name} reached no write op: {checked:?}");
        }
        assert_eq!(tool("nina_draw")["inputSchema"]["required"], json!(["page", "strokes"]));
    }

    // Every value a schema offers must route, and reach the app as the
    // sub-op it means. The app folds `action` into `op` only when `op` is
    // absent (opargs.ts), so a call that carries both, differing, runs
    // the tool's own op name, which the app refuses.
    #[test]
    fn every_enum_value_routes() {
        for t in tools().as_array().unwrap() {
            let name = t["name"].as_str().unwrap();
            if ANSWERED_BY_MCP.contains(&name) {
                continue;
            }
            let props = t["inputSchema"]["properties"].as_object().cloned().unwrap_or_default();
            let first_op = props.get("op").and_then(|p| p["enum"].get(0)).cloned();
            let mut tried = 0;
            for (prop, schema) in &props {
                for v in schema["enum"].as_array().into_iter().flatten() {
                    let mut args = serde_json::Map::new();
                    args.insert(prop.clone(), v.clone());
                    if prop != "op" && prop != "what" {
                        if let Some(o) = &first_op {
                            args.insert("op".into(), o.clone());
                        }
                    }
                    let args = Value::Object(args);
                    let (op, a) = route(name, &args).unwrap_or_else(|e| panic!("{name} {args}: {e}"));
                    if let (Some(o), Some(act)) = (a.get("op"), a.get("action")) {
                        assert_eq!(o, act, "{name} {args} reaches `{op}` with op {o}, which hides action {act}");
                    }
                    tried += 1;
                }
            }
            if tried == 0 {
                route(name, &json!({})).unwrap_or_else(|e| panic!("{name}: {e}"));
            }
        }
    }

    #[test]
    fn nina_self_routes_claim_and_keycard() {
        for op in ["status", "become", "claim", "keycard"] {
            let (to, a) = route("nina_self", &json!({"op": op, "handle": "probe"})).unwrap();
            assert_eq!((to.as_str(), &a["op"], &a["handle"]), ("self", &json!(op), &json!("probe")));
        }
        let e = route("nina_self", &json!({"op": "nope"})).unwrap_err();
        assert!(e.contains("status|become|claim|keycard"), "{e}");
        assert_eq!(tool("nina_self")["inputSchema"]["properties"]["op"]["enum"], json!(SELF_OPS));
    }

    // r[verify app.agent-args]
    #[test]
    fn record_and_page_invites_name_the_app_sub_op() {
        for (tool, op, to, sub) in [
            ("nina_see", "record_start", "record", "start"),
            ("nina_see", "record_stop", "record", "stop"),
            ("nina_party", "invite_here", "invite", "invite"),
            ("nina_party", "ask", "invite", "ask"),
            ("nina_party", "join_page", "invite", "join"),
        ] {
            let (got, a) = route(tool, &json!({"op": op, "page": "p", "who": "@x"})).unwrap();
            assert_eq!(got, to, "{tool} {op}");
            assert_eq!(a["op"], sub, "{tool} {op} reaches the app as op {}", a["op"]);
            assert!(a.get("action").is_none(), "{tool} {op}: {a}");
            assert_eq!(a["page"], "p");
        }
    }

    #[test]
    fn nina_status_lists_a_count_and_the_first_names() {
        let names: Vec<String> = (0..2150).map(|i| format!("nina/library/page-{i}")).collect();
        let app = status_for_mcp(json!({"page": "p", "mode": "edit", "pages": names, "self": {"own": false}}));
        assert_eq!(app["pageCount"], 2150);
        assert_eq!(app["pages"].as_array().unwrap().len(), STATUS_PAGES);
        assert_eq!(app["pages"][0], "nina/library/page-0");
        let more = app["pagesMore"].as_str().unwrap();
        assert!(more.starts_with("2130 more") && more.contains("nina://pages"), "{more}");
        assert_eq!((&app["page"], &app["self"]["own"]), (&json!("p"), &json!(false)), "the rest stays");
        let text = serde_json::to_string_pretty(&app).unwrap();
        assert!(text.len() < 2_000, "{} bytes", text.len());
        // A short list stays whole, with its count and no pointer.
        let small = status_for_mcp(json!({"pages": ["a", "b"]}));
        assert_eq!((&small["pages"], &small["pageCount"]), (&json!(["a", "b"]), &json!(2)));
        assert!(small.get("pagesMore").is_none());
        // An error answer has no list and passes through.
        assert_eq!(status_for_mcp(json!({"error": "app held status"})), json!({"error": "app held status"}));
    }

    // r[verify app.agent-args]
    #[test]
    fn nina_run_takes_op_and_keeps_what() {
        let (op, a) = route("nina_run", &json!({"op": "eval", "src": "1 + 1"})).unwrap();
        assert_eq!(op, "eval");
        assert_eq!(a, json!({"src": "1 + 1"}), "the selector is not forwarded as an app arg");
        let (op, a) = route("nina_run", &json!({"what": "check"})).unwrap();
        assert_eq!(op, "check");
        assert_eq!(a, json!({}));
        // `op` wins when a caller sends both
        assert_eq!(route("nina_run", &json!({"op": "env", "what": "check"})).unwrap().0, "env");
        let e = route("nina_run", &json!({"op": "nope"})).unwrap_err();
        assert!(e.starts_with("nina_run op: check|"), "{e}");
        assert!(e.contains("\"nope\""), "{e}");
        let e = route("nina_run", &json!({})).unwrap_err();
        assert!(e.contains("nina_run op:"), "{e}");
        let schema = &tool("nina_run")["inputSchema"];
        assert_eq!(schema["required"], json!(["op"]));
        assert_eq!(schema["properties"]["op"]["enum"], schema["properties"]["what"]["enum"]);
    }

    // r[verify app.agent-mcp.export]
    #[test]
    fn export_is_a_tool_and_a_legacy_name() {
        let t = tool("nina_export");
        assert!(t.is_object(), "nina_export is listed");
        assert!(t["inputSchema"]["properties"]["page"].is_object());
        assert_eq!(route("nina_export", &json!({"page": "work/ohio-birds"})).unwrap(), ("export".to_string(), json!({"page": "work/ohio-birds"})));
        assert_eq!(route("nina_export", &json!({})).unwrap(), ("export".to_string(), json!({"page": null})));
        assert_eq!(route("export", &json!({"page": "p"})).unwrap().0, "export");
        assert_eq!(route("nina_export_typo", &json!({})).unwrap_err(), "no tool nina_export_typo");
    }

    #[test]
    fn nina_see_read_ink_routes_to_the_browser_op() {
        assert_eq!(route("nina_see", &json!({"op": "read_ink", "page": "foil"})).unwrap(), ("read_ink".to_string(), json!({"op": "read_ink", "page": "foil"})));
        let schema = &tool("nina_see")["inputSchema"];
        assert!(schema["properties"]["op"]["enum"].as_array().unwrap().contains(&json!("read_ink")));
    }

    // The page theme reaches the app as its own op, so an MCP agent can
    // set what only a bundle spec could write before
    // (docs/devlog/themepolish-2026-12-01.md).
    #[test]
    fn nina_edit_theme_routes_to_the_theme_op() {
        let (op, a) = route("nina_edit", &json!({"op": "theme", "page": "p", "theme": "light"})).unwrap();
        assert_eq!(op, "theme");
        assert_eq!(a["theme"], "light");
        let listed = tools().as_array().unwrap().iter().find(|t| t["name"] == "nina_edit").unwrap().clone();
        let ops = listed["inputSchema"]["properties"]["op"]["enum"].as_array().unwrap().clone();
        assert!(ops.contains(&json!("theme")), "nina_edit's schema names the op");
        // several moves as one step: the receipt of a lone move says to
        let (op, a) = route("nina_edit", &json!({"op": "batch", "page": "p", "ops": [{"op": "move", "card": "#0", "y": 10}]})).unwrap();
        assert_eq!(op, "batch");
        assert_eq!(a["ops"][0]["op"], "move");
        assert!(ops.contains(&json!("batch")));
    }

    #[test]
    fn code_graph_tools_are_listed_and_read_only() {
        for name in [
            "nina_code_search",
            "nina_code_affected",
            "nina_code_map",
            "nina_code_dupes",
            "nina_code_drift",
            "nina_code_suggest_spec",
        ] {
            let t = tool(name);
            assert!(t.is_object(), "{name} missing from tools()");
            assert_eq!(t["annotations"]["readOnlyHint"], json!(true), "{name} must be readOnlyHint");
        }
        assert_eq!(tool("nina_code_search")["inputSchema"]["required"], json!(["query"]));
        assert_eq!(tool("nina_code_affected")["inputSchema"]["required"], json!(["target"]));
    }
}
