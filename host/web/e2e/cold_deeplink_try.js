// A fresh visitor's deep link into the shipped app lands on the page it
// names. The production bundle ships its built-in pages "published, not
// seeded": nothing makes them at boot (the dev server's auto-mint hides
// this, so the dev-server suites cannot see it). Until 2026-12-04 every
// `#/pong` from vannevar.tech answered "no page named [[pong]]".
//
// This serves the built `dist-lit` (no dev server, no mint) with no
// `library.json`, so no host answers, and opens each link in a new,
// empty browser profile.
//
//   LIT_BASE=/ npm run build:lit:vite     # first, when dist-lit is old
//   node e2e/cold_deeplink_try.js
//
// r[verify bundle.old-names]
// r[verify site.name.local]
import { createReadStream, existsSync, statSync } from 'node:fs';
import { createServer } from 'node:http';
import { dirname, extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Driver } from './drive.js';
import { freePort } from './serve.js';

const DIST = join(dirname(fileURLToPath(import.meta.url)), '..', process.env.LIT_OUT ?? 'dist-lit');
if (!existsSync(join(DIST, 'index.html'))) {
    console.error(`no ${DIST}/index.html: run \`LIT_BASE=/ npm run build:lit:vite\` first`);
    process.exit(2);
}

const TYPES = {
    '.html': 'text/html; charset=utf-8',
    '.js': 'text/javascript',
    '.mjs': 'text/javascript',
    '.css': 'text/css',
    '.json': 'application/json',
    '.wasm': 'application/wasm',
    '.svg': 'image/svg+xml',
    '.png': 'image/png',
    '.woff2': 'font/woff2',
};
// A page address (`/~nina/games/pong`, `/~nina`) is the app's own
// index.html, as Caddy's @page rewrite answers it. `library.json` is
// withheld: no host.
const server = createServer((req, res) => {
    const path = decodeURIComponent(new URL(req.url, 'http://x').pathname);
    if (path === '/library.json') {
        res.writeHead(404).end();
        return;
    }
    let file = normalize(join(DIST, path));
    if (!file.startsWith(DIST) || !existsSync(file) || statSync(file).isDirectory()) file = join(DIST, 'index.html');
    res.writeHead(200, { 'content-type': TYPES[extname(file)] ?? 'application/octet-stream' });
    createReadStream(file).pipe(res);
});
const port = await freePort();
await new Promise((r) => server.listen(port, '127.0.0.1', r));
const base = `http://127.0.0.1:${port}/`;

let failed = 0;
const check = (name, cond, detail = '') => {
    if (!cond) failed++;
    console.log(`  ${cond ? 'ok  ' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
};

// [path or #/link, the page it must open]
const LINKS = [
    ['#/pong', 'nina/games/pong'],
    ['#/games/pong', 'nina/games/pong'],
    ['#/nina/games/pong', 'nina/games/pong'],
    ['~nina/games/pong', 'nina/games/pong'],
    ['~nina', 'nina/welcome'],
    ['#/fur-elise', 'nina/music/fur-elise'],
];
try {
    for (const [link, want] of LINKS) {
        const d = await Driver.launch({});
        try {
            await d.navigate(`${base}${link}`);
            const t0 = Date.now();
            let got = null;
            while (Date.now() - t0 < 45000) {
                got = await d
                    .eval(`JSON.stringify({ name: window.__lit?.doc?.name?.() ?? null, notice: (document.body.innerText.match(/no page named[^\\n]{0,60}/i) || [null])[0] })`)
                    .then(JSON.parse)
                    .catch(() => null);
                if (got?.name === want || got?.notice) break;
                await new Promise((r) => setTimeout(r, 500));
            }
            check(`cold ${link} opens ${want}`, got?.name === want && !got?.notice, JSON.stringify(got));
        } finally {
            await d.close();
        }
    }
} finally {
    server.close();
}
console.log(failed ? `cold_deeplink: ${failed} failed` : 'cold_deeplink: all links landed');
process.exit(failed ? 1 : 0);
