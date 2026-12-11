// Glasses peripheral contract, pure browser: the in-Nina mock starts,
// emits compressed preview frames plus PCM mic frames, pauses/resumes,
// accepts Nina's audio-out ding, and turns a live frame into an ordinary
// durable image card. This is the Nina-owned contract the Meta bridge
// adapter must satisfy; it does not claim hardware behavior.
// r[verify glasses.contract.mock]
import { writeFileSync } from 'node:fs';
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close } = await serve();
const d = await Driver.launch();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const ev = (expr, awaitPromise = false) => d.eval(expr, awaitPromise);

try {
    await d.boot(BASE);
    await ev(`(async () => {
        await __lit.openPage('glasses-contract-e2e');
        const id = __lit.doc.addCard(80, 80, 430, 'glasses', 'glasses peripheral\\n');
        __lit.doc.setCardRect(id, 80, 80, 430, 330);
        __lit.doc.dirty();
        __lit.syncCards();
    })()`, true);
    await d.waitFor(`!!document.querySelector('[data-glasses-card]')`, { timeout: 15000, label: 'glasses card face mounted' });
    check('glasses card face mounts', true);

    await d.clickEl('[data-glasses-start]');
    await d.waitFor(`__lit.glasses().phase === 'started' && __lit.glasses().videoFrames >= 3 && __lit.glasses().audioFrames >= 8`, {
        timeout: 8000,
        label: 'mock session emits video and PCM audio',
    });
    const live = await ev(`__lit.glasses()`);
    check('mock session reaches started', live.phase === 'started', JSON.stringify({ phase: live.phase, error: live.error }));
    check('compressed video frames arrive', live.videoFrames >= 3 && live.lastVideo?.codec === 'png' && live.lastVideo.bytes > 1000, JSON.stringify(live.lastVideo));
    check('PCM microphone frames arrive', live.audioFrames >= 8 && live.audioLevel > 0, JSON.stringify({ audioFrames: live.audioFrames, level: live.audioLevel }));
    check('session lifecycle is logged', live.events.some((e) => e.type === 'started'), JSON.stringify(live.events));

    const px = await ev(`(() => {
        const c = document.querySelector('[data-glasses-preview]');
        const g = c.getContext('2d');
        const p = g.getImageData(Math.floor(c.width / 2), Math.floor(c.height / 2), 1, 1).data;
        return [...p];
    })()`);
    check('preview canvas paints a frame', px.slice(0, 3).some((v) => v > 0), JSON.stringify(px));

    const beforePause = await ev(`__lit.glasses().videoFrames`);
    await d.clickEl('[data-glasses-pause]');
    await d.waitFor(`__lit.glasses().phase === 'paused'`, { timeout: 3000, label: 'pause state' });
    await elapse(700, 'pause is a live-state assertion: two 500ms frame periods must not advance the stream');
    const afterPause = await ev(`__lit.glasses().videoFrames`);
    check('pause stops video frames', afterPause === beforePause, `${beforePause} -> ${afterPause}`);
    await d.clickEl('[data-glasses-resume]');
    await d.waitFor(`__lit.glasses().phase === 'started' && __lit.glasses().videoFrames > ${afterPause}`, {
        timeout: 4000,
        label: 'resume restarts video',
    });
    check('resume restarts video frames', true);

    const out0 = await ev(`__lit.glasses().audioOuts`);
    await d.clickEl('[data-glasses-ding]');
    await d.waitFor(`__lit.glasses().audioOuts > ${out0}`, { timeout: 3000, label: 'audio-out ding accepted' });
    check('Nina audio-out ding enters the return path', true);

    await ev(`__lit.glasses().capture()`, true);
    await d.waitFor(`__lit.doc.source().includes('image/png')`, { timeout: 5000, label: 'captured still became document data' });
    check('capture still becomes an ordinary image card', true);

    const shot = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/glasses-contract.png', Buffer.from(shot.data, 'base64'));
    console.log('  screenshot /tmp/glasses-contract.png');

    const errs = (await ev(`__lit.glasses().error`)) || '';
    check('no glasses controller error', !errs, errs);
} catch (e) {
    console.log(`  FAIL exception — ${e.message}`);
    ok = false;
}
await d.close();
await close();
console.log(ok ? 'all checks passed' : 'FAILURES');
process.exit(ok ? 0 : 1);
