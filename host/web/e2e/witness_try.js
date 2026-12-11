import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { existsSync } from 'node:fs';
import { mkdtemp, writeFile, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { spawnBridge } from './mcpclient.js';
import { bridgeHeaders } from '../../../tools/bridge-auth.mjs';

function bridgeIssue(port) {
    return async (op, args = {}) => {
        const response = await fetch(`http://127.0.0.1:${port}/agent/issue`, {
            method: 'POST', headers: bridgeHeaders(port), signal: AbortSignal.timeout(15_000),
            body: JSON.stringify({ op, args: { ...args, __by: 'witness' }, ms: 10_000 }),
        });
        const reply = await response.json();
        if (!response.ok || !reply.ok) throw new Error(`witness bridge: ${op}: ${reply.error || response.status}`);
        return reply.result;
    };
}

function mimasBin() {
    for (const rel of ['../target/debug/mimas', '../../mimas/target/debug/mimas']) {
        const p = resolve(rel);
        if (existsSync(p)) return p;
    }
    return process.env.MIMAS || 'mimas';
}

const run = promisify(execFile);
const scratch = await mkdtemp(join(tmpdir(), 'nina-witness-'));
const source = join(scratch, 'telemetry.jsonl');
const state = join(scratch, 'observer');
const traceId = '019a0000000070008000000000000001';
const { base, close } = await serve();
let bridge;
let driver;
try {
    bridge = spawnBridge(0);
    const port = await bridge.ready;
    const issue = bridgeIssue(port);
    driver = await Driver.launch({ headless: true, args: ['--window-size=1200,1000'] });
    await driver.boot(`${base}?agent=${port}`, { timeout: 60000 });
    await driver.waitFor(`window.__lit?.agent === 'live'`, { timeout: 60000 });
    await writeFile(source, JSON.stringify({ schema: 1, timeUnixMs: Date.now(), service: 'quick-synthetic', serviceVersion: 'fixture-1', name: 'capture.queue', traceId, durationMs: 1500, synthetic: true }) + '\n');
    const revision = (await run('git', ['rev-parse', 'HEAD'])).stdout.trim();
    const witnessBin = mimasBin();
    const args = ['run', '../../tools/witness.lina', '--', '--source', source, '--state', state, '--bridge', String(port), '--nina-revision', revision, '--witness', 'e2e', '--stale-ms', '120000'];
    const first = await run(witnessBin, args, { timeout: 60000 });
    assert.equal(JSON.parse(first.stdout).rule, 'latency-over-budget');
    const second = await run(witnessBin, args, { timeout: 60000 });
    assert.equal(second.stdout, '');
    await issue('goto', { page: 'witness-e2e' });
    const page = await issue('readpage', { page: 'witness-e2e', mode: 'full' });
    assert.equal(page.cards.filter((c) => c.props?.['witness.observation'] === '1').length, 1);
    assert.ok(page.cards.some((c) => c.text.includes(traceId) && c.text.includes('Synthetic: yes')));
    await driver.waitFor(`document.body.innerText.includes('latency-over-budget') && document.body.innerText.includes('quick-synthetic')`, { timeout: 60000 });
    const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
    await writeFile(join(scratch, 'witness.png'), Buffer.from(shot.data, 'base64'));
    await writeFile(source, JSON.stringify({ schema: 1, timeUnixMs: 1, service: 'quick-synthetic', name: 'heartbeat' }) + '\n');
    const stale = await run(witnessBin, args, { timeout: 60000 });
    assert.equal(JSON.parse(stale.stdout).rule, 'bridge-stale');
    const stalePage = await issue('readpage', { page: 'witness-e2e', mode: 'full' });
    assert.ok(stalePage.cards.some((c) => c.text.includes('Active rules: bridge-stale.')));
    const journal = (await readFile(join(state, 'interrupts.jsonl'), 'utf8')).trim().split('\n');
    assert.equal(journal.length, 2);
    console.log(JSON.stringify({ ok: true, page: 'witness-e2e', traceId, barks: journal.map((s) => JSON.parse(s).barks), screenshot: join(scratch, 'witness.png') }));
} catch (error) {
    console.error(JSON.stringify({ browserErrors: driver?.consoleErrors ?? [], scratch }));
    throw error;
} finally {
    if (driver) await driver.close().catch(() => {});
    bridge?.proc.kill();
    close();
    if (!process.env.WITNESS_KEEP_EVIDENCE) await rm(scratch, { recursive: true, force: true });
}
