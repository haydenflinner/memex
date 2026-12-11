// The egraphs book. Patterson's "proofs by diagrams, part 1" as a
// literate edition. The kit compiles, its checks pass (the congruence
// closure really does compute gcd over the 2..8×2..8 square), and the
// guide's livelits draw: the squares proof frames, the move chips, the
// monoid loops with class colors. `cargo test -p literate-eval --test
// it -- egraphs::`

use std::path::PathBuf;

fn web() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../web"))
}

fn spliced(rel: &str) -> String {
    let own = std::fs::read_to_string(web().join(rel)).unwrap();
    let pages: std::collections::HashMap<String, String> =
        ["games/img.lina", "lessons/palette.lina", "lessons/egraphs-kit.lina"]
            .iter()
            .map(|p| {
                let path = web().join(p);
                (
                    path.file_stem().unwrap().to_string_lossy().to_lowercase(),
                    std::fs::read_to_string(&path).unwrap(),
                )
            })
            .collect();
    literate_eval::splice_includes(&own, |n| pages.get(&n.to_lowercase()).cloned())
        .unwrap_or_else(|m| panic!("{rel}: missing include {m:?}"))
}

#[test]
fn kit_compiles_and_checks() {
    let rep = literate_eval::run_source(&spliced("lessons/egraphs-kit.lina"));
    assert!(
        !rep.has_compile_error(),
        "{}",
        rep.compile_error.unwrap_or_default()
    );
    assert!(
        rep.failed() == 0 && rep.check_count() >= 10,
        "{}/{} checks failed: {:?}",
        rep.failed(),
        rep.check_count(),
        rep.results
            .iter()
            .filter(|r| !r.ok)
            .map(|r| (r.check.line, &r.message))
            .collect::<Vec<_>>()
    );
}

// A .memex's mimas cells concat into the page's compile (chapter.ts's
// parseChapter: `code` cards join, everything else is prose). Extract
// them the same way, ```lina fences only.
fn lit_code(rel: &str) -> String {
    let src = std::fs::read_to_string(web().join(rel)).unwrap();
    let mut out = String::new();
    let mut in_mimas = false;
    for line in src.lines() {
        if !in_mimas && line.trim() == "```lina" || line.trim() == "```lina" {
            in_mimas = true;
        } else if in_mimas && line.trim() == "```" {
            in_mimas = false;
            out.push('\n');
        } else if in_mimas {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

// The whole guide compiles: its code cells over the kit (draw prims,
// Drag pacts, the prose-side bindings). `use "egraphs-kit"` splices.
#[test]
fn guide_code_compiles() {
    let own = lit_code("lessons/egraphs.memex");
    let pages: std::collections::HashMap<String, String> =
        ["games/img.lina", "lessons/palette.lina", "lessons/egraphs-kit.lina"]
            .iter()
            .map(|p| {
                let path = web().join(p);
                (
                    path.file_stem().unwrap().to_string_lossy().to_lowercase(),
                    std::fs::read_to_string(&path).unwrap(),
                )
            })
            .collect();
    let src = literate_eval::splice_includes(&own, |n| pages.get(&n.to_lowercase()).cloned())
        .unwrap_or_else(|m| panic!("egraphs.memex: missing include {m:?}"));
    let rep = literate_eval::run_source(&src);
    assert!(
        !rep.has_compile_error(),
        "{}",
        rep.compile_error.unwrap_or_default()
    );
}

// The livelit structs the guide binds. Each must answer `draw` with
// real prims, since the page's figures are these values rendered.
#[test]
fn figures_draw() {
    let kit = spliced("lessons/egraphs-kit.lina");
    for (name, tail) in [
        (
            "sqstep",
            "struct _T { i: int }\nimpl Draw for _T { fn draw(self) -> [Img] { draw_diag(sq_frames()[self.i].d, true, \"\", (0.0px, 0.0px)) } }\nlet sqstep = _T { i = 3 };",
        ),
        (
            "mono",
            "let tr = mono_trace(3, 5);\nlet mono = draw_mono(3, 5, tr[2]);",
        ),
    ] {
        let src = format!("{kit}\n{tail}");
        let rep = literate_eval::run_source(&src);
        assert!(!rep.has_compile_error(), "{name}: {}", rep.summary());
    }
}
