/**
 * Frame profiler: per page, snapshots __lit.perf() in three modes,
 * idle, scrolling, and with the page's game running. Stages: frame
 * (whole rAF), gap (rAF-to-rAF), step (engineStep), sim (gameFrameAt
 * wasm), draw (prim replay), fx, render (darkly composite).
 *   node e2e/frame_prof.js [page ...]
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
const targets = pages.length ? pages : ['games', 'caverave', 'asteroids', 'tetris', 'samples', 'piano'];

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
    await driver.eval(`window.__wheel = (n, dy) => {
        const c = document.querySelector('canvas');
        const r = c.getBoundingClientRect();
        for (let i = 0; i < n; i++)
            c.dispatchEvent(new WheelEvent('wheel', {
                deltaY: dy, bubbles: true, cancelable: true,
                clientX: r.left + r.width / 2, clientY: r.top + r.height / 2,
            }));
    }`);

    for (const name of targets) {
        await driver.eval(`__lit.openPage('${name}')`, true).catch(() => {});
        await sleep(1500);
        const stats = await driver.eval(`(async () => {
            const shoot = async (ms) => {
                __lit.perfReset();
                await new Promise(r => setTimeout(r, ms));
                return __lit.perf();
            };
            const idle = await shoot(1000);
            const scrollP = (async () => {
                for (let i = 0; i < 40; i++) {
                    window.__wheel(3, 100);
                    await new Promise(r => setTimeout(r, 25));
                }
            })();
            __lit.perfReset();
            await scrollP;
            const scroll = __lit.perf();
            // ▷, direct start on a game page, picker on a hub
            let game = null;
            if (!__lit.game.on()) {
                const btn = document.querySelector('[aria-label="play"]') ||
                    [...document.querySelectorAll('button')].find(b => b.textContent.trim() === '▷');
                btn?.click();
                await new Promise(r => setTimeout(r, 700));
            }
            if (__lit.game.on()) {
                game = await shoot(1500);
                window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
                document.querySelector('canvas')?.dispatchEvent(
                    new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
                await new Promise(r => setTimeout(r, 300));
            }
            return { cards: (__lit.cards || []).length, idle, scroll, game, gameOn: __lit.game.on() };
        })()`, true);
        console.log(`\n=== ${name} (cards=${stats.cards}) ===`);
        for (const mode of ['idle', 'scroll', 'game']) {
            if (!stats[mode]) continue;
            const s = Object.entries(stats[mode])
                .map(([k, v]) => `${k}:${v.avg}/${v.max}`)
                .join('  ');
            console.log(`  ${mode.padEnd(6)} ${s}`);
        }
    }
} finally {
    driver?.proc?.kill('SIGKILL');
    closeVite();
}
