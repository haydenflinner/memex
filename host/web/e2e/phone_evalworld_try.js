// Phone eval-world, tap-only: at a real phone viewport the stage runs
// the phone layer — a place opens from the places pad, its lesson runs
// to the last step on ▶ alone, a spawned ball proves the ⟲ reset, and
// a desktop run right after still steps on → alone.
//
//   node e2e/phone_evalworld_try.js
//
// LIT_SHOTS=<dir> keeps the screenshots (tmpdir otherwise).
// r[verify evalworld.phone.steps]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { mkdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const { base: BASE, close: closeVite } = await serve();
const SHOTS = process.env.LIT_SHOTS ?? join(tmpdir(), 'phone-evalworld');
mkdirSync(SHOTS, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ok = true;
const check = (n, c, det = '') => {
    console.log(`  ${c ? 'ok' : 'FAIL'} ${n}${c ? '' : ` — ${det}`}`);
    if (!c) ok = false;
};

// Field coords (the space game::to_world hands events, 40..1080 ×
// 40..760, y grows down) → client px through the app's own map.
const tap = async (d, fx, fy, label) => {
    const pt = await d.eval(`__lit.game.g2s(${fx},${fy})`, true);
    if (!pt) throw new Error(`tap ${label}: no game canvas for g2s`);
    await d.fingerTap(pt[0], pt[1], 1);
};
// A HUD text prim's (x, y) sits inside its button — pad rows move, the
// label's spot is always the button's. `transform` marks a world text
// (drawn under the camera); the pads and the bar carry none.
const hudTexts = async (d) =>
    (await d.eval(
        `(__lit.game.rep()?.prims ?? []).filter((p) => p.kind === 'text' && !p.transform).map((p) => ({ t: p.text, x: p.x, y: p.y }))`,
        true,
    )) ?? [];
const tapText = async (d, want, label) => {
    const p = (await hudTexts(d)).find((t) => t.t === want);
    if (!p) throw new Error(`tap ${label}: no HUD text '${want}' drawn — have ${JSON.stringify((await hudTexts(d)).map((t) => t.t))}`);
    await tap(d, p.x, p.y, label);
};
// Every text the game drew last frame, HUD and world alike.
const texts = async (d) =>
    (await d.eval(`(__lit.game.rep()?.prims ?? []).filter((p) => p.kind === 'text').map((p) => p.text)`, true)) ?? [];
const said = async (d) => (await texts(d)).find((t) => /^\d+ of \d+/.test(t)) ?? '';
const lessonUp = `(() => { const ts = (__lit.game.rep()?.prims ?? []).filter((p) => p.kind === 'text').map((p) => p.text);` +
    ` return ts.find((t) => /^1 of \\d+/.test(t)) ?? false; })()`;
// Let the game step n more frames (input lands on a frame; a stopped
// game passes at once, which the nav wait after it catches).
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
// On a desktop a `use game` page starts its session on open. The phone
// column starts one only from ▶ play (a251a056), and a start wants a
// trusted gesture: a real CDP touch on the button. A page reached by a
// game::link keeps the session, so the button is tapped only when it
// shows and no game runs. The phone's stage is the fullscreen one.
const play = async (d, what) => {
    // Right after a door the last page's session can still be on for a
    // moment; it stops when the new page asks for host powers. Wait until
    // either ▶ shows with no game, or a session runs for this page.
    await d.waitFor(
        `(!!document.querySelector('.mobplay') && !__lit.game.on()) || (__lit.game.on() && (__lit.game.tiles()[0]?.name ?? '') === __lit.doc.name())`,
        { timeout: 20000, label: `${what}: play or session` },
    );
    if (await d.eval(`!!__lit.mobile && !__lit.game.on()`)) {
        await d.waitForEl('.mobplay', { visible: true, timeout: 20000 });
        // A touch has no hit-test guard (clickEl has one): wait until ▶ is
        // what the point hits. Right after a door the last stage can still
        // cover it, and the tap went to the stage.
        await d.waitFor(
            `(() => { const r = document.querySelector('.mobplay')?.getBoundingClientRect(); return !!r && !!document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)?.closest('.mobplay'); })()`,
            { timeout: 10000, label: `${what}: ▶ on top` },
        );
        const mp = await d.eval(`(() => { const r = document.querySelector('.mobplay').getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
        await d.fingerTap(mp[0], mp[1], 1);
        // Since 77debba7d a page that wants host powers asks first: the
        // eval world does, so ▶ opens the host-powers sheet and the
        // session starts only from its go button, pressed for real.
        const asked = await d.waitForEl('.hostaskgo', { visible: true, timeout: 20000 }).then(() => true, () => false);
        if (!asked) console.log(`    [diag] ${what}: no host ask after ▶ — status ${JSON.stringify(await d.eval('__lit.status'))}, on ${await d.eval('__lit.game.on()')}, mobplay ${await d.eval(`!!document.querySelector('.mobplay')`)}`);
        if (asked) {
            const go = await d.eval(`(() => { const r = document.querySelector('.hostaskgo').getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
            await d.fingerTap(go[0], go[1], 1);
        }
    }
    await d.waitFor(`__lit.game.on()`, { timeout: 40000, label: `${what}: session` }).catch(async (e) => {
        console.log(`    [diag] ${what}: no session — status ${JSON.stringify(await d.eval('__lit.status'))}, page ${await d.eval('__lit.doc.name()')}, mobplay ${await d.eval(`!!document.querySelector('.mobplay')`)}, ask ${await d.eval(`!!document.querySelector('.hostaskgo')`)}`);
        await shot(d, `diag-${what}`);
        throw e;
    });
    // The phone's ▶ carries the display to fullscreen itself, a moment
    // after the session is up (gamestart.ts mobilePlay). fullscreen()
    // toggles: called in that moment it turned the stage off again, and
    // the taps below landed on the page column. Wait for it first.
    if (!(await d.holds(`__lit.game.fs()`, { timeout: 5000 }))) await d.eval(`__lit.game.fullscreen()`, true);
    await frames(d, 6);
};

// HUD field coords (phone-kit): bar buttons i at 88+78i..+68 × 48..116
// (HUD_TOP 48, HUD_B 68), the step buttons right-anchored on the same
// row (n2d-kit's step_box: ▶ at 916..984).
const BAR = (i) => [88 + 78 * i + 34, 82];
const STEP_NEXT = [950, 82];

// Run one place to its end, then reset it. A '5' spawned from the
// words pad is the reset's tell — no shipped place shows a bare 5.
const runPlace = async (d, page, name, tag) => {
    await d.waitFor(`(__lit.doc?.name?.() ?? '').endsWith(${JSON.stringify(page)})`, {
        timeout: 20000,
        label: `${name} open`,
    });
    await play(d, name);
    await d.waitFor(lessonUp, { timeout: 20000, label: `${name}: lesson up` });
    // ▶ until the said-line reads last-of-total — the lesson's end.
    let s = '';
    let total = 0;
    for (let i = 0; i < 12; i++) {
        s = await said(d);
        const m = /^(\d+) of (\d+)/.exec(s);
        if (m) {
            total = Number(m[2]);
            if (Number(m[1]) === total) break;
        }
        await tap(d, ...STEP_NEXT, `${name} ▶`);
        await frames(d, 3);
    }
    s = await said(d);
    check(`${name}: lesson ran to its end on ▶ alone`, total > 0 && new RegExp(`^${total} of ${total}`).test(s), `said: ${s}`);
    await shot(d, `${tag}-end`);
    // The words pad spawns a 5 mid-stage; ⟲ must make it gone.
    await tap(d, ...BAR(0), `${name} +`);
    await frames(d, 3);
    await tapText(d, '5', `${name} word 5`);
    await frames(d, 6);
    // A 5 dropped over a machine's pocket shows as `[5]` there (n2d-nand).
    const five = (ts) => ts.some((t) => t === '5' || t === '[5]');
    check(`${name}: a 5 spawned from the words pad`, five(await texts(d)), JSON.stringify((await texts(d)).slice(-8)));
    await shot(d, `${tag}-mark`);
    await tap(d, ...BAR(2), `${name} ⟲`);
    await frames(d, 12);
    check(`${name}: ⟲ restored the Place (the 5 is gone)`, !five(await texts(d)));
    await shot(d, `${tag}-reset`);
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
    await d.openPage('evalworld/n2d', { listed: true });
    // r[verify herald.surface.clear]
    await d.waitForEl('.mobplay', { visible: true, timeout: 20000 });
    const clash = await d.eval(`(() => {
        const a = document.querySelector('.mobplay')?.getBoundingClientRect();
        const b = document.querySelector('.heraldbubble')?.getBoundingClientRect();
        if (!a || !b) return 'missing ' + (!a ? 'mobplay' : 'herald');
        return b.bottom <= a.top || a.bottom <= b.top || b.right <= a.left || a.right <= b.left
            ? '' : 'herald overlaps ▶ ' + JSON.stringify([a.left, a.top, a.right, a.bottom, b.left, b.top, b.right, b.bottom].map(Math.round));
    })()`);
    check('the herald clears ▶ play on the phone', clash === '', clash);
    await play(d, 'n2d');

    // The places pad is the ladder: place first, then the stage's doors.
    await tap(d, ...BAR(1), 'n2d ⛳');
    await frames(d, 4);
    const pad = (await hudTexts(d)).map((t) => t.t);
    check(
        'n2d: places pad lists the ladder',
        ['place', 'n2d-nand', 'n2d-gates', 'n2d-adder', 'n2d-alu'].every((t) => pad.includes(t)),
        JSON.stringify(pad),
    );
    await shot(d, 'phone-1-pad');

    // Three places, each opened from a places pad, run to its end, reset.
    await tapText(d, 'n2d-nand', 'door n2d-nand');
    await runPlace(d, 'evalworld/n2d-nand', 'n2d-nand', 'phone-2-nand');

    await tap(d, ...BAR(1), 'nand ⛳');
    await frames(d, 4);
    await tapText(d, 'n2d-gates', 'door n2d-gates');
    await runPlace(d, 'evalworld/n2d-gates', 'n2d-gates', 'phone-3-gates');

    await tap(d, ...BAR(1), 'gates ⛳');
    await frames(d, 4);
    await tapText(d, 'n2d-adder', 'door n2d-adder');
    await runPlace(d, 'evalworld/n2d-adder', 'n2d-adder', 'phone-4-adder');
    await shot(d, 'phone-5-done');
} finally {
    await d.close();
}

// ---- desktop leg: same page, keys only ------------------------------
const dd = await Driver.launch({ headless: true });
try {
    await dd.send('Emulation.setDeviceMetricsOverride', {
        width: 1440, height: 900, deviceScaleFactor: 1, mobile: false,
    });
    await dd.boot(`${BASE}?desk`);
    await sleep(1500);
    check('desktop viewport is not mobile', (await dd.eval('__lit.mobile')) === false);
    await dd.openPage('evalworld/n2d', { listed: true });
    check('desktop shows no fat phone play', !(await dd.eval(`!!document.querySelector('.mobplay')`)));
    // the page asks for host powers before its session runs (77debba7d)
    // The page starts itself on open and asks for host powers first. If
    // no ask shows, ▶ in the run panel (the top bar's ▶ opens it) asks.
    const askUp = `(() => { const b = document.querySelector('.hostaskgo'); return !!b && b.getBoundingClientRect().width > 0; })()`;
    await dd.holds(`__lit.game.on() || ${askUp}`, { timeout: 15000 });
    if (!(await dd.eval(`__lit.game.on()`))) {
        if (!(await dd.eval(askUp))) {
            await dd.clickQuery(`document.querySelector('.rslot.rend .rprim')`);
            await dd.waitFor(`document.querySelector('.playwrap .tb')?.getBoundingClientRect().width > 0`, { timeout: 5000, label: 'desktop: run panel open' });
            await dd.clickQuery(`document.querySelector('.playwrap .tb')`);
        }
        await dd.waitForEl('.hostaskgo', { visible: true, timeout: 20000 });
        await dd.clickEl('.hostaskgo');
    }
    await dd.waitFor(`__lit.game.on()`, { timeout: 40000, label: 'desktop session' });
    await dd.waitFor(lessonUp, { timeout: 20000, label: 'desktop: lesson up' });
    for (let i = 0; i < 6; i++) {
        const s = await said(dd);
        const m = /^(\d+) of (\d+)/.exec(s);
        if (m && Number(m[1]) === Number(m[2])) break;
        // Arrows go as rawKeyDown — the app's key path lowercases them
        // for the game, same as game_try's --keys.
        await dd.send('Input.dispatchKeyEvent', {
            type: 'rawKeyDown', key: 'ArrowRight', code: 'ArrowRight',
            windowsVirtualKeyCode: 39, nativeVirtualKeyCode: 124,
        });
        await dd.send('Input.dispatchKeyEvent', {
            type: 'keyUp', key: 'ArrowRight', code: 'ArrowRight',
            windowsVirtualKeyCode: 39, nativeVirtualKeyCode: 124,
        });
        await frames(dd, 4);
    }
    const ds = await said(dd);
    const dm = /^(\d+) of (\d+)/.exec(ds);
    check('desktop: lesson ran to its end on → alone', !!dm && dm[1] === dm[2], `said: ${ds}`);
    check(
        'desktop keeps its keyboard chrome (the typing hint draws)',
        (await texts(dd)).some((t) => t.includes('type a value or a name')),
        JSON.stringify((await texts(dd)).slice(-8)),
    );
    await shot(dd, 'desktop-n2d');
} finally {
    await dd.close();
    closeVite();
}
process.exit(ok ? 0 : 1);
