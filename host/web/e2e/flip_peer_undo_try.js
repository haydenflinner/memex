// Flip-card peer undo E2E: two persons sharing a page (e2e/livenet.js).
// A draws two strokes on a flip card, then undoes. B must see each
// state through the `darkly blob:` sync: the card text carries the hash,
// the bytes ride the host's blob store, and B's own Darkly engine
// openDocuments it. Asserts on B's composite
// pixels via startSaveDocument/pollSaveResult.
//
//     node e2e/flip_peer_undo_try.js
import { startNet, livePair } from './livenet.js';

const net = await startNet();

let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
async function poll(d, expr, ms = 30000) {
    return (await d.poll(expr, Boolean, { timeout: ms, interval: 100 })).value || null;
}

const PAGE = 'flip-peer-room';
const [A, B] = await net.browsers(2);

// Injected once per browser: stroke driver + composite pixel counter
// (same calls flipDown/flipMove/flipUp enqueue; same readback path
// saveDarkly uses).
const inject = async (d, cardId) =>
    d.eval(`(() => {
        window.__fu = {
            inkLayer() {
                const fe = __flip.engs.get('${cardId}');
                const kids = fe.kids.get(fe.frames[0]) ?? [];
                return kids.find((k) => k.name === 'ink')?.id ?? kids.find((k) => k.paintable)?.id ?? kids[0]?.id;
            },
            async stroke(y0) {
                const fe = __flip.engs.get('${cardId}');
                const layer = this.inkLayer();
                // thin enough that each stroke adds ink of its own (0.3 covered most of
                // the 320x172 card), thick enough to clear the 2000 px bar
                await __lit.doc.loadInk(fe.engine, 'Ink Pen', 0.12, false, { color: [0.1, 0.1, 0.1, 1] });
                fe.strokeOpen = true;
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
                fe.strokeOpen = false;
                // Pen-up bookkeeping: the pointer path runs flipDirty →
                // debounced flipSaveNow, which is what writes the
                // darkly-blob line a peer can receive. Raw api calls
                // skip it, so the save is kicked explicitly.
                __flip.save('${cardId}');
            },
            async inkPx() {
                const fe = __flip.engs.get('${cardId}');
                if (!fe?.loaded) return -1;
                // One snapshot at a time per engine: collect whatever an
                // earlier, slower readback left in flight before asking anew.
                const collect = async (ms) => {
                    for (let i = 0, t0 = Date.now(); Date.now() - t0 < ms; i++) {
                        const r = await fe.engine.api.pollSaveResult();
                        if (r) return r;
                        await new Promise((r) => setTimeout(r, 16)); // poll interval for the readback
                    }
                    return null;
                };
                let p = null;
                for (let t = 0; t < 8 && !p; t++) {
                    try {
                        await fe.engine.api.startSaveDocument();
                        p = await collect(20000);
                    } catch (e) {
                        window.__fuErr = JSON.stringify(e, Object.getOwnPropertyNames(e ?? {})) || String(e);
                        await collect(5000); // an earlier save still in flight: drain it, then retry
                    }
                }
                if (!p) return -3;
                const rgba = p.bytes.subarray(p.manifestLen, p.manifestLen + p.compositeLen);
                let n = 0;
                for (let i = 0; i < rgba.length; i += 4) if (rgba[i] < 128) n++;
                return n;
            },
        };
    })()`);

try {
    // ── A makes the page with a flip card and shares it with B ──
    let cardId = '';
    await livePair(net, A, B, PAGE, {
        prep: async (d) => {
            cardId = await d.eval(
                `(() => { const id = __lit.doc.addCard(60, 60, 320, 'flip', ''); __lit.doc.dirty(); __lit.syncCards(); return id; })()`,
                true,
            );
        },
    });
    check('flip card added', !!cardId, String(cardId));
    check('A flip engine loaded', !!(await poll(A, `__flip.engs.get('${cardId}')?.loaded`, 60000)));
    await inject(A, cardId);
    check('B sees flip card', !!(await poll(B, `__lit.doc.cards().some(c => c.id === '${cardId}')`, 30000)));
    check('B flip engine loaded', !!(await poll(B, `__flip.engs.get('${cardId}')?.loaded`, 60000)));
    await inject(B, cardId);
    // `poll` treats falsy as not-yet, box the count in a string so a
    // legit 0 (blank baseline) and the error codes (-1/-2/-3) both
    // surface instead of looking identical to a timeout.
    const bBaseRaw = await poll(B, `(async () => { try { return 'n:' + (await __fu.inkPx()); } catch (e) { return 'threw:' + e; } })()`, 30000);
    const bBase = bBaseRaw?.startsWith('n:') ? parseInt(bBaseRaw.slice(2), 10) : null;
    console.log(`  B baseline ink px: ${bBase} (${bBaseRaw})`);
    check('B readback works', bBase !== null && bBase >= 0, String(bBaseRaw));

    // ── A draws, B watches ──
    await A.eval(`__fu.stroke(80)`, true);
    const b1 = await poll(B, `(async () => { const n = await __fu.inkPx(); return n > ${(bBase ?? 0) + 2000} ? n : null; })()`, 45000);
    console.log(`  B after A stroke 1: ${b1}`);
    check('B received stroke 1 via blob sync', !!b1, `b1=${b1}`);

    await A.eval(`__fu.stroke(40)`, true);
    const b2 = await poll(B, `(async () => { const n = await __fu.inkPx(); return n > ${(b1 ?? 0) + 2000} ? n : null; })()`, 45000);
    console.log(`  B after A stroke 2: ${b2}`);
    check('B received stroke 2 via blob sync', !!b2, `b2=${b2}`);

    // ── A undoes, B must see the reverted doc ──
    // flipUndo also runs flipSync/flipApplyView/flipDirty, the raw
    // api call needs its own save kick or the blob line never moves.
    await A.eval(`__flip.engs.get('${cardId}').engine.api.undo(); __flip.save('${cardId}')`);
    const b3 = await poll(
        B,
        `(async () => { const n = await __fu.inkPx(); return n >= 0 && n < ${(b2 ?? 1e9) - 2000} ? 'n:' + n : null; })()`,
        45000,
    );
    console.log(`  B after A undo: ${b3}`);
    check('B sees undo (stroke 2 reverted remotely)', !!b3, `b3=${b3} b2=${b2}`);

    await A.eval(`__flip.engs.get('${cardId}').engine.api.undo(); __flip.save('${cardId}')`);
    const b4 = await poll(B, `(async () => { const n = await __fu.inkPx(); return n >= 0 && n < ${(b1 ?? 1e9) - 2000} ? 'n:' + n : null; })()`, 45000);
    console.log(`  B after A undo x2: ${b4}`);
    const b4n = b4?.startsWith('n:') ? parseInt(b4.slice(2), 10) : null;
    check('B sees both strokes reverted', b4n !== null && b4n < (bBase ?? 0) + 500, `b4=${b4} base=${bBase}`);

    // ── peer gesture safety: B mid-stroke while A's save lands ──
    await A.eval(`__fu.stroke(60)`, true);
    await A.waitForIdle(); // the stroke's save landed before B opens a gesture
    await B.eval(`(async () => {
        const fe = __flip.engs.get('${cardId}');
        const layer = __fu.inkLayer();
        fe.strokeOpen = true;
        await fe.engine.api.beginStroke({ id: layer });
        window.__held = true;
    })()`, true);
    // A's save propagates while B holds an open gesture — B's engine
    // must not openDocument over the in-flight stroke.
    const b5 = await poll(B, `(async () => { const n = await __fu.inkPx(); return n > ${(bBase ?? 0) + 2000} ? n : null; })()`, 45000);
    check('B still live with held gesture', !!(await poll(B, `__flip.engs.get('${cardId}')?.loaded && !__flip.engs.get('${cardId}').dead`, 10000)));
    console.log(`  B ink after A stroke 3 (held gesture): ${b5}`);
    await B.eval(`(async () => {
        const fe = __flip.engs.get('${cardId}');
        fe.engine.api.strokeTo({ op: { op: 'brush_stroke', x: 100, y: 100, pressure: 0.5,
            x_tilt: 0, y_tilt: 0, rotation: 0, tangential_pressure: 0, time_ms: 0 } });
        fe.engine.api.endStroke();
        fe.strokeOpen = false;
    })()`, true);
    // After pen-up the pending foreign doc applies, no wedge.
    check('B engine survives deferred reload', !!(await poll(B, `__flip.engs.get('${cardId}')?.loaded`, 30000)));

    for (const [name, d] of [['A', A], ['B', B]]) {
        const errs = d.consoleErrors.filter((e) => !/favicon|127\.0\.0\.1:7347/i.test(e));
        check(`no console errors on ${name}`, !errs.length, errs.slice(0, 3).join(' | '));
    }
} finally {
    await net.stop();
}
process.exitCode = ok ? 0 : 1;
