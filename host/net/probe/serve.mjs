/**
 * Static file server for the net probe + a ticket mailbox:
 *   GET  /probe/…, /pkg/…. Files (only these two dirs of host/net)
 *   POST /ticket {ticket,id}. A host registers itself
 *   GET  /ticket. Last registered ticket, or 404
 *
 * Binds 127.0.0.1 by default. For the two-machine Tailscale test, bind
 * the tailnet address explicitly:
 *
 *   PROBE_HOST=100.x.y.z node serve.mjs     (or PROBE_HOST=0.0.0.0)
 *
 * No CORS headers: index.html posts /ticket same-origin, and the node
 * scripts don't need CORS. A page on another origin can't read the
 * mailbox, and POST /ticket requires application/json, which makes a
 * cross-origin POST preflight (and fail).
 */
import { createServer } from 'node:http';
import { createReadStream, statSync } from 'node:fs';
import { extname, join, normalize, sep, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const NET = join(dirname(fileURLToPath(import.meta.url)), '..');
const SERVED = ['probe', 'pkg'].map((d) => join(NET, d) + sep);
const HOST = process.env.PROBE_HOST ?? '127.0.0.1';
const PORT = Number(process.env.PROBE_PORT ?? 8321);
const MAX_BODY = 64 * 1024;
const MIME = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.json': 'application/json' };
let ticket = null;

createServer((req, res) => {
    let url;
    try {
        url = new URL(req.url, 'http://x');
    } catch {
        return res.writeHead(400).end('bad url');
    }
    if (url.pathname === '/ticket') {
        if (req.method === 'POST') {
            // application/json forces a CORS preflight on a cross-origin
            // POST (which fails here) so another site can't plant one.
            if (!/^application\/json\b/i.test(req.headers['content-type'] ?? ''))
                return res.writeHead(415).end('want application/json');
            let body = '';
            let over = false;
            req.on('data', (c) => {
                if (over) return;
                body += c;
                if (body.length > MAX_BODY) {
                    over = true;
                    res.writeHead(413).end('too large');
                    req.destroy();
                }
            });
            req.on('end', () => {
                if (over) return;
                let v;
                try {
                    v = JSON.parse(body || '{}');
                } catch {
                    return res.writeHead(400).end('bad json');
                }
                if (!v || typeof v !== 'object' || Array.isArray(v)) return res.writeHead(400).end('want an object');
                ticket = { ...v, at: Date.now() };
                console.log(`[ticket] registered id=${ticket.id}`);
                res.end('ok');
            });
            req.on('error', () => {});
            return;
        }
        if (ticket) {
            res.setHeader('content-type', 'application/json');
            res.end(JSON.stringify(ticket));
        } else res.writeHead(404).end('{}');
        return;
    }
    if (req.method !== 'GET' && req.method !== 'HEAD') return res.writeHead(405).end();
    let path;
    try {
        path = normalize(join(NET, decodeURIComponent(url.pathname)));
    } catch {
        return res.writeHead(400).end('bad path');
    }
    let st = null;
    try {
        st = statSync(path);
    } catch { /* missing */ }
    if (!SERVED.some((d) => path.startsWith(d)) || !st?.isFile()) {
        res.writeHead(404).end('nf');
        return;
    }
    res.setHeader('content-type', MIME[extname(path)] ?? 'application/octet-stream');
    createReadStream(path).on('error', () => res.destroy()).pipe(res);
}).listen(PORT, HOST, () => console.log(`serving http://${HOST}:${PORT}/probe/index.html`));
