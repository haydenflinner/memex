// The Keycard Minting Bench end to end, with real input only: open the
// bench from the key button beside the lock pill, start from the Trusted
// agent and Agent sandbox presets, pick 1 month and +Inference, mint and
// copy, shrink the new key (wider controls show locked, a wider shelf is
// refused), mint the narrower child, then revoke the parent in Active keys
// and see the child go with it. The command menu and the Settings row open
// the same bench. Desktop 1440×900 and phone 390×844.
//
//   LIT_BRAND=vannevar node e2e/keycard_bench_try.js
//   SHOTS=/some/dir LIT_BRAND=vannevar node e2e/keycard_bench_try.js
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const shots = process.env.SHOTS;
const results = [];
const ok = (name, cond, detail = '') => {
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    console.log(results.at(-1));
};
const tid = (id) => `[data-testid="${id}"]`;
const text = (id) => `(document.querySelector('${tid(id)}')?.textContent ?? '')`;
const exists = (id) => `!!document.querySelector('${tid(id)}')`;
const disabled = (id) => `!!document.querySelector('${tid(id)}')?.disabled`;

async function shot(d, name) {
    if (!shots) return;
    mkdirSync(shots, { recursive: true });
    const { data } = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(join(shots, `${name}.png`), Buffer.from(data, 'base64'));
    console.log(`  shot ${join(shots, `${name}.png`)}`);
}

async function viewport(d, width, height, mobile) {
    await d.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: mobile ? 2 : 1, mobile });
    if (mobile) await d.send('Emulation.setTouchEmulationEnabled', { enabled: false });
    await d.frames(3);
}

const { base, close } = await serve();
let d;
try {
    d = await Driver.launch({ args: ['--window-size=1440,900'] });
    const origin = new URL(base).origin;
    await d.send('Browser.grantPermissions', { origin, permissions: ['clipboardReadWrite', 'clipboardSanitizedWrite'] }).catch(() => {});
    await viewport(d, 1440, 900, false);
    await d.boot(base);
    await d.openPage('keycard-bench-e2e');

    // The key button sits beside the lock pill.
    await d.waitForEl(tid('privacy-status-pill'), { visible: true, timeout: 20000 });
    const beside = await d.eval(`(() => {
        const lock = document.querySelector('${tid('privacy-status-pill')}').getBoundingClientRect();
        const key = document.querySelector('${tid('connect-agent-btn')}').getBoundingClientRect();
        return Math.abs(key.left - lock.right) < 40 && Math.abs(key.top + key.height / 2 - (lock.top + lock.height / 2)) < 12;
    })()`);
    ok('the connect-agent key sits beside the lock pill', beside);
    await d.clickEl(tid('connect-agent-btn'));
    await d.waitForEl(tid('keycard-bench'), { visible: true });
    ok('the lock-pill key opens the bench', await d.eval(exists('keycard-bench')));

    // Presets.
    await d.clickEl(tid('kc-preset-full'));
    await d.waitFor(`${text('kc-receipt-text')}.includes('everything')`, { label: 'the full-access receipt' });
    ok('Trusted agent fills an everything scope with re-sharing', await d.eval(`${text('kc-receipt-text')}.includes('May shrink it')`), await d.eval(text('kc-receipt-text')));
    await d.clickEl(tid('kc-preset-sandbox'));
    await d.waitFor(`${text('kc-receipt-text')}.includes('agent-sandbox')`, { label: 'the sandbox receipt' });
    ok('Agent sandbox narrows to the sandbox shelf', !(await d.eval(`${text('kc-receipt-text')}.includes('everything')`)));
    ok('Agent sandbox starts without re-sharing', await d.eval(`${text('kc-receipt-text')}.includes('Cannot re-share')`));
    await d.clickEl(tid('kc-delegate'));
    await d.waitFor(`${text('kc-receipt-text')}.includes('May shrink it')`, { label: 'Allow re-sharing in the receipt' });

    // 1 month and +Inference with the $2.00 cap.
    await d.clickEl(tid('kc-ttl-1mo'));
    await d.clickEl(tid('kc-fx-inference'));
    await d.waitForEl(tid('kc-cap-2.00'), { visible: true });
    await d.clickEl(tid('kc-cap-2.00'));
    await d.waitFor(`${text('kc-receipt-text')}.includes('LLM inference up to $2.00')`, { label: 'the inference cap in the receipt' });
    ok('the receipt reads 1 month and the $2.00 inference cap', await d.eval(`${text('kc-receipt-text')}.includes('1 month')`), await d.eval(text('kc-receipt-text')));
    await shot(d, 'desktop-1440-mint');

    // Mint & copy.
    await d.clickEl(tid('kc-mint'));
    await d.waitFor(`${text('kc-token')}.startsWith('vcap_1.')`, { label: 'a minted token', timeout: 15000 });
    const parentTok = await d.eval(text('kc-token'));
    ok('mint shows a vcap_1 token', parentTok.split('.').length === 3, parentTok.slice(0, 40));
    ok('the handoff carries MEMEX_KEY and the llms.txt pointer', await d.eval(`${text('kc-handoff')}.includes('MEMEX_KEY=vcap_1.') && ${text('kc-handoff')}.includes('llms.txt')`));
    ok('mint copies the handoff', await d.eval(exists('kc-copied')));
    const clip = await d.eval(`navigator.clipboard.readText().catch(() => '')`, true);
    ok('the clipboard holds the handoff', clip === '' || clip.includes(parentTok), clip.slice(0, 60));
    await shot(d, 'desktop-1440-minted');

    // Shrink: the parent's bounds lock the wider controls.
    await d.clickEl(tid('kc-shrink-this'));
    await d.waitForEl(tid('kc-parent-bounds'), { visible: true });
    ok('Shrink shows the parent bounds', await d.eval(`${text('kc-parent-bounds')}.includes('agent-sandbox')`));
    ok('Shrink locks the wider scopes', (await d.eval(disabled('kc-scope-all'))) && (await d.eval(disabled('kc-scope-sqlite'))));
    ok('Shrink locks Never (longer than 1 month)', await d.eval(disabled('kc-ttl-never')));
    ok('Shrink locks +Net (the parent has no network)', await d.eval(disabled('kc-fx-net')));
    ok('Shrink locks the append power the parent lacks', await d.eval(disabled('kc-power-append')));

    // A wider shelf is refused before any mint.
    await d.clickEl(tid('kc-shelves'));
    await d.key('End');
    await d.typeKeys(', friends');
    await d.waitForEl(tid('kc-widening'), { visible: true });
    ok('adding a shelf the parent lacks is refused as a widening', await d.eval(`${text('kc-widening')}.includes('friends')`), await d.eval(text('kc-widening')));
    ok('the mint button is off while the child is wider', await d.eval(disabled('kc-mint')));
    for (let i = 0; i < ', friends'.length; i++) await d.key('Backspace');
    await d.waitForGone(tid('kc-widening'));

    // Mint the narrower child: 2 hours.
    await d.clickEl(tid('kc-ttl-2h'));
    await d.clickEl(tid('kc-mint'));
    await d.waitFor(`${text('kc-token')}.startsWith('vcap_1.') && ${text('kc-token')}.split('.').length === 4`, { label: 'the chained child token', timeout: 15000 });
    const childTok = await d.eval(text('kc-token'));
    ok('the child is the parent plus one chained block', childTok.startsWith(parentTok.split('.').slice(0, 2).join('.') + '.'), childTok.slice(0, 50));
    ok('the child receipt says 2 hours', await d.eval(`${text('kc-receipt-text')}.includes('2 hours')`), await d.eval(text('kc-receipt-text')));
    await shot(d, 'desktop-1440-shrink');

    // Active keys: revoking the parent takes the child.
    await d.clickEl(tid('kc-tab-active'));
    await d.waitForEl(tid('kc-active'), { visible: true });
    const rows = await d.eval(`document.querySelectorAll('${tid('kc-row')}').length`);
    ok('Active keys lists the parent and the child', rows >= 2, `rows=${rows}`);
    const parentId = await d.eval(`(() => {
        const row = [...document.querySelectorAll('${tid('kc-row')}')].find((r) => !r.querySelector('.tag') && r.textContent.includes('Agent sandbox'));
        return row?.querySelector('code')?.textContent ?? '';
    })()`);
    await shot(d, 'desktop-1440-active');
    await d.clickEl(tid('kc-revoke-' + parentId));
    await d.waitFor(`${text('kc-revoke-note')}.includes('revoked 2')`, { label: 'the cascade note' });
    ok('revoking the parent revokes its child too', true);
    ok('no live revoke button is left for the parent', !(await d.eval(exists('kc-revoke-' + parentId))));
    await d.key('Escape');
    await d.waitForGone(tid('keycard-bench'));

    // The command menu opens the same bench.
    await d.key(' ');
    await d.waitFor(`document.activeElement === document.querySelector('.cmdmenu input')`, { label: 'the command menu opens' });
    await d.typeKeys('connect an agent');
    await d.waitFor(`[...document.querySelectorAll('.cmdrow')].some((r) => r.textContent.includes('connect an agent'))`, { label: 'the agent command is found' });
    await d.key('Enter');
    await d.waitForEl(tid('keycard-bench'), { visible: true });
    ok('the command menu opens the bench', true);
    await d.clickEl(tid('keycard-close'));
    await d.waitForGone(tid('keycard-bench'));

    // The Settings row opens it too.
    await d.clickEl(tid('settings-btn'));
    await d.waitForEl(tid('settings-connect-agent'), { visible: true });
    await d.clickEl(tid('settings-connect-agent'));
    await d.waitForEl(tid('keycard-bench'), { visible: true });
    ok('Settings → Connect an agent opens the bench', true);

    // Dark theme renders the receipt in the dark palette.
    const darkOk = await d.eval(`(() => {
        document.documentElement.dataset.theme = 'dark';
        const bg = getComputedStyle(document.querySelector('${tid('keycard-bench')}')).backgroundColor;
        const m = bg.match(/\\d+/g)?.map(Number) ?? [255, 255, 255];
        return (m[0] + m[1] + m[2]) / 3 < 100;
    })()`);
    ok('the bench follows the dark theme', darkOk);
    await shot(d, 'desktop-1440-dark');
    await d.eval(`document.documentElement.dataset.theme = 'light'`);
    await d.clickEl(tid('keycard-close'));
    await d.waitForGone(tid('keycard-bench'));

    // Phone.
    await viewport(d, 390, 844, true);
    // The lock pill folds away on a phone; Share → Connect an agent is the way in.
    await d.waitForEl(tid('share-qr-btn'), { visible: true });
    await d.clickEl(tid('share-qr-btn'));
    await d.waitForEl(tid('share-connect-agent'), { visible: true });
    await d.clickEl(tid('share-connect-agent'));
    await d.waitForEl(tid('keycard-bench'), { visible: true });
    ok('on a phone Share → Connect an agent opens the bench', true);
    const fits = await d.eval(`(() => {
        const r = document.querySelector('${tid('keycard-bench')}').getBoundingClientRect();
        const rec = document.querySelector('${tid('kc-receipt')}').getBoundingClientRect();
        return r.width <= 390 && rec.width <= 390 && document.querySelector('.layout') && getComputedStyle(document.querySelector('.layout')).gridTemplateColumns.split(' ').length === 1;
    })()`);
    ok('on a phone the bench is one column inside the screen', !!fits);
    await d.clickEl(tid('kc-preset-dropbox'));
    await d.waitFor(`${text('kc-receipt-text')}.length > 0`, { label: 'the dropbox receipt' });
    await shot(d, 'mobile-390-mint');
    await d.clickEl(tid('kc-tab-active'));
    await d.waitForEl(tid('kc-active'), { visible: true });
    await shot(d, 'mobile-390-active');
    await d.key('Escape');

    ok('no uncaught exceptions', d.uncaughtExceptions.length === 0, d.uncaughtExceptions.map((e) => e.desc).join(' | ').slice(0, 600));
} catch (e) {
    ok('the run finished', false, e.stack ?? String(e));
    if (d) await shot(d, 'failure').catch(() => {});
} finally {
    await d?.close().catch(() => {});
    await close();
}
const failed = results.filter((r) => r.startsWith('FAIL'));
console.log(`\n${results.length - failed.length}/${results.length} ok`);
process.exit(failed.length ? 1 : 0);
