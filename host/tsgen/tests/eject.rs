//! What tsgen ejects, construct by construct, and what it refuses.
//! Each refusal test finds its expected line and column from the source
//! text, so the numbers are never counted by hand.

use tsgen::{Paths, Refusal, eject, eject_svelte};

const PATHS: Paths = Paths { source: "rules/a.lina", module: "src/a.gen.ts", tests: None };
const WITH_TESTS: Paths = Paths { source: "rules/a.lina", module: "src/a.gen.ts", tests: Some("test/a.gen.test.ts") };

/// The ejected module without its generated header.
fn module(src: &str) -> String {
    let out = eject(src, &PATHS).unwrap_or_else(|r| panic!("refused: {r:?}")).module;
    out.split_once("\n\n").expect("a header, then a blank line").1.to_string()
}

/// The ejected test cases, without the header and the imports.
fn cases(src: &str) -> String {
    let out = eject(src, &WITH_TESTS).unwrap_or_else(|r| panic!("refused: {r:?}")).tests.unwrap();
    out.splitn(3, "\n\n").nth(2).expect("header, imports, cases").to_string()
}

fn refusals(src: &str) -> Vec<Refusal> {
    match eject(src, &PATHS) {
        Ok(out) => panic!("ejected:\n{}", out.module),
        Err(refusals) => refusals,
    }
}

/// Asserts one refusal: `construct`, at the place where `needle` starts.
fn refused(src: &str, construct: &str, needle: &str) {
    let at = src.find(needle).unwrap_or_else(|| panic!("`{needle}` is not in the source"));
    let line = src[..at].matches('\n').count() + 1;
    let col = src[..at].rsplit('\n').next().unwrap().chars().count() + 1;
    let got = refusals(src);
    assert_eq!(got.len(), 1, "one refusal, got {got:?}");
    assert_eq!((got[0].construct.as_str(), got[0].line, got[0].col), (construct, line, col), "{}", got[0]);
}

// r[verify lina.eject.dot-member]
#[test]
fn unspaced_minus_points_to_the_member_and_explains_both_repairs() {
    for (src, name) in [
        ("fn scale(marker: JsAny, game: JsAny, k: float) -> float @ts { ((marker.x-game.x)*k).round() }", "x-game"),
        ("fn drift(v: JsAny, time: float) -> float @ts { (v.currentTime-time).abs() }", "currentTime-time"),
    ] {
        let errors = refusals(src);
        assert_eq!(errors.len(), 1, "{errors:?}");
        let error = &errors[0];
        assert_eq!((error.line, error.col), (1, src.find(name).unwrap() + 1));
        assert_eq!(error.construct, format!("dot member `{name}`"));
        assert!(error.why.contains("kebab-case") && error.why.contains("a.x - b"), "{error}");
        assert!(error.why.contains(&format!("js_get(a, \"{name}\")")), "{error}");
        assert!(error.why.contains(&format!("a[\"{name}\"]")), "{error}");
    }
}

#[test]
fn dot_calls_optional_chains_and_writes_reject_hyphens() {
    for body in ["a.x-b()", "a?.x-b", "a?.x-b()", "a.x-b = 1; a"] {
        refused(&format!("fn f(a: JsAny) -> JsAny {{ {body} }}"), "dot member `x-b`", "x-b");
    }
}

// r[verify lina.eject.dot-member]
#[test]
fn spaced_subtraction_keeps_its_group_and_string_keys_keep_their_hyphen() {
    let out = module(r#"
fn scale(marker: JsAny, game: JsAny, k: float) -> float @ts { ((marker.x - game.x) * k).round() }
fn lookup(obj: JsAny) -> JsAny @ts { js_get(obj, "data-id") }
fn property(obj: JsAny) -> JsAny @ts { obj["data-id"] }
"#);
    assert!(out.contains("Math.round((marker.x - game.x) * k)"), "{out}");
    assert!(out.contains("obj.get('data-id')"), "{out}");
    assert!(out.contains("obj['data-id']"), "{out}");
}

// ------------------------------------------------------------- types

#[test]
fn a_struct_is_an_interface_and_each_type_has_one_spelling() {
    let src = "struct P { x: int, y: float, name: str, ok: bool, tags: [str], maybe: [int?], more: {int}, next: P?, f: (int, str) -> bool }\n";
    assert_eq!(
        module(src),
        "export interface P {\n    x: number;\n    y: number;\n    name: string;\n    ok: boolean;\n    tags: string[];\n    maybe: (number | null)[];\n    more: Record<string, number>;\n    next: P | null;\n    f: (a: number, b: string) => boolean;\n}\n"
    );
}

#[test]
fn an_enum_is_a_union_tagged_with_the_variant_name() {
    let src = "enum Shape { Circle(float), Rect { w: float, h: float }, Dot }\n";
    assert_eq!(module(src), "export type Shape = { tag: 'Circle'; _0: number } | { tag: 'Rect'; w: number; h: number } | { tag: 'Dot' };\n");
}

#[test]
fn a_long_enum_puts_one_variant_on_each_line() {
    let src = "enum Event { Joined { person: str, at: int }, Left { person: str, at: int }, Renamed { person: str, name: str } }\n";
    assert_eq!(
        module(src),
        "export type Event =\n    | { tag: 'Joined'; person: string; at: number }\n    | { tag: 'Left'; person: string; at: number }\n    | { tag: 'Renamed'; person: string; name: string };\n"
    );
}

// --------------------------------------------------------- functions

#[test]
fn an_if_in_tail_position_is_an_early_return() {
    let src = "fn sign(n: int) -> int {\n    if n > 0 { 1 } else if n < 0 { -1 } else { 0 }\n}\n";
    assert_eq!(module(src), "export function sign(n: number): number {\n    if (n > 0) return 1;\n    if (n < 0) return -1;\n    return 0;\n}\n");
}

#[test]
fn an_if_in_value_position_is_a_ternary() {
    let src = "fn who(by: str) -> str {\n    let name = if by == \"\" { \"The owner\" } else { by };\n    name\n}\n";
    assert_eq!(module(src), "export function who(by: string): string {\n    const name = by === '' ? 'The owner' : by;\n    return name;\n}\n");
}

#[test]
fn a_match_on_an_enum_is_a_switch_on_its_tag() {
    let src = "enum Shape { Circle(float), Rect { w: float, h: float }, Dot }\n\
               fn area(s: Shape) -> float {\n    match s {\n        Shape::Circle(r) => 3.0 * r * r,\n        Shape::Rect { w, h } => w * h,\n        Shape::Dot => 0.0,\n    }\n}\n";
    let want = "export function area(s: Shape): number {\n    switch (s.tag) {\n        case 'Circle': {\n            const r = s._0;\n            return 3 * r * r;\n        }\n        case 'Rect': {\n            const w = s.w;\n            const h = s.h;\n            return w * h;\n        }\n        case 'Dot':\n            return 0;\n    }\n}\n";
    assert_eq!(module(src).split_once("\n\n").unwrap().1, want);
}

#[test]
fn a_match_on_literals_is_a_switch_with_a_default() {
    let src = "fn word(role: str) -> str {\n    match role {\n        \"read\" => \"can view\",\n        \"write\" => \"can edit\",\n        _ => \"can manage\",\n    }\n}\n";
    assert_eq!(
        module(src),
        "export function word(role: string): string {\n    switch (role) {\n        case 'read':\n            return 'can view';\n        case 'write':\n            return 'can edit';\n        default:\n            return 'can manage';\n    }\n}\n"
    );
}

#[test]
fn a_match_on_an_option_is_a_null_test() {
    let src = "struct G { page: str }\n\
               fn here(g: G?, target: str) -> bool {\n    match g {\n        null => false,\n        guest? => guest.page == target,\n    }\n}\n";
    let want = "export function here(g: G | null, target: string): boolean {\n    if (g == null) return false;\n    const guest = g;\n    return guest.page === target;\n}\n";
    assert_eq!(module(src).split_once("\n\n").unwrap().1, want);
}

// r[verify lina.eq.null]
#[test]
fn a_test_against_null_is_a_nullish_test() {
    // A queue entry made as `{ entries: [] }` has no timer: TypeScript reads it
    // as undefined. `=== null` called that present, so the flush timer was never
    // set and every post-quantum write waited forever.
    let src = "fn unset(t: float?) -> bool {\n    return t == null;\n}\n\
               fn set(t: float?) -> bool {\n    return null != t;\n}\n\
               fn same(a: float, b: float) -> bool {\n    return a == b;\n}\n";
    let got = module(src);
    assert!(got.contains("return t == null;"), "{got}");
    assert!(got.contains("return null != t;"), "{got}");
    assert!(got.contains("return a === b;"), "{got}");
}

/// hostcaps maps a classified native to `null` and tells it from an unknown one with
/// `cap == undefined`. The loose test made both alike, so every utility native asked for
/// every host power.
// r[verify lina.eq.null]
#[test]
fn a_test_against_undefined_stays_strict() {
    let src = "fn unknown(cap: str? | Undef) -> bool {\n    return cap == undefined;\n}\n\
               fn known(cap: str? | Undef) -> bool {\n    return undefined != cap;\n}\n";
    let got = module(src);
    assert!(got.contains("return cap === undefined;"), "{got}");
    assert!(got.contains("return undefined !== cap;"), "{got}");
}

#[test]
fn lets_closures_methods_and_integer_arithmetic() {
    let src = "fn total(xs: [int], k: int) -> int {\n    let big = xs.filter(|x| x > k).map(|x| x * 2);\n    let n = big.len();\n    if n == 0 { return 0; }\n    (n ~/ 2) + (n mod 2) - k\n}\n";
    assert_eq!(
        module(src),
        "export function total(xs: number[], k: number): number {\n    const big = xs.filter((x) => x > k).map((x) => x * 2);\n    const n = big.length;\n    if (n === 0) return 0;\n    return Math.trunc(n / 2) + n % 2 - k;\n}\n"
    );
}

#[test]
fn the_method_table() {
    let src = "fn f(xs: [str], xss: [[str]], s: str) -> bool {\n    xs.any(|x| x.starts_with(s)) and xs.all(|x| x.ends_with(\"!\")) or xss.flatten().join(\", \").contains(s) or xs.contains(\"a\")\n}\n";
    assert_eq!(
        module(src),
        "export function f(xs: string[], xss: string[][], s: string): boolean {\n    return xs.some((x) => x.startsWith(s)) && xs.every((x) => x.endsWith('!')) || xss.flat().join(', ').includes(s) || xs.includes('a');\n}\n"
    );
}

#[test]
fn names_strings_and_struct_literals() {
    let src = "struct Tag { label: str, n: int }\n\
               fn make_tag(first_name: str, n: int) -> Tag {\n    let label = f\"{first_name} has {n}\";\n    Tag { label, n }\n}\n\
               fn plain_tag() -> Tag { Tag { label: \"it's\", n: 0 } }\n\
               fn by_place(label: str) -> Tag { Tag(label, 3) }\n";
    let want = "export function makeTag(firstName: string, n: number): Tag {\n    const label = `${firstName} has ${n}`;\n    return { label, n };\n}\n\n\
                export function plainTag(): Tag {\n    return { label: 'it\\'s', n: 0 };\n}\n\n\
                export function byPlace(label: string): Tag {\n    return { label, n: 3 };\n}\n";
    assert_eq!(module(src).split_once("\n\n").unwrap().1, want);
}

#[test]
fn variants_are_made_as_tagged_objects() {
    let src = "enum Shape { Circle(float), Rect { w: float, h: float }, Dot }\n\
               fn shapes(w: float) -> [Shape] { [Shape::Dot, Shape::Circle(2.5), Shape::Rect { w, h: 1.0 }] }\n";
    let want = "export function shapes(w: number): Shape[] {\n    return [{ tag: 'Dot' }, { tag: 'Circle', _0: 2.5 }, { tag: 'Rect', w, h: 1 }];\n}\n";
    assert_eq!(module(src).split_once("\n\n").unwrap().1, want);
}

#[test]
fn a_dict_reads_as_an_object_and_a_missing_key_is_null() {
    let src = "fn port(conf: {int}, fallback: int?) -> int {\n    conf[\"port\"] ?? fallback ?? 80\n}\n\
               fn raw(conf: {int}) -> int? { conf[\"http port\"] }\n\
               fn on(conf: {int}) -> bool { conf[\"on\"] == 1 }\n\
               fn made(n: int) -> {int} { { port: n, \"http port\": 80 } }\n";
    let want = "export function port(conf: Record<string, number>, fallback: number | null): number {\n    return conf.port ?? fallback ?? 80;\n}\n\n\
                export function raw(conf: Record<string, number>): number | null {\n    return (conf['http port'] ?? null);\n}\n\n\
                export function on(conf: Record<string, number>): boolean {\n    return conf.on === 1;\n}\n\n\
                export function made(n: number): Record<string, number> {\n    return { port: n, 'http port': 80 };\n}\n";
    assert_eq!(module(src), want);
}

#[test]
fn a_local_that_holds_a_struct_or_an_enum_states_its_type() {
    let src = "enum Kind { A, B }\nstruct Line { kind: Kind }\n\
               fn lines(both: bool) -> [Line] {\n    let first = Line { kind: Kind::A };\n    let rest = if both { [Line { kind: Kind::B }] } else { [] };\n    [[first], rest].flatten()\n}\n";
    let want = "export function lines(both: boolean): Line[] {\n    const first: Line = { kind: { tag: 'A' } };\n    const rest: Line[] = both ? [{ kind: { tag: 'B' } }] : [];\n    return [[first], rest].flat();\n}\n";
    assert_eq!(module(src).splitn(3, "\n\n").nth(2).unwrap(), want);
}

#[test]
fn comments_above_an_item_come_with_it() {
    let src = "// The file's own words.\n// r[impl some.rule]\n\n/// What a point is.\nstruct P {\n    /// Across.\n    x: int,\n}\n\n// Not attached to an item: dropped.\n\n/// One more.\n// r[impl other.rule]\nfn one() -> int { 1 }\n";
    assert_eq!(
        module(src),
        "// The file's own words.\n// r[impl some.rule]\n\n/// What a point is.\nexport interface P {\n    /// Across.\n    x: number;\n}\n\n/// One more.\n// r[impl other.rule]\nexport function one(): number {\n    return 1;\n}\n"
    );
}

#[test]
fn the_header_names_the_source_the_tool_and_the_command() {
    let out = eject("fn one() -> int { 1 }\ncheck one() == 1\n", &WITH_TESTS).unwrap();
    let header = "// Generated by tsgen (host/tsgen) from rules/a.lina. Do not edit this file.\n// Edit the .lina source, then run this from the repo root:\n//   cargo run -p tsgen -- rules/a.lina src/a.gen.ts --tests test/a.gen.test.ts\n\n";
    assert!(out.module.starts_with(header), "{}", out.module);
    assert!(out.tests.unwrap().starts_with(header));
}

#[test]
fn the_same_source_gives_the_same_bytes() {
    let src = "struct P { x: int }\nfn x_of(p: P) -> int { p.x }\ncheck x_of(P { x: 2 }) == 2\n";
    let (a, b) = (eject(src, &WITH_TESTS).unwrap(), eject(src, &WITH_TESTS).unwrap());
    assert_eq!((a.module, a.tests), (b.module, b.tests));
}

// ------------------------------------------------------------ checks

#[test]
fn each_check_is_one_test_named_by_its_text() {
    let src = "struct P { x: int }\nfn bump(p: P) -> P { P { x: p.x + 1 } }\nfn is_big(p: P) -> bool { p.x > 9 }\n\n\
               // Bumping adds one.\n// r[verify some.rule]\ncheck bump(P { x: 1 }) == P { x: 2 }\ncheck bump(P { x: 1 }) != P { x: 1 }, is_big(P { x: 10 })\ncheck not is_big(bump(P { x: 1 }))\ncheck [bump(P { x: 1 })][0].x == 2\n";
    let out = eject(src, &WITH_TESTS).unwrap().tests.unwrap();
    assert!(out.contains("import test from 'node:test';\nimport assert from 'node:assert/strict';\nimport { bump, isBig } from '../src/a.gen.ts';\n"), "{out}");
    assert_eq!(
        cases(src),
        "// Bumping adds one.\n// r[verify some.rule]\ntest('bump(P { x: 1 }) == P { x: 2 }', () => {\n    assert.deepEqual(bump({ x: 1 }), { x: 2 });\n});\n\n\
         test('bump(P { x: 1 }) != P { x: 1 }', () => {\n    assert.notDeepEqual(bump({ x: 1 }), { x: 1 });\n});\n\n\
         test('is_big(P { x: 10 })', () => {\n    assert.equal(isBig({ x: 10 }), true);\n});\n\n\
         test('not is_big(bump(P { x: 1 }))', () => {\n    assert.equal(isBig(bump({ x: 1 })), false);\n});\n\n\
         test('[bump(P { x: 1 })][0].x == 2', () => {\n    assert.deepEqual([bump({ x: 1 })][0].x, 2);\n});\n"
    );
}

#[test]
fn a_tests_file_needs_a_check() {
    let got = eject("fn one() -> int { 1 }\n", &WITH_TESTS).err().unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].construct, "file with no checks");
}

// ---------------------------------------------------------- refusals

#[test]
fn a_refusal_prints_its_place_its_construct_and_the_reason() {
    let got = refusals("struct P { x: int }\nfn same(a: P, b: P) -> bool { a == b }\n");
    assert_eq!(
        got[0].to_string(),
        "2:31: cannot eject `==`: neither side is proven to be a number, a str, a bool or null, and TypeScript `===` compares objects by identity"
    );
}

#[test]
fn what_the_two_languages_read_differently_is_refused() {
    refused("struct P { x: int }\nfn same(a: P, b: P) -> bool { a == b }\n", "`==`", "a == b");
    refused("fn cat(a: [int], b: [int]) -> [int] { a + b }\n", "operator `+`", "a + b");
    refused("fn before(a: str, b: str) -> bool { a < b }\n", "`<`", "a < b");
    refused("fn first(xs: [int]) -> int { xs[true] }\n", "list index", "xs[true]");
    refused("fn show(x: float) -> str { f\"{x}\" }\n", "f-string hole", "x}");
    refused("fn n(s: str) -> int { s.len() }\n", "method `len`", "len()");
    refused("struct P { x: int }\nfn has(ps: [P], p: P) -> bool { ps.contains(p) }\n", "method `contains`", "contains(p)");
    refused("fn pick(xs: [int], k: {int}) -> int? { k[\"a\"]?.abs() }\n", "option chain `?.`", "k[\"a\"]?");
    refused("fn get(d: {int}, k: str) -> int? { d[k] }\n", "computed dict key", "k] }");
    refused("fn get(d: {int}) -> int? { d[\"constructor\"] }\n", "dict key `constructor`", "\"constructor\"");
}

#[test]
fn what_is_outside_the_subset_is_refused() {
    refused("fn f(a: int) -> int {\n    let b = a;\n    let b = b + 1;\n    b\n}\n", "second `let b` in one block", "b = b + 1");
    refused("fn f(x: int) { x }\n", "function without a return type", "f(x");
    refused("fn f(x: int, y = 2) -> int { x }\n", "parameter without a name and a type", "y = 2");
    refused("enum E { A(int), B }\nfn f(x: E) -> int {\n    let y = match x { E::A(n) => n, E::B => 0 };\n    y\n}\n", "match where a value is needed", "match x");
    refused("fn f(x: float) -> px { x }\n", "type `px`", "f(x");
    refused("use std::parse;\n", "use", "use std");
    refused("let a = 1;\n", "top-level let", "let a");
    refused("struct P { x: int }\nimpl P {\n    fn double(self) -> int { self.x * 2 }\n}\n", "impl block", "impl P");
    refused("fn f(x: int) -> int { g(x) }\n", "name `g`", "g(x)");
    refused("fn f(delete: int) -> int { delete }\n", "name `delete`", "delete: int");
}

#[test]
fn v2_tuples_generics_ranges_while_math_dicts_and_classes() {
    let src = "\
type Pair<A, B> = (A, B);

struct Counter @ts(class) {
    n: int,
}

impl Counter {
    fn bump(self, by: int = 1) -> int {
        self.n += by;
        self.n
    }
}

fn id<T>(x: T) -> T { x }

fn sum_range(limit: int, scores: {int}) -> (int, int) {
    let total = 0;
    for i in 0..limit {
        total += i.abs();
    }
    let k = 0;
    while k < 3 {
        k += 1;
    }
    let hit = scores.get(\"a\") ?? 0;
    (total + hit, k)
}
";
    let got = module(src);
    assert!(got.contains("export type Pair<A, B> = [A, B];"), "{got}");
    assert!(got.contains("export class Counter {"), "{got}");
    assert!(got.contains("bump(by: number = 1): number {"), "{got}");
    assert!(got.contains("this.n += by;"), "{got}");
    assert!(got.contains("export function id<T>(x: T): T {"), "{got}");
    assert!(got.contains("for (let i = 0; i < limit; i++) {"), "{got}");
    assert!(got.contains("Math.abs(i)"), "{got}");
    assert!(got.contains("while (k < 3) {"), "{got}");
    assert!(got.contains("Object.hasOwn(scores, 'a') ? scores['a'] : null"), "{got}");
    assert!(got.contains("return [total + hit, k];"), "{got}");
}

#[test]
fn upgraded_subset_const_string_union_for_loops_and_field_closures() {
    let src = "\
enum Role @ts(string_union, snake_case) { Read, Write, Admin }

const MAX_ITEMS: int = 100;

struct Ctx {
    label: (str) -> str,
}

fn sum_positive(xs: [int]) -> int {
    let total = 0;
    for x in xs {
        if x <= 0 { continue; }
        total += x;
    }
    total
}

fn describe(role: Role, ctx: Ctx, who: str) -> str {
    let verb = match role {
        Role::Read => \"view\",
        Role::Write => \"edit\",
        Role::Admin => \"manage\",
    };
    f\"{ctx.label(who)} can {verb}\"
}
";
    let got = module(src);
    assert!(got.contains("export type Role = 'read' | 'write' | 'admin';"), "{got}");
    assert!(got.contains("export const MAX_ITEMS: number = 100;"), "{got}");
    assert!(got.contains("let total = 0;"), "{got}");
    assert!(got.contains("for (const x of xs) {"), "{got}");
    assert!(got.contains("total += x;"), "{got}");
    assert!(got.contains("const verb = role === 'read' ? 'view' : role === 'write' ? 'edit' : 'manage';"), "{got}");
    assert!(got.contains("`${ctx.label(who)} can ${verb}`"), "{got}");
}

#[test]
fn svelte_ejection_lowers_runes_and_html_markup() {
    let src = "\
// A tiny counter component.

struct Props @svelte(props) {
    title: str,
}

const count: int @svelte(state) = 0;

const loud: bool @svelte(derived) = count > 3;

fn inc() -> () {
    count += 1;
}

fn view() -> Html @svelte(view) {
    html {
        <section class=\"counter\">
            <h2>{title}</h2>
            <button class:hot={loud} on:click={|| inc()}>f\"Count: {count}\"</button>
        </section>
    }
}

const STYLE: str @svelte(style) = \"\"\"
.counter { display: flex; }
\"\"\";
";
    let p = Paths { source: "components/Counter.lina", module: "src/Counter.gen.svelte", tests: None };
    let out = eject_svelte(src, &p).unwrap_or_else(|r| panic!("refused: {r:?}")).module;
    assert!(out.contains("<script lang=\"ts\">"), "{out}");
    assert!(out.contains("let { title }: Props = $props();"), "{out}");
    assert!(out.contains("let count: number = $state(0);"), "{out}");
    assert!(out.contains("const loud: boolean = $derived(count > 3);"), "{out}");
    assert!(out.contains("count += 1;"), "{out}");
    assert!(out.contains("<section class=\"counter\">"), "{out}");
    assert!(out.contains("<h2>{title}</h2>"), "{out}");
    assert!(out.contains("<button class:hot={loud} onclick={() => void inc()}>Count: {count}</button>"), "{out}");
    assert!(out.contains("<style>\n    .counter { display: flex; }\n</style>"), "{out}");
}

#[test]
fn two_names_must_not_meet_in_typescript() {
    refused("fn a_b() -> int { 1 }\nfn aB() -> int { 2 }\n", "name `a_b`", "a_b");
    refused("fn f(a_b: int, aB: int) -> int { a_b }\n", "name `aB`", "aB: int");
}

#[test]
fn every_refusal_in_a_file_is_reported() {
    let got = refusals("fn cat(a: [int], b: [int]) -> [int] { a + b }\nfn first(xs: [int]) -> int { xs[true] }\n");
    let constructs: Vec<&str> = got.iter().map(|r| r.construct.as_str()).collect();
    assert_eq!(constructs, ["operator `+`", "list index"]);
}

#[test]
fn a_file_that_does_not_parse_is_refused() {
    let got = refusals("fn f( -> int { 1 }\n");
    assert_eq!(got[0].construct, "parse error");
    assert_eq!(got[0].line, 1);
}

#[test]
fn native_syntax_eliminates_js_shims() {
    let src = r#"
struct Ev {
    type: str,
    match: bool,
}

struct Bag @ts(class) {
    items: [str],
}

impl Bag {
    fn delete(self, key: str) -> bool {
        key.utf16_len() > 0
    }
    async fn load(self, url: str) -> str {
        let r = await fetch_it(url);
        r
    }
}

fn fetch_it(url: str) -> JsAny @ts(import, "./net") { null }

pub async fn demo(ev: Ev?, opt?: str, ...rest: [str]) -> JsAny {
    let x: JsAny = ev?.type;
    x ??= opt;
    let first = rest?.[0];
    let arr = [...rest, first];
    let obj = { ...ev, type: "ok", in: 1 };
    let cb = async |a, b?: str, ...more| await fetch_it(a);
    let m = re"/^[a-z]+$/gi";
    let esc = "\x1b[31m\u{0}";
    cb?.(esc, ...arr)
}
"#;
    let out = module(src);
    assert!(out.contains("export interface Ev {\n    type: string;\n    match: boolean;\n}"), "{out}");
    assert!(out.contains("delete(key: string): boolean"), "{out}");
    assert!(out.contains("async load(url: string): Promise<string>"), "{out}");
    assert!(out.contains("export async function demo(ev: Ev | null, opt?: string, ...rest: string[]): Promise<any>"), "{out}");
    assert!(out.contains("let x: any = ev?.type;"), "{out}");
    assert!(out.contains("x ??= opt;"), "{out}");
    assert!(out.contains("const first = rest?.[0];"), "{out}");
    assert!(out.contains("const arr = [...rest, first];"), "{out}");
    assert!(out.contains("const obj = { ...ev, type: 'ok', in: 1 };"), "{out}");
    assert!(out.contains("const cb = async (a, b?: string, ...more) => (await fetchIt(a));"), "{out}");
    assert!(out.contains("const m = new RegExp('^[a-z]+$', 'gi');"), "{out}");
    assert!(out.contains("const esc = '\\x1b[31m\\x00';"), "{out}");
    assert!(out.contains("return cb?.(esc, ...arr);"), "{out}");
}

#[test]
fn svelte_v2_directives_snippets_and_prop_defaults() {
    let src = r#"
struct Props @svelte(props) {
    label: str,
    count: int = 3,
    attrs: JsAny,
}

const text: str @svelte(state) = "";

fn focus_el(node: JsAny) -> () @ts(import, "./actions") {}

fn badge(msg: str) -> Html @svelte(snippet) {
    html {
        <span class="badge">{msg}</span>
    }
}

fn view() -> Html @svelte(view) {
    html {
        <div {...attrs} style:opacity={count}>
            <input bind:value={text} use:focus_el />
            {@html label}
            {@render badge(label)}
        </div>
    }
}
"#;
    let p = Paths { source: "components/Box.lina", module: "src/Box.gen.svelte", tests: None };
    let out = eject_svelte(src, &p).unwrap_or_else(|r| panic!("refused: {r:?}")).module;
    assert!(out.contains("count?: number;"), "{out}");
    assert!(out.contains("let { label, count = 3, attrs }: Props = $props();"), "{out}");
    assert!(out.contains("{#snippet badge(msg: string)}"), "{out}");
    assert!(out.contains("<div {...attrs} style:opacity={count}>"), "{out}");
    assert!(out.contains("<input bind:value={text} use:focus_el />"), "{out}");
    assert!(out.contains("{@html label}"), "{out}");
    assert!(out.contains("{@render badge(label)}"), "{out}");
}

#[test]
fn svelte_zero_attribute_component_with_native_style_block() {
    let src = r#"
props {
    title: str,
    subtitle?: str,
    step: int = 1,
}

const MAX = 10;
let count: int = 0;
const loud: bool = count > 3;

fn inc() -> () {
    count += step;
}

effect {
    let seen = count;
    return || {
        js_void(seen);
    };
}

html {
    <section class="card" class:loud={loud}>
        <h2>{title}</h2>
        <button on:click={|| inc()}>"Count: " {count} " / " {MAX}</button>
    </section>
}

style {
    .card {
        display: flex;
        padding: 4px 12px;
        color: #701c27;
        &.loud {
            background: var(--warn, #fff);
        }
        &:focus-visible {
            outline: 2px solid var(--focus);
        }
    }
    @media (max-width: 640px) {
        .card {
            padding: 2px 6px;
        }
    }
}
"#;
    let p = Paths { source: "components/ZeroAttr.lina", module: "src/ZeroAttr.gen.svelte", tests: None };
    let out = eject_svelte(src, &p).unwrap_or_else(|r| panic!("refused: {r:?}")).module;
    assert!(out.contains("subtitle?: string;"), "{out}");
    assert!(out.contains("step?: number;"), "{out}");
    assert!(out.contains("let { title, subtitle, step = 1 }: Props = $props();"), "{out}");
    assert!(out.contains("const MAX = 10;"), "{out}");
    assert!(out.contains("let count: number = $state(0);"), "{out}");
    assert!(out.contains("const loud: boolean = $derived(count > 3);"), "{out}");
    assert!(out.contains("$effect(() => {"), "{out}");
    assert!(out.contains("<section class=\"card\" class:loud={loud}>"), "{out}");
    assert!(out.contains(".card.loud {\n        background: var(--warn, #fff);\n    }"), "{out}");
    assert!(out.contains(".card:focus-visible {\n        outline: 2px solid var(--focus);\n    }"), "{out}");
    assert!(out.contains("@media (max-width: 640px) {\n        .card {\n            padding: 2px 6px;\n        }\n    }"), "{out}");
}

#[test]
fn host_use_imports_eliminate_dummy_stubs() {
    let src = r#"
use "./note-picture"::NotePicture;
use "./UiIcon.svelte" as UiIcon;
use "svelte"::onMount;
use "./app/state/net.svelte"::{net, files as fileStore};

props {
    picture: NotePicture,
}

let open = false;
const ready = open and net.online;

onMount(|| {
    js_void(fileStore.count);
});

html {
    <div>
        <UiIcon name="star" size={14} />
        <span>{if ready { picture.id } else { "" }}</span>
    </div>
}
"#;
    let p = Paths { source: "components/UseDemo.lina", module: "src/UseDemo.gen.svelte", tests: None };
    let out = eject_svelte(src, &p).unwrap_or_else(|r| panic!("refused: {r:?}")).module;
    assert!(out.contains("import type { NotePicture } from './note-picture';"), "{out}");
    assert!(out.contains("import UiIcon from './UiIcon.svelte';"), "{out}");
    assert!(out.contains("import { onMount } from 'svelte';"), "{out}");
    assert!(out.contains("import { files as fileStore, net } from './app/state/net.svelte';"), "{out}");
    assert!(out.contains("let open = $state(false);"), "{out}");
    assert!(out.contains("const ready = $derived(open && net.online);"), "{out}");
}

#[test]
fn obelus_and_div_eject_to_trunc_and_quot_rem_tuple() {
    let src = r#"
fn mid(a: int, b: int) -> int {
    (a + b) ÷ 2
}

fn half(n: int) -> int {
    n div 2
}

fn split(a: int, b: int) -> int {
    let (q, r) = quot_rem(a, b);
    q * 10 + r
}
"#;
    let p = Paths { source: "rules/div.lina", module: "src/div.gen.ts", tests: None };
    let out = eject(src, &p).unwrap_or_else(|r| panic!("refused: {r:?}")).module;
    assert!(out.contains("Math.trunc((a + b) / 2)"), "{out}");
    assert!(out.contains("Math.trunc(n / 2)"), "{out}");
    assert!(out.contains("const [q, r] = [Math.trunc(a / b), a % b];"), "{out}");
}

#[test]
fn range_for_wraps_low_precedence_coalesce_bound() {
    let src = r#"
fn count(n: int?) -> int {
    let total = 0;
    for x in 0..(n ?? 0) {
        total += x;
    }
    total
}
"#;
    let p = Paths { source: "rules/range_prec.lina", module: "src/range_prec.gen.ts", tests: None };
    let out = eject(src, &p).unwrap_or_else(|r| panic!("refused: {r:?}")).module;
    assert!(out.contains("for (let x = 0; x < (n ?? 0); x++)"), "{out}");
}

#[test]
fn abortsignal_any_is_not_rewritten_to_some() {
    let src = r#"
struct AbortSignal @ts(global) {}

fn race(sigs: [AbortSignal]) -> AbortSignal {
    AbortSignal.any(sigs)
}
"#;
    let p = Paths { source: "rules/abort_any.lina", module: "src/abort_any.gen.ts", tests: None };
    let out = eject(src, &p).unwrap_or_else(|r| panic!("refused: {r:?}")).module;
    assert!(out.contains("AbortSignal.any(sigs)"), "{out}");
    assert!(!out.contains("AbortSignal.some("), "{out}");
}

#[test]
fn closure_calling_async_unit_fn_preserves_promise() {
    let src = r#"
struct Promise @ts(global) {}

async fn work(x: int) -> () @ts(private) {
    let _ = x;
}

fn run_all(xs: [int]) -> Promise {
    Promise.all(xs.map(|x| work(x)))
}
"#;
    let p = Paths { source: "rules/async_unit.lina", module: "src/async_unit.gen.ts", tests: None };
    let out = eject(src, &p).unwrap_or_else(|r| panic!("refused: {r:?}")).module;
    assert!(out.contains("xs.map((x) => work(x))"), "{out}");
    assert!(!out.contains("void work(x)"), "{out}");
}

#[test]
fn class_static_field_inits_emit_static_properties() {
    let src = r#"
struct Box @ts(class) {
    count: float,
    tag: str?,
}

impl Box {
    fn __init_count() -> JsAny @ts(field_init, "count") @ts(static) {
        0
    }

    fn __init_tag() -> JsAny @ts(field_init, "tag") @ts(static) {
        js_uninit()
    }
}
"#;
    let p = Paths { source: "rules/static_field.lina", module: "src/static_field.gen.ts", tests: None };
    let out = eject(src, &p).unwrap_or_else(|r| panic!("refused: {r:?}")).module;
    assert!(out.contains("static count: number = 0;"), "{out}");
    assert!(out.contains("static tag: string | null;"), "{out}");
    assert!(!out.contains("constructor(init:"), "{out}");
}

// ------------------------------------------------------ ergonomics wave

/// Trap A: an omitted `@ts(optional)` field is `undefined`, and `undefined === null` is
/// false. `== null` against a nullish value ejects as the loose test. The two checks run
/// under node, where the strict form failed the second one.
#[test]
fn null_tests_on_optional_fields_are_loose() {
    let src = "struct Row @ts(optional, note) { id: int, note: str? }\nfn has_note(r: Row) -> bool { r.note != null }\nfn no_note(r: Row) -> bool { r.note == null }\ncheck has_note(Row { id: 1, note: \"x\" })\ncheck !has_note(Row { id: 1, note: null }) && no_note(Row { id: 2, note: null })\n";
    let out = module(src);
    assert!(out.contains("r.note != null"), "{out}");
    assert!(out.contains("r.note == null"), "{out}");
    assert!(!out.contains("=== null") && !out.contains("!== null"), "{out}");
    let Ok(node) = std::process::Command::new("node").arg("--version").output() else { return };
    if !node.status.success() {
        return;
    }
    let ejected = eject(src, &WITH_TESTS).unwrap_or_else(|r| panic!("refused: {r:?}"));
    let dir = std::env::temp_dir().join(format!("tsgen-trap-a-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("test")).unwrap();
    std::fs::write(dir.join("src/a.gen.ts"), &ejected.module).unwrap();
    std::fs::write(dir.join("test/a.gen.test.ts"), ejected.tests.unwrap()).unwrap();
    std::fs::write(dir.join("package.json"), "{\"type\":\"module\"}").unwrap();
    let run = std::process::Command::new("node").arg("--test").arg("test/a.gen.test.ts").current_dir(&dir).output().unwrap();
    let text = String::from_utf8_lossy(&run.stdout).to_string() + &String::from_utf8_lossy(&run.stderr);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(run.status.success(), "{text}");
    assert!(text.contains("pass 2"), "{text}");
}

#[test]
fn null_tests_between_plain_values_stay_strict() {
    let out = module("fn same(a: int, b: int) -> bool { a == b }\n");
    assert!(out.contains("a === b"), "{out}");
}

// r[verify lina.str.re]
#[test]
fn regex_literal_methods_eject_to_regexp() {
    let src = r#"fn words(s: str) -> [str] { re"\w+".find_all(s) }
fn has_digit(s: str) -> bool { re"/\d/".is_match(s) }
fn first(s: str) -> str? { re"\d+".find(s) }
fn tidy(s: str) -> str { re"\s+".replace_all(s, " ") }
fn parts(s: str) -> [str] { re"(\w+)=(\w+)".captures(s) }
"#;
    let out = module(src);
    assert!(out.contains(r"Array.from(s.matchAll(new RegExp('\\w+', 'g')), (__m) => __m[0])"), "{out}");
    assert!(out.contains(r"(s.search(new RegExp('\\d')) >= 0)"), "{out}");
    assert!(out.contains(r"(s.match(new RegExp('\\d+'))?.[0] ?? null)"), "{out}");
    assert!(out.contains(r"s.replace(new RegExp('\\s+', 'g'), ' ')"), "{out}");
    let dynamic = module("fn t(r: Regex, s: str) -> str { r.replace_all(s, \"-\") }\n");
    assert!(dynamic.contains("s.replace(new RegExp(r.source, r.flags.replace('g', '') + 'g'), '-')"), "{dynamic}");
    assert!(out.contains("Array.from(__m, (x) => x ?? '') : [])"), "{out}");
}

// r[verify lina.fstring.spec]
#[test]
fn format_specs_eject_to_one_js_expression() {
    let src = r#"fn row(name: str, n: int, x: float) -> str { f"{name:<8}|{n:>6}|{n:06}|{x:.2}|{n:,}|{n:x}|{x:.1%}" }
"#;
    let out = module(src);
    assert!(out.contains("${name.padEnd(8, ' ')}"), "{out}");
    assert!(out.contains("${String(n).padStart(6, ' ')}"), "{out}");
    assert!(out.contains("${x.toFixed(2)}"), "{out}");
    assert!(out.contains("${n.toString(16)}"), "{out}");
    assert!(out.contains("${(x * 100).toFixed(1) + '%'}"), "{out}");
    refused("fn f(x: float) -> str { f\"{x:>6}\" }\n", "format spec `>6`", "x:>6");
}

/// Eject `src` beside the sibling kits `kits` (name, source) under
/// `rules/`, in a fresh temp root.
fn eject_beside(tag: &str, kits: &[(&str, &str)], src: &str) -> Result<String, Vec<Refusal>> {
    let root = std::env::temp_dir().join(format!("tsgen-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(root.join("rules")).unwrap();
    for (name, text) in kits {
        std::fs::write(root.join(format!("rules/{name}.lina")), text).unwrap();
    }
    let got = tsgen::eject_in(&root, src, &PATHS).map(|o| o.module);
    let _ = std::fs::remove_dir_all(&root);
    got
}

const KIT_A: &str = "pub struct Op { name: str, n: int }\npub fn helper(n: int) -> Op { Op { name: \"a\", n } }\npub const LIMIT: int = 3;\nfn hidden() -> int { 1 }\n";
const KIT_B: &str = "pub struct Op { label: str }\npub enum Kind @ts(string_union, snake_case) { Big, Small }\npub fn helper() -> Op { Op { label: \"b\" } }\n";

// r[verify lina.use.file]
// r[verify lina.use.page.as]
#[test]
fn two_kits_with_one_struct_name_eject_as_two_namespaces() {
    let src = "use \"kit-a\" as a;\nuse \"kit-b\" as b;\nstruct Op { local: bool }\nfn total() -> int { let x: a::Op = a::helper(2); x.n + a::LIMIT }\nfn label() -> str { b::helper().label }\nfn kind(s: str) -> b::Kind? { b::Kind::parse(s) }\nfn build() -> a::Op { a::Op { name: \"z\", n: 1 } }\nfn mine() -> Op { Op { local: true } }\n";
    let out = eject_beside("ns2", &[("kit-a", KIT_A), ("kit-b", KIT_B)], src).unwrap_or_else(|r| panic!("refused: {r:?}"));
    assert!(out.contains("import * as a from './kit-a.gen.ts';\nimport * as b from './kit-b.gen.ts';\n"), "{out}");
    assert!(out.contains("export interface Op {\n    local: boolean;\n}"), "{out}");
    assert!(out.contains("const x: a.Op = a.helper(2);\n    return x.n + a.LIMIT;"), "{out}");
    assert!(out.contains("return b.helper().label;"), "{out}");
    assert!(out.contains("function kind(s: string): b.Kind | null"), "{out}");
    assert!(out.contains("(s as b.Kind)"), "{out}");
    assert!(out.contains("function build(): a.Op {\n    return { name: 'z', n: 1 };"), "{out}");
}

// r[verify lina.use.page.as]
#[test]
fn a_kit_alias_hides_the_kits_private_items() {
    let src = "use \"kit-a\" as a;\nfn f() -> int { a::hidden() }\n";
    let got = match eject_beside("nspriv", &[("kit-a", KIT_A)], src) {
        Ok(out) => panic!("ejected:\n{out}"),
        Err(r) => r,
    };
    assert!(got.iter().any(|r| r.construct.contains("::")), "{got:?}");
}

// r[verify lina.use.page.as]
#[test]
fn two_kit_namespaces_run_under_node_without_a_collision() {
    let Ok(node) = std::process::Command::new("node").arg("--version").output() else { return };
    if !node.status.success() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("tsgen-ns-run-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("rules")).unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("test")).unwrap();
    for (name, text) in [("kit-a", KIT_A), ("kit-b", KIT_B)] {
        std::fs::write(dir.join(format!("rules/{name}.lina")), text).unwrap();
        let source = format!("rules/{name}.lina");
        let module = format!("src/{name}.gen.ts");
        let p = Paths { source: &source, module: &module, tests: None };
        let out = eject(text, &p).unwrap_or_else(|r| panic!("{name} refused: {r:?}"));
        std::fs::write(dir.join(&module), out.module).unwrap();
    }
    let src = "use \"kit-a\" as a;\nuse \"kit-b\" as b;\nstruct Op { local: bool }\nfn total() -> int { let x: a::Op = a::helper(2); x.n + a::LIMIT }\nfn label() -> str { b::helper().label }\nfn known(s: str) -> bool { b::Kind::parse(s) != null }\nfn mine() -> bool { Op { local: true }.local }\ncheck total() == 5\ncheck label() == \"b\"\ncheck known(\"small\") && !known(\"huge\")\ncheck mine()\n";
    let ejected = tsgen::eject_in(&dir, src, &WITH_TESTS).unwrap_or_else(|r| panic!("refused: {r:?}"));
    std::fs::write(dir.join("src/a.gen.ts"), &ejected.module).unwrap();
    std::fs::write(dir.join("test/a.gen.test.ts"), ejected.tests.unwrap()).unwrap();
    std::fs::write(dir.join("package.json"), "{\"type\":\"module\"}").unwrap();
    let run = std::process::Command::new("node").arg("--test").arg("test/a.gen.test.ts").current_dir(&dir).output().unwrap();
    let text = String::from_utf8_lossy(&run.stdout).to_string() + &String::from_utf8_lossy(&run.stderr);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(run.status.success(), "{text}");
    assert!(text.contains("pass 4"), "{text}");
}

/// Eject `src` with its checks and run them under node. Returns false
/// when node is not installed.
fn run_checks(tag: &str, src: &str) -> bool {
    let Ok(node) = std::process::Command::new("node").arg("--version").output() else { return false };
    if !node.status.success() {
        return false;
    }
    let ejected = eject(src, &WITH_TESTS).unwrap_or_else(|r| panic!("refused: {r:?}"));
    let dir = std::env::temp_dir().join(format!("tsgen-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("test")).unwrap();
    std::fs::write(dir.join("src/a.gen.ts"), &ejected.module).unwrap();
    std::fs::write(dir.join("test/a.gen.test.ts"), ejected.tests.unwrap()).unwrap();
    std::fs::write(dir.join("package.json"), "{\"type\":\"module\"}").unwrap();
    let run = std::process::Command::new("node").arg("--test").arg("test/a.gen.test.ts").current_dir(&dir).output().unwrap();
    let text = String::from_utf8_lossy(&run.stdout).to_string() + &String::from_utf8_lossy(&run.stderr);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(run.status.success(), "{text}");
    assert!(!text.contains("fail 1"), "{text}");
    true
}

// r[verify lina.enum.text]
// r[verify lina.eject.twins]
#[test]
fn enum_parse_and_name_eject_for_both_enum_shapes() {
    let src = "enum Status @ts(string_union, snake_case) { Open, InReview }\nenum Dir { Up, Down }\nfn st(s: str) -> Status? { Status::parse(s) }\nfn sn(s: Status) -> str { s.name() }\nfn dr(s: str) -> Dir? { Dir::parse(s) }\nfn dn(d: Dir) -> str { d.name() }\ncheck st(\"in_review\") == Status::InReview\ncheck st(\"InReview\") == null\ncheck sn(Status::Open) == \"open\"\ncheck dr(\"Down\") != null && dr(\"down\") == null\ncheck dn(Dir::Up) == \"Up\"\n";
    let out = module(src);
    assert!(out.contains("(['open', 'in_review'] as string[]).includes(s) ? (s as Status) : null"), "{out}");
    assert!(out.contains("case 'Up': return { tag: 'Up' };"), "{out}");
    assert!(out.contains("function sn(s: Status): string {\n    return s;"), "{out}");
    assert!(out.contains("return d.tag;"), "{out}");
    run_checks("enumtext", src);
}

// r[verify lina.op.rem]
// r[verify lina.op.wrap]
// r[verify lina.eject.twins]
#[test]
fn rem_is_the_truncated_remainder_and_wrap_is_floored() {
    let src = "fn r(a: int, b: int) -> int { a rem b }\nfn w(a: int, b: int) -> int { a.wrap(b) }\nfn wf(a: float) -> float { (a * 2.0).wrap(3.0) }\ncheck r(-7, 3) == -1\ncheck w(-7, 3) == 2\ncheck w(7, 3) == 1\ncheck wf(-1.0) == 1.0\n";
    let out = module(src);
    assert!(out.contains("return a % b;"), "{out}");
    assert!(out.contains("return (((a % b) + b) % b);"), "{out}");
    assert!(out.contains("((x: number, n: number) => ((x % n) + n) % n)(a * 2, 3)"), "{out}");
    run_checks("wrap", src);
}

// r[verify lina.eject.twins]
#[test]
fn in_a_unit_is_a_scale() {
    assert_eq!(module("fn px(v: float) -> float { v.in(px) }\n"), "export function px(v: number): number {\n    return v * 1;\n}\n");
}

// r[verify lina.list.spread]
// r[verify lina.eject.twins]
#[test]
fn list_spread_ejects_as_array_spread() {
    let src = "fn sp(xs: [int], ys: [int]) -> [int] { [1, ...xs, ...ys, 2] }\nfn lead(xs: [int]) -> [int] { [...xs, 3] }\ncheck sp([3], [4, 5]).len() == 5\ncheck sp([3], [4, 5])[3] == 5\ncheck lead([1, 2])[2] == 3\n";
    let out = module(src);
    assert!(out.contains("return [1, ...xs, ...ys, 2];"), "{out}");
    assert!(out.contains("return [...xs, 3];"), "{out}");
    run_checks("spread", src);
}

// r[verify lina.eject.twins]
#[test]
fn postfix_unwrap_throws_on_null_in_the_pure_subset() {
    let src = "fn u(x: int?) -> int { x! }\nfn same(x: int) -> int { x! }\ncheck u(4) == 4\n";
    let out = module(src);
    assert!(out.contains("return (x ?? (() => { throw new Error('unwrapped null: `x` was null'); })());"), "{out}");
    assert!(out.contains("function same(x: number): number {\n    return x;"), "{out}");
    run_checks("unwrap", src);
}


/// A temp repo root holding `host/web/memex/js-globals.lina` with `globals`,
/// and the module `src` at `host/web/memex/m.lina`. Returns the ejected
/// module and the sources `batch::discover` finds.
fn eject_with_js_globals(tag: &str, globals: &str, src: &str) -> (String, Vec<String>) {
    let root = std::env::temp_dir().join(format!("tsgen-jsg-{tag}-{}", std::process::id()));
    let nina = root.join("host/web/memex");
    std::fs::create_dir_all(&nina).unwrap();
    std::fs::write(root.join(tsgen::JS_GLOBALS), globals).unwrap();
    std::fs::write(nina.join("m.lina"), src).unwrap();
    let paths = Paths { source: "host/web/memex/m.lina", module: "host/web/src/m.gen.ts", tests: None };
    let out = tsgen::eject_in(&root, src, &paths).unwrap_or_else(|r| panic!("refused: {r:?}")).module;
    let found = tsgen::batch::discover(&root).into_iter().map(|j| j.source).collect();
    let _ = std::fs::remove_dir_all(&root);
    (out, found)
}

const JS_GLOBALS_FIXTURE: &str = "const setTimeout: JsAny @ts(global) = null;\n\nstruct Math @ts(global) {}\n";

#[test]
fn a_module_names_a_shared_js_global_with_no_stub_of_its_own() {
    let src = "fn later(f: JsAny) -> JsAny { setTimeout(f, 10) }\nfn root2(x: float) -> float { Math.sqrt(x) }\n";
    let (out, found) = eject_with_js_globals("use", JS_GLOBALS_FIXTURE, src);
    assert!(out.contains("return setTimeout(f, 10);"), "{out}");
    assert!(out.contains("Math.sqrt(x)"), "{out}");
    assert!(!out.contains("import"), "a JS global needs no import:\n{out}");
    assert_eq!(found, vec!["host/web/memex/m.lina".to_string()], "js-globals.lina itself is never ejected");
}

#[test]
fn a_module_that_declares_the_name_keeps_its_own_item() {
    let src = "fn setTimeout(n: int) -> int { n + 1 }\nfn later() -> int { setTimeout(1) }\n";
    let (out, _) = eject_with_js_globals("own", JS_GLOBALS_FIXTURE, src);
    assert!(out.contains("export function setTimeout(n: number): number"), "{out}");
}

#[test]
fn an_inferred_annotation_imports_the_type_it_names() {
    // The source never spells `Stats`; the annotation tsgen infers for
    // `s` does, so the type import must stay.
    let src = r#"
struct Stats @ts(import, "./core") {}

fn stats_of(n: int) -> Stats @ts(import, "./core") { null }

pub fn demo() -> JsAny {
    let s = stats_of(1);
    s
}
"#;
    let out = module(src);
    assert!(out.contains("const s: Stats = statsOf(1);"), "{out}");
    assert!(out.contains("type Stats"), "the type import is kept:\n{out}");
}

/// A check may call a name the module imports: the tests file imports
/// it too, with the specifier moved to the tests file's folder.
#[test]
fn a_check_calls_an_imported_function() {
    let src = "fn helper(_x: int) -> int @ts(import, \"./helper.ts\") { 0 }\n\nfn twice(x: int) -> int { x * 2 }\n\ncheck helper(twice(2)) == 4\n";
    let out = eject(src, &WITH_TESTS).unwrap_or_else(|r| panic!("refused: {r:?}"));
    assert!(!out.module.contains("helper.ts"), "the module does not use helper:\n{}", out.module);
    let tests = out.tests.unwrap();
    assert!(tests.contains("import { twice } from '../src/a.gen.ts';"), "{tests}");
    assert!(tests.contains("import { helper } from '../src/helper.ts';"), "{tests}");
    assert!(tests.contains("assert.deepEqual(helper(twice(2)), 4);"), "{tests}");
}

/// A tests-only file ejects to one tests file that holds its own
/// functions, fixtures and imports, and imports no module.
#[test]
fn a_tests_only_file_holds_everything() {
    let paths = Paths { source: "checks/b.test.lina", module: "test/b.gen.test.ts", tests: None };
    let src = "fn parse(_s: str) -> int @ts(import, \"../src/b.ts\") { 0 }\n\nfn plus1(x: int) -> int { x + 1 }\n\nlet n = parse(\"41\");\ncheck plus1(n) == 42\n";
    let out = tsgen::eject_tests_in(std::path::Path::new("."), src, &paths).unwrap_or_else(|r| panic!("refused: {r:?}"));
    assert!(out.tests.is_none());
    let t = out.module;
    assert!(t.contains("import test from 'node:test';"), "{t}");
    assert!(t.contains("import { parse } from '../src/b.ts';"), "{t}");
    assert!(t.contains("function plus1(x: number): number"), "{t}");
    assert!(t.contains("const n = parse('41');"), "{t}");
    assert!(t.contains("assert.deepEqual(plus1(n), 42);"), "{t}");
    assert!(!t.contains("gen.ts'"), "no module import:\n{t}");
}

/// A block fixture that reassigns its own `let` declares it with `let`.
#[test]
fn a_block_fixture_reassigns_its_let() {
    let src = "fn one() -> int { 1 }\n\nlet total = {\n    let n = one();\n    n = n + one();\n    n\n};\ncheck total == 2\n";
    let tests = eject(src, &WITH_TESTS).unwrap_or_else(|r| panic!("refused: {r:?}")).tests.unwrap();
    assert!(tests.contains("let n = one();"), "{tests}");
}

/// A tests-only file whose functions and checks both use one import
/// names it once.
#[test]
fn a_tests_only_file_imports_a_name_once() {
    let paths = Paths { source: "checks/c.test.lina", module: "test/c.gen.test.ts", tests: None };
    let src = "fn f(_x: int) -> int @ts(import, \"../src/c.ts\") { 0 }\n\nfn g(_x: int) -> int @ts(import, \"../src/c.ts\") { 0 }\n\nfn h(x: int) -> int { f(x) }\n\ncheck h(1) == g(1)\n";
    let t = tsgen::eject_tests_in(std::path::Path::new("."), src, &paths).unwrap_or_else(|r| panic!("refused: {r:?}")).module;
    assert_eq!(t.matches("from '../src/c.ts'").count(), 1, "{t}");
    assert!(t.contains("import { f, g } from '../src/c.ts';"), "{t}");
}

/// A const whose initializer is a block binds its names in a scope of
/// its own; it used to panic.
#[test]
fn a_block_const_binds_its_own_names() {
    let src = "fn one() -> int { 1 }\n\nconst TOTAL: int = {\n    let n = one();\n    n + one()\n};\ncheck TOTAL == 2\n";
    let out = eject(src, &WITH_TESTS).unwrap_or_else(|r| panic!("refused: {r:?}")).module;
    assert!(out.contains("const n = one();"), "{out}");
}

/// An await under a member access still makes a block fixture async.
#[test]
fn an_await_under_a_member_makes_the_block_async() {
    let src = "fn fetch_it() -> JsAny @ts(import, \"./f.ts\") { null }\n\nlet ok: bool = {\n    let got: bool = (await fetch_it()).ok;\n    got\n};\ncheck ok\n";
    let tests = eject(src, &WITH_TESTS).unwrap_or_else(|r| panic!("refused: {r:?}")).tests.unwrap();
    assert!(tests.contains("(await (async () => {"), "{tests}");
}

/// Two block fixtures are two IIFEs, so each may bind the same name.
#[test]
fn two_block_fixtures_may_reuse_a_name() {
    let src = "fn one() -> int { 1 }\n\nlet a = {\n    let n = one();\n    n + 1\n};\nlet b = {\n    let n = one();\n    n + 2\n};\ncheck a + b == 5\n";
    let tests = eject(src, &WITH_TESTS).unwrap_or_else(|r| panic!("refused: {r:?}")).tests.unwrap();
    assert_eq!(tests.matches("const n = one();").count(), 2, "{tests}");
}

#[test]
fn a_local_closure_call_has_the_closure_return_type() {
    let src = "fn f(xs: [int]) -> float {\n    let at = |i: int| -> int { xs.get(i) ?? 0 };\n    at(0).to_float() / 2.0\n}\n";
    let out = module(src);
    assert!(!out.contains("to_float"), "{out}");
    assert!(out.contains("return at(0) / 2;"), "{out}");
}

#[test]
fn a_fold_has_the_type_of_its_start_value() {
    let src = "fn f(xs: [int]) -> float {\n    let total = xs.fold(0, |a, b| a + b);\n    total.to_float() / 2.0\n}\n";
    let out = module(src);
    assert!(!out.contains("to_float"), "{out}");
}

#[test]
fn to_float_keeps_a_coalesced_receiver_whole() {
    let src = "fn f(xs: [int], x: int) -> float {\n    x.to_float() - (xs.get(4) ?? 0).to_float() - 1.0\n}\n";
    let out = module(src);
    assert!(out.contains("x - (xs[4] ?? 0) - 1"), "{out}");
}
