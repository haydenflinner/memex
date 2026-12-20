import * as eventFs from "node:fs";
import { eventRoute } from "./src/usereventdev.gen.ts";
import { EAGER_GROUPS, TIER1_GROUPS, TIER2_GROUPS, chunkFor, moduleKey, warmManifest, type BuiltChunk } from './src/chunkplan.gen.ts';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite';
import { fileURLToPath } from 'node:url';
import { existsSync, readFileSync, readdirSync, cpSync, statSync, watch, mkdirSync, writeFileSync } from 'node:fs';
import { join, resolve, sep, extname, dirname, delimiter } from 'node:path';
import { spawn, execFile, execFileSync } from 'node:child_process';
import { request as httpRequest } from 'node:http';
import { brotliCompress, constants, gzip, gzipSync } from 'node:zlib';
import { createHash } from 'node:crypto';
import { formatWakeMessage } from './scripts/bb-wake-format.ts';
import { csp as cspOf, devIsolationHeaders, frameAncestorsForRequest } from './scripts/csp.ts';
import { selectBrand, brandIndex, brandPublic, brandedPublicFiles, type AppBrand } from './src/brand.ts';
import { sourceDigest, readStamp } from './scripts/wasm-stamp.mjs';

const r = (p: string) => fileURLToPath(new URL(p, import.meta.url));

// Windows runs no shebang scripts: `tools/lina` and `tools/tsgen` are POSIX
// `sh` wrappers, and `spawn`/`execFile` on one fails with ENOENT or EFTYPE.
// On win32 take the built `.exe` the wrapper itself would pick, then one on
// PATH, then the wrapper run through a POSIX `sh` (Git for Windows) when
// PATH has one. POSIX keeps the wrapper, so freshness checks still run.
// This stays here, not in a `.lina` module: it runs before tsgen has
// ejected anything.
const IS_WIN = process.platform === 'win32';
const EXE = IS_WIN ? '.exe' : '';
const onPath = (name: string): string | null => {
    for (const dir of (process.env.PATH ?? '').split(delimiter)) {
        if (dir && existsSync(join(dir, name))) return join(dir, name);
    }
    return null;
};
type ToolCmd = { cmd: string; pre: string[] };
function toolCmd(root: string, tool: 'lina' | 'tsgen'): ToolCmd | null {
    const pinned = tool === 'lina' ? process.env.LINA_BIN : process.env.TSGEN_BIN;
    if (pinned && existsSync(pinned)) return { cmd: pinned, pre: [] };
    const wrapper = join(root, 'tools', tool);
    if (!IS_WIN) return existsSync(wrapper) ? { cmd: wrapper, pre: [] } : null;
    const target = process.env.CARGO_TARGET_DIR;
    const built = [
        join(root, 'host', 'target', 'debug', tool + EXE),
        target ? join(target, 'debug', tool + EXE) : null,
        join(root, 'host', 'target', 'release', tool + EXE),
        tool === 'lina' ? join(root, 'lina', 'target', 'debug', 'lina.exe') : null,
        tool === 'lina' ? join(root, 'lina', 'target', 'release', 'lina.exe') : null,
    ].find((b): b is string => !!b && existsSync(b));
    if (built) return { cmd: built, pre: [] };
    const listed = onPath(tool + EXE);
    if (listed) return { cmd: listed, pre: [] };
    const sh = onPath('sh.exe') ?? onPath('bash.exe');
    return sh && existsSync(wrapper) ? { cmd: sh, pre: [wrapper] } : null;
}

// FNV-1a 64, hex. Shared with host/wasm/build.rs — the two sides must
// hash the porcelain text identically.
function fnv1a(s: string): string {
    let h = 0xcbf29ce484222325n;
    for (const b of Buffer.from(s, 'utf8')) {
        h = ((h ^ BigInt(b)) * 0x100000001b3n) & 0xffffffffffffffffn;
    }
    return h.toString(16).padStart(16, '0');
}

// The provenance stamp literate-wasm's build.rs bakes into the module:
// HEAD plus a hash of uncommitted state in the wasm-input trees (host/
// minus host/web — a frontend edit changes no binding — and mimas/).
// page.ts prefers the package's SOURCES content digest when one exists;
// this commit stamp remains the fallback for an unstamped package.
function srcStamp(): string {
    try {
        const g = (args: string[]) =>
            execFileSync('git', args, { cwd: r('../..'), encoding: 'utf8' }).trim();
        const head = g(['rev-parse', '--short=12', 'HEAD']);
        const porcelain = g([
            'status',
            '--porcelain',
            '--',
            'host',
            'lina',
            ':(exclude)host/web',
        ]);
        return porcelain ? `${head}+${fnv1a(porcelain)}` : head;
    } catch {
        return 'unstamped';
    }
}

// Locally-hosted model files (e.g. patched Florence-2 ONNX) live in
// public/models/. transformers.js treats any non-404 local response as a
// real file, and vite's SPA fallback serves index.html for misses — which
// makes ORT try to parse HTML as model data. Return a true 404 instead so
// the loader falls back to the HF CDN.
// e2e/serve.js sets LIT_NO_LIBRARY: /library.json loses its `library`
// and `home` fields (the relay stays — peer tests dial through it), so
// test and probe sessions never join the live library (see serve.mjs).
const noLibrary = {
    name: 'no-library',
    configureServer(server: { middlewares: { use: Function } }) {
        if (process.env.LIT_NO_LIBRARY !== '1') return;
        server.middlewares.use((req: any, res: any, next: Function) => {
            if ((req.url ?? '').split('?')[0].endsWith('/library.json')) {
                let relay: unknown;
                let owner: unknown;
                try {
                    ({ relay, owner } = JSON.parse(readFileSync(r('public/library.json'), 'utf8')));
                } catch {
                    relay = undefined;
                }
                const json: Record<string, unknown> = {};
                if (typeof relay === 'string') json.relay = relay;
                // The handle the site's own pages are addressed under
                // (src/addr.ts) is the app's, not one keeper's: e2e sees it too.
                if (typeof owner === 'string') json.owner = owner;
                // rtc_try.lina plants the keeper ticket it spawned here:
                // served as `ticket`, the visit dials the keeper through
                // the same endpoint-addr ticket a baked deployment's
                // library.json carries (a `--webrtc` keeper's includes
                // the `irohwebr` custom addr).
                if (typeof process.env.LIT_E2E_TICKET === 'string') json.ticket = process.env.LIT_E2E_TICKET;
                res.setHeader('Content-Type', 'application/json');
                res.end(JSON.stringify(json));
                return;
            }
            next();
        });
    },
};

// `npm run dev` (scripts/devnet.mjs) sets these to a local iroh relay +
// keeper it spawned — the served library.json then names the LOCAL
// world, so a bare dev visit never dials nina.family's keeper or relay.
// `home` comes from LIT_DEV_HOME, set only once devnet's seed has
// actually published it — an unseeded keeper's empty catalog lands the
// visit on its lobby instead of stranding on `unpublished`. Registered
// before noLibrary so an explicit devnet wins if both envs are set.
// Rolldown bundled dev keeps serving the last good bundle after a
// failed rebuild — the page keeps working, on stale code, and nothing
// in the browser says so. `GET /__build-health` reports the bundled-dev
// engine's failure/stale state so e2e probes (and humans) can tell
// stale from fresh instead of debugging phantom app behavior.
// 🧊/frozen-bodies: a browser body loads a frozen build of the app from
// this same origin, so it keeps its identity (person keys and held pages
// live in localhost:5173's storage). `?frozen=web-<sha>` sets a cookie
// naming a bundle under bots/society/; while the cookie is set, `/` and
// `/assets/*` come from that bundle, and everything else (library.json,
// the fetch proxy, public files) falls through to this server. A built
// bundle has no HMR client, so a source edit or a restart of this server
// no longer reloads the tab. `?frozen=off` clears the cookie.
const FROZEN_TYPES: Record<string, string> = {
    '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.mjs': 'text/javascript',
    '.css': 'text/css', '.wasm': 'application/wasm', '.json': 'application/json',
    '.svg': 'image/svg+xml', '.png': 'image/png', '.webp': 'image/webp', '.jpg': 'image/jpeg',
    '.woff2': 'font/woff2', '.woff': 'font/woff', '.ttf': 'font/ttf', '.gz': 'application/gzip',
    '.mp3': 'audio/mpeg', '.ogg': 'audio/ogg', '.wav': 'audio/wav', '.txt': 'text/plain',
};

// tty cards are real local processes. The dev server owns the loopback
// bridge token and answers only same-site page fetches; a random website can
// neither read nor drive this endpoint merely because it can reach localhost.
const ttyBridge = {
    name: 'tty-bridge',
    configureServer(server: { middlewares: { use: Function } }) {
        const token = createHash('sha256').update(`${process.pid}:${Date.now()}:${Math.random()}`).digest('hex');
        let port = 0;
        let child: ReturnType<typeof spawn> | null = null;
        let ready: Promise<number | null> | null = null;
        const ensure = (): Promise<number | null> => {
            if (child && !child.killed && ready) return ready;
            const bin = r('../target/debug/literate-ttyd' + EXE);
            if (!existsSync(bin)) return Promise.resolve(null);
            port = 0;
            const proc = spawn(bin, ['--port', '0', '--token', token], { stdio: ['ignore', 'ignore', 'pipe'] });
            child = proc;
            let stderr = '';
            proc.stderr?.on('data', (d: Buffer) => {
                const text = String(d);
                console.log(text.trimEnd());
                stderr += text;
                const bound = stderr.match(/\[ttyd\] :(\d+) bound/);
                if (bound) port = Number(bound[1]);
            });
            ready = (async () => {
                for (let i = 0; i < 100; i++) {
                    if (proc.killed || proc.exitCode !== null) return null;
                    if (port) {
                        try {
                            const r = await fetch(`http://127.0.0.1:${port}/__tty/health`);
                            if (r.ok) return port;
                        } catch {}
                    }
                    await new Promise((r) => setTimeout(r, 50));
                }
                return null;
            })();
            proc.on('exit', () => {
                if (child === proc) {
                    child = null;
                    ready = null;
                    port = 0;
                }
            });
            return ready;
        };
        server.middlewares.use(async (req: any, res: any, next: Function) => {
            if (!(req.url ?? '').startsWith('/__tty/')) return next();
            const site = req.headers['sec-fetch-site'];
            const origin = req.headers.origin;
            if ((site && site !== 'same-origin' && site !== 'same-site' && site !== 'none') || (origin && !/^https?:\/\/(127\.0\.0\.1|localhost)(:\d+)?$/.test(origin))) {
                res.statusCode = 403; res.end(JSON.stringify({ ok: false, error: 'cross-site tty refused' })); return;
            }
            const ttyPort = await ensure();
            if (!ttyPort) { res.statusCode = 503; res.end(JSON.stringify({ ok: false, error: 'literate-ttyd is not built or did not answer; run cargo build -p literate-tty' })); return; }
            const headers = { ...req.headers, 'x-nina-tty-token': token, host: `127.0.0.1:${ttyPort}` };
            const proxied = httpRequest({ host: '127.0.0.1', port: ttyPort, path: req.url, method: req.method, headers, timeout: 35000 }, (out: any) => {
                res.statusCode = out.statusCode ?? 502;
                for (const [k, v] of Object.entries(out.headers)) if (!['connection','transfer-encoding'].includes(k)) res.setHeader(k, v as any);
                out.pipe(res);
            });
            proxied.on('timeout', () => proxied.destroy(new Error('tty bridge timeout')));
            proxied.on('error', (e: Error) => { res.statusCode = 502; res.end(JSON.stringify({ ok: false, error: e.message })); });
            req.pipe(proxied);
        });
    },
};

const frozenBodies = {
    name: 'frozen-bodies',
    configureServer(server: { middlewares: { use: Function } }) {
        const soc = r('../../bots/society');
        const valid = (v: string | undefined) => !!v && /^web-[0-9a-f]{8}$/.test(v) && existsSync(join(soc, v, 'index.html'));
        server.middlewares.use((req: any, res: any, next: Function) => {
            const raw = req.url ?? '/';
            const qi = raw.indexOf('?');
            const path = qi < 0 ? raw : raw.slice(0, qi);
            const q = new URLSearchParams(qi < 0 ? '' : raw.slice(qi + 1));
            const cookie = /(?:^|;\s*)lit_frozen=([^;]+)/.exec(req.headers?.cookie ?? '')?.[1];
            let bundle = valid(cookie) ? cookie : undefined;
            if (q.has('frozen')) {
                const want = q.get('frozen') ?? '';
                if (want === 'off') {
                    res.setHeader('Set-Cookie', 'lit_frozen=; Path=/; Max-Age=0; SameSite=Lax');
                    bundle = undefined;
                } else if (valid(want)) {
                    res.setHeader('Set-Cookie', `lit_frozen=${want}; Path=/; Max-Age=31536000; SameSite=Lax`);
                    bundle = want;
                }
            }
            if (!bundle) {
                // wasmStream fetches credentials:'omit' (src/wasmload.ts):
                // the lit_frozen cookie never rides along, so a frozen
                // body's wasm requests arrive with no bundle resolved and
                // 404 into index.html — the boot dies at the wasm magic
                // word (georgie body dark 2026-11-20). Asset names are
                // content hashes, so any bundle dir holding the name holds
                // the right bytes; answer from whichever has it.
                const rel = path.startsWith('/assets/') ? path.slice(1) : null;
                // The hash class needs `-` too: vite's hashes are
                // base64url, so `literate_wasm_bg-Dt-sVe4V.wasm` carries
                // an inner hyphen the narrow class refused — a wasm
                // named so 404'd into index.html and the boot died at
                // the magic-word check (moose body dark 2026-11-20).
                if (!rel || rel.includes('..') || !/-[A-Za-z0-9_-]{6,}\.[^/]+$/.test(rel)) return next();
                for (const d of readdirSync(soc)) {
                    if (!valid(d)) continue;
                    const f = join(soc, d, decodeURIComponent(rel));
                    if (!existsSync(f)) continue;
                    const ext = f.slice(f.lastIndexOf('.'));
                    res.setHeader('Content-Type', FROZEN_TYPES[ext] ?? 'application/octet-stream');
                    res.setHeader('Cache-Control', 'public, max-age=31536000, immutable');
                    res.setHeader('X-Frozen-Bundle', d);
                    res.end(readFileSync(f));
                    return;
                }
                return next();
            }
            const rel = path === '/' || path === '/index.html' ? 'index.html' : path.startsWith('/assets/') ? path.slice(1) : null;
            if (!rel || rel.includes('..')) return next();
            const file = join(soc, bundle, decodeURIComponent(rel));
            if (!existsSync(file)) return next();
            const ext = file.slice(file.lastIndexOf('.'));
            res.setHeader('Content-Type', FROZEN_TYPES[ext] ?? 'application/octet-stream');
            // the html names the hashed assets; never cache it past a roll
            res.setHeader('Cache-Control', rel === 'index.html' ? 'no-cache' : 'public, max-age=31536000, immutable');
            res.setHeader('X-Frozen-Bundle', bundle);
            res.end(readFileSync(file));
        });
    },
};

// wasmload's `.br`/`.gz` probes (src/wasmload.ts) find real sidecars on
// deploy builds (wasmGzip, `--mode lit`) but not on the two paths the
// floor and devs actually load: bundled dev (the module crosses raw,
// ~160 MB a load on 2026-11-21) and frozen bodies (`?frozen=web-*`
// bundles ship no sidecars). Answer `/assets/<name>-<hash>.wasm.gz`
// here: fetch the same name without the suffix through this very
// stack — the asset hash is content-addressed, so whichever bundle or
// the dev engine holds it holds the right bytes — gzip once into a
// disk cache keyed by the immutable name, and serve application/gzip.
// The loader's magic sniff gunzips on the wire. `.br` probes still
// fall through (one cheap sniff-bail), then `.gz` hits.
const wasmGzServe = {
    name: 'wasm-gz-serve',
    apply: 'serve' as const,
    configureServer(server: any) {
        const dir = join(r('node_modules/.cache'), 'wasm-gz');
        const filling = new Map<string, Promise<Buffer | null>>();
        const fill = (host: string, assetPath: string, out: string): Promise<Buffer | null> => {
            const key = assetPath;
            let p = filling.get(key);
            if (!p) {
                p = fetch(`http://${host}${assetPath}`, { credentials: 'omit' })
                    .then(async (res) => {
                        if (!res.ok || !(res.headers.get('content-type') ?? '').includes('wasm')) return null;
                        const raw = Buffer.from(await res.arrayBuffer());
                        // `\0asm` only: an index.html fallback or an error
                        // body must never reach the cache.
                        if (raw.length < 8 || raw[0] !== 0 || raw[1] !== 0x61) return null;
                        const gz = await new Promise<Buffer>((res, rej) =>
                            gzip(raw, { level: 9 }, (e, b) => (e ? rej(e) : res(b))),
                        );
                        mkdirSync(dirname(out), { recursive: true });
                        writeFileSync(out, gz);
                        return gz;
                    })
                    .catch(() => null)
                    .finally(() => filling.delete(key));
                filling.set(key, p);
            }
            return p;
        };
        server.middlewares.use((req: any, res: any, next: Function) => {
            const path = (req.url ?? '').split('?')[0];
            const m = /^\/assets\/[-A-Za-z0-9_]{6,}\.wasm\.gz$/.exec(path);
            if (!m) return next();
            // ⚡/first-load before/after runs: while the .off flag file
            // exists the .gz probe passes through and the loader falls
            // back to the raw .wasm — the pre-gz path, on demand.
            if (existsSync(join(dir, '.off'))) return next();
            const assetPath = path.slice(0, -3); // drop '.gz'
            const out = join(dir, m[0].slice('/assets/'.length));
            if (existsSync(out)) {
                res.setHeader('Content-Type', 'application/gzip');
                res.setHeader('Cache-Control', 'public, max-age=31536000, immutable');
                res.setHeader('X-Wasm-Gz', 'cache');
                res.end(readFileSync(out));
                return;
            }
            const host = req.headers?.host ?? '127.0.0.1:5173';
            void fill(host, assetPath, out).then((gz) => {
                if (!gz) return next();
                res.setHeader('Content-Type', 'application/gzip');
                res.setHeader('Cache-Control', 'public, max-age=31536000, immutable');
                res.setHeader('X-Wasm-Gz', 'fill');
                res.end(gz);
            });
        });
    },
};

const buildHealth = {
    name: 'build-health',
    configureServer(server: any) {
        server.middlewares.use((req: any, res: any, next: Function) => {
            if ((req.url ?? '').split('?')[0] === '/__build-health') {
                const bd = server.environments?.client?.bundledDev;
                Promise.resolve(bd?.devEngine?.getBundleState?.() ?? null)
                    .then((state) => {
                        // lastBuildError only covers the output stage;
                        // Hmr-stage failures live in the bundle state.
                        const err = bd?.lastBuildError ?? (state?.lastBuildErrored ? `rebuild failed (${state.lastErrorStage ?? 'build'} stage)` : null);
                        res.setHeader('Content-Type', 'application/json');
                        res.setHeader('Cache-Control', 'no-cache');
                        // `ready`: a servable bundle exists. It stays
                        // false through the FIRST build — where `ok`
                        // is already true — so callers can tell
                        // "still bundling" from "bundled clean". True
                        // through later failed rebuilds (the stale
                        // bundle still serves).
                        res.end(
                            JSON.stringify({
                                ok: !err,
                                ready: !!bd?.hasBuildOutput,
                                stale: !!state?.hasStaleOutput,
                                error: err ? String(err.message ?? err) : null,
                                lkgRollback: process.env.MEMEX_LKG_FALLBACK || null,
                            }),
                        );
                    })
                    .catch(() => {
                        res.setHeader('Content-Type', 'application/json');
                        res.end(JSON.stringify({ ok: true, error: null }));
                    });
                return;
            }
            next();
        });
    },
};

/// `relay` with its host swapped for the host the request came in on
/// (port kept). Falls back to `relay` when the Host header is missing.
function relayForHost(relay: string, hostHeader: string | undefined): string {
    if (!hostHeader) return relay;
    try {
        const u = new URL(relay);
        const h = hostHeader.startsWith('[') ? hostHeader.slice(0, hostHeader.indexOf(']') + 1) : hostHeader.split(':')[0];
        if (!h) return relay;
        u.hostname = h;
        return u.toString().replace(/\/$/, '');
    } catch {
        return relay;
    }
}

// `vite preview` runs `configurePreviewServer`, not `configureServer`.
// The frozen bundle the browser bodies load (tools/memex-society/deploy-web.lina,
// 🧊/frozen-bodies) is a `vite build` served by `vite preview`, and it
// still needs the devnet's library.json, the fetch proxy and the models
// 404. These plugins answer the same in both servers.
const alsoPreview = <T extends { configureServer: Function }>(p: T) => ({
    ...p,
    configurePreviewServer: p.configureServer,
});

const localLibrary = {
    name: 'local-library',
    configureServer(server: { middlewares: { use: Function } }) {
        const library = process.env.LIT_DEV_LIBRARY;
        const relay = process.env.LIT_DEV_RELAY;
        if (!library && !relay) return;
        server.middlewares.use((req: any, res: any, next: Function) => {
            const url = (req.url ?? '').split('?')[0];
            // The seed's rendered picture of the front door — served at
            // a fixed path so the static boot splash (and any catalog
            // preview) can reference it before library.json resolves.
            if (url === '/home-thumb.webp') {
                try {
                    const img = readFileSync(r('.devnet/home-thumb.webp'));
                    res.setHeader('Content-Type', 'image/webp');
                    res.setHeader('Cache-Control', 'no-cache');
                    res.end(img);
                } catch {
                    // No devnet capture: fall through to public/home-thumb.webp.
                    return next();
                }
                return;
            }
            if (!url.endsWith('/library.json')) return next();
            let json: Record<string, unknown> = {};
            try {
                json = JSON.parse(readFileSync(r('public/library.json'), 'utf8'));
            } catch {
                /* no file — emit only what devnet handed us */
            }
            delete json.home;
            delete json.homeRoster;
            if (library) json.library = library;
            // The relay on the host this page was loaded from: a bot tab on
            // localhost dials localhost, a phone on the tailnet address dials
            // that, a LAN visitor its LAN address. A baked-in LAN IP broke
            // every browser body when the machine changed Wi-Fi (the relay
            // listens on all interfaces, so any of these reaches it).
            if (relay) json.relay = relayForHost(relay, req.headers?.host);
            // The keeper's endpoint-addr ticket: a visitor's dial then
            // skips the pkarr lookup a bare `library` id costs.
            if (process.env.LIT_DEV_TICKET) json.ticket = process.env.LIT_DEV_TICKET;
            // devnet only serves a front door once the world has one —
            // an unseeded keeper's empty catalog lands on the lobby, a
            // `home` naming a missing page would strand on `unpublished`.
            if (process.env.LIT_DEV_HOME) json.home = process.env.LIT_DEV_HOME;
            // And the front door's roster id when the seed recorded one:
            // the client then pulls the home page's roster/ops in
            // parallel with the catalog ask instead of after it.
            // LIT_DEVNET_DIR: devnet.mjs points this at the shared
            // hub's state dir when attached (r[impl devnet.hub]).
            const devDir = process.env.LIT_DEVNET_DIR ?? r('.devnet');
            try {
                const hr = readFileSync(join(devDir, 'home-roster'), 'utf8').trim();
                if (hr) json.homeRoster = hr;
            } catch {
                /* unseeded or pre-seed world */
            }
            delete json.homeThumb;
            // The front door's rendered picture, when the seed captured
            // one — the boot veil paints it while the real page loads.
            if (existsSync(join(devDir, 'home-thumb.webp'))) json.homeThumb = '/home-thumb.webp';
            res.setHeader('Content-Type', 'application/json');
            res.end(JSON.stringify(json));
        });
    },
};

// `/__push/*` is the keeper's small Web Push ops surface, proxied so the
// demo page talks same-origin in dev exactly as it does behind Caddy in
// production. LIT_DEV_KEEPER_HTTP is the keeper's loopback --http address.
const pushProxy = {
    name: 'push-proxy',
    configureServer(server: { middlewares: { use: Function } }) {
        server.middlewares.use(async (req: any, res: any, next: Function) => {
            const url = reqUrl(req);
            if (!url || !(url.pathname.startsWith('/__push/') || url.pathname.startsWith('/__mls/'))) return next();
            if (!sameOrigin(req)) return refuse(res, 403, '__push: cross-origin request refused');
            const base = process.env.LIT_DEV_KEEPER_HTTP;
            if (!base) {
                res.statusCode = 503;
                res.setHeader('content-type', 'application/json');
                res.end(JSON.stringify({ ok: false, error: 'no dev keeper HTTP listener' }));
                return;
            }
            const chunks: Buffer[] = [];
            req.on('data', (c: Buffer) => chunks.push(c));
            req.on('end', async () => {
                try {
                    const body = Buffer.concat(chunks);
                    const ans = await fetch(`${base}${url.pathname}${url.search}`, {
                        method: req.method,
                        headers: {
                            ...(body.length ? { 'content-type': String(req.headers['content-type'] ?? 'application/json') } : {}),
                            ...(req.headers['user-agent'] ? { 'user-agent': String(req.headers['user-agent']) } : {}),
                        },
                        body: body.length ? body : undefined,
                    });
                    res.statusCode = ans.status;
                    res.setHeader('content-type', ans.headers.get('content-type') ?? 'application/json');
                    res.setHeader('cache-control', 'no-store');
                    res.end(Buffer.from(await ans.arrayBuffer()));
                } catch (e) {
                    res.statusCode = 502;
                    res.setHeader('content-type', 'application/json');
                    res.end(JSON.stringify({ ok: false, error: `dev keeper HTTP: ${e}` }));
                }
            });
        });
    },
};

// Set EVALGAME_DIR to a LittleJS root to serve /evalgame/*. The game
// runs unmodified inside a `frame` card — its own realm with its own
// LittleJS engine and Box2D instance, so it never collides with the
// app's game canvas. Serving the repo root (not examples/game) keeps
// the game's `../../dist/…` and `../../assets/…` paths resolving. Its
// `/api/world/sqlite` calls land on our root instead and 404 — the
// world-DB bridge is deferred work (docs/eval-world.md).
const EVALGAME_MIME: Record<string, string> = {
    '.html': 'text/html', '.js': 'text/javascript', '.mjs': 'text/javascript',
    '.css': 'text/css', '.json': 'application/json', '.map': 'application/json',
    '.wasm': 'application/wasm', '.png': 'image/png', '.jpg': 'image/jpeg',
    '.jpeg': 'image/jpeg', '.gif': 'image/gif', '.svg': 'image/svg+xml',
    '.ico': 'image/x-icon', '.webp': 'image/webp', '.bmp': 'image/bmp',
    '.wav': 'audio/wav', '.mp3': 'audio/mpeg', '.ogg': 'audio/ogg',
    '.mid': 'audio/midi', '.midi': 'audio/midi', '.pdf': 'application/pdf',
    '.ttf': 'font/ttf', '.otf': 'font/otf', '.woff': 'font/woff',
    '.woff2': 'font/woff2', '.brf': 'application/octet-stream',
    '.bin': 'application/octet-stream', '.dat': 'application/octet-stream',
    '.arr': 'text/plain', '.lina': 'text/plain', '.fnl': 'text/plain',
    '.txt': 'text/plain', '.md': 'text/plain', '.xml': 'application/xml',
};
const evalgameServe = {
    name: 'evalgame-serve',
    apply: 'serve' as const,
    configureServer(server: { middlewares: { use: Function } }) {
        if (!process.env.EVALGAME_DIR) return;
        const root = resolve(process.env.EVALGAME_DIR);
        server.middlewares.use((req: any, res: any, next: Function) => {
            const url = (req.url ?? '').split('?')[0];
            if (!url.startsWith('/evalgame/')) return next();
            let rel: string;
            try {
                rel = decodeURIComponent(url.slice('/evalgame/'.length));
            } catch {
                res.statusCode = 400;
                res.end('bad path');
                return;
            }
            const file = resolve(root, rel);
            if (file !== root && !file.startsWith(root + sep)) {
                res.statusCode = 403;
                res.end('forbidden');
                return;
            }
            let target = file;
            try {
                if (statSync(target).isDirectory()) target = join(target, 'index.html');
            } catch {
                /* falls to the existsSync check */
            }
            if (!existsSync(target)) {
                res.statusCode = 404;
                res.end('not found');
                return;
            }
            res.setHeader('Content-Type', EVALGAME_MIME[extname(target).toLowerCase()] ?? 'application/octet-stream');
            res.setHeader('Cache-Control', 'no-cache');
            res.end(readFileSync(target));
        });
    },
};

const models404 = {
    name: 'models-404',
    configureServer(server: { middlewares: { use: Function } }) {
        server.middlewares.use((req: any, res: any, next: Function) => {
            const url = (req.url ?? '').split('?')[0];
            if (url.startsWith('/models/') && !existsSync(join(r('public'), url))) {
                res.statusCode = 404;
                res.end('not found');
                return;
            }
            next();
        });
    },
};

// copyPublicDir ships all of public/ in the bundle — including models/,
// 5.8 GB of dev-only weights the vlm/sd benches fetch at dev time (and
// that fall back to the HF CDN when they're not staged). Copy public/
// minus models/ ourselves so `vite build` stays ~200 MB. Both bundles
// need it: the deploy (lit) build serves fonts/ and library.json from the
// same tree.
const publicSansModels = (defaultOutDir: string, brand: AppBrand, explicitBrand: boolean) => {
    let targetOutDir = defaultOutDir;
    return {
        name: 'public-sans-models',
        apply: 'build' as const,
        configResolved(cfg: { build: { outDir: string } }) {
            targetOutDir = cfg.build.outDir || defaultOutDir;
        },
        closeBundle() {
            const dest = resolve(r('.'), targetOutDir);
            const modelsDir = join(r('public'), 'models');
            cpSync(r('public'), dest, {
                recursive: true,
                filter: (src: string) => !src.startsWith(modelsDir),
            });
            if (explicitBrand) {
                for (const file of brandedPublicFiles) {
                    const path = join(dest, file);
                    writeFileSync(path, brandPublic(file, readFileSync(path, 'utf8'), brand));
                }
                writeFileSync(join(dest, 'app-brand'), `${brand.id}\n`);
            }
        },
    };
};

// `data-url` cells fetch remote tables from the page — hosts that send
// no `Access-Control-Allow-Origin` (e.g. plain Cloudflare workers) are
// unreadable cross-origin, so `GET /__fetch?u=<url>` proxies the body
// (`&warc=1`: answered as one WARC `response` record — src/warckit.ts)
// same-origin. Dev only; a deployed build has no middleware and the
// fallback fetch simply fails, like `image-url` on a CORS-strict host.
// ── dev-server guards (see data/security-audit-*: M1) ──
// The dev server is reachable by any web page you visit (it can make
// requests to localhost) and, under `vite --host`, by the whole LAN.
// Requests from another origin are refused, and the fetch proxy won't
// reach private/loopback/link-local addresses.
/// `req.url` can be a bare `//` (a browser navigating a double-slashed
/// URL) which `new URL` now rejects — a middleware must never crash the
/// server on a weird path.
function reqUrl(req: any): URL | null {
    try {
        return new URL(req.url ?? '', 'http://x');
    } catch {
        return null;
    }
}

/// A request from a page served by this dev server (or no browser at all,
/// e.g. curl/e2e): Origin/Referer missing or matching our Host.
function sameOrigin(req: any): boolean {
    const origin = req.headers.origin ?? req.headers.referer;
    if (!origin) return true;
    try {
        return new URL(origin).host === req.headers.host;
    } catch {
        return false;
    }
}
function isPrivateIp(ip: string): boolean {
    const v4 = ip.startsWith('::ffff:') ? ip.slice(7) : ip;
    const m = /^(\d+)\.(\d+)\.(\d+)\.(\d+)$/.exec(v4);
    if (m) {
        const [a, b] = [Number(m[1]), Number(m[2])];
        return a === 10 || a === 127 || a === 0 || (a === 169 && b === 254) || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168) || (a === 100 && b >= 64 && b <= 127);
    }
    const s = ip.toLowerCase();
    return s === '::1' || s === '::' || s.startsWith('fc') || s.startsWith('fd') || s.startsWith('fe80');
}
function refuse(res: any, code: number, msg: string) {
    res.statusCode = code;
    res.end(msg);
}

const fetchProxy = {
    name: 'fetch-proxy',
    configureServer(server: { middlewares: { use: Function } }) {
        server.middlewares.use(async (req: any, res: any, next: Function) => {
            const url = reqUrl(req);
            if (!url) return next();
            if (url.pathname !== '/__fetch') return next();
            if (!sameOrigin(req)) return refuse(res, 403, '__fetch: cross-origin request refused');
            const u = url.searchParams.get('u') ?? '';
            if (!/^https?:\/\//.test(u)) {
                res.statusCode = 400;
                res.end('__fetch needs ?u=<http(s) url>');
                return;
            }
            // No SSRF into the LAN/this machine: resolve and check every
            // address. (A DNS answer can still change between this lookup
            // and fetch's own — a dev-only proxy accepts that residual.)
            try {
                const { lookup } = await import('node:dns/promises');
                const host = new URL(u).hostname.replace(/^\[|\]$/g, '');
                const addrs = await lookup(host, { all: true });
                if (!addrs.length || addrs.some((a) => isPrivateIp(a.address)))
                    return refuse(res, 403, '__fetch: private/loopback addresses are not proxied');
            } catch (e) {
                return refuse(res, 502, `__fetch: ${e}`);
            }
            // Optional, opt-in: say who is fetching and why. `ref=<url>`
            // goes out as Referer and `ua=<text>` as a `(+text)` comment
            // on the User-Agent, the way crawlers name a contact page, so
            // a site that reads its logs can find, say, the discussion
            // page about the file. Neither is sent unless asked for, and
            // neither may carry a line break (no header injection).
            const headers: Record<string, string> = {};
            const ref = url.searchParams.get('ref');
            if (ref) {
                if (!/^https?:\/\/[^\s]{1,2000}$/.test(ref)) return refuse(res, 400, '__fetch: ref must be one http(s) URL');
                headers['referer'] = ref;
            }
            const ua = url.searchParams.get('ua');
            if (ua) {
                if (!/^[\x20-\x7e]{1,300}$/.test(ua)) return refuse(res, 400, '__fetch: ua must be up to 300 printable ASCII characters');
                headers['user-agent'] = `Nina/dev (+${ua})`;
            }
            const date = new Date().toISOString();
            fetch(u, { redirect: 'error', headers }).then(async (r) => {
                const body = new Uint8Array(await r.arrayBuffer());
                if (url.searchParams.get('warc') === '1') {
                    // The proxy tier of docs/warc.md D3: one `response`
                    // record — status line and every header the browser
                    // couldn't see. Node's fetch already undid any
                    // Content-Encoding, so the record says so: those
                    // headers go and Content-Length is the body we hold.
                    const { WARCRecord, WARCSerializer } = await import('warcio');
                    const httpHeaders: [string, string][] = [];
                    r.headers.forEach((v, k) => {
                        if (!/^(content-encoding|transfer-encoding|content-length)$/i.test(k)) httpHeaders.push([k, v]);
                    });
                    httpHeaders.push(['content-length', String(body.byteLength)]);
                    const rec = WARCRecord.create(
                        {
                            url: u,
                            date,
                            type: 'response',
                            warcVersion: 'WARC/1.1',
                            statusline: `HTTP/1.1 ${r.status} ${r.statusText}`.trim(),
                            httpHeaders,
                            warcHeaders: { 'WARC-Nina-Via': 'dev-proxy' },
                        },
                        [body],
                    );
                    res.statusCode = 200;
                    res.setHeader('content-type', 'application/warc');
                    res.end(Buffer.from(await WARCSerializer.serialize(rec)));
                    return;
                }
                res.statusCode = r.status;
                res.setHeader('content-type', r.headers.get('content-type') ?? 'application/octet-stream');
                res.end(Buffer.from(body));
            }).catch((e) => {
                res.statusCode = 502;
                res.end(String(e));
            });
        });
    },
};

// ⚡/first-load item 5 — "first response carries the page". The URL
// fragment never reaches the server, so the page's last snapshot rides
// the request right after the HTML: a visiting app PUTs its rendered
// state (cards + baked prose) once it has it, and a cold boot GETs it
// by the hash's `owner/name` and paints it while the bundle, wasm and
// link still come up. Files live under `.devnet/snaps/<enc name>.json`,
// alongside the seed's other devnet state. Same-origin like /__fetch —
// a snapshot is a private page's content, so a foreign site must not
// read or plant one; a stale or planted snapshot is advisory anyway,
// the synced doc replaces it.
const SNAP_DIR = r('.devnet/snaps');
const SNAP_MAX = 8 << 20;
const snapFile = (name: string) =>
    name.length > 0 && name.length <= 300 ? join(SNAP_DIR, `${encodeURIComponent(name)}.json`) : null;
const pageSnap = {
    name: 'page-snap',
    configureServer(server: { middlewares: { use: Function } }) {
        server.middlewares.use((req: any, res: any, next: Function) => {
            const url = reqUrl(req);
            if (!url || !url.pathname.startsWith('/__snap/')) return next();
            if (!sameOrigin(req)) return refuse(res, 403, '__snap: cross-origin request refused');
            const file = snapFile(decodeURIComponent(url.pathname.slice('/__snap/'.length)));
            if (!file) return refuse(res, 400, '__snap: bad page name');
            if (req.method === 'GET') {
                try {
                    const body = readFileSync(file);
                    res.setHeader('Content-Type', 'application/json');
                    res.setHeader('Cache-Control', 'no-cache');
                    res.end(body);
                } catch {
                    // No snapshot yet is the normal first visit, not a
                    // failure: 204 keeps the boot's probe out of the
                    // console's error list (the boot reads it as none).
                    res.statusCode = 204;
                    res.end();
                }
                return;
            }
            if (req.method === 'PUT') {
                const chunks: Buffer[] = [];
                let n = 0;
                req.on('data', (c: Buffer) => {
                    n += c.length;
                    if (n <= SNAP_MAX) chunks.push(c);
                });
                req.on('end', () => {
                    if (n > SNAP_MAX) return refuse(res, 413, '__snap: snapshot too large');
                    try {
                        JSON.parse(Buffer.concat(chunks).toString('utf8'));
                    } catch {
                        return refuse(res, 400, '__snap: body must be JSON');
                    }
                    mkdirSync(SNAP_DIR, { recursive: true });
                    writeFileSync(file, Buffer.concat(chunks));
                    res.statusCode = 200;
                    res.end('ok');
                });
                return;
            }
            refuse(res, 405, '__snap: GET or PUT');
        });
    },
};

// The [[diff]] page's compile bridge: `GET /lit-diffbuild` reports the
// toolchain descriptor (rustc -Vv line, backend/linker content shas,
// flags) so the client can reproduce the build key; `POST` takes
// {source, mode?} and returns {key, cached, llvm, pliron(b64), log}.
// The engine is scripts/diffbuild.mjs — the same module the CLI
// drives, so this route is a thin shell. Dev only (apply:'serve');
// the deployed home is a same-JSON route on `literate --serve`
// (host/app/src/serve.rs). sameOrigin-guarded like /__fetch.
// Same-origin wake for Nina Prompt / hold-`v` talk: the page POSTs to
// `/__bb-wake/wake` and we shell out to `bb thread tell`. Avoids a
// separate `bb-wake` process and the localhost↔127.0.0.1 fetch failures
// Chromium hits against a second loopback server.
// Same-origin proxy to the warm Bonsai2 MLX server (serve.py on :8765).
// Nina talk hits `/__mlx/generate` so the browser never cross-origin
// fetches loopback; stock mlx_lm cannot load this pack — only that server.
const mlxProxy = {
    name: 'mlx-proxy',
    apply: 'serve' as const,
    configureServer(server: { middlewares: { use: Function } }) {
        const UP = (process.env.BONSAI_URL || 'http://127.0.0.1:8765').replace(/\/$/, '');
        server.middlewares.use(async (req: any, res: any, next: Function) => {
            const url = reqUrl(req);
            if (!url) return next();
            if (url.pathname !== '/__mlx/generate' && url.pathname !== '/__mlx/health') return next();
            if (!sameOrigin(req)) return refuse(res, 403, '__mlx: cross-origin request refused');
            if (req.method === 'OPTIONS') {
                res.statusCode = 204;
                res.end();
                return;
            }
            const dest = url.pathname === '/__mlx/health' ? `${UP}/health` : `${UP}/generate`;
            const chunks: Buffer[] = [];
            req.on('data', (c: Buffer) => chunks.push(c));
            req.on('end', () => {
                void (async () => {
                    try {
                        const r = await fetch(dest, {
                            method: req.method,
                            headers: { 'content-type': 'application/json' },
                            body: req.method === 'POST' ? Buffer.concat(chunks) : undefined,
                            signal: AbortSignal.timeout(180_000),
                        });
                        const buf = Buffer.from(await r.arrayBuffer());
                        res.statusCode = r.status;
                        res.setHeader('content-type', r.headers.get('content-type') ?? 'application/json');
                        res.end(buf);
                    } catch (e) {
                        const cause = e as Error & { cause?: { code?: string; message?: string } };
                        const code = cause.cause?.code || (cause as NodeJS.ErrnoException).code;
                        const msg = String(cause.message ?? e);
                        res.statusCode = 502;
                        res.setHeader('content-type', 'application/json');
                        res.end(
                            JSON.stringify({
                                ok: false,
                                error: [
                                    code ? `${code}: ${msg}` : msg,
                                    `upstream ${UP}`,
                                    'start with: npm run mlx  (bonsai2-27b-mlx/serve.py on :8765)',
                                ].join(' — '),
                            }),
                        );
                    }
                })();
            });
        });
    },
};

// r[impl companion.local] — Same-origin proxy to the warm diffusion
// companion (host/diff/serve_diff.py on :8767). `gen` image cells POST
// `/__diff/generate`; the reply's PNG bakes into the page like an
// `image-url` fetch.
const diffProxy = {
    name: 'diff-proxy',
    apply: 'serve' as const,
    configureServer(server: { middlewares: { use: Function } }) {
        const UP = (process.env.DIFF_URL || 'http://127.0.0.1:8767').replace(/\/$/, '');
        server.middlewares.use(async (req: any, res: any, next: Function) => {
            const url = reqUrl(req);
            if (!url) return next();
            if (url.pathname !== '/__diff/generate' && url.pathname !== '/__diff/health') return next();
            if (!sameOrigin(req)) return refuse(res, 403, '__diff: cross-origin request refused');
            if (req.method === 'OPTIONS') {
                res.statusCode = 204;
                res.end();
                return;
            }
            const dest = url.pathname === '/__diff/health' ? `${UP}/health` : `${UP}/generate`;
            const chunks: Buffer[] = [];
            req.on('data', (c: Buffer) => chunks.push(c));
            req.on('end', () => {
                void (async () => {
                    try {
                        const r = await fetch(dest, {
                            method: req.method,
                            headers: { 'content-type': 'application/json' },
                            body: req.method === 'POST' ? Buffer.concat(chunks) : undefined,
                            signal: AbortSignal.timeout(600_000),
                        });
                        const buf = Buffer.from(await r.arrayBuffer());
                        res.statusCode = r.status;
                        res.setHeader('content-type', r.headers.get('content-type') ?? 'application/json');
                        res.end(buf);
                    } catch (e) {
                        const cause = e as Error & { cause?: { code?: string; message?: string } };
                        const code = cause.cause?.code || (cause as NodeJS.ErrnoException).code;
                        const msg = String(cause.message ?? e);
                        res.statusCode = 502;
                        res.setHeader('content-type', 'application/json');
                        res.end(
                            JSON.stringify({
                                ok: false,
                                error: [
                                    code ? `${code}: ${msg}` : msg,
                                    `upstream ${UP}`,
                                    'start with: npm run diff  (host/diff/serve_diff.py on :8767)',
                                ].join(' — '),
                            }),
                        );
                    }
                })();
            });
        });
    },
};

// r[impl companion.local] — Same-origin proxy to the MapAnything
// companion (host/mapany/serve_mapany.py, loopback :8767's neighbour
// on :8769 — or a LAN GPU box via MAPANY_URL). `scan` model cards
// POST `/__mapany/scan`, poll `/__mapany/jobs/<id>`, then GET
// `/…/result` for the GLB that bakes into the page.
const mapanyProxy = {
    name: 'mapany-proxy',
    apply: 'serve' as const,
    configureServer(server: { middlewares: { use: Function } }) {
        const UP = (process.env.MAPANY_URL || 'http://127.0.0.1:8769').replace(/\/$/, '');
        server.middlewares.use(async (req: any, res: any, next: Function) => {
            const url = reqUrl(req);
            if (!url) return next();
            if (!url.pathname.startsWith('/__mapany/')) return next();
            if (!sameOrigin(req)) return refuse(res, 403, '__mapany: cross-origin request refused');
            if (req.method === 'OPTIONS') {
                res.statusCode = 204;
                res.end();
                return;
            }
            const dest = `${UP}${url.pathname.slice('/__mapany'.length)}`;
            const chunks: Buffer[] = [];
            req.on('data', (c: Buffer) => chunks.push(c));
            req.on('end', () => {
                void (async () => {
                    try {
                        const r = await fetch(dest, {
                            method: req.method,
                            headers: { 'content-type': 'application/json' },
                            body: req.method === 'POST' ? Buffer.concat(chunks) : undefined,
                            signal: AbortSignal.timeout(600_000),
                        });
                        const buf = Buffer.from(await r.arrayBuffer());
                        res.statusCode = r.status;
                        res.setHeader('content-type', r.headers.get('content-type') ?? 'application/json');
                        res.end(buf);
                    } catch (e) {
                        const cause = e as Error & { cause?: { code?: string; message?: string } };
                        const code = cause.cause?.code || (cause as NodeJS.ErrnoException).code;
                        const msg = String(cause.message ?? e);
                        res.statusCode = 502;
                        res.setHeader('content-type', 'application/json');
                        res.end(
                            JSON.stringify({
                                ok: false,
                                error: [
                                    code ? `${code}: ${msg}` : msg,
                                    `upstream ${UP}`,
                                    'start with: npm run mapany  (host/mapany/serve_mapany.py on :8769)',
                                ].join(' — '),
                            }),
                        );
                    }
                })();
            });
        });
    },
};

const bbWake = {
    name: 'bb-wake',
    apply: 'serve' as const,
    configureServer(server: { middlewares: { use: Function } }) {
        const BB = process.env.BB_CLI || 'bb';
        server.middlewares.use(async (req: any, res: any, next: Function) => {
            const url = reqUrl(req);
            if (!url) return next();
            if (url.pathname !== '/__bb-wake/wake' && url.pathname !== '/__bb-wake/health') return next();
            if (!sameOrigin(req)) return refuse(res, 403, '__bb-wake: cross-origin request refused');
            res.setHeader('content-type', 'application/json');
            if (url.pathname === '/__bb-wake/health') {
                res.end(JSON.stringify({ ok: true, service: 'bb-wake', via: 'vite' }));
                return;
            }
            if (req.method === 'OPTIONS') {
                res.statusCode = 204;
                res.end();
                return;
            }
            if (req.method !== 'POST') return refuse(res, 405, 'POST only');
            let raw = '';
            req.on('data', (c: Buffer) => (raw += c));
            req.on('end', () => {
                void (async () => {
                    try {
                        const w = JSON.parse(raw || '{}') as {
                            thread?: string;
                            page?: string;
                            pageId?: string;
                            card?: string;
                            body?: string;
                            href?: string;
                        };
                        const thread = String(w.thread ?? '').trim();
                        const body = String(w.body ?? '').trim();
                        if (!thread.startsWith('thr_')) {
                            res.statusCode = 400;
                            res.end(JSON.stringify({ ok: false, error: 'thread must be thr_…' }));
                            return;
                        }
                        if (!body) {
                            res.statusCode = 400;
                            res.end(JSON.stringify({ ok: false, error: 'empty body' }));
                            return;
                        }
                        const message = formatWakeMessage({ ...w, body });
                        const result = await new Promise<{ ok: boolean; err: string }>((resolve) => {
                            const child = spawn(BB, ['thread', 'tell', thread, '--message-file', '-', '--mode', 'auto'], {
                                stdio: ['pipe', 'pipe', 'pipe'],
                                env: process.env,
                            });
                            let err = '';
                            child.stderr.on('data', (c: Buffer) => (err += c));
                            child.on('error', (e) => resolve({ ok: false, err: String(e) }));
                            child.on('close', (code) => resolve({ ok: code === 0, err }));
                            child.stdin.write(message);
                            child.stdin.end();
                        });
                        if (!result.ok) {
                            res.statusCode = 502;
                            res.end(JSON.stringify({ ok: false, error: (result.err || 'bb tell failed').trim().slice(0, 500) }));
                            return;
                        }
                        res.end(JSON.stringify({ ok: true }));
                    } catch (e) {
                        res.statusCode = 500;
                        res.end(JSON.stringify({ ok: false, error: String((e as Error).message ?? e) }));
                    }
                })();
            });
        });
    },
};

const diffBuild = {
    name: 'diff-build',
    apply: 'serve' as const,
    configureServer(server: { middlewares: { use: Function } }) {
        let handler: Promise<typeof import('./scripts/diffbuildBridge.mjs')> | null = null;
        const mod = () => (handler ??= import('./scripts/diffbuildBridge.mjs' as string));
        server.middlewares.use(async (req: any, res: any, next: Function) => {
            const url = reqUrl(req);
            if (!url) return next();
            if (url.pathname !== '/lit-diffbuild') return next();
            if (!sameOrigin(req)) return refuse(res, 403, 'lit-diffbuild: cross-origin request refused');
            // The handler itself is transport-agnostic — same code path
            // the standalone test server and (later) `literate --serve`
            // run. Only the origin check is vite's.
            if (!(await (await mod()).handleDiffBuild(req, res))) next();
        });
    },
};

// Stale-wasm canary — a pkg older than its crate sources produces
// phantom `live: ×` pills (new builtins read as missing), or import
// errors. Dev starts vite at once (`npm run dev` no longer builds wasm) — so
// at start, warn about every pkg older than its crate sources or with a
// stale sidecar (tools/memex-wasm/wasm-guard.lina, names check off: dev builds
// keep names on purpose). Then guard the sidecars per request: the
// loader fetches `<name>.wasm.gz`/`.br` before `<name>.wasm`, and a
// sidecar older than its `.wasm` (a build that skipped the gzip step)
// ships old code against new JS glue — the library join broke this way
// with an import error. Such a sidecar answers 404 here, so the loader
// falls through to the fresh `.wasm`, and the terminal says so.
const olderSec = (a: number, b: number) => Math.floor(a / 1000) < Math.floor(b / 1000);
const wasmFresh = {
    name: 'wasm-fresh',
    apply: 'serve' as const,
    configureServer(server: { middlewares: { use: Function } }) {
        // The guard is pure Lina; a warm run takes about a second (stat-keyed cache).
        const root = r('../..');
        const lina = toolCmd(root, 'lina');
        if (!lina) console.warn('[wasm-fresh] no lina binary: build it, or set LINA_BIN');
        else execFile(lina.cmd, [...lina.pre, 'run', join(root, 'tools/memex-wasm/wasm-guard.lina'), '--', '--no-names'], { cwd: root }, (err, stdout) => {
            const fails = String(stdout ?? '').split('\n').filter((l) => l.includes('FAIL'));
            for (const l of fails) console.warn(`[wasm-fresh] ${l.trim().replace(/^FAIL /, '')}`);
            if (err && !fails.length) console.warn(`[wasm-fresh] stale check failed: ${err.message}`);
        });
        const warned = new Set<string>();
        server.middlewares.use((req: any, res: any, next: Function) => {
            const path = (req.url ?? '').split('?')[0];
            if (!/\.wasm\.(gz|br)$/.test(path)) return next();
            let rel: string;
            try {
                rel = decodeURIComponent(path);
            } catch {
                return next();
            }
            const cands = rel.startsWith('/@fs/') ? [rel.slice(4)] : [join(r('.'), rel), join(r('public'), rel)];
            for (const side of cands) {
                const wasm = side.replace(/\.(gz|br)$/, '');
                let s: number, w: number;
                try {
                    s = statSync(side).mtimeMs;
                    w = statSync(wasm).mtimeMs;
                } catch {
                    continue;
                }
                if (!olderSec(s, w)) return next();
                if (!warned.has(side)) {
                    warned.add(side);
                    console.warn(
                        `\n[wasm-fresh] STALE SIDECAR ${side}\n` +
                            `  is older than its .wasm — serving 404 so the loader takes the .wasm.\n` +
                            `  Fix: gzip -9kf ${wasm}  (or rebuild the module with its npm run wasm:* script)\n`,
                    );
                }
                return refuse(res, 404, 'stale wasm sidecar (older than its .wasm)');
            }
            next();
        });
    },
};

// A rebuilt wasm package needs a dev-server restart. Rolldown's bundled
// dev keeps serving each `.wasm?url` import's first bytes, so after an
// `npm run wasm*` the browser pairs new JS glue with old wasm and fails
// with "import object field '__wbg_…' is not a Function". AGENTS.md said
// to restart vite by hand; on 2026-11-20 three rebuilds forgot, and every
// eval, prose card and nushell broke for whoever had the app open. This
// watches the packages and restarts once a rebuild has been quiet for
// 15 s (wasm-pack writes the glue, then the wasm, then the .gz, seconds
// apart). Frozen browser bodies have no HMR client and do not notice.
/// Whether the standalone typeset module is built (⚡/typeset-module). When
/// it is not, its alias points at src/typesetstub-pkg (same file names).
const TYPESET_PKG = existsSync(r('../typeset-wasm/pkg/literate_typeset_wasm.js')) && existsSync(r('../typeset-wasm/pkg/literate_typeset_wasm_bg.wasm'));
/// Whether the racer wasm is built (🧊/racer-wasm). world3d.ts imports it
/// on the first `jcar`, and a missing or empty pkg would break that import;
/// the alias then points at src/racerstub-pkg.
const RACER_PKG = existsSync(r('../racer/pkg/racer.js')) && existsSync(r('../racer/pkg/racer_bg.wasm')) && statSync(r('../racer/pkg/racer_bg.wasm')).size > 8;

// App.svelte's <style> block splices app/styles/*.css in as preprocess
// `dependencies` — they are not modules, so rolldown's dev engine never
// learns they changed and the served bundle keeps the old rules until a
// hand restart (two e2e readings shipped phantom CSS on 2026-11-25;
// the svelte plugin's virtual 'change' on the dependant only invalidates
// vite's module graph, which bundledDev bypasses). Watch the dir and
// force a regeneration once a save has been quiet for a second, then
// tell live clients to reload. A `triggerFullBuild` rebuilds in place —
// cheaper than the wasm case's full server restart.
const stylesRebuild = {
    name: 'styles-rebuild',
    apply: 'serve' as const,
    configureServer(server: any) {
        const dir = r('src/app/styles');
        if (!existsSync(dir)) return;
        let timer: ReturnType<typeof setTimeout> | null = null;
        const watcher = watch(dir, (_ev, file) => {
            if (!file || !String(file).endsWith('.css')) return;
            if (timer) clearTimeout(timer);
            timer = setTimeout(() => {
                timer = null;
                const bd = server.environments?.client?.bundledDev;
                const eng = bd?.devEngine;
                if (!eng?.triggerFullBuild) return;
                eng.triggerFullBuild();
                void (eng.ensureLatestBuildOutput?.() ?? Promise.resolve())
                    .catch(() => {})
                    .then(() => {
                        bd?.hot?.send?.({ type: 'full-reload' });
                        console.warn(`[styles-rebuild] app/styles changed: bundle regenerated`);
                    });
            }, 1000);
        });
        server.httpServer?.once('close', () => {
            if (timer) clearTimeout(timer);
            watcher.close();
        });
    },
};

// The same gap for a component's own <style> block. An edit to a .svelte
// file reaches the browser's script, but its CSS (the svelte plugin's
// virtual `?svelte&type=style` module) kept the old rules in bundled
// dev, through reloads, until vite restarted: a `pointer-events` fix in
// WidgetCard.svelte stayed invisible to a live session
// (docs/devlog/fieldguide-2026-12-01.md, papercut 15;
// e2e/svelte_css_stale_try.js). Remember each component's <style> text
// and regenerate the bundle when one changes. A script-only edit costs
// nothing here.
const svelteStylesRebuild = {
    name: 'svelte-styles-rebuild',
    apply: 'serve' as const,
    configureServer(server: any) {
        const root = r('src');
        const styleOf = (file: string) => {
            try {
                const m = readFileSync(file, 'utf8').match(/<style[^>]*>([\s\S]*?)<\/style>/);
                return m ? createHash('sha1').update(m[1]).digest('hex') : '';
            } catch {
                return null;
            }
        };
        const seen = new Map<string, string | null>();
        const scan = (dir: string) => {
            for (const e of readdirSync(dir, { withFileTypes: true })) {
                const p = join(dir, e.name);
                if (e.isDirectory()) scan(p);
                else if (e.name.endsWith('.svelte')) seen.set(p, styleOf(p));
            }
        };
        scan(root);
        let timer: ReturnType<typeof setTimeout> | null = null;
        const changed = new Set<string>();
        const watcher = watch(root, { recursive: true }, (_ev, file) => {
            if (!file || !String(file).endsWith('.svelte')) return;
            const p = join(root, String(file));
            const now = styleOf(p);
            if (now === seen.get(p)) return;
            seen.set(p, now);
            changed.add(String(file));
            if (timer) clearTimeout(timer);
            timer = setTimeout(() => {
                timer = null;
                const bd = server.environments?.client?.bundledDev;
                const eng = bd?.devEngine;
                if (!eng?.triggerFullBuild) return;
                const names = [...changed].join(', ');
                changed.clear();
                eng.triggerFullBuild();
                void (eng.ensureLatestBuildOutput?.() ?? Promise.resolve())
                    .catch(() => {})
                    .then(() => {
                        bd?.hot?.send?.({ type: 'full-reload' });
                        console.warn(`[svelte-styles-rebuild] <style> changed in ${names}: bundle regenerated`);
                    });
            }, 1000);
        });
        server.httpServer?.once('close', () => {
            if (timer) clearTimeout(timer);
            watcher.close();
        });
    },
};

const wasmRestart = {
    name: 'wasm-restart',
    apply: 'serve' as const,
    configureServer(server: any) {
        const dirs = ['../wasm/pkg', '../wasm/pkg-lite', '../mls-wasm/pkg', '../nu/pkg', '../py/pkg', '../typeset-wasm/pkg', '../racer/pkg', '../shokado-wasm/pkg'].map((d) => r(d)).filter((d) => existsSync(d));
        let timer: ReturnType<typeof setTimeout> | null = null;
        const changed = new Set<string>();
        const watchers = dirs.map((d) =>
            watch(d, (_ev, file) => {
                if (!file || !/(_bg\.wasm|\.js)$/.test(String(file))) return;
                changed.add(d);
                if (timer) clearTimeout(timer);
                timer = setTimeout(() => {
                    timer = null;
                    console.warn(`[wasm-restart] rebuilt: ${[...changed].join(', ')}: restarting the dev server so glue and wasm match`);
                    changed.clear();
                    if (process.env.LIT_DEVNET_RESPAWN) {
                        // devnet.mjs respawns a fresh vite child on exit. Process
                        // death is the only memory return no leak can defeat:
                        // server.restart() is in-process, so each cycle's residue
                        // (watchers, old module graphs) accumulates permanently.
                        console.warn('[wasm-restart] respawner present: exiting so devnet respawns a fresh process');
                        process.exit(0);
                    }
                    server.restart().catch((e: unknown) => console.warn(`[wasm-restart] restart failed: ${e}`));
                }, 15_000);
            }),
        );
        server.httpServer?.once('close', () => {
            if (timer) clearTimeout(timer);
            for (const w of watchers) w.close();
        });
    },
};

// Deploy builds (`--mode lit`) host on Cloudflare Pages, which caps
// uploaded files at 25 MiB — literate's wasm is ~80 MB. Emit the module
// twice instead: `*.wasm.br` (brotli q11, ~40-55% smaller than gzip on
// this module) and `*.wasm.gz` (the fallback); `src/wasmload.ts` fetches
// `.br` first, and `_headers` stamps `Content-Encoding: br` on it so the
// browser decodes transparently — no client-side decoder needed. If a
// host ever drops that header the br bytes fail the magic sniff and the
// loader falls through to `.gz`. `X-Decoded-Length` keeps the boot
// veil's progress denominator in decoded units.
const brHeaders: string[] = [];
const wasmGzip = {
    name: 'wasm-gzip',
    apply: 'build' as const,
    async generateBundle(this: any, _opts: any, bundle: Record<string, any>) {
        // q11 brotli on ~250 MB of wasm is ~10 min serial — the async
        // form runs on libuv's threadpool so the modules compress in
        // parallel.
        const wasms = Object.entries(bundle).filter(
            ([n, a]: [string, any]) => a.type === 'asset' && n.endsWith('.wasm'),
        );
        const brs = await Promise.all(
            wasms.map(
                ([, a]: [string, any]) =>
                    new Promise<Buffer>((res, rej) =>
                        brotliCompress(
                            a.source as Uint8Array,
                            { params: { [constants.BROTLI_PARAM_QUALITY]: 11 } },
                            (e, out) => (e ? rej(e) : res(out)),
                        ),
                    ),
            ),
        );
        for (const [i, [fileName, asset]] of wasms.entries()) {
            const bytes = (asset as any).source as Uint8Array;
            this.emitFile({ type: 'asset', fileName: `${fileName}.br`, source: brs[i] });
            this.emitFile({
                type: 'asset',
                fileName: `${fileName}.gz`,
                source: gzipSync(bytes, { level: 9 }),
            });
            // Static hosts that can't emit per-file X-Decoded-Length
            // (Caddy) serve the decoded size as a one-line sidecar the
            // loader reads on the Content-Encoding: br path.
            this.emitFile({
                type: 'asset',
                fileName: `${fileName}.br.dlen`,
                source: `${bytes.byteLength}`,
            });
            brHeaders.push(
                `/${fileName}.br\n  Content-Encoding: br\n  X-Decoded-Length: ${bytes.byteLength}`,
            );
            // The @dimforge rapier packages are wasm-pack *bundler*
            // output: rolldown emits a bare instantiateStreaming(fetch)
            // of the `.wasm` URL, no wasmStream probe — a deleted raw
            // file is a 404 there. Our own `--target web` pkgs only
            // need the .br/.gz sidecars (wasmStream fetches those).
            if (!/^assets\/rapier_wasm/.test(fileName)) delete bundle[fileName];
        }
        // Pre-compress production JS chunks and CSS assets at Brotli q11 + gzip -9
        // alongside `.wasm.br` so static hosts (Caddy `precompressed br gzip`,
        // nginx `brotli_static`, CDN origin) serve max-ratio wire bytes instead
        // of on-the-fly q4-q6. Raw `.js`/`.css` files stay in the bundle.
        const textAssets: Array<[string, Uint8Array]> = [];
        for (const [fileName, entry] of Object.entries(bundle)) {
            if (entry.type === 'chunk' && fileName.endsWith('.js')) {
                const buf = Buffer.from(entry.code as string, 'utf8');
                if (buf.byteLength >= 1024) textAssets.push([fileName, buf]);
            } else if (entry.type === 'asset' && fileName.endsWith('.css')) {
                const raw = entry.source;
                const buf = typeof raw === 'string' ? Buffer.from(raw, 'utf8') : Buffer.from(raw as Uint8Array);
                if (buf.byteLength >= 1024) textAssets.push([fileName, buf]);
            }
        }
        const textBrs = await Promise.all(
            textAssets.map(
                ([, bytes]) =>
                    new Promise<Buffer>((res, rej) =>
                        brotliCompress(
                            bytes,
                            {
                                params: {
                                    [constants.BROTLI_PARAM_MODE]: constants.BROTLI_MODE_TEXT,
                                    [constants.BROTLI_PARAM_QUALITY]: 11,
                                    [constants.BROTLI_PARAM_SIZE_HINT]: bytes.byteLength,
                                },
                            },
                            (e, out) => (e ? rej(e) : res(out)),
                        ),
                    ),
            ),
        );
        for (const [i, [fileName, bytes]] of textAssets.entries()) {
            this.emitFile({ type: 'asset', fileName: `${fileName}.br`, source: textBrs[i] });
            this.emitFile({
                type: 'asset',
                fileName: `${fileName}.gz`,
                source: gzipSync(bytes, { level: 9 }),
            });
        }
    },
};

// The lite wasm fetch only starts at module eval — after the main chunk
// downloads and parses. A preload link overlaps it with the JS instead. `as=fetch` preloads are credential-sensitive: the
// anonymous `crossorigin` here (credentials mode 'same-origin') pairs
// with wasmload's default-credentials fetch. A `credentials: 'omit'`
// fetch misses the preload and the browser downloads the module twice. Names are hashed per
// build, so the links are stamped post-bundle from ctx.bundle.
const wasmPreload = () => {
    let base = '/';
    return {
        name: 'wasm-preload',
        apply: 'build' as const,
        configResolved(config: { base: string }) {
            base = config.base;
        },
        transformIndexHtml: {
            order: 'post' as const,
            handler(html: string, ctx: { bundle?: Record<string, any> }) {
                const bundle = ctx.bundle ?? {};
                const wasmGz = (re: RegExp) => Object.keys(bundle).filter((n) => re.test(n));
                // pkg-lite and the full module share `literate_wasm_bg-*`
                // — the boot module is the small one.
                const literate = wasmGz(/^assets\/literate_wasm_bg-.*\.wasm\.br$/).sort(
                    (a, b) => (bundle[a].source.length ?? 0) - (bundle[b].source.length ?? 0),
                )[0];
                // Only the lite module: the first page needs it to mount.
                // The darkly engine (ink) and the net module (the host link)
                // start when their modules load. Preloaded at boot they
                // shared a slow link with the app's own JS: on Fast 3G with
                // 4x CPU a cold deep link showed its first card at 44.9 s
                // with all three, 31.1 s with the lite module alone
                // (tools/first-load.mjs on dist-lit, 2026-11-28).
                // r[impl app.load.preload-lite]
                const links = [literate]
                    .filter((n): n is string => !!n)
                    .map(
                        (n) =>
                            `        <link rel="preload" href="${base}${n}" as="fetch" crossorigin />`,
                    )
                    .join('\n');
                return links ? html.replace('</head>', `${links}\n    </head>`) : html;
            },
        },
    };
};

// The first-load chunk plan. Left alone, the bundler merges the modules that
// `main` shares with the app into a lazy chunk (`experimental.chunkOptimization`
// `mergeCommonChunks`). `main` then imports that chunk statically, and
// index.html preloaded 106 files (3.53 MiB) before the first card. The rules in
// rules/chunkplan.lina give every module one coarse chunk instead:
//
//   boot-vendor, boot-core, boot-app   loaded by index.html at once
//   editor-cm, paint-engine            warmed after first paint (tier 1)
//   comms-collab, media-3d-geo         kept by the service worker (tier 2)
//
// Books and the optional wasm modules stay with the bundler and load on
// demand. `output.codeSplitting` is the option this Rolldown (1.2) supports:
// `manualChunks` and `advancedChunks` are both deprecated in its types.
//
// A group does not make a module lazy. Only a dynamic `import()` in the source
// does that, so a module that `main` or `App.svelte` reaches through static
// imports is a boot module whatever its name says (`chunkFor`).
// r[impl app.load.chunks]
const chunkPlan = (base: () => string) => {
    const normId = (s: string) => s.replaceAll('\\', '/');
    const mainId = normId(r('src/main.ts'));
    const appId = normId(r('src/App.svelte'));
    type Info = { importedIds?: readonly string[] } | null;
    type Ctx = { getModuleInfo?: (id: string) => Info } | undefined;
    let sets: { boot: Set<string>; app: Set<string> } | null = null;
    const memo = new Map<string, string>();
    const infoOf = (ctx: Ctx, id: string): Info =>
        ctx?.getModuleInfo?.(id) ?? ctx?.getModuleInfo?.(id.replaceAll('/', '\\')) ?? null;
    const reach = (ctx: Ctx, root: string): Set<string> => {
        const seen = new Set<string>([root]);
        const queue = [root];
        for (let i = 0; i < queue.length; i++) {
            for (const rawDep of infoOf(ctx, queue[i])?.importedIds ?? []) {
                const dep = normId(rawDep);
                if (!seen.has(dep)) {
                    seen.add(dep);
                    queue.push(dep);
                }
            }
        }
        return seen;
    };
    const groupOf = (rawId: string, ctx: Ctx): string => {
        const id = normId(rawId);
        const hit = memo.get(id);
        if (hit !== undefined) return hit;
        sets ??= { boot: reach(ctx, mainId), app: reach(ctx, appId) };
        const imports = (infoOf(ctx, id)?.importedIds ?? []).map((dep) => moduleKey(normId(dep)));
        const group = chunkFor(moduleKey(id), sets.boot.has(id), sets.app.has(id), imports);
        memo.set(id, group);
        return group;
    };
    // The earlier a group is listed, the higher its priority: a boot group
    // takes a module before a lazy group can pull it in as a dependency.
    const groups = [...EAGER_GROUPS, ...TIER1_GROUPS, ...TIER2_GROUPS].map((name, i) => ({
        name: (id: string, ctx: Ctx) => (groupOf(id, ctx) === name ? name : null),
        debugName: name,
        priority: 100 - i * 10,
    }));
    const manifestOf = (bundle: Record<string, any>) => {
        // Vite's `vite:build-html` plugin strips synthetic `.html` entry chunks
        // (such as `assets/main-*.js`) from the bundle after `transformIndexHtml`
        // and lifts their imports directly into `<script type="module">` tags in
        // `index.html`. Exclude `.html` facade chunks so `warm-manifest.json` and
        // `<link rel="modulepreload">` name only files that actually ship on disk.
        const isHtmlChunk = (c: any) => typeof c.facadeModuleId === 'string' && c.facadeModuleId.endsWith('.html');
        const htmlMain = Object.values(bundle).find((c) => c.type === 'chunk' && c.isEntry && c.name === 'main' && isHtmlChunk(c));
        const htmlMainImports = new Set<string>(htmlMain?.imports ?? []);
        const chunks: BuiltChunk[] = Object.values(bundle)
            .filter((c) => c.type === 'chunk' && !isHtmlChunk(c))
            .map((c) => ({
                name: c.name,
                file: c.fileName,
                imports: [...(c.imports ?? [])],
                entry: htmlMain ? htmlMainImports.has(c.fileName) : !!c.isEntry && c.name === 'main',
            }));
        return warmManifest(chunks);
    };
    const plugin = {
        name: 'chunk-plan',
        apply: 'build' as const,
        buildStart() {
            sets = null;
            memo.clear();
        },
        // tools/memex-web/chunk-budget.lina and the service worker read this file.
        // r[impl app.load.warm.manifest]
        generateBundle(this: { emitFile: (f: { type: 'asset'; fileName: string; source: string }) => void; warn: (m: string) => void }, _opts: unknown, bundle: Record<string, any>) {
            const man = manifestOf(bundle);
            if (man.leaks.length) this.warn(`chunk-plan: a boot chunk imports a lazy chunk statically: ${man.leaks.join(', ')}`);
            this.emitFile({ type: 'asset', fileName: 'warm-manifest.json', source: JSON.stringify(man, null, 1) + '\n' });
        },
        transformIndexHtml: {
            order: 'post' as const,
            handler(html: string, ctx: { path: string; bundle?: Record<string, any> }) {
                if (!ctx.bundle || !/(^|\/)index\.html$/.test(ctx.path)) return html;
                const man = manifestOf(ctx.bundle);
                const url = (f: string) => `${base()}${f}`;
                // The app shell is a dynamic import of `main`. A link per boot
                // file starts its download with the page, not after `main` ran.
                const links = man.eager
                    .filter((f) => f.endsWith('.js') && !html.includes(`"${url(f)}"`))
                    .map((f) => `        <link rel="modulepreload" crossorigin href="${url(f)}" />`);
                // A data block: the browser does not run it, so the page's
                // Content-Security-Policy needs no hash for it.
                const warm = { build: man.build, tier1: man.tier1.map(url), tier2: man.tier2.map(url) };
                const data = `        <script type="application/json" id="chunk-warm">${JSON.stringify(warm).replace(/</g, '\\u003c')}</script>`;
                return html.replace('</head>', `${[...links, data].join('\n')}\n    </head>`);
            },
        },
    };
    return { groups, plugin };
};

// Content-Security-Policy (audit M2). The list and its reasons live in
// nina/csp.lina. It is on by default for every `vite build`. LIT_CSP=1
// turns it on in dev, and LIT_CSP=0 is the kill switch if a deploy
// breaks. The inline-script hashes are taken after `%BASE_URL%` is filled
// in with the build's base (96fa1ebf), as vite does before a browser sees
// the page.
const cspFor = (base: string) => cspOf(r('index.html'), base);
const cspPlugin = (on: boolean, base: string) => ({
    name: 'csp',
    configureServer(server: { middlewares: { use: (fn: (req: { url?: string }, res: { setHeader: (k: string, v: string) => void }, next: () => void) => void) => void } }) {
        server.middlewares.use((req, res, next) => {
            const url = req.url ?? '/';
            const pathOnly = url.split('?')[0];
            if (pathOnly === '/' || pathOnly === '/index.html') {
                const fa = frameAncestorsForRequest(url, true);
                for (const [key, value] of Object.entries(devIsolationHeaders(url))) res.setHeader(key, value);
                res.setHeader(
                    'Content-Security-Policy',
                    on ? `${cspFor(base)}; frame-ancestors ${fa}` : `frame-ancestors ${fa}`,
                );
            }
            next();
        });
    },
    transformIndexHtml(html: string) {
        if (!on) return html;
        return html.replace('<head>', `<head>\n        <meta http-equiv="Content-Security-Policy" content="${cspFor(base)}" />`);
    },
    generateBundle(this: any) {
        if (!on) return;
        // Cloudflare static headers — what a <meta> CSP can't express.
        // `brHeaders` carries the wasmGzip plugin's per-asset
        // Content-Encoding/X-Decoded-Length blocks (it registers first so
        // its generateBundle has already run).
        this.emitFile({
            type: 'asset',
            fileName: '_headers',
            source:
                `/*\n  Content-Security-Policy: ${cspFor(base)}; frame-ancestors 'none'\n` +
                `  X-Content-Type-Options: nosniff\n  Referrer-Policy: strict-origin-when-cross-origin\n` +
                (brHeaders.length ? `\n${brHeaders.join('\n')}\n` : ''),
        });
    },
});

// The repo's `docs/` are mostly internal working notes — pricing,
// threat models, reviews. A doc ships in a build only when it opens with
// a `public: true` front-matter block:
//
//     ---
//     public: true
//     ---
//
// Dev serves every doc. `src/mdoc.ts` imports `virtual:lit-docs`
// instead of globbing `docs/` itself, so an unmarked doc never even
// reaches the bundle (a runtime filter would still ship its bytes).
// Images ride along only when a shipped doc references them.
const DOCS_DIR = r('../../docs');
const FEATURES_DIR = r('../../docs/features');
const FRONT = /^---\r?\n([\s\S]*?)\r?\n---\r?\n?/;
const LIT_PUBLIC = /^(?:\/\/\s*public:\s*true\s*$)/m;
const docIsPublic = (src: string) =>
    /^public:\s*true\s*$/m.test(FRONT.exec(src)?.[1] ?? '') || LIT_PUBLIC.test(src.slice(0, 256));
const stripFront = (src: string) => src.replace(FRONT, '').replace(/^(?:\/\/[^\n]*\r?\n)+\r?\n?/, '');
const litToMd = (src: string) => {
    const out: string[] = [];
    let inFence = false;
    // Collapse multi-line `#figure(image("..."), caption: [...])` blocks first.
    const collapsed = src
        .replace(/#figure\(\s*image\("([^"]+)"\)\s*,\s*caption:\s*\[\s*([\s\S]*?)\s*\]\s*\)/g, (_, p, cap) => `![${cap.replace(/\s+/g, ' ').trim()}](${p})`)
        .replace(/#box\(image\("([^"]+)"\)\)/g, '![]($1)')
        .replace(/#image\("([^"]+)"\)/g, '![]($1)');
    for (const raw of collapsed.split('\n')) {
        if (/^```/.test(raw)) {
            inFence = !inFence;
            out.push(raw);
            continue;
        }
        if (inFence) {
            out.push(raw);
            continue;
        }
        if (/^<[a-z0-9_-]+>\s*$/.test(raw)) continue;
        let line = raw;
        const h = /^(=+)\s+(.*)$/.exec(line);
        if (h) line = `${'#'.repeat(h[1].length)} ${h[2]}`;
        else if (/^#line\(/.test(line)) line = '---';
        line = line
            .replace(/#link\("([^"]+)"\)\[([^\]]*)\];?/g, '[$2]($1)')
            .replace(/#strong\[([^\]]*)\];?/g, '**$1**')
            .replace(/#emph\[([^\]]*)\];?/g, '*$1*');
        out.push(line);
    }
    return out.join('\n');
};

// The in-app source book's allowlist. Paths in the catalog and the emitted
// assets are repository-relative; the book derives the shorter display alias
// (memex/, games/, …) from this same table.
type LitSourceRoot = { root: string; repo: string; alias: string };
type LitSourceFile = { path: string; aliasPath: string; full: string; bytes: number; hash8: string; slug: string };
type LitSourceHit = { path: string; line: number; rule: string };

const LIT_SOURCE_ROOTS: LitSourceRoot[] = [
    { root: 'host/web/memex', repo: 'host/web/memex/', alias: 'memex/' },
    { root: 'host/web/games', repo: 'host/web/games/', alias: 'games/' },
    { root: 'host/web/lessons', repo: 'host/web/lessons/', alias: 'lessons/' },
    { root: 'host/web/rules', repo: 'host/web/rules/', alias: 'rules/' },
    { root: 'host/web/aswe', repo: 'host/web/aswe/', alias: 'aswe/' },
    { root: 'host/web/components', repo: 'host/web/components/', alias: 'components/' },
    { root: 'host/web/story', repo: 'host/web/story/', alias: 'story/' },
    { root: 'host/web/mel', repo: 'host/web/mel/', alias: 'mel/' },
    { root: 'host/web/evalworld', repo: 'host/web/evalworld/', alias: 'evalworld/' },
    { root: 'host/web/e2e', repo: 'host/web/e2e/', alias: 'e2e/' },
    { root: 'host/web/checks', repo: 'host/web/checks/', alias: 'checks/' },
    { root: 'host/web/test', repo: 'host/web/test/', alias: 'test/' },
    { root: 'lina/crates/library/src', repo: 'lina/crates/library/src/', alias: 'std/' },
];

const LIT_SOURCE_CAP = 200 * 1024;

export function litSourceSlug(aliasPath: string): string {
    return aliasPath
        .replace(/\.lina$/, '')
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, '-')
        .replace(/^-+|-+$/g, '');
}

export function litSourceExcluded(relPath: string, bytes = 0): boolean {
    if (!relPath.endsWith('.lina')) return true;
    if (/(^|\/)(fixtures|snapshots?)(\/|$)/.test(relPath)) return true;
    if (/(-generated|-data|_baked|\.gen)\.lina$/.test(relPath)) return true;
    return bytes > LIT_SOURCE_CAP;
}

const LIT_SOURCE_GATE: Array<{ rule: string; re: RegExp }> = [
    { rule: 'key-shape', re: /sk[-_][A-Za-z0-9_-]{20,}|ghp_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|xox[bpas]-[A-Za-z0-9-]{10,}|AIza[0-9A-Za-z_-]{35}|eyJ[A-Za-z0-9_-]{40,}/ },
    { rule: 'private-key', re: /-----BEGIN [A-Z ]*PRIVATE KEY/ },
    { rule: 'assigned-secret', re: /(token|secret|password|api[_-]?key|bearer|authorization)\s*[:=]\s*"[A-Za-z0-9_\-/+=.]{16,}"/i },
    { rule: 'url-token', re: /[?&](token|key|secret|sig)=[A-Za-z0-9_-]{8,}/i },
    { rule: 'local-path', re: /\/Users\/[A-Za-z0-9._-]+|\/home\/[A-Za-z0-9._-]+\// },
    { rule: 'infra-name', re: /[a-z0-9-]+\.ts\.net|__webhook\/[A-Za-z0-9_-]+|[a-z2-7]{16,56}\.onion\b/i },
    // Keep this expression in step with the tailnet-address rule in .gitleaks.toml.
    { rule: 'tailnet-address', re: /(?:^|[^0-9.])100\.(?:6[4-9]|[7-9][0-9]|1[01][0-9]|12[0-7])\.[0-9]{1,3}\.[0-9]{1,3}(?:[^0-9./]|$)/ },
];

const LIT_SOURCE_WAIVERS = new Set([
    // a check string in the fleet lesson, not a key
    'host/web/lessons/fleet-kit.lina\0private-key',
    // demo seeds in test fixtures, not credentials
    'host/web/memex/factotum.lina\0assigned-secret',
    'host/web/test/ctl_flows.test.lina\0assigned-secret',
]);

export function scanLitSourceText(path: string, text: string): LitSourceHit[] {
    const hits: LitSourceHit[] = [];
    text.split(/\r?\n/).forEach((line, i) => {
        for (const { rule, re } of LIT_SOURCE_GATE) {
            if (!re.test(line)) continue;
            if (LIT_SOURCE_WAIVERS.has(`${path}\0${rule}`)) continue;
            hits.push({ path, line: i + 1, rule });
        }
    });
    return hits;
}

function walkLitSourceRoot(repoRoot: string, rootDef: LitSourceRoot): Omit<LitSourceFile, 'hash8' | 'slug'>[] {
    const absRoot = join(repoRoot, rootDef.root);
    if (!existsSync(absRoot)) return [];
    const out: Omit<LitSourceFile, 'hash8' | 'slug'>[] = [];
    const visit = (abs: string, repoRel: string, aliasRel: string) => {
        for (const ent of readdirSync(abs, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
            const full = join(abs, ent.name);
            const repo = `${repoRel}${ent.name}`;
            const alias = `${aliasRel}${ent.name}`;
            if (ent.isDirectory()) {
                if (ent.name === 'fixtures' || ent.name === 'snapshot' || ent.name === 'snapshots') continue;
                visit(full, `${repo}/`, `${alias}/`);
                continue;
            }
            if (!ent.isFile()) continue;
            const bytes = statSync(full).size;
            if (litSourceExcluded(repo, bytes)) continue;
            out.push({ path: repo, aliasPath: alias, full, bytes });
        }
    };
    visit(absRoot, rootDef.repo, rootDef.alias);
    return out;
}

export function scanLitSourceFiles(repoRoot = r('../..')): LitSourceFile[] {
    const files: LitSourceFile[] = [];
    const hits: LitSourceHit[] = [];
    for (const rootDef of LIT_SOURCE_ROOTS) {
        for (const f of walkLitSourceRoot(repoRoot, rootDef)) {
            const text = readFileSync(f.full, 'utf8');
            hits.push(...scanLitSourceText(f.path, text));
            files.push({
                ...f,
                hash8: createHash('sha256').update(text).digest('hex').slice(0, 8),
                slug: litSourceSlug(f.aliasPath),
            });
        }
    }
    if (hits.length) {
        throw new Error(`lit-source secret gate:\n${hits.map((h) => `${h.path}:${h.line}: ${h.rule}`).join('\n')}`);
    }
    const bySlug = new Map<string, LitSourceFile>();
    for (const f of files) {
        const old = bySlug.get(f.slug);
        if (old) throw new Error(`lit-source slug collision: ${old.path} and ${f.path} both make ${f.slug}`);
        bySlug.set(f.slug, f);
    }
    return files;
}

const sourcePlugin = () => {
    let command: 'build' | 'serve' = 'serve';
    return {
        name: 'lit-source',
        configResolved(config: { command: 'build' | 'serve' }) {
            command = config.command;
        },
        resolveId: (id: string) => (id === 'virtual:lit-source' ? '\0virtual:lit-source' : null),
        load(this: { addWatchFile(f: string): void }, id: string) {
            if (id !== '\0virtual:lit-source') return null;
            const files = scanLitSourceFiles();
            for (const f of files) this.addWatchFile(f.full);
            const rows = files.map((f) => [f.path, f.hash8, f.bytes]);
            return `export const files = ${JSON.stringify(rows)};`;
        },
        buildStart(this: { emitFile(f: { type: 'asset'; fileName: string; source: string }): void }) {
            if (command !== 'build') return;
            for (const f of scanLitSourceFiles()) {
                this.emitFile({ type: 'asset', fileName: `source/${f.path}`, source: readFileSync(f.full, 'utf8') });
            }
        },
        configureServer(server: any) {
            server.middlewares.use((req: any, res: any, next: Function) => {
                let url = (req.url ?? '').split('?')[0];
                const base = server.config?.base ?? '/';
                if (base !== '/' && url.startsWith(base)) url = `/${url.slice(base.length)}`;
                if (!url.startsWith('/source/')) return next();
                let rel = '';
                try {
                    rel = decodeURIComponent(url.slice('/source/'.length));
                } catch {
                    res.statusCode = 404;
                    res.end('not found');
                    return;
                }
                let files: LitSourceFile[] = [];
                try {
                    files = scanLitSourceFiles();
                } catch (e) {
                    throw e;
                }
                const f = files.find((x) => x.path === rel);
                if (!f || rel.includes('..')) {
                    res.statusCode = 404;
                    res.end('not found');
                    return;
                }
                res.setHeader('Content-Type', 'text/plain; charset=utf-8');
                res.setHeader('Cache-Control', 'no-cache');
                res.end(readFileSync(f.full));
            });
        },
    };
};

// The repository feature inventory is internal prose, so it follows the
// docs rule: dev builds see it, production builds do not unless the operator
// explicitly opts in with LIT_FEATURE_BOOK=1. The virtual module keeps the
// `.memex` bytes out of a production bundle by construction rather than relying
// on tree-shaking.
const featuresPlugin = (all: boolean) => ({
    name: 'lit-features',
    resolveId: (id: string) => (id === 'virtual:lit-features' ? '\0virtual:lit-features' : null),
    load(this: { addWatchFile(f: string): void }, id: string) {
        if (id !== '\0virtual:lit-features') return null;
        if (!all && process.env.LIT_FEATURE_BOOK !== '1') return 'export const chapters = {};';
        const chapters: Record<string, string> = {};
        for (const f of readdirSync(FEATURES_DIR).sort()) {
            if (!f.endsWith('.memex')) continue;
            const full = join(FEATURES_DIR, f);
            if (!statSync(full).isFile()) continue;
            this.addWatchFile(full);
            chapters[f.replace(/\.memex$/, '')] = readFileSync(full, 'utf8');
        }
        return `export const chapters = ${JSON.stringify(chapters)};`;
    },
});

const docsPlugin = (all: boolean) => ({
    name: 'lit-docs',
    resolveId: (id: string) => (id === 'virtual:lit-docs' ? '\0virtual:lit-docs' : null),
    load(this: { addWatchFile(f: string): void }, id: string) {
        if (id !== '\0virtual:lit-docs') return null;
        const docs: Record<string, string> = {};
        let api: string | null = null;
        for (const f of readdirSync(DOCS_DIR).sort()) {
            const full = join(DOCS_DIR, f);
            if (!/\.(memex|md|txt)$/.test(f) || !statSync(full).isFile()) continue;
            this.addWatchFile(full);
            const src = readFileSync(full, 'utf8');
            if (!all && !docIsPublic(src)) continue;
            if (f === 'std-api.txt') api = stripFront(src);
            else if (f.endsWith('.memex')) docs[f.replace(/\.memex$/, '')] = litToMd(stripFront(src));
            else if (f.endsWith('.md') && !docs[f.slice(0, -3)]) docs[f.slice(0, -3)] = stripFront(src);
        }
        // Images: every one in dev; in a build, only those a shipped doc
        // names (`](tour/tiles.webp)`).
        const imgs: string[] = [];
        const walk = (dir: string, rel: string) => {
            for (const f of readdirSync(dir)) {
                const full = join(dir, f);
                const relf = rel ? `${rel}/${f}` : f;
                if (statSync(full).isDirectory()) walk(full, relf);
                else if (/\.(png|jpe?g|gif|svg|webp)$/i.test(f)) imgs.push(relf);
            }
        };
        walk(DOCS_DIR, '');
        const named = Object.values(docs).join('\n');
        const ship = all ? imgs : imgs.filter((p) => named.includes(`](${p}`) || named.includes(`](./${p}`));
        const lines = ship.map((p, i) => `import i${i} from ${JSON.stringify(join(DOCS_DIR, p) + '?url')};`);
        lines.push(`export const docs = ${JSON.stringify(docs)};`);
        lines.push(`export const apiFlat = ${JSON.stringify(api)};`);
        lines.push(`export const images = {${ship.map((p, i) => `${JSON.stringify(p)}: i${i}`).join(', ')}};`);
        return lines.join('\n');
    },
});

export default defineConfig(({ command, mode }) => {
    const brand = selectBrand(process.env.LIT_BRAND);
    const lit = mode === 'lit';
    // `--mode lit` is the deploy bundle; the base path follows the host —
    // /lit/ under the shared site, / on the app's own domain
    // (nina.family). LIT_BASE overrides; LIT_OUT picks the output dir.
    const litBase = process.env.LIT_BASE ?? '/lit/';
    // Explicit LIT_CSP wins either way; default is on for builds —
    // `vite build` is production whether it lands in dist or dist-lit —
    // and off for dev servers, where HMR needs the door open.
    const csp = process.env.LIT_CSP ? process.env.LIT_CSP !== '0' : command === 'build';
    const outDir = lit ? (process.env.LIT_OUT ?? 'dist-lit') : 'dist';
    // The CSP hashes the inline scripts with this base filled in.
    const base = lit ? litBase : '/';
    let wasmSourceDigest: string | null = null;
    try {
        wasmSourceDigest = sourceDigest(r('.'));
    } catch {}
    const wasmPkgDigest = readStamp(r('../wasm/pkg-lite'));
    // Materialize ejected `.gen.{ts,svelte.ts,svelte,test.ts}` files on Vite
    // startup/build if missing or stale, AND watch `host/web/{rules,nina,components,stores}`
    // `.lina` sources during dev so every save immediately re-ejects and triggers Vite HMR.
    const tsgenWatch = (() => {
        const repoRoot = r('../..');
        const webRoot = r('.');
        let materializedOnce = false;
        const resolveTsgenBin = (): string | null => {
            const customDebug = process.env.CARGO_TARGET_DIR ? join(process.env.CARGO_TARGET_DIR, 'debug', 'tsgen' + EXE) : null;
            const customRel = process.env.CARGO_TARGET_DIR ? join(process.env.CARGO_TARGET_DIR, 'release', 'tsgen' + EXE) : null;
            const bins = [
                join(repoRoot, 'host', 'target', 'debug', 'tsgen' + EXE),
                join(repoRoot, 'host', 'target', 'release', 'tsgen' + EXE),
                customDebug,
                customRel,
            ].filter((b): b is string => !!b && existsSync(b));
            if (!bins.length) return null;
            bins.sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs);
            return bins[0];
        };
        const ensureMaterialized = () => {
            if (materializedOnce) return;
            materializedOnce = true;
            // Fast path when `tools/memex verify dev-ready` / `web-bundle` already verified
            // `tsgen-eject` in this invocation and the outputs manifest + files are present.
            if (
                process.env.MEMEX_DAG_VERIFIED === '1' &&
                existsSync(join(webRoot, '.tsgen-outputs.ARTIFACT.json')) &&
                existsSync(join(webRoot, 'src/lina.gen.ts'))
            ) {
                return;
            }
            // `tsgen sync` first: it rewrites only the outputs whose source
            // changed and takes about 3 s. `tools/memex verify tsgen-eject`
            // reaches the same files, but the memex CLI takes about 35 s to
            // start, and this runs before vite listens, so every dev start
            // and every e2e `serve()` (30 s limit) waited on it and e2e
            // failed with "vite never came up" (2026-12-10).
            const tsgen = toolCmd(repoRoot, 'tsgen');
            try {
                if (tsgen) {
                    execFileSync(tsgen.cmd, [...tsgen.pre, 'sync'], {
                        cwd: repoRoot,
                        stdio: ['ignore', 2, 2],
                    });
                } else {
                    console.warn('[tsgen-watch] no tsgen binary or wrapper: run `cargo build -p tsgen`, or set TSGEN_BIN');
                }
            } catch (err) {
                throw new Error(`[tsgen-watch] failed to materialize ejected .gen.* files: ${err instanceof Error ? err.message : String(err)}`);
            }
        };
        return {
            name: 'tsgen-watch',
            buildStart() {
                ensureMaterialized();
            },
            configureServer(server: {
                watcher: { add: (p: string[]) => void; on: (ev: string, fn: (p: string) => void) => void };
                ws?: { send: (payload: unknown) => void };
            }) {
                ensureMaterialized();
                const dirs = [r('rules'), r('memex'), r('components'), r('stores')].filter((d) => existsSync(d));
                if (!dirs.length) return;
                server.watcher.add(dirs);
                let timer: ReturnType<typeof setTimeout> | null = null;
                let running = false;
                let pending = false;
                const runSync = () => {
                    if (running) {
                        pending = true;
                        return;
                    }
                    running = true;
                    const built = resolveTsgenBin();
                    const tool = built ? { cmd: built, pre: [] } : toolCmd(repoRoot, 'tsgen');
                    if (!tool) {
                        running = false;
                        return;
                    }
                    const child = spawn(tool.cmd, [...tool.pre, 'sync'], { cwd: repoRoot, stdio: ['ignore', 'pipe', 'pipe'] });
                    let out = '';
                    child.stdout.on('data', (d) => (out += d));
                    child.stderr.on('data', (d) => (out += d));
                    child.on('close', (code) => {
                        running = false;
                        const msg = out.trim();
                        if (code === 0) {
                            if (msg && (!msg.includes('0 written') || msg.includes('removed'))) {
                                console.log(`[tsgen-watch] ${msg}`);
                            }
                        } else {
                            console.error(`[tsgen-watch] eject failed:\n${msg}`);
                            server.ws?.send({
                                type: 'error',
                                err: {
                                    message: `[tsgen-watch] eject failed:\n${msg}`,
                                    stack: '',
                                    plugin: 'tsgen-watch',
                                },
                            });
                        }
                        if (pending) {
                            pending = false;
                            runSync();
                        }
                    });
                };
                const onChange = (file: string) => {
                    if (!file.endsWith('.lina') && !file.endsWith('.lina')) return;
                    if (!dirs.some((d) => file.startsWith(d + sep))) return;
                    if (timer) clearTimeout(timer);
                    timer = setTimeout(runSync, 100);
                };
                server.watcher.on('change', onChange);
                server.watcher.on('add', onChange);
                server.watcher.on('unlink', onChange);
            },
        };
    })();
    // Optional idle auto-shutdown for warm E2E Vite servers (serve.js sets
    // LIT_E2E_IDLE_MS=600000). Real page/asset traffic resets the timer;
    // passive health polls (`?passive=1`) do not. Zero leaked RAM once a lane
    // stops running E2E scripts.
    const e2eIdleShutdown = {
        name: 'e2e-idle-shutdown',
        apply: 'serve' as const,
        configureServer(server: any) {
            const idleMs = Number(process.env.LIT_E2E_IDLE_MS ?? 0);
            if (!Number.isFinite(idleMs) || idleMs <= 0) return;
            let timer: ReturnType<typeof setTimeout> | null = null;
            const bump = () => {
                if (timer) clearTimeout(timer);
                timer = setTimeout(() => {
                    console.warn(`[e2e-vite] idle for ${Math.round(idleMs / 1000)}s — shutting down`);
                    void Promise.resolve(server.close?.()).finally(() => process.exit(0));
                }, idleMs);
                timer.unref?.();
            };
            bump();
            server.middlewares.use((req: any, _res: any, next: Function) => {
                if (!String(req.url ?? '').includes('passive=1')) bump();
                next();
            });
        },
    };

    const e2eLiteInput = command === 'serve' && process.env.LIT_E2E_LITE_INPUT === '1';
    const chunks = chunkPlan(() => base);

    return {
        base,
        define: {
            __LIT_BRAND__: JSON.stringify(brand.id),
            'import.meta.env.NINA_SRCSTAMP': JSON.stringify(srcStamp()),
            'import.meta.env.NINA_WASM_SOURCE_DIGEST': JSON.stringify(wasmSourceDigest ?? 'unstamped'),
            'import.meta.env.NINA_WASM_PKG_DIGEST': JSON.stringify(wasmPkgDigest ?? 'unstamped'),
        },
        // wasmGzip must precede cspPlugin — cspPlugin's generateBundle
        // emits `_headers`, which folds in the br headers wasmGzip's
        // generateBundle just produced.
        plugins: [{ name: "user-event", configureServer(server) { server.middlewares.use(eventRoute(eventFs, Buffer)); } }, e2eIdleShutdown, wasmGzServe, ttyBridge, frozenBodies, docsPlugin(command === 'serve'), featuresPlugin(command === 'serve'), sourcePlugin(), buildHealth, alsoPreview(localLibrary), noLibrary, alsoPreview(models404), evalgameServe, alsoPreview(fetchProxy), alsoPreview(pageSnap), alsoPreview(pushProxy), mlxProxy, diffProxy, mapanyProxy, bbWake, diffBuild, wasmFresh, wasmRestart, stylesRebuild, svelteStylesRebuild, tsgenWatch, ...(lit ? [wasmGzip] : []), { name: 'app-brand', transformIndexHtml: (html) => brandIndex(html, brand) }, cspPlugin(csp, base), svelte(), publicSansModels(outDir, brand, process.env.LIT_BRAND !== undefined), ...(lit ? [wasmPreload()] : []), chunks.plugin],
        // Worker chunks are a separate build that gets *no* user plugins
        // by default — a `.svelte.ts` module pulled in through a worker
        // (evalworker → wasmload → bootload.svelte) would ship raw
        // runes (`$state is not defined`). Hand the worker build svelte()
        // too so compileModule runs there.
        worker: {
            plugins: () => [docsPlugin(command === 'serve'), svelte()],
        },
        build: {
            // vlm/sd are local test benches that link to absolute
            // `/vlm.html` paths, broken under the /lit/ base anyway —
            // they're build inputs, not public/ files, so the bundle
            // still ships fonts/, library.json, page.loro et al.
            outDir,
            copyPublicDir: false,
            rolldownOptions: {
                // The coarse chunks apply to a build only. The dev server keeps
                // its own bundle, and the E2E toggle below stays as it was.
                ...(command === 'build' ? { output: { codeSplitting: { groups: chunks.groups } } } : {}),
                // A lazy import leaves the dev bundle stale. When the next
                // browser opens it, Vite rebuilds and reloads the other tabs.
                // Build the test entries up front so each device keeps its session.
                ...(e2eLiteInput ? { experimental: { devMode: { lazy: false } } } : {}),
                input: lit
                    ? { main: r('index.html'), docs: r('docs.html') }
                    : e2eLiteInput
                      ? { main: r('index.html'), dealcamera: r('e2e/deal-camera.html') }
                      : {
                            main: r('index.html'),
                            docs: r('docs.html'),
                            vlm: r('vlm.html'),
                            sd: r('sd.html'),
                            embed: r('embed.html'),
                            ...(command === 'serve' ? { dealcamera: r('e2e/deal-camera.html') } : {}),
                        },
            },
        },
        resolve: {
            alias: {
                // The wasm-pack outputs (built by `npm run wasm`), reused in place — no vendored copy.
                'literate-wasm': r('../wasm/pkg/literate_wasm.js'),
                // The first-paint module: page + gen eval, no
                // tape/polars/typeset (tools/memex wasm lite). Doc
                // authority binds this; game/tape/dataframe/typeset
                // callers reach the full module via fullglue/evalClient.
                'literate-wasm-lite': r('../wasm/pkg-lite/literate_wasm.js'),
                // iroh peer-to-peer transport, kept out of the main JS
                // chunk. Its wasm streams at boot (library.ts → netinit.ts)
                // so a library join doesn't wait on the download.
                // The Android build (host/android/build.sh) sets
                // LIT_NATIVE_NET=1: the same API, forwarded to native iroh
                // in the app's Rust core (src/native/net.ts).
                'literate-net': process.env.LIT_NATIVE_NET === '1' ? r('src/native/net.ts') : r('../net/pkg/literate_net.js'),
                // Signal-protocol sealing (X3DH + ratchet + page
                // envelopes) — lazy-loaded with the first sealed page
                // or wrap, not on the boot path.
                'literate-seal-wasm': r('../seal-wasm/pkg/literate_seal_wasm.js'),
                // OpenMLS group messaging — lazy-loaded only by the MLS spike.
                'literate-mls-wasm': r('../mls-wasm/pkg/literate_mls_wasm.js'),
                // The embedded nushell — lazy-loaded only by `shell` cells.
                'lit-nu': r('../nu/pkg/lit_nu.js'),
                // The standalone typeset module (⚡/typeset-module): prose
                // bakes without the full module. `npm run wasm:typeset`.
                // Unbuilt (a fresh checkout): a stub whose init throws, so
                // the eval worker bakes instead and the bundle still builds.
                'literate-typeset-wasm-pkg': TYPESET_PKG ? r('../typeset-wasm/pkg') : r('src/typesetstub-pkg'),
                // The embedded RustPython — lazy-loaded only by `python` cells.
                'lit-py': r('../py/pkg/lit_py.js'),
                // The LittleJS checkout, reused in place for game rendering.
                'littlejs': r('../../LittleJS/dist/littlejs.esm.js'),
                // node-diff3 from npm — same bhousel/node-diff3 the
                // checkout mirrored; `diffIndices` feeds seed merging.
                // three comes from npm now; `three` and `three/addons/*`
                // resolve off its exports map, no alias needed.
                // rapier from npm — the @dimforge packages ship the same
                // wasm-pack output `npm run wasm:rapier` used to build.
                'rapier3d': r('./node_modules/@dimforge/rapier3d'),
                // dim2 — soft-body fighters for `fight` cells.
                'rapier2d': r('./node_modules/@dimforge/rapier2d'),
                // The racer crate's wasm pkg (host/racer) — `npm run
                // wasm:racer` builds the car-july joints rig + track
                // analogs for `world::jcar` props.
                // Unbuilt: a stub whose JulySim says how to build it.
                'racer': RACER_PKG ? r('../racer/pkg') : r('src/racerstub-pkg'),
            },
        },
        experimental: {
            // Rolldown bundled dev: the client env is bundled once and
            // updated incrementally instead of serving ~200 source modules
            // as a native-ESM waterfall — the dominant page-load cost.
            bundledDev: true,
        },
        server: {
            // Bind IPv4 explicitly — Node's default "localhost" is often
            // [::1] only on macOS, and Firefox typed as 127.0.0.1 then fails.
            // A devnet dev server (LIT_DEV_LIBRARY set) listens on every
            // interface instead, so phones on the tailnet and the LAN reach
            // it: hand restarts kept dropping `--host` and the tailnet got
            // "connection refused" (2026-11-20). An earlier fix put this in
            // a second `server:` key, which this one silently overrode.
            host: process.env.LIT_DEV_LIBRARY ? true : '127.0.0.1',
            // Film/e2e runs sometimes need the production-looking host
            // (`nina.family` resolved to loopback) without giving every
            // dev server a wildcard host allowlist. Opt in per process.
            allowedHosts: process.env.LIT_ALLOWED_HOSTS?.split(',').filter(Boolean),
            // `HTTPS=1 vite --host`: serve over TLS with the certs in .certs/ (see
            // README: mkcert) — a secure context for the iPad, so mic, clipboard
            // and friends work there too, not just the crypto polyfill's subset.
            https:
                process.env.HTTPS && existsSync(r('.certs/dev.pem'))
                    ? { cert: readFileSync(r('.certs/dev.pem')), key: readFileSync(r('.certs/dev-key.pem')) }
                    : undefined,
            // The aliases point outside this root; widen vite's fs allowlist to
            // the dsa checkout so dev mode can serve them.
            fs: { allow: [r('../..')] },
            // Nothing under these ever feeds a page load; watching them
            // is how a dev server grows a multi-GB heap of watchers.
            watch: {
                ignored: [
                    '**/target/**',
                    '**/.devnet/**',
                    '**/dist*/**',
                    '**/deps/**',
                    '**/node_modules/**',
                    '**/.git/**',
                ],
            },
        },
    };
});
