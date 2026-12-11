// Fail when a built static site page is wider than a phone.
//
//   node ../tools/memex-affected/mobile-overflow.mjs dist [--width 390] [--limit 80]
//
// Run from vannevar/ or site/ after its Astro build. It serves DIR on a free
// local port, opens each built .html page in headless Chrome with phone
// emulation, and reads document.documentElement.scrollWidth. A page wider than
// the viewport fails the run. The vannevar-mobile-overflow and
// site-mobile-overflow rows in tools/memex-cli.memex call it.
import { createServer } from 'node:http';
import { readdirSync, readFileSync, statSync, existsSync } from 'node:fs';
import { extname, join, relative, resolve } from 'node:path';
import { Driver } from '../../host/web/e2e/drive.js';

const args = process.argv.slice(2);
const opt = (name, dflt) => {
    const i = args.indexOf(name);
    return i >= 0 && i + 1 < args.length ? args[i + 1] : dflt;
};
const dir = resolve(args.find((a, i) => !a.startsWith('--') && !args[i - 1]?.startsWith('--')) ?? 'dist');
const width = Number(opt('--width', '390'));
const limit = Number(opt('--limit', '80'));
if (!existsSync(join(dir, 'index.html'))) {
    console.error(`mobile-overflow: ${dir}/index.html is missing; build the site first`);
    process.exit(2);
}

const pages = [];
const walk = (d) => {
    for (const name of readdirSync(d).sort()) {
        const p = join(d, name);
        if (statSync(p).isDirectory()) walk(p);
        else if (name.endsWith('.html') && !name.startsWith('404')) pages.push('/' + relative(dir, p));
    }
};
walk(dir);
const picked = pages.slice(0, limit);

const types = { '.html': 'text/html', '.css': 'text/css', '.js': 'text/javascript', '.svg': 'image/svg+xml', '.png': 'image/png', '.jpg': 'image/jpeg', '.webp': 'image/webp', '.woff2': 'font/woff2', '.json': 'application/json' };
const server = createServer((req, res) => {
    let path = decodeURIComponent(new URL(req.url, 'http://x').pathname);
    let file = join(dir, path);
    if (existsSync(file) && statSync(file).isDirectory()) file = join(file, 'index.html');
    else if (!existsSync(file) && existsSync(file + '.html')) file += '.html';
    if (!file.startsWith(dir) || !existsSync(file)) {
        res.writeHead(404);
        res.end();
        return;
    }
    res.writeHead(200, { 'content-type': types[extname(file)] ?? 'application/octet-stream' });
    res.end(readFileSync(file));
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const port = server.address().port;

const wide = [];
const d = await Driver.launch({ headless: true });
try {
    await d.send('Emulation.setDeviceMetricsOverride', { width, height: 844, deviceScaleFactor: 2, mobile: true });
    for (const p of picked) {
        await d.navigate(`http://127.0.0.1:${port}${p}`);
        await d.eval('new Promise((r) => document.readyState === "complete" ? r() : addEventListener("load", () => r()))', true);
        const w = await d.eval('document.documentElement.scrollWidth');
        if (w > width + 1) wide.push(`${p} scrollWidth ${w}`);
    }
} finally {
    await d.close();
    server.close();
}
console.log(`mobile-overflow: ${picked.length} of ${pages.length} pages at ${width} px, ${wide.length} too wide`);
for (const w of wide) console.log(`  WIDE ${w}`);
process.exit(wide.length > 0 ? 1 : 0);
