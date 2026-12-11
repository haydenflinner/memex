// Livelet arrangements: one arranged value negotiates three density
// forms with the host, keeps poke hit geometry in the selected view,
// drags/responds through re-render, writes back literally, and records
// compute/freshness/trust in its arrangement ledger. Real input only.
// r[verify program.livelit.poke.hit] r[verify program.livelit.gesture.live]
// r[verify program.livelit.literal] r[verify program.livelit.arrangement.space]
// r[verify program.livelit.arrangement.trust] r[verify program.livelit.arrangement.ledger]
process.env.LIT_DEVNET_HUB ??= 'off';
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { CONSOLE_ENV } from './corpus_probe.js';

const own = process.env.LIT_BASE ? null : await serve();
const BASE = process.env.LIT_BASE ?? own.base;
const d = await Driver.launch({ args: ['--window-size=1440,1100'] });
const ev = (expression) => d.eval(expression, true);
const json = async (body) => JSON.parse(await ev(`(async () => JSON.stringify(await (async () => { ${body} })()))()`));
let failed = 0;
const check = (name, passed, detail = '') => {
    console.log(`  ${passed ? 'ok' : 'FAIL'} ${name}${passed ? '' : `: ${detail}`}`);
    if (!passed) failed++;
};
const pinExpr = `__lit.cardPins.find((p) => p.name === 'ledger')`;
const pinState = () => json(`
    const p = ${pinExpr};
    if (!p) return { missing: true };
    const body = document.querySelector('.cardpin[data-scene="ledger"] .vizbody');
    const inc = document.querySelector('.cardpin[data-scene="ledger"] .vizpoke[title="inc"]');
    const knob = document.querySelector('.cardpin[data-scene="ledger"] .vizpoke[title="knob"]');
    const br = body?.getBoundingClientRect();
    const ir = inc?.getBoundingClientRect();
    const kr = knob?.getBoundingClientRect();
    return {
        form: p.arrangement?.form, w: p.w, h: p.h, vx: p.vx, vy: p.vy, view: p.view,
        ledger: p.arrangement, pokes: [...document.querySelectorAll('.cardpin[data-scene="ledger"] .vizpoke')].map((e) => e.title),
        body: br && { x: br.left, y: br.top, w: br.width, h: br.height },
        inc: ir && { x: ir.left, y: ir.top, w: ir.width, h: ir.height },
        knob: kr && { x: kr.left, y: kr.top, w: kr.width, h: kr.height },
    };`);
const codeText = () => ev(`(__lit.cards.find(c => c.text.includes('let ledger = Ledger'))?.text ?? '')`);
const resizeCard = async (w, h) => {
    await ev(`(() => {
        const c = __lit.cards.find(c => c.text.includes('let ledger = Ledger'));
        __lit.doc.setCardRect(c.id, c.x, c.y, ${w}, ${h});
        __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
        return true; })()`);
};
const waitForm = (form) => d.waitFor(`${pinExpr}?.arrangement?.form === ${JSON.stringify(form)}`, { timeout: 60000, label: `arrangement ${form}` });
const centerLedgerCard = async () => {
    const id = await ev(`__lit.cards.find(c => c.text.includes('let ledger = Ledger'))?.id`);
    if (!id) throw new Error('ledger code card missing');
    await ev(`__lit.centerCard(${JSON.stringify(id)})`);
    await d.frames(4);
};
const centerPin = async () => {
    await ev(`(() => {
        const e = document.querySelector('.cardpin[data-scene="ledger"] .vizbody');
        if (!e) return false;
        const r = e.getBoundingClientRect();
        const [x, y] = __lit.s2p(r.left + r.width / 2, r.top + r.height / 2);
        __lit.centerOn(x, y);
        return true; })()`);
    await d.frames(4);
};

try {
    // `?nomint` skips the all-pages dev mint; the open then forges this
    // one shipped seed on demand (the same direct-mint path nav uses).
    await d.boot(`${BASE}?nomint`);
    await d.openPage('nina/parts/livelit-arrangements', { timeout: 120000 });
    await d.waitFor(`!!${pinExpr}?.arrangement`, { timeout: 120000, label: 'arranged ledger pin' });
    await centerLedgerCard();
    await waitForm('full');

    let st = await pinState();
    check('wide space resolves the full form', st.form === 'full' && st.w === 240 && st.h === 140, JSON.stringify(st).slice(0, 500));
    check('the full scene is pinned and rebased to its form origin', st.vx === 0 && st.vy === 0 && JSON.stringify(st.view) === JSON.stringify([0, 0, 240, 140]), JSON.stringify(st).slice(0, 400));
    check('the ledger grants write-back under a writable host', st.ledger?.trust?.write === 'granted', JSON.stringify(st.ledger?.trust));
    check('the ledger carries measured binding compute', typeof st.ledger?.compute?.lastMs === 'number' && st.ledger.compute.attribution === 'binding-draw', JSON.stringify(st.ledger?.compute));
    check('the ledger names abilities gained and ceded', (st.ledger?.grants ?? []).some((s) => s.includes('hit geometry')) && (st.ledger?.givesUp ?? []).some((s) => s.includes('hidden hit')), JSON.stringify({ grants: st.ledger?.grants, givesUp: st.ledger?.givesUp }));
    const incX = st.inc && st.body ? (st.inc.x - st.body.x) / st.body.w : -1;
    const incY = st.inc && st.body ? (st.inc.y - st.body.y) / st.body.h : -1;
    const incW = st.inc && st.body ? st.inc.w / st.body.w : -1;
    check('full-form poke hit geometry matches drawn pixels through the view mapping',
        Math.abs(incX - 16 / 240) < 0.03 && Math.abs(incY - 34 / 140) < 0.03 && Math.abs(incW - 68 / 240) < 0.03,
        JSON.stringify({ incX, incY, incW, body: st.body, inc: st.inc }));

    await d.clickEl('.cardpin[data-scene="ledger"] .vizpoke[title="inc"]');
    await d.waitFor(`Number(__lit.liveEnv.ledger?.n) === 1`, { timeout: 60000, label: 'inc write-back' });
    let text = await codeText();
    check('a real press writes the literal back over the let', /let ledger = Ledger \{[^}]*n = 1/.test(text), text.match(/let ledger = Ledger[^\n]*/)?.[0] ?? 'no let');
    await d.waitFor(`typeof ${pinExpr}?.arrangement?.freshness?.writeLatencyMs === 'number'`, { timeout: 60000, label: 'freshness measurement' });
    st = await pinState();
    check('freshness ledger measures the write-back round trip', st.ledger?.freshness?.status === 'within' || st.ledger?.freshness?.status === 'over', JSON.stringify(st.ledger?.freshness));

    // Drag the knob with real pointer input. The first write re-renders
    // the poke layer mid-gesture; the gesture must still finish on the
    // remounted layer (program.livelit.gesture.live).
    st = await pinState();
    if (!st.knob) throw new Error('full knob poke missing');
    const startX = st.knob.x + st.knob.w * (74 - 16) / 208;
    const y = st.knob.y + st.knob.h / 2;
    const endX = st.knob.x + st.knob.w * (120 - 16) / 208;
    await d.mouse('mousePressed', startX, y);
    for (let i = 1; i <= 8; i++) await d.mouse('mouseMoved', startX + ((endX - startX) * i) / 8, y);
    await d.mouse('mouseReleased', endX, y);
    await d.waitFor(`Math.abs(Number(__lit.liveEnv.ledger?.pos) - 0.5) < 0.08`, { timeout: 60000, label: 'knob drag write-back' });
    text = await codeText();
    check('drag/respond writes the new literal honestly', /let ledger = Ledger \{[^}]*pos = (?!0\.25\b)/.test(text), text.match(/let ledger = Ledger[^\n]*/)?.[0] ?? 'no let');

    await resizeCard(200, 620);
    await waitForm('chip');
    await centerLedgerCard();
    st = await pinState();
    check('middle allotted space resolves the chip form', st.form === 'chip' && st.w === 116 && st.h === 60, JSON.stringify(st).slice(0, 500));
    check('chip hit geometry is rebased to the selected view', !!st.inc && Math.abs((st.inc.x - st.body.x) - 8) < 5 && Math.abs((st.inc.y - st.body.y) - 10) < 5, JSON.stringify({ body: st.body, inc: st.inc }));
    check('chip arrangement honestly gives up the slider', !st.pokes.includes('knob') && (st.ledger?.givesUp ?? []).includes('the slider'), JSON.stringify({ pokes: st.pokes, givesUp: st.ledger?.givesUp }));
    await centerPin();
    const before = await ev(`Number(__lit.liveEnv.ledger?.n)`);
    await d.clickEl('.cardpin[data-scene="ledger"] .vizpoke[title="inc"]');
    await d.waitFor(`Number(__lit.liveEnv.ledger?.n) === ${before + 1}`, { timeout: 60000, label: 'chip inc write-back' });
    check('a real press lands in the chip tier too', true);

    await resizeCard(120, 620);
    await waitForm('token');
    st = await pinState();
    check('narrow allotted space resolves the token form', st.form === 'token' && st.w === 44 && st.h === 24, JSON.stringify(st).slice(0, 500));
    check('token grants no hit region at all', st.pokes.length === 0 && st.ledger?.interaction?.granted === false && st.ledger?.trust?.write === 'unasked', JSON.stringify({ pokes: st.pokes, interaction: st.ledger?.interaction, trust: st.ledger?.trust }));

    const errors = d.consoleErrors.filter((l) => !CONSOLE_ENV.some((re) => re.test(l)));
    check('no application console errors', !errors.length, errors.join(' | ').slice(0, 700));
} catch (e) {
    failed++;
    console.log(`FAIL ${String(e?.message ?? e).split('\n')[0]}`);
    try {
        const diag = await ev(`JSON.stringify({
            doc: __lit.doc?.name?.() ?? null,
            status: __lit.status ?? '',
            compileError: __lit.compileError ?? null,
            env: Object.keys(__lit.liveEnv ?? {}),
            pins: (__lit.cardPins ?? []).map((p) => ({ name: p.name, form: p.arrangement?.form ?? null, w: p.w, h: p.h })),
            report: { error: __lit.report?.compileError ?? null, n: (__lit.report?.results ?? []).length, bad: (__lit.report?.results ?? []).filter((r) => !r.ok).map((r) => r.name ?? '?') },
            domPins: document.querySelectorAll('.cardpin').length,
        })`);
        console.log(`diag ${diag.slice(0, 1600)}`);
    } catch {}
} finally {
    await d.close();
    if (own) await own.close();
}
console.log(failed ? `livelit arrangements FAILED (${failed})` : 'livelit arrangements ok');
process.exit(failed ? 1 : 0);
