// node test/keycards.test.ts. The app's keycard engine
// (nina/keycards.lina) against its twins: tokens the Lina kit minted
// (host/seal/src/keycard_fixtures.txt, also checked by the Rust verifier)
// and the `tools/memex key` CLI. Covers scope containment, every widening
// refusal, receipts, the CLI round trip both ways, and revocation.
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

// The store reads localStorage; give it an in-memory one.
const mem = new Map<string, string>();
(globalThis as any).localStorage = {
    getItem: (k: string) => (mem.has(k) ? mem.get(k)! : null),
    setItem: (k: string, v: string) => void mem.set(k, v),
    removeItem: (k: string) => void mem.delete(k),
};

const K = await import('../src/keycards.gen.ts');

let fails = 0;
const ok = (name: string, cond: boolean, detail = '') => {
    console.log(`${cond ? 'ok  ' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) fails++;
};
const throwsWith = async (f: () => Promise<unknown> | unknown, needle: string) => {
    try {
        await f();
        return `did not throw (wanted ${needle})`;
    } catch (e) {
        const m = String((e as Error).message ?? e);
        return m.includes(needle) ? '' : m;
    }
};

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '..', '..', '..');
const SECRET = 'fixture-root-secret';
const NOW = 1765400000000;
const fx: Record<string, string> = {};
for (const line of readFileSync(join(root, 'host/seal/src/keycard_fixtures.txt'), 'utf8').split('\n')) {
    const m = /^([A-Z0-9]+)=(.*)$/.exec(line);
    if (m) fx[m[1]] = m[2];
}

// ── the Lina kit's tokens verify here, byte for byte ─────────────────
for (const name of ['FULL', 'GLOB', 'PAGE', 'SQL2', 'SQL1']) {
    let err = '';
    try {
        await K.kcVerify(fx[name], SECRET, [], NOW + 1);
    } catch (e) {
        err = String(e);
    }
    ok(`Lina-minted ${name} verifies in the app engine`, err === '', err);
}
{
    const k = K.kcParse(fx.PAGE);
    ok('payload round-trips to the same segment', k.chain.every((g: any, i: number) => K.kcB64url(K.kcPayload(g)) === k.segs[i]));
    ok('the chain is all → shelf glob → page', k.chain.map((g: any) => g.scope).join(' ') === 'all shelf:work/* page:work/q4/plan');
    ok('labels decode as UTF-8', k.chain[0].label === 'Trusted agent — full access', k.chain[0].label);
    ok('a wrong secret fails', (await throwsWith(() => K.kcVerify(fx.FULL, 'other', [], NOW), 'bad signature')) === '');
}

// ── scope containment: All ⊇ ShelfGlob ⊇ Shelf ⊇ Page ───────────────
ok('all ⊇ shelf glob', K.kcScopeWidens('all', 'shelf:work/*') === '');
ok('shelf glob ⊇ shelf', K.kcScopeWidens('shelf:work/*', 'shelf:work/q4') === '');
ok('shelf ⊇ page', K.kcScopeWidens('shelf:work/q4', 'page:work/q4/plan') === '');
ok('multi-select ⊇ subset', K.kcScopeWidens('shelf:cs101/*,agent-sandbox', 'shelf:cs101/hw1,agent-sandbox') === '');
ok('sqlite * ⊇ two tables ⊇ one', K.kcScopeWidens('sqlite:db:*', 'sqlite:db:a,b') === '' && K.kcScopeWidens('sqlite:db:a,b', 'sqlite:db:a') === '');
ok('shelf does not cover its glob', K.kcScopeWidens('shelf:work/q4', 'shelf:work/*') !== '');
ok('glob does not cover a sibling', K.kcScopeWidens('shelf:work/*', 'shelf:home') !== '');
ok('page does not cover its shelf', K.kcScopeWidens('page:work/q4/plan', 'shelf:work/q4') !== '');
ok('nothing narrower covers all', K.kcScopeWidens('shelf:work/*', 'all') !== '');
ok('two tables do not cover payroll', K.kcScopeWidens('sqlite:db:a,b', 'sqlite:db:a,payroll').includes('payroll'));

// ── widening is refused: scope, power, expiry, delegate, effects, cap ─
const full = await K.kcMint(SECRET, K.kcPreset('full'), NOW, 'n-full');
const work = await K.kcShrink(full, { ...K.kcAsk('Work', 'shelf:work/*', 'read,edit', '24h'), delegate: true }, NOW);
const page = await K.kcShrink(work, K.kcAsk('Plan', 'page:work/q4/plan', 'read', '2h'), NOW);
ok('narrowing all → glob → page verifies', (await K.kcVerify(page, SECRET, [], NOW)).scope === 'page:work/q4/plan');
ok('scope widening refused', (await throwsWith(() => K.kcShrink(work, K.kcAsk('x', 'shelf:home', 'read', '2h'), NOW), 'scope widens')) === '');
ok('power widening refused', (await throwsWith(() => K.kcShrink(work, K.kcAsk('x', 'shelf:work/q4', 'read,append', '2h'), NOW), 'power widens: append')) === '');
ok('expiry widening refused', (await throwsWith(() => K.kcShrink(work, K.kcAsk('x', 'shelf:work/q4', 'read', '7d'), NOW), 'expiry widens')) === '');
ok('delegate=false forbids children', (await throwsWith(() => K.kcShrink(page, K.kcAsk('x', 'page:work/q4/plan', 'read', '2h'), NOW), 're-sharing is off')) === '');
ok('effects widening refused', (await throwsWith(() => K.kcShrink(work, { ...K.kcAsk('x', 'shelf:work/q4', 'read', '2h'), fx: 'net' }, NOW), 'effects widen: +net')) === '');
const lab = await K.kcMint(SECRET, { ...K.kcAsk('Lab', 'shelf:lab', 'read', '7d'), delegate: true, fx: 'inference', budget: 200 }, NOW, 'n-lab');
ok('inference cap widening refused', (await throwsWith(() => K.kcShrink(lab, { ...K.kcAsk('x', 'shelf:lab', 'read', '24h'), fx: 'inference', budget: 1000 }, NOW), 'inference cap widens')) === '');
const cheap = await K.kcShrink(lab, { ...K.kcAsk('x', 'shelf:lab', 'read', '24h'), fx: 'inference', budget: 50 }, NOW);
ok('a lower inference cap passes', K.kcAtoms(await K.kcVerify(cheap, SECRET, [], NOW)).includes('+Inference($0.50)'));
ok('a sqlite key can carry edit for its tables', (await K.kcVerify(await K.kcMint(SECRET, K.kcAsk('x', 'sqlite:db:a', 'edit', '2h'), NOW, 'n'), SECRET, [], NOW)).scope === 'sqlite:db:a');

// A holder who appends a wider block by hand (they have the tag) still fails.
{
    const k = K.kcParse(page);
    const evil = { ...K.kcAsk('evil', 'all', 'read,append,edit', 'never'), id: 'k_evil', parent: k.chain[2].id, delegate: true, iat: NOW };
    const seg = K.kcB64url(K.kcPayload(evil));
    const forged = ['vcap_1', ...k.segs, seg, await K.kcBlockTag(k.tag, seg)].join('.');
    ok('a hand-appended wider block fails verify', (await throwsWith(() => K.kcVerify(forged, SECRET, [], NOW), 'widens its parent')) === '');
}

// ── receipts and atoms ───────────────────────────────────────────────
const g = await K.kcVerify(full, SECRET, [], NOW);
ok(
    'full-access receipt',
    K.kcReceipt(g) ===
        'Holder can read & append & edit in everything on your account (every shelf, page and mounted database), with pure checks only (zero spend, zero network), valid for 1 month. May shrink it and pass on a narrower key.',
    K.kcReceipt(g),
);
ok('full-access atoms', K.kcAtoms(g).join(' ') === 'All Read Append Edit Delegate Expires(1mo) Fx({})', K.kcAtoms(g).join(' '));
const drop = { ...K.kcPreset('dropbox') };
ok('dropbox receipt says write-only', K.kcReceipt(drop).startsWith("Holder can append drop-ins (without seeing others' entries) in shelf cs101-submissions"), K.kcReceipt(drop));
ok(
    'inference + guard receipt',
    K.kcReceipt({ ...K.kcAsk('x', 'shelf:a,b', 'read', 'never'), fx: 'net,inference', budget: 200, guard: 'fn guard(req: Req) -> bool { true }' }) ===
        'Holder can read in shelves a, b, with outbound network + LLM inference up to $2.00, valid until revoked. Cannot re-share. Every request must also pass a custom Lina guard (needs {}).',
);
ok('guard lint flags effects', K.kcGuardLint('fn guard(req: Req) -> bool { fs::exists(req.path) }').some((m: string) => m.includes('fs::')));
ok('guard lint passes a pure guard', K.kcGuardLint('fn guard(req: Req) -> bool { req.path.starts_with("a/") }').length === 0);

// ── revocation ───────────────────────────────────────────────────────
{
    const k = K.kcParse(fx.PAGE);
    ok('revoking the middle block kills the leaf', (await throwsWith(() => K.kcVerify(fx.PAGE, SECRET, [k.chain[1].id], NOW), 'revoked')) === '');
    ok('the root stays live', (await K.kcVerify(fx.FULL, SECRET, [k.chain[1].id], NOW)).scope === 'all');
    ok('expiry ends the leaf first', (await throwsWith(() => K.kcVerify(fx.PAGE, SECRET, [], k.chain[2].exp), 'expired')) === '');
}
{
    mem.clear();
    const secret = K.kcRootSecret();
    ok('a root secret is made once per profile', secret.length === 64 && K.kcRootSecret() === secret);
    const a = await K.kcMint(secret, { ...K.kcAsk('Course cs101', 'shelf:cs101/*', 'append', '1mo'), delegate: true }, NOW, K.kcFreshNonce());
    const ga = K.kcEffective(K.kcParse(a));
    K.kcRemember(ga);
    const b = await K.kcShrink(a, K.kcAsk('HW1', 'shelf:cs101/hw1', 'append', '24h'), NOW);
    K.kcRemember(K.kcEffective(K.kcParse(b)));
    K.kcRemember(K.kcEffective(K.kcParse(await K.kcMint(secret, K.kcAsk('Friends', 'shelf:weekend-trips', 'read', '1mo'), NOW, K.kcFreshNonce()))));
    ok('the list holds three keys, newest first', K.kcList().length === 3 && K.kcList()[0].g.label === 'Friends');
    const hit = K.kcRevoke([ga.id]);
    ok('revoking a parent marks its child too', hit.length === 2, JSON.stringify(hit));
    ok('the shrunk key no longer verifies', (await throwsWith(() => K.kcVerify(b, secret, K.kcRevokedIds(), NOW), 'revoked')) === '');
    const bulk = K.kcRevokeMatching('shelf:weekend*');
    ok('bulk revoke by scope glob', bulk.length === 1 && K.kcList().every((r: any) => r.revoked));
}

// ── CLI round trip, both directions ──────────────────────────────────
{
    const lina = join(root, 'tools/lina');
    const dir = mkdtempSync(join(tmpdir(), 'kc-cli-'));
    const cli = (...args: string[]) =>
        spawnSync('sh', [join(root, 'tools/memex-key/run.sh'), lina, ...args], { cwd: root, env: { ...process.env, MEMEX_KEYCARDS_DIR: dir }, encoding: 'utf8' });
    const minted = cli('mint', '--scope', 'shelf:cs101/*,agent-sandbox', '--power', 'read,edit', '--expires', '7d', '--delegate', '--json');
    ok('CLI mint exits 0', minted.status === 0, minted.stderr);
    const out = JSON.parse(minted.stdout.trim().split('\n').pop() || '{}');
    const token: string = out.token ?? '';
    const cliSecret = readFileSync(join(dir, 'root.key'), 'utf8').trim();
    const appG = await K.kcVerify(token, cliSecret, [], Date.now());
    ok('a CLI-minted key verifies in the app engine', appG.scope === 'shelf:cs101/*,agent-sandbox');
    ok('the CLI and the app print the same receipt', out.key?.receipt === K.kcReceipt(appG), `${out.key?.receipt}\n${K.kcReceipt(appG)}`);
    ok('the CLI and the app give the same atoms', JSON.stringify(out.key?.atoms) === JSON.stringify(K.kcAtoms(appG)));
    const child = await K.kcShrink(token, K.kcAsk('HW1 only', 'shelf:cs101/hw1', 'read', '24h'), Date.now());
    const back = cli('inspect', child, '--json');
    const ins = JSON.parse(back.stdout.trim().split('\n').pop() || '{}');
    ok('an app-shrunk key inspects as live in the CLI', back.status === 0 && ins.status === 'live', back.stdout + back.stderr);
    ok('the CLI sees the two-block chain', ins.chain?.length === 2 && ins.key?.scope === 'shelf:cs101/hw1');
    const widen = cli('shrink', child, '--scope', 'shelf:cs101/*');
    ok('the CLI refuses to widen an app key, exit 1', widen.status === 1 && widen.stderr.includes('wider'), widen.stderr);
    rmSync(dir, { recursive: true, force: true });
    void execFileSync;
}

if (fails) {
    console.log(`${fails} failed`);
    process.exit(1);
}
console.log('all keycard tests passed');
