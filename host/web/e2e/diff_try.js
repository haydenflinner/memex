// Diff-panel E2E (@pierre/diffs, app.review): the three review
// surfaces —
//  1. merge: pulling an upstream edit that interleaves a card opens
//     the ⇄ review; `resolveMerge` writes a side in and clears the
//     flag;
//  2. pin: a drifted include diffs the pinned module against the fresh
//     one, and accept rewrites `use "dep@H"`;
//  3. history: a stored patchset diffs against the live page,
//     read-only.
// Usage: node diff_try.js
// r[verify app.review]
import { Driver, eventually, settled } from './drive.js';
import { serve } from './serve.js';
const { base: BASE, close: closeVite } = await serve();
const driver = await Driver.launch();
const results = [];
const ok = (name, cond) => results.push(`${cond ? 'ok' : 'FAIL'} ${name}`);

const cardText = (id) =>
    driver.eval(`__lit.doc.cards().find(c=>c.id==='${id}').text`, true);
/// The Pierre custom element, mounted inside `.dvmount` with its own
/// shadow root.
const PIERRE = `!!document.querySelector('.dvmount diffs-container')`;

try {
    await driver.boot(BASE);
    await driver.openPage('diff-e2e');
    const card = await driver.eval(`__lit.doc.page.addCard(40, 40, 360, 'code', '')`, true);
    await driver.eval(`__lit.syncCards()`, true);

    // -- 1. merge surface ----------------------------------------------
    // A patchset merge can't interleave (the doc already knows its own
    // rewound ops), the real conflict path is `pullUpstream`: branch
    // the page, push a different rewrite of `a = 1` into the parent
    // doc, edit ours, then pull — the parent's op is foreign.
    await driver.eval(`__lit.doc.page.spliceCard('${card}', 0, 0, 'let a = 1;\\n')`, true);
    await driver.eval(`__lit.branch()`, true);
    // We land on '<page>-branch'; the parent id rides meta.parent.
    const parentId = await driver.eval(
        `__lit.doc.page.metaGet('parent').slice(0, __lit.doc.page.metaGet('parent').indexOf('@'))`,
        true,
    );
    ok('branched with an upstream', !!parentId);
    // Same char, different values: upstream writes 7, we write 9.
    // (The fork is byte-identical, so the splice index is the same on
    // both sides.)
    await driver.eval(
        `(() => { const c = __lit.doc.cards().find(c=>c.id==='${card}');
            const i = c.text.indexOf('a = ') + 'a = '.length;
            return __lit.spliceDoc(${JSON.stringify(parentId)}, '${card}', i, 1, '7'); })()`,
        true,
    );
    await driver.eval(
        `(() => { const c = __lit.doc.cards().find(c=>c.id==='${card}');
            const i = c.text.indexOf('a = ') + 'a = '.length;
            __lit.doc.page.spliceCard('${card}', i, 1, '9'); })()`,
        true,
    );
    // The whole-document merge: a plain pull on a fork opens the card
    // review (upstream_pull_try.lina), which never interleaves.
    await driver.eval(`__lit.pullMerge()`, true);
    await driver.waitFor(`__lit.mergeConflicts().length === 1`, { timeout: 10000, label: 'one interleave' });
    // The ⇄ chip opens the merge review (and still centers the card).
    await driver.eval(`document.querySelector('.patchchip.warn').click()`, true);
    const dv = await settled(
        async () => await driver.eval(`__lit.diffView`, true),
        (v) => v?.kind === 'merge',
        { timeout: 10000 },
    );
    ok('⇄ chip opens the merge review', dv?.kind === 'merge');
    ok('merge review mounts pierre',
        // first mount pays the lazy @pierre/diffs chunk + shiki warm
        await driver.holds(PIERRE, { timeout: 30000 }));
    ok('apply waits for every region',
        await driver.eval(`!!document.querySelector('.dvbtn.go')?.disabled`, true));
    // 'ours' is the text this branch carried into the merge, `a = 9`.
    await driver.eval(`__lit.resolveMerge('${card}', 'ours')`, true);
    const resolvedText = await cardText(card);
    ok('resolveMerge writes the picked side', resolvedText === 'let a = 9;\n');
    const mc = await driver.eval(`__lit.mergeConflicts()`, true);
    if (mc.length) console.log('  diag: mergeConflicts', JSON.stringify(mc), '| card', JSON.stringify(resolvedText), '| sides', JSON.stringify(await driver.eval(`__lit.mergeSides()`, true)));
    ok('interleave flag clears', mc.length === 0);
    ok('review closes on last apply', (await driver.eval(`__lit.diffView`, true)) === null);

    // -- 2. pin surface -------------------------------------------------
    // Two fabricated module blobs ride `mod:` keys exactly like a real
    // pin's (fetchPageSource resolves a `name@hash` spelling to them).
    // The `use` line in the card carries the OLD hash; the review diffs
    // OLD's module against NEW's before the line may move.
    const OLD = 'a'.repeat(64), NEW = 'b'.repeat(64);
    await driver.eval(`(async () => {
        const m = await __lit.mod('page');
        const enc = new TextEncoder();
        await m.idbPut('mod:${OLD}', await m.packBlob(enc.encode('let dep = 1;\\n')));
        await m.idbPut('mod:${NEW}', await m.packBlob(enc.encode('let dep = 2;\\n')));
    })()`, true);
    await driver.eval(
        `(() => { const c = __lit.doc.cards().find(c=>c.id==='${card}');
            __lit.doc.page.spliceCard('${card}', 0, c.text.length, 'use "dep@${OLD}";\\nlet x = 1;\\n');
            __lit.syncCards(); })()`,
        true,
    );
    // What the `● drifted` badge sends through pinReview.open.
    await driver.eval(`__lit.openPin({ kind: 'drift', name: 'dep@${OLD}', hash: '${NEW}' })`, true);
    const pv = await settled(
        async () => await driver.eval(`__lit.diffView`, true),
        (v) => v?.kind === 'diff',
        { timeout: 10000 },
    );
    ok('pin review opens as a diff', pv?.kind === 'diff' && pv.applies);
    ok('pin review mounts pierre', await driver.holds(PIERRE, { timeout: 20000 }));
    // Accept rewrites the `use` line to the fresh pin.
    await driver.eval(`document.querySelector('.dvbtn.go')?.click()`, true);
    ok('accept repins the use line', (await cardText(card)).includes(`dep@${NEW}`));
    ok('pin review closes', (await driver.eval(`__lit.diffView`, true)) === null);

    // -- 3. history surface ---------------------------------------------
    // A forked patchset stashes 'main'; its stored bytes reconstruct
    // through PageHandle.load, then diff against the live page.
    // Read-only: no apply row.
    await driver.eval(`__lit.forkPatch('hist')`, true);
    await eventually(async () => (await driver.eval(`__lit.patchBranch`, true)) === 'hist');
    // Give 'hist' an edit so stored-vs-now isn't an empty diff.
    await driver.eval(
        `(() => { const c = __lit.doc.cards().find(c=>c.id==='${card}');
            __lit.doc.page.spliceCard('${card}', c.text.length, 0, 'let later = 2;\\n'); })()`,
        true,
    );
    const mainKey = await driver.eval(
        `(async () => (await __lit.listPatches()).find(p => p.name === 'main')?.key)()`,
        true,
    );
    ok('a stored patchset exists', !!mainKey);
    await driver.eval(`(async () => {
        const m = await __lit.mod('page');
        const bytes = await m.readPatch(${JSON.stringify(mainKey)});
        __lit.diffBytesVsNow(bytes, '⎇ main');
    })()`, true);
    const hv = await settled(
        async () => await driver.eval(`__lit.diffView`, true),
        (v) => v?.kind === 'diff',
        { timeout: 10000 },
    );
    ok('history review opens as a diff', hv?.kind === 'diff');
    ok('history review is read-only', hv?.applies === false);
    ok('history review mounts pierre', await driver.holds(PIERRE, { timeout: 20000 }));
    await driver.eval(`__lit.closeDiff()`, true);
    ok('close clears the panel', (await driver.eval(`__lit.diffView`, true)) === null);
} catch (e) {
    results.push(`FAIL threw: ${e instanceof Error ? e.message : e}`);
} finally {
    console.log(results.join('\n'));
    await driver.close?.();
    closeVite();
    process.exit(results.some((r) => r.startsWith('FAIL')) ? 1 : 0);
}
