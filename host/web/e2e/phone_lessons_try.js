// Phone lessons, taps only: at a real phone viewport the dsa kit draws
// its tile bar — ‹ › auto case ↺ plus the page's aux tile — and drive()
// answers the taps like the keys. On dsa/dsa-sort: › steps, ‹ steps
// back, case cycles inputs, algo cycles the sort, ↺ resets, auto plays
// on its own. A desktop run right after still steps on → alone and
// draws no tiles.
//
//   node e2e/phone_lessons_try.js
//
// LIT_SHOTS=<dir> keeps the screenshots (tmpdir otherwise).
// r[verify shelf.phone.lessons]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { mkdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const { base: BASE, close: closeVite } = await serve();
const SHOTS = process.env.LIT_SHOTS ?? join(tmpdir(), 'phone-lessons');
mkdirSync(SHOTS, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ok = true;
const check = (n, c, det = '') => {
    console.log(`  ${c ? 'ok' : 'FAIL'} ${n}${c ? '' : ` — ${det}`}`);
    if (!c) ok = false;
};

// Field coords (the space game::to_world hands events) → client px
// through the app's own map.
const tap = async (d, fx, fy, label) => {
    const pt = await d.eval(`__lit.game.g2s(${fx},${fy})`, true);
    if (!pt) throw new Error(`tap ${label}: no game canvas for g2s`);
    await d.fingerTap(pt[0], pt[1], 1);
};
// Every text prim the game drew last frame: {t, x, y} field coords.
const texts = async (d) =>
    (await d.eval(
        `(__lit.game.rep()?.prims ?? []).filter((p) => p.kind === 'text').map((p) => ({ t: p.text, x: p.x, y: p.y }))`,
        true,
    )) ?? [];
const tapText = async (d, want, label) => {
    const p = (await texts(d)).find((t) => t.t === want);
    if (!p) throw new Error(`tap ${label}: no text '${want}' drawn — have ${JSON.stringify((await texts(d)).map((t) => t.t))}`);
    await tap(d, p.x, p.y, label);
};
// The chrome's step counter reads "i+1 / n".
const counter = async (d) =>
    (await texts(d)).map((t) => t.t).find((t) => /^\d+ \/ \d+$/.test(t)) ?? '';
const title = async (d) =>
    (await texts(d)).map((t) => t.t).find((t) => /dsa-sort/.test(t)) ?? '';
const frames = async (d, n) => {
    const f0 = await d.eval('__lit.game.frames()');
    await d.waitFor(`!__lit.game.on() || __lit.game.frames() >= ${f0 + n}`, { timeout: 5000, label: `${n} frames` });
};
const shot = async (d, name) => {
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    const out = join(SHOTS, `${name}.png`);
    writeFileSync(out, Buffer.from(s.data, 'base64'));
    console.log(`    shot: ${out}`);
};
const play = async (d, what) => {
    await d.waitFor(`__lit.game.on()`, { timeout: 40000, label: `${what}: session` });
    if (!(await d.eval(`__lit.game.fs()`))) await d.eval(`__lit.game.fullscreen()`, true);
    await frames(d, 6);
};

const d = await Driver.launch({ headless: true });
try {
    // ---- phone leg: 390×844, touch, mobile traits --------------------
    await d.send('Emulation.setDeviceMetricsOverride', {
        width: 390, height: 844, deviceScaleFactor: 2, mobile: true,
    });
    await d.send('Emulation.setTouchEmulationEnabled', { enabled: true }).catch(() => {});
    await d.boot(`${BASE}?desk`);
    await sleep(2000);
    check('phone viewport reads as mobile', (await d.eval('__lit.mobile')) === true);
    await d.openPage('dsa/dsa-sort', { listed: true });
    // The phone column starts a game only from ▶ play (a251a056), and a
    // start wants a trusted gesture: a real CDP touch on the button.
    await d.waitForEl('.mobplay', { visible: true, timeout: 20000 });
    const mp = await d.eval(`(() => { const r = document.querySelector('.mobplay').getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
    await d.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: mp[0], y: mp[1], id: 1, radiusX: 4, radiusY: 4, force: 1 }] });
    await sleep(60);
    await d.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    await play(d, 'dsa-sort');
    await shot(d, 'phone-sort-up');

    // The bar must be drawn: five shared tiles plus this page's aux.
    const tiles = (await texts(d)).map((t) => t.t);
    check(
        'phone bar: ‹ › auto case ↺ + algo tile drawn',
        ['‹', '›', 'auto', 'case', '↺', 'algo'].every((t) => tiles.includes(t)),
        JSON.stringify(tiles),
    );

    // › steps forward, ‹ steps back — taps only.
    const c0 = await counter(d);
    await tapText(d, '›', 'next');
    await frames(d, 3);
    const c1 = await counter(d);
    check('tap › steps forward', c1 !== c0 && /^2 \//.test(c1), `counter ${c0} → ${c1}`);
    await tapText(d, '‹', 'prev');
    await frames(d, 3);
    check('tap ‹ steps back', /^1 \//.test(await counter(d)), `counter: ${await counter(d)}`);

    // case cycles the input list and lands back on step 1.
    const case0 = (await texts(d)).map((t) => t.t);
    await tapText(d, '›', 'next for case test');
    await frames(d, 3);
    await tapText(d, 'case', 'case');
    await frames(d, 3);
    const case1 = (await texts(d)).map((t) => t.t);
    check('tap case changes the input', case0.join('|') !== case1.join('|'), 'no text change');
    check('tap case lands on step 1', /^1 \//.test(await counter(d)), `counter: ${await counter(d)}`);

    // algo cycles the algorithm — the title's sort name must change.
    const t0 = await title(d);
    await tapText(d, 'algo', 'algo');
    await frames(d, 3);
    const t1 = await title(d);
    check('tap algo cycles the sort', t0 !== '' && t1 !== t0, `title ${t0} → ${t1}`);
    await shot(d, 'phone-sort-algo');

    // ↺ restores step 1 from anywhere.
    await tapText(d, '›', 'next before reset');
    await frames(d, 3);
    await tapText(d, '↺', 'reset');
    await frames(d, 3);
    check('tap ↺ resets to step 1', /^1 \//.test(await counter(d)), `counter: ${await counter(d)}`);

    // auto runs on its own clock: two frames' worth of steps, no taps.
    await tapText(d, 'auto', 'auto on');
    await frames(d, 100);
    const autoC = await counter(d);
    check('tap auto plays by itself', /^[2-9]\d* \//.test(autoC), `counter after 100 frames: ${autoC}`);
    await tapText(d, 'auto', 'auto off');

    // No sideways scroll at the phone width.
    check(
        'no sideways scroll at 390 CSS px',
        (await d.eval('document.documentElement.scrollWidth <= window.innerWidth + 1')) === true,
        `scrollWidth ${await d.eval('document.documentElement.scrollWidth')} vs innerWidth ${await d.eval('window.innerWidth')}`,
    );

    // ---- desktop leg: 1280×800, keyboard, no tiles --------------------
    await d.send('Emulation.setDeviceMetricsOverride', {
        width: 1280, height: 800, deviceScaleFactor: 1, mobile: false,
    });
    await d.send('Emulation.setTouchEmulationEnabled', { enabled: false }).catch(() => {});
    await d.boot(`${BASE}?desk`);
    await sleep(2000);
    await d.openPage('dsa/dsa-sort', { listed: true });
    await play(d, 'dsa-sort desktop');
    const deskTiles = (await texts(d)).map((t) => t.t);
    check(
        'desktop draws the key legend, not the tile bar',
        !deskTiles.includes('auto') && deskTiles.some((t) => /step/.test(t)),
        JSON.stringify(deskTiles.slice(-10)),
    );
    const dc0 = await counter(d);
    await d.key('ArrowRight');
    await frames(d, 3);
    check('desktop → still steps', (await counter(d)) !== dc0, `counter ${dc0} → ${await counter(d)}`);
    await shot(d, 'desktop-sort');
} finally {
    await closeVite();
    await d.close();
}
console.log(ok ? 'PHONE LESSONS ok' : 'PHONE LESSONS FAILED');
process.exit(ok ? 0 : 1);
