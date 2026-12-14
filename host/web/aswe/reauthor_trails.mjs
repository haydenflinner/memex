#!/usr/bin/env node
// Re-author the eight As We May Think trail pages from the payload and
// export each one state-only as its baked asset. Each page is written
// fresh: one bridge `batch` deletes the seed code card `create` makes and
// inserts the payload's cards in order. The code card is the last card:
// the controls sit right above the `#fig` picture with no blank band, and
// the code card's own pinned picture cannot hang over a link below it.
// The browser typesets and root-flows the column before the export, and
// the export keeps the document state only (the bridge `export` op
// carries the history, `PageHandle.exportStateOnly()` does not).
//
//   node host/web/aswe/reauthor_trails.mjs [leaf…]
//
// Run under tools/build-lock when other agents are active: this boots vite
// and headless Chrome. Writes host/web/src/assets/<leaf>.loro, the copy in
// host/web/aswe/, and reauthor-trails-report.json beside the payload.
import fs from 'node:fs';
import { spawn } from 'node:child_process';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createHash } from 'node:crypto';
import { Driver } from '../e2e/drive.js';
import { serve } from '../e2e/serve.js';
import { bridgeHeaders } from '../../../tools/bridge-auth.mjs';
import init, { PageHandle } from '../../wasm/pkg-lite/literate_wasm.js';

const here = dirname(fileURLToPath(import.meta.url));
const web = join(here, '..');
const host = join(web, '..');
const payload = JSON.parse(fs.readFileSync(join(here, 'payload/cards.json'), 'utf8'));
const leaves = process.argv.slice(2).length ? process.argv.slice(2) : Object.keys(payload.pages);
const bridgeBin = join(host, 'target/debug/literate-agent-mcp');
if (!fs.existsSync(bridgeBin)) throw new Error(`${bridgeBin} is missing; build it with cargo build -p literate-agent-mcp`);

process.env.LIT_WASM_REBUILD ??= '0';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');

function spawnBridge() {
    const proc = spawn(bridgeBin, ['--port', '0', '--dev-no-auth'], { stdio: ['ignore', 'ignore', 'pipe'] });
    const ready = new Promise((resolve, reject) => {
        let err = '';
        const timer = setTimeout(() => reject(new Error(`agent bridge did not bind:\n${err}`)), 30000);
        proc.stderr.on('data', (d) => {
            err += d;
            const m = /\[agent-mcp\] :(\d+) bound/.exec(err);
            if (m) {
                clearTimeout(timer);
                resolve(Number(m[1]));
            }
        });
        proc.on('exit', (code) => {
            clearTimeout(timer);
            reject(new Error(`agent bridge exited before binding (${code}):\n${err}`));
        });
    });
    return { proc, ready };
}

const { proc: bridge, ready } = spawnBridge();
const { base, close: closeVite } = await serve();
const d = await Driver.launch({ headless: true, args: ['--window-size=1440,1000'] });

async function cleanup() {
    try { d.proc?.kill('SIGKILL'); } catch {}
    try { d.ws?.close(); } catch {}
    await closeVite();
    bridge.kill('SIGKILL');
}

const reports = {};
try {
    const port = await ready;
    const issue = async (op, args) => {
        const r = await fetch(`http://127.0.0.1:${port}/agent/issue`, {
            method: 'POST',
            headers: bridgeHeaders(port),
            body: JSON.stringify({ op, args, by: 'aswe-reauthor-trails' }),
        });
        const j = await r.json().catch(() => ({ ok: false, error: 'bad json from bridge' }));
        if (!j.ok) throw new Error(`${op}: ${j.error ?? JSON.stringify(j)}`);
        return j.result;
    };

    await d.boot(`${base}?agent=${port}`, { timeout: 240000 });
    await d.waitFor(`window.__lit?.agent === 'live'`, { timeout: 60000, label: 'agent bridge attached' });
    await init({ module_or_path: fs.readFileSync(join(host, 'wasm/pkg-lite/literate_wasm_bg.wasm')) });

    for (const leaf of leaves) {
        const cards = payload.pages[leaf];
        if (!cards) throw new Error(`no payload page ${leaf}`);
        const tmp = `aswe-trail-${Date.now().toString(36)}`;
        await issue('create', { name: tmp });
        await d.waitFor(`window.__lit?.doc?.name?.() === ${JSON.stringify(tmp)}`, { timeout: 20000, label: `${leaf}: fresh page open` });
        const seeded = (await issue('readpage', { page: tmp, mode: 'full' })).cards ?? [];
        const ops = [
            ...seeded.map((c) => ({ op: 'delete', card: c.id })),
            ...cards.map((c) => ({ op: 'insert', kind: c.kind, text: c.text })),
        ];
        const batch = await issue('batch', { page: tmp, ops });
        const ids = (batch.results ?? []).slice(seeded.length).map((r) => r.id);
        if (ids.length !== cards.length) throw new Error(`${leaf}: batch inserted ${ids.length}, want ${cards.length}`);
        const idsJson = JSON.stringify(ids);
        const proseIds = JSON.stringify(ids.filter((_, i) => cards[i].kind === 'prose'));
        await d.waitFor(`(() => { const ids = ${idsJson}; return ids.every((id) => __lit.cards.some((c) => c.id === id)); })()`,
            { timeout: 30000, label: `${leaf}: cards mounted` });
        await d.waitFor(`(() => { const ids = ${proseIds}; return ids.every((id) => { const b = __lit.proseBmp[id]; return b && !b.error; }); })()`,
            { timeout: 180000, label: `${leaf}: prose typeset` });
        let last = '', same = 0, stable = false;
        for (let i = 0; i < 240; i++) {
            const snap = await d.eval(`JSON.stringify(__lit.doc.cards().map((c) => [c.id, Math.round(c.x), Math.round(c.y), Math.round(c.w), Math.round(c.h || 0)]))`, true);
            same = snap === last ? same + 1 : 0;
            last = snap;
            if (same >= 5) { stable = true; break; }
            await sleep(300);
        }
        if (!stable) throw new Error(`${leaf}: the layout did not settle`);
        await d.waitForIdle({ timeout: 30000 });
        await issue('copy', { page: tmp, name: leaf });
        await d.waitFor(`window.__lit?.doc?.name?.() === ${JSON.stringify(leaf)}`, { timeout: 20000, label: `${leaf}: edition copy open` });
        await d.waitForIdle({ timeout: 30000 });
        const check = await issue('check', { page: leaf });
        const exported = await issue('export', { page: leaf });
        // state only: the bridge export carries the history, the asset must not
        const full = PageHandle.load(new Uint8Array(Buffer.from(exported.loro, 'base64')));
        const bytes = Buffer.from(full.exportStateOnly());
        full.free?.();
        const h = PageHandle.load(new Uint8Array(bytes));
        const got = JSON.parse(h.cardsJson());
        const exact = JSON.stringify(got.map((c) => `${c.kind}\0${c.text}`)) === JSON.stringify(cards.map((c) => `${c.kind}\0${c.text}`));
        const overlaps = [];
        for (let i = 0; i < got.length; i++)
            for (let j = i + 1; j < got.length; j++) {
                const a = got[i], b = got[j];
                const ox = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x);
                const oy = Math.min(a.y + (a.h || 0), b.y + (b.h || 0)) - Math.max(a.y, b.y);
                if (ox > 8 && oy > 8) overlaps.push([i, j, Math.round(ox), Math.round(oy)]);
            }
        const rects = got.map((c) => [c.kind, Math.round(c.y), Math.round(c.h || 0)]);
        reports[leaf] = {
            bytes: bytes.length, sha256: sha256(bytes), docName: h.name(), cards: got.length,
            exactPayloadSequence: exact, emptyCodeCards: got.filter((c) => c.kind === 'code' && !c.text.trim()).length,
            overlapPairsOver8: overlaps, checkErrors: check?.errors?.length ?? 0, rects,
        };
        h.free?.();
        if (!exact || overlaps.length) throw new Error(`${leaf}: exported asset failed validation: ${JSON.stringify(reports[leaf])}`);
        fs.writeFileSync(join(here, `${leaf}.loro`), bytes);
        fs.writeFileSync(join(web, `src/assets/${leaf}.loro`), bytes);
        console.log(leaf, JSON.stringify({ bytes: bytes.length, cards: got.length, checkErrors: reports[leaf].checkErrors }));
    }
    fs.writeFileSync(join(here, 'reauthor-trails-report.json'), JSON.stringify({ at: new Date().toISOString(), pages: reports }, null, 1) + '\n');
} finally {
    await cleanup();
}
process.exit(0);
