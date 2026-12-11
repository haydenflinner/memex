// probe: continuation sheets follow the theme.pagesheet reads
// var(--paper), not a hardcoded white, so page 2…N of a flow don't
// glow white under dark mode.
import { Driver } from '../drive.js';
import { serve } from '../serve.js';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const BG = `(() => {
    const el = document.querySelector('.pagesheet');
    return el ? getComputedStyle(el).backgroundColor : null;
})()`;

const page = process.argv[2] ?? 'help';
try {
    await d.navigate(BASE);
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await sleep(1000);
    await ev(`__lit.openPage('${page}')`);
    await d.waitFor(`__lit.doc.name() === '${page}'`, { timeout: 30000 });
    await d.waitFor(`document.querySelector('.pagesheet')`, {
        timeout: 15000,
        label: 'a continuation sheet rendered',
    });

    await ev(`__lit.theme = 'light'`);
    await sleep(300);
    const light = await ev(BG);
    check('sheet is paper-white in light', light === 'rgb(255, 255, 255)', light);

    await ev(`__lit.theme = 'dark'`);
    await sleep(300);
    const dark = await ev(BG);
    check('sheet is dark paper in dark', dark === 'rgb(38, 33, 28)', dark);
} finally {
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
