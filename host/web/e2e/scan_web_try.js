// The paper scanner in a plain browser, with no Android shell. Chrome's
// fake camera plays the scan fixture (host/android/scan-fixture.mjs): a
// white sheet in perspective on a dark table, with known corners. Every
// step is real input.
//
//  1. The toolbar's ＋ opens the here menu. Its "scan" row opens the
//     scanner, aimed at this page as a plate.
//  2. A press on "scan" captures a frame. The proposed corners must sit
//     within TOL px of the fixture's corners.
//  3. "use scan" lands the flattened sheet on this page as a plate. The
//     stored image must be the sheet: paper-bright near each of its
//     corners, and about the sheet's aspect.
//  4. SPC, "scan paper", ⏎ runs the `media.scan` command. "scan" is
//     pressed as soon as the camera stream exists, before the video shows
//     a frame: the capture must wait for the picture, not scan black.
//     The sheet goes to quick-notes this time, as an image card.
//  5. A script cannot open the camera: `media.scan` refuses an untrusted
//     run.
//
//     node e2e/scan_web_try.js [shotDir]
//     LIT_CSP=1 node e2e/scan_web_try.js   # under the production CSP
//
// r[verify app.paper-scan]
// r[verify app.paper-scan.open]
// r[verify app.paper-scan.corners]
// r[verify app.paper-scan.lands]
// r[verify app.paper-scan.here]
// r[verify app.paper-scan.capture]
// r[verify app.cmd.script-refused]
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';
import { makeScanFixtureY4m } from '../../android/scan-fixture.mjs';

/// Corner tolerance in fixture pixels (the frame is 1280×960). The
/// detector works on a 448 px copy, about 2.9 source px per step, and
/// lands within 3 px of each corner in node, before and after the 4:2:0
/// round trip. 12 px is the bound test/pagescan.test.ts uses.
const TOL = 12;

const shots = process.argv[2] ?? '';
const dir = mkdtempSync(join(tmpdir(), 'scan-web-'));
const fixture = makeScanFixtureY4m(join(dir, 'scan-fixture.y4m'));

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch({
    args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream', `--use-file-for-fake-video-capture=${fixture.path}`],
});
const ev = (e) => d.eval(e, true);
const shot = async (name) => {
    if (!shots) return;
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`${shots}/${name}.png`, Buffer.from(s.data, 'base64'));
};
const state = () => ev(`window.__ninaScanState ? __ninaScanState() : null`);

/// The scanner is open with a camera stream. With `frames`, also wait
/// until the video has a size, as a person waits for the picture.
async function scannerLive(label, { frames = true } = {}) {
    await d.waitFor(`!!(window.__ninaScanState && __ninaScanState().open && __ninaScanState().live)`, { timeout: 15000, label: `${label}: scanner open with a stream` });
    if (!frames) return null;
    return d.waitFor(
        `(() => { const v = document.querySelector('.scanvideo'); return v && v.videoWidth && v.videoHeight ? [v.videoWidth, v.videoHeight] : false; })()`,
        { timeout: 15000, label: `${label}: camera frames` },
    );
}

/// Press "scan" and wait for the corner review; the worst corner's
/// distance from the fixture's, in fixture pixels.
async function captureAndMeasure(label) {
    await d.clickEl('[data-scan-capture]');
    await d.waitFor(`window.__ninaScanState && __ninaScanState().mode === 'adjust'`, { timeout: 15000, label: `${label}: corner review` });
    const s = await state();
    const sx = s.frameWidth / fixture.width;
    const sy = s.frameHeight / fixture.height;
    const errs = s.corners.map((p, i) => Math.hypot(p.x / sx - fixture.corners[i][0], p.y / sy - fixture.corners[i][1]));
    return { s, errs, worst: Math.max(...errs) };
}

/// The bytes behind a card's `image MIME TOKEN` line, decoded in the page:
/// size, and the luminance 6% in from each corner of the image.
const imageProbe = (cardExpr) => ev(`(async () => {
    const c = ${cardExpr};
    const m = c && /(?:^|\\n)image\\s+(\\S+)\\s+(\\S+)/.exec(c.text);
    if (!m) return null;
    const bytes = (await __lit.mod('media')).dataBytes(m[2]);
    if (!bytes) return { mime: m[1], bytes: 0 };
    const bmp = await createImageBitmap(new Blob([bytes], { type: m[1] }));
    const cv = new OffscreenCanvas(bmp.width, bmp.height);
    const g = cv.getContext('2d');
    g.drawImage(bmp, 0, 0);
    const lum = [[0.06, 0.06], [0.94, 0.06], [0.94, 0.94], [0.06, 0.94]].map(([u, v]) => {
        const p = g.getImageData(Math.round(u * (bmp.width - 1)), Math.round(v * (bmp.height - 1)), 1, 1).data;
        return Math.round(0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2]);
    });
    return { mime: m[1], bytes: bytes.length, w: bmp.width, h: bmp.height, lum, kind: c.kind };
})()`);

// The sheet's own aspect, from the fixture's corners: mean of the two
// horizontal edges over the mean of the two vertical ones.
const edge = (a, b) => Math.hypot(fixture.corners[b][0] - fixture.corners[a][0], fixture.corners[b][1] - fixture.corners[a][1]);
const sheetAspect = (edge(0, 1) + edge(3, 2)) / (edge(0, 3) + edge(1, 2));

try {
    await d.boot(BASE);
    await d.openPage('scan-web-e2e');
    await elapse(700, 'a press within 500ms of a page swap counts as a link-follow tail');
    const page = await ev(`__lit.doc.name()`);
    const errsBefore = d.consoleErrors.length;

    // 1. The toolbar's ＋ is the here menu's way in on a phone too.
    await d.clickEl('.tb.newcard');
    await d.waitFor(`!!document.querySelector('.heremenu .cmdq')`, { timeout: 5000, label: 'the here menu' });
    const rows = await ev(`[...document.querySelectorAll('.heremenu .cmdrow')].map((r) => r.dataset.kind)`);
    check('the here menu offers scan', rows.includes('scan'), rows.join(','));
    await shot('scan-heremenu');
    await d.clickEl('.heremenu [data-kind="scan"]');
    const size = await scannerLive('here menu');
    check('the fake camera plays the fixture at its size', size[0] === fixture.width && size[1] === fixture.height, JSON.stringify(size));
    const opened = await state();
    check('from the here menu the scan aims at this page as a plate', opened.target === 'plate', opened.target);
    check('the plate choice shows as chosen', await ev(`!!document.querySelector('[data-scan-target-plate].active')`));

    // 2. Capture: corners against the fixture.
    const first = await captureAndMeasure('here menu');
    check('the sheet is found as paper, not the frame fallback', first.s.detection === 'paper-mask', first.s.detection);
    check(`every corner is within ${TOL} px of the fixture's`, first.worst <= TOL, `errors ${first.errs.map((e) => e.toFixed(1)).join(', ')}; corners ${JSON.stringify(first.s.corners)}`);
    console.log(`  corner errors (px): ${first.errs.map((e) => e.toFixed(1)).join(', ')}`);
    await shot('scan-corners');

    // 3. Use it: a plate on this page, holding the flattened sheet.
    const platesBefore = await ev(`__lit.doc.cards().filter((c) => c.kind === 'plate').length`);
    await d.clickEl('[data-scan-use]');
    await d.waitFor(`window.__ninaScanState && !__ninaScanState().open`, { timeout: 20000, label: 'the scanner closes after use' });
    await d.waitFor(`__lit.doc.cards().filter((c) => c.kind === 'plate').length > ${platesBefore}`, { timeout: 15000, label: 'a plate lands' });
    check('the scan stays on this page', (await ev(`__lit.doc.name()`)) === page, await ev(`__lit.doc.name()`));
    const plate = await imageProbe(`__lit.doc.cards().filter((c) => c.kind === 'plate').at(-1)`);
    // A JPEG from the warp; imagecards.ts re-encodes one over 1.5 MB as WebP.
    check('the plate holds an image of real size', /^image\/(jpeg|webp)$/.test(plate?.mime ?? '') && plate.bytes > 10000, JSON.stringify(plate));
    check('the flattened image is page-sized', plate && Math.max(plate.w, plate.h) >= 1200 && Math.max(plate.w, plate.h) <= 1600, JSON.stringify(plate));
    const aspect = plate ? plate.w / plate.h : 0;
    check('the flattened image keeps the sheet\'s aspect', Math.abs(aspect / sheetAspect - 1) < 0.05, `got ${aspect.toFixed(3)}, sheet ${sheetAspect.toFixed(3)}`);
    // The warp maps the found quad onto the whole image: near each
    // corner it is blank paper (about 220), never table (about 60).
    check('the flattened image is paper out to its corners', plate?.lum?.every((l) => l > 150), JSON.stringify(plate?.lum));
    await shot('scan-plate');

    // 4. The command: SPC, type, ⏎. This time the sheet goes to quick-notes.
    await ev(`(document.activeElement)?.blur?.(); 'ok'`);
    await d.key(' ');
    await d.waitFor(`document.activeElement === document.querySelector('.cmdmenu .cmdq')`, { timeout: 5000, label: 'the command menu' });
    await d.typeKeys('scan paper');
    const top = await d.settle(`document.querySelector('.cmdmenu .cmdrow')?.textContent ?? ''`, (t) => t.includes('scan paper'), { timeout: 3000 });
    check('typing "scan paper" puts the scan command on top', top.includes('scan paper'), top);
    await d.key('Enter');
    // A quick press: capture as soon as the stream exists, before the
    // video shows a frame. It must wait for the first frame. Before
    // that wait, a press here did nothing or scanned a black page.
    await scannerLive('command', { frames: false });
    const atPress = await ev(`(() => { const v = document.querySelector('.scanvideo'); return v ? { width: v.videoWidth, readyState: v.readyState } : null; })()`);
    const second = await captureAndMeasure('command');
    console.log(`  the quick press met the video at ${JSON.stringify(atPress)}`);
    check('a quick capture waits for the picture and finds the sheet', second.s.detection === 'paper-mask' && second.worst <= TOL, `${second.s.detection}, worst ${second.worst.toFixed(1)}`);
    await d.clickEl('[data-scan-target-quick]');
    check('quick-notes can be chosen in the review', (await state()).target === 'quick', (await state()).target);
    await d.clickEl('[data-scan-use]');
    // The dev boot mints the shipped pages in the background; a page
    // switch can wait on it.
    await d.waitFor(`/(^|\\/)quick-notes$/.test(__lit.doc?.name?.() ?? '')`, { timeout: 60000, label: 'quick-notes opens' });
    await d.waitFor(`__lit.doc.cards().some((c) => c.kind === 'image' && /\\nimage image\\//.test(c.text))`, { timeout: 15000, label: 'an image card lands in quick-notes' });
    const card = await imageProbe(`__lit.doc.cards().filter((c) => c.kind === 'image').at(-1)`);
    check('an image card with the flattened sheet lands in quick-notes', card?.kind === 'image' && card.bytes > 10000 && card.lum?.every((l) => l > 150), JSON.stringify(card));
    await shot('scan-quicknotes');

    // 5. A script or an agent cannot turn the camera on.
    const refused = await ev(`__lit.cmd.run('media.scan', false)`);
    check('an untrusted media.scan is refused', refused === 'refused', String(refused));
    check('and the scanner stays shut', !(await state()).open);

    const csp = d.consoleErrors.slice(errsBefore).filter((e) => /Content Security Policy|Refused to/i.test(e));
    check('no CSP refusal while scanning', csp.length === 0, csp.join(' | '));
} catch (e) {
    check('suite ran to the end', false, e?.stack ?? String(e));
    console.log('  scan state:', JSON.stringify(await state().catch(() => null)), 'status:', await ev(`__lit.status`).catch(() => '?'));
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
    rmSync(dir, { recursive: true, force: true });
}
console.log(ok ? 'all green' : 'FAILED');
process.exit(ok ? 0 : 1);
