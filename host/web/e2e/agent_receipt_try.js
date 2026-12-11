// 🚪/one-page-one-link spec item 5, browser half: a doc receipt
// carries synced + visible_to in the thin's words, and a write a
// roster only lets you read is refused before it lands, naming why
// and the door out.
//
//     node e2e/agent_receipt_try.js
//
// The probe person is fresh, so @devon/market reaches it through the
// public-read floor only — exactly the role `read` refusal path. If
// the guard ever failed, the card would land locally only (the
// keeper refuses the push); nothing reaches the floor.
//
// r[verify thin.write.refusal] r[verify thin.receipt.visible-to] r[verify thin.receipt.synced]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ headless: true, args: ['--window-size=1440,900'] });
const ev = (e) => d.eval(e, true);

const issue = (op, args) =>
    ev(`__lit.agentOp(${JSON.stringify(op)}, ${JSON.stringify(args)})
        .then((r) => ({ ok: true, ...(r ?? {}) }))
        .catch((e) => ({ ok: false, error: String(e?.message ?? e) }))`);

let fails = 0;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${detail ? ` — ${detail}` : ''}`);
    if (!cond) fails++;
};

try {
    await d.boot(BASE);
    await d.waitFor(`__lit.network().connected`, { timeout: 120000, label: 'web linked' });

    // A person for the probe: fresh headless profiles are personless.
    const who = await issue('self', { op: 'status' });
    if (!who.person) {
        const mk = await issue('self', { op: 'become', name: 'receipt-probe' });
        check('self become', !!mk.person, mk.error ?? mk.person);
    }

    // A page of our own: the write receipt names the doc through the
    // card path, so it must still carry the stamp.
    const g = await issue('goto', { name: 'receipt-scratch', create: true });
    check('goto stamps synced', g.synced === true, JSON.stringify(g));
    check('goto says just you', g.visible_to === 'just you', g.visible_to);

    const ins = await issue('insert', { page: 'receipt-scratch', kind: 'md', text: 'probe card' });
    check('insert stamps synced', ins.synced === true, JSON.stringify(ins));
    check('insert says just you', ins.visible_to === 'just you', ins.visible_to);

    // The market is public-read: a fresh person holds the floor's
    // `read` role, so every write op must refuse with the door out.
    const m = await issue('goto', { name: '@devon/market' });
    check('market visible_to names the link', typeof m.visible_to === 'string' && m.visible_to.includes('link'), m.visible_to);
    const wr = await issue('insert', { page: '@devon/market', kind: 'md', text: 'must never land' });
    check('insert refused', wr.ok === false && /not edit — request access/.test(wr.error ?? ''), wr.error ?? JSON.stringify(wr));
    const sp = await issue('splice', { page: '@devon/market', card: 'cc6f6bb1', pos: 'end', text: 'x' });
    check('splice refused', sp.ok === false && /not edit — request access/.test(sp.error ?? ''), sp.error ?? JSON.stringify(sp));
    const dr = await issue('draw', { page: '@devon/market', strokes: [[[10, 10], [20, 20]]] });
    check('draw refused', dr.ok === false && /not edit — request access/.test(dr.error ?? ''), dr.error ?? JSON.stringify(dr));
} finally {
    await d.close();
    await closeVite();
}

console.log(fails ? `\n${fails} FAIL` : '\nall ok');
process.exit(fails ? 1 : 0);
