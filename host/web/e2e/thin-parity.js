// Thin-parity conformance run — one scripted op session, verbatim,
// against a thin bridge and a browser bridge; receipts diffed
// field-by-field against the contract table in ../../OPCONTRACT.md.
// Every diff is classified `screen-only-with-reason` or `bug`; the
// report is the C-012 conformance deliverable.
//
//     node e2e/thin-parity.js [--thin http://127.0.0.1:4415]
//
// The thin half talks HTTP (`POST /agent/issue`); the browser half
// calls `__lit.agentOp` in-page — the same door the MCP bridge uses.
// Both are normalized to { ok, ...fields } before diffing. Person,
// page and roster ids differ per body by construction; the diff
// checks field PRESENCE and shape, never identity values.
//
// r[verify app.agent-parity]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { bridgeHeaders } from '../../../tools/bridge-auth.mjs';

const THIN = process.argv.includes('--thin')
    ? process.argv[process.argv.indexOf('--thin') + 1]
    : 'http://127.0.0.1:4415';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ headless: true, args: ['--window-size=1440,900'] });
const ev = (e) => d.eval(e, true);

const rows = []; // {op, verdict, detail}
const report = (op, verdict, detail = '') => {
    rows.push({ op, verdict, detail });
    console.log(`  ${verdict === 'same' ? 'ok' : verdict.toUpperCase()} ${op}${detail ? ` — ${detail}` : ''}`);
};

// ── the two doors, normalized ─────────────────────────────────────
const thinIssue = async (op, args) => {
    const r = await fetch(`${THIN}/agent/issue`, {
        method: 'POST',
        headers: bridgeHeaders(THIN),
        body: JSON.stringify({ op, args }),
    }).then((x) => x.json());
    if (!r.ok) return { ok: false, error: String(r.error ?? 'unknown') };
    return { ok: true, ...(r.result ?? r) };
};
const webIssue = (op, args) =>
    ev(`__lit.agentOp(${JSON.stringify(op)}, ${JSON.stringify(args)})
        .then((r) => ({ ok: true, ...(r ?? {}) }))
        .catch((e) => ({ ok: false, error: String(e?.message ?? e) }))`);

// ── the session: every step runs on both bodies verbatim ──────────
// {op, args, volatile: [fields ignored in value-compare]}
// argsThin/argsWeb override args per body when an argument is itself a
// volatile identity (a self-note needs each body's own handle).
// allowRefuse: 'thin' | 'web' — a refusal on that side is an honest
// screen-only answer, not a bug (contract verdict `screen-only`).
const SESSION = [
    { op: 'status', args: {}, volatile: ['pid', 'port', 'uptimeS', 'person', 'session', 'page', 'queued', 'thin'] },
    // 🧾/agent-mode: `help` renders one shared table — the answers
    // should be field-identical on both bodies.
    { op: 'help', args: { op: 'insert' }, volatile: [] },
    { op: 'help', args: {}, volatile: [] },
    // 🧾/op-levels — r[verify app.op-levels]: the tombstone entry, the
    // era-0 list, the removal refusal and the downlevel gate must read
    // identically on both bodies.
    { op: 'help', args: { op: 'pick' }, volatile: [] },
    { op: 'help', args: { level: 0 }, volatile: [] },
    { op: 'pick', args: {} },
    { op: 'readpage', args: { level: 0 } },
    { op: 'goto', args: { name: 'parity-scratch', create: true }, volatile: ['id', 'roster', 'page', 'share'] },
    { op: 'insert', args: { page: 'parity-scratch', kind: 'md', text: 'parity probe card' }, volatile: ['id', 'page', 'local', 'roster'] },
    { op: 'readpage', args: {}, volatile: ['canonical', 'name'] },
    { op: 'self', args: { op: 'status' }, volatile: ['person', 'handles', 'name'] },
    { op: 'inbox', args: { since: 0 }, volatile: ['posts', 'depth', 'since'] },
    // note/send/messages target @fable verbatim on both bodies: the
    // handle is keeper-known, and the sender differs per body by
    // construction anyway (self-traffic on thin, a probe thread on web).
    { op: 'note', args: { to: '@fable', text: 'parity probe — ignore' }, volatile: ['to', 'at'] },
    { op: 'send', args: { to: '@fable', text: 'parity probe — ignore' }, volatile: ['thread'] },
    { op: 'messages', args: { with: '@fable' }, volatile: ['thread', 'messages', 'title'] },
    { op: 'pages', args: {}, volatile: ['pages'] },
    { op: 'undo', args: {}, volatile: [], allowRefuse: 'thin' },
];

// splice + write need the inserted card id — resolved per body.
const followups = (id) => [
    { op: 'splice', args: { page: 'parity-scratch', card: id, pos: 'end', text: ' — tail' }, volatile: ['id', 'page', 'local', 'roster', 'pos', 'len'] },
    { op: 'write', args: { page: 'parity-scratch', card: id, text: 'parity rewritten' }, volatile: ['id', 'page', 'local', 'roster'] },
    { op: 'delete', args: { page: 'parity-scratch', card: id }, volatile: ['id'] },
];

const fieldDiff = (a, b, volatile) => {
    const keys = new Set([...Object.keys(a), ...Object.keys(b)]);
    const diffs = [];
    for (const k of keys) {
        if (volatile.includes(k)) continue;
        if (!(k in a)) diffs.push(`${k}: only on thin (${JSON.stringify(a[k])?.slice(0, 60)})`);
        else if (!(k in b)) diffs.push(`${k}: only on web (${JSON.stringify(b[k])?.slice(0, 60)})`);
        else if (JSON.stringify(a[k]) !== JSON.stringify(b[k]))
            diffs.push(`${k}: thin=${JSON.stringify(a[k])?.slice(0, 40)} web=${JSON.stringify(b[k])?.slice(0, 40)}`);
    }
    return diffs;
};

try {
    await d.boot(BASE);
    await d.waitFor(`__lit.network().connected`, { timeout: 120000, label: 'web linked' });
    // The browser body needs a person for self/note ops. A fresh
    // headless profile is personless — mint a scratch probe person
    // (setup, not a compared row: the person differs per body by
    // construction). A tab that answers status but cannot become is
    // the bug this run exists to catch, so a failure lands as a row.
    const who = await webIssue('self', { op: 'status' });
    if (!who.ok) {
        report('self status (web)', 'bug', `browser self status refused: ${who.error}`);
    } else if (!who.person) {
        const mk = await webIssue('self', { op: 'become', args: { name: 'parity-web' } });
        if (!mk.ok || !mk.person) {
            report('self become (web)', 'bug', `browser cannot mint a person: ${mk.error ?? 'no person after become'}`);
        } else {
            await webIssue('self', { op: 'claim', args: { handle: 'parity-web' } });
        }
    }

    let thinCard = null, webCard = null;
    for (const step of SESSION) {
        const [t, w] = [
            await thinIssue(step.op, step.argsThin ?? step.args),
            await webIssue(step.op, step.argsWeb ?? step.args),
        ];
        if (step.op === 'insert') { thinCard = t.id; webCard = w.id; }
        if (!t.ok || !w.ok) {
            if (!t.ok && !w.ok) {
                const same = t.error === w.error;
                report(step.op, same ? 'same' : 'arg-diff',
                    same ? `both refuse: ${t.error.slice(0, 80)}` : `thin: ${t.error.slice(0, 60)} | web: ${w.error.slice(0, 60)}`);
            } else if (step.allowRefuse === (t.ok ? 'web' : 'thin')) {
                report(step.op, 'screen-only', `${t.ok ? 'web' : 'thin'} refuses honestly: ${(t.ok ? w : t).error?.slice(0, 80)}`);
            } else {
                report(step.op, 'bug', `serves only on ${t.ok ? 'thin' : 'web'} — other side: ${(t.ok ? w : t).error?.slice(0, 80)}`);
            }
            continue;
        }
        const diffs = fieldDiff(t, w, step.volatile);
        report(step.op, diffs.length ? 'receipt-diff' : 'same', diffs.join('; ').slice(0, 300));
    }
    if (thinCard && webCard) {
        for (const step of followups(thinCard)) {
            const args = { ...step.args, card: step.args.card === thinCard ? webCard : step.args.card };
            const [t, w] = [await thinIssue(step.op, step.args), await webIssue(step.op, args)];
            if (!t.ok || !w.ok) {
                report(step.op, 'bug', `thin ok:${t.ok} web ok:${w.ok} — ${(t.error ?? w.error ?? '').slice(0, 80)}`);
                continue;
            }
            const diffs = fieldDiff(t, w, step.volatile);
            report(step.op, diffs.length ? 'receipt-diff' : 'same', diffs.join('; ').slice(0, 300));
        }
    }
} finally {
    await d.close();
    await closeVite();
}

const fails = rows.filter((r) => r.verdict === 'bug');
const tally = (v) => rows.filter((r) => r.verdict === v).length;
console.log(`\n${rows.length} ops compared · ${tally('same')} same · ${tally('receipt-diff') + tally('arg-diff')} diffs · ${tally('screen-only')} screen-only · ${fails.length} bugs`);
if (fails.length) process.exit(1);
