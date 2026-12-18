// Still shots of solo gestures (new page, game, sheet, the eye) into
// host/web/howto/. Material for a how-to book that doesn't exist yet;
// nothing in the app reads these. One vite, one driver.
//
//   node e2e/howto_shots.js [out-dir] [scene…]
//
// Default out is host/web/howto/ (the bundle's asset dir); naming scenes
// runs just those. Everything is a still PNG. The book's prose carries
// the motion.
import { Driver } from '../drive.js';
import { serve } from '../serve.js';
import { mkdirSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join, resolve } from 'node:path';

const web = join(dirname(fileURLToPath(import.meta.url)), '../..');
const OUT = resolve(process.argv[2] ?? join(web, 'howto'));
const ONLY = new Set(process.argv.slice(3));
mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const W = 1600;
const H = 1000;
const scene = (name) => !ONLY.size || ONLY.has(name);

const { base: BASE, close: closeVite } = await serve();

// Same trick as tour_shots: headless Chrome never draws the OS pointer,
// so overlay a cursor + click ring that follows real CDP input.
const CURSOR = `(() => {
    if (window.__cur) return;
    window.__cur = 1;
    const cur = document.createElement('div');
    cur.innerHTML = '<svg width="34" height="34" viewBox="0 0 24 24"><path d="M3 2 L3 19 L8 14.5 L11.5 22 L14.5 20.6 L11 13.3 L17.5 13.3 Z" fill="#111" stroke="#fff" stroke-width="1.6" stroke-linejoin="round"/></svg>';
    cur.style.cssText = 'position:fixed;left:0;top:0;z-index:2147483647;pointer-events:none;display:none;filter:drop-shadow(0 2px 3px rgba(0,0,0,.35))';
    const ring = document.createElement('div');
    ring.style.cssText = 'position:fixed;z-index:2147483646;pointer-events:none;width:44px;height:44px;margin:-22px 0 0 -22px;border-radius:50%;border:3px solid #f59e0b;opacity:0;transition:opacity .35s, transform .35s;transform:scale(.4)';
    document.body.append(ring, cur);
    const at = (e) => {
        if (!e.isTrusted) return;
        cur.style.display = 'block';
        cur.style.transform = 'translate(' + (e.clientX - 3) + 'px,' + (e.clientY - 2) + 'px)';
    };
    addEventListener('pointermove', at, true);
    addEventListener('pointerdown', (e) => {
        if (!e.isTrusted) return;
        at(e);
        ring.style.left = e.clientX + 'px';
        ring.style.top = e.clientY + 'px';
        ring.style.transition = 'none';
        ring.style.opacity = '1';
        ring.style.transform = 'scale(.4)';
        requestAnimationFrame(() => {
            ring.style.transition = 'opacity .45s, transform .45s';
            ring.style.opacity = '0';
            ring.style.transform = 'scale(1.3)';
        });
    }, true);
})()`;

async function shot(d, name, clip) {
    const s = await d.send('Page.captureScreenshot', {
        format: 'png',
        ...(clip ? { clip: { ...clip, scale: 1 } } : {}),
    });
    writeFileSync(join(OUT, `${name}.png`), Buffer.from(s.data, 'base64'));
    console.log('shot', name);
}

/// Poll an expression until truthy (waitFor has been seen to die silently).
async function poll(d, expr, ms = 20000) {
    const end = Date.now() + ms;
    for (;;) {
        const v = await d.eval(expr, true).catch(() => null);
        if (v) return v;
        if (Date.now() > end) return null;
        await sleep(150);
    }
}

/// Bounding rect of the first match. For clipped shots of panels/menus.
const rectOf = (sel) =>
    `(() => { const r = document.querySelector(${JSON.stringify(sel)})?.getBoundingClientRect(); return r ? { x: r.x, y: r.y, width: r.width, height: r.height } : null; })()`;

async function boot(d, url) {
    await d.send('Emulation.setDeviceMetricsOverride', {
        width: W, height: H, deviceScaleFactor: 1, mobile: false,
    });
    await d.navigate(url);
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await d.eval(CURSOR);
    await sleep(1500);
}

async function open(d, name) {
    await d.eval(`__lit.openPage(${JSON.stringify(name)})`, true);
    await poll(d, `__lit.doc.name() === ${JSON.stringify(name)}`);
    await sleep(1000);
    await d.eval('__lit.game.stop()').catch(() => {});
}

/// Plane point → client px (canvas offset added).
const clientAt = async (d, x, y) => {
    const [px, py] = await d.eval(`__lit.p2s(${x}, ${y})`);
    const r = await d.eval(`document.querySelector('canvas').getBoundingClientRect().toJSON()`);
    return { x: r.x + px, y: r.y + py };
};

/// Put plane point (px,py) at client (cx,cy) at zoom z.
async function frame(d, px, py, cx, cy, z = 0.85) {
    await d.eval(`__lit.setView(0, 0, ${z})`);
    await sleep(300);
    const got = await clientAt(d, px, py);
    await d.eval(`__lit.setView(${cx - got.x}, ${cy - got.y}, ${z})`);
    await sleep(400);
}

const clickAt = async (d, p) => {
    await d.mouse('mousePressed', p.x, p.y, { button: 'left', buttons: 1, clickCount: 1 });
    await sleep(80);
    await d.mouse('mouseReleased', p.x, p.y, { button: 'left', buttons: 0, clickCount: 1 });
};

/// Unfold every folded region. CM only renders on-screen lines, so
/// frame first, unfold, then let it settle before shooting.
async function unfoldAll(d) {
    for (let i = 0; i < 60; i++) {
        const n = await d.eval(`(() => {
            const ph = document.querySelector('.cm-foldPlaceholder');
            if (!ph) return 0;
            ph.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0 }));
            return 1;
        })()`);
        if (!n) break;
        await sleep(60);
    }
}

/// A small bounce-and-fall demo. The prose walks through this source.
const GAME_SRC = `use game;

const SIZE = 50.0px;
const SPEED = 420.0px/s;
const FALL = 300.0px/s;

let x = 480.0px;
let ry = 40.0px;
while !game::quitting() {
    let inp = game::input();
    if inp.held.contains("arrowleft") { x -= SPEED * inp.dt; }
    if inp.held.contains("arrowright") { x += SPEED * inp.dt; }
    ry += FALL * inp.dt;
    if ry > 750.0px { ry = 40.0px; }
    game::rect(x, 700.0px, SIZE, SIZE, "#2563eb", "", 0.0px);
    game::rect(480.0px, ry, SIZE, SIZE, "#e2554a", "", 0.0px);
    game::yield_frame();
}`;

/// A little ledger. Name line, then ADDR\\tvalue rows (a `=` formula
/// cards the grid resolves).
const SHEET_SRC = `sales
A1	month
B1	units
C1	revenue
A2	jan
B2	120
C2	=B2*42
A3	feb
B3	98
C3	=B3*42
A4	mar
B4	143
C4	=B4*42
A5	apr
B5	131
C5	=B5*42
A6	may
B6	167
C6	=B6*42
A7	total
B7	=SUM(B2:B6)
C7	=SUM(C2:C6)`;

const CHART_SRC = `#import "@preview/gribouille:0.11.0": *
#plot(
  data: m.sales,
  mapping: aes(x: "month", y: "revenue"),
  layers: (geom-col(),),
  width: 340pt,
  height: 180pt,
)`;

// ───────────────────────────── solo scenes ─────────────────────────────
const A = await Driver.launch({ headless: true, args: [`--window-size=${W},${H + 200}`] });
try {
    await boot(A, BASE);

    // make a game: switcher → new page → card → run it
    if (scene('game-switch')) {
        await A.eval(`__lit.openMenu()`);
        await sleep(500);
        await A.type('mygame');
        await sleep(600);
        await shot(A, 'game-switch');
        await A.key('Enter');
        await poll(A, `__lit.doc.name() === 'mygame'`, 10000);
    }
    if (scene('game-code') || scene('game-run')) {
        if ((await A.eval(`__lit.doc.name()`)) !== 'mygame') await open(A, 'mygame');
        const have = await A.eval(`__lit.cards.some(c => c.kind === 'code' && c.text.includes('use game'))`);
        if (!have) {
            await A.eval(
                `(() => { __lit.doc.addCard(60, 140, 880, 'code', ${JSON.stringify(GAME_SRC)}); __lit.doc.dirty(); __lit.syncCards(); })()`,
            );
        }
        await frame(A, 60, 140, 70, 90, 0.78);
        await A.eval(`__lit.mode = 'edit'`);
        await sleep(1200);
        await unfoldAll(A);
        await sleep(400);
        if (scene('game-code')) await shot(A, 'game-code');
    }
    if (scene('game-run')) {
        await A.eval(`__lit.mode = 'draw'`);
        await A.eval('__lit.game.start()');
        await poll(A, '__lit.game.frames() > 30', 15000);
        await A.eval('__lit.game.fullscreen()');
        await sleep(600);
        // a couple of held keys so the box sits mid-slide
        for (const [k, ms] of [['ArrowRight', 700], ['ArrowLeft', 350]]) {
            await A.eval(
                `document.body.dispatchEvent(new KeyboardEvent('keydown', { key: '${k}', bubbles: true }))`,
            );
            await sleep(ms);
            await A.eval(
                `document.body.dispatchEvent(new KeyboardEvent('keyup', { key: '${k}', bubbles: true }))`,
            );
        }
        await sleep(700);
        await shot(A, 'game-run');
        await A.eval('__lit.game.stop()');
    }

    // a spreadsheet: sheet card + chart + a data() reader
    if (scene('sheet-grid') || scene('sheet-chart')) {
        await open(A, 'mybudget');
        const have = await A.eval(`__lit.cards.some(c => c.kind === 'sheet')`);
        if (!have) {
            await A.eval(
                `(() => {
                    __lit.doc.addCard(60, 120, 720, 'sheet', ${JSON.stringify(SHEET_SRC)});
                    __lit.doc.addCard(60, 660, 720, 'prose', ${JSON.stringify(CHART_SRC)});
                    __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
                })()`,
            );
            // the chart bakes on the live pass, wait for a figure
            // (or an error) rather than the placeholder
            await poll(A, `document.querySelector('.chartfig, .charterr')`, 20000);
            await sleep(800);
        }
        await A.eval(`__lit.mode = 'draw'`);
        await frame(A, 60, 120, 60, 40, 0.8);
        // click a formula card so the fx bar shows
        const sheet = await A.eval(
            `(() => { const el = [...document.querySelectorAll('.sheetgrid td, .sheetgrid .card')].find((c) => c.textContent.trim() && !isNaN(+c.textContent.trim())); const r = el?.getBoundingClientRect(); return r ? { x: r.x + r.width / 2, y: r.y + r.height / 2 } : null; })()`,
        );
        if (sheet) await clickAt(A, sheet);
        await sleep(400);
        if (scene('sheet-grid')) {
            const clip = await A.eval(`(() => { const r = document.querySelector('.sheetgrid')?.closest('[class]')?.getBoundingClientRect(); return r ? { x: Math.max(0, r.x - 16), y: Math.max(0, r.y - 60), width: Math.min(${W} - r.x + 16, r.width + 32), height: Math.min(${H} - r.y + 60, r.height + 120) } : null; })()`);
            await shot(A, 'sheet-grid', clip ?? undefined);
        }
        if (scene('sheet-chart')) {
            await frame(A, 60, 660, 60, 60, 0.8);
            await sleep(800);
            const clip = await A.eval(`(() => { const el = [...document.querySelectorAll('.chartcap')].at(-1)?.closest('div[class]'); const r = el?.getBoundingClientRect(); return r ? { x: Math.max(0, r.x - 16), y: Math.max(0, r.y - 40), width: Math.min(${W} - r.x + 16, r.width + 32), height: Math.min(${H} - r.y + 40, r.height + 80) } : null; })()`);
            await shot(A, 'sheet-chart', clip ?? undefined);
        }
    }

    // the eye: private 🕶 (default) → double-click → public 👁 →
    // double-click → private again. The chip is a DOM button
    // (`.pageeye`); it flips on double-click, drag moves it.
    if (scene('pub-eye') || scene('unpub-eye')) {
        await open(A, 'mygame');
        await A.eval(`__lit.mode = 'draw'`);
        const eyeBox = () =>
            A.eval(
                `(() => { const r = document.querySelector('.pageeye')?.getBoundingClientRect(); return r ? { x: r.x + r.width / 2, y: r.y + r.height / 2 } : null; })()`,
            );
        const dclick = async () => {
            const p = await eyeBox();
            if (!p) return;
            await A.mouse('mousePressed', p.x, p.y, { button: 'left', buttons: 1, clickCount: 1 });
            await A.mouse('mouseReleased', p.x, p.y, { button: 'left', buttons: 0, clickCount: 1 });
            await A.mouse('mousePressed', p.x, p.y, { button: 'left', buttons: 1, clickCount: 2 });
            await A.mouse('mouseReleased', p.x, p.y, { button: 'left', buttons: 0, clickCount: 2 });
            await sleep(700);
        };
        const priv = () => A.eval(`document.querySelector('.pageeye')?.getAttribute('aria-pressed') === 'true'`);
        // frame the eye's corner, plane coords of the card, else the
        // default top-right spot on portrait paper (1550, 32)
        const [px, py] = await A.eval(
            `(() => { const c = __lit.cards.find((c) => c.kind === 'eye'); return c ? [c.x, c.y] : [1550, 32]; })()`,
        );
        await frame(A, px - 480, py - 160, 60, 60, 0.9);
        await sleep(500);
        // pages are born private, the sunglasses are the default look
        if (scene('unpub-eye')) await shot(A, 'unpub-eye');
        if (scene('pub-eye')) {
            if (await priv()) await dclick();
            await shot(A, 'pub-eye');
        }
    }
} catch (e) {
    console.log('solo pass failed:', e?.stack ?? e);
}

// The multiplayer scenes (rooms, stage, invite/kick) went with room
// hosting. Sharing and live sessions get new scenes (todo.md).

await A.close().catch(() => {});
await closeVite();
console.log('done —', OUT);
