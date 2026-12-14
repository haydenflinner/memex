// One MCP tool call against the agent bridge, the way an MCP client
// (Claude Code, Antigravity, any agent) makes it: spawn the bridge on
// its port (a held port turns it into a stdio proxy), `initialize`,
// `tools/call`, print the JSON result.
//
//   node fieldguide/mcp.mjs [--port 4391] memex_edit '{"op":"insert",...}'
//   node fieldguide/mcp.mjs memex_edit @args.json
//
// Every call is appended to fieldguide/journal.jsonl (tool, args with
// long text clipped, ok, ms), the authoring log for the devlog.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const argv = process.argv.slice(2);
let port = Number(process.env.NINA_AGENT_PORT ?? 4391);
if (argv[0] === '--port') { port = Number(argv[1]); argv.splice(0, 2); }
const [tool, raw = '{}'] = argv;
const args = JSON.parse(raw.startsWith('@') ? fs.readFileSync(raw.slice(1), 'utf8') : raw);
const bin = path.resolve(here, '../../target/debug/literate-agent-mcp');
const proc = spawn(bin, ['--port', String(port)], { stdio: ['pipe', 'pipe', 'ignore'] });
let buf = '';
const waiting = new Map();
proc.stdout.on('data', (d) => {
    buf += d;
    let i;
    while ((i = buf.indexOf('\n')) >= 0) {
        const line = buf.slice(0, i);
        buf = buf.slice(i + 1);
        if (!line.trim()) continue;
        const m = JSON.parse(line);
        if (m.id !== undefined && waiting.has(m.id)) waiting.get(m.id)(m);
    }
});
let n = 0;
const rpc = (method, params) => new Promise((res) => {
    const id = ++n;
    waiting.set(id, res);
    proc.stdin.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n');
});
const t0 = Date.now();
await rpc('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'fieldguide-author', version: '0' } });
const r = await rpc('tools/call', { name: tool, arguments: args });
let out;
if (r.error) out = { error: r.error.message };
else {
    const c = r.result.content ?? [];
    const img = c.find((x) => x.type === 'image');
    const txt = c.find((x) => x.type === 'text')?.text ?? '{}';
    try { out = JSON.parse(txt); } catch { out = { text: txt }; }
    if (r.result.isError) out = { isError: true, ...out };
    if (img && process.env.SNAP_OUT) {
        fs.writeFileSync(process.env.SNAP_OUT, Buffer.from(img.data, 'base64'));
        out = { ...out, snapshot: process.env.SNAP_OUT };
    }
}
const clip = (v) => (typeof v === 'string' && v.length > 160 ? `${v.slice(0, 160)}… (${v.length} chars)` : v);
const logged = Object.fromEntries(Object.entries(args).map(([k, v]) => [k, clip(v)]));
fs.appendFileSync(path.join(here, 'journal.jsonl'), JSON.stringify({ t: new Date().toISOString(), tool, args: logged, ok: !out.error && !out.isError, ms: Date.now() - t0, out: JSON.stringify(out).slice(0, 300) }) + '\n');
proc.kill();
// exit only once stdout drains: a pipe takes a large result in
// several writes, and exiting first cut it short
process.stdout.write(JSON.stringify(out, null, 1) + '\n', () => process.exit(0));
