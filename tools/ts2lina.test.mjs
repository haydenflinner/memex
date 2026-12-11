#!/usr/bin/env node
/**
 * ts2mimas.test.mjs — Table-driven ("tests as data") regression suite for
 * tools/ts2lina.mjs covering every empirical lifter trap hit across the
 * 138-module frontend TypeScript subsumption.
 *
 * Run: node --test tools/ts2lina.test.mjs
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { liftSource, flattenRawType } from './ts2lina.mjs';

// Each row is pure data:
//   id      — short regression name
//   ts      — minimal TypeScript fixture
//   must    — array of substrings / RegExps that MUST appear in lifted Mimas
//   forbid  — array of substrings / RegExps that MUST NOT appear
//   unsup   — expected unsupported count (default 0)
const CASES = [
    {
        id: 'for-while-continue-runs-incrementor',
        ts: `
export function retry(xs: number[]): number {
    let total = 0;
    for (let i = 0; i < xs.length; i += 2) {
        if (xs[i] < 0) continue;
        total += xs[i];
    }
    return total;
}`,
        must: [/i \+= 2;\s*\n\s*continue;/, /while \(i < xs\.len\(\)\)/],
        forbid: [/if \(js_at\(xs, i\) < 0\) \{\s*\n\s*continue;\s*\n\s*\}/],
    },
    {
        id: 'for-while-continue-does-not-leak-into-nested-loop',
        ts: `
export function nested(n: number): number {
    let out = 0;
    for (let i = 0; i < n; i += 2) {
        for (let j = 0; j < 3; j++) {
            if (j === 1) continue;
            out += i + j;
        }
        if (i === 4) continue;
    }
    return out;
}`,
        must: [
            /if \(j == 1\) \{\s*\n\s*continue;\s*\n\s*\}/,
            /if \(i == 4\) \{\s*\n\s*i \+= 2;\s*\n\s*continue;\s*\n\s*\}/,
        ],
        forbid: [],
    },
    {
        id: 'do-while-continue-checks-condition',
        ts: `
export function scan(n: number): number {
    let i = 0;
    do {
        i += 1;
        if (i === 2) continue;
    } while (i < n);
    return i;
}`,
        must: [/if \(not \(i < n\)\) \{ break; \}\s*\n\s*continue;/],
        forbid: [],
    },
    {
        id: 'negative-slice-not-clamped-to-slice-from',
        ts: `
export function tailStr(s: string, n: number): string { return s.slice(-n); }
export function tailArr(xs: number[]): number[] { return xs.slice(-4); }`,
        must: ['s.slice(-n)', 'xs.slice(-4)'],
        forbid: ['slice_from'],
    },
    {
        id: 'uint8array-2arg-slice-preserves-copy-semantics',
        ts: `
export function copySlice(buf: Uint8Array, a: number, b: number): Uint8Array {
    return buf.slice(a, b);
}`,
        must: ['js_method(buf, "slice", a, b)'],
        forbid: ['buf.slice(a, b)', 'subarray'],
    },
    {
        id: 'switch-block-and-early-break-do-not-escape-loop',
        ts: `
export function run(cmds: string[]): number {
    let acc = 0;
    for (const c of cmds) {
        switch (c) {
            case 'a': {
                acc += 1;
                break;
            }
            case 'b':
                if (acc > 5) { acc = 0; break; }
                acc += 2;
                break;
            default:
                acc += 10;
                break;
        }
    }
    return acc;
}`,
        must: ['if c == "a"', 'else if c == "b"', 'if (acc > 5)', /else \{\s*\n\s*acc \+= 2;/],
        forbid: [/\bbreak;/],
    },
    {
        id: 'switch-complex-subject-evaluated-once',
        ts: `
export function pick(xs: string[]): number {
    switch (xs.join(',')) {
        case 'a': return 1;
        case 'b': return 2;
        default: return 0;
    }
}`,
        must: [/let __sw\d+ = xs\.join\(",\"\);/, /if __sw\d+ == "a"/, /else if __sw\d+ == "b"/],
        forbid: ['xs.join(",") == "b"'],
    },
    {
        id: 'array-rest-destructuring-in-params-and-let',
        ts: `
export function headTail([first, ...rest]: string[], { sep = ',' }: { sep?: string } = {}): string {
    const [only] = rest;
    const [a, b, ...tail] = rest;
    return first + sep + (only ?? '') + a + b + tail.join(sep);
}`,
        must: [
            /let first = js_at\(__a\d+, 0\);/,
            /let rest = __a\d+\.slice\(1\);/,
            /let only = js_at\(__a\d+, 0\);/,
            /let tail = __a\d+\.slice\(2\);/,
            /sep = \(__d\d+\.sep \?\? ","\)/,
        ],
        forbid: ['let (only) =', 'let (first, rest) =', 'slice_from'],
    },
    {
        id: 'for-range-coalesce-end-preserves-precedence',
        ts: `
export function gridCount(grid: (number[] | undefined)[], y: number): number {
    let n = 0;
    for (let x = 0; x < (grid[y]?.length ?? 0); x++) {
        n += 1;
    }
    return n;
}`,
        must: [/while \(x < \(\(js_at\(grid, y\)\?\.length \?\? 0\)\)\)/],
        forbid: [/for x in 0\.\./],
    },
    {
        id: 'for-range-mismatched-var-falls-back-to-while',
        ts: `
export function weird(limit: number): number {
    let j = 0;
    for (let i = 0; j < limit; i++) {
        j += 2;
    }
    return j;
}`,
        must: [/while \(j < limit\)/],
        forbid: [/for i in/],
    },
    {
        id: 'colliding-methods-abortsignal-any-and-dict-get',
        ts: `
export function check(ls: Record<string, any>, sigs: AbortSignal[], m: Map<string, number>): any {
    const a = AbortSignal.any(sigs);
    const b = ls.get('k');
    const c = m.keys();
    return [a, b, c];
}`,
        must: [
            'js_method(AbortSignal, "any", sigs)',
            'js_method(ls, "get", "k")',
            'js_method(m, "keys")',
        ],
        forbid: ['AbortSignal.any(', 'ls.get(', 'm.keys('],
    },
    {
        id: 'string-index-uses-js-at-not-char-at',
        ts: `
export function atEnd(line: string, i: number): boolean {
    const c = line[i];
    return c === undefined;
}`,
        must: ['js_at(line, i)'],
        forbid: ['char_at'],
    },
    {
        id: 'raw-type-strips-line-comments-preserves-urls',
        ts: `
export type Tok =
    | { k: 'url'; url: 'https://example.com' } // keep url literal!
    | { k: 'num'; v: number } /// doc comment
    | { k: 'end' };`,
        must: [
            '#[ts(raw_type, "| { k: \'url\'; url: \'https://example.com\' } | { k: \'num\'; v: number } | { k: \'end\' }")]',
        ],
        forbid: ['keep url literal', 'doc comment'],
    },
    {
        id: 'arrow-returning-async-void-preserves-promise',
        ts: `
async function work(x: number): Promise<void> {
    if (x < 0) return;
}
export function schedule(run: (fn: () => Promise<void>) => Promise<void>): Promise<void> {
    return run(() => work(1));
}`,
        must: [/run\(\|\| \{\s*\n\s*return work\(1\);\s*\n\s*\}\)/],
        forbid: [/run\(\|\| work\(1\)\)/],
    },
    {
        id: 'labeled-break-reports-unsupported-instead-of-silent-miscompile',
        ts: `
export function find(mat: number[][]): number {
    outer: for (let i = 0; i < mat.length; i++) {
        for (let j = 0; j < mat[i].length; j++) {
            if (mat[i][j] === 0) break outer;
        }
    }
    return 1;
}`,
        must: [],
        forbid: [],
        unsup: 1,
    },
    {
        id: 'closure-default-param-lowers-to-optional-and-prelude',
        ts: `
export function makeAdder(base: number): (x: number, step?: number) => number {
    const add = (x: number, step: number = 1) => x + step + base;
    return add;
}`,
        must: [/\|\s*x: float, __dp\d+\?: float\s*\|/, /let step_val: float = \(if \(__dp\d+ == undefined\) \{ 1(?:\.0)? \} else \{ __dp\d+ \}\);/],
        forbid: [/= 1\|/],
    },
    {
        id: 'logical-ops-use-symbols-immune-to-lexer-shadowing',
        ts: `
export function both(a: boolean, b: boolean, c: boolean): boolean {
    return (a && b) || c;
}`,
        must: ['&&', '||'],
        forbid: [' and ', ' or '],
    },
    {
        id: 'zero-arg-join-and-dollar-method-and-object-identity',
        ts: `
interface Box { id: number }
export function inspect(xs: string[], a: Box, b: Box, obj: any): boolean {
    const s = xs.join();
    obj.$build(s);
    return a === b;
}`,
        must: ['.join(",")', 'js_method(obj, "$build", s)', 'Object.is(a, b)'],
        forbid: ['.join()', '.$build('],
    },
    {
        id: 'computed-dict-key-assignment-uses-js-set-prop',
        ts: `
export function put(rec: Record<string, number>, k: string, v: number): void {
    rec[k] = v;
}`,
        must: ['js_set_prop(rec, k, v)'],
        forbid: ['rec[k] = v'],
    },
    {
        id: 'optional-method-signature-preserves-callable-function-type',
        ts: `
export interface Hooks {
    onDone?(ok: boolean): void;
    spawn(kind: string, x?: number): string;
}`,
        must: ['((ok: boolean) => void) | undefined', '(kind: string, x?: number) => string'],
        forbid: ['(void) | undefined'],
    },
    {
        id: 'object-literal-methods-preserved-on-struct-and-async',
        ts: `
export interface Api {
    run(x: number): number;
    load(k: string): Promise<boolean>;
}
export function makeApi(): Api {
    const api: Api = {
        run(x) { return x + 1; },
        async load(k) { return k.length > 0; },
    };
    return api;
}`,
        must: ['run: |x: float|', 'load: async |k: str|'],
        forbid: [],
    },
];

for (const tc of CASES) {
    test(`ts2mimas: ${tc.id}`, () => {
        const { text, unsupported } = liftSource(tc.ts, `${tc.id}.ts`);
        const expectedUnsup = tc.unsup ?? 0;
        assert.equal(
            unsupported.length,
            expectedUnsup,
            `expected ${expectedUnsup} unsupported, got ${unsupported.length}: ${unsupported.join('; ')}\n---\n${text}`,
        );
        for (const pat of tc.must) {
            if (typeof pat === 'string') {
                assert.ok(text.includes(pat), `expected output to include ${JSON.stringify(pat)}\n---\n${text}`);
            } else {
                assert.match(text, pat, `expected output to match ${pat}\n---\n${text}`);
            }
        }
        for (const pat of tc.forbid) {
            if (typeof pat === 'string') {
                assert.ok(!text.includes(pat), `expected output NOT to include ${JSON.stringify(pat)}\n---\n${text}`);
            } else {
                assert.doesNotMatch(text, pat, `expected output NOT to match ${pat}\n---\n${text}`);
            }
        }
    });
}

test('flattenRawType: strips block and line comments without breaking string literals', () => {
    const raw = `
        | { kind: "a"; href: "https://nina.app//x" } // trailing note
        | /* mid note */ { kind: 'b'; /* c */ v: number }
    `;
    const flat = flattenRawType(raw);
    assert.equal(flat, '| { kind: "a"; href: "https://nina.app//x" } | { kind: \'b\'; v: number }');
});
