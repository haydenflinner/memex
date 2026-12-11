// Canvas-text style (draw.text.style): lettering on the sheet keeps a
// turn and a direction. `setTextStyle` carries rot (degrees about the
// baseline origin) and vertical (one character under the next); an
// upsert that names no style keeps the stored one; undo steps each
// change back; the in-place editor (dblclick a text, or "letter" in
// the here-menu) edits content/size/rot/vertical and deletes; a second
// reader over sync sees the same style.
//
//     node e2e/text_style_try.js
//
// r[verify draw.text] r[verify draw.text.style]
//
// Needs the keeper debug build (cd host && cargo build -p literate-keeper)
// and a fresh pkg-lite (npm run wasm:lite:dev).
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';

const relay = await startRelay();
const keeper = await startKeeper(relay.url);
const { base: BASE, close: closeVite } = await serve();
const url = `${BASE}?relay=${relay.url}&library=${keeper.id}&home`;
const dA = await Driver.launch({ headless: true });
const dB = await Driver.launch({ headless: true });

const issue = (d, op, args) =>
    d.eval(
        `__lit.agentOp(${JSON.stringify(op)}, ${JSON.stringify(args)})
            .then((r) => ({ ok: true, ...(r ?? {}) }))
            .catch((e) => ({ ok: false, error: String(e?.message ?? e) }))`,
        true,
    );
const ev = (d, e) => d.eval(e, true);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let fails = 0;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${detail ? ` — ${detail}` : ''}`);
    if (!cond) fails++;
};

const texts = (d) => ev(d, `JSON.stringify(__lit.doc.texts())`).then(JSON.parse);
const flush = (d) => ev(d, `(__lit.doc.dirty(), __lit.syncCards(), 1)`);

try {
    await dA.boot(url);
    await dB.boot(url);
    await dA.waitFor(`__lit.network().connected`, { timeout: 120000, label: 'alice linked' });
    await dB.waitFor(`__lit.network().connected`, { timeout: 120000, label: 'beth linked' });
    if (!(await issue(dA, 'self', { op: 'status' })).person)
        check('alice become', !!(await issue(dA, 'self', { op: 'become', name: 'ts-alice' })).person);
    if (!(await issue(dB, 'self', { op: 'status' })).person)
        check('beth become', !!(await issue(dB, 'self', { op: 'become', name: 'ts-beth' })).person);

    check('alice goto', (await issue(dA, 'goto', { name: 'ts-style', create: true })).ok === true);

    // Place: a text on the sheet typesets in place.
    const planted = await ev(
        dA,
        `(() => { const id = __lit.doc.upsertText({ id:'', content:'HELLO WORLD', x:300, y:400, size:44, color:[0.1,0.1,0.15,1] });
            __lit.doc.dirty(); __lit.syncCards(); return id; })()`,
    );
    check('text planted', typeof planted === 'string' && planted.length > 0, JSON.stringify(planted));
    const tid = planted;
    await dA.waitForEl('.pagetext .proseimg svg', { timeout: 15000 });

    // Rotate: 30° about the baseline origin.
    await ev(dA, `(__lit.doc.setTextStyle(${JSON.stringify(tid)}, 30, false), 1)`);
    await flush(dA);
    const tf = await dA.poll(
        `(() => document.querySelector('.pagetext')?.style.transform ?? '')()`,
        (s) => s.includes('30'),
        { timeout: 5000 },
    ).then(() => true).catch(() => false);
    check('rot 30 turns the bake', tf, await ev(dA, `document.querySelector('.pagetext')?.style.transform`));
    const origin = await ev(dA, `document.querySelector('.pagetext')?.style.transformOrigin`);
    check('turn is about the baseline origin', /px/.test(origin ?? ''), origin);

    // Vertical: one character under the next — the bake stands.
    await ev(dA, `(__lit.doc.setTextStyle(${JSON.stringify(tid)}, 0, true), 1)`);
    await flush(dA);
    const tall = await dA
        .poll(
            `(() => { const p = document.querySelector('.pagetext .proseimg'); return p ? p.getBoundingClientRect() : null; })()`,
            (r) => r && r.height > r.width * 1.5,
            { timeout: 10000 },
        )
        .then(() => true)
        .catch(() => false);
    check('vertical bakes one character per line', tall, JSON.stringify(await ev(dA, `(() => { const p = document.querySelector('.pagetext .proseimg'); const r = p?.getBoundingClientRect(); return r ? [r.width, r.height] : null; })()`)));

    // An upsert that names no style keeps the stored one.
    await ev(
        dA,
        `(__lit.doc.upsertText({ id:${JSON.stringify(tid)}, content:'HI THERE', x:300, y:400, size:44, color:[0.1,0.1,0.15,1] }), 1)`,
    );
    await flush(dA);
    const kept = await texts(dA);
    check('upsert kept vertical', kept[0]?.vertical === true && kept[0]?.rot === 0, JSON.stringify(kept));

    // Undo steps each change back: content, then vertical, then rot,
    // then the text itself.
    await ev(dA, `(__lit.doc.undo(), __lit.syncCards(), 1)`);
    let now = await texts(dA);
    check('undo restores the words', now[0]?.content === 'HELLO WORLD' && now[0]?.vertical === true, JSON.stringify(now));
    await ev(dA, `(__lit.doc.undo(), __lit.syncCards(), 1)`);
    now = await texts(dA);
    check('undo lifts the vertical', now[0]?.vertical !== true, JSON.stringify(now));
    await ev(dA, `(__lit.doc.undo(), __lit.syncCards(), 1)`);
    now = await texts(dA);
    check('undo squares the turn', (now[0]?.rot ?? 0) === 0, JSON.stringify(now));
    await ev(dA, `(__lit.doc.undo(), __lit.syncCards(), 1)`);
    now = await texts(dA);
    check('undo unplants the text', now.length === 0, JSON.stringify(now));

    // The in-place editor: "letter" plants at a point, dblclick edits.
    const ed = await ev(
        dA,
        `(async () => {
            const doc = __lit.doc;
            doc.upsertText({ id:'', content:'EDIT ME', x:300, y:400, size:44, color:[0.1,0.1,0.15,1] });
            doc.dirty(); __lit.syncCards();
            await new Promise(r => setTimeout(r, 800));
            const el = document.querySelector('.pagetext');
            if (!el) return null;
            const r = el.getBoundingClientRect();
            return [r.left + r.width / 2, r.top + r.height / 2];
        })()`,
    );
    check('editor leg planted', Array.isArray(ed), JSON.stringify(ed));
    if (ed) {
        await dA.click(ed[0], ed[1]);
        await dA.mouse('mousePressed', ed[0], ed[1], { clickCount: 2 });
        await dA.mouse('mouseReleased', ed[0], ed[1], { clickCount: 2 });
        const menuUp = await dA.waitForEl('.textmenu', { timeout: 5000 }).then(() => true).catch(() => false);
        check('dblclick opens the text editor', menuUp);
        if (menuUp) {
            // Turn it 45° through the panel's degree field.
            await ev(
                dA,
                `(() => { const i = document.querySelectorAll('.textmenu input[type=number]')[1];
                    i.value = '45';
                    i.dispatchEvent(new Event('input', { bubbles: true }));
                    i.dispatchEvent(new Event('change', { bubbles: true }));
                    return 1; })()`,
            );
            const t45 = await dA
                .poll(
                    `(() => document.querySelector('.pagetext')?.style.transform ?? '')()`,
                    (s) => s.includes('45'),
                    { timeout: 5000 },
                )
                .then(() => true)
                .catch(() => false);
            check('the panel turns the text', t45);
            // Esc closes; the text keeps its new turn.
            await ev(dA, `(() => { const i = document.querySelector('.textmenu input'); i.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); return 1; })()`);
            const gone = await dA.waitForGone('.textmenu', { timeout: 3000 }).then(() => true).catch(() => false);
            check('esc closes the panel', gone);
        }
    }

    // A second reader over sync sees the same style.
    const personA = (await issue(dA, 'self', { op: 'status' })).person;
    // public read, so beth's mirror can pull the ops (as one_link_try)
    check('alice opens read link', (await issue(dA, 'access', { page: 'ts-style', anyone: 'view' })).ok === true);
    check('alice publishes', (await issue(dA, 'share', { op: 'publish', page: 'ts-style' })).ok === true);
    check('beth goto', (await issue(dB, 'goto', { name: `@${personA}/ts-style` })).ok === true);
    const seen = await dB
        .poll(
            `(() => { const t = __lit.doc?.texts?.() ?? []; return t.length ? JSON.stringify(t[0]) : null; })()`,
            // the turn can land after the text itself: wait for both
            (s) => s !== null && JSON.parse(s).rot === 45,
            { timeout: 30000 },
        )
        // poll answers { ok, value }, not the bare value
        .then((r) => (r.value ? JSON.parse(r.value) : null))
        .catch(() => null);
    check('beth reads the text', !!seen && seen.content === 'EDIT ME', JSON.stringify(seen));
    check('beth sees the same style', seen?.rot === 45 && seen.vertical !== true, JSON.stringify(seen));
    const dtf = await dB
        .poll(
            `(() => document.querySelector('.pagetext')?.style.transform ?? '')()`,
            (s) => s.includes('45'),
            { timeout: 15000 },
        )
        .then(() => true)
        .catch(() => false);
    check('beth bakes it turned', dtf, await ev(dB, `document.querySelector('.pagetext')?.style.transform`));

    const errs = (dA.consoleErrors ?? []).filter((e) => !/favicon|ERR_CONNECTION_REFUSED|__diff\/health/i.test(e));
    check('no app console errors', errs.length === 0, errs.slice(0, 3).join(' | '));

    await dA.close();
    await dB.close();
} catch (e) {
    console.log('FAIL', e?.stack ?? e);
    fails++;
} finally {
    await closeVite?.();
    await relay?.close?.();
    await keeper?.close?.();
    dA.kill?.();
    dB.kill?.();
}
process.exit(fails ? 1 : 0);
