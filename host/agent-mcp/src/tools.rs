//! The MCP tool table and `route()` — grouped tools whose `op` maps
//! onto the app's granular ops.
//!
//! One vocabulary: every tool is `memex_<group>`. The earlier names
//! answer as aliases and are not listed: `nina_<group>` (the same tool),
//! `lit_<op>` (the file-mode names of `tools/memex page mcp`), and the
//! one-op-per-tool names in LEGACY. `canonical()` folds an alias into
//! its `memex_*` call before `route()` sees it.
// r[impl app.agent-mcp.names]

use serde_json::{json, Value};

/// `memex_run`'s sub-ops: each is the app op of the same name.
const RUN_OPS: &[&str] = &["check", "checksrc", "live", "env", "source", "eval", "hash", "typeset"];

// Each grouped tool's `op` values. The schema's enum and `route()`'s
// check read the same list, so a value the schema offers always routes
// (memex_self once listed claim and keycard, and route refused both).
const EDIT_OPS: &[&str] = &["write", "splice", "insert", "rekind", "delete", "undo", "redo", "move", "batch", "theme"];
const PROMPT_OPS: &[&str] = &["reply", "fail", "read"];
const NAV_OPS: &[&str] = &["goto", "view", "atlas"];
const SEE_OPS: &[&str] = &["snapshot", "read_ink", "record_start", "record_stop"];
const ACT_OPS: &[&str] = &["add", "edit", "remove", "set", "check", "reload"];
const GAME_OPS: &[&str] = &["start", "stop", "state", "press", "hold", "click"];
const SHARE_OPS: &[&str] =
    &["members", "state", "share", "unshare", "public", "link", "revoke", "circles", "circle", "uncircle", "publish"];
const PEOPLE_OPS: &[&str] = &[
    "list", "add", "accept", "decline", "remove", "favorite", "unfavorite", "block", "unblock", "report", "presence",
];
const CHAT_OPS: &[&str] = &["read", "send"];
const PARTY_OPS: &[&str] = &["start", "invite", "call", "join", "leave", "kick", "invite_here", "ask", "join_page"];
const SELF_OPS: &[&str] = &["status", "become", "claim", "keycard"];

/// How many page names `memex_status` lists. A dev tab holds about 2,000
/// pages, and the whole list was 112 KB (about 30k tokens) before an
/// agent did anything. `memex_read` with `uri: "nina://pages"` lists all.
pub const STATUS_PAGES: usize = 20;

/// Set to `1` to list the `nina_*` names beside the `memex_*` ones, for
/// a client that only calls tools it was listed. Every alias answers a
/// call whether it is listed or not.
pub const LEGACY_NAMES_ENV: &str = "MEMEX_MCP_LEGACY_NAMES";

/// The file-mode tool names (`tools/memex page mcp`) and the live call
/// each one means: `(lit name, memex tool, op to set)`.
const LIT_ALIASES: &[(&str, &str, Option<&str>)] = &[
    ("lit_read", "memex_read", None),
    ("lit_source", "memex_run", Some("source")),
    ("lit_check", "memex_run", Some("check")),
    ("lit_checksrc", "memex_run", Some("checksrc")),
    ("lit_hash", "memex_run", Some("hash")),
    ("lit_env", "memex_run", Some("env")),
    ("lit_live", "memex_run", Some("live")),
    ("lit_typeset", "memex_run", Some("typeset")),
    ("lit_write", "memex_edit", Some("write")),
    ("lit_insert", "memex_edit", Some("insert")),
    ("lit_rekind", "memex_edit", Some("rekind")),
    ("lit_delete", "memex_edit", Some("delete")),
];

/// Fold an alias into its canonical `memex_*` call. `nina_x` is
/// `memex_x`. `lit_x` names one op of a grouped tool, and its file-mode
/// `index` is the live tool's `card`. `memex_check` is `memex_run`: the
/// name the file-mode surface and the CLI use for the same checks. Any
/// other name passes through for `route()` to judge.
// r[impl app.agent-mcp.names]
pub fn canonical(name: &str, args: &Value) -> (String, Value) {
    let mut a = args.clone();
    if let Some((_, tool, op)) = LIT_ALIASES.iter().find(|(lit, _, _)| *lit == name) {
        if let Some(op) = op {
            a["op"] = json!(op);
        }
        if a.get("card").is_none() {
            if let Some(i) = a.get("index").cloned() {
                a["card"] = i;
            }
        }
        return (tool.to_string(), a);
    }
    let name = match name.strip_prefix("nina_") {
        Some(rest) => format!("memex_{rest}"),
        None => name.to_string(),
    };
    if name == "memex_check" {
        if a.get("op").is_none() && a.get("what").is_none() {
            a["op"] = json!("check");
        }
        return ("memex_run".into(), a);
    }
    (name, a)
}

/// The `nina_*` spelling of a `memex_*` name: what the code-graph module
/// still calls its tools.
pub fn legacy_name(name: &str) -> String {
    match name.strip_prefix("memex_") {
        Some(rest) => format!("nina_{rest}"),
        None => name.to_string(),
    }
}

/// The tools the code graph answers without the app.
pub fn is_code_tool(name: &str) -> bool {
    name.starts_with("memex_code_")
}

/// What `tools/list` answers: the `memex_*` table, and the `nina_*`
/// names after it when `$MEMEX_MCP_LEGACY_NAMES` is `1`.
pub fn listed() -> Value {
    let mut list = tools().as_array().cloned().unwrap_or_default();
    if std::env::var(LEGACY_NAMES_ENV).map(|v| v == "1").unwrap_or(false) {
        let aliases: Vec<Value> = list
            .iter()
            .filter_map(|t| {
                let name = t["name"].as_str()?;
                let rest = name.strip_prefix("memex_")?;
                let mut alias = t.clone();
                alias["name"] = json!(format!("nina_{rest}"));
                alias["description"] = json!(format!("Alias of {name}. Use {name}."));
                Some(alias)
            })
            .collect();
        list.extend(aliases);
    }
    Value::Array(list)
}

pub fn tools() -> Value {
    json!([
        {
            "name": "run",
            "description": "Run Lina source in the app's persistent agent REPL — computing, not editing. Inside it, `ws::call` dispatches an app op {op, args} under this body's session, so `run` reaches everything the grouped tools below do. It needs a keycard with `edit` on scope `all`.",
            "inputSchema": { "type": "object", "required": ["src"], "properties": {
                "src": str("Lina source to evaluate"),
            }},
        },
        {
            "name": "memex_status",
            "description": "Bridge + app health: whether a live Memex window is attached, what this agent's keycard covers (`keycard`: id, scope, powers, expiry), the open page, mode, who the agent is acting as, and the workspace's pages: `pageCount` and the first 20 names in `pages` (`memex_read` with uri nina://pages lists them all). Call first — everything else needs a connected app (open http://localhost:5173/?agent=4311).",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "memex_read",
            "description": "Read a page — its cards in spatial order ({index,id,kind,text,x,y,w,h}) plus its own source — WITHOUT opening it (default: the open page). Or pass `uri` to read any nina:// resource (nina://pages, nina://focus, nina://peers, nina://social, nina://chat/{thread}, nina://trophies, nina://game). Clients with resource support can subscribe to the same URIs instead of polling.",
            "inputSchema": { "type": "object", "properties": {
                "page": str("page name, or name@hash for a pinned blob"),
                "uri": str("a nina:// resource uri"),
            }},
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "memex_edit",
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
            "name": "memex_prompt",
            "description": "Close a `prompt` card that woke a BB thread. Pass `page`, the page that holds the card: reply and fail are refused without it. `op`: reply (append a **Q:**/answer turn under ## reply, set status done — pass the wake's `card` id and your `text` answer; optional `ask` overrides the Q body) | fail (status failed; `text` is why) | read (parse thread/status/body/reply). Prefer this over hand-editing the card with memex_edit.",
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
            "name": "memex_run",
            "description": "Run or inspect Lina (`memex_check` is this tool with `op: check`). `op` (old name `what`, still accepted): check (compile the open page + run its checks — the in-app ▶) | checksrc (checks on arbitrary `src`, `use` lines resolving against this workspace; `name` names the pseudo-page) | live (the page's live fns: scenes, prints, errors) | env (top-level bindings) | source (the assembled program) | eval (`src` in a persistent agent REPL — computing, not editing) | hash (BLAKE3 of `text`) | typeset (`markup` through Typst at width `w`).",
            "inputSchema": {
                "type": "object", "required": ["op"],
                "properties": {
                    "op": { "type": "string", "enum": RUN_OPS },
                    "what": { "type": "string", "enum": RUN_OPS, "description": "old name for `op`" },
                    "page": str("the page to check, when it is not the open one: the window opens it first. A keycard scoped below `all` must pass it"),
                    "src": str(Value::Null), "name": str(Value::Null), "text": str(Value::Null),
                    "markup": str(Value::Null), "w": num(Value::Null),
                },
            },
        },
        {
            "name": "memex_act",
            "description": "Change a page by intent, one deterministic step per call. Pass `page`, the page's name: a call without it is refused, and a page that is not open opens first. `op`: add (a new card of `kind` with `text`, after the last card or `after`) | edit (replace `card`'s text) | remove (delete `card`) | set (give the top-level binding `name` a new `value`: the `let name = …` or `const name = …` line is rewritten in the card that holds it, and the page's holes and checks follow) | check (compile the page and run its checks) | reload (open the page again and run its checks). Each answer carries the page's check report, so one call edits and verifies. For finer edits use memex_edit.",
            "inputSchema": {
                "type": "object", "required": ["op", "page"],
                "properties": {
                    "op": { "type": "string", "enum": ACT_OPS },
                    "page": page_ref(),
                    "card": card_ref(),
                    "kind": str("add: code|prose|data|…"),
                    "text": str("add, edit: the card's text"),
                    "after": card_ref(),
                    "name": str("set: the binding's name"),
                    "value": str("set: Lina source of the new value, e.g. \"12\" or \"\\\"plum\\\"\""),
                },
            },
        },
        {
            "name": "memex_export",
            "description": "Export a page: its whole Loro document (history included) as base64 `loro`, its byte count, and its own source `own`. `page` defaults to the open page. This is how a page authored in the app reaches the repo: decode `loro` into a .loro asset.",
            "inputSchema": { "type": "object", "properties": {
                "page": str("page name (default: the open page)"),
            }},
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "memex_nav",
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
            "name": "memex_see",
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
            "name": "memex_draw",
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
            "name": "memex_game",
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
            "name": "memex_world",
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
            "name": "memex_share",
            "description": "Who can open a page. Pass `page`, the page's name: a keycard scoped below `all` must name it, and a page that is not open opens first. `op`: members (the roster, the audience line and what is published) | share (`who` at `role` read|write|admin — lands in their inbox) | unshare (`principal` from members) | public (`access` none|read|write — anyone) | link (a bearer link at `role` read|write; `expires` such as 2h, 24h, 7d ends it) | revoke (`link`: the link's url or its id from members) | circles (the user's circles: Close Friends, Friends and the ones they made, with member names) | circle (send the page to circle `to` at `role` read|write: each member opens it through the circle) | uncircle (take the page back from circle `to`) | publish (`name` — the page under the user's handle, e.g. @alice/garden. It publishes a frozen snapshot: readers get the page as it is now, and later edits stay private until the next publish. `frozen:false` publishes the live page; `on:false` unpublishes; `discover:true` asks for the Discover listing, which today is the list under the user's name that publish already writes) | state (members plus the page's circles, live links, and `published`: no, live, same, or changed when the page has edits its frozen copy lacks). A call under a keycard runs on that key's authority: a change needs `edit` on the page, and a change that lets someone else in also needs a key minted with `--delegate`. Without `delegate`, and on a development bridge without keys, each such change asks the user first.",
            "inputSchema": {
                "type": "object", "required": ["op"],
                "properties": {
                    "op": { "type": "string", "enum": SHARE_OPS },
                    "page": str("the page, by name (default: the open page)"),
                    "who": who(), "role": str(Value::Null), "principal": str(Value::Null),
                    "access": str(Value::Null), "name": str(Value::Null), "on": bool_(Value::Null),
                    "to": str("circle, uncircle: the circle's name, e.g. \"Close Friends\""),
                    "expires": str("link: 2h | 24h | 7d | 1mo, or omit for a link that does not expire"),
                    "link": str("revoke: the link url, or its `l:` principal from members"),
                    "frozen": bool_("publish: false publishes the live page (default true: a frozen snapshot)"),
                    "discover": bool_("publish: ask for the Discover listing; today that is the list under the user's name"),
                },
            },
        },
        {
            "name": "memex_people",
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
            "name": "memex_chat",
            "description": "Chats — direct, group, party. `op`: read (the direct chat `with` a person, or a `thread`; newest last, `limit` default 30, `markRead` to clear unread) | send (`text` to `with` a friend — made on first use — or a `thread`; asks the user first).",
            "inputSchema": {
                "type": "object", "required": ["op"],
                "properties": {
                    "op": { "type": "string", "enum": CHAT_OPS },
                    "with": who(), "thread": str("thread roster id (memex_people list / nina://social)"),
                    "text": str(Value::Null), "limit": num(Value::Null), "markRead": bool_(Value::Null),
                },
            },
        },
        {
            "name": "memex_party",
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
            "name": "memex_trophies",
            "description": "Trophies — achievements and scores games post (game::achieve/score), each proven by replaying the player's inputs against the game's code. `who`'s claims (default the user) and the boards across the user and their friends; `verify: true` replays unchecked claims and reports ok · official/modded, or why not.",
            "inputSchema": { "type": "object", "properties": { "who": who(), "verify": bool_(Value::Null) } },
        },
        {
            "name": "memex_self",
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
            "name": "memex_watch",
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
            "name": "memex_code_search",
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
            "name": "memex_code_affected",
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
            "name": "memex_code_map",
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
            "name": "memex_code_dupes",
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
            "name": "memex_code_drift",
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
            "name": "memex_code_suggest_spec",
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
    json!({ "type": ["number", "string"], "description": "card index (from memex_read) or id" })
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

/// When a link made at `now_ms` ends: `30m`, `2h`, `7d`, `2w`, `1mo`.
/// `never` and the empty string are 0, a link that does not expire.
pub fn expiry_ms(words: &str, now_ms: u64) -> Result<u64, String> {
    let w = words.trim().to_ascii_lowercase();
    if w.is_empty() || w == "never" {
        return Ok(0);
    }
    let digits = w.chars().take_while(char::is_ascii_digit).count();
    let n: u64 = w[..digits].parse().map_err(|_| format!("expires: a count then m|h|d|w|mo, e.g. 24h (got '{words}')"))?;
    let unit_ms: u64 = match &w[digits..] {
        "m" | "min" => 60_000,
        "h" => 3_600_000,
        "d" => 86_400_000,
        "w" => 7 * 86_400_000,
        "mo" => 30 * 86_400_000,
        _ => return Err(format!("expires: a count then m|h|d|w|mo, e.g. 24h (got '{words}')")),
    };
    if n == 0 {
        return Err("expires: the count must be above 0 (leave `expires` out for a link that does not expire)".into());
    }
    Ok(now_ms + n * unit_ms)
}

/// Does `line` bind `name` at the top level: `let name = …`, `const name
/// = …`, with or without a type? Answers the byte offset just past `=`.
fn binds(line: &str, name: &str) -> Option<usize> {
    if line.starts_with([' ', '\t']) {
        return None;
    }
    let rest = line.strip_prefix("let ").or_else(|| line.strip_prefix("const "))?;
    let rest_at = line.len() - rest.len();
    let after = rest.trim_start().strip_prefix(name)?;
    // The name ends here: `value` must not match `value2`.
    if after.starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '-') {
        return None;
    }
    let eq = after.find('=')?;
    // `==` is a comparison, and a type cannot hold one before the `=`.
    if after[eq + 1..].starts_with('=') || !after[..eq].trim().is_empty() && !after[..eq].trim_start().starts_with(':') {
        return None;
    }
    Some(rest_at + (rest.len() - after.len()) + eq + 1)
}

/// Are the brackets and quotes of one line of Lina closed?
fn closed(src: &str) -> bool {
    let (mut depth, mut quote) = (0i32, false);
    let mut prev = ' ';
    for c in src.chars() {
        if quote {
            if c == '"' && prev != '\\' {
                quote = false;
            }
        } else {
            match c {
                '"' => quote = true,
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                _ => {}
            }
        }
        prev = if prev == '\\' && c == '\\' { ' ' } else { c };
    }
    depth == 0 && !quote
}

/// `memex_act set`: the card that binds `name` at the top level, and its
/// text with that one line's value replaced. `read` is a `readpage`
/// answer. The binding must sit on one line: a value that runs over
/// several lines is an edit for `memex_edit`, and this refuses it by name.
pub fn set_binding(read: &Value, name: &str, value: &str) -> Result<(Value, String), String> {
    let name = name.trim();
    let value = value.trim();
    if name.is_empty() || value.is_empty() {
        return Err("set needs `name` and `value`".into());
    }
    if value.contains('\n') || !closed(value) {
        return Err(format!("set: the value for `{name}` must be one closed line of Lina"));
    }
    let cards = read.get("cards").and_then(Value::as_array).ok_or("set: the page read has no cards")?;
    for c in cards {
        if c.get("kind").and_then(Value::as_str) != Some("code") {
            continue;
        }
        let text = c.get("text").and_then(Value::as_str).unwrap_or("");
        let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
        let Some((i, at)) = lines.iter().enumerate().find_map(|(i, l)| binds(l, name).map(|at| (i, at))) else {
            continue;
        };
        let old = lines[i][at..].trim();
        if !closed(old) {
            return Err(format!(
                "set: `{name}` is bound over several lines; change that card with memex_edit"
            ));
        }
        let semi = if old.ends_with(';') { ";" } else { "" };
        lines[i] = format!("{} {}{semi}", &lines[i][..at], value.trim_end_matches(';'));
        let card = c.get("id").cloned().filter(|v| !v.is_null()).or_else(|| c.get("index").cloned());
        return Ok((card.ok_or("set: the card has no id")?, lines.join("\n")));
    }
    Err(format!("set: no code card binds `{name}` at the top level (`let {name} = …`)"))
}

/// Drop the tool's own `op`: the app op the call routes to is the verb.
fn sub_strip(a: &mut Value) {
    if let Some(o) = a.as_object_mut() {
        o.remove("op");
        o.remove("action");
    }
}

/// The app's `status` answer as `memex_status` shows it: `pages` keeps the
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
            "{} more: memex_read {{\"uri\": \"nina://pages\"}} lists every page",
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
        "memex_read" => Ok(if a.get("uri").is_some() {
            ("resource".into(), json!({"uri": a["uri"], "data": true}))
        } else {
            ("readpage".into(), json!({"page": a.get("page").cloned().unwrap_or(Value::Null)}))
        }),
        "memex_edit" => {
            pick(EDIT_OPS, "what to change")?;
            Ok((op, a))
        }
        "memex_prompt" => {
            pick(PROMPT_OPS, "prompt card")?;
            Ok(("prompt".into(), a))
        }
        "memex_run" => {
            // r[impl app.agent-args]: a sub-op argument is `op`, like
            // every other grouped tool; `what` was this tool's own name
            // for it and stays an alias (app.agent-alias), `op` first.
            let w = s("op").filter(|o| !o.is_empty()).or_else(|| s("what")).unwrap_or_default();
            if !RUN_OPS.contains(&w.as_str()) {
                return Err(format!("memex_run op: {} (got {})", RUN_OPS.join("|"), json!(w)));
            }
            if let Some(o) = a.as_object_mut() {
                o.remove("op");
                o.remove("what");
            }
            Ok((w, a))
        }
        // r[impl app.agent-mcp.export]
        "memex_export" => Ok(("export".into(), json!({"page": a.get("page").cloned().unwrap_or(Value::Null)}))),
        "memex_nav" => {
            pick(NAV_OPS, "where to go")?;
            Ok((op, a))
        }
        "memex_see" => {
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
        "memex_act" => {
            pick(ACT_OPS, "what to do")?;
            // `set` reads the page before it writes: mcp.rs answers it.
            Ok(match op.as_str() {
                "add" => {
                    sub_strip(&mut a);
                    ("insert".into(), a)
                }
                "edit" => {
                    sub_strip(&mut a);
                    ("write".into(), a)
                }
                "remove" => {
                    sub_strip(&mut a);
                    ("delete".into(), a)
                }
                "reload" => {
                    let page = a.get("page").cloned().unwrap_or(Value::Null);
                    ("goto".into(), json!({"name": page}))
                }
                // The first half of `set`: the read its write is made from.
                "set" => {
                    let page = a.get("page").cloned().unwrap_or(Value::Null);
                    ("readpage".into(), json!({"page": page}))
                }
                _ => {
                    let page = a.get("page").cloned().unwrap_or(Value::Null);
                    ("check".into(), json!({"page": page}))
                }
            })
        }
        "memex_draw" => Ok(("draw".into(), a)),
        "memex_game" => {
            pick(GAME_OPS, "what to do")?;
            Ok(("game".into(), a))
        }
        "memex_world" => Ok(("world".into(), a)),
        "memex_share" => {
            pick(SHARE_OPS, "what to change")?;
            // The app takes a link's end as `exp`, unix ms.
            if let Some(words) = s("expires") {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                a["exp"] = json!(expiry_ms(&words, now)?);
            }
            Ok(("share".into(), a))
        }
        "memex_people" => {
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
        "memex_chat" => {
            pick(CHAT_OPS, "chats")?;
            Ok(if op == "read" {
                ("messages".into(), a)
            } else {
                a["to"] = a.get("with").cloned().unwrap_or(Value::Null);
                ("send".into(), a)
            })
        }
        "memex_party" => {
            pick(PARTY_OPS, "together")?;
            Ok(match op.as_str() {
                // The page-invite op reads `op` too (see memex_see above).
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
        "memex_trophies" => Ok(("trophies".into(), a)),
        "memex_self" => {
            pick(SELF_OPS, "identity")?;
            Ok(("self".into(), a))
        }
        _ => {
            let legacy = name.strip_prefix("memex_").or_else(|| name.strip_prefix("nina_")).unwrap_or(name);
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

    // r[verify app.agent-mcp.names]
    #[test]
    fn every_listed_tool_is_named_memex_and_the_old_names_still_route() {
        let all = tools();
        let names: Vec<&str> = all.as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        for n in &names {
            assert!(*n == "run" || n.starts_with("memex_"), "{n} is listed under another name");
        }
        for want in ["memex_status", "memex_read", "memex_edit", "memex_act", "memex_run", "memex_see", "memex_share", "memex_watch"] {
            assert!(names.contains(&want), "{want} is not listed");
        }
        // Each `nina_*` name is the `memex_*` tool, with the same args.
        for n in names.iter().filter(|n| n.starts_with("memex_")) {
            let old = n.replacen("memex_", "nina_", 1);
            let args = json!({"op": "probe", "page": "p"});
            assert_eq!(canonical(&old, &args), (n.to_string(), args.clone()), "{old}");
            assert_eq!(legacy_name(n), old);
        }
        let (name, a) = canonical("nina_edit", &json!({"op": "write", "page": "p", "card": 0, "text": "x"}));
        assert_eq!(route(&name, &a).unwrap().0, "write");
        // The one-op names under either prefix, and bare.
        for n in ["nina_peek", "memex_peek", "peek"] {
            let (name, a) = canonical(n, &json!({"page": "p"}));
            assert_eq!(route(&name, &a).unwrap().0, "peek", "{n}");
        }
    }

    // r[verify app.agent-mcp.names]
    #[test]
    fn the_file_mode_names_reach_the_same_live_ops() {
        for (lit, op) in [
            ("lit_read", "readpage"),
            ("lit_source", "source"),
            ("lit_check", "check"),
            ("lit_checksrc", "checksrc"),
            ("lit_hash", "hash"),
            ("lit_env", "env"),
            ("lit_live", "live"),
            ("lit_typeset", "typeset"),
            ("lit_write", "write"),
            ("lit_insert", "insert"),
            ("lit_rekind", "rekind"),
            ("lit_delete", "delete"),
        ] {
            let (name, a) = canonical(lit, &json!({"page": "p", "index": 2, "text": "x"}));
            assert!(name.starts_with("memex_"), "{lit} folds into {name}");
            let (got, args) = route(&name, &a).unwrap_or_else(|e| panic!("{lit}: {e}"));
            assert_eq!(got, op, "{lit}");
            if matches!(op, "write" | "insert" | "rekind" | "delete") {
                assert_eq!(args["card"], 2, "{lit}: the file-mode `index` is the live `card`");
            }
        }
        // `memex_check` is the checks, by the name the CLI uses.
        let (name, a) = canonical("memex_check", &json!({"page": "p"}));
        assert_eq!(route(&name, &a).unwrap(), ("check".to_string(), json!({"page": "p"})));
        assert_eq!(canonical("nina_check", &json!({})).0, "memex_run");
    }

    // r[verify app.agent-mcp.names]
    #[test]
    fn the_alias_listing_is_opt_in() {
        // No test here sets the variable, so the default listing is the table.
        let listed = listed();
        let names: Vec<&str> = listed.as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert!(!names.iter().any(|n| n.starts_with("nina_") || n.starts_with("lit_")), "{names:?}");
        assert_eq!(names.len(), tools().as_array().unwrap().len());
    }

    #[test]
    fn memex_act_routes_each_verb_to_one_app_op() {
        for (op, to) in [("add", "insert"), ("edit", "write"), ("remove", "delete"), ("check", "check"), ("reload", "goto")] {
            let (got, a) = route("memex_act", &json!({"op": op, "page": "garden", "card": 1, "text": "x"})).unwrap();
            assert_eq!(got, to, "{op}");
            assert!(a.get("op").is_none(), "{op}: the tool's verb is not an app arg: {a}");
        }
        let e = route("memex_act", &json!({"op": "nope", "page": "p"})).unwrap_err();
        assert!(e.contains("add|edit|remove|set|check|reload"), "{e}");
        assert_eq!(tool("memex_act")["inputSchema"]["required"], json!(["op", "page"]));
    }

    #[test]
    fn set_rewrites_one_top_level_binding() {
        let read = json!({"cards": [
            {"index": 0, "id": "c0", "kind": "prose", "text": "let count = 1"},
            {"index": 1, "id": "c1", "kind": "code", "text": "struct B { n: int }\nlet count: int = 3\nlet counts = [1, 2]\nfn f() {\n    let count = 9\n    count\n}\ncheck count == 3"},
        ]});
        let (card, text) = set_binding(&read, "count", "5").unwrap();
        assert_eq!(card, "c1");
        assert!(text.contains("\nlet count: int = 5\n"), "{text}");
        // Nothing else moves: the longer name, the local and the check stay.
        assert!(text.contains("let counts = [1, 2]") && text.contains("    let count = 9") && text.contains("check count == 3"), "{text}");
        // A trailing semicolon stays a semicolon.
        let semi = json!({"cards": [{"index": 0, "kind": "code", "text": "const name = \"pear\";"}]});
        let (card, text) = set_binding(&semi, "name", "\"plum\"").unwrap();
        assert_eq!((card, text.as_str()), (json!(0), "const name = \"plum\";"));
        // Refusals name the reason.
        assert!(set_binding(&read, "missing", "1").unwrap_err().contains("no code card binds `missing`"));
        assert!(set_binding(&read, "count", "[1,").unwrap_err().contains("one closed line"));
        let multi = json!({"cards": [{"index": 0, "kind": "code", "text": "let rows = [\n    1,\n]"}]});
        assert!(set_binding(&multi, "rows", "[2]").unwrap_err().contains("several lines"));
    }

    #[test]
    fn memex_share_offers_circles_links_and_frozen_publishing() {
        let t = tool("memex_share");
        let ops = t["inputSchema"]["properties"]["op"]["enum"].as_array().unwrap().clone();
        for op in ["circles", "circle", "uncircle", "revoke", "link", "publish"] {
            assert!(ops.contains(&json!(op)), "memex_share lists {op}");
            let (to, a) = route("memex_share", &json!({"op": op, "page": "garden", "to": "Close Friends"})).unwrap();
            assert_eq!((to.as_str(), &a["op"], &a["page"]), ("share", &json!(op), &json!("garden")));
        }
        for p in ["page", "to", "expires", "link", "frozen", "discover"] {
            assert!(t["inputSchema"]["properties"][p].is_object(), "memex_share takes `{p}`");
        }
        let d = t["description"].as_str().unwrap();
        assert!(d.contains("frozen snapshot") && d.contains("Close Friends"), "{d}");
        // A link's `expires` reaches the app as an end time.
        let (_, a) = route("memex_share", &json!({"op": "link", "page": "garden", "role": "write", "expires": "24h"})).unwrap();
        assert!(a["exp"].as_u64().unwrap() > 1_700_000_000_000, "{a}");
        assert!(route("memex_share", &json!({"op": "link", "expires": "soon"})).unwrap_err().contains("expires"));
    }

    #[test]
    fn link_expiry_words_are_durations() {
        let now = 1_000_000;
        assert_eq!(expiry_ms("30m", now).unwrap(), now + 30 * 60_000);
        assert_eq!(expiry_ms("2h", now).unwrap(), now + 2 * 3_600_000);
        assert_eq!(expiry_ms(" 7D ", now).unwrap(), now + 7 * 86_400_000);
        assert_eq!(expiry_ms("1mo", now).unwrap(), now + 30 * 86_400_000);
        assert_eq!((expiry_ms("never", now).unwrap(), expiry_ms("", now).unwrap()), (0, 0));
        for bad in ["soon", "h", "0h", "5y", "-1d"] {
            assert!(expiry_ms(bad, now).is_err(), "{bad}");
        }
    }

    /// Tools that mcp.rs `tool_call` answers itself, before `route()`.
    const ANSWERED_BY_MCP: &[&str] = &[
        "memex_status",
        "memex_watch",
        "memex_code_search",
        "memex_code_affected",
        "memex_code_map",
        "memex_code_dupes",
        "memex_code_drift",
        "memex_code_suggest_spec",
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
    // memex_edit, memex_draw and memex_prompt did not, so an agent's first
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
        for name in ["memex_edit", "memex_draw", "memex_prompt", "memex_see"] {
            assert!(checked.contains(&name), "{name} reached no write op: {checked:?}");
        }
        assert_eq!(tool("memex_draw")["inputSchema"]["required"], json!(["page", "strokes"]));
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
    fn memex_self_routes_claim_and_keycard() {
        for op in ["status", "become", "claim", "keycard"] {
            let (to, a) = route("memex_self", &json!({"op": op, "handle": "probe"})).unwrap();
            assert_eq!((to.as_str(), &a["op"], &a["handle"]), ("self", &json!(op), &json!("probe")));
        }
        let e = route("memex_self", &json!({"op": "nope"})).unwrap_err();
        assert!(e.contains("status|become|claim|keycard"), "{e}");
        assert_eq!(tool("memex_self")["inputSchema"]["properties"]["op"]["enum"], json!(SELF_OPS));
    }

    // r[verify app.agent-args]
    #[test]
    fn record_and_page_invites_name_the_app_sub_op() {
        for (tool, op, to, sub) in [
            ("memex_see", "record_start", "record", "start"),
            ("memex_see", "record_stop", "record", "stop"),
            ("memex_party", "invite_here", "invite", "invite"),
            ("memex_party", "ask", "invite", "ask"),
            ("memex_party", "join_page", "invite", "join"),
        ] {
            let (got, a) = route(tool, &json!({"op": op, "page": "p", "who": "@x"})).unwrap();
            assert_eq!(got, to, "{tool} {op}");
            assert_eq!(a["op"], sub, "{tool} {op} reaches the app as op {}", a["op"]);
            assert!(a.get("action").is_none(), "{tool} {op}: {a}");
            assert_eq!(a["page"], "p");
        }
    }

    #[test]
    fn memex_status_lists_a_count_and_the_first_names() {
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
    fn memex_run_takes_op_and_keeps_what() {
        let (op, a) = route("memex_run", &json!({"op": "eval", "src": "1 + 1"})).unwrap();
        assert_eq!(op, "eval");
        assert_eq!(a, json!({"src": "1 + 1"}), "the selector is not forwarded as an app arg");
        let (op, a) = route("memex_run", &json!({"what": "check"})).unwrap();
        assert_eq!(op, "check");
        assert_eq!(a, json!({}));
        // `op` wins when a caller sends both
        assert_eq!(route("memex_run", &json!({"op": "env", "what": "check"})).unwrap().0, "env");
        let e = route("memex_run", &json!({"op": "nope"})).unwrap_err();
        assert!(e.starts_with("memex_run op: check|"), "{e}");
        assert!(e.contains("\"nope\""), "{e}");
        let e = route("memex_run", &json!({})).unwrap_err();
        assert!(e.contains("memex_run op:"), "{e}");
        let schema = &tool("memex_run")["inputSchema"];
        assert_eq!(schema["required"], json!(["op"]));
        assert_eq!(schema["properties"]["op"]["enum"], schema["properties"]["what"]["enum"]);
    }

    // r[verify app.agent-mcp.export]
    #[test]
    fn export_is_a_tool_and_a_legacy_name() {
        let t = tool("memex_export");
        assert!(t.is_object(), "memex_export is listed");
        assert!(t["inputSchema"]["properties"]["page"].is_object());
        assert_eq!(route("memex_export", &json!({"page": "work/ohio-birds"})).unwrap(), ("export".to_string(), json!({"page": "work/ohio-birds"})));
        assert_eq!(route("memex_export", &json!({})).unwrap(), ("export".to_string(), json!({"page": null})));
        assert_eq!(route("export", &json!({"page": "p"})).unwrap().0, "export");
        assert_eq!(route("memex_export_typo", &json!({})).unwrap_err(), "no tool memex_export_typo");
    }

    #[test]
    fn memex_see_read_ink_routes_to_the_browser_op() {
        assert_eq!(route("memex_see", &json!({"op": "read_ink", "page": "foil"})).unwrap(), ("read_ink".to_string(), json!({"op": "read_ink", "page": "foil"})));
        let schema = &tool("memex_see")["inputSchema"];
        assert!(schema["properties"]["op"]["enum"].as_array().unwrap().contains(&json!("read_ink")));
    }

    // The page theme reaches the app as its own op, so an MCP agent can
    // set what only a bundle spec could write before
    // (docs/devlog/themepolish-2026-12-01.md).
    #[test]
    fn memex_edit_theme_routes_to_the_theme_op() {
        let (op, a) = route("memex_edit", &json!({"op": "theme", "page": "p", "theme": "light"})).unwrap();
        assert_eq!(op, "theme");
        assert_eq!(a["theme"], "light");
        let listed = tools().as_array().unwrap().iter().find(|t| t["name"] == "memex_edit").unwrap().clone();
        let ops = listed["inputSchema"]["properties"]["op"]["enum"].as_array().unwrap().clone();
        assert!(ops.contains(&json!("theme")), "memex_edit's schema names the op");
        // several moves as one step: the receipt of a lone move says to
        let (op, a) = route("memex_edit", &json!({"op": "batch", "page": "p", "ops": [{"op": "move", "card": "#0", "y": 10}]})).unwrap();
        assert_eq!(op, "batch");
        assert_eq!(a["ops"][0]["op"], "move");
        assert!(ops.contains(&json!("batch")));
    }

    #[test]
    fn code_graph_tools_are_listed_and_read_only() {
        for name in [
            "memex_code_search",
            "memex_code_affected",
            "memex_code_map",
            "memex_code_dupes",
            "memex_code_drift",
            "memex_code_suggest_spec",
        ] {
            let t = tool(name);
            assert!(t.is_object(), "{name} missing from tools()");
            assert_eq!(t["annotations"]["readOnlyHint"], json!(true), "{name} must be readOnlyHint");
        }
        assert_eq!(tool("memex_code_search")["inputSchema"]["required"], json!(["query"]));
        assert_eq!(tool("memex_code_affected")["inputSchema"]["required"], json!(["target"]));
    }
}
