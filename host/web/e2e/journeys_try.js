// Fresh-profile newcomer walkthrough across the first four guided
// journeys (Artist, Game Dev, Professor, P2P Files): clicks from the
// one-click front door into Step 1, follows real prose links step by
// step, checks zero console errors and zero live errors, and saves a
// screenshot at each stop when SHOTS or LIT_SHOTS is set.
//
//   tools/big-vps-run e2e journeys_try
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { CONSOLE_ENV } from './corpus_probe.js';
import { writeFileSync, mkdirSync } from 'node:fs';

const { base, close: closeVite } = await serve();
const SHOTS = process.env.SHOTS ?? process.env.LIT_SHOTS ?? null;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const shot = async (d, name) => {
    if (!SHOTS) return;
    const s = await d.send('Page.captureScreenshot', { format: 'png' }).catch((e) => console.log(`  (no ${name}.png: ${e.message})`));
    if (s) writeFileSync(`${SHOTS}/${name}.png`, Buffer.from(s.data, 'base64'));
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const centerQuery = async (d, expr) => {
    await d.eval(
        `(() => { const a = (${expr}); if (!a) return false; const r = a.getBoundingClientRect(); const cr = document.querySelector('canvas').getBoundingClientRect(); const [x, y] = __lit.s2p(r.left + r.width / 2 - cr.left, r.top + r.height / 2 - cr.top); __lit.centerOn(x, y); return true; })()`,
        true,
    );
    await d.frames(3);
};
const waitClickable = (d, expr, label) =>
    d.waitFor(
        `(() => { const el = (${expr}); if (!el) return false; const r = el.getBoundingClientRect(); const x = r.left + r.width / 2, y = r.top + r.height / 2; if (!(r.width > 0 && r.height > 0) || x < 0 || y < 0 || x > innerWidth || y > innerHeight) return false; const top = document.elementFromPoint(x, y); return !!top && (top === el || el.contains(top)); })()`,
        { timeout: 15000, label },
    );

const d = await Driver.launch({ reader: true, landing: true, args: ['--window-size=1280,860'] });
try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 860, deviceScaleFactor: 1, mobile: false });
    await d.navigate(base);
    await d.waitFor(`!!document.querySelector('.landing [data-answer=artist]')`, { timeout: 60000, label: 'front door' });
    await d.waitForApp();
    await shot(d, 'journey-00-front-door');

    // 1. Artist journey: one click from front door -> artist-1 -> real link click -> artist-2
    await d.clickEl('.landing [data-answer=artist]');
    await d.waitForPage('journeys/artist-1', { timeout: 90000 });
    await d.waitFor(`__lit.doc.cards().length >= 3`, { timeout: 30000, label: 'artist-1 cards' });
    await sleep(600);
    await shot(d, 'journey-01-artist-1');
    check('artist-1 mounts cards without live error', !String(await d.eval(`__lit.status`)).includes('live:'));

    const toArtist2 = `[...document.querySelectorAll('a.proselink')].find((a) => (a.getAttribute('href') ?? '').includes('artist-2'))`;
    await d.waitFor(`!!(${toArtist2})`, { timeout: 30000, label: 'artist-2 link baked' });
    await centerQuery(d, toArtist2);
    await waitClickable(d, toArtist2, 'artist-2 link clickable');
    await d.clickQuery(toArtist2);
    await d.waitForPage('journeys/artist-2', { timeout: 60000 });
    await d.waitFor(`__lit.doc.cards().length >= 4`, { timeout: 30000, label: 'artist-2 cards' });
    await sleep(600);
    await shot(d, 'journey-02-artist-2');
    check('real link click opens artist-2 cleanly', !String(await d.eval(`__lit.status`)).includes('live:'));

    // 2. All seven persona trails open cleanly with cards and live checks
    for (const [pageName, shotName] of [
        ['journeys/gamedev-1', 'journey-03-gamedev-1'],
        ['journeys/professor-1', 'journey-04-professor-1'],
        ['journeys/professor-2', 'journey-05-professor-2'],
        ['journeys/files-1', 'journey-06-files-1'],
        ['journeys/files-2', 'journey-07-files-2'],
        ['journeys/forum-2', 'journey-08-forum-2-hn'],
        ['journeys/private-2', 'journey-09-private-2'],
        ['journeys/factory-2', 'journey-10-factory-2'],
    ]) {
        await d.openPage(pageName, { timeout: 90000 });
        await d.waitFor(`__lit.doc.cards().length >= 2`, { timeout: 30000, label: `${pageName} cards` });
        await sleep(600);
        await shot(d, shotName);
        const st = String(await d.eval(`__lit.status`));
        check(`${pageName} opens with cards and no live error`, !st.includes('live:'), st);
    }

    const errs = d.consoleErrors.filter((e) => !CONSOLE_ENV.some((re) => re.test(String(e))));
    check('no unexpected console errors across journey pages', errs.length === 0, errs.slice(0, 3).join(' | '));
} finally {
    await d.close?.();
    await closeVite?.();
}
console.log(ok ? 'journeys e2e: all ok' : 'journeys e2e: FAILURES');
process.exit(ok ? 0 : 1);
