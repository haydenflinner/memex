// A minimal MCP stdio client for the agent-bridge suites: spawns the
// Rust bridge `literate-agent-mcp` (host/agent-mcp) on `port`, speaks
// JSON-RPC, keeps every notification it sends (resources/updated …) for
// the test to wait on.
import { execFileSync, spawn } from 'node:child_process';

/// The bridge binary, built for this checkout first so it is current:
/// the path cargo reports for the built executable.
let bridgeBin = null;
function bridgeBinary() {
    if (bridgeBin) return bridgeBin;
    // Film/live harnesses with a known-current copied binary can skip the
    // otherwise-always cargo check; ordinary suites still build first.
    if (process.env.LIT_AGENT_MCP_BIN) return (bridgeBin = process.env.LIT_AGENT_MCP_BIN);
    const out = execFileSync('cargo', ['build', '--quiet', '--message-format=json-render-diagnostics', '-p', 'literate-agent-mcp'], {
        cwd: new URL('../..', import.meta.url).pathname,
        encoding: 'utf8',
        stdio: ['ignore', 'pipe', 'inherit'],
        maxBuffer: 64 << 20,
    });
    for (const line of out.split('\n')) {
        if (!line.startsWith('{')) continue;
        const m = JSON.parse(line);
        if (m.reason === 'compiler-artifact' && m.target?.name === 'literate-agent-mcp' && m.executable) bridgeBin = m.executable;
    }
    if (!bridgeBin) throw new Error('cargo built no literate-agent-mcp executable');
    return bridgeBin;
}

/// The agent bridge, the Rust `literate-agent-mcp` that replaced the
/// retired scripts/agent-mcp.ts. The binary itself is the child, not
/// `cargo run`: killing `proc` must stop the bridge, which by design
/// outlives its stdin. `ready` resolves with the port from the
/// `[agent-mcp] :N bound` line (pass port 0 for a free one), and rejects
/// when this instance became a stdio proxy to another checkout's bridge
/// on a fixed port: that bridge would answer for a different app.
///
/// The suites drive a throwaway profile, so the bridge serves without
/// keycards (`--dev-no-auth`). Pass `keyed: true` for a suite that tests
/// the keycard gate: that bridge refuses a call without `MEMEX_KEY`.
export function spawnBridge(port, { timeoutMs = 60_000, keyed = false } = {}) {
    const args = ['--port', String(port), ...(keyed ? [] : ['--dev-no-auth'])];
    const proc = spawn(bridgeBinary(), args, { stdio: ['pipe', 'pipe', 'pipe'] });
    const ready = new Promise((resolve, reject) => {
        let err = '';
        const t = setTimeout(() => reject(new Error(`agent bridge did not bind in ${timeoutMs} ms:\n${err}`)), timeoutMs);
        proc.stderr.on('data', (d) => {
            process.stderr.write(d);
            err += d.toString();
            const m = /\[agent-mcp\] :(\d+) bound/.exec(err);
            if (m) {
                clearTimeout(t);
                resolve(Number(m[1]));
            } else if (/already served/.test(err)) {
                clearTimeout(t);
                reject(new Error(`agent bridge port ${port} is held by another bridge:\n${err}`));
            }
        });
        proc.on('exit', (c) => {
            clearTimeout(t);
            reject(new Error(`agent bridge exited (${c}) before it bound:\n${err}`));
        });
    });
    return { proc, ready };
}

export function mcpBridge(port) {
    const { proc, ready } = spawnBridge(port);
    const replies = new Map();
    const notes = [];
    let buf = '';
    proc.stdout.on('data', (d) => {
        buf += d;
        let i;
        while ((i = buf.indexOf('\n')) >= 0) {
            const line = buf.slice(0, i);
            buf = buf.slice(i + 1);
            if (!line.trim()) continue;
            const m = JSON.parse(line);
            if (m.id !== undefined && replies.has(m.id)) {
                replies.get(m.id)(m);
                replies.delete(m.id);
            } else if (m.method) notes.push(m);
        }
    });
    let id = 0;
    const rpc = async (method, params, ms = 60_000) => {
        await ready;
        const n = ++id;
        return new Promise((res, rej) => {
            replies.set(n, res);
            proc.stdin.write(JSON.stringify({ jsonrpc: '2.0', id: n, method, params }) + '\n');
            setTimeout(() => rej(new Error(`${method} ${params?.name ?? params?.uri ?? ''} timed out`)), ms);
        });
    };
    return {
        rpc,
        notes,
        ready,
        /// A tool call: its JSON result (`{error}` when it failed), or the
        /// raw content list for image results.
        async call(name, args = {}, ms) {
            const r = await rpc('tools/call', { name, arguments: args }, ms);
            if (r.error) return { error: r.error.message };
            const c = r.result.content;
            if (c.some((x) => x.type === 'image')) return { content: c, meta: JSON.parse(c.find((x) => x.type === 'text')?.text ?? '{}') };
            return JSON.parse(c[0].text);
        },
        /// Wait until a notification matching `pred` arrives.
        async note(pred, ms = 20_000) {
            const t0 = Date.now();
            for (;;) {
                const hit = notes.find(pred);
                if (hit) return hit;
                if (Date.now() - t0 > ms) throw new Error('no matching notification');
                await new Promise((r) => setTimeout(r, 100));
            }
        },
        kill: () => proc.kill(),
    };
}
