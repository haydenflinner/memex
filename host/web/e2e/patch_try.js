// Patchset E2E. Jj-style named per-page branches:
//  1. the ⎇ chip opens the picker; typing a new name + ⏎ forks;
//  2. switching stashes the outgoing tip and restores the target,
//     nothing is lost either direction;
//  3. merge lands the other branch's edits (undoable);
//  4. `=name` renames; ✕ deletes a stored patchset.
// Usage: node patch_try.js
import { Driver, eventually, settled } from './drive.js';
import { serve } from './serve.js';
const { base: BASE, close: closeVite } = await serve();
const driver = await Driver.launch();
const results = [];
const ok = (name, cond) => results.push(`${cond ? 'ok' : 'FAIL'} ${name}`);

/// Open the patchset picker via the chrome chip.
async function openPatchMenu() {
    await driver.eval(`document.querySelector('.patchchip').click()`, true);
    await driver.holds(`!!document.querySelector('.patchmenu') && document.activeElement?.closest('.patchmenu') != null`, { timeout: 3000 });
}
/// Pick the menu row whose text contains `frag`.
async function pickRow(frag) {
    await driver.eval(
        `[...document.querySelectorAll('.patchmenu .pgrow')]
            .find(b => b.textContent.includes(${JSON.stringify(frag)}))?.click()`,
        true,
    );
}
const cardText = (id) =>
    driver.eval(`__lit.doc.cards().find(c=>c.id==='${id}').text`, true);

try {
    await driver.boot(BASE);
    await driver.openPage('patch-e2e');
    const card = await driver.eval(`__lit.doc.page.addCard(40, 40, 360, 'code', '')`, true);
    await driver.eval(`__lit.syncCards()`, true);
    ok('starts on main', (await driver.eval(`__lit.patchBranch`, true)) === 'main');

    // -- 1. fork via the picker: type a new name, Enter --------------
    await driver.eval(`__lit.doc.page.spliceCard('${card}', 0, 0, 'let on_main = 1;\\n')`, true);
    await openPatchMenu();
    ok('picker opens', await driver.eval(`!!document.querySelector('.patchmenu')`, true));
    ok('main row is checked out', await driver.eval(
        `[...document.querySelectorAll('.patchmenu .pgrow')].some(b => b.textContent.includes('checked out'))`,
        true));
    await driver.type('exp');
    await driver.key('Enter');
    ok('fork switches to exp', await eventually(async () => (await driver.eval(`__lit.patchBranch`, true)) === 'exp'));
    const patches = await driver.eval(`__lit.listPatches()`, true);
    ok("fork stashes 'main' snapshot", patches.some((p) => p.name === 'main'));

    // -- 2. diverge on exp, switch back to main ----------------------
    await driver.eval(`__lit.doc.page.spliceCard('${card}', 0, 0, 'let on_exp = 2;\\n')`, true);
    await openPatchMenu();
    await pickRow('main');
    ok('switch returns to main', await eventually(async () => (await driver.eval(`__lit.patchBranch`, true)) === 'main'));
    ok('main content restored', (await cardText(card)).includes('on_main'));
    ok('exp stash kept', (await driver.eval(`__lit.listPatches()`, true)).some((p) => p.name === 'exp'));

    // -- 3. merge exp into main --------------------------------------
    await openPatchMenu();
    await driver.eval(
        `[...document.querySelectorAll('.patchmenu li')]
            .find(li => li.textContent.includes('exp'))
            ?.querySelector('button[title^="merge"]')?.click()`,
        true,
    );
    const merged = await settled(async () => await cardText(card), (merged) => merged.includes('on_main') && merged.includes('on_exp'));
    ok('merge brings the exp line', merged.includes('on_main') && merged.includes('on_exp'));
    ok('clean merge shows no interleave badge',
        !(await driver.eval(`!!document.querySelector('.patchchip.warn')`, true)));

    // -- 3b. an interleaved card is flagged ---------------------------
    // Fork 'side' off the merged tip, then let both sides rewrite the
    // same `= 1` char differently, the merge result matches neither.
    await openPatchMenu();
    await driver.type('side');
    await driver.key('Enter');
    ok('forked side', await eventually(async () => (await driver.eval(`__lit.patchBranch`, true)) === 'side'));
    await driver.eval(
        `(() => { const c = __lit.doc.cards().find(c=>c.id==='${card}');
            const i = c.text.indexOf('on_main = 1') + 'on_main = '.length;
            __lit.doc.page.spliceCard('${card}', i, 1, '7'); })()`,
        true,
    );
    await openPatchMenu();
    await pickRow('main');
    await driver.waitFor(`__lit.patchBranch === 'main'`, { timeout: 10000, label: 'back on main' });
    await driver.eval(
        `(() => { const c = __lit.doc.cards().find(c=>c.id==='${card}');
            const i = c.text.indexOf('on_main = 1') + 'on_main = '.length;
            __lit.doc.page.spliceCard('${card}', i, 1, '9'); })()`,
        true,
    );
    await openPatchMenu();
    await driver.eval(
        `[...document.querySelectorAll('.patchmenu li')]
            .find(li => li.textContent.includes('side'))
            ?.querySelector('button[title^="merge"]')?.click()`,
        true,
    );
    const interleaved = await settled(async () => await cardText(card), (interleaved) => !interleaved.includes('on_main = 7;') && !interleaved.includes('on_main = 9;'));
    ok('interleave lands neither side verbatim',
        !interleaved.includes('on_main = 7;') && !interleaved.includes('on_main = 9;'));
    ok('interleave badge appears',
        await driver.eval(
            `document.querySelector('.patchchip.warn')?.textContent.includes('1 interleaved') ?? false`,
            true));
    // pan away first, `view()` is a deferred doc field, so assert on
    // the card's screen position: off-center before, ~centered after
    await driver.eval(`__lit.setView(9000, 9000, 0.5)`, true);
    const offCenter = await driver.eval(
        `(() => { const c = __lit.doc.cards().find(c=>c.id==='${card}');
            const [sx, sy] = __lit.p2s(c.x + c.w / 2, c.y + 40);
            return Math.hypot(sx - innerWidth / 2, sy - innerHeight / 2); })()`,
        true,
    );
    await driver.eval(`document.querySelector('.patchchip.warn').click()`, true);
    const centered = await driver.settle(
        `(() => { const c = __lit.doc.cards().find(c=>c.id==='${card}');
            const [sx, sy] = __lit.p2s(c.x + c.w / 2, c.y + 40);
            return Math.hypot(sx - innerWidth / 2, sy - innerHeight / 2); })()`,
        (v) => v < 200,
        { timeout: 3000 },
    );
    ok('⇄ chip centers a flagged card', centered < 200 && centered < offCenter);

    // -- 4. rename + delete ------------------------------------------
    await openPatchMenu();
    // select the exp row, then `=exp2` + Enter renames it
    await driver.eval(
        `[...document.querySelectorAll('.patchmenu .pgrow')]
            .findIndex(b => b.textContent.includes('exp'))`,
        true,
    ).then(async (i) => {
        for (let k = 0; k < i; k++) await driver.key('ArrowDown');
    });
    await driver.type('=exp2');
    await driver.key('Enter');
    const after = await settled(async () => await driver.eval(`__lit.listPatches()`, true), (after) => after.some((p) => p.name === 'exp2') && !after.some((p) => p.name === 'exp'));
    ok('=name renames a stored patchset', after.some((p) => p.name === 'exp2') && !after.some((p) => p.name === 'exp'));

    await driver.eval(
        `[...document.querySelectorAll('.patchmenu li')]
            .find(li => li.textContent.includes('exp2'))
            ?.querySelector('button[title^="delete"]')?.click()`,
        true,
    );
    ok('✕ deletes a stored patchset',
        await eventually(async () => !(await driver.eval(`__lit.listPatches()`, true)).some((p) => p.name === 'exp2')));
    await driver.key('Escape');
} finally {
    console.log(results.join('\n'));
    await driver.close?.();
    closeVite();
    process.exit(results.some((r) => r.startsWith('FAIL')) ? 1 : 0);
}
