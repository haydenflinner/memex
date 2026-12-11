// Creation-tape NLE: script a page's making (including a wrong path,
// a card added then deleted), snapshot the tape, scan the rushes for
// the dead span, write a director's cut over it, and watch the stage
// swallow the range behind a card while a caption drops.
//
// r[verify edittape.card] r[verify edittape.stage] r[verify edittape.cut.skip]
// r[verify edittape.cut.note] r[verify edittape.cut.write] r[verify edittape.scan]
//
//     node e2e/editcut_try.js
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
const { base: BASE, close: closeVite } = await serve();

let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const driver = await Driver.launch();
try {
    await driver.boot(BASE);
    await driver.openPage(`editcut-${Date.now() % 100000}`);

    // -- the making-of: bursts ≥400ms apart so tape_chunks splits them,
    //    with a wrong path in the middle (card added, then deleted).
    const add = (text, y) =>
        driver.eval(
            `(() => { __lit.doc.addCard(60, ${y}, 420, 'code', ${JSON.stringify(text)}); __lit.doc.dirty(); __lit.syncCards(); return __lit.cards.find((c) => c.text === ${JSON.stringify(text)})?.id; })()`,
        );
    const c1 = await add('let x = 1', 60);
    check('first card got an id', !!c1, String(c1));
    await sleep(800);
    await driver.eval(`__lit.doc.spliceCard(${JSON.stringify(c1)}, 8, 0, ' + 9'); __lit.doc.dirty(); __lit.syncCards()`);
    await sleep(800);
    const wrong = await add('fn wrong_path() { 666 }', 200);
    await sleep(800);
    await driver.eval(`__lit.doc.deleteCard(${JSON.stringify(wrong)}); __lit.doc.dirty(); __lit.syncCards()`);
    await sleep(800);
    await add('fn keep() { 1 }', 320);
    await sleep(800);

    // -- the tape: snapshot the page's own oplog -------------------------
    await driver.eval('__lit.doc.flush()');
    await driver.eval('__lit.snapshotPageTape()');
    const tapeIdx = await driver.waitFor(
        `__lit.cards.findIndex((c) => c.kind === 'prose' && c.text.trimStart().startsWith('// edittape'))`,
        { timeout: 8000, label: 'edittape card landed' },
    );
    check('creation tape written', tapeIdx >= 0);

    // -- the rushes: every burst's doc state, dead spans flagged ---------
    const scan = await driver.eval('__lit.tapeScan()', true, 60000);
    console.log('    scan rows:', JSON.stringify(scan?.rows));
    check('scan ran over the chunks', !!scan && scan.rows.length >= 5, `rows=${scan?.rows?.length}`);
    const dead = scan?.dead?.[0];
    check('the wrong path reads as a dead span', !!dead, JSON.stringify(scan?.dead));

    // -- the cut: swallow the dead span, caption the first landing -------
    const cutRes = await driver.eval(
        `__lit.cutTape(undefined, { skips: [{ a: ${dead.a}, b: ${dead.b}, text: 'wrong path — grid collision, reverted' }], notes: [{ at: 1, text: 'the first card lands' }] })`,
        true,
    );
    check('cut written onto the card', !!cutRes && cutRes.dirs.length === 2, JSON.stringify(cutRes));
    const cardText = await driver.eval(`__lit.cards[${tapeIdx}].text`);
    check('dir lines ride the card text', /s \d+-\d+ — wrong path/.test(cardText) && /n 1 /.test(cardText), cardText.split('\n').slice(0, 4).join(' | '));

    // -- the film: open the stage, watch the cut play --------------------
    await driver.eval('__lit.openStage()', true);
    await driver.waitFor('__lit.stage && __lit.stage.i >= 1', { timeout: 15000, label: 'stage mounted' });
    check('the stage mounts the replica', true);
    // the caption lands on chunk 1, a small tape, so wait through the
    // first bursts; it shows ~4.5s once chunk 1 applies
    const sawNote = await driver.holds(`__lit.stage.note && __lit.stage.note.includes('first card')`, { timeout: 8000, interval: 60 });
    check('the caption drops on its chunk', sawNote);
    const sawCard = await driver.holds(`__lit.stage.card && __lit.stage.card.includes('wrong path')`, { timeout: 8000, interval: 60 });
    check('the wrong path is swallowed behind a card', sawCard);
    const landed = await driver.holds(`__lit.stage.done`, { timeout: 15000 });
    check('the tape plays to done', landed);
    const wrongThere = await driver.eval(`__lit.cards.some((c) => (c.text || '').includes('wrong_path'))`);
    check('the skipped content never surfaces', !wrongThere);
    const keepThere = await driver.eval(`__lit.cards.some((c) => (c.text || '').includes('fn keep'))`);
    check('the kept edits land', keepThere);

    // -- the editor: cut mode flags + EDL state ride __lit.stage ---------
    await driver.eval('__lit.stageEdit(true)');
    const editing = await driver.settle(`__lit.stage.edit`, true, { timeout: 4000 });
    check('cut mode toggles on', editing === true);
    check('the EDL came up on the stage', (await driver.eval('__lit.stage.dirs.length')) === 2);
    await driver.eval('__lit.stageEdit(false)');

    // -- back out: the origin page carries the written cut ---------------
    await driver.eval('__lit.exitStage()', true);
    await driver.waitFor('!__lit.stage', { timeout: 10000, label: 'stage exited' });
    const originText = await driver.eval(`__lit.cards.find((c) => c.kind === 'prose' && c.text.trimStart().startsWith('// edittape'))?.text ?? ''`);
    check('the cut persisted on the page', /s \d+-\d+ — wrong path/.test(originText));

    const errs = (driver.consoleErrors ?? []).filter((e) => !/WebGPU|webgpu|favicon|7347|fonts/i.test(e));
    if (errs.length) console.log('CONSOLE ERRORS:', errs.slice(0, 4));
} finally {
    driver.close();
    closeVite();
}
process.exitCode = ok ? 0 : 1;
