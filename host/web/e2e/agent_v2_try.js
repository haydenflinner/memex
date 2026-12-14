// The agent bridge's grouped surface end to end: protocol negotiation,
// sixteen tools, nina:// resources with live update notifications,
// reading a page without opening it, edit + undo, ink, a snapshot the
// agent can see, playing a game, the page's roster, and a second tab
// that becomes the agent's OWN person (memex_self) and befriends the
// user without asking anyone, showing as a bot.
//
//     node e2e/agent_v2_try.js
import { startNet } from './livenet.js';
import { mcpBridge } from './mcpclient.js';

const net = await startNet();
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const js = JSON.stringify;
const PA = 4331;
const PC = 4332;
const user = mcpBridge(PA);
const self = mcpBridge(PC);
const [A, C] = await net.browsers(2);

try {
    // ── protocol ──
    const init = await user.rpc('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'e2e', version: '0' } });
    ok('negotiates the asked protocol version', init.result.protocolVersion === '2025-06-18', js(init.result));
    ok('advertises resource subscriptions', init.result.capabilities.resources?.subscribe === true && !!init.result.instructions);
    const old = await self.rpc('initialize', { protocolVersion: '1999-01-01' });
    ok('an unknown version gets the server’s own', /^20\d\d-\d\d-\d\d$/.test(old.result.protocolVersion), js(old.result));
    const tools = (await user.rpc('tools/list')).result.tools.map((t) => t.name);
    ok(
        'grouped memex tools, memex_export and memex_act among them, no old names listed',
        tools.includes('memex_edit') && tools.includes('memex_prompt') && tools.includes('memex_export') && tools.includes('memex_act') && !tools.includes('memex_insert') && tools.every((t) => t.startsWith('memex_')),
        js(tools),
    );

    await A.boot(`${net.url}&agent=${PA}`);
    await C.boot(`${net.url}&agent=${PC}`);
    for (const d of [A, C]) await d.waitFor(`__lit.network().connected`, { timeout: 120000, label: 'linked' });
    await A.eval(`__lit.network().create('alice')`, true);
    if (await A.eval(`__lit.network().claim('alice')`, true)) throw new Error('claim alice');
    await A.waitFor(`__lit.social().ready`, { timeout: 60000, label: 'social' });
    const st = await user.call('memex_status');
    ok('status says who the agent acts as', st.app?.self?.own === false && !!st.app?.self?.person, js(st).slice(0, 300));

    // ── resources ──
    const go = await user.call('memex_nav', { op: 'goto', name: 'agent-v2', create: true });
    ok('memex_nav goto', go.ok === true, js(go));
    const uri = 'nina://page/agent-v2';
    const list = (await user.rpc('resources/list')).result.resources.map((r) => r.uri);
    ok('resources list pages', list.includes('nina://pages') && list.includes(uri), js(list).slice(0, 300));
    const tpl = (await user.rpc('resources/templates/list')).result.resourceTemplates.map((t) => t.uriTemplate);
    ok('…and templates', tpl.includes('nina://page/{name}') && tpl.includes('nina://chat/{thread}'), js(tpl));
    await user.rpc('resources/subscribe', { uri });
    const ins = await user.call('memex_edit', { op: 'insert', page: 'agent-v2', kind: 'code', text: 'let agent_v2 = 7' });
    ok('memex_edit insert', !!ins.id, js(ins));
    await user.note((n) => n.method === 'notifications/resources/updated' && n.params.uri === uri);
    ok('a subscribed page notifies when it changes', true);
    const page = JSON.parse((await user.rpc('resources/read', { uri })).result.contents[0].text);
    ok('resources/read the page', page.cards?.some((c) => c.text === 'let agent_v2 = 7'), js(page).slice(0, 300));
    const focus = await user.call('memex_read', { uri: 'nina://focus' });
    ok('memex_read any resource', focus.page === 'agent-v2', js(focus).slice(0, 200));

    // Reading another page doesn't open it.
    await user.call('memex_nav', { op: 'goto', name: 'agent-v2-b', create: true });
    const other = await user.call('memex_read', { page: 'agent-v2' });
    const still = await A.eval('__lit.doc.name()');
    ok('memex_read a page without opening it', other.cards?.some((c) => c.text === 'let agent_v2 = 7') && still === 'agent-v2-b', `${still} ${js(other).slice(0, 200)}`);
    await user.call('memex_nav', { op: 'goto', name: 'agent-v2' });

    // ── undo, ink, sight ──
    const ins2 = await user.call('memex_edit', { op: 'insert', page: 'agent-v2', kind: 'prose', text: 'to be undone' });
    await user.call('memex_edit', { op: 'undo' });
    const after = await user.call('memex_read', {});
    ok('memex_edit undo takes the edit back', !after.cards.some((c) => c.id === ins2.id), js(after.cards.map((c) => c.text)));
    const drew = await user.call('memex_draw', { page: 'agent-v2', strokes: [[[100, 400], [300, 420], [500, 380]]], color: '#2b4f9e', size: 6 });
    ok('memex_draw lands a stroke', drew.ok === true && drew.strokes === 1, js(drew));
    const snap = await user.call('memex_see', { op: 'snapshot' });
    const img = snap.content?.find((c) => c.type === 'image');
    ok('memex_see returns an image the agent can look at', img?.mimeType === 'image/png' && img.data.length > 1000, js(snap.meta ?? snap));

    // ── the page's roster ──
    await A.waitFor(`!!__lit.network().rosterOf(__lit.doc.id)`, { timeout: 60000, label: 'roster' });
    const mem = await user.call('memex_share', { op: 'members' });
    ok('memex_share members', Array.isArray(mem.members) && mem.members.some((m) => m.label === 'you'), js(mem));

    // ── a game ──
    await A.openPage('pong', { listed: true, timeout: 120000 });
    const g = await user.call('memex_game', { op: 'start' });
    ok('memex_game start', g.on === true, js(g));
    const p = await user.call('memex_game', { op: 'hold', keys: ['w'], ms: 600 });
    ok('memex_game plays (frames advance under held keys)', p.frames > 10, js(p));
    const gs = await user.call('memex_see', { op: 'snapshot', target: 'game' });
    ok('…and sees the game', gs.content?.some((c) => c.type === 'image' && c.data.length > 1000), js(gs.meta ?? gs));
    await user.call('memex_game', { op: 'stop' });

    // ── the agent as its own person ──
    const me2 = await self.call('memex_self', { op: 'become', name: 'claude', handle: 'claude-bot' });
    ok('memex_self become', me2.own === true && me2.handles?.includes('@claude-bot'), js(me2));
    await C.waitFor(`__lit.social().ready`, { timeout: 60000, label: 'agent social' });
    const add = await self.call('memex_people', { op: 'add', who: '@alice' });
    ok('acting as itself needs no prompt', add.ok === true, js(add));
    await A.waitFor(`__lit.social().toasts().some((t) => t.kind === 'request')`, { timeout: 30000, label: 'alice hears' });
    await A.eval(`__lit.social().actOn('request', 'accept')`, true);
    await A.waitFor(`__lit.social().friends().some((f) => f.label === '@claude-bot' && f.state === 'friend' && f.presence.st?.bot)`, { timeout: 30000, label: 'bot friend' });
    ok('the user’s friend list shows it as a bot', true);
    const refuse = await user.call('memex_self', { op: 'become', name: 'x' });
    ok("the user's own tab can't be turned into the agent", /user's person/.test(refuse.error ?? ''), js(refuse));
} catch (e) {
    ok('run', false, String(e).slice(0, 500));
    for (const [n, d] of [['A', A], ['C', C]]) {
        const s = await d.eval(`JSON.stringify({ doc: __lit.doc?.name(), status: __lit.status, agent: __lit.agent, toasts: __lit.social().toasts() })`, true).catch((e) => String(e));
        console.log(`  [${n}] ${String(s).slice(0, 800)}`);
        for (const err of (d.consoleErrors ?? []).slice(0, 6)) console.log(`  [${n} console] ${err}`);
    }
}

for (const r of results) console.log(r);
user.kill();
self.kill();
await net.stop();
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
