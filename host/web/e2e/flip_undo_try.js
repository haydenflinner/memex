// Flip-card engine undo E2E: paint strokes through the real engine API
// (the same calls flipDown/flipMove/flipUp enqueue), then `u`/`⌘Z` and
// redo. Asserting on the saved document's composite pixels, so the
// readback/save path is exercised at the same time. historyStatus
// asserts the undo stack stays one-entry-per-stroke: scaffold and
// onion-skin view sync must not record undo entries (the old bug.
// ⌘Z ate invisible view ops instead of strokes).
// Usage: node flip_undo_try.js
import { Driver, settled } from './drive.js';
import { serve } from './serve.js';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
const { base: BASE, close: closeVite } = await serve();

let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const d = await Driver.launch();
try {
    // `?home`: the library visit's arrival landing fires whenever the
    // catalog lands (~5s), on a plain boot it would swap the scratch
    // page out from under the probe.
    await d.boot(BASE + '?home');
    await d.openPage('flipundo-e2e');

    // A fresh flip card on the scratch page.
    const cardId = await d.eval(`__lit.doc.addCard(60, 60, 320, 'flip', '')`, true);
    await d.eval(`__lit.syncCards()`, true);
    check('flip card added', !!cardId, String(cardId));
    const loaded = await d.waitFor(`__flip.engs.get('${cardId}')?.loaded`, { timeout: 30000, label: 'flip engine' })
        .then(() => true).catch(() => false);
    check('flip engine loaded', loaded);

    // Helpers injected once, stroke driver + composite pixel counter.
    await d.eval(`(() => {
        const pollGap = () => new Promise((r) => setTimeout(r, 16)); // poll interval for the save readback
        window.__fu = {
            inkLayer(id) {
                const fe = __flip.engs.get(id);
                const kids = fe.kids.get(fe.frames[0]) ?? [];
                return kids.find((k) => k.name === 'ink')?.id ?? kids.find((k) => k.paintable)?.id ?? kids[0]?.id;
            },
            async stroke(id, y0) {
                const fe = __flip.engs.get(id);
                const layer = this.inkLayer(id);
                await __lit.doc.loadInk(fe.engine, 'Ink Pen', 0.3, false, { color: [0.1, 0.1, 0.1, 1] });
                await fe.engine.api.beginStroke({ id: layer }).catch((e) => console.log('beginStroke:', e));
                for (let i = 0; i < 20; i++) {
                    fe.engine.api.strokeTo({ op: {
                        op: 'brush_stroke',
                        x: 40 + i * 10, y: y0 + Math.sin(i / 3) * 10,
                        pressure: 0.5, x_tilt: 0, y_tilt: 0, rotation: 0,
                        tangential_pressure: 0, time_ms: i * 16,
                    }});
                }
                fe.engine.api.endStroke();
            },
            // Dark ink pixels in the document composite (engine truth,
            // exercises the same readback path saveDarkly uses).
            async inkPx(id) {
                const fe = __flip.engs.get(id);
                await fe.engine.api.startSaveDocument();
                let p = null;
                for (let i = 0; i < 300 && !p; i++) {
                    p = await fe.engine.api.pollSaveResult();
                    if (!p) await pollGap();
                }
                if (!p) return -1;
                const rgba = p.bytes.subarray(p.manifestLen, p.manifestLen + p.compositeLen);
                let n = 0;
                for (let i = 0; i < rgba.length; i += 4) if (rgba[i] < 128) n++;
                return n;
            },
        };
    })()`);

    const base = await d.eval(`__fu.inkPx('${cardId}')`, true);
    console.log(`  baseline ink px: ${base}`);
    check('save/readback works (composite polls out)', base >= 0);

    // Scaffold + boot-time view sync must leave a clean stack, the
    // clearHistory baseline is what makes ⌘Z reach strokes directly.
    const hs0 = await d.eval(`__flip.engs.get('${cardId}').engine.api.historyStatus()`, true);
    check('scaffold leaves empty undo stack', hs0?.undo === 0, JSON.stringify(hs0));

    // --- stroke 1 → undo → redo -------------------------------------
    await d.eval(`__fu.stroke('${cardId}', 80)`, true);
    const px = () => d.eval(`__fu.inkPx('${cardId}')`, true);
    const s1 = await settled(px, (v) => v > base + 50);
    console.log(`  after stroke 1: ${s1}`);
    check('stroke 1 paints ink', s1 > base + 50, `base=${base} s1=${s1}`);
    const hs1 = await d.eval(`__flip.engs.get('${cardId}').engine.api.historyStatus()`, true);
    check('one stroke = one undo entry', hs1?.undo === 1, JSON.stringify(hs1));

    await d.eval(`__flip.engs.get('${cardId}').engine.api.undo()`);
    const u1 = await settled(px, (v) => v >= 0 && v < s1 - 50);
    console.log(`  after undo: ${u1}`);
    check('undo removes stroke 1', u1 >= 0 && u1 < s1 - 50, `s1=${s1} u1=${u1}`);

    await d.eval(`__flip.engs.get('${cardId}').engine.api.redo()`);
    const r1 = await settled(px, (v) => v > u1 + 50);
    console.log(`  after redo: ${r1}`);
    check('redo restores stroke 1', r1 > u1 + 50, `u1=${u1} r1=${r1}`);

    // --- two strokes, one undo removes only the second ---------------
    await d.eval(`__fu.stroke('${cardId}', 160)`, true);
    const s2 = await settled(px, (v) => v > r1 + 50);
    console.log(`  after stroke 2: ${s2}`);
    const hs2 = await d.eval(`__flip.engs.get('${cardId}').engine.api.historyStatus()`, true);
    check('two strokes = two undo entries (no view-sync pollution)', hs2?.undo === 2, JSON.stringify(hs2));
    await d.eval(`__flip.engs.get('${cardId}').engine.api.undo()`);
    const u2 = await settled(px, (v) => v >= r1 - 30 && v < s2 - 50);
    console.log(`  after undo 2: ${u2}`);
    check('undo removes only stroke 2', u2 >= r1 - 30 && u2 < s2 - 50, `r1=${r1} s2=${s2} u2=${u2}`);

    // --- the real key path: `u` while the flip canvas has focus ------
    // y=40: a band clear of strokes 1+2 AND inside the ~240×160 doc,
    // a clipped stroke would make this check vacuous.
    await d.eval(`__fu.stroke('${cardId}', 40)`, true);
    const s3 = await settled(px, (s3) => s3 > u2 + 50);
    check('stroke 3 paints ink', s3 > u2 + 50, `u2=${u2} s3=${s3}`);
    // focus the flip canvas, then 'u'
    const cv = await d.eval(`(() => {
        const cv = document.querySelector('[data-card-id="${cardId}"] canvas');
        if (cv) { cv.tabIndex = 0; cv.focus(); }
        return !!cv;
    })()`, true);
    check('flip canvas focusable', cv);
    await d.key('u');
    const u3 = await settled(px, (v) => v >= 0 && v < s3 - 50);
    console.log(`  after u key: ${u3} (was ${s3})`);
    check('u key undoes stroke 3', u3 >= 0 && u3 < s3 - 50, `s3=${s3} u3=${u3}`);

    // --- rapid undo/redo serialization -------------------------------
    await d.eval(`(() => {
        const api = __flip.engs.get('${cardId}').engine.api;
        api.undo(); api.undo(); api.redo(); api.redo(); api.redo();
    })()`);
    // inkPx's save readback queues behind the five history ops
    const rapid = await px();
    console.log(`  after rapid u/u/r/r/r: ${rapid}`);
    check('rapid undo/redo settles without wedging', rapid >= 0, String(rapid));

    const errs = d.consoleErrors.filter((e) => !/favicon|127\.0\.0\.1:7347/i.test(e));
    check('no console errors', !errs.length, errs.slice(0, 3).join(' | '));
} finally {
    await d.close();
    closeVite();
}
process.exitCode = ok ? 0 : 1;
