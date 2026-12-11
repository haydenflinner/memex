// The cameras panel and the page switcher (spec/chapters/07-app.typ
// `app.cmd.cameras-chord`, `app.chrome.popover-one`). A bare `c` used to
// open the cameras panel, which then sat over the page switcher. Now a
// plain `c` opens nothing, the leader chord `SPC f i` opens the panel,
// and the panel and the switcher are never on screen together.
//
//   LIT_BASE=http://127.0.0.1:5193/ node e2e/campop_try.js
//   SHOTS=/some/dir node e2e/campop_try.js   # keep screenshots
//
// r[verify app.cmd.cameras-chord] r[verify app.chrome.popover-one]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { writeFileSync, mkdirSync } from 'node:fs';

const { base, close } = await serve();
const SHOTS = process.env.SHOTS ?? null;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
let ok = true;
const check = (n, c, det = '') => {
    console.log(`  ${c ? 'ok' : 'FAIL'} ${n}${c ? '' : ` — ${det}`}`);
    if (!c) ok = false;
};
const shot = async (d, name) => {
    if (!SHOTS) return;
    const s = await d.send('Page.captureScreenshot', { format: 'png' }).catch(() => null);
    if (s) writeFileSync(`${SHOTS}/${name}.png`, Buffer.from(s.data, 'base64'));
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const vis = (sel) => `(() => { const e = document.querySelector(${JSON.stringify(sel)}); if (!e) return null; const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 ? { x: r.x, y: r.y, w: r.width, h: r.height } : null; })()`;
const overlap = (a, b) => !!a && !!b && a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
const both = async (d) => ({ cams: await d.eval(vis('.inpanel')), pages: await d.eval(vis('.pagemenu')) });

const d = await Driver.launch();
try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
    await d.boot(base);
    // the dev mint lists shipped pages after boot; a debug pkg-lite is slow
    await d.waitForBundle({ names: ['help'], timeout: 200000 });
    await d.openPage('help', { timeout: 60000 });
    await sleep(500);

    check('plain c is bound to nothing', (await d.eval(`__lit.cmd.key('c')`)) === null, String(await d.eval(`__lit.cmd.key('c')`)));
    await d.key('c');
    await sleep(500);
    check('plain c opens no cameras panel', !(await d.eval(vis('.inpanel'))));

    // SPC, then the mnemonic `fi` pins `f i` on top, Enter runs it
    await d.key(' ');
    await d.waitFor(`!!document.querySelector('.cmdmenu input')`, { timeout: 5000, label: 'the command menu' });
    await d.typeKeys('fi');
    await d.settle(`document.querySelector('.cmdrow')?.textContent ?? ''`, (t) => t.includes('cameras'), { timeout: 3000 });
    await d.key('Enter');
    await d.waitFor(vis('.inpanel'), { timeout: 5000, label: 'the cameras panel' });
    check('SPC f i opens the cameras panel', !!(await d.eval(vis('.inpanel'))));
    await shot(d, 'cams-open');

    // the page switcher closes the panel
    await d.clickQuery(`[...document.querySelectorAll('.pgbtn')].find((e) => e.checkVisibility && e.checkVisibility())`);
    await d.waitFor(vis('.pagemenu'), { timeout: 5000, label: 'the page switcher' });
    await sleep(200);
    const s1 = await both(d);
    check('opening the page switcher closes the cameras panel', !!s1.pages && !s1.cams, JSON.stringify(s1));
    check('the two never overlap (switcher opened second)', !overlap(s1.cams, s1.pages), JSON.stringify(s1));
    await shot(d, 'pages-open');

    // and the cameras command closes the switcher
    await d.eval(`__lit.cmd.run('view.cameras', true)`);
    await d.waitFor(vis('.inpanel'), { timeout: 5000, label: 'the cameras panel again' });
    await sleep(200);
    const s2 = await both(d);
    check('opening the cameras panel closes the page switcher', !!s2.cams && !s2.pages, JSON.stringify(s2));
    check('the two never overlap (panel opened second)', !overlap(s2.cams, s2.pages), JSON.stringify(s2));
    await shot(d, 'cams-again');
} catch (e) {
    console.log(`  FAIL ${e?.stack ?? e}`);
    ok = false;
} finally {
    await d.close();
    await close();
}
console.log(ok ? 'campop: all ok' : 'campop: FAILED');
process.exit(ok ? 0 : 1);
