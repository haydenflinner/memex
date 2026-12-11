// The browser body's `forget` op end to end: bob holds a library-* mirror
// of alice's page, forgets it, and alice's page stays whole. `forget`
// refuses bob's own page and an id bob does not hold, and changes nothing
// when it refuses. On the way, alice's writes check typeset on write: a
// prose card Typst rejects comes back with the error's line in the
// receipt, and the card still lands.
//
// r[verify sync.mirror.forget] r[verify app.prose.write-check]
//
//     node e2e/forget_mirror_try.js
import { elapse } from './drive.js';
import { startNet } from './livenet.js';
import { acceptSent } from './sent.js';

const net = await startNet();
const [A, B] = await net.browsers(2);
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const N = (expr) => `__lit.network()${expr}`;
const until = (d, expr, label, timeout = 30000) => d.waitFor(expr, { timeout, label });
const js = JSON.stringify;
const issue = (d, op, args) =>
    d.eval(
        `__lit.agentOp(${js(op)}, ${js(args)})
            .then((r) => ({ ok: true, ...(r ?? {}) }))
            .catch((e) => ({ ok: false, error: String(e?.message ?? e) }))`,
        true,
    );
const addCard = (d, text, y = 40) => d.eval(`__lit.doc.addCard(40, ${y}, 400, 'code', ${js(text)}); __lit.syncCards()`, true);

try {
    for (const d of [A, B]) await d.boot(net.url);
    for (const d of [A, B]) await until(d, N('.connected'), 'linked to the host', 120000);
    for (const [d, name] of [[A, 'alicef'], [B, 'bobf']]) {
        await d.eval(N(`.create(${js(name)})`), true);
        const err = await d.eval(N(`.claim(${js(name)})`), true);
        if (err) throw new Error(`claim ${name}: ${err}`);
    }

    // alice's page, shared with bob
    await A.openPage('forget-room');
    await addCard(A, 'fn kept_one() { 1 }');
    await addCard(A, 'fn kept_two() { 2 }', 160);

    // typeset on write: the market ledger card's text, as prose
    const bad = await issue(A, 'insert', { page: 'forget-room', kind: 'prose', text: 'ledger\nbeval("(i+1)*2%8<4",1)', y: 600 });
    const label = (bad.typeset?.errors ?? []).find((e) => e.message === 'unclosed label');
    ok('a prose insert Typst rejects still lands', bad.ok === true && !!bad.id, JSON.stringify(bad));
    ok('…and its receipt names the error', bad.typeset?.ok === false && /backticks/.test(bad.typeset?.hint ?? ''), JSON.stringify(bad.typeset));
    // a body whose typeset module predates typesetCheck reports no line
    ok('…on line 2, column 17', label?.line === 2 && label?.col === 17, JSON.stringify(bad.typeset?.errors));
    const fix = await issue(A, 'write', { page: 'forget-room', card: bad.id, text: 'ledger: `beval("(i+1)*2%8<4",1)`' });
    ok('a write that fixes it says nothing', fix.ok === true && fix.typeset === undefined, JSON.stringify(fix));
    const sp = await issue(A, 'splice', { page: 'forget-room', card: bad.id, pos: 0, text: '#(' });
    ok('a splice is checked as the whole card', sp.typeset?.errors?.[0]?.line === 1, JSON.stringify(sp.typeset));
    const md = await issue(A, 'insert', { page: 'forget-room', kind: 'prose', text: '## to @devon\n\nroll please', y: 800 });
    ok('a Markdown heading in prose suggests md', /md/.test(md.suggest ?? ''), JSON.stringify(md));
    const mdc = await issue(A, 'insert', { page: 'forget-room', kind: 'md', text: 'beval("(i+1)*2%8<4",1)', y: 1000 });
    ok('an md card is not typeset-checked', mdc.ok === true && mdc.typeset === undefined, JSON.stringify(mdc));
    const aLocal = await A.eval('__lit.doc.id');
    await until(A, `!!${N(`.rosterOf(${js(aLocal)})`)}`, 'forget-room gets a roster', 60000);
    await A.eval(N(`.share('@bobf', 'write')`), true);
    await acceptSent(B, { name: 'forget-room' });
    await until(B, `__lit.pages.some((p) => p.name === 'forget-room' && p.id.startsWith('library-'))`, 'the share reaches bob', 90000);
    const mirror = await B.eval(`__lit.pages.find((p) => p.name === 'forget-room' && p.id.startsWith('library-')).id`);
    for (let i = 0; i < 10; i++) {
        if (await B.eval(`__lit.doc && __lit.doc.id === ${js(mirror)}`, true)) break;
        await B.eval(`__lit.openPageId(${js(mirror)})`, true);
        await elapse(3000, 'the mirror fills');
    }
    await until(B, `__lit.cards.some((c) => c.text.includes('kept_two'))`, 'bob reads the mirror', 90000);
    ok('bob holds a mirror of alice\'s page', mirror.startsWith('library-'), mirror);

    // refusals change nothing
    const own = await B.eval(`__lit.pages.find((p) => !p.id.startsWith('library-'))?.id ?? ''`);
    const r1 = await issue(B, 'forget', { local: own });
    ok('forget refuses bob\'s own page', r1.ok === false && /only a library-\* mirror/.test(r1.error ?? ''), JSON.stringify(r1));
    const r2 = await issue(B, 'forget', { local: 'library-nosuch-p-0' });
    ok('forget refuses a mirror bob does not hold', r2.ok === false && /no mirror/.test(r2.error ?? ''), JSON.stringify(r2));
    const r3 = await issue(B, 'forget', { local: 'forget-room' });
    ok('forget refuses a bare name', r3.ok === false && /only a library-\* mirror/.test(r3.error ?? ''), JSON.stringify(r3));
    ok('a refusal leaves the mirror in place', await B.eval(`__lit.pages.some((p) => p.id === ${js(mirror)})`));

    // forget the mirror while it is open
    const f = await issue(B, 'forget', { local: mirror, by: 'e2e' });
    ok('forget drops the mirror', f.ok === true && f.forgot === mirror, JSON.stringify(f));
    ok('bob is off the mirror', await B.eval(`!__lit.doc || __lit.doc.id !== ${js(mirror)}`));
    const rows = await issue(B, 'pages', { mode: 'full' });
    const list = Array.isArray(rows) ? rows : Object.values(rows).filter((v) => v && typeof v === 'object' && 'id' in v);
    ok('`pages` no longer lists it', !list.some((p) => p.id === mirror), JSON.stringify(list).slice(0, 300));

    // the original is untouched, and stays forgotten on bob's desk
    await elapse(4000, 'any stray op would land by now');
    const cards = await A.eval(`__lit.cards.filter((c) => /kept_(one|two)/.test(c.text)).length`);
    ok('alice\'s page keeps both cards', cards === 2, String(cards));
    await addCard(A, 'fn after_forget() { 3 }', 280);
    await elapse(4000, 'alice\'s edit travels');
    ok('alice can still write her page', await A.eval(`__lit.cards.some((c) => c.text.includes('after_forget'))`));
    ok('alice\'s edit does not bring the mirror back', !(await B.eval(`__lit.pages.some((p) => p.id === ${js(mirror)})`)));
} catch (e) {
    results.push(`FAIL threw — ${e instanceof Error ? e.message : e}`);
} finally {
    for (const r of results) console.log(r);
    const fails = results.filter((r) => r.startsWith('FAIL')).length;
    console.log(`${results.length - fails}/${results.length} ok`);
    await net.stop();
    process.exit(fails ? 1 : 0);
}
