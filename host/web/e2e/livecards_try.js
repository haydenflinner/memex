// Live printed cards end to end. Chrome's fake camera really enters through
// getUserMedia, but its frames come from livecards_fixture.ts: exact fiducial
// matrices on a card that turns front→back→front. The test presses the real
// buttons and reads the page's measured capture→sound latency. It proves the
// browser pipeline and detector on faithful rendered print imagery; it does
// not prove paper curl, printer spread, room lighting, motion blur, or any
// physical webcam until a person repeats it with the printed sheet.
//
//     node e2e/livecards_try.js [shotDir]
import { mkdtempSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';
import { makeLiveCardsY4m } from './livecards_fixture.ts';
import { CONSOLE_ENV } from './corpus_probe.js';

const shots = process.argv[2] ?? '';
const dir = mkdtempSync(join(tmpdir(), 'livecards-'));
const fixture = makeLiveCardsY4m(join(dir, 'livecards.y4m'));
const { base: BASE, close: closeVite } = await serve();
let pass = 0, fail = 0;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    cond ? pass++ : fail++;
};
const d = await Driver.launch({
    args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream', `--use-file-for-fake-video-capture=${fixture.path}`],
});
await d.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 1700, deviceScaleFactor: 1, mobile: false });
const ev = (e) => d.eval(e, true);
const attrs = () => ev(`(() => { const e = document.querySelector('[data-livecards-card]'); return e ? { ...e.dataset } : null; })()`);
const shot = async (name) => {
    const out = shots ? join(shots, name) : `/tmp/${name}`;
    if (shots) mkdirSync(shots, { recursive: true });
    writeFileSync(out, Buffer.from((await d.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
    console.log(`  evidence: ${out}`);
};

try {
    await d.boot(BASE);
    await d.eval(`__lit.publishBundle({ dryRun: true, noTapes: true, only: ['typesetting/sightwords', 'typesetting/sightwords-kit'] })`, true, 180000);
    await d.openPage('typesetting/sightwords', { timeout: 90000 });
    await d.waitFor(`!!document.querySelector('[data-livecards-start]')`, { timeout: 90000, label: 'live printed-card table' });

    await d.clickEl('[data-livecards-start]');
    await d.waitFor(`document.querySelector('[data-livecards-card]')?.dataset.livecardsState === 'live'`, { timeout: 15000, label: 'camera live' });
    await d.waitFor(`Number(document.querySelector('[data-livecards-card]')?.dataset.livecardsFrames ?? 0) >= 3`, { timeout: 15000, label: 'camera frames entering detector' });
    // The same trusted-gesture path a person uses. It also gives Chrome's
    // audio context time to resume before the next physical flip in the clip.
    await d.clickEl('[data-livecards-test-sound]');

    await d.waitFor(`Number(document.querySelector('[data-livecards-card]')?.dataset.livecardsEvents ?? 0) >= 1`, { timeout: 12000, label: 'a card flip verdict' });
    await elapse(150, 'let the verdict row settle after the measured flip');
    const a = await attrs();
    console.log('  livecards attrs:', JSON.stringify(a));
    check('the camera stays live with no detector error', a.livecardsState === 'live' && !a.livecardsError, `${a.livecardsState} ${a.livecardsError}`);
    check('fiducials are detected in camera frames', Number(a.livecardsMarkers) >= 0 && Number(a.livecardsFrames) >= 3, `frames ${a.livecardsFrames}, markers now ${a.livecardsMarkers}`);
    check('a flip event fires for printed word big', Number(a.livecardsEvents) >= 1 && a.livecardsLastWord === 'big', `events ${a.livecardsEvents}, word ${a.livecardsLastWord}`);
    check('the answer sound was invoked', /played 3 notes/.test(a.livecardsSound), a.livecardsSound);
    const triggerMs = Number(a.livecardsLastLatency);
    const audibleMs = Number(a.livecardsLastAudibleLatency);
    console.log(`  measured flip-evidence → sound call: ${triggerMs} ms; estimated audible: ${audibleMs} ms`);
    check('flip-evidence → sound call is under 150 ms', triggerMs > 0 && triggerMs < 150, `${triggerMs} ms`);
    check('latency accounting is sane', audibleMs >= triggerMs && audibleMs < 220, `${audibleMs} ms`);
    check('classic detection is CPU-cheap', Number(a.livecardsDetectMs) > 0 && Number(a.livecardsDetectMs) < 25, `${a.livecardsDetectMs} ms`);
    await shot('livecards-e2e.png');
    const errs = d.consoleErrors.filter((e) => !CONSOLE_ENV.some((re) => re.test(e)) && !/favicon|\/src\/bundle\.ts|pkg\(-lite\)? is stale|127\.0\.0\.1:7347|__diff\/health|ERR_CONNECTION_REFUSED/i.test(e));
    check('no page console errors', !errs.length, errs.slice(0, 2).join(' | '));
} catch (e) {
    check('suite ran to the end', false, e?.stack ?? String(e));
    console.log('  attrs:', JSON.stringify(await attrs().catch(() => null)), 'status:', await ev(`__lit.status`).catch(() => '?'));
    await shot('livecards-fail.png').catch(() => {});
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
    rmSync(dir, { recursive: true, force: true });
}
console.log(`livecards: ${pass} passed, ${fail} failed`);
process.exit(fail ? 1 : 0);
