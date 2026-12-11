// Declarative dragging (`impl Drag`, games/img.lina) end to end: a card
// in the `cards` page's hand floats with the pointer and drops into the
// slot it lands nearest, rewriting the `let`; a press that never moves
// still flips the card through `respond`; and the Walk on Stars figure's
// `x` is a `Vary` leaf. Dragging the point rewrites its `let` with the
// point under the pointer. r[verify program.livelit.drag]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const t0 = Date.now();
const lap = (m) => console.log(`  [${((Date.now() - t0) / 1000).toFixed(1)}s] ${m}`);
/// Bundled dev serves its last good bundle while a rebuild runs: boot
/// only once `/__build-health` says the bundle is current.
const waitFresh = async (base) => {
    for (let k = 0; k < 180; k++) {
        const h = await fetch(base + '__build-health').then((r) => r.json()).catch(() => null);
        if (h && !h.stale) return h;
        await new Promise((r) => setTimeout(r, 1000));
    }
    return null;
};
const d = await Driver.launch();
lap('launched');
const ev = (e) => d.eval(e, true);
/// Pointer events on a `.vizpoke` region, in page coordinates: a press, a
/// run of moves (while the region may move under the pointer, so each
/// event targets the element that was pressed), a release.
const gesture = (sel, path, { shift = false } = {}) => ev(`(async () => {
    const h = document.querySelector(${JSON.stringify(sel)});
    if (!h) return 'no region';
    const r = h.getBoundingClientRect();
    const pt = ([fx, fy]) => ({ clientX: r.x + r.width * fx, clientY: r.y + r.height * fy });
    const fire = (type, p, extra = {}) => h.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 7, isPrimary: true, button: 0, buttons: type === 'pointerup' ? 0 : 1, shiftKey: ${shift}, ...p, ...extra }));
    const path = ${JSON.stringify(path)};
    fire('pointerdown', pt(path[0]));
    for (const p of path.slice(1)) { await new Promise((res) => setTimeout(res, 40)); fire('pointermove', pt(p)); }
    await new Promise((res) => setTimeout(res, 60));
    fire('pointerup', pt(path[path.length - 1]));
    return 'sent';
})()`);
const HAND = "(__lit.cards.find((c) => c.text.includes('let hand')) ?? { text: '' }).text.match(/let hand = [^\\n]*/)?.[0] ?? ''";
const handText = () => ev(HAND);
/// Eval calls drain. A gesture's calls queue behind whatever the last
/// section left in flight, so the next section's waits don't eat it.
const quiesce = () => d.waitFor(`(__lit.evalClient.rpc?.pending?.size ?? 0) === 0`, { timeout: 120000, label: 'eval calls drained' });
/// Interleaved pointer events across elements with explicit pointerIds,
/// multi-contact probes `gesture`'s single id can't script. A region key
/// is `pinName::hotTitle`: the page mounts a scene's pin more than once,
/// so lookups scope to the `.vizpin` whose head names it. Element and
/// rect fix at first use: a drag moves the region under it (and mounts
/// leaf regions with the same title), so per-step lookups would compound
/// the offsets.
/// steps: [['pinName::hotTitle', 'pointerdown'|..., pointerId, [fx, fy]], ...]
const touchSeq = (steps) => ev(`(async () => {
    const els = new Map();
    for (const [key, type, id, f] of ${JSON.stringify(steps)}) {
        if (!els.has(key)) {
            const [pinName, poke] = key.split('::');
            const pin = [...document.querySelectorAll('.vizpin')].find((e) => e.querySelector('.vizpinhead span')?.textContent === pinName);
            const h = pin?.querySelector('.vizpoke[title="' + poke + '"]');
            if (!h) return 'no region ' + key;
            els.set(key, [h, h.getBoundingClientRect()]);
        }
        const [h, r] = els.get(key);
        h.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: id, isPrimary: id === 7, button: 0, buttons: type === 'pointerup' ? 0 : 1, clientX: r.x + r.width * f[0], clientY: r.y + r.height * f[1] }));
        await new Promise((res) => setTimeout(res, 60));
    }
    return 'sent';
})()`);
/// 0-based slot of the 3♠ inside a serialized `Hand`. `Card {` opens
/// before `rank: 3`, so the count includes the card itself.
const slot3 = (t) => {
    const i = t.search(/rank: 3, suit: Suit::Spades/);
    return i < 0 ? -1 : (t.slice(0, i).match(/Card \{/g) ?? []).length - 1;
};
try {
    check('the dev bundle is current', !!(await waitFresh(BASE)));
    await d.boot(BASE, { bundle: true });
    lap('booted');

    // ---- the hand: a card drags into another slot -------------------------
    await d.openPage('cards', { listed: true, timeout: 120000 });
    await d.waitFor(`document.querySelector('.vizpoke[title="c3s"]')`, { timeout: 60000, label: 'hand regions mount' });
    const before = await handText();
    check('the hand starts computed', before === 'let hand = deal(deck(), 5);', before);
    // a plain press-and-release flips the card (`respond`), no drag involved
    check('press sent', (await gesture('.vizpoke[title="c3s"]', [[0.5, 0.5]])) === 'sent');
    await d.waitForStatus(/is computed/, { timeout: 20000 }).catch(() => {});
    check('a plain press on a computed hand is refused like a click', before === (await handText()), await handText());
    // shift makes the bake explicit: drag the 3♠ (slot 2) two slots left,
    // it floats with the pointer and lands first
    const sent = await gesture('.vizpoke[title="c3s"]', [[0.5, 0.5], [0.3, 0.5], [0.0, 0.5], [-0.3, 0.5], [-0.6, 0.5], [-0.78, 0.5]], { shift: true });
    check('drag sent', sent === 'sent', sent);
    await d.waitFor(`/^let hand = Hand \\{ cards = \\[Card \\{ rank = 3, suit = Suit::Spades/.test(${HAND})`, { timeout: 90000, label: 'hand rewritten with 3♠ first' }).catch(() => {});
    const after = await handText();
    check('dropping two slots left puts the 3♠ first', /^let hand = Hand \{ cards = \[Card \{ rank = 3, suit = Suit::Spades/.test(after), after);
    check('the ace slid to second', /rank: 3[^\]]*?rank: 1, suit: Suit::Spades/.test(after), after);
    // the live pass after the drop redraws the pin (a debug wasm takes a
    // while): wait for the source it ran on to be the baked one
    await d.waitFor(`__lit.liveInfo?.src?.includes('let hand = Hand {')`, { timeout: 120000, label: 'live pass caught up with the drop' });
    await d.waitForIdle({ timeout: 60000 }).catch(() => {});
    // the region keys follow the cards, so the moved card is still `c3s`
    await d.waitFor(`document.querySelector('.vizpoke[title="c3s"]')`, { timeout: 20000, label: 'regions re-keyed' });
    const firstKey = await ev(`(() => { const pin = [...document.querySelectorAll('.vizpin')].find((e) => e.querySelector('.vizpinhead span')?.textContent === 'hand'); return [...(pin ?? document).querySelectorAll('.vizpoke')].map((e) => e.title)[0]; })()`);
    check('the first region of the hand is the moved card', firstKey === 'c3s', firstKey);
    // now literal: a press flips it (no shift needed)
    const liveReady = await ev(`!!__lit.liveInfo && __lit.liveInfo.src.includes('let hand = Hand {')`);
    check('press sent', (await gesture('.vizpoke[title="c3s"]', [[0.5, 0.5], [0.51, 0.5]])) === 'sent');
    // watch the text for a minute: did the flip land, and did it stay?
    const trace = await d.eval(`(async () => {
        const seen = []; let last = '';
        for (let k = 0; k < 120; k++) {
            const t = ${HAND}; const down = /rank: 3, suit: Suit::Spades, face: Face::Down/.test(t);
            const mark = (down ? 'D' : 'U') + (__lit.status ? '!' : '');
            if (mark !== last) { seen.push(k * 0.5 + 's:' + mark + (__lit.status ? '(' + __lit.status + ')' : '')); last = mark; }
            if (down && k > 10) break;
            await new Promise((r) => setTimeout(r, 500));
        }
        return seen.join(' ');
    })()`, true, 90000);
    check('a press that never moves still flips the card', /rank = 3, suit = Suit::Spades, face = Face::Down/.test(await handText()), `live ready at press: ${liveReady} · trace: ${trace}`);
    lap('hand done');

    // ---- multi-touch: one gesture owns the session --------------------
    // A contact that lands while another owns a gesture is refused, it
    // can't queue a competing `dragStart` (which would clobber the
    // worker's single `DRAG` session) nor answer the open sink's `up`
    // early. r[verify program.livelit.drag]
    await quiesce();
    const titles = await ev(`(() => { const pin = [...document.querySelectorAll('.vizpin')].find((e) => e.querySelector('.vizpinhead span')?.textContent === 'hand'); return [...(pin ?? document).querySelectorAll('.vizpoke')].map((e) => e.title); })()`);
    const other = titles.find((t) => t !== 'c3s');
    check('a second card region exists in the hand', !!other, JSON.stringify(titles));
    const c3s = 'hand::c3s';
    const oth = `hand::${other}`;
    {
        // a foreign press elsewhere and a stray foreign `up` on the
        // owner's element can't end or steal the open gesture
        const mt0 = await handText();
        check('the 3♠ starts in the first slot', slot3(mt0) === 0, mt0);
        const sA = await touchSeq([
            [c3s, 'pointerdown', 7, [0.5, 0.5]],
            [c3s, 'pointermove', 7, [1.0, 0.5]],
            [oth, 'pointerdown', 9, [0.5, 0.5]],
            [oth, 'pointermove', 9, [0.9, 0.5]],
            [c3s, 'pointerup', 9, [0.3, 0.5]],
            [c3s, 'pointermove', 7, [1.4, 0.5]],
            [c3s, 'pointerup', 7, [1.6, 0.5]],
        ]);
        check('two-contact sequence sent', sA === 'sent', sA);
        await d.waitFor(`(${HAND}) !== ${JSON.stringify(mt0)}`, { timeout: 120000, label: 'hand rewritten under a foreign contact' }).catch(() => {});
        const mt1 = await handText();
        check('the owning drag still dropped', mt1 !== mt0, mt1);
        check('the 3♠ moved right past one card', slot3(mt1) >= 2, `slot ${slot3(mt1)} · ${mt1}`);
    }
    {
        // a second contact on the SAME element is refused the same way
        const mt1b = await handText();
        const sB = await touchSeq([
            [c3s, 'pointerdown', 7, [0.5, 0.5]],
            [c3s, 'pointermove', 7, [-0.6, 0.5]],
            [c3s, 'pointerdown', 9, [0.5, 0.9]],
            [c3s, 'pointermove', 9, [0.4, 0.9]],
            [c3s, 'pointerup', 9, [0.4, 0.9]],
            [c3s, 'pointermove', 7, [-1.6, 0.5]],
            [c3s, 'pointerup', 7, [-1.8, 0.5]],
        ]);
        check('same-element two-contact sequence sent', sB === 'sent', sB);
        await d.waitFor(`(${HAND}) !== ${JSON.stringify(mt1b)}`, { timeout: 120000, label: 'hand rewritten after a same-element second contact' }).catch(() => {});
        const mt2 = await handText();
        check('the owning drag dropped at its own release', slot3(mt2) === 0, `slot ${slot3(mt2)} · ${mt2}`);
        check('the card stayed face down — the refused contact never reached respond', /rank: 3, suit: Suit::Spades, face: Face::Down/.test(mt2), mt2);
    }
    {
        // pointercancel resolves the gesture; a different pointer owns the next
        const sC = await touchSeq([
            [c3s, 'pointerdown', 7, [0.5, 0.5]],
            [c3s, 'pointermove', 7, [-0.4, 0.5]],
            [c3s, 'pointercancel', 7, [-0.4, 0.5]],
        ]);
        check('cancel sequence sent', sC === 'sent', sC);
        // a cancel still drops at the last point, wait out its write so
        // the next press's `respond` doesn't race the splice
        await quiesce().catch(() => {});
        const downN = ((await handText()).match(/face = Face::Down/g) ?? []).length;
        const sC2 = await touchSeq([
            [oth, 'pointerdown', 9, [0.5, 0.5]],
            [oth, 'pointerup', 9, [0.5, 0.5]],
        ]);
        check('a different pointer pressed', sC2 === 'sent', sC2);
        await quiesce().catch(() => {});
        const mt3 = await handText();
        const downN2 = (mt3.match(/face = Face::Down/g) ?? []).length;
        check("a different pointer's press still reaches respond after a cancel", downN2 === downN + 1, mt3);
    }
    lap('multi-touch done');

    // ---- Walk on Stars: `x` is a Vary leaf ---------------------------------
    await d.openPage('wost-guide', { listed: true, timeout: 120000 });
    await quiesce();
    await d.waitFor(`document.querySelectorAll('.cardpin[data-scene="fig4"] .vizpoke[title="x"]').length === 1`, { timeout: 120000, label: 'fig4 point region' });
    const fig4Text = () => ev(`__lit.cards.find((c) => c.text.includes('let fig4')).text.match(/let fig4 = [^\\n]*/)[0]`);
    const f0 = await fig4Text();
    check('fig4 starts at (90, 130)', f0 === 'let fig4 = Fig4 { x = 90.0, y = 130.0 };', f0);
    // drag the point ~60px right and ~30px down in page space (the frame is 1 page px per world unit);
    // one move, every queued move and the release each buy a Vary solve
    const sent4 = await gesture('.cardpin[data-scene="fig4"] .vizpoke[title="x"]', [[0.5, 0.5], [3.5, 2.0]]);
    check('fig4 drag sent', sent4 === 'sent', sent4);
    await d.waitFor(`__lit.cards.find((c) => c.text.includes('let fig4')).text.match(/let fig4 = [^\\n]*/)[0] !== ${JSON.stringify(f0)}`, { timeout: 120000, label: 'fig4 rewritten (Vary solves on a debug wasm)' }).catch(() => {});
    await quiesce().catch(() => {});
    const f1 = await fig4Text();
    const m = /x = ([\d.]+), y = ([\d.]+)/.exec(f1);
    check('dragging x rewrites fig4 with the point under the pointer', !!m && Number(m[1]) > 120 && Number(m[1]) < 200 && Number(m[2]) < 130 && Number(m[2]) > 70, f1);
    lap('fig4 done');

    const errs = d.consoleErrors.filter((e) => !/favicon|127\.0\.0\.1:7347|\/src\/bundle\.ts/i.test(e));
    check('no console errors', !errs.length, errs.slice(0, 2).join(' | '));
} finally {
    await d.close();
    closeVite();
}
process.exitCode = ok ? 0 : 1;
