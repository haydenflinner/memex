//! Native Lina and ejected TypeScript agree (feature 271): checks that
//! reassign in loops, type imports in the tests file, names that clash
//! with imports, list `+`, str order, dict writes and loops, statement
//! `match`, ranges and comprehensions, and kits in other folders.
//!
//! Each test pins the ejected text. Where node is installed, the checks
//! also run against the ejected code, so the two languages are compared
//! on the same facts.

use tsgen::{Paths, Refusal, eject};

const PATHS: Paths = Paths {
    source: "rules/a.lina",
    module: "src/a.gen.ts",
    tests: None,
};
const WITH_TESTS: Paths = Paths {
    source: "rules/a.lina",
    module: "src/a.gen.ts",
    tests: Some("test/a.gen.test.ts"),
};

/// The ejected module without its generated header.
fn module(src: &str) -> String {
    let out = eject(src, &PATHS)
        .unwrap_or_else(|r| panic!("refused: {r:?}"))
        .module;
    out.split_once("\n\n")
        .expect("a header, then a blank line")
        .1
        .to_string()
}

/// The whole ejected tests file.
fn tests_file(src: &str) -> String {
    eject(src, &WITH_TESTS)
        .unwrap_or_else(|r| panic!("refused: {r:?}"))
        .tests
        .unwrap()
}

fn refusals(src: &str) -> Vec<Refusal> {
    match eject(src, &PATHS) {
        Ok(out) => panic!("ejected:\n{}", out.module),
        Err(refusals) => refusals,
    }
}

/// Asserts one refusal: `construct`, at the place where `needle` starts.
fn refused(src: &str, construct: &str, needle: &str) -> Refusal {
    let at = src
        .find(needle)
        .unwrap_or_else(|| panic!("`{needle}` is not in the source"));
    let line = src[..at].matches('\n').count() + 1;
    let col = src[..at].rsplit('\n').next().unwrap().chars().count() + 1;
    let got = refusals(src);
    assert_eq!(got.len(), 1, "one refusal, got {got:?}");
    assert_eq!(
        (got[0].construct.as_str(), got[0].line, got[0].col),
        (construct, line, col),
        "{}",
        got[0]
    );
    got[0].clone()
}

/// Eject `src` with its checks and run them under node. Returns false
/// when node is not installed.
fn run_checks(tag: &str, src: &str) -> bool {
    let Ok(node) = std::process::Command::new("node").arg("--version").output() else {
        return false;
    };
    if !node.status.success() {
        return false;
    }
    let ejected = eject(src, &WITH_TESTS).unwrap_or_else(|r| panic!("refused: {r:?}"));
    let dir = std::env::temp_dir().join(format!("tsgen-parity-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("test")).unwrap();
    std::fs::write(dir.join("src/a.gen.ts"), &ejected.module).unwrap();
    std::fs::write(dir.join("test/a.gen.test.ts"), ejected.tests.unwrap()).unwrap();
    std::fs::write(dir.join("package.json"), "{\"type\":\"module\"}").unwrap();
    let run = std::process::Command::new("node")
        .arg("--test")
        .arg("test/a.gen.test.ts")
        .current_dir(&dir)
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&run.stdout).to_string() + &String::from_utf8_lossy(&run.stderr);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(run.status.success(), "{text}");
    assert!(!text.contains("fail 1"), "{text}");
    true
}

/// A fresh temp root holding `files` (repo-relative path, text).
fn temp_root(tag: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("tsgen-parity-{tag}-{}", std::process::id()));
    for (path, text) in files {
        let at = root.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }
    root
}

// ------------------------------------------- 1. a check that reassigns

// r[verify tsgen.check.mutable-let]
#[test]
fn a_let_a_loop_reassigns_inside_a_check_is_a_let() {
    let src = "fn step(i: int) -> int { i * 2 }\n\
               check {\n    let n = 0;\n    for i in 0..3 {\n        n = n + step(i);\n    }\n    n\n} == 6\n\
               check {\n    let k = 2;\n    let hits = 0;\n    for x in [1, 2, 3] {\n        if x > 1 {\n            hits = hits + k;\n        }\n    }\n    hits == 4\n}\n";
    let t = tests_file(src);
    assert!(t.contains("let n = 0;"), "{t}");
    assert!(t.contains("n = n + step(i);"), "{t}");
    assert!(
        t.contains("let hits = 0;"),
        "a branch inside the loop reassigns too:\n{t}"
    );
    assert!(
        t.contains("const k = 2;"),
        "a let nothing reassigns stays const:\n{t}"
    );
    assert!(!t.contains("const n = 0;"), "{t}");
    // The block is the left side of `==`, as the compiler reads it.
    assert!(t.contains("})(), 6);"), "{t}");
    run_checks("mutable-let", src);
}

// ------------------------------------- 2. types a check names, imported

// r[verify tsgen.check.type-import]
#[test]
fn a_type_the_module_declares_is_imported_into_the_tests_file() {
    let src = "struct Stumble { why: str }\nenum WhyLine { Said(str), Quiet }\n\
               fn trip(why: str) -> Stumble { Stumble { why } }\n\
               fn line_of(s: Stumble) -> WhyLine { WhyLine::Said(s.why) }\n\
               fn said(w: WhyLine) -> bool {\n    match w {\n        WhyLine::Said(_) => true,\n        WhyLine::Quiet => false,\n    }\n}\n\
               check {\n    let s: Stumble = trip(\"ice\");\n    s.why\n} == \"ice\"\n\
               check {\n    let w = line_of(trip(\"x\"));\n    said(w)\n}\n";
    let t = tests_file(src);
    assert!(
        t.contains("import { lineOf, said, trip } from '../src/a.gen.ts';"),
        "{t}"
    );
    assert!(
        t.contains("import type { Stumble, WhyLine } from '../src/a.gen.ts';"),
        "{t}"
    );
    assert!(t.contains("const s: Stumble = trip('ice');"), "{t}");
    assert!(
        t.contains("const w: WhyLine = lineOf(trip('x'));"),
        "an inferred annotation imports its type:\n{t}"
    );
}

// r[verify tsgen.check.type-import]
#[test]
fn a_type_from_a_sibling_kit_is_imported_into_the_tests_file() {
    let kit = "pub struct WhyLine { text: str }\npub fn why_line(t: str) -> WhyLine { WhyLine { text: t } }\n";
    let src = "use \"why-kit\";\nfn twice(n: int) -> int { n * 2 }\ncheck {\n    let w: WhyLine = why_line(\"a\");\n    w.text\n} == \"a\"\ncheck twice(2) == 4\n";
    let root = temp_root("kit-type", &[("rules/why-kit.lina", kit)]);
    let got = tsgen::eject_in(&root, src, &WITH_TESTS);
    let _ = std::fs::remove_dir_all(&root);
    let out = got.unwrap_or_else(|r| panic!("refused: {r:?}"));
    let t = out.tests.unwrap();
    assert!(
        t.contains("import { whyLine, type WhyLine } from '../src/why-kit.gen.ts';"),
        "{t}"
    );
    assert!(
        !out.module.contains("why-kit"),
        "only the checks use the kit:\n{}",
        out.module
    );
}

// --------------------------------------- 3. names that clash with imports

// r[verify tsgen.name.import-shadow]
#[test]
fn a_function_that_camel_cases_to_an_import_is_refused() {
    let src = "use \"./bar\"::toggleAddonBar;\nfn toggle_addon_bar(n: int) -> int { toggleAddonBar(n) }\n";
    let r = refused(src, "name `toggle_addon_bar`", "toggle_addon_bar(n");
    assert!(
        r.why.contains("`toggleAddonBar`") && r.why.contains("rename"),
        "{r}"
    );
}

// r[verify tsgen.name.import-shadow]
#[test]
fn a_function_with_the_name_of_an_import_is_refused() {
    let r = refused(
        "use \"./ui\"::thumb;\nfn thumb(n: int) -> int { n }\n",
        "name `thumb`",
        "thumb(n",
    );
    assert!(r.why.contains("also imports `thumb`"), "{r}");
}

// r[verify tsgen.name.import-shadow]
#[test]
fn a_local_that_camel_cases_to_an_import_is_refused() {
    let src = "use \"./bar\"::toggleAddonBar;\nfn run(n: int) -> int {\n    let toggle_addon_bar = n + 1;\n    toggleAddonBar(toggle_addon_bar)\n}\n";
    refused(src, "name `toggle_addon_bar`", "toggle_addon_bar = n");
}

// r[verify tsgen.name.import-shadow]
#[test]
fn a_local_whose_value_reads_the_import_of_its_name_is_refused() {
    let src =
        "use \"./ui\"::thumb;\nfn view(n: int) -> int {\n    let thumb = thumb(n);\n    thumb\n}\n";
    let r = refused(src, "name `thumb`", "thumb = thumb");
    assert!(r.why.contains("before it is set"), "{r}");
}

// r[verify tsgen.name.import-shadow]
#[test]
fn a_parameter_may_shadow_an_import_of_the_same_name() {
    let out = module("use \"./ui\"::thumb;\nfn view(thumb: int) -> int { thumb + 1 }\n");
    assert!(
        out.contains("export function view(thumb: number): number {\n    return thumb + 1;"),
        "{out}"
    );
}

// ------------------------------------------------------------ 4. parity

// r[verify tsgen.list.concat]
#[test]
fn list_plus_list_is_a_new_list_and_other_pluses_stay() {
    let src = "fn cat(a: [int], b: [int]) -> [int] { a + b }\nfn greet(a: str) -> str { a + \"!\" }\nfn sum(a: int, b: int) -> int { a + b }\n\
               check cat([1], [2, 3]) == [1, 2, 3]\ncheck greet(\"hi\") == \"hi!\"\ncheck sum(2, 3) == 5\n";
    let out = module(src);
    assert!(out.contains("return [...a, ...b];"), "{out}");
    assert!(out.contains("return a + '!';"), "{out}");
    assert!(out.contains("return a + b;"), "{out}");
    run_checks("concat", src);
}

// r[verify tsgen.list.concat]
#[test]
fn plus_equal_on_a_list_is_refused() {
    refused(
        "fn add(a: [int], b: [int]) -> [int] {\n    let c = a;\n    c += b;\n    c\n}\n",
        "`+=` on a list",
        "c += b",
    );
}

// r[verify tsgen.str.order]
#[test]
fn str_order_is_code_point_order() {
    // U+FF61 sorts before U+1F600 by code point. UTF-16 units say the
    // opposite: 0xFF61 > 0xD83D.
    let src = "fn before(a: str, b: str) -> bool { a < b }\nfn early(a: str) -> bool { a <= \"m\" }\n\
               check before(\"\u{FF61}\", \"\u{1F600}\")\ncheck not before(\"b\", \"a\")\ncheck before(\"a\", \"ab\")\ncheck early(\"apple\")\n";
    let out = module(src);
    assert!(out.contains("charCodeAt(i)"), "{out}");
    assert!(out.contains("})(a, b) < 0;"), "{out}");
    assert!(
        out.contains("return a <= 'm';"),
        "beside a plain literal `<=` is exact:\n{out}"
    );
    run_checks("str-order", src);
}

// r[verify tsgen.dict.effects]
#[test]
fn dict_insert_and_remove_write_as_statements_and_give_the_old_value() {
    let src = "fn bump(d: {int}) -> {int} {\n    d.insert(\"a\", 1);\n    d.remove(\"b\");\n    d\n}\n\
               fn swap(d: {int}) -> int? { d.insert(\"a\", 2) }\nfn take(d: {int}) -> int? { d.remove(\"a\") }\n\
               check bump({ \"b\": 2 }) == { \"a\": 1 }\ncheck swap({ \"a\": 1 }) == 1\ncheck swap({ \"c\": 1 }) == null\ncheck take({ \"a\": 5 }) == 5\ncheck take({ \"c\": 5 }) == null\n";
    let out = module(src);
    assert!(
        out.contains("    d['a'] = 1;\n    delete d['b'];\n"),
        "{out}"
    );
    assert!(
        out.contains("const prev = Object.hasOwn(d, k) ? d[k] : null; d[k] = v; return prev;"),
        "{out}"
    );
    assert!(
        out.contains("if (!Object.hasOwn(d, k)) return null;"),
        "{out}"
    );
    run_checks("dict-effects", src);
}

// r[verify tsgen.dict.for]
#[test]
fn a_for_loop_over_a_dict_gives_each_key_with_its_value() {
    let src = "fn total(d: {int}) -> int {\n    let t = 0;\n    for (_k, v) in d {\n        t = t + v;\n    }\n    t\n}\n\
               fn names(d: {int}) -> str {\n    let s = \"\";\n    for (k, _v) in d {\n        s = s + k;\n    }\n    s\n}\n\
               check total({ \"a\": 1, \"b\": 2 }) == 3\ncheck names({ \"x\": 1, \"y\": 2 }) == \"xy\"\n";
    let out = module(src);
    assert!(
        out.contains("for (const [_k, v] of Object.entries(d)) {"),
        "{out}"
    );
    assert!(out.contains("let t = 0;"), "{out}");
    run_checks("dict-for", src);
}

// r[verify tsgen.match.statement]
#[test]
fn a_match_as_a_statement_is_an_if_chain_that_keeps_loop_jumps() {
    let src = "enum Shape { Circle(float), Dot, Square { side: float } }\n\
               fn count(shapes: [Shape]) -> int {\n    let n = 0;\n    for s in shapes {\n        match s {\n            Shape::Circle(_) => { n = n + 1; },\n            Shape::Dot => { continue; },\n            Shape::Square { side } => {\n                if side > 9.0 {\n                    break;\n                }\n                n = n + 2;\n            },\n        }\n    }\n    n\n}\n\
               fn word(k: str) -> str {\n    let out = \"\";\n    match k {\n        \"a\" => { out = \"one\"; },\n        _ => { out = \"many\"; },\n    }\n    out\n}\n\
               fn label(k: str?) -> str {\n    let out = \"none\";\n    match k {\n        null => {},\n        v? => { out = v; },\n    }\n    out\n}\n\
               check count([Shape::Circle(1.0), Shape::Dot, Shape::Square { side: 2.0 }]) == 3\n\
               check count([Shape::Square { side: 10.0 }, Shape::Circle(1.0)]) == 0\n\
               check word(\"a\") == \"one\"\ncheck word(\"b\") == \"many\"\ncheck label(\"x\") == \"x\"\ncheck label(null) == \"none\"\n";
    let out = module(src);
    assert!(out.contains("if (s.tag === 'Circle') {\n            n = n + 1;\n        } else if (s.tag === 'Dot') {\n            continue;\n        } else if (s.tag === 'Square') {"), "{out}");
    assert!(out.contains("const side = s.side;"), "{out}");
    assert!(
        !out.contains("switch"),
        "a switch would catch the loop's `break`:\n{out}"
    );
    assert!(
        out.contains(
            "if (k === 'a') {\n        out = 'one';\n    } else {\n        out = 'many';\n    }"
        ),
        "{out}"
    );
    assert!(
        out.contains("if (k != null) {\n        const v = k;\n        out = v;\n    }"),
        "{out}"
    );
    run_checks("match-stmt", src);
}

// r[verify tsgen.range.value]
#[test]
fn a_range_value_is_a_list_of_ints() {
    let src = "fn span(a: int, b: int) -> [int] { a..b }\nfn upto(n: int) -> [int] { 0..=n }\n\
               check span(2, 5) == [2, 3, 4]\ncheck span(5, 2).len() == 0\ncheck upto(2) == [0, 1, 2]\ncheck (1..=3) == [1, 2, 3]\n";
    let out = module(src);
    assert!(
        out.contains("return Array.from({ length: Math.max(0, b - a) }, (_, i) => a + i);"),
        "{out}"
    );
    assert!(
        out.contains("return Array.from({ length: Math.max(0, n + 1) }, (_, i) => i);"),
        "{out}"
    );
    let t = tests_file(src);
    assert!(
        t.contains("Array.from({ length: Math.max(0, 3 - 1 + 1) }, (_, i) => 1 + i)"),
        "{t}"
    );
    run_checks("range", src);
}

// r[verify tsgen.comprehension]
#[test]
fn a_filtered_comprehension_in_a_check_is_a_loop_that_pushes() {
    let src = "fn double(x: int) -> int { x * 2 }\n\
               check [double(x) for x in 0..5 if x % 2 == 0] == [0, 4, 8]\n\
               check [x * y for x in 1..3 for y in 1..3] == [1, 2, 2, 4]\n\
               check [w for w in [\"a\", \"bb\", \"c\"] if w != \"bb\"] == [\"a\", \"c\"]\n";
    let t = tests_file(src);
    assert!(t.contains("const $out: number[] = [];\n        for (let x = 0; x < 5; x++) {\n            if (x % 2 === 0) $out.push(double(x));\n        }\n        return $out;"), "{t}");
    assert!(
        t.contains("const $out1: number[] = [];"),
        "a nested clause gets its own array:\n{t}"
    );
    assert!(t.contains(".flat()"), "{t}");
    assert!(t.contains("const $out: string[] = [];"), "{t}");
    run_checks("comprehension", src);
}

// r[verify tsgen.comprehension]
#[test]
fn a_comprehension_in_a_function_types_its_binding() {
    let src =
        "fn evens(xs: [int]) -> [int] {\n    let ys = [x for x in xs if x % 2 == 0];\n    ys\n}\n";
    let out = module(src);
    assert!(
        out.contains(
            "const ys = (() => {\n        const $out: number[] = [];\n        for (const x of xs) {"
        ),
        "{out}"
    );
}

// ------------------------------------------------ 5. kits in other folders

const KIT: &str = "pub fn helper(n: int) -> int { n + 1 }\n";

// r[verify tsgen.use.cross-folder]
#[test]
fn a_kit_in_the_same_folder_is_a_sibling_module() {
    let root = temp_root("use-same", &[("rules/kit.lina", KIT)]);
    let got = tsgen::eject_in(&root, "use \"kit\";\nfn f() -> int { helper(1) }\n", &PATHS);
    let _ = std::fs::remove_dir_all(&root);
    let out = got.unwrap_or_else(|r| panic!("refused: {r:?}")).module;
    assert!(
        out.contains("import { helper } from './kit.gen.ts';"),
        "{out}"
    );
}

// r[verify tsgen.use.cross-folder]
#[test]
fn a_kit_up_a_folder_keeps_its_folder_in_the_import() {
    let paths = Paths {
        source: "rules/sub/a.lina",
        module: "src/sub/a.gen.ts",
        tests: None,
    };
    let src = "use \"../kit\";\nfn f() -> int { helper(1) }\n";
    let root = temp_root(
        "use-up",
        &[("rules/kit.lina", KIT), ("rules/sub/a.lina", src)],
    );
    let got = tsgen::eject_in(&root, src, &paths);
    let _ = std::fs::remove_dir_all(&root);
    let out = got.unwrap_or_else(|r| panic!("refused: {r:?}")).module;
    assert!(
        out.contains("import { helper } from '../kit.gen.ts';"),
        "not `./kit.gen.ts`:\n{out}"
    );
}

// r[verify tsgen.use.cross-folder]
#[test]
fn a_kit_under_a_batch_root_is_imported_from_where_sync_writes_it() {
    // A component in `host/web/components/` reaches a rule kit in
    // `host/web/memex/`; both eject into `host/web/src/`.
    let paths = Paths {
        source: "host/web/components/Desk.lina",
        module: "host/web/src/Desk.gen.ts",
        tests: None,
    };
    let src =
        "use \"../memex/venti\";\nuse \"../memex/app/clock\";\nfn f() -> int { helper(tick()) }\n";
    let root = temp_root(
        "use-batch",
        &[
            ("host/web/memex/venti.lina", KIT),
            (
                "host/web/memex/app/clock.lina",
                "pub fn tick() -> int { 1 }\n",
            ),
            ("host/web/components/Desk.lina", src),
        ],
    );
    let got = tsgen::eject_in(&root, src, &paths);
    let _ = std::fs::remove_dir_all(&root);
    let out = got.unwrap_or_else(|r| panic!("refused: {r:?}")).module;
    assert!(
        out.contains("import { helper } from './venti.gen.ts';"),
        "{out}"
    );
    assert!(
        out.contains("import { tick } from './app/clock.gen.ts';"),
        "{out}"
    );
}

// r[verify tsgen.use.cross-folder]
#[test]
fn a_kit_outside_the_source_tree_is_refused() {
    let src = "use \"../lib/kit\";\nfn one() -> int { 1 }\n";
    let root = temp_root("use-out", &[("lib/kit.lina", KIT), ("rules/a.lina", src)]);
    let got = tsgen::eject_in(&root, src, &PATHS);
    let _ = std::fs::remove_dir_all(&root);
    let refusals = match got {
        Ok(out) => panic!("ejected:\n{}", out.module),
        Err(r) => r,
    };
    assert_eq!(refusals.len(), 1, "{refusals:?}");
    assert_eq!(
        (
            refusals[0].construct.as_str(),
            refusals[0].line,
            refusals[0].col
        ),
        ("use", 1, 1)
    );
    assert!(
        refusals[0].why.contains("outside `rules/`") && refusals[0].why.contains("lib/kit.lina"),
        "{}",
        refusals[0]
    );
}

// ------------------------------- 6. property keys that are not names

// r[verify tsgen.js.prop-key]
#[test]
fn a_string_key_that_is_not_a_name_reads_with_brackets() {
    let src = "fn put(g: JsAny, v: JsAny) -> JsAny {\n    js_set_prop(g, \"https://plc.directory/\", v);\n    js_set_prop(g, \"$type\", v);\n    js_set_prop(g, \"kind\", v);\n    g\n}\n\
               fn get(g: JsAny) -> JsAny { js_prop(g, \"a-b\") }\n\
               fn plain(g: JsAny) -> JsAny { js_prop(g, \"default\") }\n\
               fn maybe(g: JsAny) -> JsAny { js_opt_field(g, \"2x\") }\n\
               fn act(g: JsAny) -> JsAny { js_method(g, \"do it\") }\n\
               fn try_act(g: JsAny) -> JsAny { js_opt_call(g, \"has space\") }\n";
    let out = module(src);
    assert!(out.contains("(g['https://plc.directory/'] = v);"), "{out}");
    assert!(out.contains("(g.$type = v);"), "`$` makes a name:\n{out}");
    assert!(out.contains("(g.kind = v);"), "{out}");
    assert!(out.contains("return g['a-b'];"), "{out}");
    assert!(
        out.contains("return g.default;"),
        "a reserved word is a property name:\n{out}"
    );
    assert!(out.contains("return g?.['2x'];"), "{out}");
    assert!(out.contains("return g['do it']();"), "{out}");
    assert!(out.contains("return g?.['has space']();"), "{out}");
    assert!(!out.contains("g.https"), "{out}");
}

// ------------------------------------------- 7. a check that awaits

// r[verify tsgen.check.await]
#[test]
fn a_check_that_awaits_runs_in_an_async_test() {
    let src = "async fn twice(n: int) -> int { n * 2 }\nfn three() -> int { 3 }\n\
               check await twice(2) == 4\ncheck three() == 3\ncheck { let n = await twice(1); n + 1 } == 3\n";
    let t = tests_file(src);
    assert!(
        t.contains("test('await twice(2) == 4', async () => {"),
        "{t}"
    );
    assert!(
        t.contains("test('three() == 3', () => {"),
        "a check with no await stays sync:\n{t}"
    );
    assert!(
        t.contains("== 3', async () => {"),
        "an await inside a block check makes the test async:\n{t}"
    );
    run_checks("check-await", src);
}

// ------------------------------------- 8. Lina methods after `?.`

// r[verify tsgen.opt.method]
#[test]
fn an_optional_lina_method_lowers_to_typescript() {
    let src = "fn count(xs: [int]?) -> int? { xs?.len() }\n\
               fn none(xs: [int]?) -> bool? { xs?.is_empty() }\n\
               fn has(xs: [int]?, x: int) -> bool? { xs?.contains(x) }\n\
               fn size(d: {int}?) -> int? { d?.len() }\n\
               fn opens(s: str?) -> bool? { s?.starts_with(\"a\") }\n\
               fn node_has(n: JsAny, m: JsAny) -> JsAny { n?.contains(m) }\n\
               check count([1, 2]) == 2\ncheck count(null) == null\ncheck none([]) == true\ncheck none(null) == null\n\
               check has([1], 1) == true\ncheck has(null, 1) == null\ncheck size({ \"a\": 1 }) == 1\ncheck size(null) == null\n\
               check opens(\"ab\") == true\ncheck opens(null) == null\n";
    let out = module(src);
    assert!(out.contains("return (xs?.length ?? null);"), "{out}");
    assert!(
        out.contains("return ((__o) => __o == null ? null : __o.length === 0)(xs);"),
        "{out}"
    );
    assert!(out.contains("return (xs?.includes(x) ?? null);"), "{out}");
    assert!(
        out.contains("return ((__o) => __o == null ? null : Object.keys(__o).length)(d);"),
        "{out}"
    );
    assert!(
        out.contains("return (s?.startsWith('a') ?? null);"),
        "{out}"
    );
    assert!(
        out.contains("return n?.contains(m);"),
        "a JS object's own method stays as written:\n{out}"
    );
    assert!(!out.contains("?.len("), "{out}");
    assert!(!out.contains("?.is_empty("), "{out}");
    run_checks("opt-method", src);
}

// r[verify tsgen.opt.method]
#[test]
fn an_optional_lina_method_with_no_typescript_form_is_refused() {
    refused(
        "fn n(x: JsAny) -> JsAny { x?.len() }\n",
        "`?.len()`",
        "x?.len()",
    );
    refused(
        "fn n(s: str?) -> int? { s?.len() }\n",
        "`?.len()` on a string",
        "s?.len()",
    );
    refused(
        "fn n(xs: [int]?) -> JsAny { xs?.sort_by(|a: int, b: int| a - b) }\n",
        "`?.sort_by()`",
        "xs?.sort_by",
    );
}

// ------------------------------------ 9. a check that opens with `{`

// r[verify tsgen.check.brace-open]
#[test]
fn a_check_that_opens_with_a_record_or_a_block_reads_whole() {
    let src = "fn one() -> int { 1 }\n\
               check { a: 1, b: \"x\" } == { a: one(), b: \"x\" }\n\
               check { a: 1 } != { a: 2 }\n\
               check { let n = 2; n * 3 } == 6\n\
               check {\n    let n = 1;\n    n + one()\n} == 2\n";
    let t = tests_file(src);
    assert!(
        !t.contains("assert.equal({"),
        "a record that opens a check is one side of `==`:\n{t}"
    );
    assert!(
        t.contains("assert.deepEqual({ a: 1, b: 'x' }, { a: one(), b: 'x' });"),
        "{t}"
    );
    assert!(
        t.contains("assert.notDeepEqual({ a: 1 }, { a: 2 });"),
        "{t}"
    );
    assert_eq!(
        t.matches("})(), ").count(),
        2,
        "each block is the left side of its `==`:\n{t}"
    );
    assert!(t.contains("})(), 6);") && t.contains("})(), 2);"), "{t}");
    run_checks("brace-open", src);
}

// r[verify tsgen.check.brace-open]
#[test]
fn a_check_that_opens_with_a_block_and_joins_with_and_is_refused() {
    let src = "fn ok() -> bool { true }\ncheck { let n = 2; n * 3 } == 6 and ok()\n";
    let r = refused(src, "check", "{ let n");
    assert!(r.why.contains("parentheses"), "{r}");
}
