// Content-addressed computation cache: fields/sdf-fidget pays the mesh
// once in a fresh profile, a reopen of the same profile hits the durable
// shared layer, and fields/sdf-fidget-cache reuses the same notch artifact
// across a page boundary. Also breaks out first paint (first prose bake)
// from artifact completion (liveVals).
// r[verify app.prose.progressive]
//
//   node e2e/hashcache_try.js
//
// r[verify page.cache]
// r[verify page.cache.key]
// r[verify page.cache.absent]
// r[verify page.cache.exact]
// r[verify page.cache.verify]
// r[verify page.cache.writeback]
// r[verify page.cache.workerwarm]
// r[verify page.cache.bound]
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const profile = mkdtempSync(join(tmpdir(), 'hashcache-profile-'));

const cacheCount = async (d) => d.eval(`(async () => {
    const m = await __lit.mod('cachestore');
    await m.hashCacheIdle();
    return (await m.hashCacheKeys()).length;
})()`, true);

const probeOpen = async (d, page, images = 0) => {
    // The dev bundle mint is build machinery, not the page open being
    // measured. Wait for the listing before starting the clock; production
    // readers receive an already-minted bundle.
    await d.waitForBundle({ names: [page] });
    await d.eval(`(() => {
        clearInterval(window.__cacheProbeTimer);
        window.__litProseEvents = [];
        window.__cacheProbe = { t0: performance.now(), dom: 0, prose: 0, figures: 0, live: 0, beforeProse: Object.keys(__lit.proseBmp ?? {}) };
        window.__cacheProbeTimer = setInterval(() => {
            const p = window.__cacheProbe;
            const now = performance.now() - p.t0;
            const name = ${JSON.stringify(page)};
            const open = __lit.doc?.name?.() === name || __lit.doc?.name?.()?.endsWith('/' + name);
            if (!p.dom && open && (__lit.cards ?? []).length && (__lit.cards ?? []).every((c) => c.hidden || c.kind === 'eye' || c.kind === 'paper' || document.querySelector('.card[data-card-id="' + c.id + '"]'))) p.dom = now;
            if (!p.prose && open && Object.keys(__lit.proseBmp ?? {}).some((k) => !p.beforeProse.includes(k))) p.prose = now;
            if (!p.figures && ${images} === 0) p.figures = -1;
            if (!p.figures && open && ${images} > 0) {
                const imgs = [...document.querySelectorAll('.card.image img')];
                if (imgs.length >= ${images} && imgs.every((x) => x.complete && x.naturalWidth > 0)) p.figures = now;
            }
            if (!p.live && open && Object.keys(__lit.liveVals ?? {}).length) p.live = now;
            if (p.dom && p.prose && p.live && p.figures) clearInterval(window.__cacheProbeTimer);
        }, 10);
        return 1;
    })()`);
    const before = await d.eval(`JSON.stringify(window.__litCache ?? { writes: 0, reads: 0, verified: 0, mismatches: 0 })`);
    const t0 = Date.now();
    await d.openPage(page, { listed: true, timeout: 60000 });
    // Navigation does not clear the prior page's env synchronously. The
    // second page must wait for its own cache counters, not merely for any
    // live values, or the probe can read sdf-fidget's stale `vol`/`m`.
    const liveReady = page.endsWith('sdf-fidget-cache') ? `__lit.liveVals?.cache_hit_delta !== undefined` : `Object.keys(__lit.liveVals ?? {}).length > 0`;
    await d.waitFor(liveReady, { timeout: 240000, label: `${page} live values` });
    const probe = JSON.parse(await d.eval(`JSON.stringify(window.__cacheProbe)`));
    const after = JSON.parse(await d.eval(`JSON.stringify(window.__litCache ?? { writes: 0, reads: 0, verified: 0, mismatches: 0 })`));
    after.typesetDown = await d.eval(`(async () => (await __lit.mod('typesetclient')).typesetClient.down)()`, true).catch(() => null);
    after.proseTrace = await d.eval(`globalThis.__litProseTrace ?? null`).catch(() => null);
    after.proseEvents = await d.eval(`(globalThis.__litProseEvents ?? []).map((e) => ({ ...e, rel: Math.round(e.at - window.__cacheProbe.t0) }))`).catch(() => null);
    const vals = await d.eval(`JSON.parse(JSON.stringify(__lit.liveVals))`);
    after.liveCost = await d.eval(`(async () => JSON.parse(await (await __lit.mod('evalclient')).evalClient.liveCost()))()`, true).catch(() => null);
    const b0 = JSON.parse(before);
    return {
        wall: Date.now() - t0,
        probe,
        vals,
        writes: (after.writes ?? 0) - (b0.writes ?? 0),
        reads: (after.reads ?? 0) - (b0.reads ?? 0),
        cache: after,
    };
};

try {
    // First open in a fresh profile: every mesh misses, computes, and is
    // persisted. This is the conservative uncached baseline proxy: it is
    // the old computation plus keying/serialization/round-trip validation.
    let d = await Driver.launch({ profile });
    await d.boot(base);
    // Warm the typeset worker on the welcome card before timing. The
    // measurement is then the page open, not first-use module download.
    await d.waitFor(`Object.keys(__lit.proseBmp ?? {}).length > 0`, { timeout: 30000, label: 'welcome prose warm-up' });
    console.log('  cold browser booted');
    const cold = await probeOpen(d, 'fields/sdf-fidget', 6);
    console.log(`cold open: first prose ${Math.round(cold.probe.prose)} ms, figures ${Math.round(cold.probe.figures)} ms, artifacts ${Math.round(cold.probe.live)} ms, wall ${cold.wall} ms; cache writes ${cold.writes} (${cold.cache.writeBytes ?? 0} artifact bytes), reads ${cold.reads}, typesetDown ${cold.cache.typesetDown}, proseTrace ${JSON.stringify(cold.cache.proseTrace)}, proseEvents ${JSON.stringify((cold.cache.proseEvents ?? []).map((e) => [e.k,e.rel,e.baked ?? e.cards ?? ""]))}`);
    console.log('  cold live:', JSON.stringify({ vol: cold.vals.vol, mirror_diff: cold.vals.mirror_diff, nina_gap: cold.vals.nina_gap, fidget_gap: cold.vals.fidget_gap }), 'cost', JSON.stringify(cold.cache.liveCost));
    check('cold exact oracle values survive', Math.abs(parseFloat(cold.vals.vol) - 0.6522914318715667) < 1e-15 && Math.abs(parseFloat(cold.vals.fidget_gap) - 0.02950105930301484) < 1e-9, JSON.stringify(cold.vals));
    check('cold pass writes the mesh artifacts', cold.writes >= 3, JSON.stringify(cold.cache));
    // Persistence is fire-and-forget; wait for the index rows themselves.
    for (let i = 0; i < 100 && (await cacheCount(d)) < 3; i++) await new Promise((r) => setTimeout(r, 50));
    const stored = await cacheCount(d);
    check('artifact index persisted', stored >= 3, String(stored));
    check('cold first paint is progressive, not hostage to artifacts', cold.probe.prose > 0 && cold.probe.prose < 1000 && cold.probe.figures > 0 && cold.probe.figures < 1000 && cold.probe.prose < cold.probe.live * 0.6, JSON.stringify(cold.probe));
    await d.close();

    // A new browser process over the same profile: memory is gone, so only
    // the durable index + vfs blob layer can answer. All three meshes hit.
    d = await Driver.launch({ profile });
    await d.boot(base);
    await d.waitFor(`Object.keys(__lit.proseBmp ?? {}).length > 0`, { timeout: 30000, label: 'welcome prose warm-up' });
    console.log('  warm browser booted');
    const warm = await probeOpen(d, 'fields/sdf-fidget', 6);
    console.log(`warm open: first prose ${Math.round(warm.probe.prose)} ms, figures ${Math.round(warm.probe.figures)} ms, artifacts ${Math.round(warm.probe.live)} ms, wall ${warm.wall} ms; cache writes ${warm.writes}, reads ${warm.reads}, typesetDown ${warm.cache.typesetDown}, proseTrace ${JSON.stringify(warm.cache.proseTrace)}, proseEvents ${JSON.stringify((warm.cache.proseEvents ?? []).map((e) => [e.k,e.rel,e.baked ?? e.cards ?? ""]))}, cost ${JSON.stringify(warm.cache.liveCost)}`);
    check('warm exact oracle values survive', Math.abs(parseFloat(warm.vals.vol) - 0.6522914318715667) < 1e-15 && Math.abs(parseFloat(warm.vals.fidget_gap) - 0.02950105930301484) < 1e-9, JSON.stringify(warm.vals));
    check('warm pass reads all three mesh artifacts and writes none', warm.reads >= 3 && warm.writes === 0, JSON.stringify(warm.cache));
    check('warm first paint stays near-instant', warm.probe.prose > 0 && warm.probe.prose < 1000 && warm.probe.figures > 0 && warm.probe.figures < 1000, JSON.stringify(warm.probe));
    console.log(`  artifact completion cold ${Math.round(cold.probe.live)} ms, warm ${Math.round(warm.probe.live)} ms`);

    // The second page names the same pure computation: notch at n=16. It
    // must hit the artifact made by sdf-fidget even though it never meshed
    // it itself. That is the cross-page compounding claim.
    const beforeSecond = JSON.parse(await d.eval(`JSON.stringify(window.__litCache ?? { writes: 0, reads: 0 })`));
    console.log('  opening second page');
    const second = await probeOpen(d, 'fields/sdf-fidget-cache', 0);
    console.log(`second page: first prose ${Math.round(second.probe.prose)} ms, artifact ${Math.round(second.probe.live)} ms, wall ${second.wall} ms; cache writes ${second.writes}, reads ${second.reads}`);
    check('second page exact volume oracle survives', parseFloat(second.vals.vol) === 0.6522914318715667, second.vals.vol);
    check('second page pays zero mesh computation for the shared artifact', second.probe.live > 0 && second.probe.live < 1000 && second.writes === 0 && Number(second.vals.cache_hit_delta) >= 1 && Number(second.vals.cache_write_delta) === 0, JSON.stringify({ artifactMs: second.probe.live, reads: second.reads, writes: second.writes, hit: second.vals.cache_hit_delta, wrote: second.vals.cache_write_delta, keys: Object.keys(second.vals) }));

    // The hit is allowed to paint first; proof comes afterwards in the
    // cold verification worker. Wait for at least the shared artifact's
    // byte-for-byte recomputation to be accepted, and never a mismatch.
    console.log('  waiting for lazy verification');
    const ver = await d.poll(`(globalThis.__litCache?.verified ?? 0) >= 1`, Boolean, { timeout: 150000, interval: 250 });
    const verState = await d.eval(`globalThis.__litCache ?? null`);
    check('lazy verification proves a hit byte-for-byte', ver.ok && (verState?.mismatches ?? 1) === 0, JSON.stringify(verState));
    await d.close();
} catch (e) {
    check('run', false, String(e?.stack ?? e));
} finally {
    await closeVite?.();
    rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 120 });
}
console.log(ok ? 'hashcache: all ok' : 'hashcache: FAILED');
process.exit(ok ? 0 : 1);
