// The Vannevar presence overlay end to end: a separate writer process
// drops a message into the presence document through ordinary agent page
// ops, the persistent overlay shows it on another page, real clicks open
// the panel and then the document behind it.
//   node e2e/herald_try.js
// r[verify herald.document] r[verify herald.writer] r[verify herald.feed] r[verify herald.surface]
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
    try {
        await d.boot(`${BASE}?agent=${PORT}`, { timeout: 20000 });
    } catch {
        await d.boot(`${BASE}?agent=${PORT}`);
    }
    await d.waitFor(`window.__lit?.agent === 'live'`, { timeout: 60000, label: 'agent bridge attached' });
    await issue('goto', { page: 'welcome' });

    const marker = `herald e2e ${Date.now()}`;
    execFileSync(join(root, 'tools/memex-herald'), [
        'say', '--bridge', String(PORT), '--text', marker, '--from', 'herald-e2e', '--mood', 'working', '--level', 'success', '--lane', 'presence-e2e',
    ], { cwd: root, stdio: ['ignore', 'pipe', 'inherit'], timeout: 120000 });

    await d.waitFor(`document.querySelector('.heraldbubble .line')?.textContent?.includes(${JSON.stringify(marker)})`, { timeout: 60000, label: 'presence overlay reads the document message' });
    check('overlay shows a message written by a separate agent process', true);
    check('overlay stays present outside the presence page', (await d.eval(`__lit.doc?.name?.() ?? ''`)) !== 'vannevar-presence', await d.eval(`__lit.doc?.name?.() ?? ''`));

    await d.clickEl('.heraldbubble');
    await d.waitFor(`document.querySelector('.heraldpanel')?.innerText?.includes(${JSON.stringify(marker)})`, { timeout: 10000, label: 'presence panel opens' });
    check('real click expands the presence panel', true);
    const shot = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/vannevar-presence-e2e.png', Buffer.from(shot.data, 'base64'));

    await d.clickEl('.heraldpanel footer button');
    await d.waitFor(`__lit.doc?.name?.() === 'vannevar-presence' || __lit.doc?.name?.() === 'nina/vannevar-presence'`, { timeout: 60000, label: 'presence document opened' });
    const text = await d.eval(`(__lit.cards ?? []).map((c) => c.text ?? '').join('\\n')`);
    check('open page is the writable document', text.includes(marker), clip(text));

    await d.openPage('welcome', { timeout: 60000 });
    await d.waitFor(`document.querySelector('.heraldbubble .line')?.textContent?.includes(${JSON.stringify(marker)})`, { timeout: 20000, label: 'presence overlay returns after navigation' });
    check('overlay persists across page navigation', true);

    const errs = d.consoleErrors.filter((e) => !/favicon|pkg-lite is stale|127\.0\.0\.1:7347|__diff\/health|\/src\/bundle\.ts/i.test(e));
    check('no console errors', !errs.length, errs.slice(0, 2).join(' | '));
} finally {
    await d.close().catch(() => {});
    bridge.proc.kill();
    closeVite();
}
process.exit(fails ? 1 : 0);
