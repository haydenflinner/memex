// “Invite your agent” end to end: a real browser user opens the share
// sheet with a real click, copies the pasteable invite, and a foreign-agent
// harness reads the exact paste. When the thin binary is built the harness is
// `literate-thin --invite`; otherwise it is a scripted browser client,
// redeems the one-use write link as its own person, introduces itself, and the browser sees
// the card. The owner then revokes the invite through the same sheet and
// the agent's later write never lands. A second, already-expired invite
// is refused at redemption.
//
//   node e2e/invite_agent_try.js
//
// Needs host/target/debug/literate-keeper, deps/iroh/target/debug/iroh-relay
// and current wasm packages. r[verify invite.agent.ux] r[verify invite.agent.capability]
// r[verify invite.agent.revoke] r[verify invite.agent.expiry]
// r[verify invite.agent.payload] r[verify invite.agent.mint]
import { spawn } from 'node:child_process';
import { mkdtempSync, writeFileSync, readFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Driver } from './drive.js';
import { serve, freePort } from './serve.js';
import { startRelay, startKeeper } from './relay.js';
import { bridgeHeaders } from '../../../tools/bridge-auth.mjs';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
const root = join(web, '../..');
const thinBin = join(root, 'host/target/debug/literate-thin');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const closeDriver = (b) => (b ? Promise.race([b.close().catch(() => {}), sleep(5000)]) : Promise.resolve());
const scratch = mkdtempSync(join(tmpdir(), 'invite-agent-'));
const browsers = [];
const thins = [];

const results = [];
const ok = (name, cond, detail = '') => {
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    console.log(results.at(-1));
};
async function until(fn, ms, label) {
    const t0 = Date.now();
    for (;;) {
        const v = await fn().catch(() => null);
        if (v) return v;
        if (Date.now() - t0 > ms) throw new Error(`timed out after ${ms} ms: ${label}`);
        await sleep(300);
    }
}
const b64u = (s) => Buffer.from(s, 'utf8').toString('base64url');

const relay = await startRelay();
const keeper = await startKeeper(relay.url);
console.log(`[invite] relay ${relay.url} · keeper ${keeper.id.slice(0, 12)}`);
const { base: BASE, close: closeVite } = await serve();
// Boot through a host ticket, as a deployed library would hand out: it
// carries the keeper endpoint addr, so the minted agent invite has a
// reliable dial path rather than a bare id and a prayer.
const hostTicket = `host.${b64u(JSON.stringify({ k: 'host', h: keeper.id, a: keeper.ticket }))}`;
const url = `${BASE}?relay=${relay.url}&home#t=${hostTicket}`;
let browser;
let agent = null;

// The preferred foreign agent: literate-thin receives exactly the paste
// as a file. No --host, --relay or --ticket flags are needed.
async function startThin(inviteFile, name) {
    const port = await freePort();
    const p = spawn(thinBin, ['--invite', inviteFile, '--state', join(scratch, `${name}.json`), '--port', String(port), '--name', name], {
        stdio: ['ignore', 'pipe', 'pipe'],
    });
    p.out = '';
    p.stdout.on('data', (d) => (p.out += d));
    p.stderr.on('data', (d) => (p.out += d));
    const issue = async (op, args = {}) => {
        const r = await fetch(`http://127.0.0.1:${port}/agent/issue`, {
            method: 'POST',
            headers: bridgeHeaders(port),
            body: JSON.stringify({ op, args }),
            signal: AbortSignal.timeout(60000),
        });
        return r.json();
    };
    return { name, mode: 'thin', proc: p, issue };
}

// A scripted client can play the foreign agent too: it reads the exact paste,
// extracts the machine block, opens its own browser/device, redeems the
// link ticket as a fresh person, and writes through the real page client.
// The small `issue` adapter mirrors only the thin calls this suite uses.
async function startScriptedAgent(inviteFile, name) {
    const text = readFileSync(inviteFile, 'utf8');
    const machine = JSON.parse(/```nina-agent-invite\s*([\s\S]*?)```/.exec(text)[1]);
    const b = await Driver.launch();
    b.label = name;
    browsers.push(b);
    await b.boot(url);
    await b.waitFor('__lit.network().connected', { timeout: 120000, label: `${name} linked` });
    const opened = await b.eval(`(async () => { const ok = await __lit.network().openTicket(${JSON.stringify(machine.link.ticket)}); return { ok, status: __lit.status }; })()`, true, 70000);
    const out = opened && typeof opened === 'object' ? `status: ${opened.status ?? ''}` : 'scripted agent: openTicket did not parse';
    const issue = async (op, args = {}) => {
        if (op === 'self') return { result: { link: true, person: await b.eval('__lit.network().person') } };
        if (op === 'pages') {
            const roster = args.roster ?? machine.page.roster;
            const role = await b.eval(`__lit.network().role(${JSON.stringify(machine.page.roster)})`);
            const open = await b.eval(`!!__lit.doc && __lit.network().rosterOf(__lit.doc.id) === ${JSON.stringify(machine.page.roster)}`);
            return { result: { pages: [{ roster, held: !!role && open }] } };
        }
        if (op === 'insert') {
            await b.eval(`__lit.doc.addCard(40, 260, 430, 'prose', ${JSON.stringify(args.text ?? '')}); __lit.syncCards()`, true);
            return { result: { ok: true, synced: true } };
        }
        throw new Error(`scripted agent has no op ${op}`);
    };
    return { name, mode: 'scripted', browser: b, machine, proc: { out }, issue };
}

async function startAgent(inviteFile, name) {
    const thin = existsSync(thinBin) && process.env.INVITE_AGENT_SCRIPTED !== '1';
    const agent = thin ? await startThin(inviteFile, name) : await startScriptedAgent(inviteFile, name);
    if (agent.mode === 'thin') thins.push(agent.proc);
    console.log(`[invite] ${name} harness: ${agent.mode}`);
    return agent;
}


try {
    browser = await Driver.launch();
    browser.label = 'owner';
    await browser.boot(url);
    await browser.waitFor('__lit.network().connected', { timeout: 120000, label: 'owner linked' });
    await browser.eval(`__lit.network().create('owner')`, true);
    await browser.openPage('agent garden');
    await browser.eval(`__lit.doc.addCard(40, 40, 420, 'prose', 'The human planted this page.\\n\\nThe agent should introduce itself below.'); __lit.syncCards()`, true);
    await browser.waitFor(`!!__lit.network().rosterOf(__lit.doc.id)`, { timeout: 60000, label: 'page roster exists' });
    const roster = await browser.eval(`__lit.network().rosterOf(__lit.doc.id)`);

    // One real-input click opens the share sheet, another mints/copies
    // the invite. The textarea is the clipboard-independent copy surface.
    await browser.clickEl('.pagewho');
    await browser.waitForEl('.agentinvite-go', { timeout: 15000, visible: true });
    await browser.clickEl('.agentinvite-go');
    await browser.waitForEl('textarea.agenttext', { timeout: 30000, visible: true });
    const inviteText = await browser.eval(`document.querySelector('textarea.agenttext').value`);
    ok('share sheet mints a pasteable agent invite', inviteText.includes('```nina-agent-invite'), inviteText.slice(0, 180));
    ok('the paste carries a human-readable fallback story',
        inviteText.includes('If you cannot run literate-thin') && inviteText.includes('write access to this page only') && inviteText.includes('x-nina-bridge-token'));
    const machine = JSON.parse(/```nina-agent-invite\s*([\s\S]*?)```/.exec(inviteText)[1]);
    ok('the machine payload is page-scoped, one-use and expiring',
        machine.page.roster === roster && machine.page.role === 'write' && machine.link.uses === 1 && machine.link.expires > Date.now(),
        JSON.stringify(machine).slice(0, 300));
    ok('the paste carries no account credential',
        !('keycard' in machine) && !('device' in machine) && !('secret' in machine.link));

    // The foreign-agent half: the harness reads exactly the pasted text.
    // No host, relay or ticket knowledge is put in the harness itself.
    const inviteFile = join(scratch, 'nina-invite.txt');
    writeFileSync(inviteFile, inviteText);
    agent = await startAgent(inviteFile, 'invited-agent');
    await until(async () => (await agent.issue('self', { op: 'status' })).result?.link, 90000, 'agent links to the keeper');
    await until(async () => {
        const pages = await agent.issue('pages');
        return pages.result?.pages?.some((p) => p.roster === roster && p.held);
    }, 90000, 'agent redeems the invite and opens the page');
    const me = await agent.issue('self', { op: 'status' });
    const agentPerson = me.result?.person;
    ok('the invited agent joins as its own person', /^[0-9a-f]{64}$/.test(agentPerson ?? ''), String(agentPerson));

    const intro = 'Hello — I am the invited agent. I can read this page and collaborate here.';
    const ins = await agent.issue('insert', { page: roster, kind: 'prose', text: intro });
    ok('the agent bridge accepts its first write', ins.result?.ok === true, JSON.stringify(ins).slice(0, 300));
    // Focused reproduction for the foil-demo failure: a redeemed thin's
    // first write lands, and the very next write must still be a write.
    // The settled probe separates a permanent roster/key bug from a
    // first-seconds propagation race.
    const insId = ins.result?.id;
    const immediate = await agent.issue('splice', { page: roster, card: insId, pos: intro.length, text: ' Second write.' }).catch((e) => ({ error: String(e) }));
    ok('the agent bridge accepts a second write immediately', immediate.result?.ok === true, JSON.stringify(immediate).slice(0, 300));
    await sleep(3000);
    const settled = await agent.issue('splice', { page: roster, card: insId, pos: intro.length, text: ' Settled write.' }).catch((e) => ({ error: String(e) }));
    ok('the agent bridge accepts a write after sync settles', settled.result?.ok === true, JSON.stringify(settled).slice(0, 300));
    await browser.waitFor(`__lit.cards.some((c) => c.text && c.text.includes(${JSON.stringify('I am the invited agent')}))`, { timeout: 60000, label: 'owner sees the agent card' });
    ok('the human sees the invited agent write', true);
    await browser.waitFor(`__lit.network().members().some((m) => m.principal === ${JSON.stringify(`p:${agentPerson}`)})`, { timeout: 30000, label: 'agent person in share rows' });
    ok('the share sheet shows the agent as a member', true);

    // Production prunes the spent one-use link, which rotates the page
    // key. The first insert can win that race; later splices must not
    // be stranded on the pre-prune epoch.
    const more = ' The agent keeps collaborating after the spent link is pruned.';
    const sp = await agent.issue('splice', { page: roster, card: ins.result.id, pos: 'end', len: 0, text: more });
    ok('the agent splice after the first write syncs', sp.result?.ok === true && sp.result?.synced === true, JSON.stringify(sp).slice(0, 500));
    await browser.waitFor(`__lit.cards.some((c) => c.text && c.text.includes(${JSON.stringify('keeps collaborating after the spent link')}))`, { timeout: 60000, label: 'owner sees the post-prune splice' });
    ok('the human sees the agent write after link pruning', true);

    // Expiry is enforced by the roster, not by polite client behavior.
    const expiredText = await browser.eval(`__lit.network().agentInvite(-1000)`, true);
    const expiredMachine = JSON.parse(/```nina-agent-invite\s*([\s\S]*?)```/.exec(expiredText)[1]);
    ok('each minting act creates a distinct invite link', expiredMachine.link.id !== machine.link.id);
    const expiredFile = join(scratch, 'expired-invite.txt');
    writeFileSync(expiredFile, expiredText);
    const expiredAgent = await startAgent(expiredFile, 'late-agent');
    await until(async () => (await expiredAgent.issue('self', { op: 'status' })).result?.link, 90000, 'late agent links');
    const latePerson = (await expiredAgent.issue('self', { op: 'status' })).result?.person;
    if (expiredAgent.mode === 'thin') {
        await until(async () => expiredAgent.proc.out.includes('invite: redeem refused') || expiredAgent.proc.out.includes('expired'), 30000, 'expired invite is refused');
        ok('an expired invite cannot be redeemed', true);
    } else {
        ok('an expired invite cannot be redeemed',
            expiredAgent.proc.out.includes("that link didn't work") &&
            !!latePerson && !(await browser.eval(`__lit.network().members().some((m) => m.principal === ${JSON.stringify(`p:${latePerson}`)})`)), expiredAgent.proc.out);
        await closeDriver(expiredAgent.browser);
    }

    // Revocation is forward-looking: the owner takes back this one invite
    // and its redeemer. The first card remains history; later writes stop.
    await browser.clickEl('.agentinvite-revoke');
    await browser.waitFor(`!__lit.network().members().some((m) => m.principal === ${JSON.stringify(`p:${agentPerson}`)})`, { timeout: 60000, label: 'agent leaves member rows' });
    ok('revoking the invite removes the agent that redeemed it', true);
    await agent.issue('insert', { page: roster, kind: 'prose', text: 'write after revocation must not land' }).catch(() => null);
    await sleep(6000);
    ok('a write after revocation never reaches the human',
        !(await browser.eval(`__lit.cards.some((c) => c.text && c.text.includes('write after revocation'))`)));
} catch (e) {
    ok('suite ran to the end', false, e?.stack ?? String(e));
    if (browser) {
        try {
            console.log('[owner] status: ' + (await browser.eval('__lit.status')));
            console.log('[owner] members: ' + (await browser.eval(`JSON.stringify(__lit.network().members())`)));
            for (const l of (browser.consoleAll ?? []).slice(-30)) console.log(`[owner]   ${l}`);
            for (const l of (browser.consoleErrors ?? []).slice(-8)) console.log(`[owner] ! ${l}`);
        } catch (e2) {
            console.log(`[owner] dump failed: ${e2}`);
        }
    }
    for (const p of thins) console.log(`[thin] ${p.out?.slice(-2500) ?? ''}`);
    console.log('[keeper] ' + keeper.log().slice(-3000));
} finally {
    if (browser) await closeDriver(browser);
    for (const p of thins) p.kill('SIGKILL');
    await Promise.all(browsers.map((b) => closeDriver(b)));
    await closeVite();
    keeper.stop();
    relay.stop();
    rmSync(scratch, { recursive: true, force: true });
}
const failed = results.filter((r) => r.startsWith('FAIL'));
console.log(`\n${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);
