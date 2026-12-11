#[test]
fn probe_param_assign() {
    for src in [
        "fn f(b: int) -> int {\n    b = 3;\n    b\n}\nlet x = f(1);",
        "let g = 0;\nfn f() { g = 3; }\nf();\nlet x = g;",
        "fn f(b: int) -> int {\n    let b = b + 1;\n    b\n}\nlet x = f(1);",
        "let g = 0;\nfn f() -> int {\n    g = 3;\n    g\n}\nlet x = f();",
    ] {
        let lib = lina::vm::Vm::new().install_library(|api| {
            lina::library::std(api);
        });
        let loaded = solve::load_files([("page", src)], &lib);
        println!(
            "--- {:?}\nerrors: {:?}",
            &src[..src.len().min(50)],
            loaded
                .errors
                .iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
        );
    }
}
