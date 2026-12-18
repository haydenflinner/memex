//! The semantic UI tree tools: `memex_ui_find`, `memex_ui_act` and
//! `memex_ui_diff`.
//!
//! The tree lives in the tab. Its rules are Lina, in
//! `host/web/memex/a11y-kit.lina`: the node model, the query grammar,
//! the diff and the `if_user_seq` guard. Screen readers, agents and
//! tests read that one tree. An agent acts on a node by its id or a
//! query, not on pixel coordinates, so a camera pan or a face's new
//! markup does not break it.
//!
//! This module works at the bridge's edge. It checks a call's arguments
//! before the call reaches the tab, so a malformed query or a bad
//! `if_user_seq` fails at once with the reason. It also shapes the tab's
//! answer: a `user_intervened` refusal gets a `conflict` block that says
//! what the agent must do next. The name lists below are held equal to
//! the kit's own lists by `the_lists_match_the_lina_kit`.
//!
//! The design follows Makepad's `libs/a11y` tree and the `ui find`,
//! `ui act`, `ui diff` and `activity` commands of its remote protocol
//! (Makepad B.V., MIT License).
// r[impl a11y.tree.agent-tools]

use serde_json::{json, Value};

/// The actions a node can be asked to do (`action_short` in the kit).
pub const ACTIONS: &[&str] = &[
    "focus",
    "press",
    "toggle",
    "expand",
    "collapse",
    "increment",
    "decrement",
    "set_value",
    "select",
    "scroll_into_view",
    "replace_text",
];

/// Spellings the kit also reads as an action (`action_from_short`), and
/// the action each one means.
const ACTION_ALIASES: &[(&str, &str)] = &[
    ("click", "press"),
    ("tap", "press"),
    ("type", "set_value"),
    ("set", "set_value"),
];

/// The role names a query takes (`role_short` in the kit).
pub const ROLES: &[&str] = &[
    "document",
    "group",
    "article",
    "heading",
    "paragraph",
    "code",
    "button",
    "link",
    "checkbox",
    "switch",
    "slider",
    "textbox",
    "table",
    "row",
    "cell",
    "columnheader",
    "image",
    "canvas",
    "list",
    "listitem",
    "tab",
    "menuitem",
    "status",
    "generic",
];

/// Spellings the kit also reads as a role (`role_from_short`).
const ROLE_ALIASES: &[&str] = &["img", "field", "input", "textarea", "picture", "range"];

/// The state names a query takes (`STATE_NAMES` in the kit).
pub const STATES: &[&str] = &[
    "focusable",
    "focused",
    "disabled",
    "hidden",
    "selected",
    "expanded",
    "pressed",
    "read_only",
    "required",
    "busy",
    "editable",
    "offscreen",
    "invalid",
    "multiline",
];

/// Derived states the kit also reads (`state_on`, `query_parse`).
const STATE_ALIASES: &[&str] = &["enabled", "collapsed", "readonly", "visible"];

/// The keys of a query term (`query_parse` in the kit).
pub const KEYS: &[&str] = &[
    "role", "roles", "name", "value", "text", "state", "states", "action", "actions", "id",
    "class", "path", "in", "within", "at", "nth",
];

/// A longer query is refused before it reaches the tab.
pub const MAX_QUERY: usize = 512;
/// `memex_ui_find` answers this many nodes without `limit`.
pub const LIMIT_DEFAULT: u64 = 50;
/// The most nodes one `memex_ui_find` answers.
pub const LIMIT_MAX: u64 = 200;
/// The widget part of a node id has 36 bits (`UID_SPAN` in the kit).
const UID_SPAN: u64 = 1 << 36;
/// The highest part index of a node id (`PART_MAX` in the kit).
const PART_MAX: u64 = 65_535;
/// The query `memex_ui_act` uses when the call names no node.
pub const FOCUSED: &str = "state=focused";

/// The three tools' MCP entries.
pub fn tools() -> Vec<Value> {
    let page = json!({ "type": "string", "description": "the page by name; the tab opens it first. Default: the open page" });
    let q = json!({ "type": "string", "description": "a query: role=button name~=save state=focused,!disabled action=press value~=.. text~=.. id=1a2 class=field path=a.b in=x,y,w,h at=x,y nth=0, or a bare word; terms AND together" });
    vec![
        json!({
            "name": "memex_ui_find",
            "description": "Read the page's semantic UI tree, the one screen readers read: each node has an id (#1a2), a role, a name, a value, states, actions and bounds. Answers the nodes `q` matches (all with no `q`), in reading order, and `activity.user_seq`, the count of the person's inputs. Use the ids with memex_ui_act. Errors name the bad term.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "q": q.clone(),
                    "limit": { "type": "integer", "minimum": 1, "maximum": LIMIT_MAX, "description": "the most nodes to answer (default 50)" },
                    "page": page.clone(),
                },
            },
            "annotations": { "readOnlyHint": true },
        }),
        json!({
            "name": "memex_ui_act",
            "description": "Do one action on one node of the UI tree: by `node` id from memex_ui_find, or by a `q` that matches exactly one node (with neither, the focused node). Send `if_user_seq`, the activity.user_seq you read: when the person used the page since then, nothing runs and the answer is `{err:\"user_intervened\", applied:false}` with a `conflict.next` step. Read the page again before you retry. Answers the node after the action and what changed.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "node": { "type": "string", "description": "a node id from memex_ui_find, e.g. \"#1a2\" or \"#1a2.3\"" },
                    "q": q,
                    "action": { "type": "string", "enum": ACTIONS, "description": "default press; set_value needs `value`" },
                    "value": { "type": "string", "description": "set_value: the new value or text" },
                    "if_user_seq": { "type": "integer", "minimum": 0, "description": "refuse if the person's input count is no longer this" },
                    "page": page.clone(),
                },
            },
        }),
        json!({
            "name": "memex_ui_diff",
            "description": "What changed in the UI tree since your last memex_ui_diff with the same `mark`: changed nodes, removed ids and notes (focus, name, value, states, live announcements), with `counts`. The first call, or `reset`, answers the whole tree. Use it to follow the page without reading it all again.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mark": { "type": "string", "description": "your own cursor name (default \"agent\"); one per watcher" },
                    "reset": { "type": "boolean", "description": "answer the whole tree and restart the cursor" },
                    "page": page,
                },
            },
            "annotations": { "readOnlyHint": true },
        }),
    ]
}

/// Is `name` a ui tool of this module?
pub fn is_ui_tool(name: &str) -> bool {
    matches!(name, "memex_ui_find" | "memex_ui_act" | "memex_ui_diff")
}

/// Splits a query on spaces and keeps `name="Save as"` together. A
/// backslash keeps the next character. The same rule as `query_split`.
pub fn split_terms(q: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut quoted, mut escaped) = (false, false);
    for c in q.chars() {
        if escaped {
            cur.push(c);
            escaped = false;
            continue;
        }
        match c {
            '\\' => escaped = true,
            '"' => quoted = !quoted,
            ' ' | '\t' if !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if quoted || escaped {
        return Err("unterminated quote".into());
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    Ok(out)
}

/// Is `s` a node id: `#1a2`, `1a2` or `#1a2.3`?
pub fn is_node_id(s: &str) -> bool {
    let body = s.trim();
    let body = body.strip_prefix('#').unwrap_or(body);
    let (uid, part) = match body.split_once('.') {
        Some((u, p)) => (u, Some(p)),
        None => (body, None),
    };
    if uid.is_empty() || uid.len() > 9 || !uid.chars().all(|c| c.is_ascii_hexdigit()) {
        return false;
    }
    let Ok(n) = u64::from_str_radix(uid, 16) else {
        return false;
    };
    if n >= UID_SPAN {
        return false;
    }
    match part {
        None => true,
        Some(p) => p.parse::<u64>().map_or(false, |v| v <= PART_MAX),
    }
}

fn numbers(val: &str, want: usize, key: &str, shape: &str) -> Result<(), String> {
    let parts: Vec<&str> = val.split(',').collect();
    if parts.len() != want
        || parts
            .iter()
            .any(|p| p.trim().parse::<f64>().map_or(true, |f| !f.is_finite()))
    {
        return Err(format!("{key}= takes {shape}"));
    }
    Ok(())
}

/// Checks a query against the grammar and answers how many terms it has.
/// The tab runs the query; this refuses a malformed one at the bridge.
pub fn check_query(q: &str) -> Result<usize, String> {
    if q.len() > MAX_QUERY {
        return Err(format!("q is {} bytes; the most is {MAX_QUERY}", q.len()));
    }
    let terms = split_terms(q)?;
    for t in &terms {
        if let Some(id) = t.strip_prefix('#') {
            if !is_node_id(id) {
                return Err(format!("bad node id `{t}`"));
            }
            continue;
        }
        let (key, val) = match t.split_once("~=").or_else(|| t.split_once('=')) {
            Some(kv) => kv,
            None => continue,
        };
        if !KEYS.contains(&key) {
            return Err(format!("unknown key `{key}`; keys: role name value text state action id class path in at nth"));
        }
        match key {
            "role" | "roles" => {
                for r in val.split(',') {
                    let r = r.trim().to_ascii_lowercase();
                    if !ROLES.contains(&r.as_str()) && !ROLE_ALIASES.contains(&r.as_str()) {
                        return Err(format!("unknown role `{r}`; roles: {}", ROLES.join(" ")));
                    }
                }
            }
            "state" | "states" => {
                for s in val.split(',') {
                    let s = s.trim();
                    let s = s.strip_prefix('!').unwrap_or(s).to_ascii_lowercase();
                    if !STATES.contains(&s.as_str()) && !STATE_ALIASES.contains(&s.as_str()) {
                        return Err(format!(
                            "unknown state `{s}`; states: {} enabled collapsed visible",
                            STATES.join(" ")
                        ));
                    }
                }
            }
            "action" | "actions" => {
                for a in val.split(',') {
                    if action_name(a).is_none() {
                        return Err(format!(
                            "unknown action `{a}`; actions: {}",
                            ACTIONS.join(",")
                        ));
                    }
                }
            }
            "id" if !is_node_id(val) => return Err(format!("bad node id `{val}`")),
            "in" | "within" => numbers(val, 4, "in", "x,y,w,h")?,
            "at" => numbers(val, 2, "at", "x,y")?,
            "nth" if val.parse::<u64>().is_err() => return Err("nth= takes a count from 0".into()),
            _ => {}
        }
    }
    Ok(terms.len())
}

/// The action an action name means, aliases resolved.
pub fn action_name(a: &str) -> Option<&'static str> {
    let a = a.trim().to_ascii_lowercase();
    if let Some(found) = ACTIONS.iter().copied().find(|x| *x == a) {
        return Some(found);
    }
    ACTION_ALIASES
        .iter()
        .find(|(alias, _)| *alias == a)
        .map(|(_, action)| *action)
}

/// `if_user_seq`, when the call sends one: a whole number from 0. A
/// string, a fraction or a negative number is refused, so a careless
/// agent cannot disable the guard by sending a value the tab reads as
/// "none".
// r[impl a11y.tree.if-user-seq]
pub fn if_user_seq(a: &Value) -> Result<Option<u64>, String> {
    match a.get("if_user_seq") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_u64().map(Some).ok_or_else(|| {
            format!("if_user_seq: a whole number from 0, the activity.user_seq you read (got {v})")
        }),
    }
}

fn text_arg(a: &Value, key: &str) -> Result<Option<String>, String> {
    match a.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(v) => Err(format!("{key}: a string (got {v})")),
    }
}

/// The page a call names, when it names one.
fn page_of(a: &Value, out: &mut serde_json::Map<String, Value>) -> Result<(), String> {
    if let Some(p) = text_arg(a, "page")? {
        if !p.trim().is_empty() {
            out.insert("page".into(), json!(p.trim()));
        }
    }
    Ok(())
}

/// `memex_ui_find` → the app's `ui_find` args.
pub fn find_args(a: &Value) -> Result<Value, String> {
    let q = text_arg(a, "q")?
        .or(text_arg(a, "query")?)
        .unwrap_or_default();
    check_query(&q)?;
    let limit = match a.get("limit") {
        None | Some(Value::Null) => LIMIT_DEFAULT,
        Some(v) => v
            .as_u64()
            .filter(|n| (1..=LIMIT_MAX).contains(n))
            .ok_or_else(|| format!("limit: 1..{LIMIT_MAX} (got {v})"))?,
    };
    let mut out = serde_json::Map::new();
    out.insert("q".into(), json!(q));
    out.insert("limit".into(), json!(limit));
    page_of(a, &mut out)?;
    Ok(Value::Object(out))
}

/// `memex_ui_act` → the app's `ui_act` args. A call names its node by id
/// (`node`) or by a query (`q`); with neither it acts on the focused
/// node. `if_user_seq` passes through, checked.
pub fn act_args(a: &Value) -> Result<Value, String> {
    let mut out = serde_json::Map::new();
    let action = match text_arg(a, "action")? {
        None => "press",
        Some(s) => action_name(&s)
            .ok_or_else(|| format!("action: {} (got {})", ACTIONS.join("|"), json!(s)))?,
    };
    out.insert("action".into(), json!(action));
    let node = match a.get("node") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.trim().to_string()),
        // A bare number is a widget id in hex digits that JSON read as decimal.
        Some(v) => return Err(format!("node: a node id string such as \"#1a2\" (got {v})")),
    };
    match node {
        Some(n) if !n.is_empty() => {
            if !is_node_id(&n) {
                return Err(format!(
                    "node: bad node id `{n}`; ids look like #1a2 or #1a2.3"
                ));
            }
            out.insert("node".into(), json!(n));
        }
        _ => {
            let q = text_arg(a, "q")?
                .or(text_arg(a, "query")?)
                .unwrap_or_default();
            let q = if q.trim().is_empty() {
                FOCUSED.to_string()
            } else {
                q
            };
            check_query(&q)?;
            out.insert("q".into(), json!(q));
        }
    }
    // `set_value` without a value still routes: the tab refuses it with
    // `needs_value`, so each action in the schema can be called alone.
    if let Some(v) = text_arg(a, "value")?.or(text_arg(a, "text")?) {
        out.insert("value".into(), json!(v));
    }
    if let Some(seq) = if_user_seq(a)? {
        out.insert("if_user_seq".into(), json!(seq));
    }
    page_of(a, &mut out)?;
    Ok(Value::Object(out))
}

/// `memex_ui_diff` → the app's `ui_diff` args.
pub fn diff_args(a: &Value) -> Result<Value, String> {
    let mut out = serde_json::Map::new();
    let mark = text_arg(a, "mark")?.unwrap_or_else(|| "agent".into());
    if mark.trim().is_empty() || mark.len() > 64 {
        return Err("mark: 1 to 64 characters, one per watcher".into());
    }
    out.insert("mark".into(), json!(mark.trim()));
    match a.get("reset") {
        None | Some(Value::Null) => {}
        Some(Value::Bool(b)) => {
            out.insert("reset".into(), json!(b));
        }
        Some(v) => return Err(format!("reset: true or false (got {v})")),
    }
    page_of(a, &mut out)?;
    Ok(Value::Object(out))
}

/// A refusal because a person used the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// `user_intervened` or `user_interacting`.
    pub err: String,
    /// Whether the action ran before the person's input was seen.
    pub applied: bool,
    pub user_seq: Option<u64>,
    pub if_user_seq: Option<u64>,
}

/// The conflict in a tab's answer, if the answer is one.
pub fn conflict(answer: &Value) -> Option<Conflict> {
    let err = answer.get("err").and_then(Value::as_str)?;
    if err != "user_intervened" && err != "user_interacting" {
        return None;
    }
    Some(Conflict {
        err: err.to_string(),
        applied: answer
            .get("applied")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        user_seq: answer.get("user_seq").and_then(Value::as_u64),
        if_user_seq: answer.get("if_user_seq").and_then(Value::as_u64),
    })
}

/// What the agent does after a conflict, in one sentence.
pub fn next_step(c: &Conflict) -> String {
    match (c.err.as_str(), c.applied) {
        ("user_intervened", true) => "The action ran while the person used the page. Read the node with memex_ui_find before you repeat anything.".into(),
        ("user_intervened", false) => format!(
            "Nothing ran. The person used the page. Read it again with memex_ui_find, then send if_user_seq: {}.",
            c.user_seq.map_or("the new activity.user_seq".to_string(), |s| s.to_string())
        ),
        _ => "Nothing ran. The person is using the page now. Wait, or read activity.user_seq and send it as if_user_seq.".into(),
    }
}

/// The counts of a `ui_diff` answer.
pub fn diff_counts(answer: &Value) -> Value {
    let n = |k: &str| answer.get(k).and_then(Value::as_array).map_or(0, Vec::len);
    json!({
        "full": answer.get("full").and_then(Value::as_bool).unwrap_or(false),
        "changed": n("nodes"),
        "removed": n("removed"),
        "notes": n("notes"),
    })
}

/// The tab's answer as the tool returns it. A conflict gets a `conflict`
/// block with the next step; a diff gets its counts. The answer itself
/// is kept whole.
pub fn shape(tool: &str, mut answer: Value) -> Value {
    if !answer.is_object() {
        return answer;
    }
    if let Some(c) = conflict(&answer) {
        answer["conflict"] = json!({
            "kind": c.err,
            "applied": c.applied,
            "user_seq": c.user_seq,
            "if_user_seq": c.if_user_seq,
            "next": next_step(&c),
        });
    }
    if tool == "memex_ui_diff" && answer.get("ok").and_then(Value::as_bool) == Some(true) {
        answer["counts"] = diff_counts(&answer);
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The quoted strings in `src` between `start` and the next `end`.
    fn quoted_between(src: &str, start: &str, end: &str) -> Vec<String> {
        let at = src
            .find(start)
            .unwrap_or_else(|| panic!("the kit has no `{start}`"));
        let body = &src[at + start.len()..];
        let body = &body[..body
            .find(end)
            .unwrap_or_else(|| panic!("`{start}` has no `{end}`"))];
        body.split('"')
            .skip(1)
            .step_by(2)
            .map(str::to_string)
            .collect()
    }

    fn kit() -> String {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/memex/a11y-kit.lina");
        std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"))
    }

    // The bridge checks names against the kit's own lists, read from the
    // kit's source, so a role or action added there cannot be refused here.
    // r[verify a11y.tree.agent-tools]
    #[test]
    fn the_lists_match_the_lina_kit() {
        let src = kit();
        assert_eq!(
            quoted_between(&src, "fn role_short(r: Role) -> str {", "\n}\n"),
            ROLES
        );
        assert_eq!(
            quoted_between(&src, "fn action_short(a: Action) -> str {", "\n}\n"),
            ACTIONS
        );
        assert_eq!(
            quoted_between(&src, "const STATE_NAMES: [str] = [", "];"),
            STATES
        );
        let parse = quoted_between(&src, "fn query_parse(s: str) -> QueryParse {", "\n}\n");
        for k in KEYS {
            assert!(
                parse.iter().any(|q| q == k),
                "query_parse does not read key `{k}`"
            );
        }
        let aliases = quoted_between(&src, "fn role_from_short(name: str) -> Role? {", "\n}\n");
        for r in ROLE_ALIASES {
            assert!(
                aliases.iter().any(|q| q == r),
                "role_from_short does not read `{r}`"
            );
        }
        let acts = quoted_between(
            &src,
            "fn action_from_short(name: str) -> Action? {",
            "\n}\n",
        );
        for (a, action) in ACTION_ALIASES {
            assert!(
                acts.iter().any(|q| q == a),
                "action_from_short does not read `{a}`"
            );
            assert_eq!(action_name(a), Some(*action), "{a}");
        }
    }

    #[test]
    fn terms_split_on_spaces_and_keep_quotes() {
        assert_eq!(
            split_terms("role=button  name=\"Save as\"").unwrap(),
            ["role=button", "name=Save as"]
        );
        assert_eq!(
            split_terms("name=\"a \\\"b\\\"\"").unwrap(),
            ["name=a \"b\""]
        );
        assert_eq!(split_terms("").unwrap(), Vec::<String>::new());
        assert_eq!(
            split_terms("name=\"open").unwrap_err(),
            "unterminated quote"
        );
        assert_eq!(split_terms("x\\").unwrap_err(), "unterminated quote");
    }

    #[test]
    fn node_ids_are_hex_widgets_with_an_optional_part() {
        for ok in ["#1a2", "1a2", "#1A2.3", "#fffffffff", "#1.65535", "#0"] {
            assert!(is_node_id(ok), "{ok}");
        }
        for bad in [
            "",
            "#",
            "#xyz",
            "#1a2.",
            "#1a2.x",
            "#1.65536",
            "#1000000000",
            "#-1",
            "#1a2.3.4",
        ] {
            assert!(!is_node_id(bad), "{bad}");
        }
    }

    // r[verify a11y.tree.query]
    #[test]
    fn queries_are_checked_before_they_reach_the_tab() {
        assert_eq!(check_query("").unwrap(), 0);
        assert_eq!(
            check_query("role=button,link name~=sav state=focused,!disabled,visible nth=0")
                .unwrap(),
            4
        );
        assert_eq!(
            check_query("save #1a2 id=1a2.3 class=field path=a.b in=0,0,10,10 at=1.5,2").unwrap(),
            7
        );
        assert_eq!(
            check_query("action=click,set_value role=img,textbox").unwrap(),
            2
        );
        let cases = [
            ("role=spaceship", "unknown role `spaceship`"),
            ("state=sleepy", "unknown state `sleepy`"),
            ("action=fly", "unknown action `fly`"),
            ("colour=red", "unknown key `colour`"),
            ("#xyz", "bad node id `#xyz`"),
            ("id=nope", "bad node id `nope`"),
            ("in=1,2,3", "in= takes x,y,w,h"),
            ("in=1,2,3,NaN", "in= takes x,y,w,h"),
            ("at=a,b", "at= takes x,y"),
            ("nth=-1", "nth= takes a count from 0"),
            ("name=\"open", "unterminated quote"),
        ];
        for (q, want) in cases {
            let e = check_query(q).unwrap_err();
            assert!(e.starts_with(want), "{q}: {e}");
        }
        let long = "x".repeat(MAX_QUERY + 1);
        assert!(check_query(&long).unwrap_err().contains("the most is 512"));
    }

    #[test]
    fn find_args_default_the_limit_and_keep_the_page() {
        assert_eq!(
            find_args(&json!({})).unwrap(),
            json!({"q": "", "limit": 50})
        );
        assert_eq!(
            find_args(&json!({"query": "role=button", "limit": 5, "page": " garden "})).unwrap(),
            json!({"q": "role=button", "limit": 5, "page": "garden"})
        );
        assert!(find_args(&json!({"limit": 0}))
            .unwrap_err()
            .starts_with("limit: 1..200"));
        assert!(find_args(&json!({"limit": 201})).is_err());
        assert!(find_args(&json!({"limit": "5"})).is_err());
        assert!(find_args(&json!({"q": 5}))
            .unwrap_err()
            .starts_with("q: a string"));
        assert!(find_args(&json!({"q": "role=x"}))
            .unwrap_err()
            .starts_with("unknown role"));
    }

    // r[verify a11y.tree.if-user-seq]
    #[test]
    fn if_user_seq_is_a_whole_number_or_absent() {
        assert_eq!(if_user_seq(&json!({})).unwrap(), None);
        assert_eq!(if_user_seq(&json!({"if_user_seq": null})).unwrap(), None);
        assert_eq!(if_user_seq(&json!({"if_user_seq": 0})).unwrap(), Some(0));
        assert_eq!(if_user_seq(&json!({"if_user_seq": 41})).unwrap(), Some(41));
        for bad in [json!(-1), json!(1.5), json!("3"), json!(true), json!([1])] {
            let e = if_user_seq(&json!({ "if_user_seq": bad })).unwrap_err();
            assert!(e.starts_with("if_user_seq: a whole number"), "{bad}: {e}");
        }
    }

    // r[verify a11y.tree.act]
    #[test]
    fn act_args_name_one_node_and_one_action() {
        assert_eq!(
            act_args(&json!({"node": " #1a2.3 ", "action": "click", "if_user_seq": 7})).unwrap(),
            json!({"action": "press", "node": "#1a2.3", "if_user_seq": 7})
        );
        assert_eq!(
            act_args(
                &json!({"q": "role=slider", "action": "set_value", "text": "4", "page": "mixer"})
            )
            .unwrap(),
            json!({"action": "set_value", "q": "role=slider", "value": "4", "page": "mixer"})
        );
        // No node and no query: the focused node, pressed.
        assert_eq!(
            act_args(&json!({})).unwrap(),
            json!({"action": "press", "q": FOCUSED})
        );
        // set_value without a value reaches the tab, which refuses it.
        assert_eq!(
            act_args(&json!({"action": "set_value"})).unwrap(),
            json!({"action": "set_value", "q": FOCUSED})
        );
        // A node id wins over a query.
        assert_eq!(
            act_args(&json!({"node": "#2", "q": "role=x"})).unwrap()["node"],
            "#2"
        );
        let refusals = [
            (json!({"action": "fly"}), "action: focus|press"),
            (json!({"node": "#xyz"}), "node: bad node id"),
            (json!({"node": 418}), "node: a node id string"),
            (json!({"q": "role=x"}), "unknown role"),
            (
                json!({"node": "#2", "if_user_seq": "3"}),
                "if_user_seq: a whole number",
            ),
            (
                json!({"node": "#2", "if_user_seq": -2}),
                "if_user_seq: a whole number",
            ),
            (json!({"node": "#2", "value": 4}), "value: a string"),
        ];
        for (args, want) in refusals {
            let e = act_args(&args).unwrap_err();
            assert!(e.starts_with(want), "{args}: {e}");
        }
    }

    #[test]
    fn diff_args_take_a_mark_and_a_reset() {
        assert_eq!(diff_args(&json!({})).unwrap(), json!({"mark": "agent"}));
        assert_eq!(
            diff_args(&json!({"mark": "tests", "reset": true})).unwrap(),
            json!({"mark": "tests", "reset": true})
        );
        assert!(diff_args(&json!({"mark": ""})).is_err());
        assert!(diff_args(&json!({"mark": "m".repeat(65)})).is_err());
        assert!(diff_args(&json!({"reset": "yes"}))
            .unwrap_err()
            .starts_with("reset:"));
    }

    // The tab refuses a stale step with a structured answer; the bridge
    // keeps it and adds the next step, so the agent never retries blind.
    // r[verify a11y.tree.if-user-seq]
    #[test]
    fn a_user_intervened_answer_says_what_to_do_next() {
        let refused = json!({"ok": false, "err": "user_intervened", "applied": false, "user_seq": 9, "if_user_seq": 7});
        let c = conflict(&refused).unwrap();
        assert_eq!(
            c,
            Conflict {
                err: "user_intervened".into(),
                applied: false,
                user_seq: Some(9),
                if_user_seq: Some(7)
            }
        );
        let shaped = shape("memex_ui_act", refused.clone());
        assert_eq!(shaped["err"], "user_intervened", "the answer stays whole");
        assert_eq!(shaped["conflict"]["applied"], false);
        let next = shaped["conflict"]["next"].as_str().unwrap();
        assert!(
            next.starts_with("Nothing ran.") && next.contains("if_user_seq: 9"),
            "{next}"
        );
        // An action that ran while the person acted must not be repeated blind.
        let ran = json!({"ok": false, "err": "user_intervened", "applied": true, "user_seq": 10, "if_user_seq": 9});
        let next = shape("memex_ui_act", ran)["conflict"]["next"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(next.contains("before you repeat anything"), "{next}");
        // The quiet period without if_user_seq is a conflict too.
        let busy = json!({"ok": false, "err": "user_interacting", "applied": false, "user_seq": 3, "wait_ms": 1200});
        assert!(shape("memex_ui_act", busy)["conflict"]["next"]
            .as_str()
            .unwrap()
            .starts_with("Nothing ran. The person is using"));
        // Other answers carry no conflict.
        for other in [
            json!({"ok": true, "applied": true}),
            json!({"ok": false, "err": "no_match"}),
            json!("text"),
            json!(null),
        ] {
            assert!(conflict(&other).is_none(), "{other}");
            assert!(shape("memex_ui_act", other).get("conflict").is_none());
        }
    }

    // r[verify a11y.tree.diff]
    #[test]
    fn a_diff_answer_gets_its_counts() {
        let answer = json!({"ok": true, "full": false, "nodes": [{"id": "#2"}, {"id": "#3"}], "removed": ["#4"], "notes": ["name #2"]});
        let shaped = shape("memex_ui_diff", answer);
        assert_eq!(
            shaped["counts"],
            json!({"full": false, "changed": 2, "removed": 1, "notes": 1})
        );
        assert_eq!(shaped["nodes"][1]["id"], "#3");
        assert_eq!(
            diff_counts(&json!({"full": true})),
            json!({"full": true, "changed": 0, "removed": 0, "notes": 0})
        );
        // Only a diff answer gets counts.
        assert!(shape("memex_ui_find", json!({"ok": true, "nodes": []}))
            .get("counts")
            .is_none());
        assert!(
            shape("memex_ui_diff", json!({"ok": false, "err": "bad_query"}))
                .get("counts")
                .is_none()
        );
    }

    // r[verify a11y.tree.agent-tools]
    #[test]
    fn the_schemas_offer_what_the_checks_take() {
        let list = tools();
        let names: Vec<&str> = list.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["memex_ui_find", "memex_ui_act", "memex_ui_diff"]);
        let act = &list[1]["inputSchema"]["properties"];
        assert_eq!(act["action"]["enum"], json!(ACTIONS));
        assert_eq!(
            act["if_user_seq"],
            json!({"type": "integer", "minimum": 0, "description": "refuse if the person's input count is no longer this"})
        );
        assert!(
            list[1].get("annotations").is_none(),
            "ui_act changes the page"
        );
        for t in [&list[0], &list[2]] {
            assert_eq!(t["annotations"]["readOnlyHint"], true, "{}", t["name"]);
        }
        assert_eq!(
            list[0]["inputSchema"]["properties"]["limit"]["maximum"],
            LIMIT_MAX
        );
        // Every property a schema lists is one its check reads: a call
        // with all of them set to good values passes.
        let all = json!({"q": "role=button", "limit": 3, "page": "p"});
        assert!(find_args(&all).is_ok());
        let all = json!({"node": "#2", "q": "save", "action": "set_value", "value": "x", "if_user_seq": 1, "page": "p"});
        assert!(act_args(&all).is_ok());
        assert!(diff_args(&json!({"mark": "m", "reset": false, "page": "p"})).is_ok());
    }

    #[test]
    fn the_ui_tools_are_named() {
        for n in ["memex_ui_find", "memex_ui_act", "memex_ui_diff"] {
            assert!(is_ui_tool(n), "{n}");
        }
        assert!(!is_ui_tool("memex_ui") && !is_ui_tool("ui_find"));
    }
}
