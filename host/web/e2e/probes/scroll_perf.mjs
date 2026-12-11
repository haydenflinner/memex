/**
 * Scroll-perf probe: opens each named page, dispatches a wheel burst,
 * and reports rAF gap + wasm render ms so we can see which pages jank.
 *   node e2e/scroll_perf.js [page ...]
 */
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import { createServer } from 'node:net';
import { Driver } from '../drive.js';
import { serve } from '../serve.js';

const web = join(dirname(fileURLToPath(import.meta.url)), '../..');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const freePort = () =>
    new Promise((res, rej) => {
        const s = createServer();
        s.once('error', rej);
        s.listen(0, () => {
            const p = s.address().port;
            s.close(() => res(p));
        });
    });

const { base: BASE, close: closeVite } = await serve();

const pages = process.argv.slice(2);
const targets = pages.length ? pages : ['games', 'caverave', 'samples', 'keys'];

let driver;
try {
    for (let i = 0; i < 120; i++) {
        const ok = await fetch(BASE).then((r) => r.ok).catch(() => false);
        if (ok) break;
        await sleep(250);
    }
    driver = await Driver.launch({ headless: true });
    await driver.navigate(BASE);
    const gpu = await driver.eval(
        `navigator.gpu ? navigator.gpu.requestAdapter().then(a => a ? 'yes' : 'null') : 'none'`,
        true,
    );
    if (gpu !== 'yes') {
        console.log('SKIP — no headless WebGPU');
        process.exit(2);
    }
    await driver.waitFor(`window.__lit && window.__lit.status === ''`, {
        timeout: 120000,
        label: 'app loaded',
    });

    // instrument: per-frame render ms + rAF gap, wheel-handler internals,
    // and a wheel dispatcher
    await driver.eval(`(() => {
        const eng = window.__lit.engine;
        const doc = window.__lit.doc;
        if (!eng.__perfWrapped) {
            const orig = eng.render.bind(eng);
            window.__rt = { render: [], gap: [], last: 0, setView: [], svt: [], wheel: [] };
            eng.render = (t) => {
                const s = performance.now();
                const out = orig(t);
                const ms = performance.now() - s;
                window.__rt.render.push(ms);
                if (window.__rt.last) window.__rt.gap.push(s - window.__rt.last);
                window.__rt.last = s;
                return out;
            };
            eng.__perfWrapped = true;
            // time the two wasm calls inside pushView
            const svt = eng.api.setViewTransform.bind(eng.api);
            eng.api.setViewTransform = (v) => {
                const s = performance.now();
                const out = svt(v);
                window.__rt.svt.push(performance.now() - s);
                return out;
            };
        }
        window.__wheel = (n, dy) => {
            const c = document.querySelector('canvas');
            const r = c.getBoundingClientRect();
            for (let i = 0; i < n; i++) {
                const s = performance.now();
                c.dispatchEvent(new WheelEvent('wheel', {
                    deltaY: dy, bubbles: true, cancelable: true,
                    clientX: r.left + r.width / 2, clientY: r.top + r.height / 2,
                }));
                window.__rt.wheel.push(performance.now() - s);
            }
        };
    })()`);

    for (const name of targets) {
        await driver.eval(`__lit.openPage('${name}')`, true).catch(() => {});
        await driver.waitFor(
            `__lit.pageId && (__lit.pages.find(p => p.id === __lit.pageId) || {}).name === '${name}'`,
            { timeout: 20000, label: `${name} open` },
        ).catch(async () => {
            // fall back: maybe already there
        });
        await sleep(1200); // settle: theme/pickers/etc
        const stats = await driver.eval(`(async () => {
            const page = __lit.doc.page;
            if (!page.__perfWrapped) {
                const sv = page.setView.bind(page);
                page.setView = (x, y, z) => {
                    const s = performance.now();
                    const out = sv(x, y, z);
                    window.__rt.setView.push(performance.now() - s);
                    return out;
                };
                page.__perfWrapped = true;
            }
            const q = (a, p) => a.length ? a[Math.min(a.length - 1, Math.floor(a.length * p))].toFixed(1) : '-';
            const snap = () => {
                const pick = (k) => window.__rt[k].slice().sort((a, b) => a - b);
                const r = pick('render'), g = pick('gap'), sv = pick('setView'),
                    svt = pick('svt'), wh = pick('wheel');
                for (const k of ['render', 'gap', 'setView', 'svt', 'wheel']) window.__rt[k].length = 0;
                window.__rt.last = 0;
                return {
                    frames: r.length,
                    rP90: q(r, 0.9),
                    gMed: q(g, 0.5), gP90: q(g, 0.9), gMax: q(g, 1),
                    whP90: q(wh, 0.9), svP90: q(sv, 0.9), svtP90: q(svt, 0.9),
                    svN: sv.length,
                    game: __lit.game.on(), gf: __lit.game.frames(),
                };
            };
            // idle baseline 800ms
            snap();
            await new Promise(r => setTimeout(r, 800));
            const idle = snap();
            // scroll down ~900ms, then up
            for (let i = 0; i < 36; i++) {
                window.__wheel(3, 100);
                await new Promise(r => setTimeout(r, 25));
            }
            const down = snap();
            for (let i = 0; i < 36; i++) {
                window.__wheel(3, -100);
                await new Promise(r => setTimeout(r, 25));
            }
            const up = snap();
            return {
                cards: (__lit.cards || []).length,
                docKB: Math.round((__lit.exportDoc().length * 3) / 4 / 1024),
                idle, down, up,
            };
        })()`, true);
        console.log(`${name.padEnd(12)} ${JSON.stringify(stats)}`);
    }
} finally {
    driver?.proc?.kill('SIGKILL');
    closeVite();
}
