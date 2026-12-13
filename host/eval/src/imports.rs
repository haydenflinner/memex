//! CLI and browser imports keep the same definitions and initializers.
pub use parse::imports::{foreign_law_lines, slice, waiting};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{run_source, splice_includes};

    fn spliced(own: &str, pages: &[(&str, &str)]) -> String {
        splice_includes(own, |n| {
            pages
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(n))
                .map(|(_, v)| v.to_string())
        })
        .unwrap()
    }

    fn kept_text(src: &str) -> Vec<String> {
        src.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect()
    }

    // r[verify use.defs.items]
    #[test]
    fn a_used_page_brings_definitions_not_checks_or_examples() {
        let kit = "fn double(n: int) -> int { n * 2 }\nstruct P { x: int }\nconst K = 3\nlet example = double(21)\ncheck example == 42\ncheck double(1) == 3\nprint(example)\n";
        let src = spliced(
            "use \"kit\";\nlet mine = double(K)\ncheck mine == 6\n",
            &[("kit", kit)],
        );
        let sliced = slice(&src);
        assert_eq!(sliced.len(), src.len(), "blanking keeps offsets");
        assert_eq!(sliced.lines().count(), src.lines().count());
        let text = kept_text(&sliced);
        assert!(text.iter().any(|l| l.starts_with("fn double")));
        assert!(text.iter().any(|l| l.starts_with("struct P")));
        assert!(text.iter().any(|l| l.starts_with("const K")));
        assert!(!sliced.contains("let example"), "{sliced}");
        assert!(
            !sliced.contains("double(1) == 3"),
            "the kit's check is the kit's"
        );
        assert!(!sliced.contains("print(example)"));
        // the importer's own check runs, the kit's failing one does not
        let rep = run_source(&src);
        assert!(rep.ok(), "{}", rep.summary());
        assert_eq!(rep.results.len(), 1);
    }

    // r[verify use.defs.lets]
    #[test]
    fn a_let_stays_when_the_importer_or_a_definition_reaches_it() {
        let kit = "let base = 10\nlet table = [base, base + 1]\nfn at(i: int) -> int { table[i] }\nlet shown = 99\nlet unused = 5\nlet asked = 7\n";
        let src = spliced(
            "use \"kit\";\ncheck at(1) == 11\ncheck asked == 7\n",
            &[("kit", kit)],
        );
        let sliced = slice(&src);
        assert!(
            sliced.contains("let base = 10"),
            "through `table`, read by `fn at`"
        );
        assert!(sliced.contains("let table"));
        assert!(sliced.contains("let asked = 7"), "the importer reads it");
        assert!(!sliced.contains("let shown"));
        assert!(!sliced.contains("let unused"));
        assert!(run_source(&src).ok());
    }

    // r[verify use.defs.lets]
    #[test]
    fn a_statement_that_writes_a_kept_name_stays() {
        // florilegium-kit's shape: a top-level call sets the globals a fn reads
        let kit = "let hue = 0.0\nfn set_hue(h: float) { hue = h }\nset_hue(0.5)\nfn tone() -> float { hue * 2.0 }\nlet demo = 0\nfor i in 0 .. 3 { demo = demo + i }\nlet xs = []\nxs.push(4)\nfn first() -> int { xs[0] }\n";
        let src = spliced(
            "use \"kit\";\ncheck tone() == 1.0\ncheck first() == 4\n",
            &[("kit", kit)],
        );
        let sliced = slice(&src);
        assert!(sliced.contains("set_hue(0.5)"), "{sliced}");
        assert!(sliced.contains("xs.push(4)"));
        assert!(!sliced.contains("let demo"));
        assert!(
            !sliced.contains("for i in"),
            "it writes only an unkept name"
        );
        let rep = run_source(&src);
        assert!(rep.ok(), "{}", rep.summary());
    }

    // r[verify use.defs.effects]
    #[test]
    fn code_that_waits_for_the_importer_does_not_run_through_use() {
        // hw2-run's shape: a harness whose loop reads the page's names
        let harness = "let made = Thing::new()\ncheck made.n == WHO\nlet idle = 1\n";
        let own = "struct Thing { n: int }\nimpl Thing { fn new() -> Thing { Thing { n = 3 } } }\nconst WHO = 3\nuse \"harness\";\n";
        let src = spliced(own, &[("harness", harness)]);
        let sliced = slice(&src);
        assert!(!sliced.contains("let made"), "{sliced}");
        assert!(!sliced.contains("check made.n == WHO"));
        // the gate reads the whole splice, before the slice
        let raw = crate::splice_program(own, 0, "", |n| (n == "harness").then(|| harness.to_string())).src;
        let lines: Vec<usize> = waiting(&raw).into_iter().map(|(_, l)| l).collect();
        let made = raw.lines().position(|l| l.starts_with("let made")).unwrap() + 1;
        assert_eq!(lines, [made, made + 1], "the gate's list names both");
        let rep = run_source(&src);
        assert!(rep.ok(), "{}", rep.summary());
        assert!(rep.results.is_empty());
    }

    // r[verify include.embed.whole]
    #[test]
    fn an_embedded_page_comes_whole() {
        let harness = "let made = Thing::new()\ncheck made.n == WHO\nlet idle = 1\ncheck idle == 1\n";
        let own = "struct Thing { n: int }\nimpl Thing { fn new() -> Thing { Thing { n = 3 } } }\nconst WHO = 3\nembed \"harness\";\n";
        let src = spliced(own, &[("harness", harness)]);
        assert_eq!(slice(&src), src, "nothing blanked");
        assert!(waiting(&src).is_empty());
        let rep = run_source(&src);
        assert!(rep.ok(), "{}", rep.summary());
        assert_eq!(rep.results.len(), 2, "its checks run here");
    }

    #[test]
    fn a_page_without_includes_is_unchanged() {
        let own = "let a = 1\ncheck a == 1\n";
        assert_eq!(slice(own), own);
        assert!(foreign_law_lines(own).is_empty());
    }

    // r[verify use.laws]
    #[test]
    fn pact_laws_run_on_the_importers_impls_only() {
        let kit = "pact Twice {\n  fn twice(self) -> int\n  check |x| x.twice() mod 2 == 0\n}\nenum Kit { A, B }\nimpl Twice for Kit { fn twice(self) -> int { 2 } }\n";
        let own = "use \"kit\";\nenum Mine { C, D }\nimpl Twice for Mine { fn twice(self) -> int { 3 } }\n";
        let src = spliced(own, &[("kit", kit)]);
        let rep = run_source(&src);
        let names: Vec<&str> = rep.results.iter().map(|r| r.check.name.as_str()).collect();
        assert_eq!(names.len(), 1, "{names:?}");
        assert!(names[0].contains("for Mine"), "{names:?}");
        // the law fails on the importer's impl, on the importer's line
        assert!(!rep.results[0].ok);
        let impl_line = src
            .lines()
            .position(|l| l.starts_with("impl Twice for Mine"))
            .unwrap()
            + 1;
        assert_eq!(rep.results[0].check.line, impl_line);
        // and the kit's own page still checks its own impl
        let alone = run_source(kit);
        assert_eq!(alone.results.len(), 1);
        assert!(alone.results[0].check.name.contains("for Kit"));
    }
}
