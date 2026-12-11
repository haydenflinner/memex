/**
 * Cross-machine browser↔browser probe:
 *   1. Poll the :8321 ticket mailbox until a host registers (Windows).
 *   2. Launch a local headless Chrome as `role=join` against it.
 *   3. Print this side's full [rtc]/ICE log + both pathInfo views.
 *
 * Usage: node join_when_ready.mjs
 */
import { Driver } from '../../web/e2e/drive.js';

const RELAY = process.env.RELAY ?? 'https://nina.family/?token=313bbf53c4645cf2c1cae2f98b4cdb5a055ff99d';
const PAGE = 'http://127.0.0.1:8321/probe/index.html';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

console.log('waiting for a host ticket on :8321/ticket …');
let reg = null;
for (let i = 0; i < 7200 && !reg; i++) {
    reg = await fetch('http://127.0.0.1:8321/ticket').then((r) => (r.ok ? r.json() : null)).catch(() => null);
    if (!reg?.ticket) { reg = null; await sleep(500); }
}
console.log(`host registered: id=${reg.id} host=${reg.host}`);

const d = await Driver.launch({ headless: true, args: ['--force-webrtc-ip-handling-policy=default'] });
try {
    const url = `${PAGE}?relay=${encodeURIComponent(RELAY)}&ice=1&role=join&peer=${encodeURIComponent(reg.ticket)}`;
    await d.navigate(url);
    await d.waitFor('window.__probe && __probe.ticket', { timeout: 60000, label: 'probe boot' });
    await sleep(40000);
} finally {
    const lines = await d.eval('window.__probe ? __probe.lines : []').catch(() => []);
    console.log('\n===== joiner page log =====');
    for (const l of lines) console.log(`  ${l}`);
    console.log('===== joiner [rtc]/[wld] console =====');
    for (const l of d.consoleAll ?? []) console.log(`  ${l}`);
    if (d.consoleErrors?.length) {
        console.log('===== console ERRORS =====');
        for (const l of d.consoleErrors.slice(0, 15)) console.log(`  ${l}`);
    }
    await d.close();
}
