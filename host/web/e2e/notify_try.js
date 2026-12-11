// r[verify cap.bearer] r[verify cap.attenuate]
// Web Push foundation end to end: the demo page posts a subscription to
// the keeper, the keeper's push-test command encrypts and POSTs it with
// VAPID to a loopback mock push service, the mock independently decrypts
// aes128gcm, and CDP delivers a push event to the real service worker.
// Headless Chrome cannot promise delivery through its real push service,
// so the network endpoint is intentionally local; exactly that split is
// documented in docs/devlog/notify-2026-11-30.md.
import crypto from 'node:crypto';
import { execFileSync, spawn } from 'node:child_process';
import http from 'node:http';
import { join } from 'node:path';
import { Driver } from './drive.js';
import { serve, freePort } from './serve.js';
import { startRelay, startKeeper, keeperBin } from './relay.js';

const b64e = (b) => Buffer.from(b).toString('base64url');
const b64d = (s) => Buffer.from(s, 'base64url');
const hkdf = (ikm, salt, info, len) => Buffer.from(crypto.hkdfSync('sha256', ikm, salt, info, len));

function decryptPush(body, recipientPrivate, auth) {
    const salt = body.subarray(0, 16);
    const idlen = body[20];
    const serverPub = body.subarray(21, 21 + idlen);
    const ecdh = crypto.createECDH('prime256v1');
    ecdh.setPrivateKey(recipientPrivate);
    const shared = ecdh.computeSecret(serverPub);
    const ikm = hkdf(shared, auth, Buffer.concat([Buffer.from('WebPush: info\0'), ecdh.getPublicKey(null, 'uncompressed'), serverPub]), 32);
    const cek = hkdf(ikm, salt, Buffer.from('Content-Encoding: aes128gcm\0'), 16);
    const nonce = hkdf(ikm, salt, Buffer.from('Content-Encoding: nonce\0'), 12);
    const encrypted = body.subarray(21 + idlen);
    const tag = encrypted.subarray(encrypted.length - 16);
    const ciphertext = encrypted.subarray(0, encrypted.length - 16);
    const dec = crypto.createDecipheriv('aes-128-gcm', cek, nonce);
    dec.setAuthTag(tag);
    const plain = Buffer.concat([dec.update(ciphertext), dec.final()]);
    if (plain[plain.length - 1] !== 2) throw new Error('missing final-record delimiter');
    return plain.subarray(0, plain.length - 1);
}

async function mockPushService() {
    const port = await freePort();
    const posts = [];
    const server = http.createServer((req, res) => {
        const chunks = [];
        req.on('data', (c) => chunks.push(c));
        req.on('end', () => {
            posts.push({ method: req.method, url: req.url, headers: req.headers, body: Buffer.concat(chunks) });
            res.writeHead(201, { 'content-type': 'application/json' });
            res.end('{}');
        });
    });
    await new Promise((res) => server.listen(port, '127.0.0.1', res));
    return { port, posts, close: () => server.close() };
}

// Minimal browser-target CDP connection. Driver is a page target;
// ServiceWorker.deliverPushMessage and Browser.grantPermissions live on
// the browser target.
async function browserCdp(pageWsUrl) {
    const port = new URL(pageWsUrl).port;
    const version = await fetch(`http://127.0.0.1:${port}/json/version`).then((r) => r.json());
    const ws = new WebSocket(version.webSocketDebuggerUrl);
    await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });
    let id = 0;
    const pending = new Map();
    const events = [];
    const waiters = new Map();
    ws.onmessage = (ev) => {
        const msg = JSON.parse(ev.data);
        if (msg.id && pending.has(msg.id)) {
            const { res, rej } = pending.get(msg.id);
            pending.delete(msg.id);
            msg.error ? rej(new Error(msg.error.message)) : res(msg.result);
            return;
        }
        if (msg.method) {
            events.push(msg);
            for (const w of waiters.get(msg.method) ?? []) w(msg);
        }
    };
    return {
        ws,
        events,
        send(method, params = {}) {
            const mid = ++id;
            ws.send(JSON.stringify({ id: mid, method, params }));
            return new Promise((res, rej) => pending.set(mid, { res, rej }));
        },
        waitEvent(method, timeout = 10000) {
            return new Promise((res, rej) => {
                const t = setTimeout(() => rej(new Error(`${method} never fired`)), timeout);
                const w = (m) => { clearTimeout(t); res(m); };
                waiters.set(method, [...(waiters.get(method) ?? []), w]);
            });
        },
        close: () => ws.close(),
    };
}

let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const mock = await mockPushService();
const relay = await startRelay();
const keeperHttpPort = await freePort();
const keeper = await startKeeper(relay.url, { name: 'notify-test', http: `127.0.0.1:${keeperHttpPort}` });
process.env.LIT_DEV_KEEPER_HTTP = `http://127.0.0.1:${keeperHttpPort}`;
const { base, close: closeVite } = await serve();
const d = await Driver.launch();
const browser = await browserCdp(d.ws.url);
const js = JSON.stringify;
try {
    // Make a real person and a real page on this keeper first. The
    // subscription token is minted by the browser keyring, not by a test
    // back door in the keeper.
    const appUrl = `${base}?relay=${relay.url}&library=${keeper.id}&home`;
    await d.boot(appUrl);
    await d.waitFor(`__lit.network().connected`, { timeout: 120000, label: 'linked to the host' });
    await d.eval(`__lit.network().create('notifyalice')`, true);
    const claimErr = await d.eval(`__lit.network().claim('notifyalice')`, true);
    if (claimErr) throw new Error(`claim notifyalice: ${claimErr}`);
    await d.openPage('notify-room');
    const localPage = await d.eval(`__lit.doc.id`);
    await d.waitFor(`!!__lit.network().rosterOf(${js(localPage)})`, { timeout: 60000, label: 'page roster' });
    const page = await d.eval(`__lit.network().rosterOf(${js(localPage)})`);
    const person = await d.eval(`__lit.network().person`);
    const cap = await d.eval(`(() => {
        const kr = __lit.network().hub.kr;
        const root = kr.cap_mint(JSON.stringify({ page: ${js(page)} }), JSON.stringify(['read', 'write']), Date.now());
        return kr.cap_attenuate(root, JSON.stringify([{ rights: ['read'] }, { exp: Date.now() + 10 * 60 * 1000 }]));
    })()`);
    // Wait until the roster op is inspectable in keeper state; subscribing
    // before that is correctly refused as an unknown issuer/page.
    const rosterDeadline = Date.now() + 30000;
    for (;;) {
        const rows = execFileSync('sqlite3', [join(keeper.dir, 'keeper.db'), `select count(distinct id) from rosters where id in ('${page}', '${person}');`], { encoding: 'utf8' }).trim();
        if (rows === '2') break;
        if (Date.now() > rosterDeadline) throw new Error('person/page rosters never reached keeper state');
        await new Promise((r) => setTimeout(r, 100));
    }

    await d.navigate(`${base}notify.html`);
    await d.waitFor(`!!document.querySelector('#sub')`, { timeout: 20000, label: 'notify demo loaded' });
    const pwa = JSON.parse(await d.eval(`(async () => {
        const link = document.querySelector('link[rel="manifest"]')?.href;
        const m = link ? await fetch(link).then((r) => r.json()) : null;
        const icon192 = m ? await fetch('/icon-192.png') : null;
        const icon512 = m ? await fetch('/icon-512.png') : null;
        return JSON.stringify({ link: !!link, display: m?.display, start: m?.start_url, icons: m?.icons?.length, i192: icon192?.status, i512: icon512?.status });
    })()`, true));
    check('manifest links and standalone metadata serve', pwa.link && pwa.display === 'standalone' && pwa.start === './' && pwa.icons >= 4, JSON.stringify(pwa));
    check('PWA icons serve', pwa.i192 === 200 && pwa.i512 === 200, JSON.stringify(pwa));

    await browser.send('Browser.grantPermissions', { origin: new URL(base).origin, permissions: ['notifications'] }).catch(() => {});
    await d.waitFor(`navigator.serviceWorker.controller !== null`, { timeout: 30000, label: 'service worker controls demo' });

    // A browser-shaped PushSubscription whose endpoint is the loopback mock.
    // The demo's unmodified subscribe click path posts its `.toJSON()` to the
    // keeper; only browser push-service enrollment is replaced.
    const recipient = crypto.createECDH('prime256v1');
    recipient.generateKeys();
    const recipientPub = recipient.getPublicKey(null, 'uncompressed');
    const recipientPriv = recipient.getPrivateKey();
    const auth = crypto.randomBytes(16);
    const endpoint = `http://127.0.0.1:${mock.port}/push/test-subscription`;
    await d.eval(`(() => {
        const sub = {
            endpoint: ${JSON.stringify(endpoint)},
            keys: { p256dh: ${JSON.stringify(b64e(recipientPub))}, auth: ${JSON.stringify(b64e(auth))} },
            toJSON() { return { endpoint: this.endpoint, keys: this.keys }; },
            async unsubscribe() { return true; },
        };
        Object.defineProperty(PushManager.prototype, 'subscribe', { value: async function () { return sub; }, configurable: true });
    })()`);
    await d.eval(`(() => {
        document.querySelector('#page').value = ${js(page)};
        document.querySelector('#cap').value = ${js(cap)};
        document.querySelector('#sub').click();
    })()`);
    const subscribed = await d.holds(`window.__pushLog?.some((l) => l.startsWith('subscribed '))`, { timeout: 15000 });
    check(
        'demo posted its subscription through the keeper endpoint',
        subscribed,
        JSON.stringify(await d.eval('window.__pushLog ?? []')),
    );
    if (!subscribed) throw new Error('subscription was not accepted');

    const vapid = JSON.parse(await d.eval(`fetch('/__push/vapid').then(async (r) => JSON.stringify(await r.json()))`, true));
    check('keeper exposes its generated VAPID public key', vapid.ok === true && typeof vapid.publicKey === 'string' && vapid.publicKey.length > 80, JSON.stringify(vapid));

    // Not spawnSync: the mock push service lives in this same Node
    // process, so a synchronous child would freeze the very event loop
    // that must answer the keeper.
    const trig = await new Promise((res) => {
        const p = spawn(keeperBin, ['push-test', '--dir', keeper.dir, '--page', page]);
        let stdout = '', stderr = '';
        p.stdout.on('data', (d) => (stdout += d));
        p.stderr.on('data', (d) => (stderr += d));
        p.on('close', (status) => res({ status, stdout, stderr }));
        setTimeout(() => p.kill('SIGKILL'), 30000).unref();
    });
    check('keeper push-test exits cleanly', trig.status === 0, `${trig.stderr}\n${trig.stdout}`);
    let report = null;
    try { report = JSON.parse(trig.stdout); } catch {}
    check('keeper reports one accepted push', report?.sent === 1 && report?.total === 1, trig.stdout);

    const post = mock.posts.at(-1);
    check('mock push service received the POST', !!post && post.method === 'POST', JSON.stringify(mock.posts.length));
    if (post) {
        const authz = post.headers.authorization ?? '';
        check('POST carries VAPID auth and aes128gcm coding', authz.startsWith('vapid t=') && authz.includes(`, k=${vapid.publicKey}`) && post.headers['content-encoding'] === 'aes128gcm' && post.headers.ttl === '300', JSON.stringify(post.headers));
        let payload = null;
        try { payload = JSON.parse(decryptPush(post.body, recipientPriv, auth).toString('utf8')); } catch (e) { payload = { error: e.message }; }
        check('mock independently decrypts the exact notification payload', payload?.title === 'Nina test notification' && payload?.page === page, JSON.stringify(payload));
    }

    // Real service-worker delivery, without depending on a browser vendor's
    // push service: the same CDP mechanism as DevTools' Application panel.
    // ServiceWorker is a page-target domain, unlike Browser.grantPermissions.
    const regEvent = d.waitEvent('ServiceWorker.workerRegistrationUpdated', { timeout: 5000 }).catch(() => null);
    await d.send('ServiceWorker.enable');
    const ev = await regEvent;
    const regs = ev?.params?.registrations ?? [];
    const reg = regs.find((r) => r.scopeURL?.startsWith(new URL(base).origin));
    check('browser reports the root service worker registration', !!reg?.registrationId, JSON.stringify(regs));
    if (reg?.registrationId) {
        const data = JSON.stringify({ title: 'CDP push', body: 'reached the worker', url: '/notify.html', page });
        await d.send('ServiceWorker.deliverPushMessage', { origin: new URL(base).origin, registrationId: reg.registrationId, data });
        const got = await d.holds(`window.__pushEvents?.some((p) => p.title === 'CDP push')`, { timeout: 10000 });
        check('push event reached the service worker handler', got, JSON.stringify(await d.eval('window.__pushEvents ?? []')));
    }
} catch (e) {
    console.log(`  FAIL exception — ${e.message}`);
    ok = false;
}
await d.close().catch(() => {});
browser.close();
closeVite();
keeper.stop();
relay.stop();
mock.close();
console.log(ok ? 'all checks passed' : 'FAILURES');
process.exit(ok ? 0 : 1);
