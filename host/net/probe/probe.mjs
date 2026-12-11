/**
 * rtc-probe driver: serve host/net statically, launch two headless
 * Chromes on the probe page, and print both sides' full [rtc]/ICE log
 * plus final pathInfo.
 *
 * Usage:
 *   node probe.mjs                    # local: iroh-relay --dev on :3340
 *   RELAY='https://nina.family/?token=…' node probe.mjs
 *   PEER=<id|ticket> node probe.mjs   # one browser dials a fixed peer
 *                                      #   (e.g. the keeper's id)
 */
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import { Driver } from '../../web/e2e/drive.js';

const HERE = dirname(fileURLToPath(import.meta.url));
const NETDIR = join(HERE, '..');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const RELAY = process.env.RELAY ?? 'http://localhost:3340';
const PEER = process.env.PEER ?? '';
const PORT = 8321;
const ICE = 'ice=1&';
const CHROME_ARGS = [
    // Real-IP candidates in headless (mDNS obfuscation off), same flag
    // the room e2e suite needs.
    '--force-webrtc-ip-handling-policy=default',
];

const procs = [];
function bg(name, cmd, args, cwd) {
    const p = spawn(cmd, args, { cwd, stdio: ['ignore', 'pipe', 'pipe'] });
    let out = '';
    p.stdout.on('data', (d) => (out += d));
    p.stderr.on('data', (d) => (out += d));
    procs.push(p);
    p.on('exit', (c) => console.log(`[${name}] exited ${c}\n${out.slice(-2000)}`));
    return p;
}

async function dump(d, label) {
    const lines = await d.eval('window.__probe ? __probe.lines : ["__probe missing — page failed to boot"]').catch((e) => [`eval err: ${e}`]);
    console.log(`\n===== ${label} page log =====`);
    for (const l of lines ?? []) console.log(`  ${l}`);
    if (d.consoleAll?.length) {
        console.log(`===== ${label} [rtc]/[wld] console =====`);
        for (const l of d.consoleAll) console.log(`  ${l}`);
    }
    if (d.consoleErrors?.length) {
        console.log(`===== ${label} console ERRORS =====`);
        for (const l of d.consoleErrors.slice(0, 15)) console.log(`  ${l}`);
    }
}

let relay = null, server = null, A = null, B = null;
try {
    // Prefer an already-running server (serve.mjs owns :8321 in the
    // long-lived cross-machine setup); spawn python only if absent.
    const up = await fetch(`http://127.0.0.1:${PORT}/probe/index.html`)
        .then((r) => r.ok)
        .catch(() => false);
    if (!up) {
        server = bg('http', 'python3', ['-m', 'http.server', String(PORT), '--bind', '127.0.0.1'], NETDIR);
        await sleep(700);
    }
    const page = `http://127.0.0.1:${PORT}/probe/index.html`;
    if (RELAY.includes('localhost')) {
        relay = bg('relay', join(NETDIR, '../../deps/iroh/target/debug/iroh-relay'), ['--dev'], NETDIR);
        await sleep(1200);
    }

    const url = (role, extra = '') => `${page}?relay=${encodeURIComponent(RELAY)}&${ICE}role=${role}${extra}`;

    if (PEER) {
        // Single browser dials a fixed peer (keeper id or a ticket).
        A = await Driver.launch({ headless: true, args: CHROME_ARGS });
        await A.navigate(url('join', `&peer=${encodeURIComponent(PEER)}`));
        await A.waitFor('window.__probe && __probe.ticket', { timeout: 60000, label: 'probe boot' });
        await sleep(25000);
    } else {
        A = await Driver.launch({ headless: true, args: CHROME_ARGS });
        await A.navigate(url('host'));
        const ticket = await A.waitFor('window.__probe && __probe.ticket', { timeout: 60000, label: 'host ticket' });
        console.log(`host ticket: ${ticket}`);

        B = await Driver.launch({ headless: true, args: CHROME_ARGS });
        await B.navigate(url('join', `&peer=${encodeURIComponent(ticket)}`));
        await B.waitFor('window.__probe && __probe.ticket', { timeout: 60000, label: 'joiner ticket' });
        await sleep(25000);
    }
} finally {
    if (A) await dump(A, 'A(host)');
    if (B) await dump(B, 'B(join)');
    if (A) await A.close();
    if (B) await B.close();
    for (const p of procs) p.kill('SIGKILL');
}
