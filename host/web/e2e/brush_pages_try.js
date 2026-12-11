// Headless Chrome E2E verification for Item 57: Page-Hosted Artist Brush & Filter Pages for Studio.
// Runs with LIT_BRAND=vannevar on standard WebGL2/CPU (ZERO WebGPU required!).
// Verifies:
// 1. Opening Root Brush Library & Brush Page renders live dab preview, pressure curve,
//    interactive test-stroke scratchpad, and green checks with zero uncaught JS exceptions.
// 2. Drawing a real pointer stroke on the Brush Page scratchpad produces a non-zero pixel diff.
// 3. Dragging the direct-manipulation softness handle visibly updates the dab preview and Lina code card.
// 4. Breaking syntax in a Brush Page shows the inline diagnostic gracefully while keeping Studio safe.
// 5. Forking a custom Brush Page registers it in Studio's Custom Brushes picker; selecting it in Studio
//    draws clean strokes on the Studio canvas with zero uncaught JS exceptions!
import { Driver } from './drive.js';
import { serve } from './serve.js';

process.env.LIT_BRAND = process.env.LIT_BRAND || 'vannevar';
const { base: BASE, close } = await serve();
const d = await Driver.launch();
const json = async (body) =>
    JSON.parse(await d.eval(`(async () => JSON.stringify(await (async () => { ${body} })()))()`, true));
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const pageErrors = [];
d.on?.('Runtime.exceptionThrown', (ev) => {
    const txt = ev?.exceptionDetails?.exception?.description || ev?.exceptionDetails?.text || JSON.stringify(ev);
    pageErrors.push(txt);
});

const readCanvasHash = (sel) => `(() => {
    const cv = document.querySelector(${JSON.stringify(sel)});
    if (!cv || !cv.width || !cv.height) return null;
    const tmp = document.createElement('canvas');
    tmp.width = cv.width;
    tmp.height = cv.height;
    const ctx = tmp.getContext('2d');
    if (!ctx) return { w: cv.width, h: cv.height, nonWhite: -1, sum: -1 };
    ctx.drawImage(cv, 0, 0);
    const img = ctx.getImageData(0, 0, cv.width, cv.height).data;
    let nonWhite = 0, dark = 0, sum = 0;
    for (let i = 0; i < img.length; i += 4) {
        if (img[i] < 248 || img[i + 1] < 248 || img[i + 2] < 248) nonWhite++;
        if (img[i] < 220 || img[i + 1] < 220 || img[i + 2] < 220) dark++;
        sum += img[i] + img[i + 1] + img[i + 2];
    }
    return { w: cv.width, h: cv.height, nonWhite, dark, sum };
})()`;

try {
    await d.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'light' }] });
    await d.send('Emulation.setDeviceMetricsOverride', {
        width: 1440,
        height: 960,
        deviceScaleFactor: 1,
        mobile: false,
    });
    await d.boot(BASE);
    await d.waitFor(`window.__lit && __lit.doc && __lit.engine`, { timeout: 120000, label: 'boot + engine' });

    // Capture uncaught window errors inside page too
    await json(`
        window.__brushE2eErrors = [];
        window.addEventListener('error', (e) => window.__brushE2eErrors.push(e.message || String(e)));
        window.addEventListener('unhandledrejection', (e) => window.__brushE2eErrors.push(String(e.reason)));
        return 1;
    `);

    // 1. Open Root Brush Library page (brushes/brush-studio) and verify checks pass
    await json(`await __lit.openPage("brushes/brush-studio"); return 1`);
    await wait(2200);
    const studioMeta = await json(`
        const name = __lit.doc?.name?.() ?? '';
        const cards = __lit.cards.map(c => c.kind);
        const brandTitle = document.title;
        return { name, cards, brandTitle };
    `);
    check(
        'Root Brush Library page opens with prose, bento shader, and lina code cards',
        studioMeta.name.toLowerCase().includes('brush-studio') &&
            studioMeta.cards.includes('bento') &&
            studioMeta.cards.includes('code'),
        JSON.stringify(studioMeta),
    );

    // 2. Open core Brush Page (brushes/ink-pen) and verify BrushWorkbench + dab preview + scratchpad + checks
    await json(`await __lit.openPage("brushes/ink-pen"); return 1`);
    const wbReady = await d.poll(
        `!!document.querySelector('[data-testid="brush-workbench"]') && !!document.querySelector('[data-testid="brush-scratchpad"]') && !!document.querySelector('[data-testid="brush-dab-preview"]')`,
        (v) => v === true,
        { timeout: 20000 },
    );
    check('Opening brushes/ink-pen renders BrushWorkbench with dab preview & scratchpad', wbReady.ok);

    await wait(1200);
    const checksOk = await d.poll(
        `(() => {
            const text = document.body.innerText || '';
            const synced = !!document.querySelector('[data-testid="brush-sync-badge"]');
            const hasFail = !!document.querySelector('.ckbad, [data-testid="brush-page-diagnostic"]');
            return { synced, hasFail, len: text.length };
        })()`,
        (v) => v && v.synced && !v.hasFail,
        { timeout: 15000 },
    );
    check('brushes/ink-pen shows Synced to Studio with zero check or diagnostic errors', checksOk.ok, JSON.stringify(checksOk.value));

    // Verify dab preview has real rendered pixels
    const dabBefore = await json(`return ${readCanvasHash('[data-testid="brush-dab-preview"]')}`);
    check(
        'Live dab preview canvas renders visible dab pixels',
        dabBefore && dabBefore.nonWhite > 100,
        JSON.stringify(dabBefore),
    );

    // 3. Draw a real pointer stroke on the Brush Page scratchpad canvas -> verify real non-zero pixel diff
    const scratchBefore = await json(`return ${readCanvasHash('[data-testid="brush-scratchpad"]')}`);
    const sRect = await json(`
        const r = document.querySelector('[data-testid="brush-scratchpad"]').getBoundingClientRect();
        return { left: r.left, top: r.top, width: r.width, height: r.height };
    `);
    await d.mouse('mousePressed', sRect.left + 40, sRect.top + sRect.height * 0.5);
    for (let i = 1; i <= 14; i++) {
        const x = sRect.left + 40 + (i / 14) * (sRect.width - 80);
        const y = sRect.top + sRect.height * 0.5 + Math.sin(i * 0.6) * 28;
        await d.mouse('mouseMoved', x, y);
        await wait(16);
    }
    await d.mouse('mouseReleased', sRect.left + sRect.width - 40, sRect.top + sRect.height * 0.5);
    await wait(400);
    const scratchAfter = await json(`return ${readCanvasHash('[data-testid="brush-scratchpad"]')}`);
    check(
        'Drawing a real stroke on Brush Page scratchpad produces non-zero pixel diff',
        scratchBefore &&
            scratchAfter &&
            scratchAfter.dark > scratchBefore.dark + 40 &&
            Math.abs(scratchAfter.sum - scratchBefore.sum) > 10000,
        `before=${JSON.stringify(scratchBefore)} after=${JSON.stringify(scratchAfter)}`,
    );

    // 4. Drag the direct-manipulation dab softness handle -> verify dab preview pixels & code card update!
    const handlePos = await json(`
        const h = document.querySelector('[data-testid="dab-softness-handle"]').getBoundingClientRect();
        const stage = document.querySelector('[data-testid="brush-dab-preview"]').getBoundingClientRect();
        return { hx: h.left + h.width / 2, hy: h.top + h.height / 2, cx: stage.left + stage.width / 2, cy: stage.top + stage.height / 2 };
    `);
    // Drag inward toward center to increase softness significantly (from ~0.06 to ~0.75)
    await d.mouse('mousePressed', handlePos.hx, handlePos.hy);
    for (let i = 1; i <= 8; i++) {
        const x = handlePos.hx + ((handlePos.cx + 10 - handlePos.hx) * i) / 8;
        await d.mouse('mouseMoved', x, handlePos.hy);
        await wait(20);
    }
    await d.mouse('mouseReleased', handlePos.cx + 10, handlePos.hy);
    await wait(500);

    const dabAfterDrag = await json(`return ${readCanvasHash('[data-testid="brush-dab-preview"]')}`);
    const codeAfterDrag = await json(`return __lit.doc.source()`);
    check(
        'Dragging dab softness handle visibly updates dab preview pixels and rewrites Lina code',
        dabAfterDrag &&
            dabBefore &&
            Math.abs(dabAfterDrag.sum - dabBefore.sum) > 2000 &&
            !/softness:\s*0\.06\b/.test(codeAfterDrag),
        `diff=${dabAfterDrag && dabBefore ? Math.abs(dabAfterDrag.sum - dabBefore.sum) : -1}`,
    );

    // 5. Fork as Custom Brush Page via real UI click on Workbench Fork button!
    await d.clickEl('[data-testid="workbench-fork-brush"]');
    await wait(1400);
    const forkedInfo = await json(`
        const bp = await __lit.mod('brushpages');
        return {
            pageName: __lit.doc?.name?.() ?? '',
            activeBrush: bp.brushPages.activePageBrush?.name ?? null,
            customNames: bp.brushPages.customBrushes.map(b => b.name),
            source: __lit.doc.source(),
        };
    `);
    check(
        'Forking creates a custom Brush Page and registers it in customBrushes immediately',
        forkedInfo.pageName.startsWith('brushes/custom-') &&
            forkedInfo.customNames.length >= 1 &&
            forkedInfo.source.includes('..INK_PEN'),
        JSON.stringify({ pageName: forkedInfo.pageName, customNames: forkedInfo.customNames }),
    );

    // 6. Test graceful broken-syntax diagnostic + safe fallback without crashing!
    const origCard = await json(`
        const c = __lit.doc.cards().find(x => x.kind === 'code');
        return { id: c.id, text: c.text };
    `);
    const didBreak = await json(`
        const c = __lit.doc.cards().find(x => x.kind === 'code');
        const broken = c.text.replace(/softness:\\s*[0-9.]+/, 'softness: NOT_A_NUMBER');
        __lit.doc.spliceCard(c.id, 0, c.text.length, broken);
        __lit.doc.dirty();
        __lit.syncCards();
        return broken !== c.text;
    `);
    check('Test mutated Brush Page code card with broken syntax', didBreak === true);
    const diagShown = await d.poll(
        `document.querySelector('[data-testid="brush-page-diagnostic"]')?.textContent || ''`,
        (t) => t.includes('softness'),
        { timeout: 10000 },
    );
    check(
        'Broken syntax in Brush Page displays inline diagnostic while keeping Studio safe',
        diagShown.ok,
        JSON.stringify(diagShown.value),
    );

    // Restore valid code and verify diagnostic clears
    await json(`
        const c = __lit.doc.cards().find(x => x.kind === 'code');
        const orig = ${JSON.stringify(origCard.text)};
        __lit.doc.spliceCard(c.id, 0, c.text.length, orig);
        __lit.doc.dirty();
        __lit.syncCards();
        return 1;
    `);
    const diagCleared = await d.poll(
        `!document.querySelector('[data-testid="brush-page-diagnostic"]') && !!document.querySelector('[data-testid="brush-sync-badge"]')`,
        (v) => v === true,
        { timeout: 10000 },
    );
    check('Fixing syntax clears the diagnostic and re-syncs to Studio', diagCleared.ok);

    // 7. Click "Use in Studio" -> opens Studio Desk -> open Studio brush popover -> verify Custom Brushes picker -> draw stroke in Studio!
    await d.clickEl('[data-testid="workbench-use-studio"]');
    await wait(1000);
    // Open a clean drawing page in Studio Desk to paint with our custom brush
    await json(`await __lit.openPage("studio-custom-brush-canvas"); return 1`);
    await wait(1200);
    await json(`
        for (const c of [...__lit.cards]) __lit.doc.deleteCard(c.id);
        __lit.doc.dirty();
        __lit.syncCards();
        const p = __lit.pan;
        __lit.setView(p[0], p[1], 1.0);
        __lit.centerOn(600, 450);
        return 1;
    `);
    await wait(500);

    // Open Studio Brush Popover via the Studio tool pill Brush button
    const brushBtn = await d.poll(`!!document.querySelector('[data-testid="studio-tool-pill"] button[aria-label="Brush"]')`, (v) => v === true, { timeout: 10000 });
    check('Studio tool pill renders with Brush button', brushBtn.ok);
    await d.clickEl('[data-testid="studio-tool-pill"] button[aria-label="Brush"]');
    await wait(350);
    // If popover wasn't already open (first click selects brush if another tool was active), click again
    const popOpen = await json(`return !!document.querySelector('[data-testid="studio-custom-brushes"]')`);
    if (!popOpen) {
        await d.clickEl('[data-testid="studio-tool-pill"] button[aria-label="Brush"]');
        await wait(350);
    }

    const customPickerInfo = await json(`
        const sec = document.querySelector('[data-testid="studio-custom-brushes"]');
        const chips = sec ? [...sec.querySelectorAll('button[data-custom-brush]')].map(b => b.dataset.customBrush) : [];
        const hasEdit = !!document.querySelector('[data-testid="edit-brush-page"]');
        const hasFork = !!document.querySelector('[data-testid="fork-brush-page"]');
        return { chips, hasEdit, hasFork };
    `);
    check(
        'Studio brush picker displays Custom Brushes section + Edit Brush Page & Fork Brush actions',
        customPickerInfo.chips.length >= 1 && customPickerInfo.hasEdit && customPickerInfo.hasFork,
        JSON.stringify(customPickerInfo),
    );

    // Click our custom brush in Studio's Custom Brushes section, close popover, and draw a stroke on the Studio canvas!
    await d.clickEl('[data-testid="studio-custom-brushes"] button[data-custom-brush]');
    await wait(200);
    await d.clickEl('button[aria-label="Close brush settings"]');
    await wait(300);

    const strokesBefore = await json(`return __lit.doc.strokes().length`);
    const canvasRect = await json(`
        const r = document.querySelector('.canvas-wrap canvas').getBoundingClientRect();
        return { left: r.left, top: r.top, width: r.width, height: r.height };
    `);
    const x0 = canvasRect.left + canvasRect.width * 0.38;
    const y0 = canvasRect.top + canvasRect.height * 0.45;
    await d.mouse('mousePressed', x0, y0);
    for (let i = 1; i <= 12; i++) {
        await d.mouse('mouseMoved', x0 + i * 16, y0 + Math.sin(i * 0.5) * 20);
        await wait(16);
    }
    await d.mouse('mouseReleased', x0 + 192, y0);
    await wait(600);

    const afterStroke = await json(`
        const st = __lit.doc.strokes();
        const last = st[st.length - 1];
        return { count: st.length, brush: last?.brush ?? null, pts: last?.points?.length ?? 0 };
    `);
    check(
        'Selecting forked custom brush in Studio draws a stroke cleanly',
        afterStroke.count > strokesBefore && afterStroke.brush === customPickerInfo.chips[0] && afterStroke.pts >= 4,
        JSON.stringify(afterStroke),
    );

    // Check zero uncaught JS exceptions
    const windowErrors = await json(`return window.__brushE2eErrors || []`);
    const allErrors = [...pageErrors, ...windowErrors];
    check('Zero uncaught JS exceptions across the entire Brush Pages flow', allErrors.length === 0, JSON.stringify(allErrors));
} catch (err) {
    console.error('E2E ERROR:', err?.stack || err);
    ok = false;
} finally {
    try { await d.close(); } catch {}
    try { await close(); } catch {}
}

if (!ok) process.exit(1);
console.log('ALL brush_pages_try checks passed!');
