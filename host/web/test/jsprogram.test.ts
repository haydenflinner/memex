// node test/jsprogram.test.ts. A `js` card as a PsychoScript program
// (src/jsprogram.ts): the host-function surface a card gets, and
// nothing more. The worker and the main-thread deadline are the e2e's
// (e2e/jscard_try.js, e2e/jscard_safety_try.lina).
// r[verify app.jscard.confined]
import { MAX_CROSS_BYTES, MAX_NOTE_TEXT, MAX_WRITE_OPS, REQUESTS_PER_SECOND, overCrossLimit, prepareCard, startCard, type CardHost } from '../src/jsprogram.ts';
import { installSetImmediate } from '../src/psyshim.ts';

let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok || !detail ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};
const throws = (f: () => unknown, re: RegExp) => {
    try {
        f();
        return false;
    } catch (e) {
        return re.test(String((e as Error).message));
    }
};

// --- prepareCard: the card text as a program
{
    const p = prepareCard(`// util
import { a, b as c } from 'sib';
import { emit } from 'lit';
export function f() { return 1; }
export const g = 2, h = 3;
export class K {}
function local() {}
export { local, local as alias };
`);
    check('exports collected', p.exports.join(',') === 'f,g,h,K,local,alias', p.exports.join(','));
    check('imports collected', p.imports.join(',') === 'sib,lit', p.imports.join(','));
    check('named imports per module', (p.named.sib ?? []).join(',') === 'a,b', JSON.stringify(p.named));
    check('export keywords stripped', !/\bexport\b/.test(p.code.split(';const __card_exports')[0]));
    check('line numbers kept', p.code.split('\n')[4].includes('const g = 2'), p.code.split('\n')[4]);
    check('export default refused', throws(() => prepareCard('export default function () {}'), /export default/));
    check('export from refused', throws(() => prepareCard("export { a } from 'x';"), /export … from/));
    check('export * refused', throws(() => prepareCard("export * from 'x';"), /export \*/));
    check('reserved name refused', throws(() => prepareCard('const __card = 1;'), /reserved/));
    check('syntax error reported', throws(() => prepareCard('function ('), /syntax/));
}

// A fake host that records what the card asked for.
function fakeHost(answer: (op: string, args: any) => unknown = () => null) {
    const seen: string[] = [];
    const host: CardHost = {
        emit: (n, t) => seen.push(`emit ${n} ${t}`),
        log: (l, t) => seen.push(`log ${l} ${t}`),
        redraw: () => seen.push('redraw'),
        request: async (op, args) => {
            seen.push(`${op} ${JSON.stringify(args)}`);
            return answer(op, args);
        },
    };
    return { host, seen };
}

// --- one long-lived program: state survives between calls
{
    const { host, seen } = fakeHost();
    const run = startCard({ src: `// c\nlet n = 0;\nexport function inc(by) { n += by; console.log('n', n); return n; }\nexport function boom() { throw new Error('bad'); }\n`, host });
    await run.ready;
    const a = await run.call('inc', [2]);
    const b = await run.call('inc', [3]);
    check('state kept between calls', a.ok && b.ok && b.value === 5, JSON.stringify([a, b]));
    const e = await run.call('boom', []);
    check('a throw is an error reply', !e.ok && e.error === 'bad', JSON.stringify(e));
    const m = await run.call('nope', []);
    check('a missing export is an error reply', !m.ok && /no export 'nope'/.test(m.error), JSON.stringify(m));
    check('console reaches the host log', seen.includes('log log n 2'), seen.join('|'));
    run.stop();
    const d = await run.done;
    check('stop ends the program cleanly', d.error === null, JSON.stringify(d));
    const after = await run.call('inc', [1]);
    check('a call after stop fails', !after.ok, JSON.stringify(after));
}

// --- the lit surface and sibling imports
{
    const { host, seen } = fakeHost((op, args) => {
        if (op === 'call') return args.fn === 'bad' ? { ok: false, error: 'sibling broke' } : { ok: true, value: `${args.card}.${args.fn}(${args.args})` };
        if (op === 'read') return { page: 'p', cards: [{ id: 'x', kind: 'md', text: 'hi' }] };
        if (op === 'write') return { ok: true, n: args.ops.length };
        if (op === 'host') return { ok: true, action: args.action, args: args.args };
        return null;
    });
    const run = startCard({
        src: `// c
import { noteName, bad } from 'midi-util';
import { emit, call, redraw, page, host } from 'lit';
export async function sib() { return await noteName(60); }
export async function sibBad() { try { await bad(); return 'no'; } catch (e) { return 'caught ' + e.message; } }
export async function viaCall() { return await call('other', 'f', 1, 2); }
export function ping() { emit('ping', { n: 1 }); redraw(); return 'ok'; }
export async function read() { const p = await page.read({ kind: 'md' }); return p.cards[0].text; }
export async function write(n) { const ops = []; for (let i = 0; i < n; i++) ops.push({ op: 'insert', text: 'x' + i }); return await page.write(ops); }
export async function writeBad() { try { await page.write('nope'); } catch (e) { return e.message; } }
export async function poke() { return await host.notify({ title: 'done' }); }
`,
        host,
    });
    await run.ready;
    const s = await run.call('sib', []);
    check('sibling import calls the export', s.ok && s.value === 'midi-util.noteName(60)', JSON.stringify(s));
    const sb = await run.call('sibBad', []);
    check('a sibling error is a thrown error', sb.ok && sb.value === 'caught sibling broke', JSON.stringify(sb));
    const vc = await run.call('viaCall', []);
    check('lit.call passes the args', vc.ok && vc.value === 'other.f(1,2)', JSON.stringify(vc));
    await run.call('ping', []);
    check('lit.emit sends name and JSON text', seen.includes('emit ping {"n":1}'), seen.join('|'));
    check('lit.redraw reaches the host', seen.includes('redraw'));
    const r = await run.call('read', []);
    check('lit.page.read answers the page', r.ok && r.value === 'hi' && seen.includes('read {"kind":"md"}'), JSON.stringify(r));
    const w = await run.call('write', [3]);
    check('lit.page.write sends the ops', w.ok && (w.value as any).n === 3, JSON.stringify(w));
    const big = await run.call('write', [MAX_WRITE_OPS + 1]);
    check('lit.page.write caps the ops', !big.ok && /at most/.test(big.error), JSON.stringify(big));
    const wb = await run.call('writeBad', []);
    check('lit.page.write wants an array', wb.ok && /array of ops/.test(String(wb.value)), JSON.stringify(wb));
    const hk = await run.call('poke', []);
    check('lit.host verbs cross as plain data', hk.ok && (hk.value as any).action === 'notify' && seen.includes('host {"action":"notify","args":{"title":"done"}}'), JSON.stringify(hk) + ' ' + seen.join('|'));
    run.stop();
}

// --- the request budget
{
    const { host } = fakeHost();
    const run = startCard({
        src: `// c\nimport { emit } from 'lit';\nexport function flood(n) { for (let i = 0; i < n; i++) emit('e', '' + i); return n; }\n`,
        host,
        now: () => 5_000,
    });
    await run.ready;
    const ok = await run.call('flood', [REQUESTS_PER_SECOND]);
    const over = await run.call('flood', [1]);
    check('requests within the budget pass', ok.ok, JSON.stringify(ok));
    check('a request past the budget throws', !over.ok && /host requests in one second/.test(over.error), JSON.stringify(over));
    run.stop();
}

// --- nothing ambient, no dynamic code, only data leaves
{
    const { host } = fakeHost();
    const names = ['globalThis', 'window', 'self', 'document', 'localStorage', 'sessionStorage', 'indexedDB', 'fetch', 'XMLHttpRequest', 'WebSocket', 'importScripts', 'postMessage', 'navigator', 'setTimeout', 'setImmediate', 'queueMicrotask', 'performance', 'WebAssembly', 'Proxy', 'Reflect', 'eval', 'Worker', '__lit', '__ninajs_lit'];
    const run = startCard({
        src: `// c
export function ambient() { const r = {}; ${names.map((n) => `r.${n} = typeof ${n};`).join(' ')} return r; }
export function ctor() { try { return (() => 1).constructor.constructor('return 1')(); } catch (e) { return 'threw'; } }
export function fn() { return () => 1; }
export function req() { try { require('fs'); return 'loaded'; } catch (e) { return 'threw'; } }
`,
        host,
    });
    await run.ready;
    const a = await run.call('ambient', []);
    const seen = a.ok ? (a.value as Record<string, string>) : {};
    const leaked = names.filter((n) => seen[n] !== 'undefined');
    check('no host global reaches a card', a.ok && leaked.length === 0, leaked.map((n) => `${n}=${seen[n]}`).join(' '));
    const c = await run.call('ctor', []);
    check('the Function constructor throws', c.ok && c.value === 'threw', JSON.stringify(c));
    const f = await run.call('fn', []);
    check('a function cannot leave the card', !f.ok && /cannot leave the card/.test(f.error), JSON.stringify(f));
    const q = await run.call('req', []);
    check('require of a host module fails', q.ok && q.value === 'threw', JSON.stringify(q));
    run.stop();
}

// --- what crosses out of a card is bounded (safety-2026-11-28, S4)
// r[verify app.jscard.bounded]
{
    check('a small value is under the limit', !overCrossLimit({ a: [1, 2, 3], b: 'x'.repeat(100) }));
    check('a long string is over the limit', overCrossLimit('x'.repeat(MAX_CROSS_BYTES + 1)));
    const t0 = Date.now();
    const huge = new Array(5_000_000).fill(0);
    check('a huge array is over the limit, fast', overCrossLimit(huge) && Date.now() - t0 < 2000, `${Date.now() - t0} ms`);
    const shared = { s: 'y'.repeat(1000) };
    check('a shared node counts once', !overCrossLimit(new Array(50).fill(shared)));
    check('a big Map counts', overCrossLimit(new Map([...Array(200_000).keys()].map((k) => [k, k]))));

    const { host, seen } = fakeHost(() => ({ ok: true, value: 1 }));
    const run = startCard({
        src: `// c
import { emit, call } from 'lit';
export function bigNote() { try { emit('n', 'z'.repeat(${MAX_NOTE_TEXT + 1})); return 'sent'; } catch (e) { return 'threw ' + e.message; } }
export function smallNote() { emit('${'n'.repeat(200)}', 'hi'); return 'sent'; }
export async function bigCall() { try { await call('other', 'f', 'q'.repeat(${MAX_CROSS_BYTES + 10})); return 'sent'; } catch (e) { return 'threw ' + e.message; } }
export function bigResult() { return 'r'.repeat(${MAX_CROSS_BYTES + 10}); }
`,
        host,
    });
    await run.ready;
    const bn = await run.call('bigNote', []);
    check('a note over the limit throws in the card', bn.ok && /at most/.test(String(bn.value)), JSON.stringify(bn).slice(0, 200));
    const sn = await run.call('smallNote', []);
    check('a long note name is cut', sn.ok && seen.some((l) => l.startsWith(`emit ${'n'.repeat(64)} hi`)), seen.join('|').slice(0, 300));
    const bc = await run.call('bigCall', []);
    check('a request over the limit throws in the card', bc.ok && /over 1 MB/.test(String(bc.value)), JSON.stringify(bc).slice(0, 200));
    check('the big request never reached the host', !seen.some((l) => l.startsWith('call ')), String(seen.length));
    const br = await run.call('bigResult', []);
    check('a result over the limit fails the call', !br.ok && /over 1 MB/.test(br.error), JSON.stringify(br).slice(0, 200));
    run.stop();
}

// --- the setImmediate shim counts busy slices (the worker's runaway check)
{
    let slices = 0;
    installSetImmediate(() => slices++);
    const { host } = fakeHost();
    const run = startCard({ src: `// c\nexport function spin() { let x = 0; for (let i = 0; i < 3e6; i++) x += i; return x > 0; }\n`, host });
    await run.ready;
    const r = await run.call('spin', []);
    check('a long call yields through the shim', r.ok && slices > 0, `slices=${slices} ${JSON.stringify(r)}`);
    run.stop();
}

console.log(failed ? `${failed} FAIL` : 'all ok');
process.exit(failed ? 1 : 0);
