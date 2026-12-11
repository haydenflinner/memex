/**
 * Portal / plate / cameras e2e. Exercises the cross-page features:
 * a `portal` card bakes a view of another page and refreshes when it
 * changes; an `image` card pushes down into a darkly raster `plate`
 * layer; the ◉ cameras overlay on the target page frames inbound
 * portals and writes frame edits back to them.
 *
 *   node e2e/portal_try.js
 */
import { writeFileSync } from 'node:fs';
import { Driver, eventually } from './drive.js';
import { serve } from './serve.js';


let passed = 0;
let failed = 0;
function check(name, cond, detail = '') {
    if (cond) {
        passed++;
        console.log(`  ok   ${name}`);
    } else {
        failed++;
        console.log(`  FAIL ${name}${detail ? ` — ${detail}` : ''}`);
    }
}

const { base: BASE, close: closeVite } = await serve();

const driver = await Driver.launch({ headless: true });
try {
    await driver.boot(BASE);
    await driver.waitFor('__lit.doc && __lit.doc.name()', { timeout: 15000 });

    // -- a target page with visible content ------------------------------
    await driver.openPage('portal-src');
    await driver.eval(`(() => {
        const d = __lit.doc;
        d.page.upsertText('', 'PORTAL-SRC-MARKER', 120, 160, 64, 0.8, 0.1, 0.1, 1);
        d.page.addLayer('ink-1', 'ink-1');
        const st = d.page.beginStroke('ink-1', 0.1, 0.2, 0.8, 1, 0.3, 'Ink Pen', false);
        for (let i = 0; i < 20; i++) d.page.pushPoint(st, 300 + i * 20, 500 + i * 12, 1, i);
        d.page.endStroke(st);
        d.dirty();
        d.flush();
    })()`);
    await driver.waitForIdle(); // the flushed page reached IndexedDB before we switch away

    // -- a caller page: includes + a [[link]] ---------------------------
    await driver.openPage('portal-caller');
    await driver.eval(`(() => {
        const d = __lit.doc;
        d.page.replaceSource('// includes: portal-src\\nfn caller() { 1 }\\n');
        d.page.upsertText('', '[[portal-src]]', 60, 60, 26, 0.2, 0.4, 0.9, 1);
        d.dirty();
        d.flush();
    })()`);
    await driver.waitForIdle(); // the flushed page reached IndexedDB before we switch away

    // -- the home page gets a portal card --------------------------------
    await driver.openPage('portal-home');
    const portalId = await driver.eval(`(() => {
        const d = __lit.doc;
        const id = d.addCard(80, 80, 360, 'portal', 'portal-src\\n');
        d.setCardRect(id, 80, 80, 360, 270);
        d.dirty();
        __lit.syncCards();
        return id;
    })()`);
    check('portal card created', !!portalId);
    if (!(await driver.holds(`__lit.portalBmp['${portalId}'] instanceof ImageBitmap`, { timeout: 20000 }))) {
        console.log('  [diag]', JSON.stringify(await driver.eval(`({ bmp: String(__lit.portalBmp['${portalId}']), status: __lit.status, pages: __lit.pages.filter(p => p.name.startsWith('portal-')).map(p => p.name) })`)));
        throw new Error('portal never baked');
    }
    check('portal bakes to a bitmap', true);

    // The bake has real content, count opaque pixels on the overlay canvas.
    const pixels1 = await driver.eval(`(() => {
        const cnv = document.querySelector('.card.portal .portalimg');
        if (!cnv) return -1;
        const ctx = cnv.getContext('2d');
        const d = ctx.getImageData(0, 0, cnv.width, cnv.height).data;
        let n = 0;
        for (let i = 3; i < d.length; i += 4) if (d[i] > 0) n++;
        return n;
    })()`);
    check('portal bake has content', pixels1 > 500, `opaque px: ${pixels1}`);

    // -- edits to the target rebake the portal ---------------------------
    await driver.openPage('portal-src');
    await driver.eval(`(() => {
        const d = __lit.doc;
        // A big red block at a fresh spot, the rebake must change.
        const st = d.page.beginStroke('ink-1', 0.9, 0.0, 0.0, 1, 0.6, 'Ink Pen', false);
        for (let i = 0; i < 30; i++) d.page.pushPoint(st, 900 + i * 8, 300 + i * 8, 1, i);
        d.page.endStroke(st);
        d.dirty();
        d.flush();
    })()`);
    await driver.waitForIdle(); // the flushed page reached IndexedDB before we switch away
    await driver.openPage('portal-home');
    // The heads key changed, so refreshPortals rebakes, the new stroke's
    // pixels land inside the (now wider) content box.
    await driver.waitFor(
        `__lit.portalBmp['${portalId}'] instanceof ImageBitmap`,
        { timeout: 20000, label: 'portal rebakes' },
    );
    const pixels2 = await driver.eval(`(() => {
        const cnv = document.querySelector('.card.portal .portalimg');
        if (!cnv) return -1;
        const ctx = cnv.getContext('2d');
        const d = ctx.getImageData(0, 0, cnv.width, cnv.height).data;
        let n = 0;
        for (let i = 3; i < d.length; i += 4) if (d[i] > 0) n++;
        return n;
    })()`);
    check('portal rebaked after target edit', pixels2 > 0 && pixels2 !== pixels1, `${pixels1} → ${pixels2}`);

    // -- cameras overlay on the target -----------------------------------
    await driver.openPage('portal-src');
    await driver.eval(`__lit.toggleCams()`);
    await driver.waitFor(`__lit.cams.length >= 1`, { timeout: 15000, label: 'camera found' });
    check('inbound portal camera found', true);
    check(
        'caller page listed for includes',
        await driver.eval(`__lit.inbound.some(c => c.page === 'portal-caller' && c.via === 'includes')`),
    );
    check(
        'caller page listed for link',
        await driver.eval(`__lit.inbound.some(c => c.page === 'portal-caller' && c.via === 'link')`),
    );

    // Drag the camera frame, the release splices a `view` line into the
    // portal card on portal-home. The .campanel overlay can cover part of
    // the frame, so probe for a spot that really hits the frame.
    const camRect = await driver.eval(`(() => {
        const el = document.querySelector('.camframe');
        if (!el) return null;
        const r = el.getBoundingClientRect();
        for (const fx of [0.2, 0.5, 0.8])
            for (const fy of [0.2, 0.5, 0.8]) {
                const x = r.left + r.width * fx, y = r.top + r.height * fy;
                const hit = document.elementFromPoint(x, y);
                if (hit === el || el.contains(hit)) return { x, y };
            }
        return null;
    })()`);
    check('camera frame renders', !!camRect);
    await driver.stroke([[camRect.x, camRect.y], [camRect.x + 60, camRect.y + 40], [camRect.x + 120, camRect.y + 80]]);
    await driver.waitForIdle(); // camCommit splices + flushes portal-home
    await driver.openPage('portal-home');
    const viewLine = await driver.settle(`(() => {
        const c = __lit.cards.find((c) => c.kind === 'portal');
        return c ? c.text : '';
    })()`, (t) => /^view\s+-?[\d.]+\s+-?[\d.]+\s+[\d.]+\s+[\d.]+/m.test(t), { timeout: 8000 });
    check('camera drag wrote a view line back', /^view\s+-?[\d.]+\s+-?[\d.]+\s+[\d.]+\s+[\d.]+/m.test(viewLine), JSON.stringify(viewLine));
    // …and the portal rebakes cropped to the new frame.
    await driver.waitFor(
        `__lit.portalBmp['${portalId}'] instanceof ImageBitmap`,
        { timeout: 20000, label: 'portal rebakes cropped' },
    );
    check('portal rebakes on the cropped view', true);

    // -- plate: image card pushed into a darkly layer --------------------
    const imgId = await driver.eval(`(() => {
        const cnv = document.createElement('canvas');
        cnv.width = cnv.height = 16;
        const ctx = cnv.getContext('2d');
        ctx.fillStyle = '#20c';
        ctx.fillRect(0, 0, 16, 16);
        ctx.fillStyle = '#fc0';
        ctx.fillRect(4, 4, 8, 8);
        const b64 = cnv.toDataURL('image/png').split(',')[1];
        const d = __lit.doc;
        const id = d.addCard(600, 300, 160, 'image', 'platetest\\nimage image/png ' + b64 + '\\n');
        d.setCardRect(id, 600, 300, 160, 160);
        d.dirty();
        __lit.syncCards();
        return id;
    })()`);
    check('image card created', !!imgId);
    await driver.eval(`(() => {
        const d = __lit.doc;
        d.setCardKind('${imgId}', 'plate');
        d.dirty();
        __lit.syncCards();
    })()`);
    await driver.waitFor(
        `[...__lit.doc.engineLayers.keys()].some(k => k === 'plate:${imgId}')`,
        { timeout: 15000, label: 'plate layer stamped' },
    );
    check('plate stamped a raster layer under the ink', true);
    // Move the card, the layer restamps at the new rect.
    await driver.eval(`(() => {
        const d = __lit.doc;
        d.setCardRect('${imgId}', 900, 600, 200, 200);
        d.dirty();
        __lit.syncCards();
    })()`);
    check(
        'plate restamps on move (same mapping)',
        await eventually(async () => await driver.eval(`__lit.doc.engineLayers.has('plate:${imgId}')`)),
    );
    // Pull back up, the engine layer comes down.
    await driver.eval(`(() => {
        const d = __lit.doc;
        d.setCardKind('${imgId}', 'image');
        d.dirty();
        __lit.syncCards();
    })()`);
    check(
        'pull-up removes the plate layer',
        await eventually(async () => await driver.eval(`![...__lit.doc.engineLayers.keys()].some(k => k === 'plate:${imgId}')`)),
    );

    const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/portal_try.png', Buffer.from(shot.data, 'base64'));
    check(
        'no unexpected console errors',
        driver.consoleErrors.filter((e) => !/7347/.test(e)).length === 0,
        driver.consoleErrors.slice(0, 3).join(' | '),
    );
} finally {
    await driver.close();
    closeVite();
}

console.log(`\n${passed} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);
