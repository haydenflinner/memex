//! The write trace — `trace::instrument` splices `tr::w` probes into a
//! page, the run fills the `Writes` fixture, `tr::frame()` hands it back
//! as a `DataFrame` `query { }` filters. See `eval/src/trace.rs`.

use literate_eval::trace;
use literate_eval::Inspect;

/// r[verify lina.trace]
#[test]
fn let_and_set_writes_record_in_order() {
    let rows = trace::exec_trace("let a = 1;\nlet b = a + 1;\na = 40;\nlet c = a * 2;").unwrap();
    let got: Vec<(&str, &str, &str)> = rows
        .iter()
        .map(|r| (r.kind.as_str(), r.name.as_str(), r.text.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("let", "a", "1"),
            ("let", "b", "2"),
            ("set", "a", "40"),
            ("let", "c", "80"),
        ]
    );
    assert_eq!(rows.iter().map(|r| r.seq).collect::<Vec<_>>(), [0, 1, 2, 3]);
    assert!(rows.iter().all(|r| r.func == "<top>"));
    assert_eq!(rows[0].line, 1);
    assert_eq!(rows[2].line, 3);
}

/// Writes inside fns carry the fn name; a loop's writes repeat per
/// iteration, in order. r[verify lina.trace]
#[test]
fn fn_writes_carry_the_fn_and_repeat_per_iteration() {
    let src = "fn bump(score: int) -> int {\n  let next = score + 1;\n  next\n}\nfn go() -> int {\n  let s = 0;\n  for i in [1, 2] {\n    s = bump(s);\n  }\n  s\n}";
    let rows = trace::trace_call(src, "go()").unwrap();
    let got: Vec<(&str, &str, &str)> = rows
        .iter()
        .map(|r| (r.name.as_str(), r.func.as_str(), r.text.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("s", "go", "0"),
            ("next", "bump", "1"),
            ("s", "go", "1"),
            ("next", "bump", "2"),
            ("s", "go", "2"),
        ]
    );
}

/// Field and index writes name their target text — `self.score = …` for
/// a method, `a[i] = …` for a slot. r[verify lina.trace]
#[test]
fn field_and_index_writes_name_the_target() {
    let src = "struct W { score: int }\nimpl W {\n  fn hit(self) { self.score = self.score + 10; }\n}\nlet w = W { score = 0 };\nlet a = [0, 0];\nw.hit();\na[1] = 7;";
    let rows = trace::exec_trace(src).unwrap();
    let got: Vec<(&str, &str)> = rows
        .iter()
        .map(|r| (r.name.as_str(), r.text.as_str()))
        .collect();
    assert_eq!(
        got,
        [("w", "W { score = 0 }"), ("a", "[0, 0]"), ("self.score", "10"), ("a[1]", "7")]
    );
    assert_eq!(rows[2].func, "W::hit");
}

/// The why: `tr::frame()` is a `DataFrame`, so the stock `query { }`
/// verbs answer "what was the last write to x". r[verify lina.trace.query]
#[test]
fn query_answers_the_last_write() {
    let src = "let score = 0;\nscore = 5;\nscore = 3;";
    let tail = "let t = tr::frame();\nlet last = query {\n  t\n  filter name == \"score\"\n  sort -seq\n  take 1\n};\nlast";
    let out = trace::trace_query(src, tail).unwrap();
    let Inspect::Table { cols, rows, .. } = &out.echoes.last().unwrap().1 else {
        panic!("expected a table echo, got {:?}", out.echoes);
    };
    let at = |c: &str| cols.iter().position(|n| n == c).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0][at("seq")], Inspect::Int(2));
    assert_eq!(rows[0][at("name")], Inspect::Str("score".into()));
    assert_eq!(rows[0][at("value")], Inspect::Str("3".into()));
}

/// `tr::off()`/`tr::on()` scope the slice — "the last writes only".
/// r[verify lina.trace]
#[test]
fn on_off_scopes_the_trace() {
    let plan = trace::instrument("let a = 1;\ntr::off();\nlet b = 2;\ntr::on();\nlet c = 3;", None)
        .unwrap();
    let mut vm = trace::compile(&plan).unwrap();
    vm.run().unwrap();
    let rows = trace::take_rows(&vm);
    assert_eq!(
        rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        ["a", "c"]
    );
}

/// A write in a skipped branch never enters the trace — the "why didn't
/// X run" half of the story falls out of seq order for free (no row).
/// r[verify lina.trace]
#[test]
fn untaken_branches_leave_no_rows() {
    let src = "let x = 0;\nif false {\n  x = 99;\n}\nlet y = 1;";
    let rows = trace::exec_trace(src).unwrap();
    assert_eq!(
        rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        ["x", "y"]
    );
}
