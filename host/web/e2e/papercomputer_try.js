// The paper computer, end to end in a browser: Typst pixels of the real
// print sheet -> Chrome's fake camera -> getUserMedia -> the tag worker ->
// `host::tags()` -> paper-kit -> a press on the `papercomputer` page.
//
// The film shows sheet 1 on a table. A finger covers tag 60 (confetti) for
// a second and a half of every seven. The checks:
//
//   1. all sixteen tags of the sheet are read through the camera;
//   2. a cover with no sound is a hover: no press;
//   3. a cover and a tap heard by the microphone is one press of tag 60,
//      and the page fires its confetti;
//   4. the camera stops when the page stops reading.
//
// The microphone is mocked (`__lit.micIn.mock`): Chrome's fake microphone
// beeps on its own clock and can not be made to tap on cue. The camera
// path is the real one.
//
//     node e2e/papercomputer_try.js [evidence dir]
// r[verify game.tags.ask]
// r[verify game.tags.frame]
// r[verify game.tags.field]
// r[verify game.tags.detect]
// r[verify game.mic.peak]
import { mkdtempSync, mkdirSync, writeFileSync, copyFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';
import { makePaperFixture, SHEET1_IDS } from './papercomputer_fixture.ts';

const dir = mkdtempSync(join(tmpdir(), 'papercomputer-'));
const evidence = process.argv[2] ?? '/tmp/papercomputer-evidence';
mkdirSync(evidence, { recursive: true });
const fixture = makePaperFixture(dir);
copyFileSync(fixture.sheet, join(evidence, 'sheet.png'));
copyFileSync(fixture.covered, join(evidence, 'covered.png'));

const { base, close } = await serve();
const d = await Driver.launch({
    args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream', '--autoplay-policy=no-user-gesture-required', '--mute-audio', `--use-file-for-fake-video-capture=${fixture.path}`],
});
let failed = false;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) failed = true;
};
const ev = (e) => d.eval(e, true);
const tags = async () => JSON.parse(await ev(`JSON.stringify(__lit.tags.state())`));
// the sample comes back as a Float64Array, which crosses to node as a plain object
const sample = async (paths) => ev(`__lit.game.simCall('gameSample', 0, ${JSON.stringify(JSON.stringify(paths))}).then((v) => Array.from(v))`);
const QUIET = { hz: 0, level: 0.01, on: true, peak: 0.004, click: 0.002 };
const TAP = { hz: 0, level: 0.05, on: true, peak: 0.6, click: 0.5 };
const shot = async (name) => writeFileSync(join(evidence, name), Buffer.from((await d.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
const sees60 = `__lit.tags.state().ids.includes(60)`;
// a cover: tag 60 gone while the rest of the sheet is in view
const covered = `(() => { const ids = __lit.tags.state().ids; return ids.length >= 12 && !ids.includes(60); })()`;

try {
    // a window large enough that the evidence shots show the whole field
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1500, height: 1000, deviceScaleFactor: 1, mobile: false });
    await d.boot(base, { bundle: true });
    await d.openPage('papercomputer');
    await ev(`__lit.micIn.mock(${JSON.stringify(QUIET)})`);
    await ev(`__lit.game.start()`);
    await d.waitFor(`__lit.game.frames() > 10`, { timeout: 30000, label: 'the page runs' });

    // 1. the camera, the worker, the detector
    await d.waitFor(`__lit.tags.state().camera === 'own' && __lit.tags.state().frames > 5 && ${sees60}`, { timeout: 30000, label: 'tags read through the camera' });
    const s = await tags();
    check('the page opened this device\'s camera', s.camera === 'own' && !s.error, JSON.stringify(s));
    check('all sixteen tags of sheet 1 are read', SHEET1_IDS.every((id) => s.ids.includes(id)) && s.ids.length === SHEET1_IDS.length, `ids ${s.ids}`);
    console.log(`  info ${s.size?.join('x')} frame, ${s.ms.toFixed(1)} ms a frame in the worker`);
    await shot('rest.png');

    // 2. the first cover the page sees: no sound, so no press. (The film
    // loops, so the page may have met the sheet only a moment before this
    // cover. Either way, a silent cover must not press.)
    await d.waitFor(covered, { timeout: 20000, label: 'a finger covers tag 60' });
    await d.waitFor(sees60, { timeout: 10000, label: 'the finger lifts' });
    const [hoverPresses, hoverTaps] = await sample(['w.desk.presses', 'w.desk.taps']);
    check('a cover with no sound is not a press', hoverPresses === 0 && hoverTaps === 0, `presses ${hoverPresses}, taps ${hoverTaps}`);

    // 3. the next cover, with a tap
    await d.waitFor(covered, { timeout: 20000, label: 'a finger covers tag 60 again' });
    const t0 = Date.now();
    await ev(`__lit.micIn.mock(${JSON.stringify(TAP)})`);
    await elapse(50, 'the tap lasts three game frames');
    await ev(`__lit.micIn.mock(${JSON.stringify(QUIET)})`);
    await d.waitFor(`__lit.game.simCall('gameSample', 0, '["w.desk.presses"]').then((v) => v[0] >= 1)`, { timeout: 3000, label: 'the press' });
    const ms = Date.now() - t0;
    const [presses, last, taps, poof] = await sample(['w.desk.presses', 'w.desk.last', 'w.desk.taps', 'w.poof']);
    check('a cover and a tap is one press of tag 60', presses === 1 && last === 60 && taps === 1, `presses ${presses}, last ${last}, taps ${taps}`);
    check('the page fires its confetti', poof > 0, `poof ${poof}`);
    console.log(`  info tap to press, as this script saw it: ${ms} ms`);
    await shot('pressed.png');
    await d.waitFor(sees60, { timeout: 10000, label: 'the finger lifts again' });
    await elapse(600, 'the button comes up and nothing more fires');
    const [after] = await sample(['w.desk.presses']);
    check('the lift fires nothing more', after === 1, `presses ${after}`);

    // a dev machine with no local assistant or diff service logs their
    // failed health probes: those are not this page's
    const errors = d.consoleErrors.filter((e) => !/\/health\b/.test(e));
    check('no console error', errors.length === 0, errors.join('\n'));

    // 4. the page stops: the camera goes off by itself
    await ev(`__lit.game.stop()`);
    await d.waitFor(`!__lit.game.on() && __lit.tags.state().camera === 'none'`, { timeout: 15000, label: 'camera off after the page stops' });
    check('the camera stops when no page reads it', true);
    console.log(`papercomputer: Typst pixels -> getUserMedia -> tag worker -> host::tags() -> paper-kit -> press; evidence ${evidence}`);
} catch (e) {
    check('run completed', false, String(e?.message ?? e).slice(0, 400));
    console.error('tags:', await ev(`JSON.stringify(__lit.tags.state())`).catch(() => null));
    console.error('game:', await ev(`JSON.stringify({on: __lit.game.on(), frames: __lit.game.frames(), prims: __lit.game.prims(), log: __lit.game.log().slice(-4)})`).catch(() => null));
    console.error('browser console:', d.consoleErrors.slice(0, 8));
    await shot('failed.png').catch(() => {});
} finally {
    await d.close();
    await close();
    rmSync(dir, { recursive: true, force: true });
}
process.exit(failed ? 1 : 0);
