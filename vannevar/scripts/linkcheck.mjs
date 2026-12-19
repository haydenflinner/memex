// Check every link in the built site. Build first.
//
//   node scripts/linkcheck.mjs [--offline] [--strict] [--deployed] [--app DIR]
//
// internal  Every href, src, srcset and poster in dist/, every url() in
//           its CSS, the manifest's icons, the sitemap's addresses and the
//           head's absolute self links reach a built file, the way
//           Cloudflare static assets serve dist/ (wrangler.jsonc):
//           /x serves x.html, / serves index.html, and /x.html answers 307
//           to /x. A #fragment names an id on the page it points at.
// app       Each <APP>#/<name> link (APP in site.mjs) names a page the app
//           ships. The names come from the app's own bundle in DIR
//           (default ../host/web), which test/bundleharness.ts loads.
//           Each name resolves the way the app resolves it
//           (bundleSpecByName). Online, the check also reads the bundle
//           chunks of the app that APP serves today, and says if
//           the name is in them.
// external  The check fetches every other http(s) address once, two at a
//           time, and lists its status.
//
// --offline  no network: no external fetches, no look at the deployed app
// --strict   an external address that does not answer 2xx fails the run
// --deployed an app link to a page the deployed app does not have fails
//            the run (deploy.sh stage and promote use it)
// --app DIR  the app's host/web folder, for the names it ships
//
// It exits 1 on a broken internal link, a missing fragment, an app name
// the app does not ship, (with --strict) a failed external fetch, or
// (with --deployed) an app name the deployed app does not have.
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { APP, SITE } from '../site.mjs';

const here = fileURLToPath(import.meta.url);
const root = resolve(dirname(here), '..');
const dist = join(root, 'dist');
const UA = 'Mozilla/5.0 (compatible; vannevar-linkcheck/1.0)';

// ------------------------------------------------ the app's names (child)
// Loading the bundle starts a vite server that keeps the process alive,
// so it runs in a child process that prints JSON and exits.
if (process.argv[2] === '--resolve-names') {
    const web = resolve(process.argv[3]);
    const names = JSON.parse(process.argv[4]);
    const { server } = await import(pathToFileURL(join(web, 'test/bundleharness.ts')).href);
    const bundle = await server.ssrLoadModule('/src/bundle.ts');
    const out = { shipped: bundle.bundleSpecs().length, names: {} };
    for (const n of names) out.names[n] = bundle.bundleSpecByName(n)?.name ?? null;
    process.stdout.write('\n__LINKCHECK_JSON__:' + JSON.stringify(out) + '\n', () => process.exit(0));
}

const args = process.argv.slice(2);
const offline = args.includes('--offline');
const strict = args.includes('--strict');
// --deployed (deploy.sh stage and promote): an app link to a page the
// live app does not have fails the check. The book's own pages are left
// to src/data/deployed.json: the app builds their names at run time, so
// a string search of its bundle cannot see them.
const mustBeDeployed = args.includes('--deployed');
const appAt = args.indexOf('--app');
const appDir = resolve(root, appAt >= 0 ? args[appAt + 1] : '../host/web');

if (!existsSync(dist)) {
    console.error('linkcheck: no dist/. Run `npm run build` first.');
    process.exit(1);
}

// --------------------------------------------------------------- reading

function files(dir) {
    return readdirSync(dir).flatMap((f) => {
        const p = join(dir, f);
        return statSync(p).isDirectory() ? files(p) : [p];
    });
}
const all = files(dist).map((f) => relative(dist, f).split('\\').join('/'));
const have = new Set(all);

const decode = (s) =>
    s
        .replace(/&#x([0-9a-f]+);/gi, (_, h) => String.fromCodePoint(parseInt(h, 16)))
        .replace(/&#(\d+);/g, (_, d) => String.fromCodePoint(Number(d)))
        .replace(/&quot;/g, '"')
        .replace(/&#39;|&apos;/g, "'")
        .replace(/&lt;/g, '<')
        .replace(/&gt;/g, '>')
        .replace(/&amp;/g, '&');

/// The address a built HTML file answers at: ledger.html → /ledger.
const pageUrl = (file) => '/' + file.replace(/(^|\/)index\.html$/, '$1').replace(/\.html$/, '');

/// Every tag's attributes, with script and style bodies left out.
function tags(html) {
    const body = html.replace(/<(script|style)\b([^>]*)>[\s\S]*?<\/\1>/gi, '<$1$2>');
    const out = [];
    for (const m of body.matchAll(/<([a-zA-Z][\w-]*)\b([^>]*)>/g)) {
        const attrs = {};
        for (const a of m[2].matchAll(/([^\s=/>]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+)))?/g))
            attrs[a[1].toLowerCase()] = decode(a[2] ?? a[3] ?? a[4] ?? '');
        out.push({ tag: m[1].toLowerCase(), attrs });
    }
    return out;
}

const pages = new Map(); // url → { file, ids }
const refs = []; // { from, url, kind }
for (const file of all.filter((f) => f.endsWith('.html'))) {
    const html = readFileSync(join(dist, file), 'utf8');
    const url = pageUrl(file);
    const ids = new Set();
    for (const { tag, attrs } of tags(html)) {
        if (attrs.id) ids.add(attrs.id);
        if (tag === 'a' && attrs.name) ids.add(attrs.name);
        for (const k of ['href', 'src', 'poster']) if (attrs[k] !== undefined) refs.push({ from: file, url: attrs[k], kind: `${tag} ${k}` });
        if (attrs.srcset) for (const part of attrs.srcset.split(',')) refs.push({ from: file, url: part.trim().split(/\s+/)[0], kind: `${tag} srcset` });
        if (tag === 'meta' && attrs.content && /^(og:image|og:url|twitter:image)$/.test(attrs.property ?? attrs.name ?? ''))
            refs.push({ from: file, url: attrs.content, kind: attrs.property ?? attrs.name });
    }
    pages.set(url, { file, ids });
}
for (const file of all.filter((f) => f.endsWith('.css'))) {
    const css = readFileSync(join(dist, file), 'utf8');
    for (const m of css.matchAll(/url\(\s*['"]?([^'")]+)['"]?\s*\)/g)) refs.push({ from: file, url: m[1], kind: 'css url' });
    for (const m of css.matchAll(/@import\s+['"]([^'"]+)['"]/g)) refs.push({ from: file, url: m[1], kind: 'css import' });
}
if (have.has('site.webmanifest')) {
    const man = JSON.parse(readFileSync(join(dist, 'site.webmanifest'), 'utf8'));
    for (const i of man.icons ?? []) refs.push({ from: 'site.webmanifest', url: i.src, kind: 'manifest icon' });
    if (man.start_url) refs.push({ from: 'site.webmanifest', url: man.start_url, kind: 'manifest start_url' });
}
if (have.has('robots.txt'))
    for (const m of readFileSync(join(dist, 'robots.txt'), 'utf8').matchAll(/^Sitemap:\s*(\S+)/gim)) refs.push({ from: 'robots.txt', url: m[1], kind: 'robots sitemap' });
for (const file of all.filter((f) => /^sitemap.*\.xml$/.test(f)))
    for (const m of readFileSync(join(dist, file), 'utf8').matchAll(/<loc>([^<]+)<\/loc>/g)) refs.push({ from: file, url: decode(m[1]), kind: 'sitemap loc' });

// ------------------------------------------------------- internal links

/// What Cloudflare answers for a path: { file } for a 200, { redirect }
/// for a 307, or null for a 404 (and 404.html).
function serve(path) {
    const p = decodeURIComponent(path).replace(/^\//, '');
    if (p === '' || p === 'index.html' || p === 'index') return have.has('index.html') ? (p ? { redirect: '/' } : { file: 'index.html' }) : null;
    if (p.endsWith('/')) {
        const dir = p.slice(0, -1);
        if (have.has(`${p}index.html`)) return { file: `${p}index.html` };
        if (have.has(`${dir}.html`)) return { redirect: `/${dir}` };
        return null;
    }
    if (p.endsWith('.html')) {
        if (!have.has(p)) return null;
        return { redirect: '/' + p.replace(/(^|\/)index\.html$/, '$1').replace(/\.html$/, '') };
    }
    if (have.has(`${p}.html`)) return { file: `${p}.html` };
    if (have.has(`${p}/index.html`)) return { redirect: `/${p}/` };
    if (have.has(p)) return { file: p };
    return null;
}

const broken = [];
const redirects = [];
const app = new Map(); // name → [where]
const external = new Map(); // url → [where]
const odd = [];
const sitemapUrls = [];

for (const r of refs) {
    const raw = r.url.trim();
    const where = `${r.from} (${r.kind})`;
    if (!raw) {
        broken.push(`${where}: empty address`);
        continue;
    }
    if (/^(mailto|tel):/i.test(raw)) continue;
    if (/^(javascript|data|blob):/i.test(raw)) {
        odd.push(`${where}: ${raw.slice(0, 60)}`);
        continue;
    }
    const base = r.from.endsWith('.html') ? SITE + pageUrl(r.from) : `${SITE}/${r.from}`;
    let u;
    try {
        u = new URL(raw, base);
    } catch {
        broken.push(`${where}: not an address: ${raw}`);
        continue;
    }
    if (u.origin === SITE || (u.hostname === new URL(SITE).hostname && u.protocol === 'http:')) {
        if (u.protocol === 'http:') odd.push(`${where}: http, not https: ${raw}`);
        const got = serve(u.pathname);
        if (!got) {
            broken.push(`${where}: ${raw} has no file in dist/`);
            continue;
        }
        if (got.redirect) {
            redirects.push(`${where}: ${raw} answers 307 to ${got.redirect}`);
            continue;
        }
        if (r.kind === 'sitemap loc' && !got.file.endsWith('.xml')) sitemapUrls.push(u.pathname);
        const frag = decodeURIComponent(u.hash.slice(1));
        if (frag && frag !== 'top') {
            const target = pages.get(pageUrl(got.file));
            if (!target) broken.push(`${where}: ${raw} has a fragment, but ${got.file} is not a page`);
            else if (!target.ids.has(frag)) broken.push(`${where}: ${raw}: ${got.file} has no id "${frag}"`);
        }
        continue;
    }
    // /downloads/ and /privacy/ are static routes served by the app host
    // (e.g. host/web/public/privacy/index.html), not app page bundle names.
    // Treat them as external addresses here: offline runs skip them, and an
    // online strict run can fetch them once the app deploy has shipped them.
    if (u.origin + '/' === APP && /^\/(?:downloads|privacy)(?:\/|$)/.test(u.pathname)) {
        u.hash = '';
        external.set(u.href, [...(external.get(u.href) ?? []), r.from]);
        continue;
    }
    // An app page link is a tilde path (app.vannevar.tech/~vannevar/manifesto
    // or app.vannevar.tech/~nina/games/pong); the older `#/name` form still counts.
    if (u.origin + '/' === APP && (u.hash.startsWith('#/') || u.pathname !== '/')) {
        const rawPath = u.hash.startsWith('#/') ? u.hash.slice(2) : u.pathname.slice(1);
        const name = decodeURIComponent(rawPath).replace(/^~/, '').replace(/^nina\//i, '');
        app.set(name, [...(app.get(name) ?? []), r.from]);
        continue;
    }
    if (u.protocol === 'http:' || u.protocol === 'https:') {
        u.hash = '';
        external.set(u.href, [...(external.get(u.href) ?? []), r.from]);
        continue;
    }
    odd.push(`${where}: ${raw}`);
}

// every sitemap address is a page that answers 200
const listed = new Set(sitemapUrls);
const unlisted = [...pages.keys()].filter((p) => p !== '/404' && !listed.has(p));

// ------------------------------------------------------------- app names

const uniq = (xs) => [...new Set(xs)];
function resolveNames(names) {
    if (!existsSync(join(appDir, 'test/bundleharness.ts'))) return { error: `no app at ${appDir} (test/bundleharness.ts): pass --app <host/web>` };
    const r = spawnSync(process.execPath, [here, '--resolve-names', appDir, JSON.stringify(names)], { cwd: appDir, encoding: 'utf8', maxBuffer: 64 << 20, timeout: 180000 });
    if (r.status !== 0) return { error: `the app's bundle did not load (exit ${r.status}):\n${(r.stderr ?? '').split('\n').filter((l) => !l.startsWith('[wasm-fresh]')).slice(-12).join('\n')}` };
    const marker = '__LINKCHECK_JSON__:';
    const idx = (r.stdout ?? '').lastIndexOf(marker);
    const payload = idx >= 0 ? r.stdout.slice(idx + marker.length).trim() : (r.stdout ?? '').trim();
    return JSON.parse(payload);
}

async function get(url, { method = 'GET', timeout = 20000 } = {}) {
    const ctl = new AbortController();
    const t = setTimeout(() => ctl.abort(), timeout);
    try {
        return await fetch(url, { method, redirect: 'follow', signal: ctl.signal, headers: { 'user-agent': UA, accept: '*/*' } });
    } finally {
        clearTimeout(t);
    }
}

/// One chunk of the deployed app. Its name carries a hash of its
/// content, so a copy kept in the temp folder stays good.
async function chunk(name) {
    const keep = join(tmpdir(), 'hb-linkcheck', name);
    if (existsSync(keep)) return readFileSync(keep, 'utf8');
    const res = await get(new URL(`/assets/${name}`, APP), { timeout: 60000 });
    if (!res.ok) throw new Error(`${name}: ${res.status}`);
    const text = await res.text();
    mkdirSync(dirname(keep), { recursive: true });
    writeFileSync(keep, text);
    return text;
}

/// The page tables of the app APP serves: index → main-*.js →
/// App-*.js → bundle-*.js, and the chunks bundle-*.js imports (the help
/// pages and a few books live there). One request at a time.
async function deployedBundle() {
    const html = await (await get(APP)).text();
    const main = html.match(/src="\/assets\/(main-[\w-]+\.js)"/)?.[1];
    if (!main) throw new Error('no main-*.js in the index page');
    const appChunk = (await chunk(main)).match(/App-[\w-]+\.js/)?.[0];
    if (!appChunk) throw new Error(`no App-*.js in ${main}`);
    const appText = await chunk(appChunk);
    const roots = uniq([...appText.matchAll(/(?:bundle(?:manifest|core|loaders)?(?:\.gen)?)-[\w-]+\.js/g)].map((m) => m[0]));
    if (!roots.length) throw new Error(`no bundle*.js in ${appChunk}`);
    const seen = new Set(roots);
    const queue = [...roots];
    const text = [];
    while (queue.length) {
        const cur = queue.shift();
        const body = await chunk(cur);
        text.push(body);
        for (const m of body.matchAll(/(?:from|import\()\s*["'`]\.\/([\w.-]+\.js)["'`]|["'`]assets\/([\w.-]+\.js)["'`]/g)) {
            const dep = m[1] ?? m[2];
            if (dep && !seen.has(dep) && !dep.startsWith('App-') && !dep.startsWith('main-')) {
                seen.add(dep);
                queue.push(dep);
            }
        }
    }
    return { chunk: `${roots[0]} and ${seen.size - 1} linked chunks`, text: text.join('\n') };
}

/// Is a name in the deployed chunk? The full name as a string literal,
/// or its last part with its namespace beside it as literals. A guess:
/// "no" is strong evidence, "yes" is weak.
function inChunk(text, name) {
    const esc = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const lit = (s) => new RegExp(`["'\`]${esc(s)}["'\`]`).test(text);
    const bare = name.replace(/^@?nina\//i, '');
    if (lit(bare)) return true;
    if (new RegExp(`/${esc(bare)}\\.(?:loro|memex|lina)["'\`]`).test(text)) return true;
    const i = bare.lastIndexOf('/');
    if (i < 0) return false;
    return lit(bare.slice(i + 1)) && lit(bare.slice(0, i).split('/').pop());
}

// --------------------------------------------------------------- fetching

async function status(url) {
    let res;
    try {
        res = await get(url, { method: 'HEAD' });
        // some servers refuse HEAD or bots that send it: ask once with GET
        if (res.status === 405 || res.status === 403 || res.status === 400 || res.status === 501) {
            res = await get(url);
            res.body?.cancel();
        }
        return { code: res.status, to: res.redirected ? res.url : '' };
    } catch (e) {
        const err = e.name === 'AbortError' ? 'timed out' : String(e.cause?.code ?? e.message);
        // Some servers fail Node's fetch (ERR_HTTP2_STREAM_ERROR) or drop a
        // client that names itself a link checker, while a browser reads
        // the page fine. Ask curl once, over HTTP/1.1 with its own user
        // agent, before calling the link dead.
        const r = spawnSync('curl', ['-sS', '-o', '/dev/null', '-L', '--http1.1', '--max-time', '20', '-w', '%{http_code} %{url_effective}', url], { encoding: 'utf8' });
        const [code, to] = (r.stdout ?? '').trim().split(' ');
        if (r.status === 0 && Number(code) > 0) return { code: Number(code), to: to !== url ? to : '', err: `node fetch: ${err}; curl answered` };
        return { code: 0, err };
    }
}

async function pool(items, n, fn) {
    const out = new Array(items.length);
    let next = 0;
    await Promise.all(
        Array.from({ length: Math.min(n, items.length) }, async () => {
            while (next < items.length) {
                const i = next++;
                out[i] = await fn(items[i]);
            }
        }),
    );
    return out;
}

// ---------------------------------------------------------------- report

let fail = false;
const section = (title) => console.log(`\n== ${title}`);
const short = (froms) => uniq(froms).map((f) => f.replace(/\.html$/, '')).join(', ');

section(`internal: ${refs.length} references in ${pages.size} pages, ${all.filter((f) => f.endsWith('.css')).length} stylesheets and the site files`);
if (broken.length) {
    fail = true;
    for (const b of uniq(broken)) console.log(`  BROKEN  ${b}`);
}
for (const r of uniq(redirects)) console.log(`  307     ${r}`);
for (const o of uniq(odd)) console.log(`  ODD     ${o}`);
if (unlisted.length) console.log(`  NOTE    pages not in the sitemap: ${unlisted.join(', ')}`);
if (!broken.length && !redirects.length && !odd.length) console.log('  every internal reference reaches a file, and every fragment an id');
console.log(`  sitemap: ${sitemapUrls.length} addresses, each a page that answers 200`);

const names = [...app.keys()].sort();
section(`app: ${names.length} page names in links to ${APP}…`);
if (names.length) {
    const r = resolveNames(names);
    let deployed = null;
    if (!offline) {
        try {
            deployed = await deployedBundle();
        } catch (e) {
            console.log(`  the deployed app was not read: ${e.message}`);
        }
    }
    if (r.error) console.log(`  NOT CHECKED  ${r.error}`);
    else console.log(`  checked against the ${r.shipped} pages the app at ${relative(root, appDir) || '.'} ships${deployed ? `, and the deployed ${deployed.chunk}` : ''}`);
    const w = Math.max(...names.map((n) => n.length));
    const later = [];
    for (const n of names) {
        const to = r.error ? undefined : r.names[n];
        if (to === null) fail = true;
        const dep = deployed ? (inChunk(deployed.text, n) ? 'yes' : 'no') : '?';
        if (dep === 'no' && to) later.push(n);
        const shipped = to === undefined ? '?' : to === null ? 'NO SUCH PAGE' : to === n ? 'yes' : `yes, as ${to}`;
        console.log(`  ${n.padEnd(w)}  shipped: ${shipped.padEnd(28)} deployed today: ${dep.padEnd(4)} on ${short(app.get(n))}`);
    }
    if (later.length) console.log(`  ${later.length} links work only after the app is deployed from master: ${later.join(', ')}`);
    if (mustBeDeployed) {
        // A name in the bundle is not a page that opens: on 2026-12-04
        // every deep link failed in a browser while the bundle grep above
        // said "yes". So --deployed trusts only scripts/verify-app-links.lina,
        // which opens each link in headless Chrome.
        const file = join(root, 'src/data/applinks.json');
        const v = existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')) : null;
        const age = v?.checked ? Date.now() - Date.parse(v.checked) : Infinity;
        if (!v || v.app !== APP) {
            console.log('  --deployed: no browser check of the app links; run ../tools/lina run scripts/verify-app-links.lina');
            fail = true;
        } else if (age > 24 * 3600 * 1000) {
            console.log(`  --deployed: the browser check of the app links is older than a day (${v.checked}); run ../tools/lina run scripts/verify-app-links.lina -- --fresh`);
            fail = true;
        } else {
            const canonKey = (n) => n.replace(/^~/, '').replace(/^nina\//i, '');
            const open = new Set(v.ok.map(canonKey));
            const badKeys = new Set(v.bad.map((b) => canonKey(b.name)));
            const unchecked = names.filter((n) => !open.has(canonKey(n)) && !badKeys.has(canonKey(n)));
            const failing = names.filter((n) => badKeys.has(canonKey(n)));
            if (unchecked.length) {
                console.log(`  --deployed: not yet checked in a browser: ${unchecked.join(', ')}; run ../tools/lina run scripts/verify-app-links.lina`);
                fail = true;
            }
            if (failing.length) {
                console.log(`  --deployed: these links do not open their page in the live app: ${failing.join(', ')}`);
                fail = true;
            }
        }
    }
}

const ext = [...external.keys()].sort();
section(`external: ${ext.length} addresses`);
if (offline) for (const u of ext) console.log(`  -    ${u}  (on ${short(external.get(u))})`);
else {
    const got = await pool(ext, 2, status);
    ext.forEach((u, i) => {
        const s = got[i];
        const ok = s.code >= 200 && s.code < 300;
        if (!ok && strict) fail = true;
        console.log(`  ${String(s.code || 'ERR').padEnd(4)} ${u}${s.to && s.to !== u ? `  → ${s.to}` : ''}${s.err ? `  (${s.err})` : ''}  (on ${short(external.get(u))})`);
    });
}

console.log(fail ? '\nlinkcheck: FAILED' : '\nlinkcheck: ok');
process.exit(fail ? 1 : 0);
