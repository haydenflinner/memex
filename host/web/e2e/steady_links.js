// 📡/steady-links acceptance 1–3, on a scratch devnet that never touches
// the live .devnet. A manual suite: it starts its own relay, keeper,
// vite and thin, so it does not run under run.js.
//
//   node e2e/steady_links.js
//
// 1. LIT_DEV_PUBLIC names an address this box does not own: devnet warns,
//    advertises localhost, and a thin body links.
// 2. A second `npm run dev` on the same state dir names the first and exits
//    0; a second keeper on the same keeper dir refuses and names the holder.
// 3. Kill the keeper: within 90 s the thin's health says `link: down` with a
//    reason. Start the keeper again: the same thin says `up`, with no restart.
//
// Prints one PASS or FAIL line per check; exits 1 on any FAIL.
import { spawn } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { freePort } from './serve.js';
import { keeperBin } from './relay.js';
import { bridgeHeaders } from '../../../tools/bridge-auth.mjs';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
const root = join(web, '../..');
const thinBin = join(root, 'host/target/debug/literate-thin');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
// An address from TEST-NET-3 (RFC 5737): no box owns it, a connect hangs.
const UNOWNED = '203.0.113.77';

let failed = 0;
const check = (ok, what, detail = '') => {
    console.log(`${ok ? 'PASS' : 'FAIL'} ${what}${detail ? ` — ${detail}` : ''}`);
    if (!ok) failed++;
};

const scratch = mkdtempSync(join(tmpdir(), 'steady-links-'));
const devDir = join(scratch, 'devnet');
mkdirSync(devDir, { recursive: true });
// A seeded marker skips the welcome seed (a headless publish this suite
// does not need).
writeFileSync(join(devDir, '.seeded'), 'steady_links\n');
const procs = [];

/** Start `npm run dev` (devnet.lina) on the scratch dir; collect output. */
const mimasBin =
    [join(root, 'tools/mimas'), join(root, 'host/target/debug/mimas'), join(root, 'mimas/target/debug/mimas')].find(
        (p) => existsSync(p),
    ) ?? 'mimas';
function devnet(port) {
    const p = spawn(mimasBin, ['run', join(web, 'scripts/devnet.lina'), '--', '--port', String(port), '--strictPort'], {
        cwd: web,
        env: { ...process.env, LIT_DEVNET_DIR: devDir, LIT_DEV_PUBLIC: UNOWNED },
        stdio: ['ignore', 'pipe', 'pipe'],
    });
    p.out = '';
    p.stdout.on('data', (d) => (p.out += d));
    p.stderr.on('data', (d) => (p.out += d));
    p.done = new Promise((res) => p.once('exit', (code) => res(code)));
    procs.push(p);
    return p;
}

async function until(fn, ms, label) {
    const t0 = Date.now();
    for (;;) {
        const v = await fn();
        if (v) return v;
        if (Date.now() - t0 > ms) throw new Error(`timed out after ${ms} ms: ${label}`);
        await sleep(500);
    }
}

const health = async (port) => {
    try {
        return await (await fetch(`http://127.0.0.1:${port}/agent/health`, { signal: AbortSignal.timeout(3000) })).json();
    } catch {
        return null;
    }
};

try {
    // ── 1. an unowned public address falls back to localhost ──────────
    // r[verify devnet.dial]
    // r[verify keeper.ticket.advertise]
    const vitePort = await freePort();
    const first = devnet(vitePort);
    const holderFile = join(devDir, 'devnet.holder.json');
    await until(() => existsSync(holderFile) || first.exitCode !== null, 180000, 'devnet holder record');
    check(first.exitCode === null, '1 devnet starts with an unowned LIT_DEV_PUBLIC', first.exitCode === null ? '' : first.out.slice(-600));
    const holder = JSON.parse(readFileSync(holderFile, 'utf8'));
    check(/does not answer/.test(first.out) && /Advertising localhost/.test(first.out), '1 devnet warns that the public address is unreachable');
    check(holder.advertised === holder.relay && holder.relay.startsWith('http://localhost:'), '1 devnet advertises localhost', `advertised ${holder.advertised}`);

    const thinPort = await freePort();
    const thin = spawn(thinBin, ['--host', holder.keeper, '--relay', holder.advertised, '--state', join(scratch, 'thin.json'), '--port', String(thinPort), '--name', 'steady'], {
        stdio: ['ignore', 'pipe', 'pipe'],
    });
    thin.out = '';
    thin.stderr.on('data', (d) => (thin.out += d));
    procs.push(thin);
    const up = await until(async () => {
        const h = await health(thinPort);
        return h?.connected && h.link !== 'down' ? h : null;
    }, 90000, 'thin links');
    check(true, '1 a thin body links through the advertised relay', `link ${up.link}`);

    // ── 2. one devnet per worktree, one keeper per dir ────────────────
    // r[verify devnet.one]
    const second = devnet(await freePort());
    const code = await Promise.race([second.done, sleep(30000).then(() => 'hung')]);
    check(code === 0 && second.out.includes('already running') && second.out.includes(String(holder.pid)), '2 a second npm run dev names the first and exits 0', `exit ${code}: ${second.out.trim().split('\n').pop()}`);
    // r[verify keeper.dir.lock]
    const keeperDir = join(devDir, 'keeper');
    const lockPid = readFileSync(join(keeperDir, 'keeper.lock'), 'utf8').trim();
    const dup = spawn(keeperBin, ['--dir', keeperDir, '--relay', holder.relay, '--name', 'dup'], { stdio: ['ignore', 'pipe', 'pipe'] });
    let dupOut = '';
    dup.stdout.on('data', (d) => (dupOut += d));
    dup.stderr.on('data', (d) => (dupOut += d));
    const dupCode = await Promise.race([new Promise((r) => dup.once('exit', r)), sleep(15000).then(() => 'hung')]);
    if (dupCode === 'hung') dup.kill('SIGKILL');
    check(dupCode === 3 && dupOut.includes(`keeper pid ${lockPid}`), '2 a second keeper on the same dir refuses and names the holder', `exit ${dupCode}`);

    // ── 3. a killed keeper reads as down, a restarted one as up ───────
    // r[verify link.health.report]
    // A killed keeper drops through QUIC itself (~35 s), before the 60 s
    // silence watchdog. `link.silence` needs a keeper whose conn stays up
    // while it sends nothing; this suite does not stage one.
    process.kill(Number(lockPid), 'SIGKILL');
    const t0 = Date.now();
    const down = await until(async () => {
        const h = await health(thinPort);
        return h && h.link === 'down' ? h : null;
    }, 90000, 'thin health says down').catch(() => null);
    check(!!down && !!down.down_reason, '3 within 90 s the thin says link: down with a reason', down ? `${Math.round((Date.now() - t0) / 1000)} s, reason "${down.down_reason}"` : 'never went down');

    // r[verify link.refuse]
    const r = await (await fetch(`http://127.0.0.1:${thinPort}/agent/issue`, { method: 'POST', headers: bridgeHeaders(thinPort), body: JSON.stringify({ op: 'note', args: { to: '@nobody', text: 'x' } }) })).json();
    check(!r.ok && /link down/.test(r.error ?? ''), '3 an op that needs the keeper refuses at once while down', r.error ?? JSON.stringify(r).slice(0, 120));

    const again = spawn(keeperBin, ['--dir', keeperDir, '--relay', holder.relay, '--name', 'dev keeper'], { stdio: ['ignore', 'ignore', 'ignore'] });
    procs.push(again);
    const back = await until(async () => {
        const h = await health(thinPort);
        return h && h.link !== 'down' && h.connected ? h : null;
    }, 90000, 'thin health says up again').catch(() => null);
    check(!!back && thin.exitCode === null, '3 after a keeper restart the same thin says up, no body restart', back ? `link ${back.link}, last drop "${back.down_reason}"` : 'never came back');
} catch (e) {
    check(false, 'suite', e.message);
} finally {
    for (const p of procs) {
        try {
            p.kill('SIGTERM');
        } catch {}
    }
    await sleep(1500);
    for (const p of procs) {
        try {
            p.kill('SIGKILL');
        } catch {}
    }
    // devnet's keeper and relay die with it (SIGTERM routes through vite).
    rmSync(scratch, { recursive: true, force: true });
}
console.log(failed ? `steady_links: ${failed} FAIL` : 'steady_links: all PASS');
process.exit(failed ? 1 : 0);
