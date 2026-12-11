// SUNDAY round 1. Cold new-user impression.
// Fresh profile (empty IndexedDB → seeds run), 1440x900 viewport.
// Records boot marks, landing page, status, console errors, and a
// series of screenshots as we poke around like a newcomer.
import { Driver } from '../drive.js';
import { mkdirSync, writeFileSync } from 'node:fs';

const OUT = '/tmp/sun';
mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const BASE = 'http://localhost:5173/';
const d = await Driver.launch({ args: ['--window-size=1440,900'] });
const ev = (e) => d.eval(e, true);

const shot = async (name) => {
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`${OUT}/${name}.png`, Buffer.from(s.data, 'base64'));
    console.log(`  shot ${name}`);
};

try {
    // Realistic viewport.
    await d.send('Emulation.setDeviceMetricsOverride', {
        width: 1440, height: 900, deviceScaleFactor: 2, mobile: false,
    });
    const t0 = Date.now();
    await d.navigate(BASE);
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 300000 });
    console.log(`ready in ${((Date.now() - t0) / 1000).toFixed(1)}s (nav → __lit)`);
    console.log('boot marks:', JSON.stringify(await ev('__lit.boot')));
    await sleep(1500);
    console.log('landing page:', await ev('__lit.doc.name()'));
    console.log('mode:', await ev('__lit.mode'), '| status:', JSON.stringify(await ev('__lit.status')));
    console.log('theme:', await ev('__lit.theme'));
    await shot('01-landing');

    // What does the chrome offer? Enumerate visible buttons/rail.
    const chrome = await ev(`(() => {
        const els = [...document.querySelectorAll('button, [role=button], .rail button, .toolbar button')];
        return els.filter(e => e.offsetParent).map(e => ({
            cls: e.className, text: (e.textContent||'').trim().slice(0,30), title: e.title,
            r: (() => { const b = e.getBoundingClientRect(); return [Math.round(b.x),Math.round(b.y),Math.round(b.width),Math.round(b.height)]; })(),
        }));
    })()`);
    console.log('visible buttons:', JSON.stringify(chrome, null, 1).slice(0, 4000));

    const pages = await ev('__lit.pages.map(p => p.name)');
    console.log(`${pages.length} pages:`, JSON.stringify(pages));

    // poke: open the page switcher (the page-name menu, no chord)
    await ev('__lit.openMenu()');
    await sleep(700);
    await shot('02-switcher');
    await d.key('Escape');
    await sleep(300);

    // space menu
    await d.key(' ');
    await sleep(700);
    await shot('03-spacemenu');
    await d.key('Escape');
    await sleep(300);

    for (const err of d.consoleErrors) console.log('  console.error:', err);
} catch (e) {
    console.log('FAIL', e.message);
    await shot('99-fail');
    for (const err of d.consoleErrors) console.log('  console.error:', err);
} finally {
    await d.close();
}
