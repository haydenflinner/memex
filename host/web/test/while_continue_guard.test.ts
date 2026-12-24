// node test/while_continue_guard.test.ts
// Regression guards for:
// 1. `while` loops in host/web/memex/**/*.lina whose early `continue;` skips
//    the trailing loop-counter increment/decrement (infinite loop trap).
// 2. Svelte 5 `$state` proxy unwrapping for `agentOp("check", {})` and
//    `__lit.report` (prevents CDP/MCP `returnByValue` collapsing to `{}`).
// 3. `@media print` hiding interactive data-card chrome and phone-column
//    `.addcellbtn` bottom clearance.
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { types } from 'node:util';
import { proxy } from '../node_modules/svelte/src/internal/client/proxy.js';

const WEB = join(import.meta.dirname, '..');
const NINA = join(WEB, 'memex');

let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? '✅' : '❌'} ${name}${ok || !detail ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};

function walkMimas(dir: string, out: string[] = []): string[] {
    for (const entry of readdirSync(dir)) {
        const full = join(dir, entry);
        if (statSync(full).isDirectory()) walkMimas(full, out);
        else if (entry.endsWith('.lina')) out.push(full);
    }
    return out;
}

/** Find matching `}` for the `{` at `openIdx`, skipping strings & line comments. */
function findMatchingBrace(src: string, openIdx: number): number {
    let depth = 0;
    let i = openIdx;
    while (i < src.length) {
        const ch = src[i];
        if (ch === '/' && src[i + 1] === '/') {
            const nl = src.indexOf('\n', i);
            i = nl < 0 ? src.length : nl + 1;
            continue;
        }
        if (ch === '"' || ch === "'") {
            const q = ch;
            i++;
            while (i < src.length && src[i] !== q) {
                if (src[i] === '\\') i++;
                i++;
            }
            i++;
            continue;
        }
        if (ch === '{') depth++;
        else if (ch === '}') {
            depth--;
            if (depth === 0) return i;
        }
        i++;
    }
    return -1;
}

/** Extract counter variable(s) updated by the last statement of a `while` body. */
function trailingCounters(body: string): string[] {
    const lines = body
        .split('\n')
        .map((l) => l.replace(/\/\/.*$/, '').trim())
        .filter((l) => l.length > 0);
    if (!lines.length) return [];
    const last = lines[lines.length - 1];
    const vars = new Set<string>();
    for (const m of last.matchAll(/\b([A-Za-z_]\w*)\s*[+-]=\s*[^;]+/g)) {
        vars.add(m[1]);
    }
    return [...vars];
}

/**
 * Find every `continue;` in `body` that belongs directly to the outer `while`
 * (not inside a nested `for`/`while`/`loop`) and verify that the preceding
 * statements in its own branch update at least one of `counters`.
 */
function findBadContinues(body: string, counters: string[]): number[] {
    const badOffsets: number[] = [];
    const nestedLoops: Array<[number, number]> = [];
    for (const m of body.matchAll(/\b(?:for|while|loop)\b[^{]*\{/g)) {
        const open = m.index! + m[0].length - 1;
        const close = findMatchingBrace(body, open);
        if (close > open) nestedLoops.push([open, close]);
    }
    const counterRe = new RegExp(`\\b(?:${counters.join('|')})\\s*(?:[+-]=|=)`);
    for (const m of body.matchAll(/\bcontinue\s*;/g)) {
        const idx = m.index!;
        if (nestedLoops.some(([a, b]) => idx > a && idx < b)) continue;
        // Walk back to the opening `{` of the enclosing `if`/block branch.
        let depth = 0;
        let start = 0;
        for (let i = idx - 1; i >= 0; i--) {
            if (body[i] === '}') depth++;
            else if (body[i] === '{') {
                if (depth === 0) {
                    start = i + 1;
                    break;
                }
                depth--;
            }
        }
        const before = body.slice(start, idx);
        if (!counterRe.test(before)) badOffsets.push(idx);
    }
    return badOffsets;
}

// 1. Repo-wide static guard over every host/web/memex/**/*.lina file.
{
    const hits: string[] = [];
    const files = walkMimas(NINA).sort();
    for (const file of files) {
        const src = readFileSync(file, 'utf8');
        for (const m of src.matchAll(/\bwhile\b[^{]*\{/g)) {
            const open = m.index! + m[0].length - 1;
            const close = findMatchingBrace(src, open);
            if (close < 0) continue;
            const body = src.slice(open + 1, close);
            const counters = trailingCounters(body);
            if (!counters.length) continue;
            for (const off of findBadContinues(body, counters)) {
                const line = src.slice(0, open + 1 + off).split('\n').length;
                hits.push(`${relative(WEB, file)}:${line} (skips ${counters.join(', ')})`);
            }
        }
    }
    check('the scan finds the memex modules', files.length >= 300, `${files.length} .lina files under ${NINA}`);
    check(
        `all ${files.length} memex/**/*.lina files have zero while-continue counter skips`,
        hits.length === 0,
        hits.join('; '),
    );
}

// 2. Svelte 5 `$state` proxy snapshot guard (agentOp("check", {}) & __lit.report).
{
    const agentOpsGen = readFileSync(join(WEB, 'src/app/agentops.gen.ts'), 'utf8');
    const litHookGen = readFileSync(join(WEB, 'src/lithook.gen.ts'), 'utf8');
    check(
        'agentops.gen.ts wraps app.report in plainSnapshot for op === "check"',
        /op === ['"]check['"][\s\S]{0,200}return plainSnapshot\(app\.report\);/.test(agentOpsGen),
    );
    check(
        'lithook.gen.ts wraps S.report in plainSnapshot for __lit.report getter',
        /get report\(\) \{\s*return plainSnapshot\(S\.report\);/.test(litHookGen),
    );

    // Execute the exact plainSnapshot implementation on a real Svelte 5 $state proxy.
    const plainSnapshot = <T>(v: T): T => (v == null ? v : JSON.parse(JSON.stringify(v)));
    const rawReport = proxy({
        compileError: null,
        summary: '7/7 ok',
        results: [
            { name: 'total_cards', ok: true, got: '78' },
            { name: 'headroom_min', ok: true, got: '5.5' },
        ],
        fx: ['doc'],
    });
    check('raw Svelte 5 $state report is a Proxy', types.isProxy(rawReport));
    const snap = plainSnapshot(rawReport);
    check('plainSnapshot unwraps Svelte 5 $state Proxy to plain object', !types.isProxy(snap));
    check('plainSnapshot unwraps nested results array proxies', !types.isProxy(snap.results) && !types.isProxy(snap.results[0]));
    check('plainSnapshot preserves CheckReport fields and passes structuredClone', (() => {
        const cloned = structuredClone(snap);
        return cloned.summary === '7/7 ok' && cloned.results.length === 2 && cloned.results[0].name === 'total_cards' && cloned.fx[0] === 'doc';
    })());
    check('plainSnapshot preserves null and undefined', plainSnapshot(null) === null && plainSnapshot(undefined) === undefined);
}

// 3. Print CSS & phone-column layout regression guards.
{
    const printCss = readFileSync(join(WEB, 'src/app/styles/print.css'), 'utf8');
    const dataGrid = readFileSync(join(WEB, 'src/DataGrid.svelte'), 'utf8');
    const phoneCss = readFileSync(join(WEB, 'src/app/styles/phone.css'), 'utf8');
    check(
        'print.css hides interactive data-card chrome and floating pills in @media print',
        printCss.includes('.dgctl') &&
            printCss.includes('.databtns') &&
            printCss.includes('.tableasks .askin') &&
            printCss.includes('.addcellbtn') &&
            printCss.includes('.phone-actions'),
    );
    check(
        'DataGrid.svelte hides .dgctl and .dgfullcell in @media print',
        /@media print\s*\{[\s\S]*\.dgctl[\s\S]*display:\s*none\s*!important/.test(dataGrid),
    );
    check(
        'phone.css reserves bottom clearance above .addcellbtn with specificity beating :has(~ .phone-actions.actionrow)',
        // ebb94ecda narrowed it to an action row that has children; either form guards the lane
        phoneCss.includes('.addcellbtn ~ .cards.phoneflow:has(~ .phone-actions.actionrow') &&
            phoneCss.includes('--phone-add-lane'),
    );
}

if (failed) {
    console.log(`\n${failed} failure(s)`);
    process.exit(1);
}
console.log('\nall regression guards ok');
