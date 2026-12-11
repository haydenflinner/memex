// Screenshots of the app's chrome for a design pass: the reading bar
// and the editing chrome, light and dark, at desktop, phone and the
// 756×469 e2e window. Not a test; it writes PNGs. RUNS picks the
// shots as theme:size:mode, so each fits one build-lock hold.
//
//   OUT=/some/dir RUNS=light:desktop:read,dark:phone:read node e2e/chromeshots.js
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { writeFileSync, mkdirSync } from 'node:fs';

const OUT = process.env.OUT ?? '/tmp/chromeshots';
mkdirSync(OUT, { recursive: true });
const { base, close } = await serve();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const shot = async (d, name) => {
    const s = await d.send('Page.captureScreenshot', { format: 'png' }).catch(() => null);
    if (s) writeFileSync(`${OUT}/${name}.png`, Buffer.from(s.data, 'base64'));
    console.log(`  wrote ${OUT}/${name}.png`);
};
const SIZES = {
    desktop: { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false },
    phone: { width: 390, height: 844, deviceScaleFactor: 2, mobile: true },
    small: { width: 756, height: 469, deviceScaleFactor: 1, mobile: false },
};

async function run(theme, size, reader) {
    const d = await Driver.launch({ reader });
    try {
        await d.send('Emulation.setDeviceMetricsOverride', SIZES[size]);
        if (SIZES[size].mobile) await d.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
        await d.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: theme }] });
        await d.boot(base);
        // Two scratch pages after the boot page: a trail for the crumbs,
        // with no wait on the shipped list (slow on a loaded machine).
        await d.openPage('chrome-shot-notes', { timeout: 60000 });
        await d.openPage('chrome-shot-sketch', { timeout: 60000 });
        await sleep(1500);
        const tag = `${size}-${theme}-${reader ? 'read' : 'edit'}`;
        await shot(d, tag);
        // the page switcher open over the chrome
        const btn = await d.eval(`!![...document.querySelectorAll('.pgbtn')].find((e) => e.checkVisibility && e.checkVisibility())`);
        if (btn) {
            await d.clickQuery(`[...document.querySelectorAll('.pgbtn')].find((e) => e.checkVisibility && e.checkVisibility())`);
            await sleep(600);
            await shot(d, `${tag}-pages`);
            await d.key('Escape');
            await sleep(300);
        }
        // keyboard focus on the first chrome control
        await d.key('Tab');
        await sleep(200);
        await shot(d, `${tag}-focus`);
    } finally {
        await d.close();
    }
}

const ALL = ['light', 'dark'].flatMap((t) => [`${t}:desktop:read`, `${t}:desktop:edit`, `${t}:phone:read`, `${t}:small:read`]);
try {
    for (const r of (process.env.RUNS ?? ALL.join(',')).split(',')) {
        const [theme, size, mode] = r.split(':');
        await run(theme, size, mode !== 'edit');
    }
} finally {
    await close();
}
