// A bare expression at the top level echoes its value at its line; a code
// card's last line may be one with no `;` (the page's last card ends the
// input). r[verify lina.echo] r[verify lina.stmt.trailing]
use literate_eval::{live_draws_diag, live_draws_full, live_echoes, run_source, DrawPrim};
use lina::vm::Inspect;

#[test]
fn bare_expressions_echo_and_the_input_may_end_on_one() {
    let src = "3 + 5\n\nlet x = 2;\nx * 3\n\"go\" + \"!\"\n\nfn f() -> int { 7 }\nprint(\"hi\");\ncheck f() == 7\nf()";
    let echoes = live_echoes(src).expect("the page compiles");
    let lines: Vec<(usize, &str, bool)> = echoes
        .iter()
        .map(|e| {
            (
                e.line,
                e.text.as_str(),
                matches!(e.value, Inspect::Int(_) | Inspect::Str(_)),
            )
        })
        .collect();
    assert_eq!(
        lines,
        [
            (1, "8", true),
            (3, "2", true),
            (4, "6", true),
            (5, "\"go!\"", true),
            (10, "7", true)
        ]
    );
    // prints are prints, not echoes
    let (_scenes, prints) = live_draws_full(src).expect("the page compiles");
    assert_eq!(
        prints.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(),
        ["\"hi\""]
    );
}

// the check runner compiles the same page: a trailing bare expression is
// no error there either, and the check still runs
#[test]
fn the_check_runner_takes_a_trailing_expression() {
    let src = "fn f() -> int { 7 }\ncheck f() == 7\nf()";
    let rep = run_source(src);
    assert!(rep.compile_error.is_none(), "{:?}", rep.compile_error);
    assert_eq!(rep.results.len(), 1);
    assert!(rep.results[0].ok, "{:?}", rep.results[0]);
}

// A `let` binding an exact decimal echoes like any number, in its written
// scale and unit. It used to show nothing: the inline filter knew ints and
// floats but not `dec`. r[verify lina.echo.let]
#[test]
fn a_dec_let_echoes_its_value() {
    let src = "let a = #0.10\nlet price = #1.10usd/lb\nlet d: dec = 2.50\n";
    let echoes = live_echoes(src).expect("the page compiles");
    let got: Vec<(usize, &str)> = echoes.iter().map(|e| (e.line, e.text.as_str())).collect();
    assert_eq!(got, [(1, "0.10"), (2, "1.10 usd/lb"), (3, "2.50")]);
}

// a top-level `let` shows its value when it reads as text: a number with its
// unit, a string, a short list. A struct, a bool and a let inside a fn don't
// (the struct and the bool have pictures of their own).
// r[verify lina.echo.let]
#[test]
fn lets_echo_scalars_beside_themselves() {
    let src = "let pv = 25kW;\nlet bill = pv * 8h * 0.14usd/kWh;\nlet name = \"sun\";\nlet xs = [1, 2, 3];\nstruct P { a: int }\nlet p = P { a = 1 };\nlet on = true;\nfn f() -> int { let y = 3; y }\nf()";
    let echoes = live_echoes(src).expect("the page compiles");
    let got: Vec<(usize, &str, Option<&str>)> = echoes
        .iter()
        .map(|e| (e.line, e.text.as_str(), e.binding.as_deref()))
        .collect();
    assert_eq!(
        got,
        [
            // shown in the unit the page wrote for the dimension
            // r[verify lina.echo.unit]
            (1, "25 kW", Some("pv")),
            (2, "28 usd", Some("bill")),
            (3, "\"sun\"", Some("name")),
            (4, "[1, 2, 3]", Some("xs")),
            (9, "3", None),
        ]
    );
}

// a binding whose type has a `draw` (an inherent one that hands back the
// value's own scene counts) shows that picture beside its `let`, unasked;
// that is how chart-kit's CImg, dcic-kit's Image and TableView and
// sixbirds' SPic draw without a `show_*` fn
// r[verify program.picture]
#[test]
fn a_binding_with_draw_pins_its_picture() {
    let src = "struct Box { kind: str, x: float, y: float, w: float, h: float, fill: str }\nimpl Box { fn draw(self) -> Box { self } }\nlet b = Box { kind = \"rect\", x = 1.0, y = 2.0, w = 30.0, h = 40.0, fill = \"#ff0000\" };\n";
    let out = live_draws_diag(src, true, None).expect("the page compiles");
    assert!(
        out.env_draw_auto.iter().any(|n| n == "b"),
        "{:?}",
        out.env_draw_auto
    );
    let (_, prims) = out
        .env_draws
        .iter()
        .find(|(n, _)| n == "b")
        .expect("b has a picture");
    assert!(prims
        .iter()
        .any(|p| matches!(p.prim, DrawPrim::Rect { w, h, .. } if w == 30.0 && h == 40.0)));
}

// a DataFrame binding typesets as a table beside its `let`, the table a
// `show_*` returning it used to draw
// r[verify program.picture.table]
#[test]
fn a_dataframe_binding_pins_as_a_table() {
    let src = "let t = std::polars::from_csv(\"a,b\\n1,x\\n2,y\")!;\n";
    let out = live_draws_diag(src, true, None).expect("the page compiles");
    assert!(
        out.env_draw_auto.iter().any(|n| n == "t"),
        "{:?}",
        out.env_draw_auto
    );
    let (_, prims) = out
        .env_draws
        .iter()
        .find(|(n, _)| n == "t")
        .expect("t has a picture");
    match &prims[0].prim {
        DrawPrim::Table { cols, rows, .. } => {
            assert_eq!(cols, &["a", "b"]);
            assert_eq!(
                rows,
                &[
                    vec!["1".to_string(), "x".to_string()],
                    vec!["2".to_string(), "y".to_string()]
                ]
            );
        }
        p => panic!("not a table: {p:?}"),
    }
}

// a value shaped like a canvas, `w`, `h`, `children` that each carry a
// `kind`, is its own picture with no `draw`; a struct that only shares a
// prim's name keeps the boxes-and-arrows diagram
// r[verify program.picture.shape]
#[test]
fn a_canvas_shaped_binding_is_its_own_picture() {
    let src = "struct Node { kind: str, x: float, y: float, w: float, h: float, fill: str }\n\
               struct Pic { w: float, h: float, children: [Node] }\n\
               struct Rect { w: float, h: float }\n\
               let p = Pic { w = 50.0, h = 50.0, children = [Node { kind = \"rect\", x = 0.0, y = 0.0, w = 30.0, h = 40.0, fill = \"#ff0000\" }] };\n\
               let r = Rect { w = 7.0, h = 9.0 };\n";
    let out = live_draws_diag(src, true, None).expect("the page compiles");
    let (_, prims) = out
        .env_draws
        .iter()
        .find(|(n, _)| n == "p")
        .expect("p has a picture");
    assert!(
        prims
            .iter()
            .any(|p| matches!(p.prim, DrawPrim::Rect { w, h, .. } if w == 30.0 && h == 40.0)),
        "{prims:?}"
    );
    assert!(
        out.env_draw_auto.iter().any(|n| n == "p"),
        "{:?}",
        out.env_draw_auto
    );
    if let Some((_, prims)) = out.env_draws.iter().find(|(n, _)| n == "r") {
        assert!(
            !prims
                .iter()
                .any(|p| matches!(p.prim, DrawPrim::Rect { w, h, .. } if w == 7.0 && h == 9.0)),
            "{prims:?}"
        );
    }
}

// a `let` holding a GpuView pins it: the opaque `gpu` prim the host runs
// on WebGPU, the same one a `show_*` returning it draws
// r[verify program.picture.gpu]
#[test]
fn a_gpu_view_binding_pins_its_view() {
    let src = "struct GpuView { kind: str, text: str }\nlet v = GpuView { kind = \"gpu\", text = \"{\\\"steps\\\":[]}\" };\n";
    let out = live_draws_diag(src, true, None).expect("the page compiles");
    assert!(
        out.env_draw_auto.iter().any(|n| n == "v"),
        "{:?}",
        out.env_draw_auto
    );
    let (_, prims) = out
        .env_draws
        .iter()
        .find(|(n, _)| n == "v")
        .expect("v has a picture");
    assert!(
        prims
            .iter()
            .any(|p| matches!(&p.prim, DrawPrim::Opaque { kind, .. } if kind == "gpu")),
        "{prims:?}"
    );
}

// A value that fills a struct field without naming it carries that field's
// name for the editor, which shows the long form: `V(x = 0, y = -1)`.
// r[verify app.field-names]
#[test]
fn unnamed_field_values_report_their_field() {
    let src = "struct V { x: float, y: float }\nlet a = V(0, -1)\nlet b: V = (2, 3)\nlet c = V(y = 1, x = 2)\n";
    let out = live_draws_diag(src, false, None).expect("the page compiles");
    let mut got: Vec<(usize, usize, &str)> =
        out.field_names.iter().map(|(l, c, n)| (*l, *c, n.as_str())).collect();
    got.sort();
    // the named call `V(y = 1, x = 2)` needs no hint
    assert_eq!(got, [(2, 11, "x"), (2, 14, "y"), (3, 13, "x"), (3, 16, "y")]);
}

// A check is one expression, and a block makes `let`s inside one; a `dec`
// check runs exactly. r[verify lina.dec.literal]
#[test]
fn checks_take_blocks_with_lets_and_dec_is_exact() {
    let src = "let price: dec = 0.30\ncheck { let a = 2; a * 3 } == 6\ncheck price + 0.25 == 0.55\ncheck 1,000 * 2 == 2,000\nprice + 0.25\n";
    let rep = run_source(src);
    assert!(rep.compile_error.is_none(), "{:?}", rep.compile_error);
    assert!(rep.results.iter().all(|r| r.ok), "{:?}", rep.results.iter().map(|r| (&r.check.name, r.ok, &r.message)).collect::<Vec<_>>());
    assert_eq!(rep.results.len(), 3, "{:?}", rep.results.iter().map(|r| &r.check.name).collect::<Vec<_>>());
    let echoes = live_echoes(src).expect("compiles");
    assert_eq!(echoes.last().map(|e| e.text.as_str()), Some("0.55"));
}
