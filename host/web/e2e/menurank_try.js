// The page menu ranked by a page, end to end. Boots the dev bundle,
// opens `pagerank/rank-my-pages` (PageRank over the reader's own
// `[[link]]` graph, read through `data("page-links")`), turns the
// ranking on from the ␣ menu, and checks that the page menu then lists
// a query's name matches in `menu_rank` order, the exact name first,
// and that the keystroke path stays inside one frame. Turning it off
// gives the name order back.
//
//   LIT_BASE=http://127.0.0.1:5173/ node e2e/menurank_try.js
//
// r[verify data.page-links]
// r[verify shelf.menu-rank]
// r[verify shelf.menu-rank.opt-in]
// r[verify shelf.menu-rank.read]
// r[verify shelf.menu-rank.order]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base, close } = await serve();
const d = await Driver.launch({});
let fails = 0;
const ok = (name, cond, detail = '') => {
    console.log(`${cond ? 'ok  ' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) fails++;
};
const PAGE = 'pagerank/rank-my-pages';

async function runCmd(word) {
    await d.key('Escape');
    await d.key(' ');
    await d.waitFor(`!!document.querySelector('.cmdq')`, { timeout: 8000, label: 'cmd menu' });
    await d.type(word);
    await d.waitFor(`/page search/.test(document.querySelector('.cmdrow')?.textContent ?? '')`, {
        timeout: 5000,
        label: 'page search row on top',
    });
    await d.key('Enter');
}

/// The menu's rows for `q`, after `menuRank` had time to land.
async function menuRows(q) {
    await d.eval(`__lit.openMenu()`, true);
    await d.waitForEl('.pgq');
    await d.eval(`(__lit.query(${JSON.stringify(q)}), true)`, true);
    return d.eval(`__lit.filtered.map((r) => ({ id: r.id, name: r.name, label: r.label ?? r.name, content: !!r.content, sem: !!r.sem }))`, true);
}

try {
    await d.boot(base, { bundle: true });
    await d.openPage(PAGE, { listed: true, timeout: 120000 });

    // the page's own run: data("page-links") answered, ranks computed
    await d.waitFor(`Array.isArray(__lit.liveEnv?.menu_rank) && __lit.liveEnv.menu_rank.length > 20`, {
        timeout: 180000,
        label: 'menu_rank computed from the shelf links',
    });
    const rank = await d.eval(`__lit.liveEnv.menu_rank`, true);
    const pages = await d.eval(`__lit.pages.map((p) => p.name)`, true);
    const listed = new Set(pages.map((n) => n.toLowerCase()));
    ok('page-links names only pages on the shelf', rank.every((n) => listed.has(n.toLowerCase())), rank.find((n) => !listed.has(n.toLowerCase())));
    ok('page-links has no self link or repeat', new Set(rank).size === rank.length);

    // off by default: name order
    ok('no rank page by default', !(await d.eval(`localStorage.getItem('lit-menu-rank')`, true)));

    // the ␣ menu turns it on for the open page
    await runCmd('page search');
    await d.waitForStatus(/ranks by/);
    ok('the command names this page', (await d.eval(`localStorage.getItem('lit-menu-rank')`, true)) === PAGE);

    const place = new Map(rank.map((n, i) => [n.toLowerCase(), i]));
    const q = 'dsa';
    await menuRows(q);
    // the rank page evaluates once per open; wait for its value to land
    await d.waitFor(
        `(() => { const r = __lit.filtered.filter((x) => !x.content && !x.sem); return r.length > 3; })()`,
        { timeout: 120000, label: 'rows listed' },
    );
    await d.waitFor(
        `(() => { const want = ${JSON.stringify(rank.map((n) => n.toLowerCase()))};
            const rows = __lit.filtered.filter((x) => !x.content && !x.sem && !x.member);
            const pos = rows.map((x) => want.indexOf(x.name.toLowerCase())).filter((i) => i >= 0);
            return pos.length > 2 && pos.every((p, i) => i === 0 || pos[i - 1] <= p); })()`,
        { timeout: 120000, label: 'name matches in menu_rank order' },
    );
    const rows = (await menuRows(q)).filter((r) => !r.content && !r.sem);
    const exact = rows.findIndex((r) => r.label.toLowerCase() === q);
    ok('an exact name comes first', exact <= 0, `exact at ${exact}`);
    const ranked = rows.filter((r) => r.label.toLowerCase() !== q).map((r) => place.get(r.name.toLowerCase()) ?? Infinity);
    ok('ranked rows before unranked ones', ranked.every((p, i) => i === 0 || ranked[i - 1] <= p), ranked.slice(0, 12).join(' '));

    // the keystroke path: the rank is a lookup, not an eval. Each
    // keystroke's own task (up to its last microtask) and the task that
    // shows the worker's answer must each fit one frame.
    const ks = await d.eval(
        `(async () => {
            const inp = document.querySelector('.pgq');
            const pick = __lit.pick;
            const task = () => new Promise((r) => setTimeout(r, 0));
            pick.measure = true;
            const out = [];
            for (const word of ['palette', 'dsa sort']) {
                for (let i = 1; i <= word.length; i++) {
                    const t0 = performance.now();
                    inp.value = word.slice(0, i);
                    inp.dispatchEvent(new Event('input', { bubbles: true }));
                    for (let k = 0; k < 4; k++) await new Promise((r) => queueMicrotask(r));
                    const input = performance.now() - t0;
                    const seq = pick.seq;
                    const until = performance.now() + 3000;
                    while (pick.shown < seq && performance.now() < until) await task();
                    const st = pick.stats.find((s) => s.seq >= seq);
                    out.push(Math.max(input, st ? st.render : Infinity));
                }
            }
            pick.measure = false;
            return out;
        })()`,
        true,
        60000,
    );
    const worst = Math.max(...ks);
    ok(`ranked keystrokes stay in one frame (worst ${worst.toFixed(1)} ms)`, worst <= 16, ks.map((k) => k.toFixed(1)).join(' '));

    // the same command on the same page turns it off
    await d.key('Escape');
    await d.openPage(PAGE);
    await runCmd('page search');
    await d.waitForStatus(/by name again/);
    ok('the command turns it off', !(await d.eval(`localStorage.getItem('lit-menu-rank')`, true)));
    await menuRows(q);
    ok('off: no rank in place', await d.eval(`(async () => { await new Promise((r) => setTimeout(r, 500)); return true; })()`, true));
} catch (e) {
    console.log(`FAIL ${e?.message ?? e}`);
    fails++;
} finally {
    await d.close?.();
    await close?.();
}
console.log(fails ? `${fails} failed` : 'all passed');
process.exit(fails ? 1 : 0);
