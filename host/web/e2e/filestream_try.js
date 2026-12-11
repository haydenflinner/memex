// Big files, end to end (docs/medium.md "Big files"): a real keeper, a
// dev relay, two people. Alice puts a file on a page she shares with
// Bob; Bob downloads it.
//
//   1. A random file through the host. Alice picks the file, the host
//      takes every part, and Bob presses `download`: the browser saves
//      the file, and its bytes equal the source's.
//   2. A file past 4 GiB (default 4.3 GiB, so every offset crosses
//      2^32). Alice drops it on the page. Bob reads the whole stream
//      and windows of it by Range; both equal the source. The browsers'
//      memory stays far under the file's size on both sides.
//   3. A host with no room. The keeper refuses the parts (`quota`), the
//      card says so, the page still reaches Bob, and Bob's download
//      comes from Alice's device over the live link, byte for byte.
//   4. A reader who was away. Bob closes his browser, Alice writes a
//      card and sends a file, Bob comes back to the page he left open:
//      the card and the file reach him and his card says "on the host".
//
// The big file is sparse by default: blocks of random bytes at the
// start, across 2^31 and 2^32, and at the end, zeros between. The whole
// 4.3 GiB travels the reader's path, but the equal zero parts are one
// blob on the host, so the run needs about 100 MB of disk. `--dense`
// fills the file with random bytes: the host then stores all of it, and
// `--save` also writes Bob's copy to the disk (budget three times the
// size).
//
//   node e2e/filestream_try.js [--size 4.3G] [--dense] [--save] [--only 1,2,3,4]
//
// The 4.3 GiB case runs as two jobs, because one job may hold the build
// lock for five minutes: `--only 2 --phase send --state DIR` ends when
// the host holds the file, and `--only 2 --phase read --state DIR` starts
// the same host again with Bob alone (Alice's browser is gone) and reads
// it back. A send that runs out of time stops, and `--phase send-more`
// carries it on in a new browser session: Alice drops the file again and
// only the parts the host lacks go. `--seg i/n` reads one byte range a
// job. `tools/filestream-4g.sh [--dense]` runs the whole sequence.
//
// Needs the keeper and relay debug builds and current wasm packages.
// r[verify medium.file-stream]
import { createHash, randomBytes } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { closeSync, createReadStream, existsSync, mkdirSync, mkdtempSync, openSync, readFileSync, readdirSync, readSync, rmSync, statSync, writeFileSync, writeSync, ftruncateSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Driver } from './drive.js';
import { freePort, serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';
import { acceptSent } from './sent.js';

const arg = (name, dflt = null) => {
    const i = process.argv.indexOf(name);
    return i < 0 ? dflt : (process.argv[i + 1] ?? dflt);
};
const flag = (name) => process.argv.includes(name);
const sizeOf = (s) => {
    const m = /^([\d.]+)\s*([KMGT]?)/i.exec(String(s));
    return Math.floor(Number(m[1]) * 1024 ** ' KMGT'.indexOf((m[2] || ' ').toUpperCase()));
};
const BIG = sizeOf(arg('--size', '4.3G'));
const DENSE = flag('--dense');
const SAVE = flag('--save');
const ONLY = new Set(String(arg('--only', '1,2,3,4')).split(','));
const PHASE = arg('--phase', 'both');
// `--seg i/n` (read phase): read only the i-th of n byte ranges, so a
// slow read fits several jobs. The last one checks all of them together.
const SEG = arg('--seg');
// One job may hold the build lock for 300 s. A send that is not done by
// this point stops cleanly; `--phase send-more` carries it on.
const T0 = Date.now();
const BUDGET_MS = 215000;
const STATE = arg('--state');
if (PHASE !== 'both' && !STATE) throw new Error('--phase needs --state DIR');
// a first send starts from nothing: what an earlier, stopped try left
// (half-made people, a keeper's store) would not match a new start
if (PHASE === 'send' && STATE) rmSync(STATE, { recursive: true, force: true });
const PART = 4 << 20;
const MiB = 1 << 20;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let failed = false;
const ok = (name, cond, detail = '') => {
    console.log(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) failed = true;
};
const note = (s) => console.log(`   ${s}`);

const work = mkdtempSync(join(tmpdir(), 'lit-bigfile-'));
const stops = [];
const browsers = [];

// ---- files on the disk ------------------------------------------------

/// A file of `size` bytes. Dense: random all through. Sparse: random
/// blocks where offsets are most likely to go wrong, holes elsewhere.
function makeFile(path, size, dense) {
    const fd = openSync(path, 'w');
    try {
        ftruncateSync(fd, size);
        const blocks = [];
        if (dense) {
            for (let at = 0; at < size; at += 8 * MiB) blocks.push([at, Math.min(8 * MiB, size - at)]);
        } else {
            const B = 3 * MiB + 4321; // not a multiple of a part: blocks straddle part edges
            const want = [0, 2 ** 31 - MiB, 2 ** 32 - MiB, Math.floor(size / 2) + 12345, size - B];
            for (const at of want) if (at >= 0 && at + B <= size) blocks.push([at, B]);
        }
        for (const [at, len] of blocks) {
            let done = 0;
            while (done < len) {
                const n = Math.min(4 * MiB, len - done);
                writeSync(fd, randomBytes(n), 0, n, at + done);
                done += n;
            }
        }
        return blocks;
    } finally {
        closeSync(fd);
    }
}

/// A file's digest: sha256 over the sha256 of each 4 MiB window. The
/// page computes the same from the stream (WebCrypto has no running
/// digest, and a window is as much as either side holds).
async function treeDigest(path) {
    const outer = createHash('sha256');
    let win = createHash('sha256');
    let inWin = 0;
    let total = 0;
    for await (const chunk of createReadStream(path, { highWaterMark: PART })) {
        let at = 0;
        while (at < chunk.length) {
            const n = Math.min(PART - inWin, chunk.length - at);
            win.update(chunk.subarray(at, at + n));
            inWin += n;
            at += n;
            if (inWin === PART) {
                outer.update(win.digest());
                win = createHash('sha256');
                inWin = 0;
            }
        }
        total += chunk.length;
    }
    if (inWin) outer.update(win.digest());
    return { digest: outer.digest('hex'), total };
}

async function sha256File(path) {
    const h = createHash('sha256');
    for await (const chunk of createReadStream(path, { highWaterMark: PART })) h.update(chunk);
    return h.digest('hex');
}

function readAt(path, at, len) {
    const fd = openSync(path, 'r');
    try {
        const b = Buffer.alloc(len);
        readSync(fd, b, 0, len, at);
        return b;
    } finally {
        closeSync(fd);
    }
}

// ---- the browsers ------------------------------------------------------

const net = (expr) => `__lit.network()${expr}`;

/// Resident memory of a browser and every process under it, in MiB.
function treeRss(pid) {
    try {
        const rows = execFileSync('ps', ['-axo', 'pid=,ppid=,rss='], { encoding: 'utf8' })
            .trim()
            .split('\n')
            .map((l) => l.trim().split(/\s+/).map(Number));
        const kids = new Map();
        for (const [p, pp] of rows) (kids.get(pp) ?? kids.set(pp, []).get(pp)).push(p);
        const rss = new Map(rows.map(([p, , r]) => [p, r]));
        let sum = 0;
        const walk = (p) => {
            sum += rss.get(p) ?? 0;
            for (const k of kids.get(p) ?? []) walk(k);
        };
        walk(pid);
        return Math.round(sum / 1024);
    } catch {
        return 0;
    }
}

/// Sample a browser's memory until stopped; `peak()` is the most seen.
function watchMemory(b) {
    const base = treeRss(b.proc.pid);
    let peak = base;
    const t = setInterval(() => (peak = Math.max(peak, treeRss(b.proc.pid))), 500);
    return { base, peak: () => peak, grew: () => peak - base, stop: () => clearInterval(t) };
}

/// The file card's state on a browser: the phase its frame shows.
const cardState = (name) => `(() => {
    const c = __lit.cards.find((c) => c.kind === 'file' && c.text.split('\\n')[0] === ${JSON.stringify(name)});
    if (!c) return null;
    const el = document.querySelector('[data-card-id="' + c.id + '"] .filestream');
    return { id: c.id, phase: el?.dataset.phase ?? null, line: el?.querySelector('.filestate')?.textContent.trim() ?? '', dl: el?.querySelector('a.filedl')?.href ?? null, text: c.text.length };
})()`;

/// Hand a file to the "put a file on the page" picker: what choosing it
/// in the browser's file dialog does.
async function pickFile(b, path) {
    const { root } = await b.send('DOM.getDocument', { depth: 0 });
    const { nodeId } = await b.send('DOM.querySelector', { nodeId: root.nodeId, selector: 'input.anyfile' });
    if (!nodeId) throw new Error('no any-file input on the page');
    await b.send('DOM.setFileInputFiles', { nodeId, files: [path] });
}

/// Drop a file from the desktop onto blank paper.
async function dropFile(b, path) {
    const at = await b.eval('__lit.blankXY()');
    if (!at) throw new Error('no blank paper to drop on');
    const [x, y] = at;
    const data = { items: [], files: [path], dragOperationsMask: 1 };
    for (const type of ['dragEnter', 'dragOver', 'drop']) await b.send('Input.dispatchDragEvent', { type, x, y, data });
}

/// Read the whole stream at `url` in the page and digest it the way
/// `treeDigest` does. Holds one window at a time.
const streamDigest = (url) => `(async () => {
    const PART = ${PART};
    const hex = (b) => [...new Uint8Array(b)].map((x) => x.toString(16).padStart(2, '0')).join('');
    const r = await fetch(${JSON.stringify(url)});
    if (!r.ok) return JSON.stringify({ status: r.status, error: await r.text() });
    const reader = r.body.getReader();
    const digests = [];
    let win = new Uint8Array(PART), inWin = 0, total = 0;
    for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        let at = 0;
        while (at < value.length) {
            const n = Math.min(PART - inWin, value.length - at);
            win.set(value.subarray(at, at + n), inWin);
            inWin += n; at += n;
            if (inWin === PART) { digests.push(new Uint8Array(await crypto.subtle.digest('SHA-256', win))); inWin = 0; }
        }
        total += value.length;
    }
    if (inWin) digests.push(new Uint8Array(await crypto.subtle.digest('SHA-256', win.subarray(0, inWin))));
    const all = new Uint8Array(digests.length * 32);
    digests.forEach((d, i) => all.set(d, i * 32));
    return JSON.stringify({ status: r.status, total, len: r.headers.get('content-length'), etag: r.headers.get('etag'), cd: r.headers.get('content-disposition'), digest: hex(await crypto.subtle.digest('SHA-256', all)) });
})()`;

/// Read bytes `from`-`to` of the stream and digest each 4 MiB window.
/// `hex` is the windows' sha256s end to end: the ranges of one file,
/// joined in order and hashed, give `treeDigest`.
const segDigests = (url, from, to) => `(async () => {
    const PART = ${PART};
    const r = await fetch(${JSON.stringify(url)}, { headers: { Range: 'bytes=${from}-${to}' } });
    if (!r.ok) return JSON.stringify({ status: r.status, error: await r.text() });
    const reader = r.body.getReader();
    let hex = '';
    const add = async (b) => { hex += [...new Uint8Array(await crypto.subtle.digest('SHA-256', b))].map((x) => x.toString(16).padStart(2, '0')).join(''); };
    let win = new Uint8Array(PART), inWin = 0, total = 0;
    for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        let at = 0;
        while (at < value.length) {
            const n = Math.min(PART - inWin, value.length - at);
            win.set(value.subarray(at, at + n), inWin);
            inWin += n; at += n;
            if (inWin === PART) { await add(win); inWin = 0; }
        }
        total += value.length;
    }
    if (inWin) await add(win.subarray(0, inWin));
    return JSON.stringify({ status: r.status, total, cr: r.headers.get('content-range'), etag: r.headers.get('etag'), cd: r.headers.get('content-disposition'), hex });
})()`;

const rangeHex = (url, at, len) => `(async () => {
    const r = await fetch(${JSON.stringify(url)}, { headers: { Range: 'bytes=${at}-${at + len - 1}' } });
    const b = new Uint8Array(await r.arrayBuffer());
    return JSON.stringify({ status: r.status, cr: r.headers.get('content-range'), hex: [...b].map((x) => x.toString(16).padStart(2, '0')).join('') });
})()`;

/// Name the step a failure belongs to.
async function step(what, f) {
    try {
        return await f();
    } catch (e) {
        throw new Error(`${what}: ${e?.message ?? e}`);
    }
}

/// Two people on one host: Alice with a page shared to Bob.
/// The host for a run. With `keep` (a folder), the relay's port, the
/// keeper's store and so its id stay the same across two runs.
async function host(keeperOpts = {}, keep = null) {
    let port = null;
    if (keep) {
        mkdirSync(keep, { recursive: true });
        const f = join(keep, 'relay-port');
        port = existsSync(f) ? Number(readFileSync(f, 'utf8')) : await freePort();
        writeFileSync(f, String(port));
        // A job that was stopped from outside never ran its cleanup: its
        // keeper still serves this store under the same id, and its relay
        // still holds the port. A browser that reached the old keeper saw
        // none of the newer writes. Stop both before starting again.
        try {
            execFileSync('pkill', ['-f', `literate-keeper --dir ${join(keep, 'keeper')}`]);
        } catch {}
        try {
            for (const pid of execFileSync('lsof', ['-ti', `tcp:${port}`], { encoding: 'utf8' }).split('\n').filter(Boolean)) process.kill(Number(pid), 'SIGKILL');
        } catch {}
        await sleep(500);
    }
    const relay = await startRelay(port ? { port } : {});
    stops.push(() => relay.stop?.());
    const keeper = await startKeeper(relay.url, { ...keeperOpts, ...(keep ? { dir: join(keep, 'keeper') } : {}) });
    stops.push(() => keeper.stop());
    return { relay, keeper, url: `${BASE}?relay=${relay.url}&library=${keeper.id}&home` };
}

async function twoPeople(tag, keeperOpts = {}, keep = null) {
    const { keeper, url } = await host(keeperOpts, keep);
    const A = await Driver.launch(keep ? { profile: join(keep, 'alice') } : {});
    const B = await Driver.launch(keep ? { profile: join(keep, 'bob') } : {});
    A.label = `alice${tag}`;
    B.label = `bob${tag}`;
    browsers.push(A, B);
    for (const b of [A, B]) await b.boot(url);
    for (const b of [A, B]) await b.waitFor(net('.connected'), { timeout: 120000, label: `${b.label} linked` });
    await step('alice becomes a person', () => A.eval(net(`.create('alice${tag}')`), true, 120000));
    if ((await step('alice claims her handle', () => A.eval(net(`.claim('alice${tag}')`), true, 120000))) !== null) throw new Error('alice could not claim her handle');
    if ((await step('bob claims his handle', () => B.eval(net(`.claim('bob${tag}')`), true, 120000))) !== null) throw new Error('bob could not claim his handle');
    const page = `files${tag}`;
    await A.openPage(page);
    await A.eval(`__lit.doc.addCard(40, 40, 400, 'markdown', 'files for bob'); __lit.syncCards()`, true);
    const local = await A.eval('__lit.doc.id');
    await A.waitFor(`!!${net(`.rosterOf(${JSON.stringify(local)})`)}`, { timeout: 60000, label: 'the page gets a roster' });
    await step('alice shares the page with bob', () => A.eval(net(`.share('@bob${tag}', 'write')`), true, 120000));
    // Bob's copy of a page someone shared is a mirror (`library-…`); a
    // page opened by name would be a new page of his own.
    const shared = `__lit.pages.find((p) => p.name === ${JSON.stringify(page)} && p.id.startsWith('library-'))`;
    await acceptSent(B, { name: page });
    await B.waitFor(`!!${shared}`, { timeout: 90000, label: "the share reaches bob's shelf" });
    const mirror = await B.eval(`${shared}.id`);
    await B.waitFor(`(async () => { if (__lit.doc?.id === ${JSON.stringify(mirror)}) return true; await __lit.openPageId(${JSON.stringify(mirror)}); return false; })()`, { timeout: 60000, interval: 3000, label: 'bob opens the shared page' });
    await B.waitFor(`__lit.cards.some((c) => c.text === 'files for bob')`, { timeout: 90000, label: 'bob reads the shared page' });
    return { A, B, keeper, page, mirror, url };
}

const keeperBlobs = (keeper) =>
    execFileSync('sqlite3', [join(keeper.dir, 'keeper.db'), 'SELECT count(*), coalesce(sum(length(bytes)), 0) FROM vfs_blobs'], { encoding: 'utf8' })
        .trim()
        .split('|')
        .map(Number);

// A browser's identity lives under its origin, so the two phases of the
// big case must see the app at one address: the port is kept beside the
// state.
let vitePort = null;
if (STATE) {
    mkdirSync(STATE, { recursive: true });
    const f = join(STATE, 'vite-port');
    vitePort = existsSync(f) ? Number(readFileSync(f, 'utf8')) : await freePort();
    writeFileSync(f, String(vitePort));
}
const { base: BASE, close: closeVite } = await serve(vitePort ? { port: vitePort } : {});
stops.push(closeVite);

try {
    // ── 1. a random file through the host, saved by a press ────────────
    // r[verify medium.file-stream.send]
    // r[verify medium.file-stream.save]
    if (ONLY.has('1')) {
        console.log('— 1. a random file through the host');
        const { A, B, keeper } = await twoPeople('1');
        const name = 'holiday photos.tar';
        const src = join(work, name);
        const size = 37 * MiB + 12345;
        makeFile(src, size, true);
        const want = await sha256File(src);
        await pickFile(A, src);
        await A.waitFor(`!!${cardState(name)}`, { timeout: 120000, label: 'the file card appears on alice' });
        await A.waitFor(`${cardState(name)}?.phase === 'held'`, { timeout: 300000, label: 'the host holds every part' });
        const a = await A.eval(cardState(name));
        ok('alice: the card says the file is on the host', /^37\.0 MB — on the host$/.test(a.line), a.line);
        const [rows, stored] = keeperBlobs(keeper);
        ok('the host holds the parts, sealed', rows >= 10 && stored >= size, `${rows} blobs, ${stored} bytes`);

        await B.waitFor(`!!${cardState(name)}`, { timeout: 120000, label: 'the file card reaches bob' });
        await B.waitFor(`${cardState(name)}?.phase === 'held' && !!${cardState(name)}?.dl`, { timeout: 120000, label: "bob's card offers the download" });
        const b = await B.eval(cardState(name));
        ok('bob: the card says the size and that the host has it', /^37\.0 MB — on the host$/.test(b.line), b.line);
        // how many of this file's parts bob's own storage holds
        const partsKept = `(async () => {
            const { vfsGcIo } = await __lit.mod('page');
            const c = __lit.cards.find((c) => c.kind === 'file' && c.text.startsWith(${JSON.stringify(name)}));
            const named = [.../^parts (.*)$/m.exec(c.text)[1].matchAll(/blob:([0-9a-f]{64})/g)].map((m) => m[1]).slice(1);
            const have = new Set(await vfsGcIo.blobs());
            return named.filter((h) => have.has(h)).length;
        })()`;
        const tr = Date.now();
        const read = JSON.parse(await B.eval(streamDigest(b.dl), true, 120000));
        note(`bob read the stream in ${((Date.now() - tr) / 1000).toFixed(1)} s`);
        ok('the stream reads whole in the page', read.status === 200 && read.total === size && read.digest === (await treeDigest(src)).digest, JSON.stringify(read));
        const dlDir = join(work, 'bob-downloads');
        await B.send('Browser.setDownloadBehavior', { behavior: 'allow', downloadPath: dlDir, eventsEnabled: true });
        await B.clickEl(`[data-card-id="${b.id}"] a.filedl`);
        const saved = join(dlDir, name);
        const t0 = Date.now();
        while (Date.now() - t0 < 90000) {
            if (existsSync(saved) && statSync(saved).size === size && !readdirSync(dlDir).some((f) => f.endsWith('.crdownload'))) break;
            await sleep(250);
        }
        note(`saved in ${((Date.now() - t0) / 1000).toFixed(1)} s`);
        const listing = existsSync(dlDir) ? readdirSync(dlDir).map((f) => `${f} (${statSync(join(dlDir, f)).size} bytes)`).join(', ') || 'an empty folder' : 'nothing saved';
        ok('pressing download saves the file under its name', existsSync(saved) && statSync(saved).size === size, `wanted ${size} bytes; ${listing}`);
        ok("bob's file equals alice's, byte for byte", existsSync(saved) && (await sha256File(saved)) === want);
        const kept = await B.eval(partsKept, true);
        ok("two reads of the file left none of its parts in bob's browser storage", kept === 0, `${kept} parts stored`);
        for (const x of [A, B]) await x.close().catch(() => {});
    }

    // ── 2. a file past 4 GiB ────────────────────────────────────────────
    if (ONLY.has('2')) {
        console.log(`— 2. a ${(BIG / 2 ** 30).toFixed(2)} GiB file${DENSE ? ' (dense)' : ' (sparse)'}`);
        const name = 'grh-build.tar';
        const src = STATE ? join(STATE, name) : join(work, name);
        const stateFile = STATE ? join(STATE, 'state.json') : null;
        let A, B, keeper, blocks, want;
        let sentAll = true;
        if (PHASE === 'send-more') {
            // Alice again in a new browser session: her tab no longer has
            // the file, so she drops it again and the send carries on
            // from the parts the host acked
            const st = JSON.parse(readFileSync(stateFile, 'utf8'));
            ({ blocks, want } = st);
            const h = await host({}, STATE);
            keeper = h.keeper;
            A = await Driver.launch({ profile: join(STATE, 'alice') });
            A.label = 'alice2';
            browsers.push(A);
            await A.boot(h.url);
            await A.waitFor(net('.connected'), { timeout: 120000, label: 'alice linked again' });
            await A.openPage(st.page);
            const before = keeperBlobs(keeper)[1];
            note(`the host holds ${(before / MiB).toFixed(0)} MiB before this job`);
        } else if (PHASE === 'read') {
            // the same host again, and Bob alone: the sender is gone
            const st = JSON.parse(readFileSync(stateFile, 'utf8'));
            ({ blocks, want } = st);
            const h = await host({}, STATE);
            keeper = h.keeper;
            B = await Driver.launch({ profile: join(STATE, 'bob') });
            B.label = 'bob2';
            browsers.push(B);
            await B.boot(h.url);
            await B.waitFor(net('.connected'), { timeout: 120000, label: 'bob linked again' });
            await B.waitFor(`(async () => { if (__lit.doc?.id === ${JSON.stringify(st.mirror)}) return true; await __lit.openPageId(${JSON.stringify(st.mirror)}); return false; })()`, { timeout: 60000, interval: 3000, label: 'bob opens the shared page' });
        } else {
            const t = await twoPeople('2', {}, STATE);
            ({ A, B, keeper } = t);
            blocks = makeFile(src, BIG, DENSE);
            const t0 = Date.now();
            want = await treeDigest(src);
            note(`source digest in ${((Date.now() - t0) / 1000).toFixed(1)} s`);
            if (stateFile) writeFileSync(stateFile, JSON.stringify({ blocks, want, mirror: t.mirror, page: t.page, sent: false }));
        }
        if (PHASE !== 'read') {
        const memA = watchMemory(A);
        const t1 = Date.now();
        await dropFile(A, src);
        await A.waitFor(`!!${cardState(name)}`, { timeout: 900000, interval: 500, label: 'the file card appears on alice' });
        note(`read and hashed in ${((Date.now() - t1) / 1000).toFixed(1)} s`);
        const parts = Math.ceil(BIG / PART);
        const a0 = await A.eval(cardState(name));
        ok('the card names the manifest and every part', a0.text > parts * 70, `${a0.text} chars for ${parts} parts`);
        const left = STATE ? Math.max(5000, BUDGET_MS - (Date.now() - T0)) : DENSE ? 3600000 : 900000;
        const heldNow = await A.poll(`${cardState(name)}?.phase === 'held'`, Boolean, { timeout: left, interval: 500 });
        memA.stop();
        sentAll = heldNow.ok;
        if (!sentAll) {
            if (!STATE) throw new Error('the host did not hold every part in time');
            // a tab the memory killer took gives no answer; the host's
            // own count below is what the next job goes by
            const now = await A.eval(cardState(name), false, 10000).catch(() => ({ line: 'the tab gave no answer' }));
            note(`this job's time is up: ${now.line}. The host holds ${(keeperBlobs(keeper)[1] / MiB).toFixed(0)} MiB; the next job carries on`);
        } else {
        note(`on the host in ${((Date.now() - t1) / 1000).toFixed(1)} s`);
        // the card's `host all` mark must reach the host before alice's
        // browser closes: the read job has only the host to learn it from
        await A.waitFor(`/^host all$/m.test(__lit.cards.find((c) => c.kind === 'file')?.text ?? '')`, { timeout: 30000, label: 'the card says the host holds it all' });
        const pushed = await A.eval(`(async () => { try { await ${net('.flush()')}; return 'ok'; } catch (e) { return String(e?.message ?? e); } })()`, true, 120000);
        ok("alice's push of the mark reaches the host", pushed === 'ok', pushed);
        if (stateFile) writeFileSync(stateFile, JSON.stringify({ ...JSON.parse(readFileSync(stateFile, 'utf8')), sent: true }));
        // the whole browser (every process), against what it held before
        // the file: a file read whole would add its own size
        ok(`alice's browser grew by under 1 GiB for a ${(BIG / 2 ** 30).toFixed(1)} GiB file`, memA.grew() < 1024, `${memA.base} MiB before, ${memA.peak()} MiB at peak`);
        note(`alice's browser: ${memA.base} MiB before, ${memA.peak()} MiB at peak`);
        const [rows, stored] = keeperBlobs(keeper);
        note(`the host holds ${rows} blobs, ${(stored / MiB).toFixed(0)} MiB`);
        if (DENSE) ok('the host holds the whole file', stored >= BIG, `${stored} bytes`);
        }
        }
        const segAt = SEG ? SEG.split('/').map(Number) : null;
        const lastRead = !segAt || segAt[0] === segAt[1] - 1;
        if (PHASE !== 'send' && PHASE !== 'send-more' && sentAll) {

        // The download link is what the reader needs. The `host all` mark
        // is checked on its own below: a reader who was away while the
        // sender finished may not have it.
        const offered = await B.poll(`!!${cardState(name)}?.dl`, Boolean, { timeout: 120000 });
        await B.poll(`${cardState(name)}?.phase === 'held'`, Boolean, { timeout: PHASE === 'read' ? 45000 : 120000 });
        if (!offered.ok) {
            const seen = await B.eval(`JSON.stringify({ card: ${cardState(name)}, hostAll: /^host all$/m.test(__lit.cards.find((c) => c.kind === 'file')?.text ?? ''), sw: !!navigator.serviceWorker?.controller, connected: __lit.network().connected })`).catch((e) => e.message);
            throw new Error(`bob's card does not offer the download: ${seen}`);
        }
        const b = await B.eval(cardState(name));
        const label = BIG >= 2 ** 30 ? `${(BIG / 2 ** 30).toFixed(1)} GB` : `${(BIG / 2 ** 20).toFixed(1)} MB`;
        ok('bob: the card says the size', b.line.startsWith(label), b.line);
        ok('bob: the card says the host holds the file', b.phase === 'held', b.line);
        const memB = watchMemory(B);
        const t2 = Date.now();
        if (segAt) {
            // one byte range of the stream, cut at part edges
            const [si, sn] = segAt;
            const W = Math.ceil(BIG / PART);
            const from = Math.floor((W * si) / sn) * PART;
            const to = Math.min(Math.floor((W * (si + 1)) / sn) * PART, BIG) - 1;
            const seg = JSON.parse(await B.eval(segDigests(b.dl, from, to), true, 280000));
            memB.stop();
            const secs = (Date.now() - t2) / 1000;
            note(`bob read bytes ${from}-${to} in ${secs.toFixed(1)} s (${((to - from + 1) / MiB / secs).toFixed(0)} MiB/s)`);
            ok(`range ${si + 1} of ${sn} is whole`, seg.status === 206 && seg.total === to - from + 1 && seg.cr === `bytes ${from}-${to}/${BIG}`, JSON.stringify({ ...seg, hex: undefined }));
            writeFileSync(join(STATE, `seg-${si}.hex`), seg.hex);
            if (lastRead) {
                const all = Buffer.concat(Array.from({ length: sn }, (_, k) => Buffer.from(readFileSync(join(STATE, `seg-${k}.hex`), 'utf8'), 'hex')));
                const digest = createHash('sha256').update(all).digest('hex');
                ok(`bob's bytes equal alice's, all ${sn} ranges together`, digest === want.digest, `${digest} vs ${want.digest}`);
                ok('the download carries the name and a tag to carry on from', /filename\*=UTF-8''grh-build\.tar/.test(seg.cd ?? '') && /^"[0-9a-f]{64}"$/.test(seg.etag ?? ''), `${seg.cd} ${seg.etag}`);
            }
        } else {
            const got = JSON.parse(await B.eval(streamDigest(b.dl), true, 3600000));
            memB.stop();
            note(`bob read the stream in ${((Date.now() - t2) / 1000).toFixed(1)} s (${(BIG / MiB / ((Date.now() - t2) / 1000)).toFixed(0)} MiB/s)`);
            ok('the stream is the whole file', got.status === 200 && got.total === BIG && Number(got.len) === BIG, JSON.stringify(got));
            ok("bob's bytes equal alice's", got.digest === want.digest, `${got.digest} vs ${want.digest}`);
            ok('the download carries the name and a tag to carry on from', /filename\*=UTF-8''grh-build\.tar/.test(got.cd ?? '') && /^"[0-9a-f]{64}"$/.test(got.etag ?? ''), `${got.cd} ${got.etag}`);
        }
        ok(`bob's browser grew by under 1 GiB`, memB.grew() < 1024, `${memB.base} MiB before, ${memB.peak()} MiB at peak`);
        note(`bob's browser: ${memB.base} MiB before, ${memB.peak()} MiB at peak`);
        if (lastRead) {
        // windows by Range: the start, each side of 2^31 and 2^32, a
        // random block's edge, the last bytes
        const spots = [0, 2 ** 31 - 9, 2 ** 32 - 9, 2 ** 32 + PART - 5, BIG - 64].filter((at) => at >= 0 && at + 64 <= BIG);
        for (const [at] of blocks.slice(0, 5)) if (at > 32) spots.push(at - 32);
        let rangesOk = true;
        let detail = '';
        for (const at of spots) {
            const r = JSON.parse(await B.eval(rangeHex(b.dl, at, 64), true, 300000));
            const same = r.status === 206 && r.cr === `bytes ${at}-${at + 63}/${BIG}` && r.hex === readAt(src, at, 64).toString('hex');
            if (!same) {
                rangesOk = false;
                detail = `at ${at}: ${r.status} ${r.cr}`;
            }
        }
        ok(`${spots.length} windows read by Range equal the source, past 2^32 too`, rangesOk, detail);
        if (SAVE) {
            const dlDir = join(work, 'bob-big');
            await B.send('Browser.setDownloadBehavior', { behavior: 'allow', downloadPath: dlDir, eventsEnabled: true });
            await B.clickEl(`[data-card-id="${b.id}"] a.filedl`);
            const saved = join(dlDir, name);
            const t3 = Date.now();
            while (Date.now() - t3 < 3600000) {
                if (existsSync(saved) && statSync(saved).size === BIG && !readdirSync(dlDir).some((f) => f.endsWith('.crdownload'))) break;
                await sleep(1000);
            }
            ok('pressing download saves the whole file', existsSync(saved) && statSync(saved).size === BIG);
            ok('the saved file equals the source', existsSync(saved) && (await treeDigest(saved)).digest === want.digest);
            note(`saved in ${((Date.now() - t3) / 1000).toFixed(1)} s`);
            rmSync(dlDir, { recursive: true, force: true });
        }
        rmSync(src, { force: true });
        }
        }
        for (const x of [A, B]) await x?.close().catch(() => {});
    }

    // ── 4. a reader who was away while the sender finished ─────────────
    // Bob closes his browser with the shared page open. Alice writes a
    // card and sends a file. Bob comes back: the app shows the page from
    // his saved copy, and what was written since must reach it. It did
    // not: the page a session starts on was never subscribed to its log.
    // r[verify sync.shown-follows]
    // r[verify medium.file-stream.send]
    if (ONLY.has('4')) {
        console.log('— 4. a reader who was away while the sender finished');
        const keep = join(work, 'away');
        const { A, B, keeper, mirror, url } = await twoPeople('4', {}, keep);
        const roster = await A.eval(net(`.rosterOf(__lit.doc.id)`));
        // what the host's log holds for this page: rows and the last seq
        const logged = () => execFileSync('sqlite3', [join(keeper.dir, 'keeper.db'), `SELECT count(*) || ' rows, last seq ' || coalesce(max(seq), -1) FROM sealed_log WHERE key = '${roster}'`], { encoding: 'utf8' }).trim();
        const logBefore = logged();
        await B.close();
        browsers.splice(browsers.indexOf(B), 1);
        const name = 'while-away.bin';
        const src = join(work, name);
        makeFile(src, 9 * MiB + 99, true);
        await A.eval(`__lit.doc.addCard(40, 400, 400, 'markdown', 'written while bob was away'); __lit.doc.dirty(); __lit.syncCards()`, true);
        await pickFile(A, src);
        await A.waitFor(`${cardState(name)}?.phase === 'held'`, { timeout: 120000, label: 'the host holds every part' });
        await A.waitFor(`/^host all$/m.test(__lit.cards.find((c) => c.kind === 'file')?.text ?? '')`, { timeout: 30000, label: "alice's card says the host holds it all" });
        const pushed = await A.eval(`(async () => { try { await ${net('.flush()')}; return 'ok'; } catch (e) { return String(e?.message ?? e); } })()`, true, 60000);
        ok("alice's push reports success", pushed === 'ok', pushed);
        const logAfter = logged();
        ok("alice's edits are in the host's log", logAfter !== logBefore, `${logBefore} before, ${logAfter} after`);
        note(`the host's log for the page: ${logBefore} before bob left, ${logAfter} after alice's edits`);
        const B2 = await Driver.launch({ profile: join(keep, 'bob') });
        B2.label = 'bob-back';
        browsers.push(B2);
        await B2.boot(url);
        await B2.waitFor(net('.connected'), { timeout: 120000, label: 'bob linked again' });
        await B2.waitFor(`(async () => { if (__lit.doc?.id === ${JSON.stringify(mirror)}) return true; await __lit.openPageId(${JSON.stringify(mirror)}); return false; })()`, { timeout: 60000, interval: 3000, label: 'bob opens the shared page' });
        const plain = await B2.poll(`__lit.cards.some((c) => c.text === 'written while bob was away')`, Boolean, { timeout: 60000 });
        ok('a card written while bob was away reaches him', plain.ok);
        const got = await B2.poll(`!!${cardState(name)}`, Boolean, { timeout: 60000 });
        ok('the file card reaches him', got.ok);
        const held = await B2.poll(`${cardState(name)}?.phase === 'held'`, Boolean, { timeout: 45000 });
        const b = got.ok ? await B2.eval(cardState(name)) : null;
        ok('his card says the host holds the file', held.ok, b?.line ?? 'no card');
        for (const x of [A, B2]) await x.close().catch(() => {});
    }

    // ── 3. the host has no room: the file comes from alice's device ────
    // r[verify medium.file-stream.full]
    if (ONLY.has('3')) {
        console.log('— 3. a host with no room');
        const { A, B, keeper } = await twoPeople('3', { extra: ['--blob-cap', '12M'] });
        const name = 'too big for the host.bin';
        const src = join(work, name);
        const size = 29 * MiB + 777;
        makeFile(src, size, true);
        const want = await treeDigest(src);
        await pickFile(A, src);
        await A.waitFor(`${cardState(name)}?.phase === 'here'`, { timeout: 300000, label: 'the host refuses, the card says so' });
        const a = await A.eval(cardState(name));
        ok('alice: the card says why and what to do', /on this device only \(your storage on the host is full: .* of 12 MB used\); keep this tab open/.test(a.line), a.line);
        const [, stored] = keeperBlobs(keeper);
        ok('the host took no more than its cap', stored <= 12 * MiB * 1.1, `${stored} bytes`);
        await B.waitFor(`!!${cardState(name)}?.dl`, { timeout: 120000, label: 'the card still reaches bob' });
        const b = await B.eval(cardState(name));
        ok('bob: the card says the file comes from the sender', /sent from the sender's device while their tab is open/.test(b.line), b.line);
        const got = JSON.parse(await B.eval(streamDigest(b.dl), true, 900000));
        ok('bob gets the whole file from alice directly', got.status === 200 && got.total === size && got.digest === want.digest, JSON.stringify(got));
        const stats = await A.eval(net('.wantStats ?? null')).catch(() => null);
        if (stats) note(`alice served ${stats.served} parts to live asks`);
        for (const x of [A, B]) await x.close().catch(() => {});
    }
} catch (e) {
    console.log('FAIL', e?.stack ?? e);
    failed = true;
    // what each browser saw, for the next person to read
    for (const b of browsers) {
        const seen = await b
            .eval(`JSON.stringify({ page: __lit.doc?.name?.(), cards: __lit.cards.map((c) => c.kind + ':' + c.text.slice(0, 60)), pages: __lit.pages.map((p) => p.name).slice(0, 12), status: __lit.status })`)
            .catch((x) => `no answer: ${x.message}`);
        note(`${b.label}: ${seen}`);
        for (const err of b.consoleErrors.slice(-6)) note(`${b.label} console: ${String(err).slice(0, 300)}`);
    }
} finally {
    for (const b of browsers) await b.close().catch(() => {});
    for (const s of stops.reverse()) {
        try {
            await s();
        } catch {}
    }
    rmSync(work, { recursive: true, force: true });
}
console.log(failed ? 'FAIL filestream' : 'PASS filestream');
process.exit(failed ? 1 : 0);
