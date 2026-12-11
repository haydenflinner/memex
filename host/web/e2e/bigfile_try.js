// Large-file transfer measurement, end to end: two browser profiles of
// one person, a real dev keeper, incompressible files, byte hashes and
// process memory. This is a measurement harness, not a pass/fail UI test.
// r[verify blob.parts]
import { createHash, randomBytes } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { closeSync, createWriteStream, mkdirSync, openSync, readFileSync, readSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';

const arg = (name, dflt) => process.argv.find((a) => a.startsWith(`--${name}=`))?.split('=').slice(1).join('=') ?? dflt;
const sizes = arg('sizes', '100').split(',').map((s) => Number(s)).filter((n) => n > 0);
const outPath = arg('out', join(tmpdir(), 'bigfileprobe-results.json'));
const timeoutMs = Number(arg('timeout', '240000'));
const webRoot = join(import.meta.dirname, '..');
const nobleSrc = join(webRoot, 'node_modules/@noble/hashes/esm/sha256.js');
const nobleBundle = join(webRoot, 'public/e2e-fixtures/noble-sha256-bundle.mjs');
execFileSync(join(webRoot, 'node_modules/.bin/rolldown'), [nobleSrc, '--format', 'esm', '--file', nobleBundle], { stdio: 'ignore' });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const mb = (n) => +(n / (1024 * 1024)).toFixed(1);

function makeNoise(path, bytes) {
    const fd = openSync(path, 'w');
    const sha = createHash('sha256');
    const step = 1024 * 1024;
    for (let at = 0; at < bytes; ) {
        const n = Math.min(step, bytes - at);
        const b = randomBytes(n);
        sha.update(b);
        writeSyncAll(fd, b);
        at += n;
    }
    closeSync(fd);
    return { bytes, sha256: sha.digest('hex') };
}
function writeSyncAll(fd, buf) {
    let at = 0;
    while (at < buf.length) at += writeSyncAt(fd, buf, at);
}
function writeSyncAt(fd, buf, at) {
    return requireWriteSync(fd, buf, at, buf.length - at, null);
}
// fs.writeSync's positional form is awkward to type in ESM; keep it tiny.
import { writeSync as requireWriteSync } from 'node:fs';

function psRows() {
    const out = execFileSync('ps', ['-axo', 'pid=,ppid=,rss='], { encoding: 'utf8', maxBuffer: 8 << 20 });
    return out.trim().split('\n').map((l) => l.trim().split(/\s+/).map(Number)).filter((r) => r.length >= 3);
}
function rssTree(pid) {
    const rows = psRows();
    const kids = new Map();
    const rss = new Map();
    for (const [p, pp, r] of rows) {
        rss.set(p, r * 1024);
        if (!kids.has(pp)) kids.set(pp, []);
        kids.get(pp).push(p);
    }
    let total = 0, seen = 0;
    const walk = (p) => {
        if (!rss.has(p)) return;
        total += rss.get(p); seen++;
        for (const k of kids.get(p) ?? []) walk(k);
    };
    walk(pid);
    return { bytes: total, procs: seen };
}

function treePids(pid) {
    const rows = psRows();
    const kids = new Map();
    const have = new Set();
    for (const [p, pp] of rows) {
        have.add(p);
        if (!kids.has(pp)) kids.set(pp, []);
        kids.get(pp).push(p);
    }
    const out = [];
    const walk = (p) => {
        if (!have.has(p)) return;
        out.push(p);
        for (const k of kids.get(p) ?? []) walk(k);
    };
    walk(pid);
    return out;
}
let footN = 0;
/// macOS physical footprint of a process tree. RSS summed over a browser
/// tree double-counts shared framework pages; footprint is the kernel's
/// honest per-process dirty/swapped accounting. Kept alongside RSS because
/// footprint itself is expensive and is sampled only at phase boundaries.
function footprintTree(pid) {
    const pids = treePids(pid);
    if (!pids.length) return { bytes: 0, procs: 0 };
    const out = join(tmpdir(), `bigfile-foot-${process.pid}-${footN++}.json`);
    try {
        execFileSync('footprint', ['-j', out, '-f', 'bytes', ...pids.map(String)], { stdio: ['ignore', 'ignore', 'ignore'], timeout: 10000 });
        const j = JSON.parse(String(readFileSync(out)));
        const bytes = (j.processes ?? []).reduce((n, p) => n + (p.footprint ?? 0), 0);
        return { bytes, procs: (j.processes ?? []).length };
    } catch {
        return { bytes: null, procs: pids.length };
    } finally {
        rmSync(out, { force: true });
    }
}

function sampler(named) {
    const rows = [];
    const peak = {};
    let on = true;
    const tick = () => {
        if (!on) return;
        const row = { at: Date.now() };
        for (const [name, pid] of Object.entries(named)) {
            if (!pid) continue;
            const m = rssTree(pid);
            row[name] = m;
            peak[name] = Math.max(peak[name] ?? 0, m.bytes);
        }
        rows.push(row);
    };
    tick();
    const timer = setInterval(tick, 500);
    timer.unref?.();
    const snapshot = () => ({ rows, peak: Object.fromEntries(Object.entries(peak).map(([k, v]) => [k, v])) });
    return {
        peek: snapshot,
        add(name, pid) { named[name] = pid; tick(); },
        stop() {
            if (on) { on = false; clearInterval(timer); tick(); }
            return snapshot();
        },
    };
}
const hex = (bytes) => [...bytes].map((x) => x.toString(16).padStart(2, '0')).join('');

/// Browser-internal memory at one instant. RSS is the honest outer
/// measurement; this separates the JS heap, the wasm linear memories the
/// app exposes, and its budgeted payload caches. `wasmHeaps` is the app's
/// own e2e hook; wasm memory never shrinks, which is itself evidence.
async function browserProbe(d) {
    try {
        return await d.eval(`(async () => ({
            jsUsed: globalThis.performance?.memory?.usedJSHeapSize ?? null,
            jsTotal: globalThis.performance?.memory?.totalJSHeapSize ?? null,
            jsLimit: globalThis.performance?.memory?.jsHeapSizeLimit ?? null,
            wasm: await __lit.wasmHeaps(),
            residency: __lit.residency(),
        }))()`, true, 15000);
    } catch (e) {
        return { error: e?.message ?? String(e) };
    }
}

async function memoryPoint(A, B, keeper) {
    const [pa, pb] = await Promise.all([A ? browserProbe(A) : null, B ? browserProbe(B) : null]);
    return {
        rss: { A: A ? rssTree(A.proc.pid) : null, B: B ? rssTree(B.proc.pid) : null, keeper: rssTree(keeper.proc.pid) },
        footprint: { A: A ? footprintTree(A.proc.pid) : null, B: B ? footprintTree(B.proc.pid) : null, keeper: footprintTree(keeper.proc.pid) },
        probe: { A: pa, B: pb },
    };
}

async function streamHashAndLength(B, url) {
    const expr = `(async () => {
        const mod = await import('/e2e-fixtures/noble-sha256-bundle.mjs');
        const h = mod.sha256.create();
        const r = await fetch(${JSON.stringify(url)});
        if (!r.ok && r.status !== 206) throw new Error('stream fetch status ' + r.status);
        const rd = r.body.getReader();
        let n = 0, chunks = 0, largest = 0;
        for (;;) {
            const q = await rd.read();
            if (q.done) break;
            n += q.value.byteLength; chunks++; largest = Math.max(largest, q.value.byteLength);
            h.update(q.value);
            if ((chunks & 31) === 0) await new Promise((res) => setTimeout(res, 0));
        }
        return { bytes: n, chunks, largest, sha256: [...h.digest()].map((x) => x.toString(16).padStart(2, '0')).join('') };
    })()`;
    return B.eval(expr, true, timeoutMs + 30000);
}

async function main() {
    if (sizes.length !== 1) throw new Error('this probe runs one size per invocation: browsers are closed between upload and download to keep the machine honest');
    const relay = await startRelay();
    const keeper = await startKeeper(relay.url, { timeout: 60000 });
    const { base: BASE, close: closeVite } = await serve();
    const url = `${BASE}?relay=${relay.url}&library=${keeper.id}&home&demo`;
    const browsers = [];
    const results = [];
    let fatal = null;
    let A = null;
    let B = null;
    let mon = null;
    const booted = async (label) => {
        const d = await Driver.launch();
        d.label = label;
        browsers.push(d);
        await d.boot(url, { timeout: 120000 });
        await d.waitFor(`__lit.network().connected`, { timeout: 120000, label: `${label} host linked` });
        return d;
    };
    try {
        // Store-and-forward on purpose: A uploads and closes before B
        // boots. That halves the harness's memory footprint and proves
        // the keeper path by itself; it does not test simultaneous live
        // peers (documented separately).
        A = await booted('A-upload');
        mon = sampler({ A: A.proc.pid, keeper: keeper.proc.pid });
        if (!(await A.eval(`__lit.network().sealed`))) throw new Error('host does not speak sealed blobs');
        await A.eval(`__lit.network().create('bigfileprobe')`, true, 120000);
        const person = await A.eval(`__lit.network().person`);
        let pair = null;

        const mib = sizes[0];
        const size = mib * 1024 * 1024;
        const file = join(tmpdir(), `bigfile-noise-${mib}mb.mp4`);
        const src = makeNoise(file, size);
        const page = `bigfile-${mib}mb-${Date.now().toString(36)}`;
        const rec = { mib, bytes: size, srcSha256: src.sha256, page, person, ok: false, mode: 'streamed-video-card' };
        results.push(rec);
        writeFileSync(outPath, JSON.stringify({ results, peak: mon.peek().peak }, null, 2));
        try {
            rec.phase = 'open-page-A';
            await A.eval(`__lit.openPage(${JSON.stringify(page)})`, true, 120000);
            await A.waitForPage(page, { timeout: 30000 });
            rec.memoryBefore = await memoryPoint(A, null, keeper);
            rec.phase = 'attach-input';
            const t0 = Date.now();
            // The picker input exists only inside the photo panel (the
            // toolbar camera button opens it); there is no bare input in
            // the editing chrome. Open the real affordance, then drive
            // the real file input through CDP. Both buttons get a real
            // pointer press, so a covered button fails here.
            // The photo tool sits in the tools pop: open it the way a
            // reader does, then press photo.
            await A.waitForEl('button[title^="tools — the active tool"]', { timeout: 30000, visible: true });
            await A.clickEl('button[title^="tools — the active tool"]');
            await A.waitForEl('button[title^="photo"]', { timeout: 10000, visible: true });
            await A.clickEl('button[title^="photo"]');
            await A.waitForEl('.campanel input[type=file][accept="image/*,video/*"]', { timeout: 10000 });
            rec.phase = 'store-media';
            const { root } = await A.send('DOM.getDocument', {});
            const { nodeId } = await A.send('DOM.querySelector', { nodeId: root.nodeId, selector: '.campanel input[type=file][accept="image/*,video/*"]' });
            if (!nodeId) throw new Error('photo/video input not found');
            await A.send('DOM.setFileInputFiles', { nodeId, files: [file] });
            const cardCond = `__lit.doc.cards().find((c) => c.kind === 'video' && c.text.startsWith(${JSON.stringify(basename(file))} + '\\n'))?.text`;
            const text = await A.waitFor(cardCond, { timeout: Math.min(90000, timeoutMs), label: 'video card stored' });
            rec.attachMs = Date.now() - t0;
            rec.cardTextBytes = String(text).length;
            const m = /video\s+(\S+)\s+stream:([0-9a-f]{64})/.exec(String(text));
            if (!m) throw new Error(`not a streamed video payload: ${String(text).slice(0, 160)}`);
            rec.mime = m[1]; rec.streamManifest = m[2];
            if (rec.mime !== 'video/mp4') throw new Error(`file input MIME was ${rec.mime}, not video/mp4`);
            const partsLines = String(text).split('\n').find((l) => l.startsWith('parts ')) ?? '';
            rec.partRefs = (partsLines.match(/blob:/g) ?? []).length;
            rec.expectedPartRefs = Math.ceil(size / (1024 * 1024)) + 1;

            rec.phase = 'upload-host';
            await A.waitFor(`!!__lit.network().rosterOf(__lit.doc.id)`, { timeout: 60000, label: 'page roster on A' });
            const roster = await A.eval(`__lit.network().rosterOf(__lit.doc.id)`);
            // The parts line names the manifest first, but a small
            // manifest rides inside the page document rather than as a
            // separate keeper blob. Wait on the data parts; the download
            // itself proves the manifest arrived.
            const blobHashes = [...partsLines.matchAll(/blob:([0-9a-f]{64})/g)].map((x) => x[1]).filter((h) => h !== rec.streamManifest);
            const up0 = Date.now();
            await A.eval(`__lit.network().flush()`, true, timeoutMs).catch((e) => { rec.flushError = e?.message ?? String(e); });
            // Background pushes often start before flush() runs, so
            // flush's own return is not the measurement. The upload is
            // done when the keeper has acked every blob the card names.
            await A.waitFor(`(async () => {
                const hub = __lit.network().hub;
                for (const h of ${JSON.stringify(blobHashes)}) if (!(await hub.blobHeld(h, ${JSON.stringify(roster)}))) return false;
                return true;
            })()`, { timeout: timeoutMs, interval: 500, label: 'every stream part acked by the host' });
            rec.uploadMs = Date.now() - up0;
            rec.hostSinceInputMs = Date.now() - t0;
            rec.uploadMiBs = +(size / 1024 / 1024 / (rec.uploadMs / 1000)).toFixed(2);
            rec.memoryAfterUpload = await memoryPoint(A, null, keeper);

            // The ticket lives ten minutes; mint it after the upload so
            // a slow send does not spend the pairing window.
            pair = await A.eval(`__lit.network().pairTicket()`, true, 120000);
            if (!pair) throw new Error('no pair ticket');

            rec.phase = 'close-A-before-B';
            await A.close().catch(() => {});
            rec.uploaderClosed = true;

            rec.phase = 'boot-and-pair-B';
            B = await booted('B-download');
            mon.add?.('B', B.proc.pid);
            await B.eval(`__lit.network().openTicket(${JSON.stringify(pair)})`, true, 120000);
            const person = rec.person;
            await B.waitFor(`__lit.network().person === ${JSON.stringify(person)}`, { timeout: 90000, label: 'paired device' });

            rec.phase = 'sync-page-to-B';
            await B.waitFor(`__lit.pages.some((p) => p.name === ${JSON.stringify(page)})`, { timeout: timeoutMs, label: 'page on B shelf' });
            rec.phase = 'open-and-download-B';
            const down0 = Date.now();
            await B.eval(`__lit.openPage(${JSON.stringify(page)})`, true, 120000);
            await B.waitForPage(page, { timeout: 60000 });
            await B.waitFor(`__lit.doc.cards().some((c) => c.kind === 'video' && c.text.includes('stream:${rec.streamManifest}'))`, { timeout: timeoutMs, label: 'stream card on B' });
            const streamUrl = await B.eval(`(async () => {
                const { dataUrl } = await __lit.mod('media');
                for (let i = 0; i < 100; i++) {
                    const u = dataUrl('video/mp4', 'stream:${rec.streamManifest}', 'video');
                    if (u) return u;
                    await new Promise((r) => setTimeout(r, 100));
                }
                return null;
            })()`, true, 20000);
            if (!streamUrl) throw new Error('B never got a service-worker stream URL');
            rec.streamUrl = streamUrl;
            const got = await streamHashAndLength(B, streamUrl);
            rec.downloadMs = Date.now() - down0;
            rec.downloadMiBs = +(size / 1024 / 1024 / (rec.downloadMs / 1000)).toFixed(2);
            rec.received = got;
            rec.sha256Match = got.sha256 === src.sha256;
            rec.bytesMatch = got.bytes === size;
            rec.memoryAfterDownload = await memoryPoint(null, B, keeper);
            rec.phase = 'done';
            rec.ok = !!(rec.sha256Match && rec.bytesMatch);
        } catch (e) {
            rec.error = e?.stack ?? String(e);
            rec.failureMode = `${/timed out|timeout/i.test(rec.error) ? 'timeout' : /not a function|undefined/.test(rec.error) ? 'binding/boot failure' : 'exception'} during ${rec.phase ?? 'unknown'}`;
            if (A && !A.proc.exitCode) rec.debugA = await A.eval(`({ debug: __lit.network().debug(), want: __lit.net?.() })`, true, 10000).catch((e) => ({ error: e?.message ?? String(e) }));
            rec.keeperLogTail = keeper.log?.().slice(-3000) ?? '';
            rec.consoleA = A?.consoleAll?.slice(-40) ?? [];
            rec.browserState = {
                A: { exited: A?.proc.exitCode, signal: A?.proc.signalCode },
                B: { exited: B?.proc.exitCode, signal: B?.proc.signalCode },
                keeper: { exited: keeper.proc.exitCode, signal: keeper.proc.signalCode },
            };
        } finally {
            rmSync(file, { force: true });
            writeFileSync(outPath, JSON.stringify({ results, peak: mon.peek().peak }, null, 2));
        }
    } catch (e) {
        fatal = e?.stack ?? String(e);
    } finally {
        const memory = mon ? mon.stop() : null;
        writeFileSync(outPath, JSON.stringify({ results, fatal, memory }, null, 2));
        for (const b of browsers) await b.close().catch(() => {});
        await closeVite();
        keeper.stop();
        relay.stop?.();
    }
    for (const r of results) {
        console.log(`${r.ok ? 'ok' : 'FAIL'} ${r.mib} MiB attach=${r.attachMs ?? '-'}ms upload=${r.uploadMs ?? '-'}ms (${r.uploadMiBs ?? '-'} MiB/s) download=${r.downloadMs ?? '-'}ms (${r.downloadMiBs ?? '-'} MiB/s) sha=${r.sha256Match ? 'match' : 'MISMATCH'} mode=${r.failureMode ?? 'none'}`);
        if (r.error) console.log(String(r.error).split('\n').slice(0, 5).join('\n'));
    }
    for (const b of browsers) for (const e of b.consoleErrors ?? []) console.log('console.error:', e);
    if (fatal) console.log('FAIL fatal', fatal);
    process.exit(fatal || results.some((r) => !r.ok) ? 1 : 0);
}
await main();
