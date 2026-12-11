// A failing top-level statement stops only what reads its names: the
// rest of the page runs, the failure sits on its line, and each statement
// or check it took with it says which name it needed.
// r[verify program.fault.isolate]
use literate_eval::{live_draws_full, live_echoes, run_source};

const PAGE: &str = "let a = 1;\nlet b = [1][3];\nlet c = a + 1;\nlet d = b + 1;\nfn uses_d() -> int { d }\nlet e = c * 10;\n";

#[test]
fn the_rest_of_the_page_runs_past_a_failed_let() {
    let echoes = live_echoes(PAGE).expect("the page compiles");
    let shown: Vec<(usize, &str)> = echoes.iter().map(|e| (e.line, e.text.as_str())).collect();
    assert_eq!(shown, [(1, "1"), (3, "2"), (6, "20")], "{echoes:?}");
    let (_, prints) = live_draws_full(PAGE).expect("the page compiles");
    let warned: Vec<(usize, bool)> = prints
        .iter()
        .map(|p| (p.line, p.text.contains("not run")))
        .collect();
    assert_eq!(warned, [(2, false), (4, true)], "{prints:?}");
    assert!(prints[1].text.contains("`b`"), "{}", prints[1].text);
}

#[test]
fn checks_that_need_a_failed_let_say_so() {
    let src = format!("{PAGE}check c == 2\ncheck d == 0\ncheck e == 20\n");
    let report = run_source(&src);
    let got: Vec<(bool, &str)> = report
        .results
        .iter()
        .map(|r| (r.ok, r.message.as_str()))
        .collect();
    assert_eq!(got.len(), 3, "{got:?}");
    assert!(got[0].0 && got[2].0, "{got:?}");
    assert!(
        !got[1].0 && got[1].1.contains("not run") && got[1].1.contains("`b`"),
        "{got:?}"
    );
    assert!(report.top_level_error.is_some());
}

#[test]
fn a_fault_inside_a_called_fn_blames_the_calling_statement() {
    let src = "fn boom(n: int) -> int { [n][5] }\nlet x = boom(1);\nlet y = 3;\nlet z = x + y;\n";
    let echoes = live_echoes(src).expect("the page compiles");
    let shown: Vec<(usize, &str)> = echoes.iter().map(|e| (e.line, e.text.as_str())).collect();
    assert_eq!(shown, [(3, "3")], "{echoes:?}");
}
