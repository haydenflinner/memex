// The page menu stays fast with the whole shipped corpus listed, also on
// a slow device. Boots a fresh profile (the dev boot mints every bundle
// page), opens the page menu and types queries one character at a time,
// at Chrome CPU throttling 1×, 4× and 6× (CDP
// `Emulation.setCPUThrottlingRate`). For each keystroke it splits the
// main thread's time into:
//
//   input   the input event and the Svelte update it causes, with the
//           layout forced (the keystroke's own task, up to its last
//           microtask);
//   compute filter, rank and slice on the main thread (0 when a worker
//           answers);
//   render  applying an answer: the Svelte update of the rows plus a
//           forced layout;
//   wait    keystroke to answer on screen (the worker's latency).
//
// The main-thread budget is input + compute + render of one task: a
// worker's answer arrives as its own task, so the larger of the two
// tasks counts. Fails when the worst keystroke at --budget-at (default
// 4×) is above --budget ms (default 16, one frame) or its answer is
// later than --latency ms (default 100).
//
//   LIT_BASE=http://127.0.0.1:5199/ node e2e/pagemenu_speed_try.js \
//       [--rates 1,4,6] [--budget 16] [--budget-at 4] [--latency 100]
//
// r[verify app.pages.menu-fast]
// r[verify app.pages.menu-fast.worker]
// r[verify app.pages.menu-fast.throttled]
// r[verify app.pages.menu-fast.in-flight]
// r[verify app.pages.menu-fast.enter]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const arg = (name, dflt) => {
    const at = process.argv.indexOf(name);
    return at > 0 ? process.argv[at + 1] : dflt;
};
const BUDGET = Number(arg('--budget', 16));
const BUDGET_AT = Number(arg('--budget-at', 4));
const LATENCY = Number(arg('--latency', 100));
const RATES = arg('--rates', '1,4,6').split(',').map(Number);
const WORDS = ['palette', 'dsa sort', 'tidy tables', 'zz', 'game -pong'];

const { base, close } = await serve();
const d = await Driver.launch({});
let ok = true;

/// One pass over WORDS in the page. Returns per keystroke
/// {q, input, compute, render, wait}. With a worker client
/// (`__lit.pick`), it waits for each keystroke's answer before the next;
/// without one, the derived list is read at once (the old path).
const PASS = `(async () => {
    const inp = document.querySelector('.pgq');
    const ul = document.querySelector('.pagemenu ul');
    const task = () => new Promise((r) => setTimeout(r, 0));
    const pick = __lit.pick;
    if (pick) pick.measure = true;
    const out = [];
    const shown = () => ul.querySelectorAll('.pgrow:not(.new)').length;
    const type = async (q) => {
        const before = shown();
        const t0 = performance.now();
        inp.value = q;
        inp.dispatchEvent(new Event('input', { bubbles: true }));
        let compute = 0;
        if (!pick) {
            const c0 = performance.now();
            void __lit.filtered.length; // the derived list, filtered and ranked
            compute = performance.now() - c0;
        }
        // Svelte flushes in a microtask; microtasks run before any other
        // task, so a worker's answer cannot land inside this measure.
        for (let k = 0; k < 4; k++) await new Promise((r) => queueMicrotask(r));
        const l0 = performance.now();
        void ul.offsetHeight; // style and layout
        const layout = performance.now() - l0;
        const input = performance.now() - t0 - compute;
        // the rows on screen while the answer is on its way
        const flash = before > 0 && shown() === 0;
        let render = 0, wait = 0;
        if (pick) {
            const seq = pick.seq;
            const until = performance.now() + 3000;
            while (pick.shown < seq && performance.now() < until) await task();
            const st = pick.stats.find((s) => s.seq >= seq);
            render = st ? st.render : NaN;
            wait = st ? st.at - t0 : NaN;
        } else {
            render = input; // the rows render inside the keystroke's task
            wait = input + compute;
        }
        return { q, flash, layout: +layout.toFixed(1), input: +input.toFixed(1), compute: +compute.toFixed(1), render: +render.toFixed(1), wait: +wait.toFixed(1) };
    };
    for (const word of ${JSON.stringify(WORDS)}) {
        for (let i = 1; i <= word.length; i++) {
            if (word[i - 1] === ' ') continue;
            out.push(await type(word.slice(0, i)));
        }
        // backspace over the last two letters: the incremental path's undo
        for (let i = word.length - 1; i >= word.length - 2; i--) out.push(await type(word.slice(0, i)));
        // a typing pause: the full-text search (debounced 120 ms) runs
        await type(word);
        await new Promise((r) => setTimeout(r, 250));
        await type('');
        await new Promise((r) => setTimeout(r, 200));
    }
    if (pick) pick.measure = false;
    if (pick) { out.search = pick.search.splice(0); }
    return { ks: out, search: out.search ?? [] };
})()`;

const pct = (xs, p) => {
    const s = [...xs].sort((a, b) => a - b);
    return s[Math.min(s.length - 1, Math.floor(p * s.length))];
};

try {
    await d.boot(base, { bundle: true });
    const n = await d.eval('__lit.pages.length');
    await d.eval('__lit.openMenu()');
    await d.waitForEl('.pgq');
    const worker = await d.eval('!!__lit.pick');
    console.log(`pages listed: ${n}; matching on ${worker ? 'a worker' : 'the main thread'}`);
    // a warm-up pass: JIT, label caches, the worker's first copy
    await d.eval(PASS, true, 120000);
    console.log('  rate  input p50/max  compute p50/max  render p50/max  main max  wait p50/max');
    const measure = async (rate) => {
        await d.send('Emulation.setCPUThrottlingRate', { rate });
        try {
            const r = await d.eval(PASS, true, 240000);
            lastSearch = r.search;
            return r.ks;
        } finally {
            await d.send('Emulation.setCPUThrottlingRate', { rate: 1 });
        }
    };
    let lastSearch = [];
    const worstOf = (ks) => Math.max(...ks.map((x) => (worker ? Math.max(x.input, x.render) : x.input + x.compute)));
    for (const rate of RATES) {
        let ks = await measure(rate);
        // A lone slow task (a GC, or another part of the app flushing in
        // the same task) fails a pass; the budget fails only when a second
        // pass is over it too.
        if (rate === BUDGET_AT && worstOf(ks) > BUDGET) {
            const w = ks.find((x) => (worker ? Math.max(x.input, x.render) : x.input + x.compute) === worstOf(ks));
            console.log(`        pass over budget at ${rate}× (${JSON.stringify(w)}); measuring again`);
            ks = await measure(rate);
        }
        const col = (k) => ks.map((x) => x[k]).filter((v) => Number.isFinite(v));
        // the main thread's worst single task per keystroke
        const main = ks.map((x) => (worker ? Math.max(x.input, x.render) : x.input + x.compute));
        const f = (xs) => `${pct(xs, 0.5).toFixed(1).padStart(5)}/${Math.max(...xs).toFixed(1).padStart(5)}`;
        console.log(
            `  ${String(rate).padStart(3)}×  ${f(col('input'))}     ${f(col('compute'))}      ${f(col('render'))}     ${Math.max(...main).toFixed(1).padStart(6)}  ${f(col('wait'))}`,
        );
        if (!worker) console.log(`        layout share of input p50/max ${f(col('layout'))}`);
        if (lastSearch.length) console.log(`        full-text search after a pause (main thread) p50/max ${f(lastSearch)}`);
        const worstAt = ks[main.indexOf(Math.max(...main))];
        console.log(`        worst keystroke "${worstAt.q}": ${JSON.stringify(worstAt)}`);
        if (rate === BUDGET_AT) {
            const worst = Math.max(...main);
            const late = Math.max(...col('wait'));
            const ok1 = worst <= BUDGET;
            const ok2 = !worker || late <= LATENCY;
            const lost = worker ? ks.filter((x) => !Number.isFinite(x.wait)).length : 0;
            console.log(`  ${ok1 ? 'ok' : 'FAIL'} worst main-thread task at ${rate}× ${worst.toFixed(1)} ms (budget ${BUDGET} ms)`);
            if (worker) console.log(`  ${ok2 && !lost ? 'ok' : 'FAIL'} slowest answer at ${rate}× ${late.toFixed(1)} ms (limit ${LATENCY} ms), ${lost} lost`);
            const flashes = ks.filter((x) => x.flash).map((x) => x.q);
            console.log(`  ${flashes.length ? 'FAIL' : 'ok'} no keystroke emptied the shown list${flashes.length ? `: ${flashes.join(', ')}` : ''}`);
            if (!ok1 || !ok2 || lost || flashes.length) ok = false;
        }
    }
    // Enter in the same task as the keystroke opens the page typed, not
    // the rows of the answer still on its way
    await d.eval(`(() => { const i = document.querySelector('.pgq');
        i.value = 'zz'; i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await d.waitFor(`__lit.pick ? __lit.pick.shown === __lit.pick.seq : true`, { timeout: 5000, label: 'zz answered' });
    await d.eval(`(() => { const i = document.querySelector('.pgq');
        i.value = 'dsa-sort'; i.dispatchEvent(new Event('input', { bubbles: true }));
        i.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); })()`);
    const opened = await d
        .waitFor(`__lit.pages.find((p) => p.id === __lit.pageId)?.name?.split('/').pop() === 'dsa-sort'`, { timeout: 30000, label: 'dsa-sort open' })
        .then(() => true, () => false);
    console.log(`  ${opened ? 'ok' : 'FAIL'} Enter right after typing opens the typed page`);
    if (!opened) ok = false;
    await d.eval('__lit.openMenu()');
    await d.waitForEl('.pgq');
    // no keystroke left an empty list behind a query that has matches
    const rows = await d.eval(`(async () => {
        const inp = document.querySelector('.pgq');
        inp.value = 'pal'; inp.dispatchEvent(new Event('input', { bubbles: true }));
        await new Promise((r) => setTimeout(r, 300));
        const n = document.querySelectorAll('.pagemenu .pgrow:not(.new)').length;
        inp.value = ''; inp.dispatchEvent(new Event('input', { bubbles: true }));
        await new Promise((r) => setTimeout(r, 300));
        console.log('browse rows', document.querySelectorAll('.pagemenu .pgrow:not(.new)').length);
        return n;
    })()`, true);
    console.log(`  browse mode lists ${await d.eval(`document.querySelectorAll('.pagemenu .pgrow:not(.new)').length`)} rows`);
    console.log(`  ${rows > 0 ? 'ok' : 'FAIL'} "pal" lists ${rows} rows`);
    if (!rows) ok = false;
} finally {
    await d.close?.();
    await close?.();
}
process.exit(ok ? 0 : 1);
