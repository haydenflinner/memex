#!/usr/bin/env node
// Re-author the sync-story knowledge-map page into a fresh, uniquely named page, then
// export it as the baked `sync-story` asset. The fresh name is the
// replay-safety boundary: even if this script is interrupted or rerun, its
// inserts can never pile onto a previous run's cards. The page content itself
// is written through the real agent bridge as one `batch`, and the browser is
// allowed to typeset and root-flow it before export.
//
//   node host/web/syncstory/reauthor_clean.mjs
//
// Run under tools/build-lock when other agents are active: this boots vite and
// headless Chrome. Writes host/web/src/assets/sync-story.loro, the copy in
// host/web/syncstory/, and reauthor-clean-report.json beside the payload.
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
const journalPath = join(here, 'journal.jsonl');
fs.writeFileSync(journalPath, '');
const web = join(here, '..');
const host = join(web, '..');
const payload = JSON.parse(fs.readFileSync(join(here, 'payload/cards.json'), 'utf8'));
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
let viteOpen = true;
let browserOpen = true;

async function cleanup() {
    // Driver.close's graceful Browser.close can wait forever when the
    // agent channel holds the tab's websocket open. This artifact is
    // already exported at cleanup time, so stop the browser directly.
    if (browserOpen) {
        try { d.proc?.kill('SIGKILL'); } catch {}
        try { d.ws?.close(); } catch {}
    }
    browserOpen = false;
    if (viteOpen) await closeVite();
    viteOpen = false;
    bridge.kill('SIGKILL');
}

try {
    const port = await ready;
    const issue = async (op, args) => {
        const r = await fetch(`http://127.0.0.1:${port}/agent/issue`, {
            method: 'POST',
            headers: bridgeHeaders(port),
            body: JSON.stringify({ op, args, by: 'sync-story-author' }),
        });
        const j = await r.json().catch(() => ({ ok: false, error: 'bad json from bridge' }));
        fs.appendFileSync(journalPath, JSON.stringify({ at: new Date().toISOString(), op, args, by: 'sync-story-author' }) + '\n');
        fs.appendFileSync(journalPath, JSON.stringify({ result: j }) + '\n');
        if (!j.ok) throw new Error(`${op}: ${j.error ?? JSON.stringify(j)}`);
        return j.result;
    };

    await d.boot(`${base}?agent=${port}`, { timeout: 240000 });
    await d.waitFor(`window.__lit?.agent === 'live'`, { timeout: 60000, label: 'agent bridge attached' });

    const tmp = `syncstory-clean-${Date.now().toString(36)}`;
    await issue('create', { name: tmp });
    await d.waitFor(`window.__lit?.doc?.name?.() === ${JSON.stringify(tmp)}`, { timeout: 20000, label: 'fresh page open' });

    // A fresh page still carries the empty seed code card. Delete it and
    // insert the whole payload in the same transaction, so a failure cannot
    // leave half an page behind.
    const before = await issue('readpage', { page: tmp, mode: 'full' });
    const seeded = before.cards ?? [];
    const ops = [
        ...seeded.map((c) => ({ op: 'delete', card: c.id })),
        ...payload.main.map((c) => ({ op: 'insert', kind: c.kind, text: c.text })),
    ];
    const batch = await issue('batch', { page: tmp, ops });
    const ids = (batch.results ?? []).slice(seeded.length).map((r) => r.id);
    if (ids.length !== payload.main.length) throw new Error(`batch inserted ${ids.length}, want ${payload.main.length}`);

    // The batch is deliberately fast: every card starts unmeasured. Let the
    // real page typeset every prose card, write back the measured heights, and
    // root-flow the column before the export. The exported artifact must carry
    // that settled layout, not a pile of zero-height inserts.
    const idsJson = JSON.stringify(ids);
    await d.waitFor(
        `(() => { const ids = ${idsJson}; return ids.every((id) => __lit.cards.some((c) => c.id === id)); })()`,
        { timeout: 30000, label: 'all inserted cards mounted' },
    );
    const proseIdsJson = JSON.stringify(ids.filter((id, i) => payload.main[i]?.kind === 'prose'));
    await d.waitFor(
        `(() => { const ids = ${proseIdsJson}; return ids.every((id) => { const b = __lit.proseBmp[id]; return b && !b.error; }); })()`,
        { timeout: 180000, label: 'all page prose typeset' },
    );

    let last = '';
    let same = 0;
    let stable = false;
    for (let i = 0; i < 240; i++) {
        const snap = await d.eval(
            `JSON.stringify(__lit.doc.cards().map((c) => [c.id, Math.round(c.x * 10) / 10, Math.round(c.y * 10) / 10, Math.round(c.w * 10) / 10, Math.round((c.h || 0) * 10) / 10]))`,
            true,
        );
        if (snap === last) same++;
        else same = 0;
        last = snap;
        if (same >= 5) {
            stable = true;
            break;
        }
        await sleep(300);
    }
    if (!stable) throw new Error('the page layout did not settle');
    await d.waitForIdle({ timeout: 30000 });

    // Give the exported document its edition name through an ordinary bridge
    // copy. The bundle renames baked assets on mint anyway, but keeping the
    // asset self-describing makes offline inspection much less confusing.
    await issue('copy', { page: tmp, name: 'sync-story' });
    await d.waitFor(`window.__lit?.doc?.name?.() === 'sync-story'`, { timeout: 20000, label: 'edition copy open' });
    await d.waitForIdle({ timeout: 30000 });

    const check = await issue('check', { page: 'sync-story' });
    const exported = await issue('export', { page: 'sync-story' });
    const bytes = Buffer.from(exported.loro, 'base64');
    fs.writeFileSync(join(here, 'sync-story.loro'), bytes);
    fs.writeFileSync(join(web, 'src/assets/sync-story.loro'), bytes);

    await init({ module_or_path: fs.readFileSync(join(host, 'wasm/pkg-lite/literate_wasm_bg.wasm')) });
    const h = PageHandle.load(new Uint8Array(bytes));
    const cards = JSON.parse(h.cardsJson());
    const payloadRows = payload.main.map((c) => `${c.kind}\0${c.text}`);
    const assetRows = cards.map((c) => `${c.kind}\0${c.text}`);
    const exact = JSON.stringify(assetRows) === JSON.stringify(payloadRows);
    const texts = cards.map((c) => c.text);
    const duplicated = texts.length - new Set(texts).size;
    const overlaps = [];
    for (let i = 0; i < cards.length; i++)
        for (let j = i + 1; j < cards.length; j++) {
            const a = cards[i], b = cards[j];
            const ox = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x);
            const oy = Math.min(a.y + (a.h || 0), b.y + (b.h || 0)) - Math.max(a.y, b.y);
            if (ox > 8 && oy > 8) overlaps.push([i, j, Math.round(ox), Math.round(oy)]);
        }
    const report = {
        at: new Date().toISOString(),
        path: 'fresh unique page -> one batch -> browser typeset/root-flow settle -> bridge copy/export',
        temporaryPage: tmp,
        bytes: bytes.length,
        sha256: sha256(bytes),
        docName: h.name(),
        cards: cards.length,
        payloadCards: payload.main.length,
        exactPayloadSequence: exact,
        duplicateExactTexts: duplicated,
        emptyCodeCards: cards.filter((c) => c.kind === 'code' && !c.text.trim()).length,
        overlapPairsOver8: overlaps,
        checkErrors: check?.errors?.length ?? 0,
        checkWarnings: check?.warnings?.length ?? 0,
        bottom: Math.max(...cards.map((c) => c.y + (c.h || 0))),
    };
    fs.writeFileSync(join(here, 'reauthor-clean-report.json'), JSON.stringify(report, null, 1) + '\n');
    h.free?.();
    if (!exact || duplicated || overlaps.length || cards.length !== payload.main.length)
        throw new Error(`exported asset failed validation: ${JSON.stringify({ exact, duplicated, overlaps: overlaps.length, cards: cards.length })}`);
    console.log(JSON.stringify(report, null, 1));
} finally {
    await cleanup();
}

// The browser/vite/bridge teardown is deliberately forceful and can leave a
// dead websocket or watcher handle referenced after cleanup has finished.
// This is a one-shot authoring utility: once the exported artifact and report
// are written, exit rather than letting that handle hold the build lock. An
// error thrown above never reaches this statement, so failures keep their
// nonzero exit.
process.exit(0);
