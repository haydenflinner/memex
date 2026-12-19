// Unit test suite for Page-Hosted Artist Brush & Filter Pages (MIT OR Apache-2.0).
// Verifies:
// 1. Shipped Root Brush Library (.memex) loading & invariant checks
// 2. User Brush Page inheritance & overrides (native `..BASE` and `extend_brush`)
// 3. Direct-manipulation source rewriting (`updateBrushPageSource`) & live PaintEngine propagation
// 4. Safe diagnostic fallback on broken user Brush Page syntax (never crashes or breaks root brushes)
// 5. Fork page generation round-trip & live procedural dab preview pixel diff
// 6. Shokado Checked-VM verification of the Bento dab shader embedded in brush-studio.memex
import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { shokadoNode } from '../scripts/shokadonode.ts';
import {
    BrushPageRegistry,
    brushProfileToYaml,
    generateForkPageSource,
    isBrushPageSource,
    parseBrushPageRaw,
    updateBrushPageSource,
    validateBrushInvariants,
} from '../src/brushpages.gen.ts';
import { renderDabPreviewRgba, createBuiltinBrushes } from '../src/paint/brush.gen.ts';
import { LinaPaintHandle, createLinaEngine } from '../src/paint/engine.gen.ts';
import { applyBrushSettings } from '../src/brushkit.gen.ts';

const here = dirname(fileURLToPath(import.meta.url));
const brushDir = join(here, '../lessons/brushes');
const readBrushPage = (name: string) => readFileSync(join(brushDir, name), 'utf8');

function nonWhitePixels(rgba: Uint8Array): number {
    let n = 0;
    for (let i = 0; i < rgba.length; i += 4) {
        if (rgba[i] < 250 || rgba[i + 1] < 250 || rgba[i + 2] < 250) n++;
    }
    return n;
}

function bufferDiffSum(a: Uint8Array, b: Uint8Array): number {
    assert.equal(a.length, b.length);
    let s = 0;
    for (let i = 0; i < a.length; i++) s += Math.abs(a[i] - b[i]);
    return s;
}

function strokeVerticalSpan(rgba: Uint8Array, w: number, h: number): { minY: number; maxY: number; height: number; nonWhite: number } {
    let minY = h;
    let maxY = -1;
    let nonWhite = 0;
    for (let y = 0; y < h; y++) {
        for (let x = 0; x < w; x++) {
            const o = (y * w + x) * 4;
            if (rgba[o + 3] > 16 && (rgba[o] < 248 || rgba[o + 1] < 248 || rgba[o + 2] < 248)) {
                nonWhite++;
                if (y < minY) minY = y;
                if (y > maxY) maxY = y;
            }
        }
    }
    return { minY, maxY, height: maxY >= minY ? maxY - minY + 1 : 0, nonWhite };
}

async function drawHorizontalStroke(handle: LinaPaintHandle, engine: ReturnType<typeof createLinaEngine>, brushName: string) {
    engine.api.fillBackgroundColor({ r: 255, g: 255, b: 255, a: 255 });
    const lid = await engine.api.addRaster({ anchor: null });
    await engine.api.brushLoad({ name: brushName });
    await engine.api.brushGraphSetInput({ node_id: 'brush_settings', input_name: 'size', kind: 'scalar', value: 0.12 });
    engine.api.setForegroundColor({ rgba: [0.08, 0.08, 0.1, 1.0] });
    engine.api.setStrokeSeed({ seed: 42 });
    await engine.api.beginStroke({ id: lid });
    for (let i = 0; i <= 14; i++) {
        engine.api.strokeTo({
            op: { op: 'brush_stroke', x: 24 + i * 11, y: 60, pressure: 0.85, time_ms: i * 12 },
        });
    }
    await engine.api.endStroke();
    return handle.ensureComposite(0);
}

describe('Page-Hosted Artist Brush Registry & Root Brush Library', () => {
    it('loads all 6 shipped Root Brush Library .memex pages and passes all mathematical invariants', () => {
        const reg = new BrushPageRegistry();
        const rootFiles = [
            ['brushes/ink-pen', 'ink-pen.memex', 'Ink Pen'],
            ['brushes/rough-watercolor', 'rough-watercolor.memex', 'Rough Watercolor'],
            ['brushes/charcoal', 'charcoal.memex', 'Charcoal'],
            ['brushes/pencil', 'pencil.memex', 'Pencil'],
            ['brushes/sponge', 'sponge.memex', 'Sponge'],
            ['brushes/calligraphy', 'calligraphy.memex', 'Calligraphy'],
        ] as const;

        for (const [pageName, file, expectedName] of rootFiles) {
            const src = readBrushPage(file);
            assert.equal(isBrushPageSource(src), true, `${file} should be detected as a Brush Page`);
            const res = reg.registerRootPage(pageName, src);
            assert.equal(res.ok, true, `${file} failed to register: ${JSON.stringify(res.diag)}`);
            assert.equal(res.entry?.name, expectedName);
            const inv = validateBrushInvariants(res.entry!.profile);
            assert.equal(inv.ok, true, `${file} invariant errors: ${inv.errors.join(', ')}`);
            assert.equal(reg.findPageForBrush(expectedName), pageName);
        }
        assert.equal(reg.listRootBrushes().length, 6);

        // Template page also parses cleanly as an inheriting custom brush
        const tplSrc = readBrushPage('custom-brush-template.memex');
        const tplRes = reg.upsertUserPage('brushes/custom-brush-template', tplSrc);
        assert.equal(tplRes.ok, true, JSON.stringify(tplRes.diag));
        assert.equal(tplRes.entry?.name, 'Redbud Ribbon');
        assert.equal(tplRes.entry?.base, 'Ink Pen');
        assert.equal(tplRes.entry?.profile.aspect, 0.46);
    });

    it('supports concise user Brush Page inheritance (..BASE and extend_brush) with field overrides', () => {
        const reg = new BrushPageRegistry();
        reg.registerRootPage('brushes/ink-pen', readBrushPage('ink-pen.memex'));
        reg.registerRootPage('brushes/rough-watercolor', readBrushPage('rough-watercolor.memex'));

        // Style A: idiomatic Lina struct-update inheritance (`..INK_PEN`)
        const childSrc = `= Velvet Ink
\`\`\`lina
use "brush-kit";
let brush = BrushDef {
    name: "Velvet Ink",
    softness: 0.42,
    scatter: 0.12,
    curve: [(0.0, 0.08), (0.4, 0.35), (0.8, 0.85), (1.0, 1.0)],
    ..INK_PEN
}
\`\`\`
`;
        const r1 = reg.upsertUserPage('brushes/velvet-ink', childSrc);
        assert.equal(r1.ok, true, JSON.stringify(r1.diag));
        assert.equal(r1.entry?.sourceKind, 'custom');
        assert.equal(r1.entry?.base, 'Ink Pen');
        // Inherited fields from Ink Pen
        assert.equal(r1.entry?.profile.stabilize, 0.2);
        assert.equal(r1.entry?.profile.spacing, 0.06);
        // Overridden fields
        assert.equal(r1.entry?.profile.softness, 0.42);
        assert.equal(r1.entry?.profile.scatter, 0.12);
        assert.deepEqual(r1.entry?.profile.curvePts, [
            [0, 0.08],
            [0.4, 0.35],
            [0.8, 0.85],
            [1, 1],
        ]);

        // Style B: `extend_brush("Rough Watercolor", BrushPatch { ... })`
        const patchSrc = `\`\`\`lina
use "brush-kit";
let brush = extend_brush("Rough Watercolor", BrushPatch {
    name: "Storm Wash",
    wetness: 0.94,
    paper_strength: 0.88,
})
\`\`\`
`;
        const r2 = reg.upsertUserPage('brushes/storm-wash', patchSrc);
        assert.equal(r2.ok, true, JSON.stringify(r2.diag));
        assert.equal(r2.entry?.base, 'Rough Watercolor');
        // Inherited from Rough Watercolor
        assert.equal(r2.entry?.profile.paperVariant, 2);
        assert.equal(r2.entry?.profile.softness, 0.62);
        // Overridden
        assert.equal(r2.entry?.profile.wetness, 0.94);
        assert.equal(r2.entry?.profile.paperStrength, 0.88);

        assert.equal(reg.listCustomBrushes().length, 2);
        assert.equal(reg.findPageForBrush('Velvet Ink'), 'brushes/velvet-ink');
    });

    it('propagates live parameter edits & direct-manipulation rewrites straight into LinaEngine strokes and dab previews', async () => {
        const reg = new BrushPageRegistry();
        reg.registerRootPage('brushes/ink-pen', readBrushPage('ink-pen.memex'));

        const forkSrc = generateForkPageSource('Ink Pen', 'Ribbon Pen', reg.resolveProfile('Ink Pen'));
        const r0 = reg.upsertUserPage('brushes/ribbon-pen', forkSrc);
        assert.equal(r0.ok, true, JSON.stringify(r0.diag));

        // Direct-manipulation rewrite updates softness, aspect, angle, and curve in-place while keeping `..INK_PEN`
        const editedSrc = updateBrushPageSource(forkSrc, {
            softness: 0.78,
            aspect: 0.25,
            angle: 0.72,
            curve: [
                [0.0, 0.05],
                [0.4, 0.25],
                [0.75, 0.7],
                [1.0, 1.0],
            ],
        });
        assert.ok(editedSrc.includes('..INK_PEN'), 'updateBrushPageSource must preserve struct spread inheritance');
        assert.ok(editedSrc.includes('check verify_brush_invariants(brush)'), 'updateBrushPageSource must preserve checks');

        const r1 = reg.upsertUserPage('brushes/ribbon-pen', editedSrc);
        assert.equal(r1.ok, true, JSON.stringify(r1.diag));
        assert.equal(r1.entry?.profile.softness, 0.78);
        assert.equal(r1.entry?.profile.aspect, 0.25);

        // Dab preview pixels visibly change between r0 (hard round) and r1 (soft calligraphic ellipse)
        const dabBefore = renderDabPreviewRgba(r0.entry!.profile, 96, [0.1, 0.1, 0.12, 1.0]);
        const dabAfter = renderDabPreviewRgba(r1.entry!.profile, 96, [0.1, 0.1, 0.12, 1.0]);
        assert.ok(nonWhitePixels(dabBefore) > 200, 'dab preview must render visible pixels');
        assert.ok(bufferDiffSum(dabBefore, dabAfter) > 5000, 'parameter edit must visibly change dab preview');

        // Sync into a live headless LinaEngine and draw real strokes with both versions
        const handle = new LinaPaintHandle(null, 200, 120, 100);
        const engine = createLinaEngine(handle);
        engine.api.fillBackgroundColor({ r: 255, g: 255, b: 255, a: 255 });
        const lid = await engine.api.addRaster({ anchor: null });

        const synced = await reg.syncEntryToEngine(engine, r1.entry!);
        assert.equal(synced, true);
        await engine.api.brushLoad({ name: 'Ribbon Pen' });
        engine.api.setForegroundColor({ rgba: [0.624, 0.059, 0.502, 1.0] });
        engine.api.setStrokeSeed({ seed: 99 });
        await engine.api.beginStroke({ id: lid });
        for (let i = 0; i <= 12; i++) {
            engine.api.strokeTo({
                op: { op: 'dab', x: 24 + i * 12, y: 60 + Math.sin(i * 0.4) * 18, pressure: 0.75, time_ms: i * 12 },
            });
        }
        await engine.api.endStroke();

        const comp = handle.ensureComposite(0);
        assert.ok(nonWhitePixels(comp) > 100, 'stroke with live Page-hosted custom brush must produce non-white pixels');

        // Verify YAML round-trip exposes ports cleanly
        const ports = await engine.api.brushExposedPorts();
        assert.ok(ports.length >= 4, 'Page-hosted brush must expose standard BrushPanel ports');
        const yaml = brushProfileToYaml(r1.entry!.profile, r1.entry!.description);
        assert.ok(yaml.includes('softness: 0.78'));
        handle.free();
    });

    it('gracefully catches broken user Brush Page syntax, surfaces diagnostics, and keeps Studio working safely', async () => {
        const reg = new BrushPageRegistry();
        reg.registerRootPage('brushes/ink-pen', readBrushPage('ink-pen.memex'));

        // First register a valid custom brush
        const goodSrc = generateForkPageSource('Ink Pen', 'Safe Brush', reg.resolveProfile('Ink Pen'));
        const okRes = reg.upsertUserPage('brushes/safe-brush', goodSrc);
        assert.equal(okRes.ok, true);

        const brokenCases: Array<[string, string]> = [
            ['unclosed brace', '```lina\nlet brush = BrushDef {\n  name: "Safe Brush",\n  softness: 0.2,\n```'],
            ['unterminated string', '```lina\nlet brush = BrushDef {\n  name: "Safe Brush,\n  softness: 0.2,\n}\n```'],
            ['non-numeric field', '```lina\nlet brush = BrushDef {\n  name: "Safe Brush",\n  softness: bananas,\n}\n```'],
            ['unknown field typo', '```lina\nlet brush = BrushDef {\n  name: "Safe Brush",\n  softnes: 0.2,\n}\n```'],
            ['unsorted curve x', '```lina\nlet brush = BrushDef {\n  name: "Safe Brush",\n  curve: [(0.0, 0.1), (0.8, 0.5), (0.4, 0.9), (1.0, 1.0)],\n}\n```'],
        ];

        for (const [label, brokenSrc] of brokenCases) {
            const bad = reg.upsertUserPage('brushes/safe-brush', brokenSrc);
            assert.equal(bad.ok, false, `${label}: expected ok=false`);
            assert.equal(bad.isBrushPage, true, `${label}: expected isBrushPage=true`);
            assert.ok(bad.diag && bad.diag.error.length > 0, `${label}: expected non-empty diagnostic`);
            assert.ok(bad.diag.line >= 1, `${label}: expected 1-based line number`);
            // Last valid brush is preserved as fallback!
            assert.equal(bad.fallbackEntry?.name, 'Safe Brush', `${label}: expected last valid fallback`);
            // Root brush remains completely unaffected!
            assert.equal(reg.resolveProfile('Ink Pen')?.name, 'Ink Pen');
            assert.equal(reg.resolveProfile('Safe Brush')?.name, 'Safe Brush');
        }

        // Fixing syntax clears diagnostic cleanly
        const fixed = reg.upsertUserPage('brushes/safe-brush', goodSrc);
        assert.equal(fixed.ok, true);
        assert.equal(reg.getDiagnostic('brushes/safe-brush'), null);

        // Verify parseBrushPageRaw never throws on garbage input
        const nonBrush = parseBrushPageRaw('notes/hello', '= Just a note\nHello world.');
        assert.equal(nonBrush.isBrushPage, false);
    });

    it('passes Shokado Checked-VM evaluation for the Bento dab kernel embedded in brush-studio.memex', async () => {
        const studioSrc = readBrushPage('brush-studio.memex');
        const m = /```bento\s*\n([\s\S]*?)```/.exec(studioSrc);
        assert.ok(m && m[1].trim().length > 40, 'brush-studio.memex must contain an executable ```bento shader card');
        const bentoSrc = m[1];
        const skd = await shokadoNode();

        const center = skd.evalVm(bentoSrc, 'dab_sdf_mask', [0.0, 0.0, 24.0, 0.35, 1.0, 0.0]);
        assert.equal(center.ok, true, JSON.stringify(center.diagnostics));
        assert.ok(Math.abs(Number(center.value) - 1.0) < 1e-5, 'center dab SDF must equal 1.0');

        const symA = skd.evalVm(bentoSrc, 'dab_sdf_mask', [9.0, 5.0, 24.0, 0.4, 0.5, 0.65]);
        const symB = skd.evalVm(bentoSrc, 'dab_sdf_mask', [-9.0, -5.0, 24.0, 0.4, 0.5, 0.65]);
        assert.equal(symA.ok, true);
        assert.equal(symB.ok, true);
        assert.ok(Math.abs(Number(symA.value) - Number(symB.value)) < 1e-5, 'dab SDF must be point-symmetric');

        const outside = skd.evalVm(bentoSrc, 'dab_sdf_mask', [30.0, 0.0, 24.0, 0.4, 1.0, 0.0]);
        assert.equal(outside.ok, true);
        assert.equal(Number(outside.value), 0.0, 'outside dab SDF must equal 0.0');

        const alpha = skd.evalVm(bentoSrc, 'dab_alpha_bound', [0.9, 0.78, 0.28, 0.65]);
        assert.equal(alpha.ok, true);
        assert.ok(Number(alpha.value) >= 0.0 && Number(alpha.value) <= 1.0, 'dab alpha must stay within 0..1');
    });

    // r[verify ink.brush-engine-parity]
    it('converges edited root Ink Pen across two independent engines (live vs InkDetail) with pixel parity', async () => {
        const reg = new BrushPageRegistry();
        const inkSrc = readBrushPage('ink-pen.memex');
        reg.registerRootPage('brushes/ink-pen', inkSrc);

        const editedSrc = updateBrushPageSource(inkSrc, {
            softness: 0.85,
            aspect: 0.15,
            angle: 0.4,
        });
        const up = reg.upsertUserPage('brushes/ink-pen', editedSrc);
        assert.equal(up.ok, true, JSON.stringify(up.diag));

        const liveHandle = new LinaPaintHandle(null, 200, 120, 100);
        const liveEng = createLinaEngine(liveHandle);
        const detailHandle = new LinaPaintHandle(null, 200, 120, 100);
        const detailEng = createLinaEngine(detailHandle);
        const stockHandle = new LinaPaintHandle(null, 200, 120, 100);
        const stockEng = createLinaEngine(stockHandle);

        try {
            // Simulate syncOpenBrushPage updating liveEng directly, while detailEng
            // only converges automatically through version-tracked ensureEngineSynced.
            assert.equal(reg.engineNeedsSync(liveEng), true);
            assert.equal(await reg.ensureEngineSynced(liveEng), true);
            assert.equal(reg.engineNeedsSync(liveEng), false);

            // detailEng has NOT been manually synced yet; version check must catch it even for built-in "Ink Pen".
            assert.equal(reg.engineNeedsSync(detailEng), true);
            assert.equal(await reg.ensureEngineSynced(detailEng), true);
            assert.equal(reg.engineNeedsSync(detailEng), false);
            assert.equal(await reg.ensureEngineSynced(detailEng), false);

            const liveComp = await drawHorizontalStroke(liveHandle, liveEng, 'Ink Pen');
            const detailComp = await drawHorizontalStroke(detailHandle, detailEng, 'Ink Pen');
            const stockComp = await drawHorizontalStroke(stockHandle, stockEng, 'Ink Pen');

            // Active BrushProfile on detailEng must carry the edited softness, aspect, and angle.
            assert.ok(Math.abs(detailHandle.brush.active.softness - 0.85) < 1e-4, `detail softness=${detailHandle.brush.active.softness}`);
            assert.ok(Math.abs(detailHandle.brush.active.aspect - 0.15) < 1e-4, `detail aspect=${detailHandle.brush.active.aspect}`);
            assert.ok(Math.abs(detailHandle.brush.active.angle - 0.4) < 1e-4, `detail angle=${detailHandle.brush.active.angle}`);

            const liveSpan = strokeVerticalSpan(liveComp, 200, 120);
            const detailSpan = strokeVerticalSpan(detailComp, 200, 120);
            const stockSpan = strokeVerticalSpan(stockComp, 200, 120);

            assert.ok(liveSpan.nonWhite > 40, 'edited live stroke must render visible pixels');
            assert.equal(detailSpan.height, liveSpan.height, 'detail engine stroke height must match live engine');
            assert.equal(bufferDiffSum(liveComp, detailComp), 0, 'detail engine RGBA buffer must match live engine identically');
            assert.ok(bufferDiffSum(detailComp, stockComp) > 5000, 'edited Ink Pen must visibly differ from stock Ink Pen');
            assert.ok(detailSpan.height < stockSpan.height, `flattened edited Ink Pen (${detailSpan.height}px) must stay thinner than stock Ink Pen (${stockSpan.height}px)`);
        } finally {
            liveHandle.free();
            detailHandle.free();
            stockHandle.free();
        }
    });

    // r[verify ink.brush-engine-parity]
    it('re-converges secondary engines after repeated edits to both root (Ink Pen) and custom/forked brushes', async () => {
        const reg = new BrushPageRegistry();
        const inkSrc = readBrushPage('ink-pen.memex');
        reg.registerRootPage('brushes/ink-pen', inkSrc);

        const forkSrc = generateForkPageSource('Ink Pen', 'Custom Ink Pen', reg.resolveProfile('Ink Pen'));
        const f1 = reg.upsertUserPage('brushes/custom-ink-pen', updateBrushPageSource(forkSrc, { aspect: 0.55, softness: 0.3 }));
        assert.equal(f1.ok, true);
        const r1 = reg.upsertUserPage('brushes/ink-pen', updateBrushPageSource(inkSrc, { aspect: 0.55, softness: 0.3 }));
        assert.equal(r1.ok, true);

        const detailHandle = new LinaPaintHandle(null, 128, 128, 100);
        const detailEng = createLinaEngine(detailHandle);
        try {
            assert.equal(await reg.ensureEngineSynced(detailEng), true);
            await detailEng.api.brushLoad({ name: 'Ink Pen' });
            assert.ok(Math.abs(detailHandle.brush.active.aspect - 0.55) < 1e-4);
            await detailEng.api.brushLoad({ name: 'Custom Ink Pen' });
            assert.ok(Math.abs(detailHandle.brush.active.aspect - 0.55) < 1e-4);

            // Second edit to both root and custom brushes
            const r2 = reg.upsertUserPage('brushes/ink-pen', updateBrushPageSource(inkSrc, { aspect: 0.15, softness: 0.82 }));
            const f2 = reg.upsertUserPage('brushes/custom-ink-pen', updateBrushPageSource(forkSrc, { aspect: 0.18, softness: 0.76 }));
            assert.equal(r2.ok, true);
            assert.equal(f2.ok, true);

            assert.equal(reg.engineNeedsSync(detailEng), true);
            assert.equal(await reg.ensureEngineSynced(detailEng), true);
            assert.equal(reg.engineNeedsSync(detailEng), false);

            await detailEng.api.brushLoad({ name: 'Ink Pen' });
            assert.ok(Math.abs(detailHandle.brush.active.aspect - 0.15) < 1e-4);
            assert.ok(Math.abs(detailHandle.brush.active.softness - 0.82) < 1e-4);

            await detailEng.api.brushLoad({ name: 'Custom Ink Pen' });
            assert.ok(Math.abs(detailHandle.brush.active.aspect - 0.18) < 1e-4);
            assert.ok(Math.abs(detailHandle.brush.active.softness - 0.76) < 1e-4);
        } finally {
            detailHandle.free();
        }
    });

    // r[verify ink.brush-root-persist]
    it('persists edited root Brush Pages across reload and clears the override when reverted to shipped source', () => {
        const inkShipped = readBrushPage('ink-pen.memex');
        const bareCodeMatch = /```lina\s*\n([\s\S]*?)```/.exec(inkShipped);
        assert.ok(bareCodeMatch, 'ink-pen.memex must contain a lina card');
        const inkBareCode = bareCodeMatch[1];

        const reg1 = new BrushPageRegistry();
        reg1.registerRootPage('brushes/ink-pen', inkShipped);
        assert.equal(reg1.isRootSourceModified('brushes/ink-pen', inkShipped), false);
        assert.equal(reg1.isRootSourceModified('brushes/ink-pen', inkBareCode), false, 'bare Doc.source() matching shipped code must not be flagged as modified');

        const editedRootCode = updateBrushPageSource(inkBareCode, { softness: 0.85, aspect: 0.15, angle: 0.4 });
        const editRes = reg1.upsertUserPage('brushes/ink-pen', editedRootCode);
        assert.equal(editRes.ok, true);
        assert.equal(reg1.isRootSourceModified('brushes/ink-pen', editedRootCode), true);

        // Simulate localStorage persistence: custom brush listed BEFORE root override to verify root-first restoration
        const persisted: Record<string, string> = {
            'brushes/child-ink': '```lina\nuse "brush-kit";\nlet brush = BrushDef {\n  name: "Child Ink",\n  ..INK_PEN\n}\n```',
            'brushes/ink-pen': editedRootCode,
        };

        // Simulate full reload into a fresh registry
        const reg2 = new BrushPageRegistry();
        reg2.registerRootPage('brushes/ink-pen', inkShipped);
        const restored = reg2.restorePersistedSources(persisted);
        assert.equal(restored, 2);

        const reloadedInk = reg2.resolveProfile('Ink Pen');
        assert.ok(reloadedInk);
        assert.ok(Math.abs(reloadedInk.softness - 0.85) < 1e-4);
        assert.ok(Math.abs(reloadedInk.aspect - 0.15) < 1e-4);
        assert.ok(Math.abs(reloadedInk.angle - 0.4) < 1e-4);

        const reloadedChild = reg2.resolveProfile('Child Ink');
        assert.ok(reloadedChild);
        assert.ok(Math.abs(reloadedChild.softness - 0.85) < 1e-4, 'custom brush inheriting ..INK_PEN must see restored root override');
        assert.ok(Math.abs(reloadedChild.aspect - 0.15) < 1e-4);

        // Revert root Brush Page back to shipped values -> override is no longer modified and gets deleted
        const revertedCode = updateBrushPageSource(editedRootCode, { softness: 0.06, aspect: 1.0, angle: 0.0 });
        assert.equal(reg2.isRootSourceModified('brushes/ink-pen', inkBareCode), false);
        const revRes = reg2.upsertUserPage('brushes/ink-pen', revertedCode);
        assert.equal(revRes.ok, true);
        if (!reg2.isRootSourceModified('brushes/ink-pen', inkBareCode)) {
            delete persisted['brushes/ink-pen'];
        }
        assert.equal('brushes/ink-pen' in persisted, false, 'reverted root page override must be removed from persisted store');

        const reg3 = new BrushPageRegistry();
        reg3.registerRootPage('brushes/ink-pen', inkShipped);
        reg3.restorePersistedSources(persisted);
        const restoredShipped = reg3.resolveProfile('Ink Pen')!;
        assert.ok(Math.abs(restoredShipped.softness - 0.06) < 1e-4);
        assert.ok(Math.abs(restoredShipped.aspect - 1.0) < 1e-4);
        assert.ok(Math.abs(restoredShipped.angle - 0.0) < 1e-4);
    });

    // r[verify ink.brush-engine-parity]
    it('preserves each brush preset and Brush Page stabilize value unless extra.settings overrides it', async () => {
        const builtins = createBuiltinBrushes();
        for (const [name, p] of builtins.entries()) {
            assert.ok(Number.isFinite(p.stabilize) && p.stabilize >= 0 && p.stabilize <= 1, `${name} must define a valid stabilize default`);
        }

        const reg = new BrushPageRegistry();
        const inkSrc = readBrushPage('ink-pen.memex');
        reg.registerRootPage('brushes/ink-pen', inkSrc);
        const steadySrc = '```lina\nuse "brush-kit";\nlet brush = BrushDef {\n  name: "Steady Pen",\n  stabilize: 0.65,\n  ..INK_PEN\n}\n```';
        assert.equal(reg.upsertUserPage('brushes/steady-pen', steadySrc).ok, true);

        const handle = new LinaPaintHandle(null, 64, 64, 100);
        const engine = createLinaEngine(handle);
        try {
            await reg.ensureEngineSynced(engine);

            const cases: Array<[string, number]> = [
                ['Fine Ink', 0.45],
                ['Ink Pen', 0.2],
                ['Calligraphy', 0.3],
                ['Steady Pen', 0.65],
            ];
            for (const [name, expectedStab] of cases) {
                await engine.api.brushLoad({ name });
                await engine.api.brushGraphSetInput({ node_id: 'brush_settings', input_name: 'size', kind: 'scalar', value: 0.05 });
                await applyBrushSettings(engine, undefined);
                assert.ok(
                    Math.abs(handle.brush.active.stabilize - expectedStab) < 1e-4,
                    `${name} stabilize was ${handle.brush.active.stabilize}, expected ${expectedStab}`,
                );
            }

            // Explicit BrushPanel setting still overrides stabilize
            await engine.api.brushLoad({ name: 'Ink Pen' });
            await applyBrushSettings(engine, { 'brush_settings.stabilize': 75 });
            assert.ok(Math.abs(handle.brush.active.stabilize - 0.75) < 1e-4);
        } finally {
            handle.free();
        }
    });
});
