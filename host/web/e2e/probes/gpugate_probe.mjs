// The WebGPU boot gate (App.svelte's gpuFail path). Two cases:
//
//   1. navigator.gpu deleted before any app script runs → the gate
//      panel ('Vannevar needs WebGPU') must show instead of a frozen
//      'Loading…', and no wgpu trap ('unreachable') should fire.
//   2. A normal boot still reaches __lit. The gate must not block
//      real GPUs (headless Chrome for Testing runs WebGPU fine).
//
//   node e2e/gpugate_probe.js
import { Driver } from '../drive.js';
import { serve } from '../serve.js';

let fails = 0;
const check = (name, ok, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok ? '' : ` — ${detail}`}`);
    if (!ok) fails++;
};

const { base, close } = await serve();

// Case 1: no navigator.gpu at all.
{
    const d = await Driver.launch({ headless: true, args: ['--window-size=1400,900'] });
    await d.send('Page.addScriptToEvaluateOnNewDocument', {
        source: `Object.defineProperty(Navigator.prototype, 'gpu', { get: () => undefined });`,
    });
    await d.navigate(base);
    const veil = await d
        .waitFor(`document.querySelector('.gpuveil .boottitle')?.textContent`, { timeout: 45000 })
        .catch(() => null);
    check('no-webgpu shows the gate panel', veil === 'Vannevar needs WebGPU', String(veil));
    check(
        'gate names the missing piece',
        /dom\.webgpu\.enabled/.test(
            (await d.eval(`document.querySelector('.gpuwhy')?.textContent ?? ''`).catch(() => '')) ?? '',
        ),
    );
    check(
        'no wgpu trap fired',
        !d.consoleErrors.some((e) => /unreachable|Failed to find a suitable GPU/.test(e)),
        d.consoleErrors[0] ?? '',
    );
    await d.close();
}

// Case 2: the gate's "continue without GPU" consent → reduced mode.
// No engine, no wgpu surface. The DOM overlay carries the sheet.
{
    const d = await Driver.launch({ headless: true, args: ['--window-size=1400,900'] });
    await d.send('Page.addScriptToEvaluateOnNewDocument', {
        source: `Object.defineProperty(Navigator.prototype, 'gpu', { get: () => undefined });`,
    });
    // `?home`, the bare URL is a library visit (the served library.json
    // makes it one), and a library bookshelf's lobby has no cards; the
    // rendering assertions below need a seeded home page.
    await d.navigate(`${base}?home`);
    const veil = await d
        .waitFor(`document.querySelector('.gpuveil .boottitle')?.textContent`, { timeout: 45000 })
        .catch(() => null);
    check('reduced case: gate shows', veil === 'Vannevar needs WebGPU', String(veil));
    await d.eval(
        `[...document.querySelectorAll('.gpubtn')].find((b) => /continue without/.test(b.textContent))?.click()`,
    );
    // The click reloads (same ?home URL); the consent skips the panel
    // into a DOM boot.
    const lit = await d
        .waitFor(`!!(window.__lit && window.__lit.doc)`, { timeout: 240000 })
        .catch(() => false);
    check('reduced boot mounts a doc', lit);
    check('no engine was created', await d.eval(`window.__lit?.engine === null`).catch(() => false));
    check('gpuReduced flag set', await d.eval(`window.__lit?.gpuReduced === true`).catch(() => false));
    check(
        'paper + ink overlay rendered',
        await d
            .eval(`!!document.querySelector('.degpaper') && !!document.querySelector('.degink')`)
            .catch(() => false),
    );
    check(
        'reduced-mode chip shown',
        await d.eval(`!!document.querySelector('.reducedchip')`).catch(() => false),
    );
    check(
        'cards mounted',
        await d.eval(`(window.__lit?.cards?.length ?? 0) > 0`).catch(() => false),
    );
    // A doc-level stroke must land on the ink canvas, the reduced-mode
    // ink path is doc → dirty → canvas2d repaint.
    await d.eval(`(() => {
        const d = window.__lit.doc;
        const sid = d.page.beginStroke('canvas', 0.1, 0.1, 0.1, 1, 0.3, 'Ink Pen', false);
        for (let i = 0; i < 8; i++) d.page.pushPoint(sid, 100 + i * 40, 100 + i * 40, 0.5, i * 16);
        d.page.endStroke(sid);
        d.dirty();
        return true;
    })()`);
    await new Promise((r) => setTimeout(r, 400));
    check(
        'doc stroke paints onto the ink canvas',
        await d.eval(`(() => {
            const c = document.querySelector('.degink');
            if (!c) return false;
            const g = c.getContext('2d');
            const px = g.getImageData(90, 90, 340, 340).data;
            for (let i = 3; i < px.length; i += 4) if (px[i] > 0) return true;
            return false;
        })()`).catch(() => false),
    );
    // A prose card must bake in reduced mode, the typeset worker +
    // DOM-overlay path is engine-free (a `!engine` guard once starved
    // it, leaving prose frames blank on every GPU-less browser). The
    // bake is inline SVG now, a populated <svg> is the signal.
    // The served library.json merge lands a few seconds after boot and
    // can briefly drop a just-added card, re-add until it sticks and
    // the typeset bake's <svg> appears in its overlay.
    const proseOk = await d.eval(
        `(async () => {
            const deadline = Date.now() + 110000;
            let id = null;
            while (Date.now() < deadline) {
                if (!id || !window.__lit.cards.some((c) => c.id === id)) {
                    id = window.__lit.doc.addCard(80, 2100, 700, 'prose', 'Reduced mode prose bake check');
                    window.__lit.doc.dirty();
                    window.__lit.syncCards();
                }
                const c = document.querySelector('.card[data-card-id="' + id + '"] .proseimg svg');
                if (c && c.childElementCount) return true;
                await new Promise((r) => setTimeout(r, 500));
            }
            return false;
        })()`,
        true,
        120000,
    );
    check('prose card bakes in reduced mode', proseOk);
    check(
        'no wgpu trap fired in reduced mode',
        !d.consoleErrors.some((e) => /unreachable|Failed to find a suitable GPU/.test(e)),
        d.consoleErrors[0] ?? '',
    );
    await d.close();
}

// Case 3: a real adapter still boots.
{
    const d = await Driver.launch({ headless: true, args: ['--window-size=1400,900'] });
    await d.navigate(base);
    const lit = await d.waitFor(`!!window.__lit`, { timeout: 240000 }).catch(() => false);
    check('normal boot reaches __lit (gate passes a real GPU)', lit);
    check(
        'no gate panel on a working GPU',
        !(await d.eval(`!!document.querySelector('.gpuveil')`).catch(() => true)),
    );
    await d.close();
}

await close();
if (fails) process.exit(1);
