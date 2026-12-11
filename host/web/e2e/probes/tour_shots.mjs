// The images in docs/tour.md and docs/drawing.md. Boots vite plus
// headless Chrome on a fresh profile (so the bookshelf seeds exactly as a
// newcomer sees it) and walks each scene. Still scenes save a PNG; live
// ones record Chrome's screencast and encode an animated WebP with
// ffmpeg (libwebp_anim). Far smaller than a GIF, and it renders in any
// <img>, GitHub included.
//
//   node e2e/tour_shots.js [out-dir] [scene…]
//
// Default out is docs/tour/; naming scenes runs just those.
import { Driver } from '../drive.js';
import { serve } from '../serve.js';
import { spawn, spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { createServer } from 'node:net';

const web = join(dirname(fileURLToPath(import.meta.url)), '../..');
const OUT = resolve(process.argv[2] ?? join(web, '../../docs/tour'));
const ONLY = new Set(process.argv.slice(3));
mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const W = 1600;
const H = 1000;

const { base: BASE, close: closeVite } = await serve();

// The screencast follows the real window, not the emulated viewport,
// size the window to match or the takes come out cropped.
// (Headless still reserves ~140px of window chrome, pad the height.)
const driver = await Driver.launch({ headless: true, args: [`--window-size=${W},${H + 200}`] });
const ev = (e, a = true) => driver.eval(e, a);
const scene = (name) => !ONLY.size || ONLY.has(name);

async function shot(name, clip) {
    const s = await driver.send('Page.captureScreenshot', { format: 'png', ...(clip ? { clip: { ...clip, scale: 1 } } : {}) });
    writeFileSync(join(OUT, `${name}.png`), Buffer.from(s.data, 'base64'));
    console.log('shot', name, '—', await ev('window.__lit?.status'));
}

/** Screencast while `action` runs, then encode `name.webp`. Frames
 *  arrive on repaint with their own timestamps, so a quiet stretch
 *  becomes one long frame instead of many copies. */
async function record(name, action, { fps = 15, width = 960, quality = 60, speed = 1 } = {}) {
    const frames = [];
    const onMsg = (m) => {
        const msg = JSON.parse(m.data);
        if (msg.method !== 'Page.screencastFrame') return;
        frames.push({ data: msg.params.data, t: msg.params.metadata.timestamp });
        driver.send('Page.screencastFrameAck', { sessionId: msg.params.sessionId }).catch(() => {});
    };
    driver.ws.addEventListener('message', onMsg);
    await driver.send('Page.startScreencast', { format: 'jpeg', quality: 90, everyNthFrame: 1 });
    try {
        await action();
        await sleep(400);
    } finally {
        await driver.send('Page.stopScreencast').catch(() => {});
        driver.ws.removeEventListener('message', onMsg);
    }
    const dir = mkdtempSync(join(tmpdir(), `tour-${name}-`));
    const list = [];
    frames.forEach((f, i) => {
        const file = join(dir, `f${String(i).padStart(5, '0')}.jpg`);
        writeFileSync(file, Buffer.from(f.data, 'base64'));
        const dur = i + 1 < frames.length ? Math.max(0.01, frames[i + 1].t - f.t) : 1.5;
        list.push(`file '${file}'`, `duration ${dur.toFixed(3)}`);
    });
    // the concat demuxer ignores the last entry's duration unless repeated
    list.push(list[list.length - 2]);
    writeFileSync(join(dir, 'list.txt'), list.join('\n'));
    const out = join(OUT, `${name}.webp`);
    const r = spawnSync('ffmpeg', [
        '-y', '-loglevel', 'error', '-f', 'concat', '-safe', '0', '-i', join(dir, 'list.txt'),
        '-vf', `setpts=PTS/${speed},fps=${fps},scale=${width}:-2:flags=lanczos`,
        '-c:v', 'libwebp_anim', '-loop', '0', '-quality', String(quality),
        '-compression_level', '6', '-preset', 'picture', out,
    ]);
    // TOUR_SHEET=1: nine frames spread across the take, to eyeball it
    if (process.env.TOUR_SHEET)
        spawnSync('ffmpeg', [
            '-y', '-loglevel', 'error', '-f', 'concat', '-safe', '0', '-i', join(dir, 'list.txt'),
            '-vf', `fps=${(9 / Math.max(1, frames.at(-1).t - frames[0].t + 1.5)).toFixed(4)},scale=640:-2,tile=3x3`,
            '-frames:v', '1', join(OUT, `${name}-sheet.jpg`),
        ]);
    rmSync(dir, { recursive: true, force: true });
    if (r.status !== 0) throw new Error(`ffmpeg: ${r.stderr}`);
    console.log('rec', name, `${frames.length} frames →`, `${(statSync(out).size / 1024) | 0}KB`);
}

async function open(name) {
    console.log('open', name);
    // Generous: after the tiled run, the sample banks' write-back (base64
    // audio into the doc) can hold a page swap for ~30s.
    await driver.send('Runtime.evaluate', {
        expression: `__lit.openPage(${JSON.stringify(name)})`, awaitPromise: true,
    }, { timeout: 120000 });
    await driver.waitFor(`__lit.doc.name() === ${JSON.stringify(name)}`, { timeout: 20000 });
    await sleep(1200);
    // hubs start an ambient score; a scene wants a quiet page
    await ev('__lit.game.stop()');
}
/** Client coords of `needle` (+`off` chars) inside the code card holding it.
 *  CM only renders lines it believes are on screen; after a camera move
 *  that belief lags, so ask it to re-measure a few times before falling
 *  back to the height map (which knows the line, not the column). */
async function textAt(needle, off = 0) {
    return ev(`(async () => {
        const card = __lit.cards.find(c => c.text.includes(${JSON.stringify(needle)}));
        const view = __lit.cmView(card.id);
        const i = card.text.indexOf(${JSON.stringify(needle)}) + ${off};
        for (let k = 0; k < 10; k++) {
            const co = view.coordsAtPos(i);
            if (co) return { x: (co.left + co.right) / 2, y: (co.top + co.bottom) / 2 };
            view.requestMeasure();
            window.dispatchEvent(new Event('scroll'));
            await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
        }
        const b = view.lineBlockAt(i);
        const r = view.contentDOM.getBoundingClientRect();
        return { x: r.left + 40, y: view.documentTop + b.top + b.height / 2, approx: true };
    })()`);
}
/** Put client point `got` (measured at pan 0,0) at client `want`. */
async function aim(z, measure, want) {
    await ev(`__lit.setView(0, 0, ${z})`);
    await sleep(350);
    const got = await measure();
    await ev(`__lit.setView(${want.x - got.x}, ${want.y - got.y}, ${z})`);
    await sleep(500);
}
/** Plane point → client px (the canvas's own offset added). */
const planeAt = (x, y) => async () => {
    const [px, py] = await ev(`__lit.p2s(${x}, ${y})`);
    const r = await ev(`document.querySelector('canvas').getBoundingClientRect().toJSON()`);
    return { x: r.x + px, y: r.y + py };
};
/** Unfold every folded region in the page's code cards. */
async function unfoldAll() {
    for (let i = 0; i < 60; i++) {
        const n = await ev(`(() => {
            const ph = document.querySelector('.cm-foldPlaceholder');
            if (!ph) return 0;
            ph.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0 }));
            return 1;
        })()`);
        if (!n) break;
        await sleep(60);
    }
}
/** Press at `from`, glide through `[dx, ms]` waypoints (dx relative to
 *  `from`, ms to get there), release. */
async function glide(from, waypoints, { hold = 0 } = {}) {
    await driver.mouse('mouseMoved', from.x, from.y, { buttons: 0 });
    await sleep(120);
    await driver.mouse('mousePressed', from.x, from.y, { button: 'left', buttons: 1, clickCount: 1 });
    let x = from.x;
    for (const [dx, ms] of waypoints) {
        const to = from.x + dx;
        const steps = Math.max(1, Math.round(ms / 50));
        for (let i = 1; i <= steps; i++) {
            await driver.mouse('mouseMoved', x + ((to - x) * i) / steps, from.y, { button: 'left', buttons: 1 });
            await sleep(ms / steps);
        }
        x = to;
    }
    await sleep(hold);
    await driver.mouse('mouseReleased', x, from.y, { button: 'left', buttons: 0, clickCount: 1 });
}
// Real keydown/keyup through the app's own handler (it reads
// `e.target.closest`, so dispatch on an element, not window). Queued
// game events are edges only and never mark a key held.
const keyEv = (type, k) =>
    ev(`document.body.dispatchEvent(new KeyboardEvent('${type}', { key: ${JSON.stringify(k)}, bubbles: true }))`);
const key = (k) => keyEv('keydown', k);
const keyUp = (k) => keyEv('keyup', k);
async function hold(k, ms) {
    await key(k);
    await sleep(ms);
    await keyUp(k);
}
/** Click the running game at game coords (y grows down). */
async function clickGame(x, y) {
    const [cx, cy] = await ev(`__lit.game.g2s(${x}, ${y})`);
    await driver.click(cx, cy);
}
async function pickBrush(name) {
    await ev(`document.querySelector('[title^="pen —"]').click()`);
    await sleep(250);
    await ev(`[...document.querySelectorAll('[title=${JSON.stringify(name)}]')].at(-1).click()`);
    await sleep(250);
}
/** One ink stroke through client points, drawn at hand speed. */
async function ink(points) {
    await driver.stroke(points, { stepMs: 14 });
    await sleep(150);
}

try {
    await driver.send('Emulation.setDeviceMetricsOverride', {
        width: W, height: H, deviceScaleFactor: 1, mobile: false,
    });
    await driver.navigate(BASE);
    await driver.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    // Headless captures never draw the OS pointer, overlay a big one
    // that follows the real (CDP-dispatched) mouse, with a ring on press.
    await ev(`(() => {
        const cur = document.createElement('div');
        cur.innerHTML = '<svg width="34" height="34" viewBox="0 0 24 24"><path d="M3 2 L3 19 L8 14.5 L11.5 22 L14.5 20.6 L11 13.3 L17.5 13.3 Z" fill="#111" stroke="#fff" stroke-width="1.6" stroke-linejoin="round"/></svg>';
        cur.style.cssText = 'position:fixed;left:0;top:0;z-index:2147483647;pointer-events:none;display:none;filter:drop-shadow(0 2px 3px rgba(0,0,0,.35))';
        const ring = document.createElement('div');
        ring.style.cssText = 'position:fixed;z-index:2147483646;pointer-events:none;width:44px;height:44px;margin:-22px 0 0 -22px;border-radius:50%;border:3px solid #f59e0b;opacity:0;transition:opacity .35s, transform .35s;transform:scale(.4)';
        document.body.append(ring, cur);
        const at = (e) => {
            // only real (CDP) input, synthetic events carry no position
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
    })()`);
    await sleep(2500);

    if (scene('tiles')) {
        await open('games');
        // the hub's ambient score counts as a running game, the button
        // reads ■ (stop) until it's quiet
        await ev('__lit.game.stop()');
        await sleep(300);
        await ev(`document.querySelector('.playwrap .tb').click()`);
        await driver.waitFor(`document.querySelector('.playmenu')`, { timeout: 8000 });
        await driver.key('Enter');
        await driver.waitFor('__lit.game.tiles().length >= 5 && __lit.game.frames() > 60', {
            timeout: 30000, label: 'tiled',
        });
        await ev('__lit.game.fullscreen()');
        await sleep(800);
        await record('tiles', () => sleep(6000), { width: 1000 });
        await ev('__lit.game.stop()');
    }
    // before `scrub`, which leaves pong's PADDLE_H dragged away from 110
    // ␣ → "code style": pong's code flips between braces and the
    // Python-style view, and back, the page never changes underneath
    if (scene('codestyle')) {
        await open('pong');
        await ev(`__lit.mode = 'edit'`);
        await sleep(1500); // cards fold on first mount; let that land
        // CM only renders on-screen lines, so unfold where we'll look:
        // frame, open what's visible, re-frame on the opened text
        await aim(0.9, () => textAt('fn tick('), { x: 110, y: 70 });
        await unfoldAll();
        await aim(0.9, () => textAt('fn tick('), { x: 110, y: 70 });
        await unfoldAll();
        await ev(`__lit.mode = 'draw'; document.activeElement?.blur?.()`);
        const flip = async () => {
            await driver.key(' ');
            await sleep(500);
            for (const ch of 'code style') {
                await driver.type(ch);
                await sleep(45);
            }
            await sleep(500);
            await driver.key('Enter');
        };
        await record('codestyle', async () => {
            await sleep(1500);
            await flip();
            await sleep(3200);
            await flip();
            await sleep(2200);
        }, { width: 1000 });
        await ev(`__lit.mode = 'draw'`);
    }
    if (scene('menu')) {
        await open('pong');
        await ev(`__lit.mode = 'draw'`);
        await aim(0.7, planeAt(0, 0), { x: 40, y: 20 });
        await driver.key(' ');
        await sleep(600);
        await shot('menu');
        await driver.key('Escape');
    }
    if (scene('mel')) {
        await open('mel-photo');
        await sleep(1500);
        await aim(0.6, planeAt(0, 0), { x: 40, y: 20 });
        await shot('mel');
    }
    if (scene('arcade-code')) {
        await open('arcade');
        await ev(`__lit.mode = 'edit'`);
        await unfoldAll();
        await aim(0.9, () => textAt('// ── policy'), { x: 110, y: 80 });
        await shot('arcade-code');
    }
    if (scene('arcade')) {
        await open('arcade');
        await ev('__lit.game.start()');
        await driver.waitFor('__lit.game.frames() > 30', { timeout: 10000 });
        await ev('__lit.game.fullscreen()');
        await sleep(600);
        await record('arcade', async () => {
            // An autopilot steers the catch basket under each drop (reading the
            // game's own draw calls), so the take shows the whole chain:
            // keys pile up, pong's paddle grows, the vault opens.
            await ev(`(() => {
                let held = null;
                const press = (k) => {
                    if (held === k) return;
                    if (held) document.body.dispatchEvent(new KeyboardEvent('keyup', { key: held, bubbles: true }));
                    if (k) document.body.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true }));
                    held = k;
                };
                window.__auto = setInterval(() => {
                    const ps = __lit.game.rep()?.prims ?? [];
                    const drop = ps.find((p) => p.kind === 'ellipse' && p.w === 20 && p.x < 360);
                    const basket = ps.find((p) => p.kind === 'rect' && p.w === 80 && p.h === 14);
                    if (!basket) return;
                    const want = drop ? drop.x + 10 : 205, have = basket.x + 40;
                    press(want > have + 8 ? 'ArrowRight' : want < have - 8 ? 'ArrowLeft' : null);
                }, 30);
                window.__autoStop = () => { clearInterval(window.__auto); press(null); };
            })()`);
            await driver.waitFor(
                `__lit.game.rep()?.prims.some((p) => p.kind === 'text' && /keys found in catch: [2-9]/.test(p.text))`,
                { timeout: 60000, label: 'two keys' },
            );
            await ev('window.__autoStop()');
            await sleep(600);
            await hold('ArrowRight', 1500);   // the vault walker reaches the open door
            await sleep(2000);
        }, { speed: 1.6 });
        await ev('__lit.game.stop()');
    }
    // Code and the art it draws in one take: frame the ship (top right
    // of the page) and live_ship's points together, open just those
    // folds (placeholders exist only for on-screen lines, and open on
    // pointerdown), then scrub one wing coordinate. Numbers scrub in
    // proportion to their size, a few px moves 1165 by a lot.
    if (scene('sprites')) {
        await open('asteroids');
        await ev(`__lit.mode = 'edit'`);
        await sleep(1500); // cards fold on first mount, let that land first
        await aim(0.62, planeAt(1150, 274), { x: 1150, y: 90 });
        await ev(`(async () => {
            const openIn = async (re) => {
                for (let k = 0; k < 6; k++) {
                    const ph = [...document.querySelectorAll('.cm-line')]
                        .filter((l) => re.test(l.textContent))
                        .map((l) => l.querySelector('.cm-foldPlaceholder'))
                        .find(Boolean);
                    if (!ph) return;
                    ph.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0 }));
                    await new Promise((r) => setTimeout(r, 120));
                }
            };
            // (inside a template literal: escapes doubled to survive it)
            await openIn(/fn live_ship/);
            await openIn(/^\\s*\\[\\s*$|^\\s*\\[…\\]/);
            await openIn(/^\\s*Path \\{/);
        })()`);
        const wing = await textAt('[1165.0, 320.0]', 3);
        await record('sprites', async () => {
            await driver.mouse('mouseMoved', wing.x - 60, wing.y + 40, { buttons: 0 });
            await sleep(700);
            await driver.mouse('mouseMoved', wing.x, wing.y, { buttons: 0 });
            await sleep(500);
            await glide(wing, [[14, 1600], [14, 800], [-8, 1600], [-8, 700], [0, 900]]);
            await sleep(1200);
        }, { width: 1000 });
    }
    if (scene('dodge') || scene('drawing')) {
        const tour = readFileSync(join(web, '../../docs/tour.memex'), 'utf8');
        const progs = tour.split('```mimas\n').slice(1).map((b) => b.split('\n```')[0]);
        await open('dodge');
        await ev(`(() => {
            const card = __lit.doc.cards().find((c) => c.kind === 'code');
            __lit.doc.spliceCard(card.id, 0, card.text.length, ${JSON.stringify(progs.at(-1))});
            __lit.doc.dirty();
            __lit.syncCards();
        })()`);
        await sleep(800);
        await ev(`__lit.mode = 'edit'`);
        await unfoldAll();
        await ev(`document.querySelector('[aria-label="run checks"]')?.click()`);
        await sleep(800);
        await aim(0.8, planeAt(0, 0), { x: 20, y: -20 });
    }
    if (scene('dodge')) {
        await ev('__lit.game.start()');
        await driver.waitFor('__lit.game.frames() > 30', { timeout: 10000 });
        await record('dodge', async () => {
            for (const [k, ms] of [['ArrowRight', 500], ['ArrowLeft', 900], ['ArrowRight', 700], ['ArrowLeft', 400], ['ArrowRight', 900]]) {
                await hold(k, ms);
                await sleep(500);
            }
            await sleep(1000);
        });
        await ev('__lit.game.stop()');
    }
    if (scene('drawing')) {
        await ev(`__lit.mode = 'draw'; __lit.tool = 'draw'`);
        await sleep(400);
        const c = await textAt('const FALL');
        const g = await textAt('fn overlap', 3);
        await record('drawing', async () => {
            // circle a constant with the ink pen, arrow to a note
            await pickBrush('Ink Pen');
            const circle = Array.from({ length: 40 }, (_, i) => {
                const a = (i / 39) * Math.PI * 2.15;
                return [c.x + 40 + Math.cos(a) * 110, c.y + Math.sin(a) * 22];
            });
            await ink(circle);
            await ink([[c.x + 160, c.y], [c.x + 330, c.y - 60], [c.x + 470, c.y - 70]]);
            // cross-hatch a box beside `overlap`
            await pickBrush('Crosshatch');
            for (let i = 0; i < 4; i++)
                await ink([[g.x + 560, g.y - 30 + i * 22], [g.x + 760, g.y - 30 + i * 22 + 6]]);
            // halftone a shadow under it
            await pickBrush('Halftone');
            await ink([[g.x + 560, g.y + 70], [g.x + 660, g.y + 84], [g.x + 780, g.y + 70]]);
            await pickBrush('Ink Pen');
            await sleep(1200);
        });
        await shot('panel', { x: W - 205, y: 0, width: 205, height: 640 });
    }
    if (scene('scrub')) {
        await open('pong');
        await unfoldAll();
        await ev(`__lit.mode = 'edit'`);
        await sleep(300);
        await aim(0.95, () => textAt('const PADDLE_H'), { x: 120, y: 330 });
        await ev('__lit.game.playTape()');
        await driver.waitFor('__lit.game.frames() > 600', { timeout: 90000, label: 'tape 10s in' });
        const at = await textAt('PADDLE_H = 110.0', 'PADDLE_H = '.length + 2);
        await record('scrub', async () => {
            await sleep(1500);
            await glide(at, [[160, 2400], [160, 1400], [-50, 2400], [-50, 1400], [0, 1000]]);
            await sleep(1500);
        });
        // the take is only worth keeping if the drag actually scrubbed
        console.log('  PADDLE_H after:', await ev(`__lit.cards.find((c) => c.text.includes('const PADDLE_H')).text.match(/PADDLE_H = [0-9.]+/)[0]`));
        await ev('__lit.game.stop()');
    }
    const errs = (driver.consoleErrors ?? []).filter((e) => !/favicon/i.test(e));
    if (errs.length) console.log('CONSOLE ERRORS:', errs.slice(0, 5));
} finally {
    await driver.close();
    closeVite();
}
