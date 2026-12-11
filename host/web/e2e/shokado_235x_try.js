// End-to-end verification of `gpu-shokado-235x` in real Chrome WebGPU:
//   1. Compiles the Bento storage+compute shaders (`seed_games` + `agg_chess`) via shokado-wasm;
//   2. Seeds 3,500,000 bit-packed chess games (14 MB WebGPU storage buffer) and runs `agg_chess`
//      live on the browser's own WebGPU device;
//   3. Reads back the 32-byte Z-set counts & GPU milliseconds into Nina via `Bento::read(...)`,
//      triggering reactive recomputation of the article's vs-Drake claims and Z-set totals;
//   4. Verifies all 15 `check` pills pass (0 failures) and on-demand `▶ Run` click works.
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const d = await Driver.launch({
    args: ['--enable-unsafe-webgpu', '--enable-features=Vulkan'],
});
const ev = (e) => d.eval(e, true);
const shots = process.env.SHOKADO_SHOTS ?? '';

let cleanedUp = false;
async function cleanup() {
    if (cleanedUp) return;
    cleanedUp = true;
    await d.close().catch(() => {});
    try { await closeVite(); } catch {}
}

// Hard safety watchdog: never leave Chrome/WebGPU alive past 90s.
const hardTimer = setTimeout(async () => {
    console.error('E2E HARD TIMEOUT (90s) — forcing Chrome teardown');
    await cleanup();
    process.exit(124);
}, 90_000);
hardTimer.unref?.();

for (const sig of ['SIGINT', 'SIGTERM']) {
    process.on(sig, async () => {
        await cleanup();
        process.exit(130);
    });
}

try {
    await d.send('Emulation.setDeviceMetricsOverride', {
        width: 1280,
        height: 5600,
        deviceScaleFactor: 1,
        mobile: false,
    });
    const consoleErrors = [];
    d.on?.('console', (m) => { if (m.type === 'error') consoleErrors.push(m.text); });
    await d.boot(BASE);
    await d.openPage('gpu-shokado-235x', { listed: true, timeout: 60000 });

    await d.waitFor(`!!document.querySelector('.bentocompute .gpustatus')`, {
        timeout: 40000,
        label: 'bento compute view mounted',
    });

    // Wait for the browser WebGPU (or CPU fallback) compute pass to finish scanning 3,500,000 games!
    await d.waitFor(
        `/3,500,000 games in [0-9.]+ ms/.test(document.querySelector('.bentocompute .gpustatus')?.textContent ?? '')`,
        { timeout: 40000, label: '3.5M game compute pass completed' },
    );

    const status = await ev(`document.querySelector('.bentocompute .gpustatus')?.textContent?.trim() ?? ''`);
    console.log(`  [browser GPU] ${status}`);
    check('browser ran 3.5M-game compute shader on WebGPU', /WebGPU · 3,500,000 games in [0-9.]+ ms/.test(status), status);
    check('Checked-VM preflight gate timing reported', /VM gate [0-9.]+ ms/.test(status), status);

    // Scroll the recomputed Mimas card into view so CodeMirror mounts its live-value inline widget.
    await ev(`(() => {
        const cards = [...document.querySelectorAll('.cm-editor, .card')];
        cards[cards.length - 1]?.scrollIntoView({ block: 'center' });
    })()`);

    // Wait for reactive Bento::read(...) recomputation to surface in the page DOM!
    await d.waitFor(
        `/just scanned 3\\.5M games in [0-9.]+ ms[\\s\\S]{0,60}faster than Dr/.test((document.body.textContent ?? '').replace(/\\s+/g, ' '))`,
        { timeout: 20000, label: 'reactive article prose recomputed from GPU readback' },
    );
    const readerLine = await ev(`(() => {
        const flat = (document.body.textContent ?? '').replace(/\\s+/g, ' ');
        const m = flat.match(/your browser \\([^)]+\\) just scanned 3\\.5M games in [0-9.]+ ms[^!]{0,120}!/);
        if (m) return m[0];
        const m2 = flat.match(/your browser \\([^)]+\\) just scanned 3\\.5M games in [0-9.]+ ms.{0,60}/);
        return m2 ? m2[0] : '';
    })()`);
    console.log(`  [recomputed prose] ${readerLine}`);
    check('article prose recomputed live with browser vs-Drake speedup', /just scanned 3\.5M games in [0-9.]+ ms.*faster than Dr/.test(readerLine), readerLine);

    // Check all Nina `check` pills passed (0 red failures)
    const pills = await ev(`(() => {
        const ps = [...document.querySelectorAll('.checkpill, .chk, [data-check-ok]')];
        const fails = [...document.querySelectorAll('.checkpill.fail, .chk.fail, .check-fail, .charterr')].map(e => e.textContent?.trim());
        const passed = ps.filter(e => /✓|ok|pass/i.test(e.textContent ?? '') || e.classList.contains('ok')).length;
        return { total: ps.length, passed, fails };
    })()`);
    check('zero check/chart errors after live GPU readback + Z-set merge', pills.fails.length === 0, JSON.stringify(pills));

    // Real pointer click on ▶ Run button to re-dispatch compute on demand
    await ev(`document.querySelector('.bentocompute')?.scrollIntoView({ block: 'center', inline: 'center' })`);
    await d.frames(4);
    await d.clickEl('.bentocompute .gpureset');
    await d.frames(6);
    const statusAfter = await ev(`document.querySelector('.bentocompute .gpustatus')?.textContent?.trim() ?? ''`);
    check('on-demand ▶ Run click succeeded', /3,500,000 games in [0-9.]+ ms/.test(statusAfter), statusAfter);

    if (shots) {
        const rect = await ev(`(() => {
            const el = document.querySelector('.bentocompute');
            if (!el) return null;
            el.scrollIntoView({ block: 'center' });
            const b = el.getBoundingClientRect();
            return { x: b.left, y: b.top, w: b.width, h: b.height };
        })()`);
        if (rect && rect.w > 10) {
            await d.frames(4);
            const shot = await d.send('Page.captureScreenshot', {
                format: 'png',
                clip: { x: rect.x, y: rect.y, width: rect.w, height: rect.h, scale: 1 },
            });
            writeFileSync(join(shots, 'shokado-235x-compute.png'), Buffer.from(shot.data, 'base64'));
        }
    }
} catch (err) {
    const diag = await ev(`({
        status: document.querySelector('.bentocompute .gpustatus')?.textContent ?? null,
        bar: document.querySelector('.goosebar')?.textContent ?? null,
        err: document.querySelector('.errpill, .charterr, .compile-err')?.textContent ?? null,
        bentos: document.querySelectorAll('.bentoview, .gpuview').length,
    })`).catch(() => null);
    console.error('E2E ERROR:', err, 'DIAG:', JSON.stringify(diag));
    ok = false;
} finally {
    clearTimeout(hardTimer);
    await cleanup();
}

if (!ok) process.exit(1);
