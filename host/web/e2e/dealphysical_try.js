import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, copyFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { makeDealCameraFixture } from './dealphysical_fixture.ts';

const dir = mkdtempSync(join(tmpdir(), 'dealphysical-'));
const evidence = process.argv[2] ?? '/tmp/dealphysical-evidence';
mkdirSync(evidence, { recursive: true });
const fixture = makeDealCameraFixture(dir);
copyFileSync(fixture.png, join(evidence, 'rendered-table.png'));
const { base, close } = await serve();
const d = await Driver.launch({ args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream', `--use-file-for-fake-video-capture=${fixture.path}`] });
try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 1400, deviceScaleFactor: 1, mobile: false });
    await d.navigate(`${base}e2e/deal-camera.html`);
    await d.waitFor(`!!document.querySelector('[data-deal-camera-start]')`, { timeout: 90000 });
    await d.clickEl('[data-deal-camera-start]');
    await d.waitFor(`(() => { const e = document.querySelector('[data-deal-camera]'); const l = JSON.parse(e?.dataset.layout || 'null'); return l?.zones.hand.some(c => c.card === 1 && c.face === 'front'); })()`, { timeout: 20000, label: 'rendered card detected and assigned to hand' });
    const result = await d.eval(`JSON.parse(document.querySelector('[data-deal-camera]').dataset.layout)`, true);
    assert.deepEqual(result.zones.hand, [{ card: 1, face: 'front' }]);
    assert.ok(result.localizedZones.includes('hand'));
    assert.deepEqual(result.unassigned, []);
    assert.deepEqual(result.conflicts, []);
    writeFileSync(join(evidence, 'reconstructed-layout.json'), JSON.stringify(result, null, 2));
    writeFileSync(join(evidence, 'webcam.png'), Buffer.from((await d.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
    console.log('dealphysical camera evidence:', JSON.stringify(result));
    assert.equal(d.consoleErrors.length, 0, d.consoleErrors.join('\n'));
    await d.clickEl('[data-deal-camera-stop]');
    await d.waitFor(`document.querySelector('[data-deal-camera]')?.dataset.layout === 'null' && [...document.querySelector('video').srcObject.getTracks()].every(t => t.readyState === 'ended')`, { timeout: 3000, label: 'stop clears physical state and closes camera tracks' });
    console.log(`dealphysical: real Typst pixels → getUserMedia → js-aruco worker → hand card 1; evidence ${evidence}`);
} catch (e) {
    console.error('camera failure state:', await d.eval(`document.querySelector('[data-deal-camera]')?.outerHTML`, true).catch(() => null));
    console.error('browser console:', d.consoleErrors);
    writeFileSync(join(evidence, 'failed-webcam.png'), Buffer.from((await d.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
    throw e;
} finally {
    await d.close();
    await close();
    rmSync(dir, { recursive: true, force: true });
}
process.exit(0);
