// Virtual printed cards: the phone screen is the infinite index card.
// Real presses open the mode, walk the deck and enable orientation; Chrome's
// DeviceOrientation override then physically flips the emulated device. The
// recursive proof captures the actual screen pixels and passes them back to
// the same js-aruco worker the webcam table uses. This proves exact screen
// fiducials and detector compatibility without paper, but not LCD refresh
// aliasing, glare, viewing angle, or a real camera pipeline.
//
//     node e2e/virtualcards_try.js [shotDir]
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';
import { CONSOLE_ENV } from './corpus_probe.js';
import { markerId } from '../src/livecards.ts';

const shots = process.argv[2] ?? '';
const { base: BASE, close: closeVite } = await serve();
let pass = 0, fail = 0;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    cond ? pass++ : fail++;
};
const d = await Driver.launch();
await d.send('Emulation.setDeviceMetricsOverride', { width: 430, height: 900, deviceScaleFactor: 1, mobile: true });
await d.send('Emulation.setTouchEmulationEnabled', { enabled: true }).catch(() => {});
const ev = (e) => d.eval(e, true);
const overlay = () => ev(`(() => { const e = document.querySelector('[data-virtual-overlay]'); return e ? { ...e.dataset } : null; })()`);
const shot = async (name) => {
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    const out = shots ? join(shots, name) : `/tmp/${name}`;
    if (shots) mkdirSync(shots, { recursive: true });
    writeFileSync(out, Buffer.from(s.data, 'base64'));
    console.log(`  evidence: ${out}`);
    return s.data;
};
const detectScreen = async (name) => {
    const png = await shot(name);
    const run = () => ev(`window.__livecardsDetectPng ? window.__livecardsDetectPng(${JSON.stringify(png)}) : null`);
    return { first: await run(), warm: await run() };
};

try {
    await d.boot(BASE);
    await d.eval(`__lit.publishBundle({ dryRun: true, noTapes: true, only: ['typesetting/sightwords', 'typesetting/sightwords-kit'] })`, true, 180000);
    await d.openPage('typesetting/sightwords', { timeout: 90000 });
    await d.waitFor(`!!document.querySelector('[data-livecards-virtual]')`, { timeout: 90000, label: 'virtual-card opener' });
    await d.clickEl('[data-livecards-virtual]');
    await d.waitFor(`!!document.querySelector('[data-virtual-overlay]')`, { timeout: 10000, label: 'virtual card overlay' });
    await d.waitFor(`document.querySelector('[data-virtual-card-svg]')?.dataset.fontReady === 'true'`, { timeout: 10000, label: 'print font ready' });

    let a = await overlay();
    check('virtual card opens on the first printed rank', a.virtualRank === '1' && a.virtualWord === 'a' && a.virtualFace === 'front', JSON.stringify(a));
    check('the phone deck is the whole selected list', Number(a.virtualCount) >= 40, a.virtualCount);
    check('the screen projection really uses the print face', await ev(`document.fonts.check('700 16px "Noto Sans"')`));
    const ids0 = await ev(`(() => { const e = document.querySelector('[data-virtual-card-svg]'); return e ? { top: e.dataset.topId, bottom: e.dataset.bottomId, face: e.dataset.face, rank: e.dataset.rank } : null; })()`);
    check('screen fiducials use livecards.ts bit layout exactly', ids0?.top === String(markerId(1, 'front', 'top')) && ids0?.bottom === String(markerId(1, 'front', 'bottom')), JSON.stringify(ids0));
    const deco = await ev(`(() => { const e = document.querySelector('[data-virtual-card-svg]'); return { flora: Number(e.dataset.floraCount), beads: document.querySelectorAll('[data-letter]').length }; })()`);
    check('the screen projection carries the print flora and letter beads', deco.flora > 0 && deco.beads === 1, JSON.stringify(deco));
    const box = await ev(`(() => { const e = document.querySelector('.cardbox'); const r = e.getBoundingClientRect(); return { w: r.width, h: r.height, vw: innerWidth, vh: innerHeight, turned: document.querySelector('[data-virtual-overlay]').dataset.virtualTurned }; })()`);
    console.log('  card fit:', JSON.stringify(box));
    check('the exact print aspect fills the portrait phone as a rotated rigid card', box.turned === 'true' && box.w >= 390 && box.h >= 640 && Math.abs(box.w / box.h - 2.21 / 3.56) < 0.02, JSON.stringify(box));

    const first = await detectScreen('virtual-front.png');
    console.log('  front recursive detect:', JSON.stringify(first.first && { ids: first.first.ids, detectMs: first.first.detectMs, warmMs: first.warm?.detectMs, width: first.first.width, height: first.first.height }));
    check('the webcam detector reads its own virtual front off the rendered surface', !!first?.first && first.first.ids.includes(markerId(1, 'front', 'top')) && first.first.ids.includes(markerId(1, 'front', 'bottom')), JSON.stringify(first.first?.ids));

    await d.clickEl('[data-virtual-next]');
    await d.waitFor(`document.querySelector('[data-virtual-overlay]')?.dataset.virtualRank === '2'`, { timeout: 5000, label: 'edge tap advances' });
    a = await overlay();
    check('right-edge tap advances to the next word', a.virtualWord === 'and' && a.virtualRank === '2', JSON.stringify(a));
    await d.clickEl('[data-virtual-prev]');
    await d.waitFor(`document.querySelector('[data-virtual-overlay]')?.dataset.virtualRank === '1'`, { timeout: 5000, label: 'edge tap retreats' });
    check('left-edge tap returns to the previous word', (await overlay()).virtualWord === 'a');

    await d.touchStroke([[330, 450], [270, 450], [205, 450], [140, 450], [100, 450]]);
    await d.waitFor(`document.querySelector('[data-virtual-overlay]')?.dataset.virtualRank === '2'`, { timeout: 5000, label: 'left swipe advances' });
    check('a real horizontal touch swipe advances the infinite card', (await overlay()).virtualWord === 'and');
    await d.touchStroke([[100, 450], [160, 450], [225, 450], [290, 450], [330, 450]]);
    await d.waitFor(`document.querySelector('[data-virtual-overlay]')?.dataset.virtualRank === '1'`, { timeout: 5000, label: 'right swipe retreats' });
    check('the opposite swipe returns without leaving a half-click behind', (await overlay()).virtualWord === 'a');

    await d.clickEl('[data-virtual-flip]');
    await d.waitFor(`document.querySelector('[data-virtual-overlay]')?.dataset.virtualFace === 'back'`, { timeout: 5000, label: 'manual fallback flip' });
    await d.clickEl('[data-virtual-flip]');
    await d.waitFor(`document.querySelector('[data-virtual-overlay]')?.dataset.virtualFace === 'front'`, { timeout: 5000, label: 'manual fallback return' });
    check('the manual flip fallback works when sensors are absent or denied', true);

    await d.clickEl('[data-virtual-enable]');
    await d.waitFor(`document.querySelector('[data-virtual-overlay]')?.dataset.virtualSensor === 'listening'`, { timeout: 8000, label: 'orientation listener enabled' });
    check('the physical flip sensor is enabled by a real press', true);

    await d.send('DeviceOrientation.setDeviceOrientationOverride', { alpha: 0, beta: 0, gamma: 0 }).catch((e) => ({ error: String(e) }));
    await d.waitFor(`document.querySelector('[data-virtual-overlay]')?.dataset.virtualFace === 'front'`, { timeout: 5000, label: 'face-up orientation' }).catch(() => {});
    await d.send('DeviceOrientation.setDeviceOrientationOverride', { alpha: 0, beta: 178, gamma: 0 });
    await d.waitFor(`document.querySelector('[data-virtual-overlay]')?.dataset.virtualFace === 'back'`, { timeout: 8000, label: 'face-down orientation flips the card' });
    a = await overlay();
    check('turning the device face-down swaps to the back face', a.virtualFace === 'back' && Number(a.virtualBeta) > 100, JSON.stringify(a));
    const idsBack = await ev(`(() => { const e = document.querySelector('[data-virtual-card-svg]'); return e ? { top: e.dataset.topId, bottom: e.dataset.bottomId, face: e.dataset.face } : null; })()`);
    check('the back swaps only the face bit, preserving rank and copy bits', idsBack?.top === String(markerId(1, 'back', 'top')) && idsBack?.bottom === String(markerId(1, 'back', 'bottom')), JSON.stringify(idsBack));
    const back = await detectScreen('virtual-back.png');
    console.log('  back recursive detect:', JSON.stringify(back.first && { ids: back.first.ids, detectMs: back.first.detectMs, warmMs: back.warm?.detectMs }));
    check('the webcam detector reads the physical orientation flip recursively', !!back?.first && back.first.ids.includes(markerId(1, 'back', 'top')) && back.first.ids.includes(markerId(1, 'back', 'bottom')), JSON.stringify(back.first?.ids));
    check('recursive screen detection stays inside one slow frame budget', Number(back.first?.detectMs ?? 999) < 100 && Number(back.warm?.detectMs ?? 999) < 100, `${back.first?.detectMs}/${back.warm?.detectMs} ms`);

    await d.send('DeviceOrientation.setDeviceOrientationOverride', { alpha: 0, beta: 0, gamma: 0 });
    await d.waitFor(`document.querySelector('[data-virtual-overlay]')?.dataset.virtualFace === 'front'`, { timeout: 8000, label: 'face-up again' });
    check('returning face-up restores the front', true);
    await elapse(100, 'let the final overlay state settle before console health');

    const errs = d.consoleErrors.filter((e) => !CONSOLE_ENV.some((re) => re.test(e)) && !/favicon|\/src\/bundle\.ts|pkg\(-lite\)? is stale|127\.0\.0\.1:7347|__diff\/health|ERR_CONNECTION_REFUSED/i.test(e));
    check('no page console errors', !errs.length, errs.slice(0, 2).join(' | '));
} catch (e) {
    check('suite ran to the end', false, e?.stack ?? String(e));
    console.log('  overlay:', JSON.stringify(await overlay().catch(() => null)), 'status:', await ev(`__lit.status`).catch(() => '?'));
    await shot('virtualcards-fail.png').catch(() => {});
} finally {
    await d.send('DeviceOrientation.clearDeviceOrientationOverride').catch(() => {});
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
console.log(`virtualcards: ${pass} passed, ${fail} failed`);
process.exit(fail ? 1 : 0);
