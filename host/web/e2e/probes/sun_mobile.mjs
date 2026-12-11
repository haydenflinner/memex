// phone chrome: 390x844 touch viewport. The rail starts collapsed and
// floats as an overlay when opened, a `use game` page wears a fat
// .mobplay launch that starts (and fullscreens) the game, [[links]]
// still follow on a tap, and the sheet stays read-only (no caret, no
// new cards, no "start typing" ghost). Pinch + one-finger pan drive
// the camera.
import { Driver } from '../drive.js';
import { serve } from '../serve.js';
import { mkdirSync, writeFileSync } from 'node:fs';
const OUT = '/tmp/sun';
mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const touch = (type, pts) => d.send('Input.dispatchTouchEvent', { type, touchPoints: pts });
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const shot = async (name) => {
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`${OUT}/${name}.png`, Buffer.from(s.data, 'base64'));
    console.log(`  shot ${name}`);
};
try {
    // Phone metrics + touch before navigation, `mobile` is read off
    // matchMedia at boot.
    await d.send('Emulation.setDeviceMetricsOverride', {
        width: 390, height: 844, deviceScaleFactor: 2, mobile: true,
    });
    await d.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
    await d.navigate(BASE);
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 300000 });
    await sleep(800);

    // ——— 1 · the rail: collapsed by default, an overlay when opened ———
    check('mobile gate on', await ev('__lit.mobile') === true);
    check('rail starts collapsed', (await ev('__lit.chrome')) === false);
    check('no aside in the tree', (await ev(`!!document.querySelector('aside')`)) === false);
    check('edge tab offers it back', (await ev(`!!document.querySelector('.chromeedge')`)) === true);
    check('read-only by default', await ev('__lit.editLocked') === true);
    await shot('50-mobile-collapsed');

    // open it via the ⟨ tab, it must float, not take a column
    await d.clickQuery(`document.querySelector('.chromeedge')`);
    await sleep(500);
    const rail = await ev(`(() => {
        const a = document.querySelector('aside');
        if (!a) return null;
        const w = document.querySelector('.canvas-wrap').getBoundingClientRect();
        return { pos: getComputedStyle(a).position, rect: a.getBoundingClientRect().toJSON(), wrapW: w.width };
    })()`);
    console.log('  rail:', JSON.stringify(rail));
    check('rail opened', rail !== null);
    check('rail is an overlay', rail?.pos === 'absolute', `position=${rail?.pos}`);
    check('canvas keeps full width', Math.abs((rail?.wrapW ?? 0) - 390) < 1, `wrapW=${rail?.wrapW}`);
    await shot('51-mobile-rail');
    // close it again through the ⟩ toggle
    await d.clickQuery(`document.querySelector('.chrometoggle')`);
    await sleep(400);
    check('rail re-collapsed', (await ev('__lit.chrome')) === false);

    // ——— 2 · a `use game` page: the big play, the game, the stop ———
    await ev(`__lit.openPage('pong')`);
    await d.waitFor(`__lit.doc.name() === 'pong'`, { timeout: 20000 });
    await sleep(800);
    const mp = await ev(`(() => { const b = document.querySelector('.mobplay'); return b ? b.getBoundingClientRect().toJSON() : null; })()`);
    check('mobplay on the game page', !!mp, 'no .mobplay');
    check('mobplay is fat', !!mp && mp.height >= 60 && mp.width >= 140, JSON.stringify(mp));
    await shot('52-mobile-mobplay');
    const f0 = await ev('__lit.game.frames()');
    await touch('touchStart', [{ x: mp.left + mp.width / 2, y: mp.top + mp.height / 2, id: 1 }]);
    await sleep(60);
    await touch('touchEnd', []);
    await d.waitFor('__lit.game.on()', { timeout: 30000, label: 'game on' });
    check('tap started the game', true);
    await d.waitFor(`__lit.game.frames() > ${f0 + 10}`, { timeout: 15000, label: 'frames' });
    check('frames advancing', true);
    await d.waitFor('__lit.game.fs()', { timeout: 10000, label: 'fullscreen' });
    check('display went fullscreen', true);
    check('mobplay gone while running', (await ev(`!!document.querySelector('.mobplay')`)) === false);
    await shot('53-mobile-game');
    // the display chrome's ✕ stops it, no esc key on a phone
    await d.clickQuery(`document.querySelector('.gamebtn.gx')`);
    await sleep(600);
    check('game stopped', (await ev('__lit.game.on()')) === false);

    // ——— 3 · navigation: a canvas [[link]] follows on a finger tap ———
    await ev(`__lit.openPage('help')`);
    await d.waitFor(`__lit.doc.name() === 'help'`, { timeout: 20000 });
    await sleep(900);
    check('no mobplay on a non-game page', (await ev(`!!document.querySelector('.mobplay')`)) === false);
    const texts = await ev(`__lit.doc.texts().map(t => ({x: t.x, y: t.y, content: t.content}))`);
    const link = texts.find((t) => /\[\[.+\]\]/.test(t.content));
    check('help page carries a link', !!link, JSON.stringify(texts?.slice(0, 4)));
    if (link) {
        const s = await ev(`__lit.p2s(${link.x + 60}, ${link.y + 8})`);
        const name = /\[\[([^\]]+)\]\]/.exec(link.content)[1].trim().toLowerCase();
        await touch('touchStart', [{ x: s[0], y: s[1], id: 1 }]);
        await sleep(60);
        await touch('touchEnd', []);
        await d.waitFor(`__lit.doc.name() === ${JSON.stringify(name)}`, { timeout: 15000, label: `link → ${name}` });
        check('tap followed the [[link]]', true, `landed on ${await ev('__lit.doc.name()')}`);
    }

    // ——— 4 · the camera: one-finger pan, two-finger pinch-zoom ———
    const pan0 = await ev('__lit.pan');
    await touch('touchStart', [{ x: 195, y: 420, id: 1 }]);
    for (let i = 1; i <= 6; i++) {
        await touch('touchMove', [{ x: 195 - i * 12, y: 420 - i * 7, id: 1 }]);
        await sleep(20);
    }
    await touch('touchEnd', []);
    await sleep(300);
    const pan1 = await ev('__lit.pan');
    check('one-finger drag pans',
        Math.abs(pan1[0] - pan0[0]) + Math.abs(pan1[1] - pan0[1]) > 20,
        `pan ${pan0} → ${pan1}`);

    const zoom0 = await ev('__lit.zoom');
    await touch('touchStart', [{ x: 160, y: 420, id: 1 }]);
    await sleep(30);
    await touch('touchStart', [{ x: 160, y: 420, id: 1 }, { x: 240, y: 420, id: 2 }]);
    await sleep(30);
    for (let i = 1; i <= 8; i++) {
        await touch('touchMove', [
            { x: 160 - i * 9, y: 420, id: 1 },
            { x: 240 + i * 9, y: 420, id: 2 },
        ]);
        await sleep(20);
    }
    const zoomMid = await ev('__lit.zoom');
    await touch('touchEnd', []);
    await sleep(300);
    check('pinch spread zooms in', zoomMid > zoom0 * 1.3, `zoom ${zoom0} → ${zoomMid}`);
    const st = await ev('__lit.status');
    check('pinch is not an undo', !/undo/.test(st ?? ''), `status=${JSON.stringify(st)}`);

    // ——— 5 · read-only: a double-tap plants no caret, no card ———
    const cards0 = await ev('__lit.cards.length');
    const pt = await ev(`__lit.p2s(400, 400)`);
    await d.fingerTap(pt[0], pt[1], 1, { holdMs: 40 });
    await sleep(80);
    await d.fingerTap(pt[0], pt[1], 1, { holdMs: 40 });
    await sleep(700);
    check('double-tap stays out of edit', (await ev('__lit.mode')) === 'draw', `mode=${await ev('__lit.mode')}`);
    check('double-tap plants no card', (await ev('__lit.cards.length')) === cards0);
    // a fresh page's "start typing" ghost is hidden too
    await ev(`__lit.openPage('zz-mob-${Date.now().toString(36)}')`);
    await sleep(900);
    const bh = await ev(`(() => { const b = document.querySelector('.blankhint'); return b ? getComputedStyle(b).display : 'absent'; })()`);
    check('blankhint hidden', bh === 'none' || bh === 'absent', `display=${bh}`);

    for (const e of d.consoleErrors) console.log('  console.error:', e);
    if (d.consoleErrors.length) ok = false;
} catch (e) {
    console.log('FAIL', e.message);
    ok = false;
    await shot('99-mobile-fail').catch(() => {});
    for (const e of d.consoleErrors) console.log('  console.error:', e);
} finally {
    await d.close();
    await closeVite();
}
process.exitCode = ok ? 0 : 1;
