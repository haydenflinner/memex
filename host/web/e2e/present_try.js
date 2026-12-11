// Present mode. A deck is a page with `slide` frames; presenting fits
// one frame to the screen behind a veil, builds reveal the frame's
// cards one press at a time, notes ride the HUD, the overview is the
// deck, and esc puts the camera and the chrome back. Dragging a frame
// carries its cards (same delta) and leaves other slides alone.
// r[verify app.present]
// r[verify app.present.link]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const state = () => ev(`JSON.stringify(__lit.present.state())`).then(JSON.parse);
const rectOf = (id) => ev(`(() => { const r = document.querySelector('.card[data-card-id="${id}"]')?.getBoundingClientRect(); return r ? JSON.stringify({ l: r.left, t: r.top, w: r.width, h: r.height }) : 'null'; })()`).then(JSON.parse);
const opacityOf = (id) => ev(`getComputedStyle(document.querySelector('.card[data-card-id="${id}"]')).opacity`);
try {
    await d.boot(BASE, { bundle: true });
    await ev(`__lit.openPage('deck-try')`);
    await d.waitFor(`__lit.doc?.name?.() === 'deck-try'`, { timeout: 60000, label: 'deck page open' });
    // a fresh page starts with a card or two, the deck is built from nothing
    await ev(`(() => { for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id); __lit.doc.dirty(); __lit.syncCards(); })()`);
    check('no slides yet: present refuses with a hint', await ev(`(__lit.present.enter(), __lit.status)`).then((s) => /no slides/.test(s)), await ev(`__lit.status`));

    //, two slides, built by hand,
    await ev(`__lit.present.newSlide(); __lit.present.newSlide()`);
    const slides = await ev(`JSON.stringify(__lit.present.slides())`).then(JSON.parse);
    check('two slide frames, in order', slides.length === 2);
    const frames = await ev(`JSON.stringify(__lit.cards.filter((c) => c.kind === 'slide').map((c) => ({ id: c.id, x: c.x, y: c.y, w: c.w, h: c.h, text: c.text })))`).then(JSON.parse);
    const f1 = frames.find((f) => f.id === slides[0]);
    const f2 = frames.find((f) => f.id === slides[1]);
    check('frames are 16:9 at 1280×720, the second under the first', f1.w === 1280 && f1.h === 720 && f2.y > f1.y + 700, JSON.stringify(frames));
    // slide 1: a title + two bullets that build; slide 2: a live code card
    await ev(`(() => {
        const d = __lit.doc;
        d.spliceCard(${JSON.stringify(f1.id)}, 0, ${JSON.stringify(f1.text)}.length, 'Intro\\nbuild\\nnotes:\\nsay hello to the room');
        window.__m1 = d.addCard(${f1.x + 60}, ${f1.y + 80}, 900, 'prose', '= Nina\\n\\nA page is a program.');
        window.__m2 = d.addCard(${f1.x + 60}, ${f1.y + 300}, 900, 'prose', 'Second bullet, typeset.');
        window.__m3 = d.addCard(${f2.x + 60}, ${f2.y + 80}, 700, 'code', 'let answer = 41 + 1');
        d.dirty(); __lit.syncCards(); __lit.kick();
    })()`);
    await sleep(800);
    const camBefore = await ev(`JSON.stringify([__lit.zoom, __lit.pan])`);

    //, enter,
    await ev(`__lit.present.enter()`);
    await sleep(700); // the glide
    let st = await state();
    check('presenting slide 1 of 2 at step 0', st && st.i === 0 && st.step === 0 && st.n === 2, JSON.stringify(st));
    check('the veil is up with a hole', !!(await ev(`!!document.querySelector('.presentveil')`)) && !!(await ev(`__lit.present.hole()`)));
    const hole = await ev(`JSON.stringify(__lit.present.hole())`).then(JSON.parse);
    const dom = await rectOf(f1.id);
    check('the hole is the frame on screen', Math.abs(hole.l - dom.l) < 3 && Math.abs(hole.t - dom.t) < 3 && Math.abs(hole.w - dom.w) < 3, JSON.stringify([hole, dom]));
    const vw = await ev(`innerWidth`);
    const vh = await ev(`innerHeight`);
    const cv = await ev(`JSON.stringify(document.querySelector('canvas').getBoundingClientRect().toJSON())`).then(JSON.parse);
    check('the frame fills the canvas (height-bound, 36 px margin + the HUD)', dom.w <= cv.width && dom.h <= cv.height && (dom.w >= cv.width - 80 || dom.h >= cv.height - 130), JSON.stringify([dom, cv]));
    check('chrome is off and the card bars are gone', (await ev(`!!document.querySelector('.shell.presenting') && !document.querySelector('.shell.presenting .cardbar:not([style*="display: none"])') || getComputedStyle(document.querySelector('.cardbar') ?? document.body).display === 'none'`)) === true);
    check('builds: both bullets hidden before the first press', (await opacityOf(await ev('__m1'))) === '0' && (await opacityOf(await ev('__m2'))) === '0');
    await d.key('ArrowRight');
    await sleep(400);
    check('→ reveals the first bullet only', (await opacityOf(await ev('__m1'))) === '1' && (await opacityOf(await ev('__m2'))) === '0');
    await d.key('ArrowRight');
    await sleep(400);
    st = await state();
    check('→ reveals the second; still slide 1', (await opacityOf(await ev('__m2'))) === '1' && st.i === 0 && st.step === 2);
    await d.key('n');
    await sleep(100);
    check('n shows the speaker notes', /say hello to the room/.test(await ev(`document.querySelector('.phnotes')?.textContent ?? ''`)));
    await d.key('ArrowRight');
    await sleep(700);
    st = await state();
    check('→ past the last build goes to slide 2', st.i === 1 && st.step === 0, JSON.stringify(st));
    const dom2 = await rectOf(f2.id);
    check('…and the camera flew to it', dom2.t > -3 && dom2.t < vh && dom2.w > vw * 0.6, JSON.stringify(dom2));
    // present mode shows the reader's face: code cards are off while
    // presenting (`showCode`, app.face.show-code.default)
    check('the code card on slide 2 is hidden while presenting', !(await ev(`!!document.querySelector('.card[data-card-id="' + __m3 + '"]')`)));
    await d.key('ArrowLeft');
    await sleep(700);
    st = await state();
    check('← returns to slide 1 fully built', st.i === 0 && st.step === 2, JSON.stringify(st));
    await d.key('o');
    await sleep(700);
    st = await state();
    const [o1, o2] = [await rectOf(f1.id), await rectOf(f2.id)];
    check('o is the overview: both frames on screen, no veil', st.overview && o1.t >= -3 && o2.t + o2.h <= vh + 3 && !(await ev(`!!document.querySelector('.presentveil')`)), JSON.stringify([o1, o2]));
    await d.key('ArrowRight');
    await sleep(700);
    check('→ from the overview returns to the slide', !(await state()).overview);
    await d.key('Escape');
    await sleep(100);
    check('esc leaves present mode', (await state()) === null);
    check('…and the camera is back where it was', (await ev(`JSON.stringify([__lit.zoom, __lit.pan])`)) === camBefore);

    // A frame moves its cards. Card bars show in page edit.
    if ((await ev(`__lit.mode`)) !== 'edit') await ev(`__lit.cmd.run('mode.toggle')`);
    await d.waitFor(`!!document.querySelector('.card[data-card-id="${f1.id}"] .cardbar .grip')`, { timeout: 10000, label: 'the frame card bar' });
    const posOf = (id) => ev(`JSON.stringify((({ x, y }) => ({ x, y }))(__lit.cards.find((c) => c.id === ${JSON.stringify(id)})))`).then(JSON.parse);
    const [m1, m2, m3] = [await ev('__m1'), await ev('__m2'), await ev('__m3')];
    const before = { f1: await posOf(f1.id), m1: await posOf(m1), m2: await posOf(m2), m3: await posOf(m3), f2: await posOf(f2.id) };
    // A drag on the frame's cardbar grip: pointerdown on the bar, then
    // move/up (CardDrag tracks the pointer 1:1 in plane units).
    const grab = await ev(`(() => {
        const bar = document.querySelector('.card[data-card-id="${f1.id}"] .cardbar');
        const g = bar.querySelector('.grip').getBoundingClientRect();
        const cx = g.x + g.width / 2, cy = g.y + g.height / 2;
        const ev = (type, x, y) => bar.dispatchEvent(new PointerEvent(type, { clientX: x, clientY: y, pointerId: 1, bubbles: true, button: 0, buttons: type === 'pointerup' ? 0 : 1 }));
        window.__bar = { ev, cx, cy };
        ev('pointerdown', cx, cy);
        return true;
    })()`);
    const z = await ev(`__lit.zoom`);
    const [sx, sy] = [120, 90]; // plane px
    await ev(`(() => { const b = window.__bar; b.ev('pointermove', b.cx + ${sx * z} / 2, b.cy + ${sy * z} / 2); b.ev('pointermove', b.cx + ${sx * z}, b.cy + ${sy * z}); b.ev('pointerup', b.cx + ${sx * z}, b.cy + ${sy * z}); })()`);
    await sleep(300);
    const after = { f1: await posOf(f1.id), m1: await posOf(m1), m2: await posOf(m2), m3: await posOf(m3), f2: await posOf(f2.id) };
    const delta = (a, b) => [Math.round((b.x - a.x) * 100) / 100, Math.round((b.y - a.y) * 100) / 100];
    const df = delta(before.f1, after.f1);
    check('grab: the frame moved', grab === true && (df[0] !== 0 || df[1] !== 0), JSON.stringify(df));
    check('the frame carries both of its cards by the same delta', JSON.stringify(delta(before.m1, after.m1)) === JSON.stringify(df) && JSON.stringify(delta(before.m2, after.m2)) === JSON.stringify(df), JSON.stringify([df, delta(before.m1, after.m1), delta(before.m2, after.m2)]));
    check('cards of the other slide stay put', JSON.stringify(before.m3) === JSON.stringify(after.m3) && JSON.stringify(before.f2) === JSON.stringify(after.f2), JSON.stringify([before.m3, after.m3]));

    // Deep link: `#/name?slide=N` presents from slide N (1-based),
    // and the URL names the slide while a talk is on it.
    const link = (n) => ev(`location.hash = '#/deck-try?slide=${n}'`);
    await link(2);
    await sleep(900);
    st = await state();
    check('#/deck-try?slide=2 presents slide 2 (1-based: index 1)', st && st.i === 1 && st.step === 0, JSON.stringify(st));
    check('…and the URL carries the slide while presenting', /\?slide=2$/.test(await ev(`location.hash`)), await ev(`location.hash`));
    await d.key('Escape');
    await sleep(900);
    check('esc leaves; the URL drops the slide', (await state()) === null && !/slide=/.test(await ev(`location.hash`)), await ev(`location.hash`));
    // wait for the report itself, not a fixed time: the hash change
    // re-resolves the page before it can say there is no such slide
    await link(9);
    const s9 = await d.settle(`String(__lit.status ?? '')`, (t) => /no slide 9/.test(t), { timeout: 10000 });
    check('an out-of-range slide lands on the page and reports, no talk', (await state()) === null && /no slide 9/.test(s9), s9);
    await link(0);
    const s0 = await d.settle(`String(__lit.status ?? '')`, (t) => /no slide 0/.test(t), { timeout: 10000 });
    check('slide=0 reports too', (await state()) === null && /no slide 0/.test(s0), s0);
    await link(1);
    await sleep(900);
    st = await state();
    check('#/deck-try?slide=1 presents the first slide', st && st.i === 0, JSON.stringify(st));
    await d.key('Escape');
    await sleep(300);
} catch (e) {
    ok = false;
    console.log('  FAIL threw —', e?.stack ?? e);
} finally {
    await d.close();
    await closeVite();
}
console.log(`exit=${ok ? 0 : 1}`);
process.exit(ok ? 0 : 1);
