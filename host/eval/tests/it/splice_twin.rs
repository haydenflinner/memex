//! The splice fixture: eval's `splice_program` and the web's
//! `spliceIncludes` (assemble.ts) call one splice
//! (`literate_page::splice`), the web through wasm, which converts
//! offsets to string indices. Both read
//! `host/web/test/fixtures/splice-twin.json`, whose `want` strings are
//! the agreed output; the check lines at the end of
//! `web/memex/assemble.lina` are the other half.
//! `DSA_SPLICE_FIXTURE=write` rewrites the `want` and `missing` fields
//! from this side; read the diff by eye before you keep it.

use std::collections::HashMap;

fn fixture() -> serde_json::Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/test/fixtures/splice-twin.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

// r[verify include.twin]
// r[verify program.assembly.head]
#[test]
fn eval_splice_matches_the_shared_fixture() {
    let fx = fixture();
    let pages: HashMap<String, String> = fx["pages"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string()))
        .collect();
    let write = std::env::var("DSA_SPLICE_FIXTURE").as_deref() == Ok("write");
    let mut fx_out = fx.clone();
    let cases = fx["cases"].as_array().unwrap();
    assert!(cases.len() >= 10);
    for (k, c) in cases.iter().enumerate() {
        let name = c["name"].as_str().unwrap();
        let text = c["text"].as_str().unwrap();
        let pre_len = c["pre_len"].as_u64().unwrap() as usize;
        let selfname = c["self"].as_str().unwrap_or("");
        let sp = literate_eval::splice_program(text, pre_len, selfname, |n| {
            pages.get(&n.to_lowercase()).cloned()
        });
        if write {
            fx_out["cases"][k]["want"] = sp.src.clone().into();
            fx_out["cases"][k]["missing"] = sp.missing.clone().into();
            continue;
        }
        assert_eq!(sp.src, c["want"].as_str().unwrap(), "case {name:?}");
        let missing: Vec<String> = c["missing"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m.as_str().unwrap().to_string())
            .collect();
        assert_eq!(sp.missing, missing, "case {name:?} missing");
    }
    if write {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/test/fixtures/splice-twin.json");
        std::fs::write(path, serde_json::to_string_pretty(&fx_out).unwrap() + "\n").unwrap();
    }
}

/// The fixture's embed cases run: an embedded harness sees the page's
/// names, and a nested embed's import is hoisted.
// r[verify include.embed.place]
#[test]
fn the_fixture_s_embeds_run() {
    let fx = fixture();
    for name in ["an embed lands in place", "embeds nest and their imports hoist", "a use after code is still an import"] {
        let case = fx["cases"].as_array().unwrap().iter().find(|c| c["name"] == name).unwrap();
        let r = literate_eval::run_source(case["want"].as_str().unwrap());
        assert!(r.compile_error.is_none(), "{name}: {:?}", r.compile_error);
        assert!(
            !r.results.is_empty() && r.results.iter().all(|c| c.ok),
            "{name}: {:?}",
            r.results.iter().map(|c| &c.message).collect::<Vec<_>>()
        );
    }
}

/// An embed loop is refused by name: the strict splice returns the
/// chain, not a program.
// r[verify include.embed.loop]
#[test]
fn an_embed_loop_names_the_chain() {
    let pages = |n: &str| match n {
        "a" => Some("embed \"b\";\n".to_string()),
        "b" => Some("embed \"a\";\n".to_string()),
        _ => None,
    };
    let err = literate_eval::splice_includes("embed \"a\";\n", pages).unwrap_err();
    assert_eq!(err, ["embed loop: a → b → a; a page cannot embed itself"]);
}

/// C19: a page whose card block binds `ellipse` above `use "shapes";`.
/// The kit splices first, so its own `ellipse()` call still reaches
/// its `fn`. Before, the block made the include in-place and the kit
/// called the page's `let`: "'int' cannot be called".
// r[verify program.assembly.head]
#[test]
fn a_card_block_never_shadows_a_kit_fn_inside_the_kit() {
    let fx = fixture();
    let case = fx["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "a card block does not push a head include in place")
        .unwrap();
    let src = case["want"].as_str().unwrap();
    let shapes = src.find("//# page: shapes").unwrap();
    let block = src.find("let ellipse = 3").unwrap();
    assert!(shapes < block, "{src}");
    let r = literate_eval::run_source(src);
    assert!(r.compile_error.is_none(), "{:?}", r.compile_error);
    assert!(
        !r.results.is_empty() && r.results.iter().all(|c| c.ok),
        "{:?}",
        r.results.iter().map(|c| &c.message).collect::<Vec<_>>()
    );
}

fn rngkit(n: &str) -> Option<String> {
    (n == "rngkit").then(|| "fn roll() -> int { int::random(6) }\n".to_string())
}

/// C23: a `use` line with a `granting { … }` clause is an include. The
/// kit splices, and the compiler reads the clause from the page's text:
/// a grant that covers the kit's `rng` compiles and runs.
// r[verify include.syntax]
#[test]
fn a_granted_include_splices_and_runs() {
    let page = "use \"rngkit\" granting { rng };\n\ncheck roll() < 6\n";
    let src = literate_eval::splice_includes(page, rngkit).unwrap();
    assert!(src.contains("//# page: rngkit"), "{src}");
    let r = literate_eval::run_source(&src);
    assert!(r.compile_error.is_none(), "{:?}", r.compile_error);
    assert!(
        !r.results.is_empty() && r.results.iter().all(|c| c.ok),
        "{:?}",
        r.results.iter().map(|c| &c.message).collect::<Vec<_>>()
    );
}

/// C23 for an embed: `embed "…" granting { … }` bounds every item the
/// embedded page declares and its top level, which runs here. A grant
/// that covers its `rng` compiles; a narrower one is refused by the
/// page's name, with the first `fn` that escapes it.
// r[verify include.embed.grant]
#[test]
fn an_embed_grant_bounds_the_embedded_page() {
    let page = "embed \"rngkit\" granting { rng };\n\ncheck roll() < 6\n";
    let src = literate_eval::splice_includes(page, rngkit).unwrap();
    let r = literate_eval::run_source(&src);
    assert!(r.compile_error.is_none(), "{:?}", r.compile_error);
    let page = "embed \"rngkit\" granting {};\n\ncheck roll() < 6\n";
    let src = literate_eval::splice_includes(page, rngkit).unwrap();
    let err = literate_eval::run_source(&src).compile_error.unwrap_or_default();
    assert!(err.contains("rngkit") && err.contains("roll"), "{err}");
    // the top level counts too
    let kit = |n: &str| (n == "dicekit").then(|| "let first = int::random(6)\n".to_string());
    let page = "embed \"dicekit\" granting {};\n\nlet n = first\n";
    let src = literate_eval::splice_includes(page, kit).unwrap();
    let err = literate_eval::run_source(&src).compile_error.unwrap_or_default();
    assert!(err.contains("dicekit") && err.to_lowercase().contains("rng"), "{err}");
}

/// C23: a grant narrower than the kit's needs is refused by name, with
/// the missing effect (`mimas.use.page.grant-check`), now that the kit
/// is spliced at all. Before, the line was no include and the author saw
/// "could not find a value for 'first'". The pinned compiler bounds the
/// kit's top-level code by the grant, so the kit draws at top level.
// r[verify lina.use.page.grant-check]
#[test]
fn a_narrow_grant_is_refused_by_name() {
    let kit = |n: &str| (n == "dicekit").then(|| "let first = int::random(6)\n".to_string());
    let page = "use \"dicekit\" granting {};\n\nlet n = first\n";
    let src = literate_eval::splice_includes(page, kit).unwrap();
    let r = literate_eval::run_source(&src);
    let err = r.compile_error.unwrap_or_default();
    assert!(err.contains("dicekit") && err.to_lowercase().contains("rng"), "{err}");
    let ok = "use \"dicekit\" granting { rng };\n\nlet n = first\ncheck n < 6\n";
    let src = literate_eval::splice_includes(ok, kit).unwrap();
    let r = literate_eval::run_source(&src);
    assert!(r.compile_error.is_none(), "{:?}", r.compile_error);
}
