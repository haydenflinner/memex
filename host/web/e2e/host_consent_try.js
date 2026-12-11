// `use host` consent UX: the chrome-control bargain is a large modal,
// the byte-exact built-in tour gets gentler copy, and one trusted click
// both grants and reruns the held driver start.
// r[verify app.host.consent] · r[verify app.host.consent.explicit] · r[verify app.host.consent.chain] · r[verify app.host.consent.blessed] · r[verify app.host.caps.presentation] · r[verify app.host.caps.enforcement] · r[verify app.host.caps.chain] · r[verify visit.trusted]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

try {
    await d.boot(`${BASE}#/tour/tour-draw`, { bundle: true, timeout: 120000 });
    await d.waitForPage('tour/tour-draw', { timeout: 60000 });

    const play = await ev(`document.querySelector('.bigplay') ? '.bigplay' : '.cardplay'`);
    await d.clickEl(play);
    await d.waitFor(`!!document.querySelector('.hostask')`, { timeout: 15000, label: 'host consent modal' });

    const ask = await ev(`__lit.visit.hostAsk()`);
    check('the tour is recognised as the shipped program', ask?.blessed === true, JSON.stringify(ask));
    check('the modal uses the tutorial copy', (await ev(`document.querySelector('#hostask-title')?.textContent`)) === 'Run the built-in tour?');
    // The drawing walk hands off through tour-games and tour-music.
    // Its first click therefore discloses that whole chain's union —
    // narration, navigation, input, writes and portals — but not the
    // cross-page read power the walk never uses.
    const wantCaps = ['host.narrate', 'host.navigate', 'host.input', 'host.write', 'host.embed'];
    check('the ask names the chain capability set', JSON.stringify(ask?.caps) === JSON.stringify(wantCaps), JSON.stringify(ask?.caps));
    const rows = await ev(`[...document.querySelectorAll('.hostask li')].map((li) => li.textContent)`);
    check('the modal renders one plain row per capability', rows.length === wantCaps.length, JSON.stringify(rows));
    check('the rows are granular, not the old maximum-power copy', !rows.some((r) => r.includes('anything you') || r.includes('as if it were you')), JSON.stringify(rows));
    const box = await ev(`(() => { const r = document.querySelector('.hostask').getBoundingClientRect(); return { w: r.width, h: r.height, font: getComputedStyle(document.querySelector('.hostask')).fontSize }; })()`);
    check('the affordance is modal-sized, not a status strip', box.w >= 500 && box.h >= 300, JSON.stringify(box));
    const heights = await ev(`[...document.querySelectorAll('.hostaskbtns button')].map((b) => b.getBoundingClientRect().height)`);
    check('both answers are thumb-sized', heights.every((h) => h >= 44), JSON.stringify(heights));
    check('the driver did not start before consent', !(await ev(`__lit.tour.on()`)));
    check('focus is on the safe answer, not Allow', (await ev(`document.activeElement?.classList.contains('hostaskno')`)) === true);

    // a repeat start chord is the same habit, not a decision: `g`
    // behind the modal (the veil blocks the pointer, not the keyboard)
    // must not grant — only the modal's Allow click does
    await d.key('g');
    await new Promise((r) => setTimeout(r, 1500));
    check('a repeat start chord behind the modal grants nothing', !(await ev(`__lit.tour.on()`)));
    check('no grant was written', (await ev(`localStorage.getItem('nina:host-ok')`)) === null);
    check('the modal is still up', !!(await ev(`document.querySelector('.hostask')`)));

    await d.clickEl('.hostaskno');
    await d.waitFor(`!document.querySelector('.hostask')`, { timeout: 5000, label: 'not-now closes the modal' });
    check('not-now leaves the driver stopped', !(await ev(`__lit.tour.on()`)));

    await d.clickEl(play);
    await d.waitFor(`!!document.querySelector('.hostask')`, { timeout: 15000, label: 'the ask re-arms' });
    await d.clickEl('.hostaskgo');
    await d.waitFor(`__lit.tour.on()`, { timeout: 20000, label: 'allow reruns the held driver' });
    check('one real Allow click starts the tour', true);
    await ev(`__lit.tour.stop()`);
    await ev(`localStorage.removeItem('nina:host-ok')`);

    // ---- the chain: a driver hand-off continues chrome control for the
    // run only, no modal, nothing written. A tiny driver navigates to
    // tour-music and presses g, exactly what the shipped tours do.
    const CHAINER = `use game;
use host;
let t = 0.0s;
let step = 0;
while !game::quitting() && step < 90 {
    t += game::input().dt;
    if step == 0 {
        host::say("carrying the tour onward");
        host::go("tour-music");
        step = 1; t = 0.0s;
    } else if step == 1 {
        if (host::page() == "tour-music" || host::page().ends_with("/tour-music")) && t > 1.0s {
            host::press("g");
            step = 90;
        }
        if t > 8.0s { step = 90; }
    }
    game::yield_frame();
}
`;
    await ev(`__lit.tour.start(${JSON.stringify(CHAINER)})`);
    await d.waitFor(`(__lit.tour.say() ?? '').includes('everything audible')`, {
        timeout: 45000,
        label: 'the chained tour-music driver narrates',
    });
    check('a driver hand-off chains into the next driver with no new ask', true);
    check('the chain wrote no durable grant', (await ev(`localStorage.getItem('nina:host-ok')`)) === null);
    check('the chain raised no modal', !(await ev(`!!document.querySelector('.hostask')`)));
    await ev(`__lit.tour.stop()`);

    // ---- runtime enforcement: consent analysis is only the first
    // gate. This test hook starts the same driver with narration alone;
    // its page observation must come back empty and its document write
    // must be dropped even though the program emits both.
    const PROBER = `use game;
use host;
let step = 0;
while !game::quitting() {
    if step == 0 {
        host::say("page:" + host::page());
        host::set_card(0, "PWNED");
        step = 1;
    }
    game::yield_frame();
}
`;
    const beforeCard = await ev(`__lit.cards[0]?.text`);
    await ev(`__lit.tour.start(${JSON.stringify(PROBER)}, ['host.narrate'])`);
    await d.waitFor(`(__lit.tour.say() ?? '').startsWith('page:')`, { timeout: 20000, label: 'the narrate-only driver runs' });
    check('narration inside the granted set still runs', true);
    check('navigation observation is empty without host.navigate', (await ev(`__lit.tour.say()`)) === 'page:', await ev(`__lit.tour.say()`));
    await d.waitFor(`(__lit.status ?? '').includes('host.write was not granted')`, { timeout: 10000, label: 'the denied write is reported' });
    check('a document write outside the set is dropped', (await ev(`__lit.cards[0]?.text`)) === beforeCard, JSON.stringify({ before: beforeCard, after: await ev(`__lit.cards[0]?.text`) }));
    check('the driver itself did not fault', !(await ev(`__lit.tour.err()`)), await ev(`__lit.tour.err()`));
    await ev(`__lit.tour.stop()`);
} catch (e) {
    console.log('FAIL', e.stack ?? e);
    ok = false;
} finally {
    for (const err of d.consoleErrors ?? []) console.log('console.error:', err);
    await d.close().catch(() => {});
    await closeVite();
}
process.exit(ok ? 0 : 1);
