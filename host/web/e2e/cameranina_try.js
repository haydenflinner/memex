import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { makeDealCameraFixture } from './dealphysical_fixture.ts';
import { makeLiveCardsY4m } from './livecards_fixture.ts';

const mode = process.argv[2] ?? 'deal';
assert.ok(mode === 'deal' || mode === 'sightwords');
const evidence = process.argv[3] ?? `/tmp/camera-nina-${mode}`;
mkdirSync(evidence, { recursive: true });
const dir = mkdtempSync(join(tmpdir(), 'camera-nina-'));
const fixture = mode === 'deal' ? makeDealCameraFixture(dir) : makeLiveCardsY4m(join(dir, 'sightwords.y4m'));
const page = mode === 'deal' ? 'games/deal-camera' : 'typesetting/sightwords-camera';
const only = ['games/deal-camera', 'games/deal-perception-kit', 'games/deal-kit', 'games/cards-kit', 'games/img', 'games/opp-kit', 'typesetting/marker-kit', 'typesetting/sightword-perception-kit', 'typesetting/sightwords-kit', 'typesetting/sightwords-camera'];
const { base, close } = await serve();
const d = await Driver.launch({ args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream', '--autoplay-policy=no-user-gesture-required', `--use-file-for-fake-video-capture=${fixture.path}`] });
try {
    await d.send('Page.addScriptToEvaluateOnNewDocument', { source: `window.__observedAudioStarts = []; const start = AudioBufferSourceNode.prototype.start; AudioBufferSourceNode.prototype.start = function(...args) { window.__observedAudioStarts.push({ at: performance.now(), state: this.context.state }); return start.apply(this, args); };` });
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1600, height: 1500, deviceScaleFactor: 1, mobile: false });
    await d.boot(base);
    await d.eval(`__lit.publishBundle({ dryRun: true, noTapes: true, only: ${JSON.stringify(only)} })`, true, 180000);
    await d.openPage(page, { timeout: 90000 });
    await d.waitFor(`!!document.querySelector('[data-camera-start]')`, { timeout: 90000 });
    await d.clickEl('[data-camera-start]');
    await d.waitFor(`document.querySelector('[data-camera-markers]')?.dataset.state === 'webcam'`, { timeout: 20000 });
    await d.clickEl('button[title^="run this page as a game"]');
    await d.waitFor(`__lit.game.on() && __lit.game.frames() > 2`, { timeout: 90000 });
    if (mode === 'sightwords') {
        await d.key('s');
        await d.waitFor(`__lit.game.rep()?.prims?.some(p => p.kind === 'text' && /sound true.*[1-9][0-9]* flips.*last big/.test(p.text))`, { timeout: 30000, label: 'Nina confirms a printed sight-word flip' });
        const audio = await d.eval('window.__observedAudioStarts', true);
        assert.ok(audio.filter((a) => a.state === 'running').length >= 3, JSON.stringify(audio));
        writeFileSync(join(evidence, 'audio-starts.json'), JSON.stringify(audio, null, 2));
    } else {
        await d.waitFor(`__lit.game.rep()?.prims?.some(p => p.kind === 'text' && /1:.*\\/ hand/.test(p.text))`, { timeout: 30000, label: 'Nina decodes card 1 and classifies hand' });
    }
    const rep = await d.eval('__lit.game.rep()', true);
    const raw = await d.eval(`JSON.parse(document.querySelector('[data-camera-markers]').dataset.markerIds)`, true);
    assert.ok(raw.length > 0);
    const src = await d.eval('__lit.game.src()', true);
    assert.ok(src.includes('host::markers'));
    assert.ok(src.includes(mode === 'deal' ? 'fn deal_read' : 'fn sight_read'));
    writeFileSync(join(evidence, 'nina-report.json'), JSON.stringify(rep, null, 2));
    writeFileSync(join(evidence, 'webcam.png'), Buffer.from((await d.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
    console.log('camera-nina:', mode, JSON.stringify(rep.prims.filter((p) => p.kind === 'text')), evidence);
    await d.clickEl('[data-camera-stop]');
    await d.waitFor(`__lit.game.rep()?.prims?.some(p => p.kind === 'text' && /No fresh/.test(p.text))`, { timeout: 10000, label: 'Nina clears stopped camera observations' });
    await d.waitFor(`document.querySelector('[data-camera-markers]')?.dataset.state === 'idle' && [...document.querySelectorAll('[data-camera-markers] video')].every(v => !v.srcObject || v.srcObject.getTracks().every(t => t.readyState === 'ended'))`, { timeout: 10000 });
    await d.key('Escape');
} catch (e) {
    console.log('Nina camera failure:', await d.eval('({ status: __lit.status, rep: __lit.game.rep(), log: __lit.game.log() })', true).catch(() => null), d.consoleErrors);
    throw e;
} finally {
    await d.close();
    await close();
    rmSync(dir, { recursive: true, force: true });
}
process.exit(0);
