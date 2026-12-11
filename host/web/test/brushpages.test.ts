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
import { renderDabPreviewRgba } from '../src/paint/brush.gen.ts';
import { LinaPaintHandle, createLinaEngine } from '../src/paint/engine.gen.ts';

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
});
