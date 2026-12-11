// Presenter console. A window opened on the same page with `?presenter`
// mirrors the talk over a BroadcastChannel: the podium posts
// `{page, i, step}` on every move, a mid-talk console asks and gets a
// reply, `{i: -1}` says the talk ended. A same-origin `about:blank`
// iframe is a second BroadcastChannel context in one tab, so both the
// podium's posts and the console's receives are testable without two
// windows.
// r[verify app.present.second]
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

try {
    await d.boot(BASE, { bundle: true });
    await d.openPage('deck-p2');
    // a fresh page starts with a card or two — clear so slide builds
    // count only what this test adds
    await ev(`(() => { for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id); __lit.doc.dirty(); __lit.syncCards(); })()`);
    // two slides: one builds a card and carries notes, one is the "next"
    await ev(`__lit.present.newSlide(); __lit.present.newSlide()`);
    const slides = await ev(`JSON.stringify(__lit.present.slides())`).then(JSON.parse);
    const frames = await ev(`JSON.stringify(__lit.cards.filter((c) => c.kind === 'slide').map((c) => ({ id: c.id, x: c.x, y: c.y, text: c.text })))`).then(JSON.parse);
    const f1 = frames.find((f) => f.id === slides[0]);
    const f2 = frames.find((f) => f.id === slides[1]);
    await ev(`(() => {
        const d = __lit.doc;
        d.spliceCard(${JSON.stringify(f1.id)}, 0, ${JSON.stringify(f1.text)}.length, 'Intro\\nbuild\\nnotes:\\nsay hello to the room');
        d.addCard(${f1.x + 60}, ${f1.y + 80}, 900, 'prose', 'first build card');
        d.spliceCard(${JSON.stringify(f2.id)}, 0, ${JSON.stringify(f2.text)}.length, 'Second\\nnotes:\\nthen this');
        d.dirty(); __lit.syncCards(); __lit.kick();
    })()`);
    await sleep(500);
    const docId = await ev(`__lit.doc.id`);

    // the podium side: an iframe-channel collects what presenting posts
    await ev(`(() => {
        const f = document.createElement('iframe');
        f.src = 'about:blank';
        document.body.appendChild(f);
        window.__msgs = [];
        const ch = new f.contentWindow.BroadcastChannel('nina-present');
        ch.onmessage = (e) => window.__msgs.push(e.data);
    })()`);
    const msgs = () => ev(`JSON.stringify(window.__msgs)`).then(JSON.parse);
    const got = (pred, ms = 5000) => d.holds(`window.__msgs.some((m) => ${pred})`, { timeout: ms });

    await ev(`__lit.present.enter()`);
    await d.waitFor(`__lit.present.state()?.i === 0`, { label: 'presenting slide 1' });
    check('podium posts {page, i:0, step:0} on enter', await got(`m.page === ${JSON.stringify(docId)} && m.i === 0 && m.step === 0`), JSON.stringify(await msgs()));

    await ev(`__lit.present.next()`);
    check('a build step posts step:1', await got(`m.i === 0 && m.step === 1`));
    await ev(`__lit.present.next()`);
    check('the next slide posts i:1', await got(`m.i === 1 && m.step === 0`));
    await ev(`__lit.present.exit()`);
    check('leaving posts {i: -1}', await got(`m.i === -1`));

    // the console side: this same tab reboots with `?presenter` and a
    // fresh page; a fake podium posts from the iframe context and the
    // console's DOM answers.
    await d.boot(BASE + '?presenter', { bundle: true });
    await d.openPage('deck-p3');
    await ev(`(() => { for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id); __lit.doc.dirty(); __lit.syncCards(); })()`);
    check('console idles with no talk live', await d.holds(`!!document.querySelector('.presenter .pridle')`));

    await ev(`__lit.present.newSlide(); __lit.present.newSlide()`);
    const slides2 = await ev(`JSON.stringify(__lit.present.slides())`).then(JSON.parse);
    const frames2 = await ev(`JSON.stringify(__lit.cards.filter((c) => c.kind === 'slide').map((c) => ({ id: c.id, x: c.x, y: c.y, text: c.text })))`).then(JSON.parse);
    const g1 = frames2.find((f) => f.id === slides2[0]);
    const g2 = frames2.find((f) => f.id === slides2[1]);
    await ev(`(() => {
        const d = __lit.doc;
        d.spliceCard(${JSON.stringify(g1.id)}, 0, ${JSON.stringify(g1.text)}.length, 'Opening\\nnotes:\\nwelcome them');
        d.spliceCard(${JSON.stringify(g2.id)}, 0, ${JSON.stringify(g2.text)}.length, 'The Turn');
        d.dirty(); __lit.syncCards(); __lit.kick();
    })()`);
    await sleep(500);
    const docId2 = await ev(`__lit.doc.id`);
    // a post from the iframe context is a "podium" to the console
    const postMsg = (m) => ev(`(() => {
        if (!window.__ch) {
            const f = document.createElement('iframe');
            f.src = 'about:blank';
            document.body.appendChild(f);
            window.__ch = new f.contentWindow.BroadcastChannel('nina-present');
        }
        window.__ch.postMessage(${JSON.stringify(m)});
    })()`);

    await postMsg({ page: docId2, i: 0, step: 0, overview: false, t0: Date.now() });
    await sleep(500);
    check('console shows the slide title', await d.holds(`document.querySelector('.presenter .prtitle')?.textContent === 'Opening'`));
    check('console shows the notes', await ev(`document.querySelector('.presenter .prnotes')?.textContent`).then((t) => t?.includes('welcome them')), await ev(`document.querySelector('.presenter .prnotes')?.textContent`));
    check('console previews the next slide', await ev(`document.querySelector('.presenter .prnext')?.textContent`).then((t) => t?.includes('The Turn')), await ev(`document.querySelector('.presenter .prnext')?.textContent`));

    await postMsg({ page: docId2, i: 1, step: 0, overview: false, t0: Date.now() });
    await sleep(400);
    check('console follows to slide 2', await ev(`document.querySelector('.presenter .prtitle')?.textContent`).then((t) => t === 'The Turn'));

    // a post for a different page is ignored
    await postMsg({ page: 'someone-elses-page', i: 0, step: 0, t0: Date.now() });
    await sleep(400);
    check('other pages stay ignored', await ev(`document.querySelector('.presenter .prtitle')?.textContent`).then((t) => t === 'The Turn'));

    await postMsg({ page: docId2, i: -1 });
    check('talk end idles the console again', await d.holds(`!!document.querySelector('.presenter .pridle')`));
} finally {
    await d.close().catch(() => {});
    await closeVite();
}
process.exit(ok ? 0 : 1);
