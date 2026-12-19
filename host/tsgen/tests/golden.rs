//! Curated full-output golden snapshot tests for `host/tsgen`.
//!
//! Because ejected app `.gen.*` files are materialized by the build system rather
//! than committed in git, these golden snapshots preserve 100% reviewable compiler
//! diff visibility for every critical emitter construct:
//! - closures (captured locals, multi-statement, typed/optional/rest params)
//! - async / Promise (`async fn`, `await`, async class methods, async closures)
//! - Svelte 5 runes (`$props`, `$state`, `$derived`, `$effect`, snippets, directives, style)
//! - Svelte 5 reactive stores (`eject_store`)
//! - `r[impl]` and `r[verify]` spec-trace comment preservation
//! - slices, spreads, and optional indexing
//! - switch (`match` on tagged enums, string unions, literals, options) and loops

use tsgen::{Paths, eject, eject_store, eject_svelte};

fn strip_header(out: &str) -> &str {
    out.split_once("\n\n").expect("generated header followed by blank line").1
}

#[test]
fn golden_closures_and_higher_order_pipelines() {
    let src = r##"
struct Item {
    name: str,
    score: int,
}

fn top_labels(items: [Item], min_score: int, prefix: str = "#") -> [str] {
    let fmt = |it: Item| {
        let tag = f"{prefix}{it.name}";
        f"{tag}:{it.score}"
    };
    items.filter(|it| it.score >= min_score).map(fmt)
}

pub fn make_adder(base: int) -> (int) -> int {
    |delta: int| base + delta
}
"##;
    let p = Paths { source: "rules/closures.lina", module: "src/closures.gen.ts", tests: None };
    let got = eject(src, &p).unwrap_or_else(|r| panic!("refused: {r:?}"));
    let expected = "\
export interface Item {
    name: string;
    score: number;
}

export function topLabels(items: Item[], minScore: number, prefix: string = '#'): string[] {
    const fmt = (it: Item) => {
        const tag = `${prefix}${it.name}`;
        return `${tag}:${it.score}`;
    };
    return items.filter((it) => it.score >= minScore).map(fmt);
}

export function makeAdder(base: number): (a: number) => number {
    return (delta: number) => base + delta;
}
";
    assert_eq!(strip_header(&got.module), expected);
}

#[test]
fn golden_async_promise_and_class_methods() {
    let src = r#"
fn fetch_json(url: str) -> JsAny @ts(import, "./rpc") { null }

struct ApiClient @ts(class) {
    base_url: str,
}

impl ApiClient {
    async fn get_text(self, path: str) -> str {
        let res = await fetch_json(f"{self.base_url}{path}");
        res
    }
}

pub async fn load_all(client: ApiClient, paths: [str], fallback?: str) -> [str] {
    let out: [str] = [];
    let runner = async |p: str| await client.get_text(p);
    for p in paths {
        let val = await runner(p);
        out.push(val ?? fallback ?? "");
    }
    out
}
"#;
    let p = Paths { source: "nina/async_demo.lina", module: "src/async_demo.gen.ts", tests: None };
    let got = eject(src, &p).unwrap_or_else(|r| panic!("refused: {r:?}"));
    let expected = "\
import { fetchJson } from './rpc';

export class ApiClient {
    base_url: string;
    constructor(init: { base_url: string }) {
        this.base_url = init.base_url;
    }

    async getText(path: string): Promise<string> {
        const res = (await fetchJson(`${this.base_url}${path}`));
        return res;
    }
}

export async function loadAll(client: ApiClient, paths: string[], fallback?: string): Promise<string[]> {
    const out: string[] = [];
    const runner = async (p: string) => (await client.getText(p));
    for (const p of paths) {
        const val = (await runner(p));
        out.push(val ?? fallback ?? '');
    }
    return out;
}
";
    assert_eq!(strip_header(&got.module), expected);
}

#[test]
fn golden_svelte5_runes_component() {
    let src = r#"
props {
    title: str,
    step: int = 1,
}

let count: int = 0;
const hot: bool = count >= 3;

fn bump() -> () {
    count += step;
}

effect {
    let cur = count;
    return || {
        js_void(cur);
    };
}

fn pill(text: str) -> Html @svelte(snippet) {
    html {
        <span class="pill">{text}</span>
    }
}

html {
    <section class="box" class:hot={hot}>
        <h2>{title}</h2>
        {@render pill(f"{count}")}
        <button on:click={|| bump()}>"+"</button>
    </section>
}

style {
    .box {
        display: flex;
        &.hot {
            border-color: red;
        }
    }
}
"#;
    let p = Paths { source: "components/Counter.lina", module: "src/Counter.gen.svelte", tests: None };
    let got = eject_svelte(src, &p).unwrap_or_else(|r| panic!("refused: {r:?}"));
    let expected = "<script lang=\"ts\">
    interface Props {
        title: string;
        step?: number;
    }
    let { title, step = 1 }: Props = $props();
    \n    let count: number = $state(0);
    \n    const hot: boolean = $derived(count >= 3);
    \n    function bump(): void {
        count += step;
    }
    \n    $effect(() => {
        const cur = count;
        return () => {
            void (cur);
        };
    });
</script>

{#snippet pill(text: string)}
    <span class=\"pill\">{text}</span>
{/snippet}
<section class=\"box\" class:hot={hot}>
    <h2>{title}</h2>
    {@render pill(`${count}`)}
    <button onclick={() => void bump()}>+</button>
</section>

<style>
    .box {
        display: flex;
    }
    .box.hot {
        border-color: red;
    }
</style>
";
    assert_eq!(strip_header(&got.module), expected);
}

#[test]
fn golden_svelte5_reactive_store() {
    let src = r#"
struct CounterStore @svelte(store) {
    value: int,
    label: str,
}

impl CounterStore {
    fn reset(self) -> () {
        self.value = 0;
    }
}
"#;
    let p = Paths { source: "stores/counter.lina", module: "src/app/state/counter.gen.svelte.ts", tests: None };
    let got = eject_store(src, &p).unwrap_or_else(|r| panic!("refused: {r:?}"));
    let expected = "\
export class CounterStore {
    value: number = $state() as number;
    label: string = $state() as string;
    constructor(init: { value: number; label: string }) {
        this.value = init.value;
        this.label = init.label;
    }

    reset(): void {
        this.value = 0;
    }
}
";
    assert_eq!(strip_header(&got.module), expected);
}

#[test]
fn golden_spec_trace_r_impl_and_r_verify_preservation() {
    let src = "\
// Quota enforcement rules.
// r[impl quota.limit]

/// Active quota window.
// r[impl quota.window]
struct Quota {
    /// Maximum allowed calls.
    limit: int,
    used: int,
}

/// True when another call fits within the quota.
// r[impl quota.check]
fn may_call(q: Quota) -> bool {
    q.used < q.limit
}

// r[verify quota.check]
check may_call(Quota { limit: 3, used: 2 })
// r[verify quota.limit]
check not may_call(Quota { limit: 3, used: 3 })
";
    let p = Paths {
        source: "rules/quota.lina",
        module: "src/quota.gen.ts",
        tests: Some("test/quota.gen.test.ts"),
    };
    let got = eject(src, &p).unwrap_or_else(|r| panic!("refused: {r:?}"));
    let expected_mod = "\
// Quota enforcement rules.
// r[impl quota.limit]

/// Active quota window.
// r[impl quota.window]
export interface Quota {
    /// Maximum allowed calls.
    limit: number;
    used: number;
}

/// True when another call fits within the quota.
// r[impl quota.check]
export function mayCall(q: Quota): boolean {
    return q.used < q.limit;
}
";
    let expected_tests = "\
import test from 'node:test';
import assert from 'node:assert/strict';
import { mayCall } from '../src/quota.gen.ts';

// r[verify quota.check]
test('may_call(Quota { limit: 3, used: 2 })', () => {
    assert.equal(mayCall({ limit: 3, used: 2 }), true);
});

// r[verify quota.limit]
test('not may_call(Quota { limit: 3, used: 3 })', () => {
    assert.equal(mayCall({ limit: 3, used: 3 }), false);
});
";
    assert_eq!(strip_header(&got.module), expected_mod);
    assert_eq!(strip_header(got.tests.as_deref().unwrap()), expected_tests);
}

#[test]
fn golden_slices_spreads_and_optional_indexing() {
    let src = r#"
struct Meta {
    id: str,
    version: int,
}

fn window(xs: [str], start: int, end: int) -> [str] {
    let head = xs.slice(start, end);
    let tail = xs.slice_from(end);
    let first = tail?.[0];
    if first != null { [...head, first] } else { head }
}

fn bump_meta(m: Meta) -> Meta {
    { ...m, version: m.version + 1 }
}
"#;
    let p = Paths { source: "rules/slices.lina", module: "src/slices.gen.ts", tests: None };
    let got = eject(src, &p).unwrap_or_else(|r| panic!("refused: {r:?}"));
    let expected = "\
export interface Meta {
    id: string;
    version: number;
}

export function window(xs: string[], start: number, end: number): string[] {
    const head = xs.slice(start, end);
    const tail = xs.slice(Math.max(0, end));
    const first = tail?.[0];
    if (first != null) return [...head, first];
    return head;
}

export function bumpMeta(m: Meta): Meta {
    return { ...m, version: m.version + 1 };
}
";
    assert_eq!(strip_header(&got.module), expected);
}

#[test]
fn golden_switch_and_loops() {
    let src = r#"
enum Mode @ts(string_union, snake_case) { Fast, Full, Off }

enum Cmd {
    Add(int),
    Reset,
    Scale { factor: int },
}

fn step_cmd(acc: int, c: Cmd) -> int {
    match c {
        Cmd::Add(n) => acc + n,
        Cmd::Reset => 0,
        Cmd::Scale { factor } => acc * factor,
    }
}

fn apply_all(cmds: [Cmd], limit: int, mode: Mode) -> int {
    let mode_mul = match mode {
        Mode::Fast => 1,
        Mode::Full => 2,
        Mode::Off => 0,
    };
    let acc = 0;
    for c in cmds {
        acc = step_cmd(acc, c);
        if acc > limit {
            break;
        }
    }
    let steps = 0;
    for i in 0..3 {
        if i == 1 { continue; }
        steps += i;
    }
    let k = 0;
    while k < 2 {
        k += 1;
    }
    (acc + steps + k) * mode_mul
}
"#;
    let p = Paths { source: "rules/control.lina", module: "src/control.gen.ts", tests: None };
    let got = eject(src, &p).unwrap_or_else(|r| panic!("refused: {r:?}"));
    let expected = "\
export type Mode = 'fast' | 'full' | 'off';

export type Cmd = { tag: 'Add'; _0: number } | { tag: 'Reset' } | { tag: 'Scale'; factor: number };

export function stepCmd(acc: number, c: Cmd): number {
    switch (c.tag) {
        case 'Add': {
            const n = c._0;
            return acc + n;
        }
        case 'Reset':
            return 0;
        case 'Scale': {
            const factor = c.factor;
            return acc * factor;
        }
    }
}

export function applyAll(cmds: Cmd[], limit: number, mode: Mode): number {
    const modeMul = mode === 'fast' ? 1 : mode === 'full' ? 2 : 0;
    let acc = 0;
    for (const c of cmds) {
        acc = stepCmd(acc, c);
        if (acc > limit) break;
    }
    let steps = 0;
    for (let i = 0; i < 3; i++) {
        if (i === 1) continue;
        steps += i;
    }
    let k = 0;
    while (k < 2) {
        k += 1;
    }
    return (acc + steps + k) * modeMul;
}
";
    assert_eq!(strip_header(&got.module), expected);
}

// r[verify e2e.no-raw-js.browser-rpc]
#[test]
fn golden_browser_rpc_registry() {
    let src = r#"
pub fn sum_scores(xs: [int]) -> int @ts(browser) {
    xs.fold(0, |acc: int, x: int| acc + x)
}
"#;
    let p = Paths {
        source: "host/web/memex/rpc_demo.lina",
        module: "src/rpc_demo.gen.ts",
        tests: None,
    };
    let got1 = eject(src, &p).unwrap_or_else(|r| panic!("refused: {r:?}"));
    let got2 = eject(src, &p).unwrap_or_else(|r| panic!("refused: {r:?}"));
    assert_eq!(got1.module, got2.module, "browser RPC hash must be deterministic");
    let body = strip_header(&got1.module);
    assert!(body.contains("export function sumScores("), "expected camelCase fn export:\n{body}");
    assert!(
        body.contains("export interface __MemexBrowserRpcEntry"),
        "expected RPC interface:\n{body}"
    );
    assert!(body.contains("'sum_scores': { hash: '"), "expected keyed RPC entry:\n{body}");
    assert!(
        body.contains("fn: (...args) => sumScores(...(args as Parameters<typeof sumScores>))"),
        "expected typed wrapper:\n{body}"
    );
    assert!(
        body.contains("globalThis as any).__memexBrowserRpc"),
        "expected global registry install:\n{body}"
    );
}
