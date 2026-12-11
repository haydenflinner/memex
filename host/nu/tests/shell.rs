//! Integration smoke tests for the literate shell. The wasm exports
//! run natively (the crate is also an rlib), so `nu_eval`/`nu_complete`
//! can be driven directly. Vendored nu-command test mods only compile
//! under cfg(test) inside the lib; external tests keep them off.

use serde_json::Value;

/// A bare-bones env: one page, its vfs files, cards of several kinds,
/// one `alice/`-namespaced workspace page.
fn env_json(files: &[(&str, &str)]) -> String {
    let f: serde_json::Map<String, Value> = files
        .iter()
        .map(|(n, t)| (n.to_string(), Value::String(t.to_string())))
        .collect();
    serde_json::json!({
        "page": "test",
        "cards": [
            {"id": "c-code", "kind": "code", "x": 0, "y": 0, "w": 10, "h": 10, "text": "check 1 = 1"},
            {"id": "c-prose", "kind": "prose", "x": 0, "y": 0, "w": 10, "h": 10, "text": "hello"},
            {"id": "c1", "kind": "shell", "x": 0, "y": 0, "w": 10, "h": 10, "text": ""},
        ],
        "pages": [{"name": "alice/hw1", "src": "check 1 + 1 = 2"}],
        "files": f,
    })
    .to_string()
}

fn nu_eval(id: &str, history: &[&str], env: &str, input: &str) -> Value {
    let h = serde_json::to_string(history).unwrap_or_default();
    serde_json::from_str(&lit_nu::nu_eval(id, &h, env, input)).unwrap_or_default()
}

#[test]
fn init_and_source_from_vfs() {
    let env = env_json(&[
        ("init.nu", "def greets [] { 'hi from init' }"),
        ("lib/util.nu", "export def shout [] { 'HI' }"),
    ]);
    // init.nu ran on first eval.
    let r = nu_eval("c1", &[], &env, "greets");
    assert_eq!(r["out"], "hi from init", "{:?}", r["err"]);
    // `source` resolves a literal vfs path through virtual paths.
    let r = nu_eval("c1", &[], &env, "source lib/util.nu; shout");
    assert_eq!(r["out"], "HI", "{:?}", r["err"]);
    // PWD-relative: `cd lib` then `source util.nu` rewrites to the
    // registered path.
    nu_eval("c1", &[], &env, "cd lib");
    let r = nu_eval("c1", &[], &env, "source util.nu; shout");
    assert_eq!(r["out"], "HI", "{:?}", r["err"]);
    // `use` on a module file.
    let r = nu_eval("c1", &[], &env, "use /lib/util.nu *; shout");
    assert_eq!(r["out"], "HI", "{:?}", r["err"]);
}

#[test]
fn pages_as_directories() {
    let env = env_json(&[]);
    // Root listing shows full names, the gradebook `where name =~`
    // flow depends on it. PWD is session-shared, so check this first.
    let r = nu_eval("c1", &[], &env, "ls");
    let out = r["out"].as_str().unwrap_or_default();
    assert!(out.contains("alice/hw1"), "{out}");
    let r = nu_eval("c1", &[], &env, "cd alice");
    assert!(r["err"].is_null(), "{:?}", r["err"]);
    let r = nu_eval("c1", &[], &env, "ls");
    let out = r["out"].as_str().unwrap_or_default();
    assert!(out.contains("hw1"), "{out}");
    assert!(!out.contains("alice/"), "{out}");
    let r = nu_eval("c1", &[], &env, "open hw1");
    assert_eq!(r["out"], "check 1 + 1 = 2", "{:?}", r["err"]);
}

#[test]
fn present_and_card_verbs_push_fx() {
    let env = env_json(&[]);
    let r = nu_eval("c1", &[], &env, "[{a: 1, b: 2}] | present t");
    let fx = &r["fx"][0];
    assert_eq!(fx["kind"], "present");
    assert_eq!(fx["card_kind"], "data");
    assert_eq!(fx["name"], "t");
    let text = fx["text"].as_str().unwrap_or_default();
    assert!(text.contains("a,b"), "{text}");

    let r = nu_eval("c1", &[], &env, "eval c-code --save res");
    assert_eq!(r["fx"][0]["kind"], "eval");
    assert_eq!(r["fx"][0]["id"], "c-code");

    let r = nu_eval("c1", &[], &env, "edit c-prose 'new text'");
    assert_eq!(r["fx"][0]["kind"], "card_set");
    assert_eq!(r["fx"][0]["text"], "new text");

    // Shell cards are refused.
    let r = nu_eval("c1", &[], &env, "edit c1 'oops'");
    let err = r["err"].as_str().unwrap_or_default();
    assert!(err.contains("won't edit"), "{err}");

    // r[verify shell.doc]
    let r = nu_eval("c1", &[], &env, "doc size");
    assert_eq!(r["fx"][0]["kind"], "doc_size");
    let r = nu_eval("c1", &[], &env, "doc trim");
    assert_eq!(r["fx"][0]["kind"], "doc_trim");
    let r = nu_eval("c1", &[], &env, "doc burn");
    let err = r["err"].as_str().unwrap_or_default();
    assert!(err.contains("doc size"), "{err}");

    let r = nu_eval("c1", &[], &env, "pin c-prose --x 10 --w 100");
    assert_eq!(r["fx"][0]["kind"], "card_layout");
    assert_eq!(r["fx"][0]["x"], 10.0);

    let r = nu_eval("c1", &[], &env, "fetch https://x.test/a.csv data.csv");
    assert_eq!(r["fx"][0]["kind"], "fetch");
    assert_eq!(r["fx"][0]["save"], "data.csv");
    assert_eq!(r["fx"][0]["bytes"], serde_json::Value::Null);

    let r = nu_eval(
        "c1",
        &[],
        &env,
        "fetch --bytes 40mb https://x.test/big.pgn chess.pgn",
    );
    assert_eq!(r["fx"][0]["kind"], "fetch");
    assert_eq!(r["fx"][0]["bytes"], 40_000_000);
    let r = nu_eval("c1", &[], &env, "fetch -b 1000 https://x.test/a.csv");
    assert_eq!(r["fx"][0]["url"], "https://x.test/a.csv");
    assert_eq!(r["fx"][0]["bytes"], 1000);

    let r = nu_eval("c1", &[], &env, "watch 'cards | length'");
    assert_eq!(r["fx"][0]["kind"], "watch");
    assert_eq!(r["fx"][0]["src"], "cards | length");
}

#[test]
fn cards_verb_lists_env() {
    let env = env_json(&[]);
    let r = nu_eval("c1", &[], &env, "cards | length");
    assert_eq!(r["out"], "3", "{:?}", r["err"]);
    let r = nu_eval("c1", &[], &env, "cards | get 0.id");
    assert_eq!(r["out"], "c-code", "{:?}", r["err"]);
}

/// The lit-nu ↔ host wire contract, `wire.json`: every fx `kind` this
/// side emits and every env key it reads is named there, and nothing
/// the contract promises is missing here. The host's fx dispatch is
/// asserted from its side in `host/web/test/nuwire.test.ts` — a rename
/// on either side breaks a test on the other.
// r[verify shell.env]
#[test]
fn wire_contract() {
    use std::collections::BTreeSet;
    let wire: Value = serde_json::from_str(include_str!("../wire.json")).unwrap();
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/nina_cmds.rs"))
        .unwrap();

    let emitted: BTreeSet<String> = {
        let mut s = BTreeSet::new();
        let mut rest = src.as_str();
        while let Some(i) = rest.find("\"kind\": \"") {
            rest = &rest[i + 9..];
            let end = rest.find('"').unwrap();
            s.insert(rest[..end].to_string());
        }
        s
    };
    let promised: BTreeSet<String> = wire["fx"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert_eq!(
        emitted, promised,
        "fx kinds drifted from wire.json — emitted {emitted:?}, contract {promised:?}"
    );

    // Every env key read: `env_list(env, "x")`/`env_list(&env, "x")`
    // and `get_data_by_key("x")`, across the files that touch the env.
    let read: BTreeSet<String> = {
        let mut s = BTreeSet::new();
        for file in ["src/nina_cmds.rs", "src/session.rs", "src/env.rs"] {
            let src = std::fs::read_to_string(format!("{}/{file}", env!("CARGO_MANIFEST_DIR")))
                .unwrap();
            let mut rest = src.as_str();
            while let Some(i) = rest.find("env_list(") {
                rest = &rest[i + 9..];
                let Some(q) = rest[..20].find('"') else { break };
                rest = &rest[q + 1..];
                s.insert(rest[..rest.find('"').unwrap()].to_string());
            }
            let mut rest = src.as_str();
            while let Some(i) = rest.find("get_data_by_key(\"") {
                rest = &rest[i + 17..];
                s.insert(rest[..rest.find('"').unwrap()].to_string());
            }
        }
        s
    };
    let env_keys: BTreeSet<String> = wire["env"]["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k.as_str().unwrap().to_string())
        .collect();
    for k in &read {
        assert!(env_keys.contains(k), "reads env key {k} the contract lacks");
    }
}

#[test]
fn save_serializes_structured_by_extension() {
    // The nubook pipelines lesson: `open` parses, `update` rewrites a
    // nested record, `save` dispatches on the extension like real nu.
    let toml = "[package]\nname = \"demo\"\n\n[workspace.dependencies]\nbase64 = \"0.21.0\"\n";
    let env = env_json(&[("Cargo.toml", toml)]);
    let r = nu_eval(
        "c1",
        &[],
        &env,
        "open Cargo.toml | update workspace.dependencies.base64 0.24.2 | save Cargo_new.toml",
    );
    assert!(r["err"].is_null(), "{:?}", r["err"]);
    let fx = &r["fx"][0];
    assert_eq!(fx["kind"], "vfs_save");
    assert_eq!(fx["name"], "Cargo_new.toml");
    let text = fx["text"].as_str().unwrap_or_default();
    assert!(text.contains("base64 = \"0.24.2\""), "{text}");
    // Structured input to a name with no known `to <ext>` still errors.
    let r = nu_eval("c1", &[], &env, "{a: 1} | save notes.dat");
    assert!(
        r["err"]
            .as_str()
            .unwrap_or_default()
            .contains("save writes text"),
        "{:?}",
        r["err"]
    );
}

#[test]
fn errors_render_carets() {
    let env = env_json(&[]);
    let r = nu_eval("c1", &[], &env, "ls | where ==");
    let err = r["err"].as_str().unwrap_or_default();
    assert!(err.contains('^'), "{err}");
}

#[test]
fn completions_and_transient() {
    let env = env_json(&[("lib/util.nu", "def f [] {1}")]);
    // Command position.
    let r: Value =
        serde_json::from_str(&lit_nu::nu_complete("c1", &env, "so", 2)).unwrap_or_default();
    let labels: Vec<&str> = r["options"]
        .as_array()
        .map(|o| o.iter().filter_map(|o| o["label"].as_str()).collect())
        .unwrap_or_default();
    assert!(labels.iter().any(|l| l.starts_with("so")), "{labels:?}");
    // File-arg position.
    let r: Value =
        serde_json::from_str(&lit_nu::nu_complete("c1", &env, "open lib/", 9)).unwrap_or_default();
    let labels: Vec<&str> = r["options"]
        .as_array()
        .map(|o| o.iter().filter_map(|o| o["label"].as_str()).collect())
        .unwrap_or_default();
    assert!(labels.contains(&"lib/util.nu"), "{labels:?}");
    // Transient eval doesn't commit.
    let r: Value = serde_json::from_str(&lit_nu::nu_eval_transient("c1", "[]", &env, "21 * 2"))
        .unwrap_or_default();
    assert_eq!(r["out"], "42");
}

#[test]
fn tables_stay_rectangular() {
    // `from md` rows carry multi-line text; wide and tab chars too.
    let md = "# demo\n\nA line with `open` reads these,\n`save` — 日本\twide.\n";
    let env = env_json(&[("README.md", md)]);
    let r = nu_eval("c1", &[], &env, "open README.md | select element content");
    let raw = r["out"].as_str().unwrap_or_default();
    assert!(raw.contains("\x1b[1;32m"), "nu-table colors kept: {raw:?}");
    let out = &nu_utils::strip_ansi_string_likely(raw.to_string());
    assert!(out.starts_with('╭'), "{out}\n{:?}", r["err"]);
    let w: Vec<usize> = out
        .lines()
        .map(unicode_width::UnicodeWidthStr::width)
        .collect();
    assert!(w.iter().all(|&x| x == w[0]), "ragged table:\n{out}");
    // `#` sits in the index column, not one past it.
    let bar = |l: &str| l.chars().position(|c| c == '│');
    let col2 = |l: &str| bar(&l[l.find('│').unwrap_or(0) + '│'.len_utf8()..]);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(col2(lines[1]), col2(lines[3]), "{out}");
}

#[test]
fn open_finds_a_shipped_page_by_its_bare_name() {
    // `open lphw-43` from the root: the page is `lphw/lphw-43`, and a
    // bare name finds it the way a `use` or a link does
    let env = env_json(&[]);
    let r = nu_eval("bare-open", &[], &env, "open hw1");
    assert_eq!(r["out"], "check 1 + 1 = 2", "{:?}", r["err"]);
}
