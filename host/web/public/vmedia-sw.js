// The verified-media service worker (docs/medium.md, "Verified streaming").
// A `<video>` asks `…/__vmedia/v1?src=…&b3=…&type=…` with ordinary range
// requests; this worker fetches the file's outboard once, checks it
// against the pinned BLAKE3 hash, then fetches the 64 KiB groups each
// request covers, checks every group before passing its bytes on, and
// streams them. Playback starts after the first group, a seek fetches
// only what it needs, and a changed byte ends the stream instead of
// playing. Every other request passes through untouched.
// r[impl medium.verified-stream]
import { blake3, checkGroup, GROUP, openOutboard } from './vmedia/b3stream.js';

const BATCH = 16; // groups per fetch: 1 MiB

// ⚡/first-load item 6 — the repeat-visit cache. One worker owns the
// '/' scope, so the asset cache rides here too. Only self-versioned
// URLs cache: vite's `?v=` dependency prebundles, `?t=` edit stamps,
// and content-hashed build assets (`/assets/<name>-<hash>.<ext>`,
// also the compressed `<name>-<hash>.wasm.gz` / `.wasm.br` the wasm
// loader asks for first). Each of those names its own invalidation,
// so a stale byte can't be served for a URL whose content moved.
// r[impl app.offline.versioned-cache-first]
const ASSET_CACHE = 'nina-assets-v1';
const versioned = (u) =>
    /[?&][vt]=/.test(u.search) || /\/(assets|chunks)\/[^/]*-[0-9a-zA-Z_-]{8,}\.[a-z0-9]+(\.(gz|br))?$/i.test(u.pathname);
// Only heavy payloads ride the cache path. CacheStorage serializes the
// ops on one cache, so a 20 MB wasm `put` can starve every small
// versioned `match` queued behind it. Small hashed assets are cheap on
// a repeat fetch anyway; the wasm is the visit-2 win.
const heavy = (u) => /\.wasm(\.(gz|br))?$/.test(u.pathname);

// The offline shell (docs/devlog/offlineshell-2026-12-01.md). A cold
// start with no network needs the page (index.html), its scripts and
// styles, the wasm and fonts, and the baked pages. Those come from the
// network first, always, so an online load is as fresh as one without
// this worker. Each good response is also kept here. Only when the
// fetch itself fails (no network, no server) does the kept copy answer.
// Cache-first would boot faster on a slow link, but it would also boot
// the previous version after every deploy and keep a dev tab one edit
// behind. A stale shell is only served when the alternative is no
// shell at all.
// r[impl app.offline.cold-start]
// r[impl app.offline.fresh]
const SHELL_CACHE = 'nina-shell-v1';
const SHELL_DEST = new Set(['script', 'style', 'font', 'image', 'manifest', 'worker', 'sharedworker']);
const SHELL_FILE = /\.(m?js|css|wasm|gz|br|loro|json|webmanifest|ttf|otf|woff2?|png|jpe?g|webp|svg|ico)$/i;
// Servers answer these: the dev plugins' `__…` APIs at the top of the
// scope (build health, page snapshots, proxies) and the model files,
// which are huge and optional. Only the top: a build ships chunks such
// as `assets/__vite-browser-external-<hash>.js`.
const notShell = (u) => {
    const scope = new URL(self.registration.scope).pathname;
    const rel = u.pathname.startsWith(scope) ? u.pathname.slice(scope.length) : u.pathname.replace(/^\//, '');
    return rel.startsWith('__') || rel.startsWith('models/');
};

// A page's address is a tilde path (`/~nina/games/pong`, `/~alice`,
// src/addr.ts). Every such path is the same document, the app shell, so
// the copy kept for a start with no network is the one at the top of
// the scope. Segment 0 carries `~<handle>` (dots allowed in handles);
// slug segments reject trailing dots so raw/export suffixes never match.
// r[impl nav.addr.offline]
function pagePath(pathname) {
    const scope = new URL(self.registration.scope).pathname;
    if (!pathname.startsWith(scope)) return false;
    const rel = pathname.slice(scope.length).replace(/\/+$/, '');
    if (!rel || rel === 'index.html') return false;
    let parts;
    try {
        parts = rel.split('/').map(decodeURIComponent);
    } catch {
        return false;
    }
    if (!parts[0].startsWith('~')) return false;
    const handle = parts[0].slice(1);
    if (!handle || handle.length > 48 || /[\s@!~?#%\\/]/.test(handle) || !/^[\p{L}\p{N}]/u.test(handle)) return false;
    if (parts.length === 1) return true;
    const slug = parts.slice(1);
    if (slug.some((p) => !p || p === '.' || p === '..' || p !== p.trim() || /[@!~?#%\\]/.test(p))) return false;
    return !slug[slug.length - 1].includes('.');
}

function shellable(req, u) {
    if (req.method !== 'GET' || req.headers.has('range') || notShell(u)) return false;
    if (req.mode === 'navigate') return req.destination === 'document';
    return SHELL_DEST.has(req.destination) || SHELL_FILE.test(u.pathname);
}

/** The cache key. Bundled dev names each lazy chunk with the asking
 *  tab's `clientId`, new on every load, so the key drops it. */
function shellKey(u) {
    const k = new URL(u.href);
    k.hash = '';
    if (k.pathname.endsWith('/@vite/lazy')) k.searchParams.delete('clientId');
    else if (pagePath(k.pathname)) k.pathname = new URL(self.registration.scope).pathname;
    return k.href;
}

/** Only a whole, direct 200 from this origin is kept. An html body for
 *  a non-page request is a dev server's SPA fallback (the `.wasm.br`
 *  probe in dev gets index.html), never the file asked for. */
function keepable(res, nav) {
    if (res.status !== 200 || res.type !== 'basic' || res.redirected) return false;
    const html = (res.headers.get('content-type') ?? '').startsWith('text/html');
    return nav ? html : !html;
}

const offline = () => new Response('offline, and this file was never loaded online', { status: 504, headers: { 'Content-Type': 'text/plain' } });

/** Unversioned files are rewritten only when they changed, so a dev
 *  reload does not rewrite megabytes of identical bytes. */
function sameBytes(a, b) {
    const et = a.headers.get('etag');
    if (et) return et === b.headers.get('etag');
    const lm = a.headers.get('last-modified');
    const len = a.headers.get('content-length');
    return !!lm && !!len && lm === b.headers.get('last-modified') && len === b.headers.get('content-length');
}

// The kept copy holds one version of the app. Hashed names change on
// every deploy, so without this rule each deploy would add its chunks
// and its wasm (about 100 MB decoded) next to the old ones. When an
// online load gets an index.html that differs from the kept one (a new
// version), or the kept one is a week old (dev rebuilds hashes without
// a new index.html), both caches are cleared, and the boot that noticed
// keeps what it loads. Every put waits for that clear (`clearing`).
// r[impl app.offline.one-version]
const VERSION_MAX_AGE = 7 * 24 * 3600 * 1000;
let clearing = Promise.resolve();

async function keepDoc(key, res) {
    const body = await res.text();
    const c = await caches.open(SHELL_CACHE);
    const old = await c.match(key, { ignoreVary: true });
    if (old) {
        const age = Date.now() - +(old.headers.get('x-nina-kept') ?? 0);
        if ((await old.text()) === body && age < VERSION_MAX_AGE) return;
        await Promise.all([caches.delete(SHELL_CACHE), caches.delete(ASSET_CACHE)]);
    }
    const headers = new Headers(res.headers);
    headers.set('x-nina-kept', String(Date.now()));
    await (await caches.open(SHELL_CACHE)).put(key, new Response(body, { status: 200, headers }));
}

async function keep(cacheName, key, res, immutable) {
    await clearing;
    const c = await caches.open(cacheName);
    const old = await c.match(key, { ignoreVary: true });
    if (old && (immutable || sameBytes(old, res))) return void res.body?.cancel();
    await c.put(key, res);
}

async function cachedVersioned(e) {
    const req = e.request;
    const hit = await caches
        .open(ASSET_CACHE)
        .then((c) => c.match(req, { ignoreVary: true }))
        .catch(() => null);
    if (hit) return hit;
    let res;
    try {
        res = await fetch(req);
    } catch {
        return offline();
    }
    if (keepable(res, false)) e.waitUntil(keep(ASSET_CACHE, req.url, res.clone(), true).catch(() => {}));
    return res;
}

async function networkFirst(e, u) {
    const nav = e.request.mode === 'navigate';
    const key = shellKey(u);
    let res;
    try {
        res = await fetch(e.request);
    } catch {
        const c = await caches.open(SHELL_CACHE);
        const hit = (await c.match(key, { ignoreVary: true })) ?? (nav ? await c.match(key, { ignoreVary: true, ignoreSearch: true }) : undefined);
        return hit ?? offline();
    }
    if (keepable(res, nav)) {
        if (nav) e.waitUntil((clearing = clearing.then(() => keepDoc(key, res.clone())).catch(() => {})));
        else e.waitUntil(keep(SHELL_CACHE, key, res.clone(), versioned(u)).catch(() => {}));
    }
    return res;
}

// A first visit loads most of the shell before this worker controls the
// tab, so none of it passed through here. index.html posts the URLs the
// tab fetched without the worker (`shell-warm`); each one not kept yet
// is fetched once (the HTTP cache usually has it) and kept. Lazy
// chunks are skipped: bundled dev compiles one per tab, and a second
// ask for the same tab returns a different body.
let warming = Promise.resolve();
async function warmOne(s, nav) {
    let u;
    try {
        u = new URL(s);
    } catch {
        return;
    }
    if (u.origin !== self.location.origin || notShell(u) || u.pathname.endsWith('/@vite/lazy')) return;
    if (!nav && !SHELL_FILE.test(u.pathname)) return;
    const hv = !nav && versioned(u) && heavy(u);
    const name = hv ? ASSET_CACHE : SHELL_CACHE;
    const key = hv ? u.href : shellKey(u);
    await clearing;
    if (await (await caches.open(name)).match(key, { ignoreVary: true })) return;
    const res = await fetch(key);
    if (!keepable(res, nav)) return void res.body?.cancel(); // an unread body holds its connection
    if (nav) await (clearing = clearing.then(() => keepDoc(key, res)).catch(() => {}));
    else await keep(name, key, res, true);
}
function warm(urls, doc) {
    const list = [...(doc ? [[doc, true]] : []), ...urls.map((s) => [s, false])];
    warming = warming.then(async () => {
        for (const [s, nav] of list) await warmOne(s, nav).catch(() => {});
    });
    return warming;
}

// The tier-2 chunk warm (docs/features/first-load-chunk-plan.memex).
// After first paint a tab on a good link posts the tier-2 list of its build
// (`chunk-warm`): the comms and media chunks that a later visit can need.
// The worker fetches each file into the offline shell cache. No tab imports
// a file from this list, so no tab parses or holds one. The worker takes
// only hashed scripts and styles of this origin. It does not take a wasm
// file, and it does not use the asset cache.
// r[impl app.load.warm.tier2-cache-only]
const WARM_MAX = 96;
// The record of what was warmed: `{ build, urls }`. Its name starts with
// `__`, so no request for it is ever served from the cache (`notShell`).
const warmRecordKey = () => new URL('__chunk-warm', self.registration.scope).href;
const warmable = (s) => {
    let u;
    try {
        u = new URL(s);
    } catch {
        return false;
    }
    return u.origin === self.location.origin && !u.search && !notShell(u) && versioned(u) && /\.(m?js|css)$/.test(u.pathname);
};

async function warmRecord() {
    try {
        const hit = await (await caches.open(SHELL_CACHE)).match(warmRecordKey());
        const v = hit ? await hit.json() : null;
        return v && typeof v.build === 'string' && Array.isArray(v.urls) ? v : null;
    } catch {
        return null;
    }
}

// The cache holds the tier-2 files of one build. When the build changes,
// the files that only the old build named are deleted (rules/chunkplan.lina
// `stale_warm`). `live` is every file the new build can ask for.
// r[impl app.load.warm.evict]
async function dropStaleWarm(old, live) {
    const c = await caches.open(SHELL_CACHE);
    for (const s of old.urls) if (!live.has(s)) await c.delete(s);
    await c.delete(warmRecordKey());
}

/** The kept index.html names the entry file of its build. A list from a tab
 *  of an older build does not match it and is ignored. */
async function ofKeptBuild(build) {
    const doc = await (await caches.open(SHELL_CACHE)).match(new URL(self.registration.scope).href, { ignoreVary: true });
    if (!doc) return true;
    const html = await doc.text();
    return build.split(',').every((f) => html.includes(f));
}

function chunkWarm(build, urls) {
    const run = warming.then(async () => {
        await clearing;
        if (!build || !urls.length || !(await ofKeptBuild(build))) return false;
        const old = await warmRecord();
        if (old && old.build !== build) await dropStaleWarm(old, new Set(urls));
        // One file after the other, behind every warm queued so far.
        for (const s of urls) await warmOne(s, false).catch(() => {});
        const c = await caches.open(SHELL_CACHE);
        for (const s of urls) if (!(await c.match(s, { ignoreVary: true }))) return false;
        await c.put(warmRecordKey(), new Response(JSON.stringify({ build, urls }), { headers: { 'Content-Type': 'application/json' } }));
        return true;
    }).catch(() => false);
    warming = run.then(() => {});
    return run;
}

// A new worker starts with a new deploy. When a record of an older build is
// here, the worker reads the manifest of the build on the server and deletes
// the files that build does not name. With no network, a dev server (no
// manifest) or the same build, it changes nothing.
// r[impl app.load.warm.evict]
async function evictStaleWarm() {
    const old = await warmRecord();
    if (!old) return;
    let man = null;
    try {
        const res = await fetch(new URL('warm-manifest.json', self.registration.scope), { cache: 'no-store' });
        if (res.ok) man = await res.json();
    } catch {
        return;
    }
    if (typeof man?.build !== 'string' || man.build === old.build) return;
    const files = [man.eager, man.tier1, man.tier2].flatMap((l) => (Array.isArray(l) ? l : []));
    await clearing;
    await dropStaleWarm(old, new Set(files.map((f) => new URL(f, self.registration.scope).href)));
}

self.addEventListener('message', (e) => {
    const d = e.data;
    // A page serving a long download says so every few seconds: each
    // message is an event, and an event keeps this worker awake while
    // the browser is still pulling the stream.
    if (d?.t === 'vmedia-awake') return;
    if (d?.t === 'chunk-warm') {
        const list = Array.isArray(d.urls) ? d.urls.filter((s) => typeof s === 'string' && warmable(s)).slice(0, WARM_MAX) : [];
        // The port hears 'kept' when every file is in the cache.
        const done = e.ports[0];
        e.waitUntil(chunkWarm(typeof d.build === 'string' ? d.build : '', list).then((ok) => done?.postMessage(ok ? 'kept' : 'not kept')));
        return;
    }
    if (d?.t !== 'shell-warm') return;
    const urls = Array.isArray(d.urls) ? d.urls.filter((s) => typeof s === 'string') : [];
    // A port, when given, hears when every warm queued so far is done.
    const port = e.ports[0];
    e.waitUntil(warm(urls, typeof d.doc === 'string' ? d.doc : null).then(() => port?.postMessage('warm')));
});

self.addEventListener('install', () => self.skipWaiting());
self.addEventListener('activate', (e) => e.waitUntil(Promise.all([self.clients.claim(), evictStaleWarm().catch(() => {})])));

// Web Push. The payload is JSON when the keeper sent one; a bare push
// still shows a generic visible notification because Chrome requires
// user-visible delivery. Pages listening on this origin also receive a
// `nina-push` message — the demo and the e2e round-trip read it as proof
// that the event reached this worker.
self.addEventListener('push', (e) => {
    e.waitUntil((async () => {
        let data = {};
        try {
            const text = e.data ? await e.data.text() : '';
            data = text ? JSON.parse(text) : {};
        } catch {
            data = { body: e.data ? await e.data.text().catch(() => '') : '' };
        }
        const title = typeof data.title === 'string' && data.title ? data.title : 'Vannevar';
        const body = typeof data.body === 'string' ? data.body : 'A page you follow has an update.';
        const url = typeof data.url === 'string' && data.url.startsWith('/') ? data.url : '/';
        const wins = await self.clients.matchAll({ type: 'window', includeUncontrolled: true });
        for (const c of wins) c.postMessage({ t: 'nina-push', data });
        const icon = new URL('icon-192.png', self.registration.scope).pathname;
        // A ring stays on screen until it is answered or dismissed, and
        // its `/#/dial/<N>` opens under this app's own path.
        // r[impl push.ring.browser]
        const ring = data.t === 'ring';
        await self.registration.showNotification(title, {
            body,
            icon,
            badge: icon,
            tag: typeof data.tag === 'string' ? data.tag : 'nina-test',
            data: { url: ring && url.startsWith('/#') ? new URL(url.slice(1), self.registration.scope).href : url, page: data.page ?? null },
            requireInteraction: ring,
            renotify: ring,
            vibrate: ring ? [400, 200, 400, 200, 400] : undefined,
        });
    })());
});

self.addEventListener('notificationclick', (e) => {
    e.notification.close();
    const url = e.notification.data?.url || '/';
    e.waitUntil((async () => {
        const target = new URL(url, self.location.origin).href;
        const wins = await self.clients.matchAll({ type: 'window', includeUncontrolled: true });
        for (const c of wins) {
            if (c.url.startsWith(self.location.origin)) {
                await c.focus();
                c.navigate(target);
                return;
            }
        }
        await self.clients.openWindow(target);
    })());
});

self.addEventListener('fetch', (e) => {
    const u = new URL(e.request.url);
    if (u.origin !== self.location.origin) return;
    const fail = (err) => new Response(String(err?.message ?? err), { status: 502 });
    if (u.pathname.endsWith('/__vmedia/v1')) e.respondWith(serve(u, e.request).catch(fail));
    else if (u.pathname.endsWith('/__vmedia/v1/stream')) e.respondWith(serveStream(u, e.request, e.clientId).catch(fail));
    else if (e.request.method === 'GET' && !e.request.headers.has('range') && versioned(u) && heavy(u))
        e.respondWith(cachedVersioned(e).catch(() => fetch(e.request)));
    else if (shellable(e.request, u)) e.respondWith(networkFirst(e, u));
});

// ---- streamed blobs: `stream:<manifest>`, parts that travel as blobs ----
// r[impl medium.stream-parts]
// The page holds the blob machinery (its own blobs, a live peer, the
// keeper), so the worker asks it for each blob and checks the bytes
// against the hash they're named by before using them.

// `who` says which page to ask. A request from a page carries its client
// id. A download is a navigation that no page owns, so its address names
// the tab (`tab`) and every open page is asked until that tab answers:
// the worker holds no memory between wakes, so it cannot remember which
// client the tab is. `keep: false` marks a download's parts, which the
// page must not store.
const PART_WAIT_MS = 180_000;

function askOne(client, hash, who) {
    return new Promise((res, rej) => {
        const ch = new MessageChannel();
        const t = setTimeout(() => rej(new Error(`timed out waiting for ${hash.slice(0, 8)}`)), PART_WAIT_MS);
        ch.port1.onmessage = (ev) => {
            clearTimeout(t);
            if (ev.data?.mine === false) res(null);
            else if (ev.data?.bytes) res(new Uint8Array(ev.data.bytes));
            else rej(new Error(`nobody has ${hash.slice(0, 8)}`));
        };
        client.postMessage({ t: 'vmedia-blob', hash, ...(who.tab ? { c: who.tab } : {}), ...(who.keep === false ? { keep: false } : {}) }, [ch.port2]);
    });
}

async function askPage(who, hash) {
    let bytes = null;
    const known = who.clientId ? await self.clients.get(who.clientId) : null;
    if (known) bytes = await askOne(known, hash, who);
    else {
        const pages = await self.clients.matchAll({ type: 'window' });
        if (!pages.length) throw new Error('no page to fetch from');
        for (const page of who.tab ? pages : pages.slice(0, 1)) {
            bytes = await askOne(page, hash, who);
            if (bytes) {
                // the tab that answered serves the rest of this stream
                who.clientId = page.id;
                break;
            }
        }
    }
    if (!bytes) throw new Error('the page that started this download is closed');
    if (blake3(bytes) !== hash) throw new Error(`${hash.slice(0, 8)} does not match its hash`);
    return bytes;
}

const manifests = new Map();

function manifestOf(who, hash) {
    let p = manifests.get(hash);
    if (!p) {
        p = askPage({ clientId: who.clientId, tab: who.tab }, hash).then((b) => {
            const m = JSON.parse(new TextDecoder().decode(b));
            const ok = m && m.v === 1 && Number.isSafeInteger(m.size) && Number.isSafeInteger(m.part) && m.part > 0 &&
                Array.isArray(m.parts) && m.parts.length === Math.ceil(m.size / m.part) && m.parts.every((h) => /^[0-9a-f]{64}$/.test(h));
            if (!ok) throw new Error('not a stream manifest');
            return m;
        });
        p.catch(() => manifests.delete(hash));
        manifests.set(hash, p);
    }
    return p;
}

async function serveStream(u, req, clientId) {
    const hash = u.searchParams.get('m') ?? '';
    const type = u.searchParams.get('type') ?? 'application/octet-stream';
    if (!/^[0-9a-f]{64}$/.test(hash)) return new Response('bad manifest', { status: 400 });
    // `dl=<name>`: a download. The browser saves the body under that
    // name as it arrives, and the page that serves the parts keeps no
    // copy of them. `c` names the tab that made the address.
    // r[impl medium.file-stream.save]
    const dl = u.searchParams.get('dl');
    const who = { clientId, tab: u.searchParams.get('c') || undefined, keep: dl === null ? undefined : false };
    const man = await manifestOf(who, hash);
    const len = man.size;
    const m = /^bytes=(\d*)-(\d*)$/.exec(req.headers.get('range') ?? '');
    let a = 0, b = len - 1;
    if (m) {
        if (m[1] === '') a = Math.max(0, len - Number(m[2]));
        else {
            a = Number(m[1]);
            if (m[2] !== '') b = Math.min(len - 1, Number(m[2]));
        }
        if (a >= len || a > b) return new Response(null, { status: 416, headers: { 'Content-Range': `bytes */${len}` } });
    }
    let i = Math.floor(a / man.part);
    const last = Math.floor(b / man.part);
    const body = new ReadableStream({
        async pull(ctl) {
            if (i > last) return ctl.close();
            try {
                const part = await askPage(who, man.parts[i]);
                const from = i * man.part;
                if (part.length !== Math.min(man.part, len - from)) throw new Error(`part ${i} has the wrong size`);
                ctl.enqueue(part.slice(Math.max(a, from) - from, Math.min(b, from + part.length - 1) - from + 1));
                i++;
                if (i > last) ctl.close();
            } catch (err) {
                ctl.error(err);
            }
        },
    });
    return new Response(body, {
        status: m ? 206 : 200,
        headers: {
            'Content-Type': type,
            'Accept-Ranges': 'bytes',
            'Content-Length': String(b - a + 1),
            'Cache-Control': 'no-store',
            // the manifest hash names the bytes exactly: a stopped
            // download carries on from where it was with a Range request
            ETag: `"${hash}"`,
            ...(dl === null ? {} : { 'Content-Disposition': `attachment; filename*=UTF-8''${encodeURIComponent(dl || 'file')}` }),
            ...(m ? { 'Content-Range': `bytes ${a}-${b}/${len}` } : {}),
        },
    });
}

/** The source may be this app's own file or an https file elsewhere. */
function allowedSource(src) {
    let s;
    try {
        s = new URL(src);
    } catch {
        return null;
    }
    if (s.username || s.password || s.hash) return null;
    if (s.origin === self.location.origin || s.protocol === 'https:') return s.href;
    return null;
}

const opens = new Map(); // `${src} ${b3}` -> Promise<{ length, cvs, whole, bytes? }>

function opened(src, b3) {
    const key = `${src} ${b3}`;
    let p = opens.get(key);
    if (!p) {
        p = (async () => {
            const r = await fetch(`${src}.b3o`, { mode: 'cors', credentials: 'omit' });
            if (!r.ok) throw new Error(`no outboard for ${src} (${r.status})`);
            const open = openOutboard(new Uint8Array(await r.arrayBuffer()), b3);
            if (open.whole) {
                // one group or less: no tree to check against, hash it whole
                const f = await fetch(src, { mode: 'cors', credentials: 'omit' });
                const bytes = new Uint8Array(await f.arrayBuffer());
                if (bytes.length !== open.length || blake3(bytes) !== b3) throw new Error('the file does not match its pinned hash');
                open.bytes = bytes;
            }
            return open;
        })();
        p.catch(() => opens.delete(key));
        opens.set(key, p);
    }
    return p;
}

async function fetchGroups(src, open, g0, g1) {
    const from = g0 * GROUP;
    const to = Math.min(open.length, (g1 + 1) * GROUP) - 1;
    const r = await fetch(src, { mode: 'cors', credentials: 'omit', headers: { Range: `bytes=${from}-${to}` } });
    let bytes = new Uint8Array(await r.arrayBuffer());
    if (r.status === 200 && bytes.length === open.length) bytes = bytes.subarray(from, to + 1); // range ignored
    else if (r.status !== 206 || bytes.length !== to - from + 1) throw new Error(`range fetch failed (${r.status})`);
    for (let g = g0; g <= g1; g++) {
        const part = bytes.subarray((g - g0) * GROUP, Math.min(bytes.length, (g - g0 + 1) * GROUP));
        if (!checkGroup(open, g, part)) throw new Error(`group ${g} does not match the pinned hash`);
    }
    return { from, bytes };
}

async function serve(u, req) {
    const src = allowedSource(u.searchParams.get('src') ?? '');
    const b3 = (u.searchParams.get('b3') ?? '').toLowerCase();
    const type = u.searchParams.get('type') ?? 'application/octet-stream';
    if (!src || !/^[0-9a-f]{64}$/.test(b3)) return new Response('bad source or hash', { status: 400 });
    const open = await opened(src, b3);
    const len = open.length;
    const m = /^bytes=(\d*)-(\d*)$/.exec(req.headers.get('range') ?? '');
    let a = 0, b = len - 1;
    if (m) {
        if (m[1] === '') a = Math.max(0, len - Number(m[2]));
        else {
            a = Number(m[1]);
            if (m[2] !== '') b = Math.min(len - 1, Number(m[2]));
        }
        if (a >= len || a > b) return new Response(null, { status: 416, headers: { 'Content-Range': `bytes */${len}` } });
    }
    const headers = {
        'Content-Type': type,
        'Accept-Ranges': 'bytes',
        'Content-Length': String(b - a + 1),
        'Cache-Control': 'no-store',
        ...(m ? { 'Content-Range': `bytes ${a}-${b}/${len}` } : {}),
    };
    if (open.whole) return new Response(open.bytes.slice(a, b + 1), { status: m ? 206 : 200, headers });
    let g = Math.floor(a / GROUP);
    const last = Math.floor(b / GROUP);
    const body = new ReadableStream({
        async pull(ctl) {
            if (g > last) return ctl.close();
            const g1 = Math.min(last, g + BATCH - 1);
            try {
                const { from, bytes } = await fetchGroups(src, open, g, g1);
                const lo = Math.max(a, from) - from;
                const hi = Math.min(b, from + bytes.length - 1) - from;
                ctl.enqueue(bytes.slice(lo, hi + 1));
                g = g1 + 1;
                if (g > last) ctl.close();
            } catch (err) {
                ctl.error(err);
            }
        },
    });
    return new Response(body, { status: m ? 206 : 200, headers });
}
