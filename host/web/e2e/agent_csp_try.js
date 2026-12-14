// A build with its Content-Security-Policy on can reach the agent bridge
// (app.agent-mcp.reach). The app runs under LIT_CSP=1, the same policy
// that every build serves. First the tab names a port that the policy
// does not open: its bridge gets no tab, and the page logs the refusal.
// That control shows that the policy is live in this run. Then the tab
// dials AGENT_PORT (4311, the port a production build always dials),
// attaches, and an agent edit lands on its page.
//
//     node e2e/agent_csp_try.js      (port 4311 must be free)
//
// A dev server keeps `?agent=PORT` for test rigs, so the control can
// name a closed port. test/csp.test.ts checks the production pin.
import { serve, portFree, freePort } from './serve.js';
import { Driver } from './drive.js';
import { mcpBridge } from './mcpclient.js';
import { AGENT_PORT } from '../src/agent.ts';

process.env.LIT_CSP ??= '1';
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const js = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// Another bridge on 4311 would answer for another checkout's tab. Stop
// it first; this script never kills a process it did not start.
if (!(await portFree(AGENT_PORT))) {
    console.log(`FAIL port ${AGENT_PORT} is held — stop that bridge (lsof -nP -iTCP:${AGENT_PORT} -sTCP:LISTEN), then run again`);
    process.exit(1);
}

const { base, close } = await serve();
const closed = await freePort();
const user = mcpBridge(AGENT_PORT);
const shut = mcpBridge(closed);
const A = await Driver.launch();
// Chrome's refusal names the blocked URL first ("Connecting to 'http://…'
// violates …"), then quotes the whole connect-src list, which names 4311
// too. So match the blocked URL only.
const refusals = (port) => A.consoleErrors.filter((e) => /Content Security Policy/.test(e) && e.includes(`to 'http://127.0.0.1:${port}/`));

try {
    // r[verify app.agent-mcp.reach]
    const html = await (await fetch(base)).text();
    const meta = /http-equiv="Content-Security-Policy" content="([^"]*)"/.exec(html)?.[1] ?? '';
    ok('the page carries the CSP', /connect-src/.test(meta), html.slice(0, 300));
    ok(`its connect-src opens ${AGENT_PORT} and not the control port`, meta.includes(`http://127.0.0.1:${AGENT_PORT}`) && !meta.includes(`:${closed}`), meta);
    await Promise.all([user.ready, shut.ready]);

    // ── the control: a port the policy does not open ──
    await A.boot(`${base}?agent=${closed}`, { timeout: 120000 });
    const t0 = Date.now();
    while (!refusals(closed).length && Date.now() - t0 < 20000) await sleep(250);
    ok(`the CSP refuses the dial to ${closed}`, refusals(closed).length > 0, js(A.consoleErrors.slice(0, 4)));
    const down = await shut.call('memex_status');
    ok('…so that bridge has no tab', down.connected === false, js(down).slice(0, 300));
    ok('…and the tab says its bridge is down', (await A.eval('__lit.agent')) === 'down');

    // ── the bridge port ──
    await A.boot(`${base}?agent=${AGENT_PORT}`, { timeout: 120000 });
    // The tab's state turns live only when a held poll answers, so ask
    // the bridge first: it counts a parked poll as an attached tab.
    let st = {};
    for (const t1 = Date.now(); !st.connected && Date.now() - t1 < 30000; ) {
        st = await user.call('memex_status');
        if (!st.connected) await sleep(500);
    }
    ok(`a tab attaches to the bridge on ${AGENT_PORT}`, st.connected === true, js(st).slice(0, 300));
    const go = await user.call('memex_nav', { op: 'goto', name: 'agent-csp', create: true });
    ok('memex_nav goto', go.ok === true, js(go));
    const text = 'reached through the CSP';
    const ins = await user.call('memex_edit', { op: 'insert', page: 'agent-csp', kind: 'prose', text });
    ok('memex_edit insert answers', !!ins.id, js(ins));
    await A.waitFor(`(__lit.cards ?? []).some((c) => c.text === ${js(text)})`, { timeout: 15000, label: 'card on the page' });
    ok('…and the card is on the tab’s page', true);
    ok('the tab says its channel is live', (await A.eval('__lit.agent')) === 'live');
    ok(`no refusal names ${AGENT_PORT}`, refusals(AGENT_PORT).length === 0, js(refusals(AGENT_PORT)));
} catch (e) {
    ok('run', false, String(e).slice(0, 500));
    for (const err of A.consoleErrors.slice(0, 8)) console.log(`  [console] ${err}`);
}

for (const r of results) console.log(r);
user.kill();
shut.kill();
await A.close();
await close();
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
// A child's handle can outlive the teardown; leave rather than hang.
process.exit(0);
