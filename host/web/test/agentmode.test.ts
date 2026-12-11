// node test/agentmode.test.ts. 🧾/agent-mode on the browser body:
// - the drift check: `optable.json` names every op `agentOpDispatch`
//   serves, and every shared/browser op it names is dispatched
// - `help` itself: list, one entry, closest-op hints, unknown-op errors
// - `compactResult`: head rows, caps and `more` cursors, dropped page
//   source, cut texts — and `mode:"full"` passing through.
// The thin twin of the drift check lives in host/thin/src/ops.rs tests.
//
// agenthelp.ts embeds the table through a vite `?raw` import, so it
// loads through a vite SSR server (the bundlelinks.test.ts pattern);
// agentmode.ts is wasm-free and imports plainly.
// r[verify app.agent-help]
// r[verify app.agent-mode]
// r[verify app.agent-op-unknown]
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createServer } from 'vite';
import { agentMode, compactResult } from '../src/app/agentmode.ts';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
let fails = 0;
const ok = (name: string, cond: boolean, detail = '') => {
    console.log(`${cond ? 'ok  ' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) fails++;
};

const OPTABLE = JSON.parse(readFileSync(join(web, '../optable.json'), 'utf8'));
// 🧾/op-levels: a removed op is a tombstone — help reports the level
// it died at; dispatch must never serve it. It stays out of the sets.
const liveOps = OPTABLE.ops.filter((o) => o.removed === undefined);
const tableNames = new Set<string>();
for (const o of liveOps) {
    tableNames.add(o.op);
    for (const al of o.also ?? []) tableNames.add(al);
}
const namesFor = (bodies: string[]) =>
    new Set(liveOps.filter((o) => bodies.includes(o.bodies)).flatMap((o) => [o.op, ...(o.also ?? [])]));

// ── the table itself ──────────────────────────────────────────────
ok('every op carries the help fields', liveOps.every((o) => o.op && o.what && o.args !== undefined && o.returns && o.eg && o.bodies));
ok('bodies is both|thin|browser', OPTABLE.ops.every((o) => ['both', 'thin', 'browser'].includes(o.bodies)));

// ── op levels (🧾/op-levels) ──────────────────────────────────────
ok('table carries a level', Number.isInteger(OPTABLE.level));
ok('every op carries a level stamp', OPTABLE.ops.every((o) => Number.isInteger(o.level)));
ok('stamps stay inside the table level', OPTABLE.ops.every((o) =>
    o.level >= 0 && o.level <= OPTABLE.level &&
    [o.deprecated, o.removed].every((v) => v === undefined || (v > o.level && v <= OPTABLE.level))));

// ── the drift check, browser side ─────────────────────────────────
// Top-level dispatch branches sit at 4-space (`if (op === ...)`) or
// 8-space (`case '...':`) indent inside agentOpDispatch; nested sub-op
// branches are deeper.
const src = readFileSync(join(web, 'src/app/agentops.gen.ts'), 'utf8');
const disp = src.slice(src.indexOf('async function agentOpDispatch'), src.indexOf('function agentResource'));
const topIfOps = [...disp.matchAll(/^ {4}if \((op === '[^)]+)\)/gm)]
    .flatMap((m) => [...m[1].matchAll(/op === '([a-z_]+)'/g)].map((x) => x[1]));
const cases = new Set([
    ...[...disp.matchAll(/^ {8}case '([a-z_]+)':/gm)].map((m) => m[1]),
    ...[...disp.matchAll(/a\.op === '([a-z_]+)'/g)].map((m) => m[1]),
    ...topIfOps,
]);
const notInTable = [...cases].filter((c) => !tableNames.has(c));
ok('every dispatched op is in the table', notInTable.length === 0, notInTable.join(','));
const shared = namesFor(['both', 'browser']);
const notDispatched = [...shared].filter((n) => !cases.has(n));
ok('every shared/browser op is dispatched', notDispatched.length === 0, notDispatched.join(','));
const leaked = [...namesFor(['thin'])].filter((n) => cases.has(n));
ok('thin-only names stay undispatched here', leaked.length === 0, leaked.join(','));

// ── compactResult ─────────────────────────────────────────────────
const card = (i: number) => ({ index: i, id: `${'abcd1234deadbeef'.slice(0, 8)}${i}ffffffffffffffffffffffffffffffff`.slice(0, 36), kind: 'md', text: `## card ${i}\n\nstatus: open` });
const pageResult = (n: number) => ({ page: 'square', cards: Array.from({ length: n }, (_, i) => card(i)), own: 'source text', ink: [1], filtered: { matched: n, of: n } });

const plain = pageResult(50);
ok('no marker, no compact', compactResult('readpage', plain, {}) === plain);

const agent = { __by: 'georgie' };
const r50 = compactResult('readpage', pageResult(50), agent) as {
    cards: { id: string; head: string; status: string; text?: string }[];
    more?: string;
    own?: string;
    filtered?: { matched: number };
};
ok('cards become head rows', r50.cards.length === 40 && typeof r50.cards[0].head === 'string' && r50.cards[0].id.length === 8, JSON.stringify(r50.cards[0]));
ok('head rows carry status', r50.cards[0].status === 'open', r50.cards[0].status);
ok('card text drops', !('text' in r50.cards[0]));
ok('page source drops', r50.own === undefined && !('ink' in r50));
ok('more names the after cursor', r50.more?.includes('more cards') && r50.more.includes(`after:"${r50.cards[39].id}"`), r50.more);
ok('filtered counts survive', r50.filtered?.matched === 50);

const full = compactResult('readpage', pageResult(50), { mode: 'full', __by: 'georgie' }) as { cards: unknown[]; own?: string };
ok('mode:"full" returns everything', full.cards.length === 50 && full.own === 'source text' && 'text' in (full.cards[0] as object));

const lim = compactResult('readpage', pageResult(50), { ...agent, limit: 5 }) as { cards: unknown[]; more?: string };
ok('limit caps the rows', lim.cards.length === 5 && lim.more?.includes('45 more cards'), lim.more);

const inbox = compactResult('inbox', { posts: Array.from({ length: 50 }, (_, i) => ({ at: 1000 + i, text: 'n' })) }, { ...agent, limit: 10 }) as { posts: unknown[]; more?: string };
ok('inbox more names since', inbox.posts.length === 10 && inbox.more?.includes('since:1009'), inbox.more);

const longText = compactResult('note', { ok: true, text: 'x'.repeat(5000) }, agent) as { text: string };
ok('long texts cut with a marker', longText.text.length < 4500 && longText.text.includes('[+') && longText.text.includes('mode:"full"'), longText.text.slice(-60));

const see = compactResult('see', { __image: { data: 'a'.repeat(9000) }, w: 10 }, agent) as { __image: { data: string } };
ok('FULL_OPS pass through', see.__image.data.length === 9000);

ok('agentMode: __by', agentMode({ __by: 'x' }));
ok('agentMode: mode agent', agentMode({ mode: 'agent' }));
ok('agentMode: mode full wins', !agentMode({ mode: 'full', __by: 'x' }));
ok('agentMode: plain call stays full', !agentMode({}));

// ── help, over vite SSR (?raw resolves there) ─────────────────────
const server = await createServer({
    root: web,
    logLevel: 'silent',
    appType: 'custom',
    server: { middlewareMode: true, hmr: false, watch: null },
    optimizeDeps: { noDiscovery: true, include: [] },
});
try {
    const { agentHelp, closestOps, levelGate, unknownOpError } = await server.ssrLoadModule('/src/app/agenthelp.ts');

    const list = agentHelp({}) as { ops: { op: string; args: string; returns: string; eg: object }[]; agentMode?: string; hint?: string };
    ok('help lists every live op', list.ops.length === liveOps.length, `${list.ops.length} vs ${liveOps.length}`);
    ok('help rows carry args/returns/eg', list.ops.every((o) => o.args !== undefined && o.returns && o.eg));
    ok('help names agent mode + the hint', typeof list.agentMode === 'string' && typeof list.hint === 'string');

    // the acceptance line: knowing only `help`, an agent finds insert,
    // note, ack and readpage with callable arg spellings
    for (const name of ['insert', 'note', 'ack', 'readpage']) {
        const h = agentHelp({ op: name }) as { op: string; args: string; eg: { op: string; args: object }; refusals?: string[] };
        ok(`help ${name} teaches the call`, h.op === name && !!h.args && !!h.eg?.args, JSON.stringify(h).slice(0, 80));
    }

    const ins = agentHelp({ op: 'insert_card' }) as { op: string; also: string[] };
    ok('an alias resolves to its op', ins.op === 'insert' && ins.also.includes('insert_card'), ins.op);

    const thinOp = agentHelp({ op: 'chat' }) as { bodies: string; otherBody?: string };
    ok('a thin-only op names the other body', thinOp.bodies === 'thin' && !!thinOp.otherBody, JSON.stringify(thinOp));

    let miss = '';
    try { agentHelp({ op: 'readpag' }); } catch (e) { miss = String(e); }
    ok('a help miss names the closest ops', miss.includes('readpage'), miss);

    ok('unknownOpError names the closest ops', unknownOpError('inser').includes('insert'), unknownOpError('inser'));
    ok('unknownOpError on a thin op names the door', unknownOpError('chat').includes('a thin serves it'), unknownOpError('chat'));
    ok('unknownOpError on a browser op names the door', unknownOpError('see').includes('a browser tab serves it'), unknownOpError('see'));

    // 🧾/op-levels — r[verify app.op-levels]
    const rows = list.ops as { op: string; level?: number; removed?: number }[];
    ok('help rows carry the level stamp', rows.every((r) => Number.isInteger(r.level) && r.level! <= OPTABLE.level));
    const era0 = agentHelp({ level: 0 }) as { ops: { op: string; removed?: number }[] };
    ok('help {level:0} shows only the pre-table ghosts', era0.ops.length === 9 && era0.ops.every((r) => r.removed === 1), JSON.stringify(era0.ops.map((r) => r.op)));
    const tomb = agentHelp({ op: 'pick' }) as { removed?: number; level?: number };
    ok('help {op:pick} reports its removal', tomb.removed === 1 && tomb.level === 0, JSON.stringify(tomb));
    ok('a removed op names the level it died at', unknownOpError('pick') === "op 'pick' was removed at level 1", unknownOpError('pick'));
    ok('removed ops hide from the live list', !rows.some((r) => r.op === 'pick'));
    ok('a downlevel request refuses a newer op', levelGate('readpage', { level: 0 }) === "op 'readpage' is level 1 — a level-0 request cannot call it", JSON.stringify(levelGate('readpage', { level: 0 })));
    ok('a downlevel request names the removal', levelGate('pick', { level: 2 }) === "op 'pick' was removed at level 1", JSON.stringify(levelGate('pick', { level: 2 })));
    ok('an unleveled request passes the gate', levelGate('readpage', {}) === null && levelGate('readpage', { level: 1 }) === null);
    ok('closestOps finds the near miss', closestOps('readpag').includes('readpage'), closestOps('readpag').join(','));
} finally {
    await server.close();
}

console.log(`agentmode: ${fails === 0 ? 'all ok' : `${fails} FAILURES`}`);
process.exit(fails ? 1 : 0);
