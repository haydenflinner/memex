// The `scan` model card: a photo set on the page resolves through the
// MapAnything companion into a `model glb blob:` payload — the 3D
// analogue of `gen` baking. This try boots the *stub* companion
// (MAPANY_STUB=1, a deterministic stand-in mesh, no model weights)
// and a model card whose `scan-url` names it, then watches the job
// land: pending chip → phases → baked turntable.
//
//     node e2e/scan_try.js
//
// r[verify scan.card]
// r[verify scan.bake]
// r[verify scan.progress]
// r[verify scan.regen]
// r[verify scan.api]
// r[verify scan.anchor]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import { createServer } from 'node:net';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let pass = 0, fail = 0;
const ok = (cond, name) => { if (cond) { pass++; console.log('  ok', name); } else { fail++; console.log('  FAIL', name); } };

const freePort = () => new Promise((res) => {
    const s = createServer().listen(0, () => { const p = s.address().port; s.close(() => res(p)); });
});

// The stub companion: `uv run` resolves the script's inline deps
// (cached after the first run) — MAPANY_STUB=1 skips the model.
const MAPANY_PORT = await freePort();
const stub = spawn('uv', ['run', 'serve_mapany.py'], {
    cwd: join(web, '../mapany'),
    env: { ...process.env, MAPANY_STUB: '1', MAPANY_PORT: String(MAPANY_PORT) },
    stdio: ['ignore', 'pipe', 'pipe'],
    detached: true, // own group — SIGTERM the lot, not just `uv`
});
let stubLog = '';
stub.stdout.on('data', (d) => (stubLog += d));
stub.stderr.on('data', (d) => (stubLog += d));
const stubUp = await (async () => {
    for (let i = 0; i < 60; i++) {
        const r = await fetch(`http://127.0.0.1:${MAPANY_PORT}/health`).catch(() => null);
        if (r?.ok) return true;
        await sleep(1000);
    }
    return false;
})();
ok(stubUp, `stub companion up on :${MAPANY_PORT}${stubUp ? '' : ` — log: ${stubLog.slice(-400)}`}`);

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ headless: true, args: ['--window-size=1440,900'] });
try {
    if (!stubUp) throw new Error('no stub — see log above');
    await d.boot(BASE + '?desk');
    await d.waitFor(`!!window.__lit && !!__lit.doc`, { timeout: 15000, label: '__lit.doc' });
    await sleep(1200);

    // Two photo cards with real bytes (a JPEG header is enough for the
    // blob — the companion decodes what it can, the stub only counts).
    await d.eval(`(() => {
        const mk = (x, y, name) => {
            const bytes = new Uint8Array([0xff,0xd8,0xff,0xe0,0,0x10,0x4a,0x46,0x49,0x46,0,1,0xff,0xd9]);
            const tok = __lit.doc.page.putBlob(bytes);
            const id = __lit.doc.addCard(x, y, 200, 'image', name + '\\nimage image/jpeg ' + tok + '\\n');
            __lit.doc.setCardRect(id, x, y, 200, 160);
            return id;
        };
        mk(200, 200, 'shot-1');
        // shot-2 stood somewhere: its geo anchors the scan's card.
        const b2 = new Uint8Array([0xff,0xd8,0xff,0xe0,0,0x10,0x4a,0x46,0x49,0x46,0,1,0xff,0xd9]);
        const t2 = __lit.doc.page.putBlob(b2);
        const id2 = __lit.doc.addCard(200, 400, 200, 'image', 'shot-2\\ngeo 20.6861 -87.3504\\nimage image/jpeg ' + t2 + '\\n');
        __lit.doc.setCardRect(id2, 200, 400, 200, 160);
        const id = __lit.doc.addCard(600, 200, 360, 'model',
            'yard\\nscan\\nscan-url http://127.0.0.1:${MAPANY_PORT}\\n');
        __lit.doc.setCardRect(id, 600, 200, 360, 300);
        __lit.doc.dirty(); __lit.syncCards();
        return id;
    })()`);
    ok(true, 'image cards + scan card placed');
    await d.eval(`__lit.centerOn(600, 300)`);

    // Own page → the mount's kick fires the job on its own.
    const text = await d.waitFor(
        `(window.__lit.cards.find(c => c.kind === 'model')?.text ?? '').includes('model glb blob:')`,
        { timeout: 60000, label: 'model glb blob: writeback' },
    ).then(() => true).catch(() => false);
    const cardText = await d.eval(`__lit.cards.find(c => c.kind === 'model')?.text ?? ''`);
    ok(text && /model glb blob:[0-9a-f]{16,}/.test(cardText), `scan baked a glb payload${text ? '' : ` — card: ${cardText.slice(0, 160)}`}`);
    ok(/scan/.test(cardText), 'scan directives kept for a re-roll');
    // One shot carried a geo: the scan stands where it was shot
    // (median of the geotagged shots — one value passes through).
    ok(/geo 20\.6861\d* -87\.3504\d*/.test(cardText), `bake anchored the card's geo — ${cardText.replace(/\n/g, ' | ').slice(0, 160)}`);

    // The stub's GLB mounts as a turntable like any model card.
    await d.waitFor(`!!document.querySelector('.modelframe canvas')`, { timeout: 20000, label: 'turntable mounted' })
        .then(() => ok(true, 'turntable mounted'))
        .catch(() => ok(false, 'turntable mounted'));

    // ↻ drops the payload and re-runs the job.
    await d.eval(`(() => {
        const c = __lit.cards.find(c => c.kind === 'model');
        const i = c.text.split('\\n').findIndex(l => /^model\\s+\\S+\\s+\\S+$/.test(l.trim()));
        let at = 0; const lines = c.text.split('\\n');
        for (let k = 0; k < i; k++) at += lines[k].length + 1;
        __lit.doc.spliceCard(c.id, at, lines[i].length + 1, '');
        __lit.doc.dirty(); __lit.syncCards();
        return true;
    })()`);
    const re = await d.waitFor(
        `(window.__lit.cards.find(c => c.kind === 'model')?.text ?? '').includes('model glb blob:')`,
        { timeout: 60000, label: 're-scan writeback' },
    ).then(() => true).catch(() => false);
    ok(re, 'payload drop → re-scan lands a fresh glb');
} finally {
    try { process.kill(-stub.pid, 'SIGTERM'); } catch { /* already gone */ }
    await d.close().catch(() => {});
    await closeVite();
}
console.log(`\n${pass} ok, ${fail} fail`);
process.exit(fail ? 1 : 0);
