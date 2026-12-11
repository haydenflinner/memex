#[test]
fn probe_compile() {
    let rep = literate_eval::run_source("fn f() -> int { 1 }\ncheck f() == 1\n");
    assert!(rep.ok(), "{:?}", rep.compile_error);
}
