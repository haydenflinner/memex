// The user inbox end to end: the CLI writer drops a material into the
// inbox document, the entry surface shows it unread, a real click opens
// its target, and the read timestamp lands back in the same document.
//   node e2e/inbox_try.js
// r[verify inbox.document] r[verify inbox.writer] r[verify inbox.surface]
// r[verify inbox.entry] r[verify inbox.readstate]
import { execFileSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { spawnBridge } from './mcpclient.js';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
const root = join(web, '../..');
let fails = 0;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) fails++;
};
const clip = (v) => String(JSON.stringify(v)).slice(0, 300);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function untilNode(fn, ms, label) {
    const t0 = Date.now();
    for (;;) {
        const v = await fn().catch(() => null);
        if (v) return v;
        if (Date.now() - t0 > ms) throw new Error(`timed out: ${label}`);
        await sleep(250);
    }
}

const { base: BASE, close: closeVite } = await serve();
const bridge = spawnBridge(0);
const PORT = await bridge.ready;
const d = await Driver.launch({ headless: true, args: ['--window-size=1100,760'] });
const issue = async (op, args = {}, ms = 60000) => {
    const r = await fetch(`http://127.0.0.1:${PORT}/agent/issue`, {
        method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ op, args, ms }),
    });
    const j = await r.json();
    if (!j.ok) throw new Error(`${op}: ${j.error}`);
    return j.result;
};
try {
    // Bundled dev compiles the app lazily; a cold first request can outlive
    // vite's lazy trigger while the compile continues in the background.
    // Reload once after a short probe instead of waiting four minutes on a
    // page whose boot request already failed.
    try {
        await d.boot(`${BASE}?agent=${PORT}`, { timeout: 20000 });
    } catch {
        await d.boot(`${BASE}?agent=${PORT}`);
    }
    await d.waitFor(`window.__lit?.agent === 'live'`, { timeout: 60000, label: 'agent bridge attached' });
    await issue('goto', { page: 'inbox-probe-target', create: true });
    await issue('insert', { page: 'inbox-probe-target', kind: 'md', text: '# Inbox probe target\n\nThe inbox item opened this page.\n' });
    await issue('goto', { page: 'welcome' });

    execFileSync(join(root, 'tools/memex-inbox'), [
        'add', '--bridge', String(PORT), '--title', 'Probe target', '--kind', 'evidence', '--from', 'inbox-e2e',
        '--target', 'inbox-probe-target', '--for', 'Prove that a readied material can be opened from the inbox.',
        '--action', 'open', '--lane', 'inbox', '--pdf', join(web, 'public/e2e-fixtures/import-sample.pdf'),
    ], { cwd: root, stdio: ['ignore', 'pipe', 'inherit'], timeout: 120000 });

    await d.waitFor(`__lit.doc?.name?.() === 'welcome' || __lit.doc?.name?.() === 'nina/welcome'`, { timeout: 60000, label: 'writer restored welcome' });
    await d.waitFor(`!!document.querySelector('.inboxstrip .inboxmaterial')`, { timeout: 60000, label: 'entry strip has unread material' });
    const before = await d.eval(`document.querySelector('.inboxstrip')?.innerText ?? ''`);
    check('entry surface shows the unread material', /Probe target/.test(before), before);
    await d.send('Page.captureScreenshot', { format: 'png' }).then((s) => writeFileSync('/tmp/inbox-entry.png', Buffer.from(s.data, 'base64')));

    await d.clickEl('.inboxstrip .inboxmaterial');
    await d.waitFor(`__lit.doc?.name?.() === 'inbox-probe-target'`, { timeout: 60000, label: 'material target opened' });
    const targetText = await d.eval(`(__lit.cards ?? []).map((c) => c.text ?? '').join('\\n')`);
    check('the action opened its target page', /The inbox item opened this page/.test(targetText), clip(targetText));

    const readBack = await untilNode(async () => {
        const r = await issue('readpage', { page: 'inbox', limit: 100, mode: 'full' });
        return (r.cards ?? []).some((c) => c.props?.['inbox.title'] === 'Probe target' && c.props?.['inbox.read']) ? r : null;
    }, 60000, 'read timestamp in inbox document');
    const item = (readBack.cards ?? []).find((c) => c.props?.['inbox.title'] === 'Probe target');
    check('read state is document data', !!item?.props?.['inbox.read'], clip(item?.props));
    const fileCard = (readBack.cards ?? []).find((c) => c.id === item?.props?.['inbox.file']);
    const blobToken = /file application\/pdf (blob:[0-9a-f]{64})/.exec(fileCard?.text ?? '')?.[1] ?? '';
    check('the PDF attachment is a file card holding a page blob', !!fileCard && !!blobToken, clip(fileCard?.text));
    const got = blobToken ? await untilNode(async () => {
        const r = await issue('getblob', { hash: blobToken, page: 'inbox' }, 120000).catch(() => null);
        return r?.size > 1000 ? r : null;
    }, 120000, 'PDF blob readable through getblob').catch(() => null) : null;
    check('getblob reads the PDF bytes back', !!got, clip(got && { size: got.size, from: got.from }));

    await d.openPage('welcome', { timeout: 60000 });
    await d.waitFor(`!document.querySelector('.inboxstrip .inboxmaterial')`, { timeout: 60000, label: 'entry strip clears when read' });
    check('entry surface clears once the material is read', true);
    const errs = d.consoleErrors.filter((e) => !/favicon|pkg-lite is stale|127\.0\.0\.1:7347|__diff\/health|\/src\/bundle\.ts/i.test(e));
    check('no console errors', !errs.length, errs.slice(0, 2).join(' | '));
} finally {
    await d.close().catch(() => {});
    bridge.proc.kill();
    closeVite();
}
process.exit(fails ? 1 : 0);
