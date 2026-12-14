// The agent's social tools end to end: the real Rust bridge (literate-agent-mcp) bridge as
// an MCP client, browser A on ?agent=PORT, browser B a person on the
// same keeper. The agent befriends @bob (after the user says yes, and
// is refused when they say no), messages him, hears his reply through
// memex_watch `social` events, sets A's status, and reads trophies.
//
//     node e2e/agent_social_try.js
import { spawnBridge } from './mcpclient.js';
import { startNet } from './livenet.js';

// a free port, named by the bridge (a fixed one met other checkouts)
const net = await startNet();
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const js = JSON.stringify;

const { proc: bridge, ready: bridgeReady } = spawnBridge(0);
const PORT = await bridgeReady;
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
const rpc = (method, params, ms = 60_000) => {
    const id = ++rpcId;
    return new Promise((res, rej) => {
        replies.set(id, res);
        bridge.stdin.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n');
        setTimeout(() => rej(new Error(`${method} ${params?.name ?? ''} timed out`)), ms);
    });
};
/// A tool call's parsed result, or `{error}` when it failed.
const call = async (name, args = {}, ms) => {
    const r = await rpc('tools/call', { name, arguments: args }, ms);
    if (r.error) return { error: r.error.message };
    return JSON.parse(r.result.content[0].text);
};

const [A, B] = await net.browsers(2);
/// Make a gated call and answer the user's prompt with `label`.
const asked = async (name, args, label) => {
    const p = call(name, args, 90_000);
    await A.waitFor(`__lit.social().toasts().some((t) => t.kind === 'ask')`, { timeout: 20000, label: `${name} asks` });
    await A.eval(`__lit.social().actOn('ask', ${js(label)})`, true);
    return p;
};

try {
    await rpc('initialize');
    await A.boot(`${net.url}&agent=${PORT}`);
    await B.boot(net.url);
    for (const d of [A, B]) await d.waitFor(`__lit.network().connected`, { timeout: 120000, label: 'linked' });
    for (const [d, n] of [[A, 'alice'], [B, 'bob']]) {
        await d.eval(`__lit.network().create(${js(n)})`, true);
        const err = await d.eval(`__lit.network().claim(${js(n)})`, true);
        if (err) throw new Error(`claim ${n}: ${err}`);
    }
    for (const d of [A, B]) await d.waitFor(`__lit.social().ready`, { timeout: 60000, label: 'social page' });
    const st = await call('memex_status');
    ok('the agent is attached to A', st.connected === true, js(st).slice(0, 200));

    // The world tool reaches the app (it used to be an unknown op).
    const w = await call('memex_world', { action: 'state' });
    ok('memex_world reaches the app', /no `world`/.test(w.error ?? '') || !w.error, js(w));

    // Declined: the act errors and nothing happens.
    const no = await asked('memex_people', { op: 'add', who: '@bob' }, 'no');
    ok("a declined prompt stops the act", /didn't allow/.test(no.error ?? ''), js(no));
    ok('…and bob hears nothing', !(await B.eval(`__lit.social().toasts().some((t) => t.kind === 'request')`)));

    // Allowed for the session.
    const add = await asked('memex_people', { op: 'add', who: '@bob' }, 'allow this session');
    ok('allowed, the agent sends a friend request', add.ok === true && add.state === 'out', js(add));
    await B.waitFor(`__lit.social().toasts().some((t) => t.kind === 'request')`, { timeout: 30000, label: 'bob gets it' });
    await B.eval(`__lit.social().actOn('request', 'accept')`, true);
    await A.waitFor(`__lit.social().friends().some((f) => f.state === 'friend')`, { timeout: 30000, label: 'friends' });
    const soc = await call('memex_people', { op: 'list' });
    const bob = soc.friends?.find((f) => f.who === '@bob');
    ok('memex_people list shows @bob as a friend', bob?.state === 'friend', js(soc).slice(0, 300));

    // A message out (no prompt now, allowed this session) …
    const sent = await call('memex_chat', { op: 'send', with: '@bob', text: 'hello from the agent' });
    ok('memex_chat send', sent.ok === true, js(sent));
    await B.waitFor(
        `__lit.social().threads().some((t) => __lit.social().messages(t.roster).some((m) => m.text === 'hello from the agent'))`,
        { timeout: 30000, label: 'bob reads it' },
    );
    ok('bob receives it', true);
    // … and the reply in, through the watch feed.
    const cur = (await call('memex_watch', { kinds: 'social', timeout_ms: 100 })).cursor ?? 0;
    await B.eval(`__lit.social().send(${js(sent.thread)}, 'hi agent')`, true);
    // Change nudges (`kind: changed`) ride the same feed, watch on
    // until the message's own event comes by.
    let heard = null;
    for (let after = cur, t0 = Date.now(); !heard && Date.now() - t0 < 30_000; ) {
        const ev = await call('memex_watch', { kinds: 'social', after, timeout_ms: 10000 }, 20_000);
        after = ev.cursor ?? after;
        heard = ev.events?.find((e) => e.kind === 'msg' && /hi agent/.test(e.body ?? '')) ?? null;
    }
    ok('memex_watch hears the reply as a social event', !!heard);
    const msgs = await call('memex_chat', { op: 'read', with: '@bob' });
    ok('memex_chat read', msgs.messages?.some((m) => m.from === '@bob' && m.text === 'hi agent'), js(msgs).slice(0, 300));

    // Status the friends see.
    const pr = await call('memex_people', { op: 'presence', shown: 'busy', msg: 'pairing with an agent' });
    ok('memex_people presence sets it', pr.s === 'busy', js(pr));
    const pa = await A.eval(`__lit.network().person`);
    await B.waitFor(`__lit.social().presence(${js(pa)}).st?.msg === 'pairing with an agent'`, { timeout: 20000, label: 'bob sees it' });
    ok('…and bob sees it', true);

    const tro = await call('memex_trophies', { verify: true });
    ok('memex_trophies answers', Array.isArray(tro.trophies) && Array.isArray(tro.boards), js(tro).slice(0, 200));
} catch (e) {
    ok('run', false, String(e).slice(0, 500));
    for (const [n, d] of [['A', A], ['B', B]]) {
        const s = await d.eval(`JSON.stringify({ friends: __lit.social().friends(), toasts: __lit.social().toasts(), agent: __lit.agent })`, true).catch((e) => String(e));
        console.log(`  [${n}] ${String(s).slice(0, 1200)}`);
    }
}

for (const r of results) console.log(r);
bridge.kill();
await net.stop();
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
