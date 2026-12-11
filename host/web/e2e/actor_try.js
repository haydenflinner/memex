// The actor-model page end to end: the bundle mints
// parts/actor-model, the Mimas kernel runs its deterministic world in
// the browser, every check line on the page is green, the tape table
// and the mailbox-depth chart typeset, and a screenshot leaves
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

const SHOTS = process.env.ACTOR_SHOT_DIR ?? '/tmp';
const { base: BASE, close: closeVite } = await serve();
let driver;
try {
    driver = await Driver.launch({ headless: process.env.HEADED !== '1', args: ['--window-size=1440,1400'] });
    await driver.boot(`${BASE}?home`);
    await driver.openPage('parts/actor-model', { listed: true, timeout: 60000 });

    const pageName = await driver.eval(`window.__lit.doc.name()`);
    check('the internal route opens', pageName === 'parts/actor-model' || pageName.endsWith('/parts/actor-model'), String(pageName));

    // The page's own claim: the tape typeset its last activation, the
    // interleave the prose describes is in the table, and the watchdog
    // kill line landed.
    await driver.waitFor(`(document.body.textContent ?? '').includes('reply r9 = 9')`, { timeout: 30000, label: 'tape typeset' });
    const body = await driver.eval(`document.body.textContent ?? ''`);
    for (const want of [
        'An OS with no threads',
        'work 9/9',
        'reply r7 = 9',
        'KILLED',
        'quiescence',
    ]) check(`page says “${want}”`, body.includes(want));

    // Live checks: no red ✕ on the page, and the status pill is quiet.
    check('no live error pill', !body.includes('live: ×'));
    const fails = await driver.eval(`document.querySelectorAll('.checkfail, [data-check="fail"], .check.fail').length`);
    check('no failed check markers', fails === 0, `found ${fails}`);

    const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
    const path = join(SHOTS, 'actor-model.png');
    writeFileSync(path, Buffer.from(shot.data, 'base64'));
    console.log(`shot: ${path}`);

    const errs = (driver.consoleErrors ?? []).filter((e) => !CONSOLE_ENV.some((re) => re.test(e)));
    check('no unexpected browser console errors', errs.length === 0, errs.slice(0, 4).join(' | '));

    console.log(`actor: ${passed} passed, ${failed} failed`);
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
    await closeVite();
}
process.exit(failed ? 1 : 0);
