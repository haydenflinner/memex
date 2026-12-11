// The env book: the `factory` retrofit memo seeds inside a `container`
// card that flows its children; `data` cards preview as tables; `chart`
// cards render their scene as inline SVG (dblclick → spec editor); the
// `// ———` section dividers fold the assumptions block on first open;
// and the scorecard's `where` checks all pass.
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
try {
    await d.boot(BASE, { bundle: true });
    const names = await ev(`__lit.pages.map((p) => p.name)`);
    for (const n of ['env', 'chart-kit', 'factory'])
        check(`page ${n} is seeded`, names.includes(n), names.join(','));

    await d.openPage('factory', { listed: true });
    // the worker runs checks + live scenes async; wait for both
    await d.waitFor(`(__lit.report?.results?.length ?? 0) >= 4`, { timeout: 30000 });
    // live scenes: the six charts draw their inline SVG
    // (since 5fa7720 most charts render through uPlot (a <canvas>) and
    // only hand-rolled scenes are inline <svg>; count either)
    const chartFigs = `[...document.querySelectorAll('.card .chartview .chartfig')].map((f) => f.querySelector('svg, canvas')?.getBoundingClientRect().height ?? 0)`;
    await d.holds(`(${chartFigs}).filter((h) => h > 40).length === 6`, { timeout: 20000 });

    // --- container wraps the seeded stack and flows its children ---
    const geo = await ev(`(() => {
        const cs = __lit.cards;
        const ct = cs.find((c) => c.kind === 'container');
        if (!ct) return { ct: null };
        const inside = (c) => {
            const cx = c.x + c.w / 2, cy = c.y + Math.min(c.h || 40, 40) / 2;
            return c.id !== ct.id && c.kind !== 'container' &&
                cx > ct.x && cx < ct.x + ct.w && cy > ct.y && cy < ct.y + ct.h;
        };
        const kids = cs.filter(inside).sort((a, b) => a.y - b.y);
        return {
            ct: { x: ct.x, y: ct.y, w: ct.w, h: ct.h },
            n: kids.length,
            kids: kids.map((k) => [k.kind, Math.round(k.x), Math.round(k.y), Math.round(k.w)]),
            aligned: kids.every((k) => Math.abs(k.x - (ct.x + 14)) < 1 && Math.abs(k.w - (ct.w - 28)) < 1),
            ordered: kids.every((k, i) => !i || k.y >= kids[i - 1].y),
            covers: ct.h >= kids.at(-1).y + 20 - ct.y,
        };
    })()`);
    check('factory stack sits in a container card', !!geo.ct && geo.n >= 5, JSON.stringify(geo.ct));
    check('container children aligned + ordered in the column', !!geo.ct && geo.aligned && geo.ordered, JSON.stringify(geo.kids));
    check('container covers its children', !!geo.ct && geo.covers, JSON.stringify(geo));

    // --- data card previews as a table; chart cards draw inline SVG ---
    const dom = await ev(`(() => ({
        tables: document.querySelectorAll('.card .datatab').length,
        svgs: ${chartFigs},
        folded: document.querySelectorAll('.cm-foldPlaceholder').length,
    }))()`);
    check('data card previews a table', dom.tables >= 1, String(dom.tables));
    check('6 charts render (svg or uPlot canvas) inside their cards', dom.svgs.length === 6 && dom.svgs.every((h) => h > 40), JSON.stringify(dom.svgs));
    check('——— section folds collapsed on first open', dom.folded >= 2, String(dom.folded));

    // --- checks pass; the scorecard scene drew ---
    const rep = JSON.parse(await ev(`JSON.stringify(__lit.report ?? {})`));
    const failed = (rep.results ?? []).filter((r) => !r.ok);
    check('all where-checks pass', (rep.results ?? []).length >= 4 && !failed.length, JSON.stringify(failed).slice(0, 200));
    check('no compile error', !rep.compileError, rep.compileError);
    const status = await ev(`String(__lit.status ?? '')`);
    check('live pass quiet', !/^live:/.test(status), status);

    // --- dblclick the first chart → spec editor swaps in ---
    // target a chart whose view is plain DOM/svg, the dblclick is the
    // .chartview's own handler
    const chartId = await ev(`(() => {
        const v = [...document.querySelectorAll('.card .chartview')].find((v) => v.querySelector('.chartfig svg')) ?? document.querySelector('.card .chartview');
        return v?.dataset.card ?? null;
    })()`);
    const panned = !!chartId && await ev(`(() => {
        const card = __lit.cards.find((c) => c.id === ${JSON.stringify(chartId)});
        if (!card) return false;
        __lit.centerOn(card.x + card.w / 2, card.y + 140);
        return true;
    })()`);
    await d.frames(2);
    const box = panned && await ev(`(() => {
        const el = document.querySelector('.chartview[data-card="${chartId}"]');
        if (!el) return null;
        const r = el.getBoundingClientRect();
        return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
    })()`);
    if (box) {
        for (const count of [1, 2]) {
            await d.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: box.x, y: box.y, button: 'left', clickCount: count });
            await d.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: box.x, y: box.y, button: 'left', clickCount: count });
        }
        const spec = await d.settle(`(() => {
            const el = [...document.querySelectorAll('.card')].find((c) => c.querySelector('.chartcap'));
            return el ? el.querySelector('.cm-content')?.textContent.slice(0, 60) ?? null : null;
        })()`, (v) => /from|mark/.test(v ?? ''), { timeout: 5000 });
        check('dblclick opens the spec editor', !!spec && /from|mark/.test(spec ?? ''), String(spec));
    } else check('dblclick opens the spec editor', false, 'no chartview found');

    // 127.0.0.1:7347, the opt-in ink-reader probe; refused is fine
    const errs = d.consoleErrors.filter((e) => !/favicon|127\.0\.0\.1:7347/i.test(e));
    check('no console errors', !errs.length, errs.slice(0, 2).join(' | '));
} finally {
    await d.close();
    closeVite();
}
process.exitCode = ok ? 0 : 1;
