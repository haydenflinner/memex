// Nina's internal health page end to end: the bundle mints
// parts/health-jit, the page renders in a browser, the eval-worker RPC
// pull reaches the host-rendered report card, and the screenshot leaves
// evidence behind. With LIT_BASE set this runs against the worktree
// devnet; standalone it boots the same vite harness on a scratch port.
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { CONSOLE_ENV } from './corpus_probe.js';

let passed = 0;
let failed = 0;
function check(name, cond, detail = '') {
    if (cond) {
        passed++;
        console.log(`  ok   ${name}`);
    } else {
        failed++;
        console.log(`  FAIL ${name}${detail ? ` — ${detail}` : ''}`);
    }
}

const SHOTS = process.env.HEALTH_SHOT_DIR ?? '/tmp';
async function shot(driver, file) {
    // Evidence is the report card section itself, not whatever the rest of
    // the page happens to leave in the viewport.
    await driver.eval(`document.querySelector('[data-testid="jit-report-card"]')?.scrollIntoView({ block: 'start' })`, true);
    const r = await driver.eval(`(() => {
        const el = document.querySelector('[data-testid="jit-report-card"]');
        if (!el) return null;
        const b = el.getBoundingClientRect();
        return { x: b.x, y: b.y, width: b.width, height: b.height, vw: innerWidth, vh: innerHeight };
    })()`);
    const clip = r && {
        x: Math.max(0, r.x),
        y: Math.max(0, r.y),
        width: Math.max(1, Math.min(r.width, r.vw - Math.max(0, r.x))),
        height: Math.max(1, Math.min(r.height, r.vh - Math.max(0, r.y))),
        scale: 1,
    };
    const png = await driver.send('Page.captureScreenshot', { format: 'png', ...(clip ? { clip, captureBeyondViewport: false } : {}) });
    const path = join(SHOTS, file);
    writeFileSync(path, Buffer.from(png.data, 'base64'));
    console.log(`shot: ${path}`);
}

const { base: BASE, close: closeVite } = await serve();
let driver;
try {
    driver = await Driver.launch({ headless: process.env.HEADED !== '1', args: ['--window-size=1440,1200'] });
    await driver.boot(`${BASE}?home`);
    await driver.openPage('parts/health-jit', { listed: true, timeout: 30000 });

    const pageName = await driver.eval(`window.__lit.doc.name()`);
    check('the internal route opens', pageName === 'parts/health-jit' || pageName.endsWith('/parts/health-jit'), String(pageName));

    await driver.waitFor(`!!document.querySelector('[data-testid="jit-report-card"]')`, { timeout: 10000, label: 'jit report card mounted' });
    await driver.waitFor(`(document.querySelector('[data-testid="jit-report-card"]')?.textContent ?? '').includes('eval worker')`, { timeout: 10000, label: 'eval worker lane pulled' });
    const cardText = await driver.eval(`document.querySelector('[data-testid="jit-report-card"]')?.textContent ?? ''`);
    for (const want of [
        'jit:: report card',
        'x · coverage',
        'not complete',
        'y · honesty',
        'z · cost visibility',
        'not yet measured',
        'operational vitals',
        'recent events',
        'eval worker',
    ]) check(`report card says “${want}”`, cardText.includes(want), `missing in ${cardText.slice(0, 220)}`);

    const visible = await driver.eval(`(() => {
        const el = document.querySelector('[data-testid="jit-report-card"]');
        if (!el) return null;
        const r = el.getBoundingClientRect();
        return { w: r.width, h: r.height, top: r.top, bottom: r.bottom };
    })()`);
    check('the report card is visible', !!visible && visible.w > 300 && visible.h > 300 && visible.bottom > 0, JSON.stringify(visible));

    await driver.waitFor(`(document.body.textContent ?? '').includes('The probe used the own-store cache')`, { timeout: 15000, label: 'live Mimas prose typeset' });
    const body = await driver.eval(`document.body.textContent ?? ''`);
    check('the Mimas dogfood section typeset', body.includes('The probe used the own-store cache'));
    check('coverage says whether it is fixture or corpus truth', cardText.includes('committed fixture') || cardText.includes('Corpus lane:'), cardText.slice(0, 220));
    check('no phantom live pill on the health page', !body.includes('live: ×'));

    await shot(driver, 'health-jit-report.png');
    const errs = (driver.consoleErrors ?? []).filter((e) => !CONSOLE_ENV.some((re) => re.test(e)));
    check('no unexpected browser console errors', errs.length === 0, errs.slice(0, 4).join(' | '));

    console.log(`health: ${passed} passed, ${failed} failed`);
    if (failed) process.exitCode = 1;
} finally {
    if (driver) {
        await Promise.race([
            driver.close(),
            new Promise((resolve) => {
                const t = setTimeout(resolve, 1500);
                t.unref?.();
            }),
        ]);
    }
    closeVite();
}
process.exit(failed ? 1 : 0);
