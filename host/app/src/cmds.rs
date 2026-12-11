//! Named host verbs. Needle fills these from a spoken line; keywords cover
//! the same tools when Needle is not installed.

use serde::{Deserialize, Serialize};

use crate::tools::{self, BRUSHES, PALETTE};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Call {
    pub name: String,
    #[serde(default)]
    pub arguments: serde_json::Value,
}

pub fn tools_json() -> String {
    serde_json::json!([
        {
            "type": "function",
            "function": {
                "name": "set_color",
                "description": "Set the paint color. Names match the on-canvas chips: orange, teal, ivory, red, blue, gold, ink, white.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "color": {
                            "type": "string",
                            "enum": ["orange", "teal", "ivory", "red", "blue", "gold", "ink", "white"]
                        }
                    },
                    "required": ["color"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "set_brush",
                "description": "Load a paint-core brush: Ink Pen, Charcoal, Airbrush, Calligraphy, Rough Ink, Hair, Sponge, Smooth Watercolor, Rough Watercolor.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "brush": { "type": "string" }
                    },
                    "required": ["brush"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "set_size",
                "description": "Set brush thickness in pixels (about 3 to 70).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "px": { "type": "integer" }
                    },
                    "required": ["px"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "bump_size",
                "description": "Make the brush thicker or thinner by one step.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "dir": { "type": "integer", "enum": [-1, 1] }
                    },
                    "required": ["dir"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "set_erase",
                "description": "Turn the eraser on or off.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "on": { "type": "boolean" }
                    },
                    "required": ["on"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "add_layer",
                "description": "Add a new raster paint layer.",
                "parameters": { "type": "object", "properties": {} }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "cycle_layer",
                "description": "Switch which layer is being painted.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "dir": { "type": "integer", "enum": [-1, 1] }
                    },
                    "required": ["dir"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "toggle_mask",
                "description": "Paint the active layer's mask, or switch back to the layer.",
                "parameters": { "type": "object", "properties": {} }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "fit_view",
                "description": "Fit the canvas in the window.",
                "parameters": { "type": "object", "properties": {} }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "type_mode",
                "description": "Switch to typing into the source.",
                "parameters": { "type": "object", "properties": {} }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "draw_mode",
                "description": "Switch to drawing on the canvas.",
                "parameters": { "type": "object", "properties": {} }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "move_mode",
                "description": "Switch to the move tool. Drag ink, pasted images, or extra layers. Ink records a layer offset; pastes record a new xy.",
                "parameters": { "type": "object", "properties": {} }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "text_mode",
                "description": "Switch to the text tool. Click the canvas to place a text object, type, Enter commits.",
                "parameters": { "type": "object", "properties": {} }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "lined_mode",
                "description": "Toggle lined paper: ruled guides plus automatic per-line ink reading.",
                "parameters": { "type": "object", "properties": {
                    "on": { "type": "boolean", "description": "Force on (true) or off (false); omitted toggles." }
                } }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "run_checks",
                "description": "Compile and run the page checks.",
                "parameters": { "type": "object", "properties": {} }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "undo",
                "description": "Undo the last edit (document snapshot).",
                "parameters": { "type": "object", "properties": {} }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "redo",
                "description": "Redo the last undone edit.",
                "parameters": { "type": "object", "properties": {} }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "save",
                "description": "Save the page to disk.",
                "parameters": { "type": "object", "properties": {} }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "checkpoint",
                "description": "Save a named checkpoint (frontier hash + snapshot + thumbnail) that you can jump back to later.",
                "parameters": { "type": "object", "properties": {} }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "show_checkpoints",
                "description": "Show the list of saved checkpoints.",
                "parameters": { "type": "object", "properties": {} }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "restore_checkpoint",
                "description": "Jump back to a saved checkpoint. If hash is omitted, restore the most recent one.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "hash": { "type": "string" }
                    }
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "set_pen",
                "description": "Switch the active pen. Comment is the orange diagram layer (never parsed). Code is the teal source layer.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "pen": { "type": "string", "enum": ["comment", "code"] }
                    },
                    "required": ["pen"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "set_layer_visible",
                "description": "Show or hide a layer. Names: comments, code, or an extra layer such as layer 1.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "layer": { "type": "string" },
                        "visible": { "type": "boolean" }
                    },
                    "required": ["layer", "visible"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "recognize_ink",
                "description": "Read the handwritten strokes on the code layer with OCR. The recognized text appears on the canvas for review before it is spliced into the source.",
                "parameters": { "type": "object", "properties": {} }
            }
        }
    ])
    .to_string()
}

/// Needle if the binary is on disk, otherwise the keyword router.
pub fn resolve(text: &str) -> (Vec<Call>, &'static str) {
    match needle(text) {
        Ok(calls) if !calls.is_empty() => (calls, "needle"),
        _ => (route(text), "words"),
    }
}

pub fn needle(text: &str) -> Result<Vec<Call>, String> {
    let bin = needle_bin().ok_or_else(|| "needle not installed".to_string())?;
    let model = needle_model().ok_or_else(|| "needle3.cact missing".to_string())?;
    let dir = std::env::temp_dir();
    let tools_path = dir.join("literate-needle-tools.json");
    std::fs::write(&tools_path, tools_json()).map_err(|e| e.to_string())?;
    let out = std::process::Command::new(&bin)
        .args([
            "--model",
            &model.to_string_lossy(),
            "--tools",
            &tools_path.to_string_lossy(),
            "--prompt",
            text,
        ])
        .output()
        .map_err(|e| format!("needle: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("needle exited: {err}"));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_needle(&stdout).ok_or_else(|| "needle returned no calls".into())
}

pub fn parse_needle(raw: &str) -> Option<Vec<Call>> {
    let json = extract_json(raw)?;
    if let Ok(v) = serde_json::from_str::<NeedleDoc>(json) {
        if let Some(calls) = v.function_calls {
            return Some(calls);
        }
    }
    if let Ok(calls) = serde_json::from_str::<Vec<Call>>(json) {
        return Some(calls);
    }
    None
}

fn extract_json(s: &str) -> Option<&str> {
    let bytes = s.as_bytes();
    let start = bytes.iter().position(|b| *b == b'{' || *b == b'[')?;
    let open = bytes[start];
    let close = if open == b'{' { b'}' } else { b']' };
    let mut depth = 0i32;
    for (i, b) in bytes[start..].iter().enumerate() {
        if *b == open {
            depth += 1;
        } else if *b == close {
            depth -= 1;
            if depth == 0 {
                return std::str::from_utf8(&bytes[start..start + i + 1]).ok();
            }
        }
    }
    None
}

#[derive(Deserialize)]
struct NeedleDoc {
    function_calls: Option<Vec<Call>>,
}

fn needle_bin() -> Option<std::path::PathBuf> {
    if let Ok(p) = std::env::var("LITERATE_NEEDLE") {
        let p = std::path::PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let cached = cache_dir().join("needle/needle");
    if cached.is_file() {
        return Some(cached);
    }
    which("needle")
}

fn needle_model() -> Option<std::path::PathBuf> {
    if let Ok(p) = std::env::var("LITERATE_NEEDLE_MODEL") {
        let p = std::path::PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let cached = cache_dir().join("needle/needle3.cact");
    if cached.is_file() {
        return Some(cached);
    }
    if let Some(bin) = needle_bin() {
        if let Some(dir) = bin.parent() {
            let next = dir.join("needle3.cact");
            if next.is_file() {
                return Some(next);
            }
        }
    }
    None
}

pub fn cache_dir() -> std::path::PathBuf {
    if let Ok(p) = std::env::var("LITERATE_CACHE") {
        return std::path::PathBuf::from(p);
    }
    let home = std::env::var_os("HOME").unwrap_or_else(|| ".".into());
    std::path::PathBuf::from(home).join(".cache/literate")
}

fn which(name: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).find_map(|dir| {
        let p = dir.join(name);
        p.is_file().then_some(p)
    })
}

/// Cheap spoken-word router so a missing Needle binary still does something.
pub fn route(text: &str) -> Vec<Call> {
    let t = fold(text);
    let mut calls = Vec::new();

    if has_any(&t, &["undo that", "undo", "go back"]) {
        calls.push(call("undo", serde_json::json!({})));
    }
    if has_any(&t, &["redo"]) {
        calls.push(call("redo", serde_json::json!({})));
    }
    if has_any(&t, &["save the page", "save page", "save"]) {
        calls.push(call("save", serde_json::json!({})));
    }
    if has_any(
        &t,
        &[
            "restore checkpoint",
            "restore the checkpoint",
            "jump to checkpoint",
        ],
    ) {
        calls.push(call("restore_checkpoint", serde_json::json!({})));
    } else if has_any(&t, &["show checkpoints", "list checkpoints"]) {
        calls.push(call("show_checkpoints", serde_json::json!({})));
    } else if has_any(
        &t,
        &["take a checkpoint", "save a checkpoint", "checkpoint"],
    ) {
        calls.push(call("checkpoint", serde_json::json!({})));
    }
    if has_any(&t, &["comment pen", "comments pen", "switch to comments"]) {
        calls.push(call("set_pen", serde_json::json!({ "pen": "comment" })));
    } else if has_any(&t, &["code pen", "switch to code"]) {
        calls.push(call("set_pen", serde_json::json!({ "pen": "code" })));
    }
    if let Some((layer, visible)) = match_layer_visible(&t) {
        calls.push(call(
            "set_layer_visible",
            serde_json::json!({ "layer": layer, "visible": visible }),
        ));
    }
    if let Some(brush) = match_brush(&t) {
        calls.push(call("set_brush", serde_json::json!({ "brush": brush })));
    }
    if let Some(color) = match_color(&t) {
        let color_is_in_brush = calls.iter().any(|c| {
            c.name == "set_brush"
                && arg_str(c, "brush")
                    .map(|b| fold(&b).contains(color))
                    .unwrap_or(false)
        });
        if !color_is_in_brush {
            calls.push(call("set_color", serde_json::json!({ "color": color })));
        }
    }
    if has_any(&t, &["eraser", "erase", "rub out", "rubout"]) {
        calls.push(call("set_erase", serde_json::json!({ "on": true })));
    } else if has_any(&t, &["stop erasing", "paint mode", "draw mode"]) {
        calls.push(call("set_erase", serde_json::json!({ "on": false })));
    }
    if has_any(&t, &["thicker", "bigger brush", "larger brush"]) {
        calls.push(call("bump_size", serde_json::json!({ "dir": 1 })));
    } else if has_any(&t, &["thinner", "smaller brush", "finer"]) {
        calls.push(call("bump_size", serde_json::json!({ "dir": -1 })));
    }
    if has_any(&t, &["new layer", "add layer"]) {
        calls.push(call("add_layer", serde_json::json!({})));
    }
    if has_any(&t, &["next layer"]) {
        calls.push(call("cycle_layer", serde_json::json!({ "dir": 1 })));
    } else if has_any(&t, &["previous layer", "last layer"]) {
        calls.push(call("cycle_layer", serde_json::json!({ "dir": -1 })));
    }
    if t.contains("mask") {
        calls.push(call("toggle_mask", serde_json::json!({})));
    }
    if has_any(&t, &["fit view", "fit canvas", "reset view"]) {
        calls.push(call("fit_view", serde_json::json!({})));
    }
    if has_any(&t, &["type mode", "start typing", "text mode"]) {
        calls.push(call("type_mode", serde_json::json!({})));
    } else if has_any(&t, &["move tool", "move mode", "move the layer"]) {
        calls.push(call("move_mode", serde_json::json!({})));
    } else if has_any(&t, &["draw mode", "start drawing"]) {
        calls.push(call("draw_mode", serde_json::json!({})));
    }
    if has_any(&t, &["run checks", "run tests", "run it"]) {
        calls.push(call("run_checks", serde_json::json!({})));
    }
    if has_any(
        &t,
        &[
            "read the ink",
            "read ink",
            "recognize the ink",
            "recognize ink",
            "recognize handwriting",
            "transcribe the ink",
            "transcribe ink",
        ],
    ) {
        calls.push(call("recognize_ink", serde_json::json!({})));
    }
    calls
}

fn call(name: &str, arguments: serde_json::Value) -> Call {
    Call {
        name: name.into(),
        arguments,
    }
}

fn fold(text: &str) -> String {
    text.to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn has_any(text: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| text.contains(n))
}

fn match_layer_visible(text: &str) -> Option<(String, bool)> {
    let visible = if has_any(text, &["hide", "turn off"]) {
        false
    } else if has_any(text, &["show", "turn on", "unhide"]) {
        true
    } else {
        return None;
    };
    if has_any(text, &["comments", "comment layer"]) {
        return Some(("comments".into(), visible));
    }
    if has_any(text, &["code layer"]) || (text.contains("code") && !text.contains("pen")) {
        return Some(("code".into(), visible));
    }
    extra_layer_name(text).map(|layer| (layer, visible))
}

fn extra_layer_name(text: &str) -> Option<String> {
    for n in 1..20 {
        let want = format!("layer {n}");
        if text.contains(&want) {
            return Some(want);
        }
    }
    None
}

fn match_color(text: &str) -> Option<&'static str> {
    PALETTE
        .iter()
        .map(|(_, name)| *name)
        .find(|name| text.contains(name))
}

fn match_brush(text: &str) -> Option<&'static str> {
    let mut names: Vec<&'static str> = BRUSHES.to_vec();
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    names.into_iter().find(|name| text.contains(&fold(name)))
}

pub fn arg_str(call: &Call, key: &str) -> Option<String> {
    call.arguments.get(key).and_then(|v| {
        v.as_str()
            .map(|s| s.to_string())
            .or_else(|| v.as_i64().map(|n| n.to_string()))
            .or_else(|| v.as_f64().map(|n| n.to_string()))
            .or_else(|| v.as_bool().map(|b| b.to_string()))
    })
}

pub fn arg_bool(call: &Call, key: &str) -> Option<bool> {
    call.arguments.get(key).and_then(|v| {
        v.as_bool().or_else(|| match v.as_str() {
            Some("true") | Some("on") => Some(true),
            Some("false") | Some("off") => Some(false),
            _ => None,
        })
    })
}

pub fn arg_i32(call: &Call, key: &str) -> Option<i32> {
    call.arguments.get(key).and_then(|v| {
        v.as_i64()
            .map(|n| n as i32)
            .or_else(|| v.as_f64().map(|n| n as i32))
            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
    })
}

pub fn set_color_named(tools: &mut tools::Tools, name: &str) -> bool {
    let want = fold(name);
    if let Some(i) = PALETTE.iter().position(|(_, n)| *n == want) {
        tools.set_swatch(i);
        true
    } else {
        false
    }
}

pub fn set_brush_named(tools: &mut tools::Tools, name: &str) -> bool {
    let want = fold(name);
    if let Some(i) = BRUSHES.iter().position(|n| fold(n) == want) {
        tools.brush = i;
        true
    } else if let Some(i) = BRUSHES.iter().position(|n| fold(n).contains(&want)) {
        tools.brush = i;
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orange_charcoal_becomes_two_calls() {
        let calls = route("orange charcoal please");
        assert!(calls.iter().any(|c| c.name == "set_color"), "{calls:?}");
        assert!(calls.iter().any(|c| c.name == "set_brush"), "{calls:?}");
    }

    #[test]
    fn ink_pen_wins_over_ink_color() {
        let calls = route("switch to the ink pen");
        assert!(calls.iter().any(|c| c.name == "set_brush"));
        assert!(!calls.iter().any(|c| c.name == "set_color"));
    }

    #[test]
    fn erase_and_thicker() {
        let calls = route("erase with a thicker brush");
        assert!(calls.iter().any(|c| c.name == "set_erase"));
        assert!(calls.iter().any(|c| c.name == "bump_size"));
    }

    #[test]
    fn parse_function_calls_object() {
        let raw = r#"noise {"function_calls":[{"name":"set_color","arguments":{"color":"teal"}}]}"#;
        let calls = parse_needle(raw).unwrap();
        assert_eq!(calls[0].name, "set_color");
        assert_eq!(arg_str(&calls[0], "color").as_deref(), Some("teal"));
    }

    #[test]
    fn undo_save_and_comment_pen() {
        let calls = route("undo that and save");
        assert!(calls.iter().any(|c| c.name == "undo"), "{calls:?}");
        assert!(calls.iter().any(|c| c.name == "save"), "{calls:?}");
        let calls = route("comment pen");
        assert_eq!(arg_str(&calls[0], "pen").as_deref(), Some("comment"));
    }

    #[test]
    fn checkpoint_voice_verbs() {
        let take = route("take a checkpoint");
        assert!(take.iter().any(|c| c.name == "checkpoint"), "{take:?}");
        let show = route("show checkpoints");
        assert!(
            show.iter().any(|c| c.name == "show_checkpoints"),
            "{show:?}"
        );
        assert!(!show.iter().any(|c| c.name == "checkpoint"), "{show:?}");
        let restore = route("restore checkpoint");
        assert!(
            restore.iter().any(|c| c.name == "restore_checkpoint"),
            "{restore:?}"
        );
    }

    #[test]
    fn hide_comments_shows_code() {
        let hide = route("hide comments");
        assert!(hide.iter().any(|c| {
            c.name == "set_layer_visible"
                && arg_str(c, "layer").as_deref() == Some("comments")
                && arg_bool(c, "visible") == Some(false)
        }));
        let show = route("show the code layer");
        assert!(show.iter().any(|c| {
            c.name == "set_layer_visible" && arg_str(c, "layer").as_deref() == Some("code")
        }));
        let pen = route("code pen");
        assert!(pen.iter().any(|c| c.name == "set_pen"));
        assert!(!pen.iter().any(|c| c.name == "set_layer_visible"));
    }
}
