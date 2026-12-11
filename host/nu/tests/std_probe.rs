// Host-side probe for std wiring — calls the same `nu_eval` the
// browser worker does, so parse failures print here with no e2e.
#[test]
fn std_assert_uses() {
    let mut hist: Vec<String> = vec![];
    let run = |src: &str, hist: &mut Vec<String>| {
        let hj = serde_json::to_string(&*hist).unwrap();
        let r = lit_nu::nu_eval("t", &hj, "{}", src);
        let v: serde_json::Value = serde_json::from_str(&r).unwrap();
        if v["committed"].as_bool().unwrap_or(false) {
            hist.push(src.to_string());
        }
        (v["committed"].as_bool().unwrap_or_default(), v["err"].clone(), v["out"].clone())
    };
    for src in [
        "use std/assert",
        "assert true",
        "assert equal 2 (1 + 1)",
        "assert str contains \"arst\" \"rs\"",
        "assert error {|| missing_command}",
        "def \"assert even\" [number: int] { assert ($number mod 2 == 0) }",
        "assert even 4",
        "use std/testing *",
        "use std/log",
        "use std/bench",
        "use std/config",
        "use std/dirs",
        "use std/util *",
        "use std/help",
        "use std/formats *",
        "use std/input *",
        "use std/iter *",
        "use std/math",
        "use std/xml",
        "use std/random",
        "use std/option",
        "use std/result",
        "use std/dt",
        "std assert true",
        "log warning \"hi\"",
        "Option.some 4 | describe",
        "pwd",
        "banner --short",
        "path add /tmp/bin",
        "help modules",
    ] {
        let (c, err, out) = run(src, &mut hist);
        eprintln!("{} {src}: out={:?} err={:?}", if c { "ok " } else { "ERR" },
            out.as_str().unwrap_or("").chars().take(60).collect::<String>(),
            err.as_str().unwrap_or("null").chars().take(220).collect::<String>());
    }
}

// `path exists` and `use` consult the vfs handed in `env.files` — a
// file, a dir prefix, a missing name, and a module whose export-env
// sets a var that survives the `use`.
#[test]
fn vfs_path_exists_and_export_env() {
    let env = r#"{"files":{"notes.txt":"hi","sub/mymod.nu":"export-env { $env.PROBE_SET = \"yes\" }\nexport def greet [] { \"hello\" }"}}"#;
    let mut hist: Vec<String> = vec![];
    let run = |src: &str, hist: &mut Vec<String>| {
        let hj = serde_json::to_string(&*hist).unwrap();
        let r = lit_nu::nu_eval("vfs-t", &hj, env, src);
        let v: serde_json::Value = serde_json::from_str(&r).unwrap();
        if v["committed"].as_bool().unwrap_or(false) {
            hist.push(src.to_string());
        }
        (v["committed"].as_bool().unwrap_or_default(), v["out"].clone(), v["err"].clone())
    };
    for (src, want_out) in [
        ("'notes.txt' | path exists", "true"),
        ("'nope.txt' | path exists", "false"),
        ("'sub' | path exists", "true"),
        ("'/' | path exists", "true"),
        // /tmp is part of every vfs — the .keep convention.
        ("'/tmp' | path exists", "true"),
        ("'/tmp' | path type", "dir"),
        ("use sub/mymod.nu *", ""),
        ("greet", "hello"),
        ("$env.PROBE_SET", "yes"),
    ] {
        let (c, out, err) = run(src, &mut hist);
        let got = out.as_str().unwrap_or("");
        assert!(
            c && got.trim() == want_out,
            "{src}: committed={c} out={got:?} err={err:?}"
        );
    }
}
