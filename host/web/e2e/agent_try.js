// Live smoke for the agent bridge: real vite + headless Chrome with
// ?agent=PORT + the real Rust bridge (literate-agent-mcp), driven as an MCP client. The
// tool calls cross MCP stdio → HTTP long-poll → agentOp in the live
// app. A write lands as a document edit the page can read back.
import { spawnBridge } from './mcpclient.js';
import { Driver } from './drive.js';
import { serve } from './serve.js';

// a free port, named by the bridge (a fixed one met other checkouts)
let failed = 0;
const check = (name, ok, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok || !detail ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};

const { base: BASE, close: closeVite } = await serve();
const { proc: bridge, ready: bridgeReady } = spawnBridge(0);
const PORT = await bridgeReady;

// -- MCP client ------------------------------------------------------
const replies = new Map();
let buf = '';
bridge.stdout.on('data', (d) => {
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
        }
    }
});
let rpcId = 0;
const rpc = (method, params, ms = 30_000) => {
    const id = ++rpcId;
    return new Promise((res, rej) => {
        replies.set(id, res);
        bridge.stdin.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n');
        setTimeout(() => rej(new Error(`${method} timed out`)), ms);
    });
};
const callText = async (name, args = {}, ms) => {
    const r = await rpc('tools/call', { name, arguments: args }, ms);
    if (r.error) throw new Error(`${name}: ${r.error.message}`);
    return JSON.parse(r.result.content[0].text);
};

try {
    await rpc('initialize');

    // The app attaches on load, start Chrome pointed at ?agent=PORT.
    const d = await Driver.launch();
    await d.boot(`${BASE}?agent=${PORT}`);
    // The app reads "live" only once a held long-poll answers, a noop
    // after the bridge's POLL_MS (20s) or the first real command. Send
    // the command; its answer is what flips the state.
    await d.waitFor('__lit.agent === "connecting" || __lit.agent === "live"', { timeout: 10000, label: 'agent channel dialing' });
    const st = await callText('memex_status');
    await d.waitFor('__lit.agent === "live"', { timeout: 5000, label: 'agent channel live' });
    check('status connected', st.connected === true, JSON.stringify(st).slice(0, 200));

    const pages = await callText('memex_read', { uri: 'nina://pages' });
    check('pages listed', Array.isArray(pages), JSON.stringify(pages).slice(0, 200));
    const target = pages.find((p) => p.current) ?? pages[0];
    check('a page is open', !!target, JSON.stringify(pages).slice(0, 200));

    const before = await callText('memex_read', { page: target.name });
    check('read cards', Array.isArray(before.cards), JSON.stringify(before).slice(0, 200));

    const ins = await callText('memex_edit', {
        op: 'insert',
        kind: 'code',
        text: 'let agent_was_here = 42',
    });
    check('insert returned', ins.ok === true || !!ins.id, JSON.stringify(ins).slice(0, 200));

    // r[verify app.agent-prompt-reply]
    const promptIns = await callText('memex_edit', {
        op: 'insert',
        kind: 'prompt',
        text: 'thread: thr_test\nstatus: working\n\nwhat color?\n',
    });
    const promptReply = await callText('memex_prompt', {
        op: 'reply',
        card: promptIns.id,
        text: 'blue',
    });
    check('memex_prompt reply ok', promptReply.ok === true, JSON.stringify(promptReply).slice(0, 200));
    const promptRead = await callText('memex_prompt', { op: 'read', card: promptIns.id });
    check(
        'memex_prompt wrote status+reply',
        promptRead.status === 'done' && String(promptRead.reply ?? '').includes('blue'),
        JSON.stringify(promptRead).slice(0, 300),
    );
    await callText('memex_edit', { op: 'delete', card: promptIns.id });

    const after = await callText('memex_read', { page: target.name });
    const found = (after.cards ?? []).some((c) => (c.text ?? '').includes('agent_was_here'));
    check('card visible through the doc', found);

    // And in the live page's own card list — it's a real document edit.
    const inApp = await d.eval(`__lit.cards.some(c => c.text.includes('agent_was_here'))`);
    check('card visible in __lit.cards', inApp === true);

    const gone = await callText('memex_edit', { op: 'delete', card: ins.id ?? after.cards.at(-1).id });
    check('delete returned', gone.ok === true, JSON.stringify(gone).slice(0, 200));

    // peek reads a page's source WITHOUT navigating, the
    // gradebook's read move.
    const other = (await callText('memex_read', { uri: 'nina://pages' })).find((p) => !p.current) ?? target;
    const pk = await callText('memex_read', { page: other.name });
    check('peek returns src', typeof pk.own === 'string', JSON.stringify(pk).slice(0, 200));
    const stillHere = await d.eval('__lit.doc.name()');
    check('peek did not navigate', stillHere === target.name, `open: ${stillHere}, peeked: ${pk.page}`);

    // checksrc runs checks on arbitrary source, no file, no nav.
    const cs = await callText('memex_run', { op: 'checksrc', src: 'check 1 + 1 == 2' });
    check('checksrc ok result', cs.results?.[0]?.ok === true, JSON.stringify(cs).slice(0, 200));
    const csMissing = await callText('memex_run', { op: 'checksrc', src: 'use "definitely-no-page";\ncheck true' });
    check(
        'checksrc reports missing includes',
        (csMissing.missing ?? []).includes('definitely-no-page'),
        JSON.stringify(csMissing).slice(0, 200),
    );

    // hash, blake3 parity with host::hash.
    const h = await callText('memex_run', { op: 'hash', text: 'hello' });
    check(
        'hash matches blake3',
        h.hash === 'ea8f163db38682925e4491c5e58d4bb3506ef8c14eb78a86e908c5624a67200f',
        JSON.stringify(h).slice(0, 200),
    );

    await d.close();
} catch (e) {
    console.log('FAIL', e.message);
    failed++;
}
bridge.kill();
await closeVite();
console.log(failed ? `\n${failed} failed` : 'agent smoke passed');
process.exit(failed ? 1 : 0);
