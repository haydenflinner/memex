// Our own discovery server, end to end (docs/network.md "Relays and
// discovery"): a real keeper, a dev relay, a local iroh-dns-server (the
// binary nina.family runs), real browsers, and number 0's servers
// blocked.
//
//   The keeper publishes its address record to the local server.
//   Each browser knows the keeper only by its bare id (no ticket), so
//   its dial must resolve the id there, and it links.
//   Each browser publishes its own record there too.
//   No browser request goes to an n0 host. The browsers cannot reach
//   one anyway: `--host-resolver-rules` points every n0 name at
//   127.0.0.1 and `Network.setBlockedURLs` refuses them, so a path that
//   still needs n0 fails here instead of passing quietly.
//
//     node e2e/discovery_try.js
//
// Needs the keeper debug build (cd host && cargo build -p literate-keeper),
// the iroh-dns-server debug build (cd deps/iroh && cargo build --bin
// iroh-dns-server; relay.js builds it when missing) and a current net
// wasm package (npm run wasm:net).
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper, z32 } from './relay.js';

const N0 = /(^|\.)iroh\.link$|(^|\.)n0\.computer$/i;
const relay = await startRelay();
const disc = relay.discovery;
const keeper = await startKeeper(relay.url, { discovery: disc.url });
console.log(`[disc] relay ${relay.url} · discovery ${disc.url} · keeper ${keeper.id.slice(0, 12)}`);
const { base: BASE, close: closeVite } = await serve();
// A bare `library` id and no ticket: the dial has to resolve it.
const url = `${BASE}?relay=${relay.url}&discovery=${disc.url}&library=${keeper.id}&home`;
const results = [];
const ok = (name, cond, detail = '') => {
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    console.log(results.at(-1));
};
const until = async (fn, ms, label) => {
    const t0 = Date.now();
    for (;;) {
        const v = await fn().catch(() => null);
        if (v) return v;
        if (Date.now() - t0 > ms) throw new Error(`timed out after ${ms} ms: ${label}`);
        await new Promise((r) => setTimeout(r, 250));
    }
};
const hostOf = (u) => {
    try {
        return new URL(u).hostname;
    } catch {
        return '';
    }
};

const browsers = [];
const launch = async (label) => {
    const b = await Driver.launch({
        args: ['--host-resolver-rules=MAP *.iroh.link 127.0.0.1, MAP iroh.link 127.0.0.1, MAP *.n0.computer 127.0.0.1, MAP n0.computer 127.0.0.1'],
    });
    browsers.push(b);
    b.label = label;
    b.requests = [];
    b.taps.push((msg) => {
        if (msg.method === 'Network.requestWillBeSent') b.requests.push({ method: msg.params.request.method, url: msg.params.request.url });
        if (msg.method === 'Network.webSocketCreated') b.requests.push({ method: 'WS', url: msg.params.url });
    });
    await b.send('Network.enable');
    await b.send('Network.setBlockedURLs', { urls: ['*iroh.link*', '*n0.computer*'] });
    return b;
};
const net = (expr) => `__lit.network()${expr}`;

// r[verify net.paths.browser]
// r[verify net.discovery.config]
// r[verify net.paths.discovery]
try {
    const rec = await until(() => disc.record(keeper.id), 30000, 'the keeper publishes to the local discovery server');
    ok("the keeper's record is on our discovery server", rec.length > 64, `${rec.length} bytes`);

    const A = await launch('A');
    const B = await launch('B');
    for (const b of [A, B]) await b.boot(url);
    for (const b of [A, B]) await b.waitFor(net('.connected'), { timeout: 120000, label: `${b.label} linked to the host` });
    ok('two browsers link to the keeper by its bare id', true);

    const keeperPath = `${disc.url}/${z32(keeper.id)}`;
    for (const b of [A, B]) {
        const resolved = b.requests.some((r) => r.method === 'GET' && r.url === keeperPath);
        ok(`${b.label} resolved the keeper's id on our discovery server`, resolved,
            b.requests.filter((r) => r.url.includes('/pkarr/')).map((r) => `${r.method} ${r.url}`).join(', ') || 'no pkarr request');
        const device = await b.eval(net('.device'));
        const mine = await until(() => disc.record(device), 30000, `${b.label} publishes its own record`).catch(() => null);
        const put = b.requests.some((r) => r.method === 'PUT' && r.url === `${disc.url}/${z32(device)}`);
        ok(`${b.label} published its record to our discovery server`, !!mine && put, `record ${!!mine}, PUT seen ${put}`);
    }

    // C overrides only the relay. The origin's library.json still names
    // nina.family's discovery server (e2e/serve.js keeps the deployed
    // relay+discovery pair), but a local relay's address must not be
    // published there: C gets no discovery server at all, so it makes
    // no pkarr request and cannot resolve the bare id.
    const C = await launch('C');
    await C.boot(`${BASE}?relay=${relay.url}&library=${keeper.id}&home`);
    await new Promise((r) => setTimeout(r, 15000));
    const cPkarr = C.requests.filter((r) => r.url.includes('/pkarr'));
    ok('a ?relay override without ?discovery publishes and resolves nowhere', cPkarr.length === 0,
        cPkarr.map((r) => `${r.method} ${r.url}`).join(', '));
    ok('so C cannot dial the bare id', !(await C.eval(net('.connected'))));

    // Keep the links up a while: a republish or a relay re-check would
    // show up here too.
    await new Promise((r) => setTimeout(r, 5000));
    for (const b of [A, B, C]) {
        const n0 = b.requests.filter((r) => N0.test(hostOf(r.url)));
        ok(`${b.label} sent no request to number 0`, n0.length === 0, n0.map((r) => `${r.method} ${r.url}`).join(', '));
        const hosts = [...new Set(b.requests.map((r) => hostOf(r.url)).filter(Boolean))];
        console.log(`[${b.label}] hosts contacted: ${hosts.join(', ')}`);
        ok(`${b.label} contacted only this machine`, hosts.every((h) => h === 'localhost' || h === '127.0.0.1'), hosts.join(', '));
    }
} catch (e) {
    ok('suite ran to the end', false, e?.stack ?? String(e));
    for (const b of browsers) {
        for (const r of b.requests.slice(-20)) console.log(`[${b.label}]   ${r.method} ${r.url}`);
        for (const l of (b.consoleAll ?? []).slice(-20)) console.log(`[${b.label}]   ${l}`);
        for (const l of (b.consoleErrors ?? []).slice(-6)) console.log(`[${b.label}] ! ${l}`);
    }
    console.log('[keeper] ' + keeper.log().slice(-2000));
} finally {
    for (const b of browsers) await b.close().catch(() => {});
    await closeVite();
    keeper.stop();
    relay.stop();
}
const failed = results.filter((r) => r.startsWith('FAIL'));
console.log(`\n${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);
