// Focused thin-binary invite proof: a real keeper, one owner thin, and one
// foreign-agent thin. The owner mints a one-use write link, the agent reads
// exactly the pasteable bootstrap, joins as its own person, inserts its first
// card, and then splices that card again. The splice is the regression this
// file exists for: a first write once synced while every later write was
// denied by the keeper.
//
//   node e2e/invite_thin_try.js
//
// Needs host/target/debug/literate-keeper and literate-thin. The *_BIN env
// overrides are for cross-worktree reproduction only; the checked-in path is
// this checkout's own build. r[verify invite.agent.accept]
// r[verify invite.agent.capability]
import { spawn } from 'node:child_process';
import { mkdtempSync, writeFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { freePort } from './serve.js';
import { startRelay, startKeeper } from './relay.js';
import { bridgeHeaders } from '../../../tools/bridge-auth.mjs';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
const root = join(web, '../..');
const thinBin = process.env.LIT_THIN_BIN || join(root, 'host/target/debug/literate-thin');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const scratch = mkdtempSync(join(tmpdir(), 'invite-thin-'));
const procs = [];
const results = [];

const ok = (name, cond, detail = '') => {
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    console.log(results.at(-1));
};
async function until(fn, ms, label) {
    const t0 = Date.now();
    for (;;) {
        const v = await Promise.resolve().then(fn).catch(() => null);
        if (v) return v;
        if (Date.now() - t0 > ms) throw new Error(`timed out after ${ms} ms: ${label}`);
        await sleep(250);
    }
}

if (!existsSync(thinBin)) {
    console.error(`no literate-thin at ${thinBin}; build it with cd host && cargo build -p literate-thin`);
    process.exit(2);
}

async function startThin(name, extraArgs = []) {
    const port = await freePort();
    const state = join(scratch, `${name}.json`);
    const args = [...extraArgs, '--state', state, '--port', String(port), '--name', name];
    const proc = spawn(thinBin, args, { stdio: ['ignore', 'pipe', 'pipe'] });
    proc.out = '';
    proc.stdout.on('data', (d) => (proc.out += d));
    proc.stderr.on('data', (d) => (proc.out += d));
    procs.push(proc);
    const issue = async (op, args = {}) => {
        const r = await fetch(`http://127.0.0.1:${port}/agent/issue`, {
            method: 'POST',
            headers: bridgeHeaders(port),
            body: JSON.stringify({ op, args }),
            signal: AbortSignal.timeout(60000),
        });
        return r.json();
    };
    const call = async (op, args = {}) => {
        const v = await issue(op, args);
        if (!v.ok) throw new Error(`${name} ${op}: ${v.error || JSON.stringify(v)}`);
        return v.result;
    };
    return { name, port, proc, issue, call };
}

const relay = await startRelay();
const keeper = await startKeeper(relay.url);
console.log(`[invite-thin] relay ${relay.url} · keeper ${keeper.id.slice(0, 12)}`);
let owner;
let agent;

try {
    owner = await startThin('owner-thin', ['--host', keeper.id, '--relay', relay.url, '--ticket', keeper.ticket]);
    await until(() => owner.proc.out.includes('link: up'), 60000, 'owner thin links');
    const become = await owner.call('become', { name: 'owner-thin' });
    ok('the owner thin becomes its own person', /^[0-9a-f]{64}$/.test(become.person ?? ''), JSON.stringify(become));

    const pageName = `invite-write-${Date.now().toString(36)}`;
    const created = await owner.call('create', { name: pageName });
    const roster = created.roster;
    ok('the owner creates a rostered page', /^[0-9a-f]{64}$/.test(roster ?? ''), JSON.stringify(created));
    const seed = await owner.call('insert', { page: roster, kind: 'prose', text: 'Owner seed card.' });
    ok('the owner seed write syncs', seed.ok === true && seed.synced === true, JSON.stringify(seed));

    const expires = Date.now() + 10 * 60_000;
    const grant = await owner.call('yield', { page: roster, role: 'write', uses: 1, exp: expires });
    ok('the owner mints a one-use write invite', grant.ok === true && grant.link !== grant.ticket && grant.ticket.startsWith('link.'), JSON.stringify(grant).slice(0, 400));
    const machine = {
        v: 1,
        kind: 'nina-agent-invite',
        page: { name: pageName, roster, role: 'write' },
        host: { id: keeper.id, relay: relay.url, ticket: keeper.ticket },
        link: { id: grant.link, ticket: grant.ticket, url: '', uses: 1, expires },
        first: 'join the page, read it, introduce yourself in one card, then collaborate',
    };
    const paste = `You are invited to collaborate on the Nina page "${pageName}".\n\n` +
        'This invitation grants write access to this page only. It can be redeemed once and expires soon.\n\n' +
        `\`\`\`nina-agent-invite\n${JSON.stringify(machine, null, 2)}\n\`\`\`\n`;
    const inviteFile = join(scratch, 'nina-invite.txt');
    writeFileSync(inviteFile, paste);

    agent = await startThin('agent-thin', ['--invite', inviteFile]);
    await until(() => agent.proc.out.includes('link: up'), 60000, 'agent thin links');
    await until(async () => {
        const pages = await agent.issue('pages');
        return pages.result?.pages?.some((p) => p.roster === roster && p.held);
    }, 90000, 'agent redeems the invite and holds the page');
    const me = await agent.call('self', { op: 'status' });
    ok('the invited thin joins as its own person', /^[0-9a-f]{64}$/.test(me.person ?? '') && me.person !== become.person, JSON.stringify(me));

    const intro = 'Agent introduction: first write.';
    const ins = await agent.call('insert', { page: roster, kind: 'prose', text: intro });
    ok('the invited thin first insert syncs', ins.ok === true && ins.synced === true, JSON.stringify(ins));

    // Production's browser owner prunes a one-use link as soon as the
    // redeem makes it dead. That removal is an ordinary RemoveLink and
    // rotates the page key forward without the link. Do the same here:
    // the redeemer must be inside the new epoch, so its next write is
    // not a stale-epoch write. This is the race the first insert could
    // win while every later splice lost.
    const view = await owner.call('grants', { page: roster });
    ok('the spent invite still shows the agent as a write member',
        view.members?.some((m) => m.member === `p:${me.person}` && String(m.role).toLowerCase() === 'write'), JSON.stringify(view).slice(0, 500));
    const pruned = await owner.call('revoke', { page: roster, link: grant.link });
    ok('the owner prunes the spent link and rotates the page key', pruned.ok === true && pruned.revoked === true, JSON.stringify(pruned));

    const addition = ' Subsequent splice: the agent can keep collaborating.';
    const sp = await agent.call('splice', { page: roster, card: ins.id, pos: 'end', len: 0, text: addition });
    ok('the invited thin subsequent splice syncs', sp.ok === true && sp.synced === true, JSON.stringify(sp));
    const sp2 = await agent.call('splice', { page: roster, card: ins.id, pos: 'end', len: 0, text: ' Second splice still syncs.' });
    ok('the invited thin second subsequent splice syncs', sp2.ok === true && sp2.synced === true, JSON.stringify(sp2));

    await until(async () => {
        const ex = await owner.call('export', { page: roster });
        return ex.cards?.some((c) => (c.text ?? '').includes('Second splice still syncs'));
    }, 60000, 'owner receives the invited thin writes');
    ok('the owner receives the first insert and subsequent splices', true);
} catch (e) {
    ok('thin invite write suite ran to the end', false, e?.stack ?? String(e));
    for (const p of procs) console.log(`[thin:${p.pid}] ${p.out?.slice(-3000) ?? ''}`);
    console.log('[keeper] ' + keeper.log().slice(-3000));
} finally {
    for (const p of procs) p.kill('SIGKILL');
    keeper.stop();
    relay.stop();
    rmSync(scratch, { recursive: true, force: true });
}

const failed = results.filter((r) => r.startsWith('FAIL'));
console.log(`\n${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);
