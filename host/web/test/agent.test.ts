// node test/agent.test.ts. The agent bridge (literate-agent-mcp, the
// Rust port of the retired scripts/agent-mcp.ts — 🖥️/console/mcp-rust):
// MCP stdio on one side, the app's long-poll loop on the other. A fake
// app (same request shape as src/agent.ts) proves commands round-trip,
// results come back, and the disconnected path fails with the right
// hint, no browser needed.
import { spawn, spawnSync, type ChildProcess } from 'node:child_process';

let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok || !detail ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

// `--port 0`: the bridge binds a free port and names it on stderr. A
// fixed port met another checkout's run of this suite: the second bridge
// became a stdio proxy to the first, and the two fake apps answered each
// other's commands.
// The build goes through the executor. The bridge is a server, so it runs
// outside: `cargo run` then has nothing to build.
const host = new URL('../..', import.meta.url).pathname;
spawnSync(`${host}../tools/build-lock`, ['cargo', 'build', '--quiet', '-p', 'literate-agent-mcp'], { cwd: host, stdio: 'inherit' });
const bridge: ChildProcess = spawn(
    'cargo',
    // The fake app here is no browser tab, so the bridge serves without
    // keycards. host/agent-mcp tests the gate itself.
    ['run', '--quiet', '-p', 'literate-agent-mcp', '--', '--port', '0', '--dev-no-auth'],
    {
        cwd: new URL('../..', import.meta.url).pathname,
        stdio: ['pipe', 'pipe', 'pipe'],
    },
);
bridge.on('exit', (c) => {
    if (!dead) console.log(`bridge exited early: ${c}`);
});
let base = '';
/// Resolves once the bridge listens (after cargo has built it, however
/// long that takes), with the port it bound.
const listening = new Promise<number>((resolve, reject) => {
    let err = '';
    bridge.stderr!.on('data', (d) => {
        process.stderr.write(d);
        err += d.toString();
        const m = /\[agent-mcp\] :(\d+) bound/.exec(err);
        if (m) resolve(Number(m[1]));
    });
    bridge.on('exit', (c) => reject(new Error(`bridge exited (${c}) before it listened`)));
});

// -- the fake app: src/agent.ts's pull loop ----------------------------

let dead = false;
let appTask: Promise<void> | null = null;
const operations: string[] = [];

function fakeApp(dispatch: (op: string, args: any) => Promise<unknown>) {
    let work: Promise<void> = Promise.resolve();
    appTask = (async () => {
        while (!dead) {
            try {
                const r = await fetch(`${base}/agent/cmd?s=test`);
                const cmd = (await r.json()) as { seq: number; op: string; args: any };
                if (cmd.op === 'noop' || !cmd.seq) continue;
                work = work.then(async () => {
                    let body;
                    try {
                        body = { seq: cmd.seq, ok: true, result: await dispatch(cmd.op, cmd.args) };
                    } catch (e) {
                        body = { seq: cmd.seq, ok: false, error: String((e as Error).message) };
                    }
                    await fetch(`${base}/agent/res`, {
                        method: 'POST',
                        headers: { 'content-type': 'application/json' },
                        body: JSON.stringify(body),
                    });
                });
            } catch {
                if (dead) return;
                await sleep(100);
            }
        }
    })();
}

// -- the fake MCP client -----------------------------------------------

const replies = new Map<number, (m: any) => void>();
let buf = '';
bridge.stdout!.on('data', (d) => {
    buf += d.toString();
    let i;
    while ((i = buf.indexOf('\n')) >= 0) {
        const line = buf.slice(0, i);
        buf = buf.slice(i + 1);
        if (!line.trim()) continue;
        const m = JSON.parse(line);
        if (m.id !== undefined && replies.has(m.id)) {
            replies.get(m.id)!(m);
            replies.delete(m.id);
        }
    }
});

let rpcId = 0;
function rpc(method: string, params?: unknown, ms = 30_000): Promise<any> {
    const id = ++rpcId;
    return new Promise((resolve, reject) => {
        replies.set(id, resolve);
        bridge.stdin!.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n');
        setTimeout(() => reject(new Error(`rpc ${method} timed out`)), ms);
    });
}
const call = (name: string, args: object = {}, ms?: number) => rpc('tools/call', { name, arguments: args }, ms);
const callText = async (name: string, args: object = {}, ms?: number) => {
    const r = await call(name, args, ms);
    if (r.error) throw new Error(`${name}: ${r.error.message}`);
    return JSON.parse(r.result.content[0].text);
};

// -- the suite ----------------------------------------------------------

async function main() {
    base = `http://127.0.0.1:${await listening}`;

    const init = await rpc('initialize');
    check('initialize', init.result?.serverInfo?.name === 'memex');
    const tools = await rpc('tools/list');
    const names = (tools.result?.tools ?? []).map((t: any) => t.name);
    check(
        'tools listed',
        // Grouped: one tool per domain, an `op` inside. The list names
        // The live server lists only the grouped names.
        ['memex_status', 'memex_read', 'memex_edit', 'memex_nav', 'memex_run', 'memex_act'].every((n) => names.includes(n)) &&
            !names.includes('memex_write') &&
            names.every((n: string) => n.startsWith('memex_')),
        names.join(','),
    );

    // No app yet, status reports disconnected instead of hanging.
    const off = await callText('memex_status');
    check('status: disconnected', off.connected === false);

    // And a real tool fails fast with the connect hint.
    const noApp = await call('memex_read', {}, 15_000);
    check(
        'no app: fast error with hint',
        !!noApp.error?.message?.includes('no app connected'),
        JSON.stringify(noApp).slice(0, 200),
    );

    // App attaches.
    const page = {
        cards: [
            { index: 0, id: 'c1', kind: 'code', text: 'let x = 1' },
            { index: 1, id: 'c2', kind: 'prose', text: 'hello' },
        ],
    };
    fakeApp(async (op, args) => {
        operations.push(op === 'resource' ? args.uri : op);
        if (op === 'eval' && args.src === 'slow') {
            await sleep(11_000);
            return { ok: true, slow: true };
        }
        if (op === 'status') return { page: 'test-page', cards: 2 };
        if (op === 'read' || op === 'readpage') return { page: 'test-page', ...page };
        if (op === 'write') {
            if (args.text === 'BOOM') throw new Error('dispatch exploded');
            page.cards[Number(args.card)].text = String(args.text);
            return { ok: true, id: `c${Number(args.card) + 1}` };
        }
        if (op === 'splice') {
            const c = page.cards[Number(args.card)];
            const pos = Number(args.pos), del = Number(args.del ?? 0);
            c.text = c.text.slice(0, pos) + String(args.text) + c.text.slice(pos + del);
            return { ok: true, id: c.id, pos, len: c.text.length };
        }
        if (op === 'resource' && args.uri === 'nina://focus') return { card: 'c1', kind: 'code', head: 9, srcLine: 1 };
        if (op === 'resource' && args.uri === 'nina://peers') return { self: { id: 'me' }, peers: [{ name: 'amber-fox', card: 'c1' }] };
        throw new Error(`unknown op ${op}`);
    });
    // The app counts as attached once its first long-poll reaches the
    // bridge. Wait for that, not for a fixed time: under load the poll
    // took longer than the 300 ms sleep that stood here.
    let on: any;
    for (const until = Date.now() + 10_000; Date.now() < until; await sleep(50)) {
        on = await callText('memex_status');
        if (on.connected) break;
    }
    check('status: connected', on.connected === true && on.app?.page === 'test-page', JSON.stringify(on));

    const read = await callText('memex_read');
    check('read: cards round-trip', read.cards?.length === 2 && read.cards[0].text === 'let x = 1');

    // Long batch work keeps the command poll open. Before the app loop
    // changed, this failed as "no app connected" at the bridge's ten-second
    // attach check even though the fake app was healthy.
    const slow = await callText('memex_run', { op: 'eval', src: 'slow' }, 25_000);
    check('an 11s op stays connected', slow.ok === true && slow.slow === true, JSON.stringify(slow).slice(0, 200));

    // The grouped name and the old one-verb name reach the same op.
    const wr = await callText('memex_edit', { op: 'write', card: 0, text: 'let x = 2' });
    check('write: applied by the app', wr.ok === true && page.cards[0].text === 'let x = 2');

    // App-side errors come back as tool errors, not hangs.
    const boom = await call('memex_edit', { op: 'write', card: 0, text: 'BOOM' }, 15_000);
    check(
        'dispatch error surfaces as tool error',
        !!boom.error?.message?.includes('dispatch exploded'),
        JSON.stringify(boom).slice(0, 200),
    );
    const bad = await rpc('tools/call', { name: 'memex_nope', arguments: {} });
    check('unknown tool errors', !!bad.error?.message?.includes('no tool'));

    // -- the new type-ahead surface ------------------------------------
    const tools2 = await rpc('tools/list');
    const names2 = (tools2.result?.tools ?? []).map((t: any) => t.name);
    check(
        'type-ahead tools listed',
        ['memex_edit', 'memex_read', 'memex_watch'].every((n) => names2.includes(n)),
        names2.join(','),
    );

    const sp = await callText('memex_edit', { op: 'splice', card: 0, pos: 9, text: ' + 1' });
    check('splice: app applied at pos', page.cards[0].text === 'let x = 2 + 1' && sp.len === 13, JSON.stringify(sp));

    const fo = await callText('memex_read', { uri: 'nina://focus' });
    check('focus: caret + card round-trip', fo.card === 'c1' && fo.srcLine === 1, JSON.stringify(fo));

    const pr = await callText('memex_read', { uri: 'nina://peers' });
    check('peers: roster round-trip', pr.peers?.[0]?.name === 'amber-fox', JSON.stringify(pr));

    // Event feed: app POSTs, a held memex_watch wakes with it.
    const watchP = callText('memex_watch', { after: 0, timeout_ms: 5000 }, 10_000);
    await sleep(150);
    await fetch(`${base}/agent/event`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ events: [{ type: 'edit', card: 'c1', text: 'let x = 3' }] }),
    });
    const w1 = await watchP;
    check(
        'watch: pushed event lands',
        w1.events?.length === 1 && w1.events[0].type === 'edit' && w1.events[0].n === 1,
        JSON.stringify(w1).slice(0, 200),
    );

    // `after` resumes, the same event doesn't repeat, an empty page
    // is a valid beat.
    const w2 = await callText('memex_watch', { after: 1, timeout_ms: 400 }, 5_000);
    check('watch: timeout returns empty page', w2.events?.length === 0 && w2.cursor === 1, JSON.stringify(w2));

    // Filters: kinds + card narrow the replay.
    await fetch(`${base}/agent/event`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ events: [
            { type: 'caret', card: 'c1', head: 4 },
            { type: 'edit', card: 'c2', text: 'library' },
        ] }),
    });
    const w3 = await callText('memex_watch', { after: 1, kinds: 'edit', card: 'c2', timeout_ms: 400 }, 5_000);
    check(
        'watch: kinds+card filter',
        w3.events?.length === 1 && w3.events[0].card === 'c2',
        JSON.stringify(w3).slice(0, 200),
    );

    // The bare-HTTP watch endpoint answers too (proxy mode's path).
    const hw = await fetch(`${base}/agent/watch?after=1&ms=400`).then((r) => r.json());
    check('watch: GET /agent/watch replays buffer', hw.events?.length === 2, JSON.stringify(hw).slice(0, 200));

    check(
        'ops reached the app in order',
        operations.join(',') === 'status,readpage,eval,write,write,splice,nina://focus,nina://peers',
        JSON.stringify(operations),
    );
}

main()
    .catch((e) => {
        console.log(`❌ suite: ${e.message}`);
        failed++;
    })
    .finally(() => {
        dead = true;
        bridge.kill();
        // the fake app's held long-poll doesn't block exit
        setTimeout(() => process.exit(failed ? 1 : 0), 100);
    });
