#!/usr/bin/env node
// Browser edit-to-visible probe for one Nina control-law constant.
//
// This uses the real app path after a CodeMirror edit: document update,
// live debounce, recompile/replay, game report and canvas render. The edit is
// injected through the mounted CodeMirror view, not a physical keystroke; the
// measured interval starts at that dispatch. The pixel endpoint scans the game
// canvas, so polling itself adds load and is an upper-bound measurement.

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { Driver } from '../../host/web/e2e/drive.js';
import { serve } from '../../host/web/e2e/serve.js';

const here = path.dirname(fileURLToPath(import.meta.url));
const repo = path.resolve(here, '../..');
const outPath = path.resolve(process.argv.includes('--out') ? process.argv[process.argv.indexOf('--out') + 1] : path.join(here, 'results', 'browser-edit-2026-12-05.json'));
const trials = Number(process.argv.includes('--trials') ? process.argv[process.argv.indexOf('--trials') + 1] : 6);

function sourceFor(kp) {
    return `use game;
const KP = ${kp.toFixed(1)}
struct W { x: float, v: float, u: float, n: int }
fn init() -> W { W { x = 0.0, v = 0.0, u = 0.0, n = 0 } }
fn clamp(v: float, lo: float, hi: float) -> float { if v < lo { lo } else if v > hi { hi } else { v } }
fn tick(w: W, inp: Input, _evs: [Ev]) -> W {
  let dt = inp.dt.to(1s);
  let target = if inp.pads.len() > 0 { inp.pads[0].lx } else { 0.65 };
  let err = target - w.x;
  w.u = clamp(KP * err + 0.15, -1.0, 1.0);
  w.v += (4.0 * w.u - 1.2 * w.v) * dt;
  w.x += w.v * dt;
  w.n += 1;
  w
}
fn draw(w: W) {
  let low = KP < 3.0;
  game::text(100.0px, 100.0px, if low { "kp-low" } else { "kp-high" }, 20.0px, "#fff");
  game::rect(100.0px, 120.0px, (w.u + 1.0) * 100.0px, 12.0px, "#0f8", "", 0.0px);
  game::rect(700.0px, 80.0px, 90.0px, 90.0px, if low { "#ff0000" } else { "#00ff00" }, "", 0.0px);
}
`;
}
function percentile(sorted, p) {
    if (!sorted.length) return null;
    return sorted[Math.max(0, Math.min(sorted.length - 1, Math.ceil((p / 100) * sorted.length) - 1))];
}
function summarize(values) {
    const a = values.filter((v) => Number.isFinite(v)).sort((x, y) => x - y);
    if (!a.length) return { n: 0 };
    return {
        n: a.length,
        min: a[0],
        mean: a.reduce((x, y) => x + y, 0) / a.length,
        median: percentile(a, 50),
        p95: percentile(a, 95),
        max: a[a.length - 1],
    };
}
function roundStats(obj) {
    return Object.fromEntries(Object.entries(obj).map(([k, v]) => [k, typeof v === 'number' ? Number(v.toFixed(3)) : v]));
}
function tryExec(file, args) {
    try { return execFileSync(file, args, { cwd: repo, encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim(); } catch { return null; }
}
function readTextOrNull(file) {
    try { return fs.readFileSync(file, 'utf8').trim(); } catch { return null; }
}
function fileHashOrNull(file) {
    try { return crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex'); } catch { return null; }
}

const measureEval = async (driver, fromKp, toKp) => driver.eval(`(async () => {
  const from = ${JSON.stringify(fromKp.toFixed(1))};
  const to = ${JSON.stringify(toKp.toFixed(1))};
  const card = __lit.doc.cards().find((c) => c.kind === 'code' && c.text.includes('const KP = ' + from));
  if (!card) return { error: 'control card not found' };
  const view = __lit.cmView(card.id);
  if (!view) {
    const S = __lit.debug().S;
    const domCard = document.querySelector('.card[data-card-id="' + card.id + '"]');
    return { error: 'CodeMirror view not mounted', mountDebug: {
      mode: S.app?.mode, showCode: S.vp?.showCode,
      inCards: !!S.app?.cards?.some((c) => c.id === card.id),
      inDispCards: !!S.app?.dispCards?.some((c) => c.id === card.id),
      domCard: !!domCard, rect: __lit.cardRect?.(card.id) ?? null,
      editCardId: S.crd?.editCardId ?? null, focusedCardId: S.crd?.focusedCardId ?? null,
      cardViews: Array.from(S.cardViews?.keys?.() ?? []), gameOn: S.game?.gameOn,
    } };
  }
  const needle = 'const KP = ' + from;
  const at = card.text.indexOf(needle);
  if (at < 0) return { error: 'constant not found' };
  const expected = Number(to) < 3 ? 'kp-low' : 'kp-high';
  const wantGreen = Number(to) >= 3;
  const t0 = performance.now();
  view.dispatch({ changes: { from: at, to: at + needle.length, insert: 'const KP = ' + to } });
  let primAt = null;
  let pixelAt = null;
  let framesAtEdit = __lit.game.frames();
  let framesAtPrim = null;
  let pixelError = '';
  let pixelSample = null;
  let pixelBestDiff = null;
  function gameCanvas() {
    const rr = __lit.game.rootRect?.();
    if (!rr) return null;
    let best = null, bestD = 1e9;
    for (const c of document.querySelectorAll('canvas')) {
      if (!c.getContext('2d')) continue;
      const r = c.getBoundingClientRect();
      const d = Math.abs(r.left - rr.x) + Math.abs(r.top - rr.y) + Math.abs(r.width - rr.width) + Math.abs(r.height - rr.height);
      if (d < bestD) { bestD = d; best = c; }
    }
    return best;
  }
  function colorPresent() {
    const c = gameCanvas();
    if (!c) { pixelError = 'no game canvas'; return false; }
    const ctx = c.getContext('2d');
    if (!ctx) { pixelError = 'game canvas is not 2d-readable'; return false; }
    // Scan only the diagnostic patch (game coords 700..790, 80..170),
    // not the whole backing store. The game display is 1040x720 canvas px;
    // scale if the backing store differs. Observer cost stays bounded.
    const sx = c.width / 1040;
    const sy = c.height / 720;
    const x0 = Math.max(0, Math.floor(695 * sx));
    const y0 = Math.max(0, Math.floor(75 * sy));
    const ww = Math.max(1, Math.min(c.width - x0, Math.ceil(100 * sx)));
    const hh = Math.max(1, Math.min(c.height - y0, Math.ceil(100 * sy)));
    const img = ctx.getImageData(x0, y0, ww, hh).data;
    // Coarse scan is intentional: it bounds observer cost. The diagnostic
    // patch is 90x90 game px, far larger than the scan stride. Canvas
    // Color management/gamma conversion makes bitwise hex matching false
    // precision. The endpoint is therefore semantic: the diagnostic patch
    // becomes strongly green-dominant for KP high or red-dominant for KP
    // low. Record the center sample and best dominance so misses are
    // diagnosable rather than silent.
    const cx = Math.min(c.width - 1, Math.max(0, Math.floor(745 * sx)));
    const cy = Math.min(c.height - 1, Math.max(0, Math.floor(125 * sy)));
    const one = ctx.getImageData(cx, cy, 1, 1).data;
    pixelSample = [one[0], one[1], one[2], one[3]];
    let best = -999;
    for (let i = 0; i < img.length; i += 32) {
      const dominance = wantGreen ? img[i + 1] - img[i] : img[i] - img[i + 1];
      if (dominance > best) best = dominance;
      const strong = wantGreen ? img[i + 1] > 140 && img[i + 1] - img[i] > 80 : img[i] > 140 && img[i] - img[i + 1] > 80;
      if (strong && img[i + 3] > 240) { pixelBestDiff = dominance; return true; }
    }
    pixelBestDiff = best;
    return false;
  }
  while (performance.now() - t0 < 5000) {
    await new Promise((resolve) => requestAnimationFrame(resolve));
    const rep = __lit.game.rep();
    if (primAt == null && rep?.prims?.some((p) => p.kind === 'text' && p.text === expected)) {
      primAt = performance.now();
      framesAtPrim = __lit.game.frames();
    }
    if (primAt != null && pixelAt == null && colorPresent()) pixelAt = performance.now();
    if (primAt != null && pixelAt != null) break;
  }
  return {
    editToPrimMs: primAt == null ? null : primAt - t0,
    editToCanvasPixelMs: pixelAt == null ? null : pixelAt - t0,
    primFound: primAt != null,
    pixelFound: pixelAt != null,
    pixelError,
    pixelSample,
    pixelBestDiff,
    framesAtEdit,
    framesAtPrim,
    tapeSize: __lit.game.tapeSize?.(),
    status: __lit.status,
  };
})()`, true, 8000);

async function main() {
    fs.mkdirSync(path.dirname(outPath), { recursive: true });
    const { base, close, buildHealth } = await serve({ quiet: false });
    const driver = await Driver.launch({ args: ['--window-size=1400,960'] });
    const rows = [];
    let boot = null;
    try {
        await driver.boot(base);
        const pageName = `wpilibbench-control-${Date.now().toString(36)}`;
        await driver.openPage(pageName);
        const src = sourceFor(2.8);
        await driver.eval(`(() => { for (const c of __lit.doc.cards()) if (!c.text.trim()) __lit.doc.deleteCard(c.id); __lit.doc.dirty(); return __lit.addCard(48, 140, 1050, 'code', ${JSON.stringify(src)}); })()`, true);
        await driver.waitFor('__lit.doc.cards().some((c) => c.kind === "code" && c.text.includes("const KP = 2.8"))', { timeout: 10000, label: 'control card' });
        const face = await driver.eval('({ mode: __lit.mode, showCode: __lit.showCode, status: __lit.status })', true);
        if (!face.showCode) {
            // The reader-facing code chip is the same control a live
            // programmer uses; measurement still starts at the later edit.
            await driver.clickEl('button.pageface');
            await driver.waitFor('__lit.showCode === true', { timeout: 5000, label: 'code shown' });
        }
        const mounted = await driver.waitFor('(() => { const c = __lit.doc.cards().find((x) => x.kind === "code" && x.text.includes("const KP = 2.8")); return !!c && !!__lit.cmView(c.id); })()', { timeout: 10000, label: 'control editor mounted' }).catch((e) => null);
        if (!mounted) {
            const diag = await driver.eval(`(() => { const c = __lit.doc.cards().find((x) => x.kind === 'code' && x.text.includes('const KP = 2.8')); const el = c && document.querySelector('.card[data-card-id="' + c.id + '"]'); return { mode: __lit.mode, showCode: __lit.showCode, cardId: c?.id ?? null, inCards: !!c, domCard: !!el, rect: c ? __lit.cardRect(c.id) : null, cardSel: __lit.cardSel, cmMounted: !!(c && __lit.cmView(c.id)), hit: el ? __lit.hit(el.getBoundingClientRect().x + 20, el.getBoundingClientRect().y + 20) : null, status: __lit.status }; })()`, true);
            throw new Error('control editor did not mount: ' + JSON.stringify({ face, diag }));
        }
        const cerr = await driver.eval(`(async () => { try { await __lit.game.simCall('gameStart', __lit.doc.page.source()); await __lit.game.simCall('gameStop'); return null } catch (e) { return String(e) } })()`, true);
        if (cerr) throw new Error(`compile failed: ${cerr}`);
        await driver.eval('__lit.game.start()', true);
        await driver.waitFor('__lit.game.frames() > 5 && __lit.game.rep()?.prims?.some((p) => p.kind === "text" && p.text === "kp-low")', { timeout: 20000, label: 'game visible primitive' });
        boot = { pageName, buildHealth: await buildHealth?.() };
        let kp = 2.8;
        // One no-cost settle frame so the first measurement does not include start-up work.
        await driver.frames(2);
        for (let i = 0; i < trials; i++) {
            const next = kp === 2.8 ? 4.2 : 2.8;
            // Reset outside the measured interval so every edit replays a
            // controlled short tape instead of an ever-growing one. Startup
            // cost is deliberately not part of edit-to-visible latency.
            await driver.eval('__lit.game.stop()', true);
            await driver.eval('__lit.game.start()', true);
            const marker = kp < 3 ? 'kp-low' : 'kp-high';
            await driver.waitFor(`__lit.game.frames() > 5 && __lit.game.rep()?.prims?.some((p) => p.kind === "text" && p.text === "${marker}")`, { timeout: 15000, label: `controlled tape visible (${marker})` });
            const row = await measureEval(driver, kp, next);
            row.i = i;
            row.fromKp = kp;
            row.toKp = next;
            rows.push(row);
            kp = next;
            if (!row.primFound) break;
        }
    } finally {
        await driver.close().catch(() => {});
        try { driver.ws?.close(); } catch {}
        close();
    }
    const valid = rows.filter((r) => r.primFound);
    const pixelValid = rows.filter((r) => r.pixelFound);
    const result = {
        kind: 'nina-browser-edit-to-visible-v1',
        honesty: {
            scope: 'CodeMirror-dispatch-to-game-output measurement in the real browser app',
            startLine: 'the interval starts when the mounted CodeMirror view dispatches one constant edit',
            notMeasured: ['physical key delivery', 'WPILib/Systemcore', 'robot hardware', 'networked multi-device sync'],
            caveat: 'the canvas scan observes backing-store pixels, not display phosphor; scanning adds observer load, so pixel latency is an upper bound',
        },
        exactCommand: ['node', ...process.argv.slice(1)].join(' '),
        at: new Date().toISOString(),
        boot,
        machine: {
            platform: os.platform(), release: os.release(), arch: os.arch(), cpu: os.cpus()?.[0]?.model, cores: os.cpus()?.length,
            node: process.version, freeMemBytes: os.freemem(), loadavg: os.loadavg(),
        },
        repo: { head: tryExec('git', ['rev-parse', 'HEAD']), branch: tryExec('git', ['branch', '--show-current']) },
        wasm: {
            fullProfile: readTextOrNull(path.join(repo, 'host/wasm/pkg/PROFILE')),
            fullSources: readTextOrNull(path.join(repo, 'host/wasm/pkg/SOURCES')),
            fullWasmSha256: fileHashOrNull(path.join(repo, 'host/wasm/pkg/literate_wasm_bg.wasm')),
            liteProfile: readTextOrNull(path.join(repo, 'host/wasm/pkg-lite/PROFILE')),
            liteSources: readTextOrNull(path.join(repo, 'host/wasm/pkg-lite/SOURCES')),
            liteWasmSha256: fileHashOrNull(path.join(repo, 'host/wasm/pkg-lite/literate_wasm_bg.wasm')),
        },
        rows,
        counts: { rows: rows.length, primFound: valid.length, pixelFound: pixelValid.length, failed: rows.filter((r) => r.error || !r.primFound).length },
        statsMs: {
            editToPrim: roundStats(summarize(valid.map((r) => r.editToPrimMs))),
            editToCanvasPixel: roundStats(summarize(pixelValid.map((r) => r.editToCanvasPixelMs))),
        },
        controlSourceSha256: {
            low: crypto.createHash('sha256').update(sourceFor(2.8)).digest('hex'),
            high: crypto.createHash('sha256').update(sourceFor(4.2)).digest('hex'),
        },
    };
    fs.writeFileSync(outPath, JSON.stringify(result, null, 2) + '\n');
    console.log(JSON.stringify({ out: path.relative(repo, outPath), counts: result.counts, statsMs: result.statsMs, rows }, null, 2));
    if (!valid.length) process.exitCode = 1;
    // The harness is a CLI measurement, not a server. Cleanup has already
    // run; do not let a half-closed CDP/vite socket keep the build lock or
    // turn a completed artifact into an orphaned benchmark process.
    setTimeout(() => process.exit(process.exitCode ?? 0), 0);
}

main().catch((e) => { console.error(e?.stack || e); process.exit(1); });
