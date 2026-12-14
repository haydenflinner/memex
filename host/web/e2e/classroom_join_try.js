// A new student joins with the wizard, start to finish (classroom
// dogfood 2026-12-10, P0): "Next" on step 1 did nothing because the QR
// library's default export was undefined in dev, and the dialog showed
// no error. Real presses on a real keeper and relay.
//
//   Edit → Join → I'm new here → name → Next → the keycard QR draws → "I saved
//   my keycard" → saved — next → handle → Claim it → "You're in, @jordan".
//   The name typed in step 1 stays the display name after the claim, and
//   presence uses it.
//
// r[verify app.qr.interop] r[verify app.join.qr-nonfatal] r[verify app.identity.keep-name]
// r[verify app.identity.presence-name]
//
//     node e2e/classroom_join_try.js
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';

const relay = await startRelay();
const keeper = await startKeeper(relay.url);
const { base: BASE, close: closeVite } = await serve();
const url = `${BASE}?relay=${relay.url}&library=${keeper.id}&home`;
const results = [];
const ok = (name, cond, detail = '') => {
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    console.log(results.at(-1));
};
const js = JSON.stringify;
const d = await Driver.launch();
// The first visible element matching `sel` whose text is `label` (or any
// text when label is null), as an expression for clickQuery.
const pick = (sel, label = null) =>
    `[...document.querySelectorAll(${js(sel)})].find((e) => e.offsetParent !== null && (${js(label)} === null || e.textContent.trim() === ${js(label)}))`;
const press = async (sel, label = null) => {
    await d.waitFor(`!!(${pick(sel, label)})`, { timeout: 20000, label: `${sel} ${label ?? ''}` });
    await d.clickQuery(pick(sel, label));
};
const h2 = () => d.eval(`document.querySelector('.wizcard h2')?.textContent.trim() ?? null`);

try {
    // A desktop window: the corner join door and the mode bar need the room.
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
    await d.boot(url);
    await d.waitFor(`__lit.network().connected`, { timeout: 120000, label: 'linked to the host' });

    // A new device reads first, and the reading view hides the corner
    // doors. Edit in the bar brings them back, the join door among them.
    await press('.db-mode-seg .rb.edit');
    await press('.famjoin');
    await press('.wizcard button', "I'm new here");
    await d.waitFor(`document.querySelector('.wizcard h2')?.textContent.includes('call you')`, { timeout: 10000, label: 'name step' });
    await d.clickQuery(`document.querySelector('.wizcard input')`);
    await d.typeKeys('Jordan Patel');
    await press('.wizcard button.go', 'Next');
    await d.waitFor(`document.querySelector('.wizcard h2')?.textContent.includes('keycard')`, { timeout: 30000, label: 'keycard step' }).catch(() => {});
    ok('Next on the name step reaches the keycard step', /keycard/.test((await h2()) ?? ''), await h2());
    await d.waitFor(`(document.querySelector('.wizcard img.qr')?.src ?? '').startsWith('data:image/png')`, { timeout: 15000, label: 'keycard QR' }).catch(() => {});
    ok('the keycard QR draws', (await d.eval(`(document.querySelector('.wizcard img.qr')?.src ?? '').startsWith('data:image/png')`)) === true,
        (await d.eval(`document.querySelector('[data-testid=keycard-qr-error]')?.textContent ?? 'no image, no error'`)));

    await d.clickQuery(`document.querySelector('.wizcheck input')`);
    await press('.wizcard button.go', 'saved — next');
    await d.waitFor(`document.querySelector('.wizcard h2')?.textContent.includes('handle')`, { timeout: 10000, label: 'handle step' });
    await d.clickQuery(`document.querySelector('.wizcard input')`);
    await d.typeKeys('jordan');
    await press('.wizcard button.go', 'Claim it');
    await d.waitFor(`(document.querySelector('.wizcard h2')?.textContent ?? '').startsWith("You're in")`, { timeout: 30000, label: 'claimed' }).catch(() => {});
    ok('the claim lands on "You\'re in, @jordan"', (await h2()) === "You're in, @jordan", await h2());

    const self = await d.eval(`__lit.presence?.()?.self?.name ?? null`);
    ok('presence keeps the typed name after the claim', self === 'Jordan Patel', js(self));
} catch (e) {
    ok('suite ran to the end', false, e?.stack ?? String(e));
    try {
        console.log(`status: ${await d.eval('__lit.status')}`);
        const door = `JSON.stringify({ w: innerWidth, shell: document.querySelector('.shell')?.className, doors: !!document.querySelector('.doors'),
            doorsShown: !!document.querySelector('.doors')?.offsetParent, join: [...document.querySelectorAll('.famjoin')].map((e) => !!e.offsetParent),
            wizard: !!document.querySelector('.wizcard'), library: __lit.network().libraryConnected ?? null, person: __lit.network().person ?? null })`;
        console.log(`door: ${await d.eval(door)}`);
        for (const l of (d.consoleErrors ?? []).slice(-6)) console.log(`! ${l}`);
    } catch {}
} finally {
    await d.close().catch(() => {});
    await closeVite();
    keeper.stop();
    relay.stop();
}
const failed = results.filter((r) => r.startsWith('FAIL'));
console.log(`\n${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);
