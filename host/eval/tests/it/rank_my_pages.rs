//! `use "pagerank-paper"` brings in the paper's definitions, not its
//! examples and checks (use.defs). rank-my-pages wants only `graph`,
//! `step` and `pagerank`; the paper's worked examples and their checks
//! run on the paper's own page.

use std::path::PathBuf;

fn web() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../web"))
}

/// A .memex's ```lina cells joined, as chapter.ts's parseChapter joins
/// the code cards.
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

/// rank-my-pages with what the host supplies written in: a small link
/// table for `data("page-links")`, and the `find` widget's empty text.
fn rank_my_pages() -> (String, String) {
    let paper = lit_code("lessons/pagerank.memex");
    let own = lit_code("lessons/rank-my-pages.memex")
        .replacen(
            "use \"pagerank-paper\";\n",
            "use \"pagerank-paper\";\nlet find = \"\"\n",
            1,
        )
        .replace(
            "data(\"page-links\")!",
            "table { src, dst\n    \"a\", \"b\"\n    \"b\", \"c\"\n    \"c\", \"a\"\n    \"d\", \"a\"\n}",
        );
    (own, paper)
}

// r[verify use.defs.items]
#[test]
fn rank_my_pages_runs_without_the_papers_checks() {
    let (own, paper) = rank_my_pages();
    let src =
        literate_eval::splice_includes(&own, |n| (n == "pagerank-paper").then(|| paper.clone()))
            .unwrap();
    let rep = literate_eval::run_source(&src);
    assert!(
        !rep.has_compile_error(),
        "{}",
        rep.compile_error.unwrap_or_default()
    );
    assert!(rep.top_level_error.is_none(), "{:?}", rep.top_level_error);
    // the paper has checks; none of them runs here
    assert!(paper.lines().any(|l| l.starts_with("check ")));
    assert_eq!(rep.results.len(), 0, "{}", rep.summary());
    // the paper's worked examples are gone, its functions stay
    assert!(!src.contains("let pr = pagerank(web)"));
    assert!(src.contains("fn pagerank(links: DataFrame) -> Ranked"));
}
