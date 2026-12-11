// Devin remote — a LAN-only mini site for watching the agent and
// queueing commands. Run: node .devin/remote/serve.mjs
//
// Binds to the LAN address (en0) — reachable from other devices on the
// same Wi-Fi, never loopback or the WAN. A per-boot token rides in the
// URL (the QR code carries it), so someone else on the network who
// stumbles on the port sees only a 404.
//
//   /          the page — status file, transcript tail, command box
//   POST /cmd  {msg} → appends to inbox.jsonl (drained by the
//              UserPromptSubmit hook into the next turn's context)
//   POST /status {md} → rewrites status.md

import http from 'node:http';
import { createRequire } from 'node:module';
import { readFileSync, appendFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { execSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const dir = dirname(fileURLToPath(import.meta.url));
const INBOX = join(dir, 'inbox.jsonl');
const STATUS = join(dir, 'status.md');
const TRANSCRIPTS = `${process.env.HOME}/.local/share/devin/cli/transcripts`;
const TOKEN = randomBytes(8).toString('hex');
const PORT = Number(process.env.PORT ?? 7420);

const host = process.env.BIND ?? execSync('ipconfig getifaddr en0').toString().trim();
const base = `http://${host}:${PORT}?t=${TOKEN}`;

function transcriptTail() {
    try {
        const latest = readdirSync(TRANSCRIPTS)
            .filter((f) => f.endsWith('.json'))
            .map((f) => ({ f, m: statSync(join(TRANSCRIPTS, f)).mtimeMs }))
            .sort((a, b) => b.m - a.m)[0];
        if (!latest) return [];
        const steps = JSON.parse(readFileSync(join(TRANSCRIPTS, latest.f), 'utf8')).steps ?? [];
        return steps
            .filter((s) => s.source === 'agent' || s.source === 'user')
            .filter((s) => !s.message?.startsWith('<')) // strip metadata injections
            .slice(-12)
            .map((s) => ({ who: s.source === 'agent' ? 'devin' : 'you', text: s.message ?? '', at: s.timestamp }));
    } catch {
        return [];
    }
}

const esc = (s) => s.replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));

function page() {
    const status = (() => { try { return readFileSync(STATUS, 'utf8'); } catch { return '_(no status yet)_'; } })();
    const tail = transcriptTail()
        .map((s) => `<div class="m ${s.who}"><b>${s.who}</b><p>${esc(s.text.slice(-2000))}</p></div>`)
        .join('');
    return `<!doctype html><meta name="viewport" content="width=device-width,initial-scale=1"><title>devin remote</title>
<style>
body{background:#14161a;color:#e6e3dc;font:16px/1.5 ui-monospace,'Atkinson Hyperlegible Mono',monospace;max-width:640px;margin:0 auto;padding:16px}
.m{margin:10px 0;padding:10px 12px;border-radius:8px;white-space:pre-wrap;word-break:break-word}
.m b{opacity:.5;font-size:12px}.m p{margin:4px 0 0}
.devin{background:#1d2127;border-left:3px solid #2563eb}
.you{background:#1d2620;border-left:3px solid #e2554a}
form{display:flex;gap:8px;margin:14px 0;position:sticky;top:8px}
input{flex:1;background:#0e1013;color:#e6e3dc;border:1px solid #33383f;border-radius:8px;padding:10px;font:inherit}
button{background:#2563eb;color:#fff;border:0;border-radius:8px;padding:10px 16px;font:inherit;cursor:pointer}
.status{background:#221f1a;border:1px solid #3a352c;border-radius:8px;padding:12px;white-space:pre-wrap}
h1{font-size:18px} h2{font-size:13px;opacity:.5;font-weight:400;margin:18px 0 6px;text-transform:uppercase;letter-spacing:.08em}
</style>
<h1>devin remote</h1>
<h2>status</h2><div class="status">${esc(status)}</div>
<h2>talk to it</h2>
<form method="post" action="/cmd"><input name="msg" placeholder="tell devin something…" autocomplete="off" required><button>send</button></form>
<h2>recent</h2>
<div id="tail">${tail}</div>
<script>
// Poll the tail — transcript steps appear as the agent writes them.
setInterval(async()=>{try{
const r=await fetch(location.pathname+location.search+'&tail=1');const j=await r.json();
document.getElementById('tail').innerHTML=j.map(s=>'<div class="m '+s.who+'"><b>'+s.who+'</b><p>'+s.text.replace(/[&<>"]/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;'}[c]))+'</p></div>').join('');
}catch(e){}},3000);
</script>`;
}

const srv = http.createServer((req, res) => {
    const url = new URL(req.url ?? '/', `http://${host}:${PORT}`);
    if (url.searchParams.get('t') !== TOKEN) {
        res.writeHead(404).end('not found');
        return;
    }
    if (url.searchParams.get('tail')) {
        res.writeHead(200, { 'content-type': 'application/json' });
        res.end(JSON.stringify(transcriptTail().map((s) => ({ who: s.who, text: s.text.slice(-2000) }))));
        return;
    }
    if (url.pathname === '/cmd' && req.method === 'POST') {
        let body = '';
        req.on('data', (c) => (body += c));
        req.on('end', () => {
            const msg = new URLSearchParams(body).get('msg')?.trim();
            if (msg) appendFileSync(INBOX, JSON.stringify({ at: new Date().toISOString(), msg }) + '\n');
            res.writeHead(303, { location: `/?t=${TOKEN}` }).end();
        });
        return;
    }
    if (url.pathname === '/status' && req.method === 'POST') {
        let body = '';
        req.on('data', (c) => (body += c));
        req.on('end', () => {
            writeFileSync(STATUS, new URLSearchParams(body).get('md') ?? '');
            res.writeHead(303, { location: `/?t=${TOKEN}` }).end();
        });
        return;
    }
    res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
    res.end(page());
});

srv.listen(PORT, host, () => {
    console.log(`devin-remote → ${base}\n`);
    writeFileSync(join(dir, '.last-url'), base);
    // QR of the full URL — the token rides in it, so keep it off anything shared.
    try {
        createRequire(import.meta.url)('qrcode-terminal')
            .generate(base, { small: true }, (s) => console.log(s));
    } catch {
        console.log('(no qrcode-terminal — run `npm i` in .devin/remote for the QR)');
    }
});
