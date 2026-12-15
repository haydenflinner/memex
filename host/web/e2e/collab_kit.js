// Shared setup for the collab_* suites: a dev relay, a keeper that
// keeps its state in a directory of ours (so it can stop and come back
// under the same id), vite, and 2-4 browsers that are persons on one
// shared page.
//
//   const net = await startCollab();
//   const [A, B, C] = await net.people(['alice', 'bob', 'carol']);
//   await net.share(A, [B, C], 'cs-room');      // all on the page, live
//   await converged([A, B, C], 'label');        // same cards everywhere
//   await net.restartKeeper();                  // same id, same state
//   await net.stop();
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';

const js = JSON.stringify;
export const N = (expr) => `__lit.network()${expr}`;

/// Runs in each page before the app: it keeps every WebSocket and
/// RTCPeerConnection the page opens, so that a cut can close them.
/// CDP's offline mode stops new connections but leaves an open socket
/// working, and the relay link is one: without this a "cut" person
/// still sent and received every edit.
const TRACK_LINKS = `(() => {
    const live = new Set();
    const keep = (Base) => class extends Base {
        constructor(...a) { super(...a); live.add(this); }
    };
    if (window.WebSocket) window.WebSocket = keep(window.WebSocket);
    if (window.RTCPeerConnection) window.RTCPeerConnection = keep(window.RTCPeerConnection);
    // vite's own socket stays: its reconnect reloads the page
    const app = (s) => !(s instanceof WebSocket && new URL(s.url).host === location.host);
    window.__collabOpen = () => [...live].filter((s) => app(s) && (s instanceof WebSocket ? s.readyState === 1 : s.connectionState === 'connected')).length;
    window.__collabCut = () => {
        let n = 0;
        for (const s of live) {
            if (!app(s)) continue;
            if (s instanceof WebSocket ? s.readyState <= 1 : s.connectionState !== 'closed') n++;
            try { s.close(); } catch {}
            live.delete(s);
        }
        return n;
    };
})()`;

/// Cut `d` off the network for real, or bring it back: CDP offline mode
/// for the tab and its worker, and every open link of the page closed.
/// Returns how many links were open when the cut began: offline mode
/// can end a link before the close below sees it.
export async function cut(d, off) {
    if (!off) {
        await d.setOffline(false);
        return 0;
    }
    const open = await d.eval('window.__collabOpen ? window.__collabOpen() : -1');
    await d.setOffline(true);
    const closed = await d.eval('window.__collabCut ? window.__collabCut() : -1');
    return Math.max(open, closed);
}

export async function startCollab({ keeperEnv = {} } = {}) {
    const relay = await startRelay();
    const keeperDir = mkdtempSync(join(tmpdir(), 'lit-keeper-collab-'));
    let keeper = null;
    let served = null;
    try {
        keeper = await startKeeper(relay.url, { dir: keeperDir, env: { KEEPER_TRACE: '1', ...keeperEnv } });
        served = await serve();
    } catch (e) {
        // never leave a relay or keeper behind a setup that failed
        keeper?.stop();
        relay.stop?.();
        rmSync(keeperDir, { recursive: true, force: true });
        throw e;
    }
    const { base, close } = served;
    const url = `${base}?relay=${relay.url}&library=${keeper.id}&home`;
    const launched = [];
    const net = {
        relay,
        get keeper() {
            return keeper;
        },
        base,
        url,
        /// One browser per name, booted, linked to the host and made a
        /// person who holds the handle `name`.
        async people(names, opts = {}) {
            const out = [];
            const ds = await Promise.all(names.map(() => Driver.launch({ args: ['--window-size=1200,900'], ...opts })));
            for (const [i, d] of ds.entries()) {
                d.label = names[i];
                launched.push(d);
                out.push(d);
            }
            await Promise.all(out.map((d) => d.send('Page.addScriptToEvaluateOnNewDocument', { source: TRACK_LINKS })));
            await Promise.all(out.map((d) => d.boot(url)));
            await Promise.all(out.map((d) => d.waitFor(N('.connected'), { timeout: 120000, label: `${d.label} linked to the host` })));
            for (const d of out) {
                await d.eval(N(`.create(${js(d.label)})`), true);
                const err = await d.eval(N(`.claim(${js(d.label)})`), true);
                if (err) throw new Error(`claim ${d.label}: ${err}`);
            }
            return out;
        },
        /// `owner` opens page `name`, shares it by write link, and each of
        /// `others` opens the link. Resolves when everyone is on it with
        /// write access. `prep(owner)` runs before the share.
        async share(owner, others, name, { prep = null } = {}) {
            await owner.openPage(name);
            if (prep) await prep(owner);
            const local = await owner.eval('__lit.doc.id');
            await owner.waitFor(`!!${N(`.rosterOf(${js(local)})`)}`, { timeout: 60000, label: `${name} gets a roster` });
            const roster = await owner.eval(N(`.rosterOf(${js(local)})`));
            const link = await owner.eval(N(`.link('write')`), true);
            for (const d of others) await net.join(d, link, roster, name);
            // the live links come up (as livePair waits for them)
            await owner.waitFor(`__lit.net().peers >= ${others.length}`, { timeout: 90000, label: `${owner.label} linked to ${others.length}` });
            for (const d of others) await d.waitFor(`__lit.net().peers >= 1`, { timeout: 90000, label: `${d.label} linked` });
            return { roster, link };
        },
        async join(d, link, roster, name) {
            await d.eval(N(`.openTicket(${js(link)})`), true);
            // a page whose owner holds a handle shows as `owner/name`
            // on the page = the open doc belongs to the shared roster
            const on = `(() => { const id = __lit.doc?.id; return !!id && ${N(`.role(${js(roster)})`)} === 'write' && ${N('.rosterOf(id)')} === ${js(roster)}; })()`;
            try {
                await d.waitFor(on, { timeout: 60000, label: `${d.label} on ${name}` });
            } catch (e) {
                const seen = await d.eval(`JSON.stringify({ role: ${N(`.role(${js(roster)})`)} ?? null, page: __lit.doc?.name?.() ?? null, doc: __lit.doc?.id ?? null, docRoster: __lit.doc ? ${N('.rosterOf(__lit.doc.id)')} ?? null : null, want: ${js(roster)}, status: __lit.status ?? null })`).catch(() => '?');
                throw new Error(`${e.message} — ${seen}`);
            }
        },
        /// Stop the keeper process and start it again from its own state
        /// directory. Returns the new keeper (same id).
        async restartKeeper({ downMs = 0 } = {}) {
            const id = keeper.id;
            keeper.stop();
            if (downMs) await new Promise((r) => setTimeout(r, downMs));
            keeper = await startKeeper(relay.url, { dir: keeperDir, env: { KEEPER_TRACE: '1', ...keeperEnv } });
            if (keeper.id !== id) throw new Error(`keeper came back as ${keeper.id}, was ${id}`);
            return keeper;
        },
        async stop() {
            for (const d of launched) await d.close().catch(() => {});
            await close();
            keeper.stop();
            relay.stop?.();
            rmSync(keeperDir, { recursive: true, force: true });
        },
    };
    return net;
}

/// What a person sees of the page: every card's id, kind, text and box,
/// sorted by id, plus the layer order. Two browsers agree when these
/// strings are equal.
export const fingerprint = (d) =>
    d.eval(
        `(() => { const doc = __lit.doc; if (!doc) return null;` +
            ` const cards = doc.cards().map((c) => [c.id, c.kind, c.text, Math.round(c.x), Math.round(c.y), Math.round(c.w)]).sort((a, b) => (a[0] < b[0] ? -1 : 1));` +
            ` return JSON.stringify({ cards, layers: doc.layerOrder ? doc.layerOrder() : [] }); })()`,
    );

/// Name each card, and the layer list, where the browsers disagree,
/// with each browser's value, so a failed wait shows what diverged.
function stateDiff(labels, prints) {
    const parsed = prints.map((f) => {
        try {
            return JSON.parse(f);
        } catch {
            return null;
        }
    });
    if (parsed.some((p) => !p)) return prints.map((f, i) => `${labels[i]}: ${String(f).slice(0, 400)}`).join('\n    ');
    const byId = parsed.map((p) => new Map(p.cards.map((c) => [c[0], c])));
    const ids = [...new Set(byId.flatMap((m) => [...m.keys()]))].sort();
    const out = [];
    for (const id of ids) {
        const vs = byId.map((m) => JSON.stringify(m.get(id)?.slice(1) ?? null));
        if (vs.every((v) => v === vs[0])) continue;
        out.push(`card ${id.slice(0, 8)}: ` + vs.map((v, i) => `${labels[i]}=${v.slice(0, 160)}`).join(' | '));
    }
    const ls = parsed.map((p) => JSON.stringify(p.layers));
    if (!ls.every((v) => v === ls[0])) out.push('layers: ' + ls.map((v, i) => `${labels[i]}=${v}`).join(' | '));
    return out.length ? out.join('\n    ') : 'no card differs (the wait ended between reads)';
}

/// Wait until every browser in `ds` shows the same page. Returns the
/// shared fingerprint, or throws naming who disagrees.
export async function converged(ds, label, { timeout = 60000 } = {}) {
    const t0 = Date.now();
    let last = [];
    while (Date.now() - t0 < timeout) {
        last = await Promise.all(ds.map((d) => fingerprint(d).catch((e) => `error: ${e.message}`)));
        if (last[0] && last.every((f) => f === last[0])) return last[0];
        await new Promise((r) => setTimeout(r, 250));
    }
    const links = await Promise.all(
        ds.map((d) =>
            d
                .eval(
                    `(async () => { const dev = await __lit.agentOp('self', { op: 'device' }).catch(() => null); const sy = await __lit.agentOp('self', { op: 'sync' }).catch((e) => ({ error: String(e) })); const mine = (sy?.sync ?? []).filter((r) => r.local === __lit.doc?.id); return JSON.stringify({ sync: mine, peers: __lit.net?.().peers ?? null, connected: __lit.network().connected, doc: __lit.doc?.id ?? null, vv: (() => { try { return JSON.parse(__lit.doc?.page?.vvJson?.() ?? 'null'); } catch { return null; } })(), nonces: (() => { try { const ks = Object.keys(localStorage); const vv = JSON.parse(__lit.doc?.page?.vvJson?.() ?? '{}'); return { device: ks.filter((k) => k.endsWith('lit:device')).map((k) => k + '=' + localStorage.getItem(k)), peers: Object.fromEntries(Object.keys(vv).map((p) => [p, ks.filter((k) => k.endsWith('lit:peern:' + p)).map((k) => localStorage.getItem(k)).join(';') || null])) }; } catch (e) { return String(e); } })(), outbox: dev?.outbox?.pages ?? [] }); })()`,
                    true,
                )
                .catch(() => '?'),
        ),
    );
    // Each tab's last link events (wire.lina traceWire): up, settled,
    // tx>/tx< around each stream send, rx per frame, closed, drop.
    const traces = await Promise.all(
        ds.map((d) =>
            d
                .eval(`JSON.stringify((globalThis.__wireTrace ?? []).slice(-60).map(([at, ev, link, seq, what]) => (at % 1e6) + ' ' + seq + ' ' + link + ' ' + ev + ' ' + what))`, true)
                .then((j) => JSON.parse(j))
                .catch(() => []),
        ),
    );
    const diff =
        ds
            .map(
                (d, i) =>
                    `${d.label} ${links[i]}` +
                    (d.consoleAll?.length ? '\n      ' + d.consoleAll.slice(-25).map((l) => l.slice(0, 240)).join('\n      ') : '') +
                    (traces[i].length ? '\n      wire: ' + traces[i].join('\n      wire: ') : ''),
            )
            .join('\n    ') +
        '\n    ' +
        stateDiff(
            ds.map((d) => d.label),
            last,
        );
    throw new Error(`${label}: no convergence after ${timeout} ms\n    ${diff}`);
}

export const cardText = (d, id) => d.eval(`__lit.doc.cards().find((c) => c.id === ${js(id)})?.text ?? null`);

/// The doc's own write API, the one the app's tools call: add, splice,
/// move, delete. Each marks the doc dirty so it saves and syncs.
export const ops = {
    add: (d, x, y, kind, text) =>
        d.eval(`(() => { const id = __lit.doc.addCard(${x}, ${y}, 360, ${js(kind)}, ${js(text)}); __lit.doc.dirty(); __lit.syncCards(); return id; })()`),
    splice: (d, id, at, del, text) =>
        d.eval(
            `(() => { const c = __lit.doc.cards().find((c) => c.id === ${js(id)}); if (!c) return false; const n = c.text.length;` +
                ` const i = Math.min(${at < 0 ? `n + ${at + 1}` : at}, n); __lit.doc.spliceCard(${js(id)}, Math.max(0, i), Math.min(${del}, n - Math.max(0, i)), ${js(text)});` +
                ` __lit.doc.dirty(); __lit.syncCards(); return true; })()`,
        ),
    rewrite: (d, id, fn) =>
        d.eval(
            `(() => { const c = __lit.doc.cards().find((c) => c.id === ${js(id)}); if (!c) return false; const next = (${fn})(c.text);` +
                ` __lit.doc.spliceCard(${js(id)}, 0, c.text.length, next); __lit.doc.dirty(); __lit.syncCards(); return next; })()`,
        ),
    move: (d, id, x, y) =>
        d.eval(
            `(() => { const c = __lit.doc.cards().find((c) => c.id === ${js(id)}); if (!c) return false; __lit.doc.setCardRect(${js(id)}, ${x}, ${y}, c.w, c.h); __lit.doc.dirty(); __lit.syncCards(); return true; })()`,
        ),
    del: (d, id) => d.eval(`(() => { if (!__lit.doc.cards().some((c) => c.id === ${js(id)})) return false; __lit.doc.deleteCard(${js(id)}); __lit.doc.dirty(); __lit.syncCards(); return true; })()`),
    layer: (d, id) => d.eval(`(() => { __lit.doc.addLayer(${js(id)}, ${js(id)}); __lit.doc.dirty(); return true; })()`),
    order: (d, ids) => d.eval(`(() => { __lit.doc.setLayerOrder(${js(ids)}); __lit.doc.dirty(); return true; })()`),
};

/// A small seeded PRNG (mulberry32): the chaos suite replays exactly
/// from its seed.
export function rng(seed) {
    let a = seed >>> 0;
    return () => {
        a = (a + 0x6d2b79f5) >>> 0;
        let t = a;
        t = Math.imul(t ^ (t >>> 15), t | 1);
        t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
}

/// The person `d` is, as the app shows it: person id, handle, presence
/// name. Used to check that nobody's identity drifts.
/// Waits (60 s at most; a loaded machine is slow) for the session to load the person: right after a
/// boot, online or not, it reads the device store a moment later.
export const identity = async (d) => {
    await d.waitFor(`!!${N('.me')}?.person`, { timeout: 60000, label: `${d.label} person loads` }).catch(() => {});
    return d.eval(
        `(() => { const me = ${N('.me')} ?? null; return JSON.stringify({ person: me?.person ?? null, handle: (me?.handles ?? [])[0] ?? null, name: __lit.presence?.().self?.name ?? null }); })()`,
    );
};

/// Focus card `id`'s editor with the caret at the end, then type `text`
/// with real key input (`Input.insertText`, `chunk` characters at a time).
export async function typeInto(d, id, text, { chunk = 2 } = {}) {
    if (!(await d.eval(`!!__lit.cmView(${js(id)})`))) await d.clickQuery(`document.querySelector('.card[data-card-id=${js(id)}]')`);
    await d.waitFor(`!!__lit.cmView(${js(id)})`, { timeout: 15000, label: `editor of ${id}` });
    // a second card's editor does not take focus from a press yet (see
    // lessons/todo.memex); focus it, then hold the caret at the end
    const atEnd = `(() => { const v = __lit.cmView(${js(id)}); if (!v) return false; if (!v.hasFocus) v.focus(); if (v.state.selection.main.head !== v.state.doc.length) { v.dispatch({ selection: { anchor: v.state.doc.length } }); return false; } return true; })()`;
    await d.waitFor(atEnd, { timeout: 10000, label: `caret at the end of ${id}` });
    await d.frames(3);
    await d.waitFor(atEnd, { timeout: 10000, label: `caret still at the end of ${id}` });
    for (let i = 0; i < text.length; i += chunk) await d.send('Input.insertText', { text: text.slice(i, i + chunk) });
}

/// Retitle the open page through the header field with real keys, then
/// commit with Enter.
export async function typeTitle(d, text) {
    await d.waitForEl('.db-title', { visible: true, timeout: 15000 });
    await d.clickEl('.db-title');
    await d.key('End');
    const len = await d.eval(`document.querySelector('.db-title').value.length`);
    for (let i = 0; i < len; i++) await d.key('Backspace');
    await d.typeKeys(text, { cps: 80 });
    await d.key('Enter');
}

/// `sub` occurs in `s` as a subsequence (concurrent typing at one spot
/// may interleave two people's characters, never drop or repeat them).
export function subsequence(sub, s) {
    let i = 0;
    for (const ch of s) if (i < sub.length && ch === sub[i]) i++;
    return i === sub.length;
}
