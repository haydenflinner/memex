// What the atproto e2e scripts share (atproto_try.js,
// atproto_back_try.js): a keeper, a relay, a dev server at 127.0.0.1
// and the local atproto network named by ATP_NET, plus the steps that
// answer the PDS's own sign-in screens. Importing this module starts
// the servers. e2e/atproto_net.mjs says how to start the network.
import { readFileSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { Driver } from './drive.js';
import { serve, freePort } from './serve.js';
import { startRelay, startKeeper } from './relay.js';

const netFile = process.env.ATP_NET;
if (!netFile) {
    console.error('set ATP_NET to the JSON that e2e/atproto_net.mjs wrote');
    process.exit(2);
}
export const ATP = JSON.parse(readFileSync(netFile, 'utf8'));
const SHOTS = process.env.ATP_SHOTS ?? '';

/// The record key the bridge derives (src/atproto/core.ts `rkey`),
/// computed here on its own so the test does not trust the code it tests.
export function rkey(id) {
    const h = createHash('sha256').update(`lit/atproto/rkey/1\0${id}`).digest();
    const x = h.readBigUInt64BE(0);
    const v = ((1767225600000000n + ((x >> 10n) % (1n << 44n))) << 10n) | (x & 1023n);
    let s = '';
    for (let i = 0; i < 13; i++) s += '234567abcdefghijklmnopqrstuvwxyz'[Number((v >> BigInt(60 - 5 * i)) & 31n)];
    return s;
}

/// A record in an account's public repo, read with no credentials, as
/// any indexer reads it. Null when the PDS has none.
export async function publicRecord(did, collection, key) {
    const q = new URLSearchParams({ repo: did, collection, rkey: key });
    const r = await fetch(`${ATP.pds}/xrpc/com.atproto.repo.getRecord?${q}`);
    return r.ok ? (await r.json()).value : null;
}

export const relay = await startRelay();
const httpPort = await freePort();
export const keeper = await startKeeper(relay.url, { http: `127.0.0.1:${httpPort}` });
export const KEEPER_HTTP = `http://127.0.0.1:${httpPort}`;
// The dev server proxies the keeper's `/__mls/*` routes from here. A
// share adds the new member to the page's MLS group, which needs them.
process.env.LIT_DEV_KEEPER_HTTP = KEEPER_HTTP;
console.log(`[atp] relay ${relay.url} · keeper ${keeper.id.slice(0, 12)} · pds ${ATP.pds}`);
const served = await serve({ args: ['--host', '127.0.0.1'] });
// The OAuth development client must run at 127.0.0.1, never `localhost`.
export const BASE = served.base.replace('localhost', '127.0.0.1');
export const url = `${BASE}?relay=${encodeURIComponent(relay.url)}&library=${keeper.id}&home=`;
export const results = [];
export const ok = (name, cond, detail = '') => {
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    console.log(results.at(-1));
};
export const browsers = [];
export const launch = async (label) => {
    const b = await Driver.launch();
    browsers.push(b);
    b.label = label;
    return b;
};
export const net = (expr) => `__lit.network()${expr}`;
export const atp = (expr) => `__lit.atproto()${expr}`;
export const connected = (b) => b.waitFor(net('.connected'), { timeout: 120000, label: `${b.label} linked to the host` });
// A picture for a person debugging the run. It is never part of the
// test: a tab between two pages has nothing to capture.
export const shot = async (b, name) => {
    if (!SHOTS) return;
    try {
        const r = await b.send('Page.captureScreenshot', { format: 'png' });
        writeFileSync(`${SHOTS}/${name}.png`, Buffer.from(r.data, 'base64'));
    } catch {
        // no picture this time
    }
};
export const here = (b) => b.eval('location.href').catch(() => '');

/// Tie `b`'s person to `account`: start the sign-in in the app, answer
/// the PDS's own sign-in and consent screens, and wait for the app to
/// finish the tie on the way back.
export async function tie(b, account) {
    await b.eval(`localStorage.setItem('nina:atp:dev', ${JSON.stringify(JSON.stringify({ plc: ATP.plc, resolver: ATP.pds }))})`);
    // The call navigates the tab away, so its promise never settles here.
    await b.eval(`void ${atp(`.connect(${JSON.stringify(account.handle)})`)}.then((e) => (window.__atpErr = e))`);
    const pds = new URL(ATP.pds).origin;
    await b.holds(`location.origin === ${JSON.stringify(pds)} || window.__atpErr || null`, { timeout: 30000 });
    const err = await b.eval('window.__atpErr ?? null').catch(() => null);
    if (err) throw new Error(`${b.label}: sign-in did not start: ${err}`);
    await b.waitForEl('input[name=password]', { timeout: 30000 });
    await shot(b, `${b.label}-1-signin`);
    if (!(await b.eval(`document.querySelector('input[name=identifier]').value`))) {
        await b.clickEl('input[name=identifier]');
        await b.type(account.handle);
    }
    await b.clickEl('input[name=password]');
    await b.type(account.password);
    await b.clickEl('button[type=submit]');
    // The consent screen: its accept button has no stable name, so take
    // the submit button once the password field is gone.
    const consent = `(!document.querySelector('input[name=password]') && [...document.querySelectorAll('button')].find((x) => /authorize|accept|allow|approve/i.test(x.innerText))) || null`;
    for (let i = 0; i < 300; i++) {
        const at = await here(b);
        if (at && !at.startsWith(pds)) break;
        if (await b.eval(`!!(${consent})`).catch(() => false)) {
            await shot(b, `${b.label}-2-consent`);
            b.consentText ??= await b.eval('document.body.innerText');
            await b.clickQuery(consent).catch(() => {});
        }
        await new Promise((r) => setTimeout(r, 200));
    }
    if ((await here(b)).startsWith(pds)) throw new Error(`${b.label}: stuck on the PDS: ${(await b.eval('document.body.innerText')).slice(0, 400)}`);
    await b.waitForApp();
    await b.waitFor(`${atp('.link')}?.here === true || /^atproto connect:/.test(__lit.status)`, { timeout: 90000, label: `${b.label} finishes the tie` });
    const status = await b.eval('__lit.status');
    if (/^atproto connect:/.test(status)) throw new Error(`${b.label}: ${status}`);
}

export const keeperGet = async (path) => {
    const r = await fetch(`${KEEPER_HTTP}${path}`);
    return { status: r.status, body: await r.text() };
};
export const until = async (fn, pred, ms = 30000) => {
    const end = Date.now() + ms;
    let v;
    do {
        v = await fn();
        if (pred(v)) return v;
        await new Promise((r) => setTimeout(r, 300));
    } while (Date.now() < end);
    return v;
};
export const addProse = (b, text, y = 40) => b.eval(`(() => { const id = __lit.doc.addCard(40, ${y}, 500, 'prose', ${JSON.stringify(text)}); __lit.doc.dirty(); __lit.syncCards(); return id; })()`);
export const rosterOfOpen = async (b) => {
    const id = await b.eval('__lit.doc.id');
    await b.waitFor(`!!${net(`.rosterOf(${JSON.stringify(id)})`)}`, { timeout: 60000, label: `${b.label}: the page gets a roster` });
    return b.eval(net(`.rosterOf(${JSON.stringify(id)})`));
};


/// The end of a script: say what went wrong, stop everything, exit.
export async function finish(err) {
    if (err) {
        ok('suite ran to the end', false, err?.stack ?? String(err));
        for (const b of browsers) {
            try {
                await shot(b, `${b.label}-fail`);
                console.log(`[${b.label}] at ${await here(b)} · status: ${await b.eval('window.__lit?.status ?? "(not the app)"')}`);
                for (const l of (b.consoleErrors ?? []).slice(-8)) console.log(`[${b.label}] ! ${l}`);
                for (const l of (b.consoleAll ?? []).filter((x) => x.startsWith('[atproto]')).slice(-8)) console.log(`[${b.label}]   ${l}`);
            } catch (e2) {
                console.log(`[${b.label}] dump failed: ${e2}`);
            }
        }
        console.log('[keeper] ' + keeper.log().slice(-1500));
    }
    for (const b of browsers) await b.close().catch(() => {});
    await served.close();
    keeper.stop();
    relay.stop();
    const failed = results.filter((r) => r.startsWith('FAIL'));
    console.log(`\n${results.length - failed.length}/${results.length} passed`);
    process.exit(failed.length ? 1 : 0);
}
