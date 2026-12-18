//! The value tweak tools: `memex_tweak_list`, `memex_tweak_diff`,
//! `memex_tweak_apply` and `memex_tweak_final`.
//!
//! A value site is one tunable literal of a code card: a field default
//! such as `pad: px = 12.0px`, a colour, an ease, a choice from an enum,
//! words or a bool. Its rules are Lina, in
//! `host/web/memex/valuesite-kit.lina`: the scan, the exact splice that
//! writes a value, and the sink that folds a gesture's edits into one
//! undo step. The person's inline controls and an agent's calls go
//! through that one sink, so they share one history.
//!
//! This module works at the bridge's edge. It checks a call's arguments
//! before the call reaches the tab, so a bad site id, kind, gesture or
//! `if_user_seq` fails at once with the reason. It also shapes the tab's
//! answer: a `user_intervened` refusal gets a `conflict` block that says
//! what the agent must do next, and a diff gets its counts. The name lists
//! below are held equal to the kit's own lists by
//! `the_lists_match_the_lina_kit`.
//!
//! The design follows Makepad's `libs/edit_values`, `libs/code_values`
//! and the tweaker's `tweak apply`, `tweak diff` and `tweak final`
//! commands (Makepad B.V., MIT License).
// r[impl tweak.agent-tools]

use serde_json::{json, Value};

/// The kinds a site can be (`kind_short` in the kit).
pub const KINDS: &[&str] = &["number", "color", "curve", "choice", "words", "bool"];

/// The app ops the tools route to (`TWEAK_OPS` in the kit).
pub const OPS: &[&str] = &["tweak_list", "tweak_apply", "tweak_diff", "tweak_final"];

/// What `memex_tweak_final` does with the open gesture (`FINAL_ACTIONS`).
pub const FINAL_ACTIONS: &[&str] = &["commit", "revert"];

/// The longest site id the bridge sends on.
pub const MAX_SITE: usize = 128;
/// The longest value the bridge sends on.
pub const MAX_VALUE: usize = 4096;
/// The highest gesture id: every id stays an exact JavaScript number.
pub const MAX_GESTURE: u64 = (1 << 53) - 1;

/// The four tools' MCP entries.
pub fn tools() -> Vec<Value> {
    let page = json!({ "type": "string", "description": "the page by name; the tab opens it first. Default: the open page" });
    let card = json!({ "type": "string", "description": "the code card's id. Default: the focused code card, else the first code card with a value site" });
    let seq = json!({ "type": "integer", "minimum": 0, "description": "refuse if the person's input count is no longer this (activity.user_seq from memex_ui_find or memex_tweak_list)" });
    vec![
        json!({
            "name": "memex_tweak_list",
            "description": "List the value sites of a code card: each tunable literal (a field default such as `pad: px = 12.0px`, a colour, an ease, a choice, words, a bool) with its id (`Button.pad`), kind, unit, range, step, choices and value. Answers `activity.user_seq` too. Use the ids with memex_tweak_apply.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "card": card.clone(),
                    "kind": { "type": "string", "enum": KINDS, "description": "only sites of this kind" },
                    "page": page.clone(),
                },
            },
            "annotations": { "readOnlyHint": true },
        }),
        json!({
            "name": "memex_tweak_apply",
            "description": "Write one value at one site, as an exact splice of its literal. `value` is what a person types: `14`, `+2`, `*1.5`, `0.5s` into a ms field, `#0af`, `EaseOut`, `toggle`, or words. With `done: false` the value shows live (preview) and adds no undo step; steps with the same `gesture` fold into one undo step, committed by the step with `done: true` (the default) or by memex_tweak_final. Send `if_user_seq`: when the person used the page since you read it, nothing runs and the answer is `{err:\"user_intervened\"}` with a `conflict.next` step.",
            "inputSchema": {
                "type": "object",
                "required": ["site", "value"],
                "properties": {
                    "site": { "type": "string", "description": "a site id from memex_tweak_list, e.g. \"Button.pad\"" },
                    "value": { "type": "string", "description": "the new value as a person types it" },
                    "done": { "type": "boolean", "description": "false: a live preview step; true (default): commit the gesture as one undo step" },
                    "gesture": { "type": "integer", "minimum": 1, "description": "the gesture this step belongs to (default: a new one). Reuse it for each live step of one change" },
                    "card": card.clone(),
                    "if_user_seq": seq.clone(),
                    "page": page.clone(),
                },
            },
        }),
        json!({
            "name": "memex_tweak_diff",
            "description": "What the tweaks changed: the ordered edit log since the baseline (each step, live ones marked), the same log coalesced (first old, last new value of each site), the open gesture and the undo count. Use it to report or check your changes without reading the card again.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "card": card.clone(),
                    "reset": { "type": "boolean", "description": "start a new baseline at the card's text now" },
                    "page": page.clone(),
                },
            },
            "annotations": { "readOnlyHint": true },
        }),
        json!({
            "name": "memex_tweak_final",
            "description": "End the open gesture: `commit` (default) keeps its last value as one undo step; `revert` returns the text to where the gesture began and adds no step. Answers the values that differ from the baseline (`changes`: id, kind, unit, old, new) and the undo count.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": FINAL_ACTIONS, "description": "commit (default) or revert" },
                    "card": card,
                    "if_user_seq": seq,
                    "page": page,
                },
            },
        }),
    ]
}

/// Is `name` a tweak tool of this module?
pub fn is_tweak_tool(name: &str) -> bool {
    matches!(
        name,
        "memex_tweak_list" | "memex_tweak_apply" | "memex_tweak_diff" | "memex_tweak_final"
    )
}

/// The op a tool routes to.
pub fn op_of(name: &str) -> Option<&'static str> {
    let short = name.strip_prefix("memex_")?;
    OPS.iter().copied().find(|op| *op == short)
}

/// Is `id` a site id: `Button.pad`, `speed` or `a#2`? Letters, digits,
/// `_`, `.` between names and an optional `#n` for a repeated name.
// r[impl tweak.site.resolve]
pub fn is_site_id(id: &str) -> bool {
    if id.is_empty() || id.len() > MAX_SITE {
        return false;
    }
    let (path, nth) = match id.split_once('#') {
        Some((p, n)) => (p, Some(n)),
        None => (id, None),
    };
    let names_ok = path.split('.').all(|seg| {
        !seg.is_empty()
            && seg.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !seg.starts_with(|c: char| c.is_ascii_digit())
    });
    let nth_ok = nth.map_or(true, |n| {
        !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) && n.parse::<u32>().is_ok()
    });
    names_ok && nth_ok
}

fn text_arg(a: &Value, key: &str) -> Result<Option<String>, String> {
    match a.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(v) => Err(format!("{key}: a string (got {v})")),
    }
}

fn bool_arg(a: &Value, key: &str) -> Result<Option<bool>, String> {
    match a.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(v) => Err(format!("{key}: true or false (got {v})")),
    }
}

/// `if_user_seq`, when sent: a whole number from 0, the same check as
/// `memex_ui_act`, so a careless value cannot turn the guard off.
// r[impl tweak.if-user-seq]
pub fn if_user_seq(a: &Value) -> Result<Option<u64>, String> {
    crate::ui::if_user_seq(a)
}

/// The card and page a call names, when it names them.
fn place(a: &Value, out: &mut serde_json::Map<String, Value>) -> Result<(), String> {
    for key in ["card", "page"] {
        if let Some(v) = text_arg(a, key)? {
            if !v.trim().is_empty() {
                out.insert(key.into(), json!(v.trim()));
            }
        }
    }
    Ok(())
}

/// `memex_tweak_list` → the app's `tweak_list` args.
pub fn list_args(a: &Value) -> Result<Value, String> {
    let mut out = serde_json::Map::new();
    if let Some(k) = text_arg(a, "kind")? {
        let k = k.trim().to_ascii_lowercase();
        let k = if k == "colour" {
            "color".to_string()
        } else {
            k
        };
        if !KINDS.contains(&k.as_str()) {
            return Err(format!("kind: {} (got {})", KINDS.join("|"), json!(k)));
        }
        out.insert("kind".into(), json!(k));
    }
    place(a, &mut out)?;
    Ok(Value::Object(out))
}

/// `memex_tweak_apply` → the app's `tweak_apply` args. `done` defaults
/// to true: one call is one committed undo step unless the agent asks
/// for a live preview.
// r[impl tweak.edit]
pub fn apply_args(a: &Value) -> Result<Value, String> {
    let mut out = serde_json::Map::new();
    let site = text_arg(a, "site")?.unwrap_or_default();
    let site = site.trim();
    if !is_site_id(site) {
        return Err(format!(
            "site: a site id from memex_tweak_list such as \"Button.pad\" (got {})",
            json!(site)
        ));
    }
    out.insert("site".into(), json!(site));
    let value = match a.get("value") {
        Some(Value::String(s)) => s.clone(),
        // A number or a bool reads as what a person would type.
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        None | Some(Value::Null) => return Err("value: the new value, as a person types it".into()),
        Some(v) => return Err(format!("value: a string (got {v})")),
    };
    if value.len() > MAX_VALUE {
        return Err(format!(
            "value is {} bytes; the most is {MAX_VALUE}",
            value.len()
        ));
    }
    out.insert("value".into(), json!(value));
    out.insert("done".into(), json!(bool_arg(a, "done")?.unwrap_or(true)));
    match a.get("gesture") {
        None | Some(Value::Null) => {}
        Some(v) => {
            let g = v
                .as_u64()
                .filter(|g| (1..=MAX_GESTURE).contains(g))
                .ok_or_else(|| format!("gesture: a whole number from 1 (got {v})"))?;
            out.insert("gesture".into(), json!(g));
        }
    }
    if let Some(seq) = if_user_seq(a)? {
        out.insert("if_user_seq".into(), json!(seq));
    }
    place(a, &mut out)?;
    Ok(Value::Object(out))
}

/// `memex_tweak_diff` → the app's `tweak_diff` args.
pub fn diff_args(a: &Value) -> Result<Value, String> {
    let mut out = serde_json::Map::new();
    if let Some(r) = bool_arg(a, "reset")? {
        out.insert("reset".into(), json!(r));
    }
    place(a, &mut out)?;
    Ok(Value::Object(out))
}

/// `memex_tweak_final` → the app's `tweak_final` args.
// r[impl tweak.final]
pub fn final_args(a: &Value) -> Result<Value, String> {
    let mut out = serde_json::Map::new();
    let action = text_arg(a, "action")?.unwrap_or_else(|| "commit".into());
    let action = action.trim().to_ascii_lowercase();
    if !FINAL_ACTIONS.contains(&action.as_str()) {
        return Err(format!(
            "action: {} (got {})",
            FINAL_ACTIONS.join("|"),
            json!(action)
        ));
    }
    out.insert("action".into(), json!(action));
    if let Some(seq) = if_user_seq(a)? {
        out.insert("if_user_seq".into(), json!(seq));
    }
    place(a, &mut out)?;
    Ok(Value::Object(out))
}

/// What the agent does after a conflict, in one sentence.
pub fn next_step(c: &crate::ui::Conflict) -> String {
    match (c.err.as_str(), c.applied) {
        ("user_intervened", true) => "The tweak ran while the person used the page. Read the values with memex_tweak_list before you change anything again.".into(),
        ("user_intervened", false) => format!(
            "Nothing ran. The person used the page. Read the values again with memex_tweak_list, then send if_user_seq: {}.",
            c.user_seq.map_or("the new activity.user_seq".to_string(), |s| s.to_string())
        ),
        _ => "Nothing ran. The person is using the page now. Wait, or read activity.user_seq and send it as if_user_seq.".into(),
    }
}

/// The counts of a `tweak_diff` answer.
pub fn diff_counts(answer: &Value) -> Value {
    let n = |k: &str| answer.get(k).and_then(Value::as_array).map_or(0, Vec::len);
    json!({
        "steps": n("log"),
        "sites": n("coalesced"),
        "undo": answer.get("undo").and_then(Value::as_u64).unwrap_or(0),
    })
}

/// The tab's answer as the tool returns it. A conflict gets a `conflict`
/// block with the next step; a diff gets its counts. The answer itself
/// is kept whole.
pub fn shape(tool: &str, mut answer: Value) -> Value {
    if !answer.is_object() {
        return answer;
    }
    if let Some(c) = crate::ui::conflict(&answer) {
        answer["conflict"] = json!({
            "kind": c.err,
            "applied": c.applied,
            "user_seq": c.user_seq,
            "if_user_seq": c.if_user_seq,
            "next": next_step(&c),
        });
    }
    if tool == "memex_tweak_diff" && answer.get("ok").and_then(Value::as_bool) == Some(true) {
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
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../web/memex/valuesite-kit.lina"
        );
        std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"))
    }

    // The bridge checks names against the kit's own lists, read from the
    // kit's source, so a kind or op added there cannot be refused here.
    // r[verify tweak.agent-tools]
    #[test]
    fn the_lists_match_the_lina_kit() {
        let src = kit();
        assert_eq!(
            quoted_between(&src, "fn kind_short(k: ValueKind) -> str {", "\n}\n"),
            KINDS
        );
        assert_eq!(
            quoted_between(&src, "const TWEAK_OPS: [str] = [", "];"),
            OPS
        );
        assert_eq!(
            quoted_between(&src, "const FINAL_ACTIONS: [str] = [", "];"),
            FINAL_ACTIONS
        );
        let aliases = quoted_between(
            &src,
            "fn kind_from_short(name: str) -> ValueKind? {",
            "\n}\n",
        );
        assert!(
            aliases.iter().any(|a| a == "colour"),
            "kind_from_short reads colour"
        );
    }

    #[test]
    fn site_ids_are_paths_with_an_optional_repeat() {
        for ok in [
            "Button.pad",
            "speed",
            "a#2",
            "Card.inner.gap",
            "_x",
            "LIMIT",
        ] {
            assert!(is_site_id(ok), "{ok}");
        }
        for bad in [
            "",
            ".pad",
            "Button.",
            "Button..pad",
            "a#",
            "a#x",
            "2fast",
            "Button.pad;drop",
            "a b",
            "a#1#2",
        ] {
            assert!(!is_site_id(bad), "{bad}");
        }
        assert!(!is_site_id(&"a".repeat(MAX_SITE + 1)));
    }

    #[test]
    fn list_args_take_a_kind_card_and_page() {
        assert_eq!(list_args(&json!({})).unwrap(), json!({}));
        assert_eq!(
            list_args(&json!({"kind": "Colour", "card": " c1 ", "page": "lab"})).unwrap(),
            json!({"kind": "color", "card": "c1", "page": "lab"})
        );
        assert!(list_args(&json!({"kind": "spaceship"}))
            .unwrap_err()
            .starts_with("kind: number|color"));
        assert!(list_args(&json!({"card": 4}))
            .unwrap_err()
            .starts_with("card: a string"));
    }

    // r[verify tweak.edit]
    #[test]
    fn apply_args_name_one_site_and_default_to_done() {
        assert_eq!(
            apply_args(&json!({"site": "Button.pad", "value": "+2"})).unwrap(),
            json!({"site": "Button.pad", "value": "+2", "done": true})
        );
        assert_eq!(
            apply_args(&json!({"site": " Button.fade ", "value": 300, "done": false, "gesture": 7, "if_user_seq": 3, "card": "c2"})).unwrap(),
            json!({"site": "Button.fade", "value": "300", "done": false, "gesture": 7, "if_user_seq": 3, "card": "c2"})
        );
        assert_eq!(
            apply_args(&json!({"site": "Button.round", "value": false})).unwrap()["value"],
            "false"
        );
        let refusals = [
            (json!({"value": "1"}), "site: a site id"),
            (json!({"site": "a b", "value": "1"}), "site: a site id"),
            (json!({"site": "a"}), "value: the new value"),
            (json!({"site": "a", "value": [1]}), "value: a string"),
            (
                json!({"site": "a", "value": "1", "done": "yes"}),
                "done: true or false",
            ),
            (
                json!({"site": "a", "value": "1", "gesture": 0}),
                "gesture: a whole number from 1",
            ),
            (
                json!({"site": "a", "value": "1", "gesture": 1.5}),
                "gesture: a whole number from 1",
            ),
            (
                json!({"site": "a", "value": "1", "if_user_seq": "3"}),
                "if_user_seq: a whole number",
            ),
        ];
        for (args, want) in refusals {
            let e = apply_args(&args).unwrap_err();
            assert!(e.starts_with(want), "{args}: {e}");
        }
        let long = "x".repeat(MAX_VALUE + 1);
        assert!(apply_args(&json!({"site": "a", "value": long}))
            .unwrap_err()
            .contains("the most is 4096"));
    }

    // r[verify tweak.final]
    #[test]
    fn final_args_commit_or_revert() {
        assert_eq!(final_args(&json!({})).unwrap(), json!({"action": "commit"}));
        assert_eq!(
            final_args(&json!({"action": "Revert", "if_user_seq": 0, "page": "lab"})).unwrap(),
            json!({"action": "revert", "if_user_seq": 0, "page": "lab"})
        );
        assert!(final_args(&json!({"action": "undo"}))
            .unwrap_err()
            .starts_with("action: commit|revert"));
        assert!(final_args(&json!({"if_user_seq": -1})).is_err());
        assert_eq!(
            diff_args(&json!({"reset": true})).unwrap(),
            json!({"reset": true})
        );
        assert!(diff_args(&json!({"reset": 1})).is_err());
    }

    // The tab refuses a stale step with a structured answer; the bridge
    // keeps it and adds the next step, so the agent never retries blind.
    // r[verify tweak.if-user-seq]
    #[test]
    fn a_user_intervened_answer_says_what_to_do_next() {
        let refused = json!({"ok": false, "err": "user_intervened", "applied": false, "user_seq": 9, "if_user_seq": 7});
        let shaped = shape("memex_tweak_apply", refused);
        assert_eq!(shaped["err"], "user_intervened", "the answer stays whole");
        let next = shaped["conflict"]["next"].as_str().unwrap();
        assert!(
            next.starts_with("Nothing ran.")
                && next.contains("memex_tweak_list")
                && next.contains("if_user_seq: 9"),
            "{next}"
        );
        let ran = json!({"ok": false, "err": "user_intervened", "applied": true, "user_seq": 10, "if_user_seq": 9});
        let next = shape("memex_tweak_final", ran)["conflict"]["next"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(next.contains("before you change anything again"), "{next}");
        for other in [
            json!({"ok": true}),
            json!({"ok": false, "err": "no_site"}),
            json!("x"),
        ] {
            assert!(shape("memex_tweak_apply", other).get("conflict").is_none());
        }
    }

    #[test]
    fn a_diff_answer_gets_its_counts() {
        let answer = json!({"ok": true, "log": [{"site": "a"}, {"site": "a"}, {"site": "b"}], "coalesced": [{"site": "a"}, {"site": "b"}], "undo": 1});
        assert_eq!(
            shape("memex_tweak_diff", answer)["counts"],
            json!({"steps": 3, "sites": 2, "undo": 1})
        );
        assert!(shape("memex_tweak_list", json!({"ok": true}))
            .get("counts")
            .is_none());
    }

    // r[verify tweak.agent-tools]
    #[test]
    fn the_schemas_offer_what_the_checks_take() {
        let list = tools();
        let names: Vec<&str> = list.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            [
                "memex_tweak_list",
                "memex_tweak_apply",
                "memex_tweak_diff",
                "memex_tweak_final"
            ]
        );
        for (name, op) in names.iter().zip(OPS) {
            assert_eq!(op_of(name), Some(*op));
            assert!(is_tweak_tool(name));
        }
        // Reads are marked read-only; apply and final change the card.
        for t in &list {
            let ro = t["annotations"]["readOnlyHint"] == true;
            let n = t["name"].as_str().unwrap();
            assert_eq!(
                ro,
                n == "memex_tweak_list" || n == "memex_tweak_diff",
                "{n}"
            );
        }
        assert_eq!(
            list[0]["inputSchema"]["properties"]["kind"]["enum"],
            json!(KINDS)
        );
        assert_eq!(
            list[3]["inputSchema"]["properties"]["action"]["enum"],
            json!(FINAL_ACTIONS)
        );
        assert_eq!(list[1]["inputSchema"]["required"], json!(["site", "value"]));
        // Every property a schema lists is one its check reads.
        assert!(list_args(&json!({"card": "c", "kind": "bool", "page": "p"})).is_ok());
        let all = json!({"site": "a", "value": "1", "done": false, "gesture": 2, "card": "c", "if_user_seq": 1, "page": "p"});
        assert!(apply_args(&all).is_ok());
        assert!(diff_args(&json!({"card": "c", "reset": false, "page": "p"})).is_ok());
        assert!(final_args(
            &json!({"action": "revert", "card": "c", "if_user_seq": 1, "page": "p"})
        )
        .is_ok());
        assert!(op_of("memex_tweak").is_none() && !is_tweak_tool("tweak_list"));
    }
}
