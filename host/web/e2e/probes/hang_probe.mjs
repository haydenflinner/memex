/** Minimal probe: reproduce the smoke wedge after boot checks. */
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
        s.listen(0, () => { const p = s.address().port; s.close(() => res(p)); });
    });

const { base: BASE, close: closeVite } = await serve();

const step = async (name, fn, timeout = 12000) => {
    const t0 = Date.now();
    try {
        const v = await Promise.race([
            fn(),
            sleep(timeout).then(() => Promise.reject(new Error('PROBE-TIMEOUT'))),
        ]);
        console.log(`ok   ${name} (${Date.now() - t0}ms)`, v === undefined ? '' : JSON.stringify(v));
    } catch (e) {
        console.log(`HANG ${name}: ${e.message}`);
        throw e;
    }
};

let driver;
try {
    for (let i = 0; i < 120; i++) {
        if (await fetch(BASE).then((r) => r.ok).catch(() => false)) break;
        await sleep(250);
    }
    driver = await Driver.launch({ headless: true });
    driver.ws.addEventListener('message', (ev) => {
        const msg = JSON.parse(ev.data);
        if (msg.method === 'Runtime.consoleAPICalled') {
            console.log('  [page]', msg.params.args?.map((a) => a.value ?? a.description).join(' '));
        }
    });
    await driver.navigate(BASE);
    const gpu = await driver.eval(
        `navigator.gpu ? navigator.gpu.requestAdapter().then(a => a ? 'yes' : 'null') : 'none'`, true);
    console.log('gpu:', gpu);

    await step('app ready', () => driver.waitFor(`!!window.__lit`, { timeout: 20000 }));
    await step('pages', () => driver.eval(`__lit.pages.length`));
    // Mirror smoke: splice two pages' code cards first (a full-card
    // splice → text-object swap), then the games tail.
    await step('open brickbreaker', () =>
        driver.eval(`__lit.openPage('brickbreaker')`, true), 20000);
    await step('splice brickbreaker', () =>
        driver.eval(`(() => { const c = __lit.doc.cards().find(c => c.kind === 'code'); __lit.doc.spliceCard(c.id, 0, c.text.length, '// v2\n' + c.text); return true })()`), 20000);
    // Mirror smoke's tail: games visit (ambient theme) → utils → a
    // custom game → esc → pong → esc → games → ▷.
    await step('open games 1', () =>
        driver.eval(`__lit.openPage('games')`, true), 20000);
    await sleep(400); // let the theme session come up
    await step('open utils', () =>
        driver.eval(`__lit.openPage('utils')`, true), 20000);
    await step('custom game', () =>
        driver.eval(`__lit.doc.addCard(48, 1300, 720, 'code', 'use game;\\nlet n=0;\\nwhile !game::quitting() { game::rect(60.0,60.0,120.0,80.0,"#3388ff","",0.0); game::yield_frame(); }')`));
    await step('game start', () => driver.eval(`__lit.game.start()`, true), 20000);
    await step('frames', () =>
        driver.waitFor(`__lit.game.frames() > 2`, { timeout: 10000, label: 'frames' }));
    await step('esc', () => driver.key('Escape'));
    await sleep(150);
    await step('open pong', () =>
        driver.eval(`__lit.openPage('pong')`, true), 20000);
    await step('start game', () => driver.eval(`__lit.game.start()`, true), 20000);
    await step('frames', () =>
        driver.waitFor(`__lit.game.frames() > 2`, { timeout: 10000, label: 'frames' }));
    await step('esc', () => driver.key('Escape'));
    await sleep(150);
    await step('game off', () => driver.eval(`!__lit.game.on()`));
    await step('frames settle', async () => {
        const a = await driver.eval(`__lit.game.frames()`);
        await sleep(500);
        const b = await driver.eval(`__lit.game.frames()`);
        return `${a}→${b}`;
    });
    await step('open games', () =>
        driver.eval(`__lit.openPage('games')`, true), 20000);
    await step('doc.name', () => driver.eval(`__lit.doc.name()`));
    await step('games texts', () => driver.eval(`__lit.doc.texts().map(t => t.content)`));
    await step('source has use-game?', () =>
        driver.eval(`/\\buse\\s+game\\b/.test(__lit.doc.source())`));
    await step('link scan', () =>
        driver.eval(`(async () => {
            const { Doc } = await import('/src/page.ts');
            const names = __lit.doc.texts()
                .map(t => /^\\[\\[(.+)\\]\\]$/.exec(t.content.trim())?.[1])
                .filter(Boolean);
            const out = [];
            for (const n of names) {
                const entry = __lit.pages.find(p => p.name.toLowerCase() === n.toLowerCase());
                if (!entry) { out.push(n + ':noentry'); continue; }
                try {
                    const h = await Promise.race([
                        Doc.handle(entry.id),
                        new Promise((_, rj) => setTimeout(() => rj(new Error('timeout')), 3000)),
                    ]);
                    if (!h) { out.push(n + ':null'); continue; }
                    const src = h.source();
                    out.push(n + (src.includes('use game') ? ':GAME' : ':plain'));
                } catch (e) { out.push(n + ':err:' + String(e).slice(0, 60)); }
            }
            return out;
        })()`, true), 60000);
    await step('play click', () =>
        driver.eval(`document.querySelector('.playwrap .tb').click()`));
    await step('playmenu', () =>
        driver.waitFor(`!!document.querySelector('.playmenu')`, { timeout: 8000, label: 'playmenu' }), 12000)
        .catch((e) => console.log('  playmenu:', e.message));
    await step('btn state', () =>
        driver.eval(`JSON.stringify({
            btn: document.querySelector('.playwrap .tb')?.textContent,
            gameOn: __lit.game.on(),
            frames: __lit.game.frames(),
            menu: !!document.querySelector('.playmenu'),
        })`));
    await step('menu rows', () =>
        driver.eval(`[...document.querySelectorAll('.playmenu .pgrow')].map(r => r.textContent)`));
    console.log('console errors:', driver.consoleErrors.slice(0, 5));
} finally {
    await driver?.close();
    closeVite();
}
