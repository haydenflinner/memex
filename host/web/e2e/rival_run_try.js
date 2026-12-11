// Rival Run's core (🏁/rival-run/core): the page opens, the race starts,
// holding the throttle drives the car up to speed, and the frame stays
// inside budget while the road streams past. Prints the stage timings so
// the load-time piece has a baseline.
//
//     node e2e/rival_run_try.js
// r[verify app.rival.frame]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { readFileSync } from 'node:fs';

const SRC = readFileSync(new URL('../games/rival-run.lina', import.meta.url), 'utf8');

const { base: BASE, close } = await serve();
const d = await Driver.launch();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const key = (type, k, vk, nvk) =>
    d.send('Input.dispatchKeyEvent', { type, key: k, code: k, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: nvk });

try {
    const tc0 = Date.now();
    await d.boot(BASE);
    const t0 = Date.now();
    // the shipped source on a scratch page, as game_try does
    await d.openPage('rival-run-e2e');
    await d.eval(`(() => { for (const c of [...__lit.doc.cards()]) __lit.doc.deleteCard(c.id);
        __lit.doc.addCard(48, 140, 1050, 'code', ${JSON.stringify(SRC)}); __lit.doc.dirty(); })()`, true);
    await d.eval('__lit.game.start()', true);
    await d.waitFor(`__lit.game.on() && __lit.game.frames() > 2`, { timeout: 30000, label: 'race running' });
    const firstFrame = Date.now() - t0;
    const coldFrame = Date.now() - tc0;
    console.log(`  note: page open to first race frames: ${firstFrame} ms (cold ${coldFrame} ms)`);
    check('the race starts', true);
    // r[verify app.rival.rebind]
    // rebindable keys: the first run writes its bindings into the page's
    // `keys` save card, where the reader edits them
    await sleep(300);
    const keyCard = await d.eval(`[...__lit.doc.cards()].map((c) => c.text ?? '').find((t) => t.includes('up=arrowup,w')) ?? null`, true);
    check('the keys card is on the page to rebind', !!keyCard, String(keyCard));
    // r[verify app.rival.first-frame]
    // the load-time bars: 5 s from a cold boot, 2 s once the page is warm
    check('first drivable frame within 5 s cold', coldFrame < 5000, `${coldFrame} ms`);
    check('first drivable frame within 2 s of the page appearing', firstFrame < 2000, `${firstFrame} ms`);

    await d.eval('__lit.perfReset()', true);
    // RR_SHOT_REST=<file.png> keeps a frame at rest, the still half of
    // the cameras-speed screenshot pair. The canvas presents a beat
    // behind the sim counter, so let the first road frame reach the
    // screen before shooting.
    await sleep(500);
    const shot = async (file) => {
        const { writeFileSync } = await import('node:fs');
        const png = await d.send('Page.captureScreenshot', { format: 'png' });
        writeFileSync(file, Buffer.from(png.data, 'base64'));
    };
    if (process.env.RR_SHOT_REST) await shot(process.env.RR_SHOT_REST);
    // hold the throttle so the road streams past at speed while timed;
    // the page's own checks pin the physics
    const f0 = await d.eval('__lit.game.frames()', true);
    // r[verify app.rival.sound]
    // autoplay rules: the race makes no sound until the first input
    const sfxSeen = async () => (await d.eval('__lit.game.log()', true)).some((l) => l.startsWith('♪ sfx'));
    check('no sound before the first input', !(await sfxSeen()));
    await key('rawKeyDown', 'ArrowUp', 38, 126);
    // the mix, measured: the loudest sample leaving the master gain over
    // the rest of six seconds of throttle (the analyser hook reads 2048 samples a call)
    // The first sound wires the app's audio bus, and that rewiring drops
    // every tap on the master gain, so tap only once the engine runs.
    await sleep(400);
    let peak = 0;
    let rms = 0;
    let actx = '?';
    const tSnd = Date.now();
    while (Date.now() - tSnd < 5600) {
        const l = await d.eval('__lit.game.listen()', true);
        peak = Math.max(peak, l.peak ?? 0);
        rms = Math.max(rms, l.rms ?? 0);
        actx = l.ctx;
        await sleep(40);
    }
    console.log(`  note: mix peak ${peak.toFixed(3)}, loudest rms ${rms.toFixed(3)}, audio ${actx}`);
    check('the engine sounds once the throttle is down', await sfxSeen());
    check('the mix never clips (peak under 1)', peak < 1, `peak ${peak}`);
    // r[verify app.rival.speed]
    // RR_SHOT=<file.png> keeps a frame at speed — speed lines, dense
    // roadside and the wide fov are all visible in it
    if (process.env.RR_SHOT) await shot(process.env.RR_SHOT);
    await key('keyUp', 'ArrowUp', 38, 126);
    const f1 = await d.eval('__lit.game.frames()', true);
    check('the race keeps stepping while driven', f1 - f0 > 100, `${f1 - f0} frames in 6 s`);

    const perf = await d.eval('__lit.perf()', true);
    console.log(`  note: perf ${JSON.stringify(perf)}`);
    const sim = perf.sim?.avg ?? 99;
    const draw = perf.draw?.avg ?? 99;
    check('a race frame runs its code in under 8 ms (desktop)', sim < 8, `sim ${sim} ms, draw ${draw} ms`);

    // r[verify app.rival.upgrades]
    // the garage between races: p leaves the race for it, its five upgrade
    // rows and the race row draw, and enter on the race row starts a race
    // a tick with no new frame leaves the report empty, so poll a moment
    const texts = async () => {
        for (let i = 0; i < 20; i++) {
            const rep = await d.eval('__lit.game.rep()', true);
            if (rep?.prims) return rep.prims.map((q) => q.text).filter(Boolean);
            await sleep(50);
        }
        return [];
    };
    await key('rawKeyDown', 'p', 80, 35);
    await key('keyUp', 'p', 80, 35);
    await sleep(400);
    // RR_SHOT_GARAGE=<file.png> keeps the garage screen
    if (process.env.RR_SHOT_GARAGE) await shot(process.env.RR_SHOT_GARAGE);
    const gt = await texts();
    check('p opens the garage with its five lines', gt.includes('Garage')
        && ['Engine', 'Turbo', 'Tyres', 'Nitro', 'Brakes'].every((n) => gt.includes(n)), gt.slice(0, 12).join(' | '));
    await key('rawKeyDown', 'Enter', 13, 36);
    await key('keyUp', 'Enter', 13, 36);
    await sleep(600);
    const rt = await texts();
    check('enter on the race row starts the next race', !rt.includes('Garage') && rt.some((t) => /km\/h$/.test(t)),
        rt.slice(0, 8).join(' | '));

    // ——— load-time, phone half: the 60 fps bar and real touch ———
    // r[verify app.rival.controls]
    // a phone viewport (390×844, mobile traits) as phone_games_try does,
    // then the race restarts on it and real touch events do the driving.
    await d.send('Emulation.setDeviceMetricsOverride', {
        width: 390, height: 844, deviceScaleFactor: 2, mobile: true,
    });
    await d.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
    await d.eval('__lit.game.stop()', true);
    const tp0 = Date.now();
    await d.eval('__lit.game.start()', true);
    await d.waitFor(`__lit.game.on() && __lit.game.frames() > 2`, { timeout: 30000, label: 'phone race running' });
    console.log(`  note: phone restart to first race frames: ${Date.now() - tp0} ms`);

    // fullscreen so the stage sits over the sheet for real touches
    if (!(await d.eval('__lit.game.fs()', true))) await d.eval('__lit.game.fullscreen()', true);
    await sleep(400);

    const touch = (type, pts) => d.send('Input.dispatchTouchEvent', { type, touchPoints: pts });
    // the stage's own canvas rect — letterboxed inside the phone screen
    const rect = await d.eval(`(() => {
        const cv = document.querySelector('#littlejs-root canvas');
        if (!cv) return null;
        const r = cv.getBoundingClientRect();
        return { x: r.x, y: r.y, width: r.width, height: r.height };
    })()`, true);
    // reads through the last report's prims: the HUD speed and the car
    // body rect, which leans with the steering
    const kmh = async () => {
        const rep = await d.eval('__lit.game.rep()', true);
        const p = rep?.prims?.find((q) => /km\/h$/.test(q.text ?? ''));
        return p ? parseInt(p.text, 10) : null;
    };
    const carX = async () => {
        const rep = await d.eval('__lit.game.rep()', true);
        // prims carry fill as [r,g,b,a]; the car body is #e9a321
        const p = rep?.prims?.find((q) => q.fill?.[0] === 233 && q.fill?.[1] === 163 && q.fill?.[2] === 33);
        return p ? (p.x ?? p.points?.[0]?.[0] ?? null) : null;
    };
    const topAt = async (x, y) => d.eval(
        `(() => { const e = document.elementFromPoint(${x}, ${y});
            return e ? e.tagName + '.' + (e.className?.baseVal ?? e.className ?? '') : 'none'; })()`, true);
    console.log(`  note: left-third touch point topmost = ${await topAt(rect.x + rect.width / 6, rect.y + rect.height / 2)}`);

    // a finger on the left third: throttle on, steering left. The lean
    // shows in the body rect's x at once (it saturates, so compare
    // against the pre-touch straight line, not a later sample)
    const L = { x: rect.x + rect.width / 6, y: rect.y + rect.height / 2, id: 1 };
    await d.eval('__lit.perfReset()', true);
    const pf0 = await d.eval('__lit.game.frames()', true);
    const x0 = await carX();
    await touch('touchStart', [L]);
    await sleep(1500);
    const x1 = await carX();
    check('the same touch steers left', x0 !== null && x1 !== null && x1 < x0 - 5, `car body x ${x0} -> ${x1}`);
    await sleep(1500);
    const v1 = await kmh();
    check('a touch on the left third drives the car', v1 !== null && v1 > 30, `kmh ${v1}`);
    // slide to the brake zone: the bottom middle third
    await touch('touchMove', [{ x: rect.x + rect.width / 2, y: rect.y + rect.height * 0.85, id: 1 }]);
    await sleep(2500);
    const v2 = await kmh();
    check('the bottom-middle zone brakes', v2 !== null && v1 !== null && v2 < v1, `${v1} -> ${v2} km/h`);
    await touch('touchEnd', []);

    const pf1 = await d.eval('__lit.game.frames()', true);
    const phonePerf = await d.eval('__lit.perf()', true);
    const wall = pf1 - pf0;
    console.log(`  note: phone frames ${wall} over the touch drive, perf ${JSON.stringify(phonePerf.gap)}`);
    check('the frame bar holds 60 fps on the phone', wall >= 280 && (phonePerf.gap?.avg ?? 99) < 18.5,
        `${wall} frames, gap avg ${phonePerf.gap?.avg} ms`);
    const psim = phonePerf.sim?.avg ?? 99;
    check('a race frame stays under 8 ms on the phone', psim < 8, `sim ${psim} ms`);
} catch (e) {
    check('run', false, e?.stack ?? String(e));
} finally {
    await d.close();
    await close();
}
console.log(ok ? 'rival_run: all ok' : 'rival_run: FAILED');
process.exit(ok ? 0 : 1);
