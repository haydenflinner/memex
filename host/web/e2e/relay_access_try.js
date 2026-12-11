// The relay tells the keeper each client's address (go-live decision 1).
//
// A local relay runs with `[access] http` pointed at a keeper's
// `/__relay/access` and with `[limits.addr]`. Two fake Caddy proxies sit
// in front of it, each adding its own `X-Forwarded-For`, so the relay
// sees two client addresses on loopback, as it does behind the real
// Caddy. Thin bodies join through the proxies. The run proves:
//   - a person made through the relay arrives with the client's address
//     as its source (`keeper admin signups`), not the relay's;
//   - the relay caps live connections per address;
//   - a banned person's device is refused at the relay.
// A manual suite: it starts its own relay, keeper and thins, so it does
// not run under run.js. Needs deps/iroh/target/debug/iroh-relay and
// host/target/debug/{literate-keeper,literate-thin}.
//
//   node e2e/relay_access_try.js
//
// r[verify keeper.relay.access] r[verify relay.addr.limits] r[verify keeper.newperson.source]
import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { createServer, connect } from 'node:net';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { freePort } from './serve.js';
import { startRelay, startKeeper, keeperBin } from './relay.js';
import { bridgeHeaders } from '../../../tools/bridge-auth.mjs';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
const root = join(web, '../..');
const thinBin = join(root, 'host/target/debug/literate-thin');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const scratch = mkdtempSync(join(tmpdir(), 'relay-access-'));
const procs = [];
const servers = [];

let failed = 0;
const check = (ok, what, detail = '') => {
    console.log(`${ok ? 'PASS' : 'FAIL'} ${what}${detail ? ` — ${detail}` : ''}`);
    if (!ok) failed++;
};

async function until(fn, ms, label) {
    const t0 = Date.now();
    for (;;) {
        const v = await fn().catch(() => null);
        if (v) return v;
        if (Date.now() - t0 > ms) throw new Error(`timed out after ${ms} ms: ${label}`);
        await sleep(300);
    }
}

/** A stand-in for Caddy: a TCP proxy to the relay that adds
 *  `X-Forwarded-For: <ip>` after the request line, as Caddy does. */
function fakeCaddy(relayPort, ip) {
    return new Promise((res) => {
        const srv = createServer((c) => {
            const up = connect(relayPort, '127.0.0.1');
            const kill = () => (c.destroy(), up.destroy());
            c.on('error', kill);
            up.on('error', kill);
            let buf = Buffer.alloc(0);
            const onData = (d) => {
                buf = Buffer.concat([buf, d]);
                const i = buf.indexOf('\r\n');
                if (i < 0) return;
                c.off('data', onData);
                up.write(Buffer.concat([buf.subarray(0, i + 2), Buffer.from(`X-Forwarded-For: ${ip}\r\n`), buf.subarray(i + 2)]));
                c.pipe(up);
            };
            c.on('data', onData);
            up.pipe(c);
        });
        servers.push(srv);
        srv.listen(0, '127.0.0.1', () => res({ port: srv.address().port, url: `http://127.0.0.1:${srv.address().port}` }));
    });
}

/** One thin body dialing the keeper through `relayUrl` only (no ticket,
 *  so its first path to the keeper is the relay). */
async function thin(name, keeper, relayUrl, { wait = true } = {}) {
    const port = await freePort();
    const p = spawn(thinBin, ['--host', keeper.id, '--relay', relayUrl,
        '--state', join(scratch, `${name}.json`), '--port', String(port), '--name', name], {
        stdio: ['ignore', 'pipe', 'pipe'],
    });
    p.out = '';
    p.stdout.on('data', (d) => (p.out += d));
    p.stderr.on('data', (d) => (p.out += d));
    procs.push(p);
    const issue = async (op, args = {}) => {
        const r = await fetch(`http://127.0.0.1:${port}/agent/issue`, {
            method: 'POST',
            headers: bridgeHeaders(port),
            body: JSON.stringify({ op, args }),
            signal: AbortSignal.timeout(60000),
        });
        return r.json();
    };
    if (wait) await until(async () => (await issue('status')).result?.link === true, 90000, `${name} links`);
    return { name, port, proc: p, issue };
}

/** `keeper admin` against the running keeper's socket. */
function admin(dir, args) {
    const r = spawnSync(keeperBin, ['admin', '--dir', dir, '--by', 'e2e', '--why', 'relay access run', ...args], { encoding: 'utf8' });
    try {
        return JSON.parse(r.stdout);
    } catch {
        return { ok: false, error: r.stderr || r.stdout };
    }
}

let relay, keeper;
// The admin socket path must fit in about 100 bytes; macOS's temp dir
// is too deep for that.
const kdir = mkdtempSync('/tmp/lra-');
try {
    const keeperHttp = await freePort();
    relay = await startRelay({
        config: [
            '[access.http]',
            `url = "http://127.0.0.1:${keeperHttp}/__relay/access"`,
            'fail_open = true',
            '[limits.addr]',
            'max_conns = 2',
            'conns_per_minute = 600',
            'conns_burst = 600',
            '',
        ].join('\n'),
        env: { RUST_LOG: 'iroh_relay=info' },
    });
    keeper = await startKeeper(relay.url, { name: 'relay-access', dir: kdir, http: `127.0.0.1:${keeperHttp}` });
    check(true, 'a keeper links through a relay that asks it about each client');

    const proxyA = await fakeCaddy(relay.port, '203.0.113.7');
    const proxyB = await fakeCaddy(relay.port, '198.51.100.9');
    const a1 = await thin('a1', keeper, proxyA.url);
    const b1 = await thin('b1', keeper, proxyB.url);
    for (const b of [a1, b1]) {
        const r = await b.issue('self', { op: 'become', name: b.name });
        check(r.ok, `${b.name} becomes a person`, JSON.stringify(r).slice(0, 160));
    }

    // ── each person arrives with its client's address ───────────────
    const ups = await until(async () => {
        const s = admin(kdir, ['signups', '--limit', '20']);
        const src = s.by_source ?? {};
        return src['ip:203.0.113.7'] && src['ip:198.51.100.9'] ? s : null;
    }, 20000, 'both sources in signups').catch((e) => ({ error: String(e), last: admin(kdir, ['signups']) }));
    check(!!ups.persons, 'signups name each client address, not the relay', JSON.stringify(ups.by_source ?? ups).slice(0, 200));
    const bPerson = (ups.persons ?? []).find((p) => p.source === 'ip:198.51.100.9')?.id;

    // ── the relay caps live connections per address ─────────────────
    await thin('a2', keeper, proxyA.url);
    check(true, 'a second body from one address links (max_conns = 2)');
    await thin('a3', keeper, proxyA.url, { wait: false });
    const capped = await until(async () => /relay access denied: too many live connections/.test(relay.log()), 30000, 'the relay refuses a third live connection')
        .then(() => true, () => false);
    check(capped, 'a third live connection from one address is refused at the relay');
    const other = await thin('b2', keeper, proxyB.url).then(() => true, () => false);
    check(other, 'another address still links while the first is full');

    // ── a banned person's device is refused at the relay ────────────
    const ban = admin(kdir, ['ban', bPerson ?? '']);
    check(ban.ok === true, 'keeper admin bans b1', JSON.stringify(ban).slice(0, 160));
    b1.proc.kill('SIGKILL');
    await sleep(500);
    await thin('b1', keeper, proxyB.url, { wait: false });
    const denied = await until(async () => {
        const p = admin(kdir, ['person', bPerson]);
        return (p.hits?.['relay-denied'] ?? 0) >= 1 ? p : null;
    }, 30000, 'the relay asks about the banned device').then(() => true, () => false);
    check(denied, "the banned person's device is refused at the relay");
} catch (e) {
    check(false, 'run', String(e?.stack ?? e));
    if (relay) console.log('--- relay log tail\n' + relay.log().slice(-3000));
    if (keeper) console.log('--- keeper log tail\n' + keeper.log().slice(-3000));
} finally {
    for (const p of procs) p.kill('SIGKILL');
    for (const s of servers) s.close();
    keeper?.stop();
    relay?.stop();
    rmSync(kdir, { recursive: true, force: true });
    rmSync(scratch, { recursive: true, force: true });
}
console.log(failed ? `\n${failed} check(s) failed` : '\nall checks passed');
process.exit(failed ? 1 : 0);
