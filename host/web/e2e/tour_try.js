// `use host` driver sessions: a mimas program steers the chrome.
// Covers the channel both ways (commands out (say/go/focus/insert/
// press/spot/portal) and host state in (page/mode/focused)) plus
// the endings: the script finishing, a real Esc, and the quit button.
import { readFileSync } from 'node:fs';
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

// Drives: narrate → navigate to a fresh page → focus its code card →
// insert a line → ring it → flip mode with a real-dispatch Tab →
// report host state → finish (which stops the session itself).
const DRIVER = `use game;
use host;
let t = 0.0s;
let step = 0;
while !game::quitting() && step < 90 {
    t += game::input().dt;
    if step == 0 {
        host::say("boot");
        if t > 0.2s { step = 1; t = 0.0s; }
    } else if step == 1 {
        host::go("zz-tour-card");
        if host::page() == "zz-tour-card" { step = 2; t = 0.0s; }
        if t > 10.0s { host::say("nav-timeout"); step = 90; }
    } else if step == 2 {
        host::focus(0);
        if host::focused() == 0 { step = 3; }
        if t > 10.0s { host::say("focus-timeout"); step = 90; }
    } else if step == 3 {
        host::insert("let q = 6 * 7;");
        step = 4; t = 0.0s;
    } else if step == 4 {
        host::spot(0);
        host::say("typed");
        if t > 0.3s { step = 5; t = 0.0s; }
    } else if step == 5 {
        host::press("tab");
        if host::mode() == "draw" { step = 6; t = 0.0s; }
        if t > 5.0s { host::say("tab-timeout"); step = 90; }
    } else if step == 6 {
        host::say(f"on {host::page()} cards={host::cards()}");
        step = 7; t = 0.0s;
    } else if step == 7 {
        if t > 0.5s { step = 90; }
    } else {
        step = 90;
    }
    game::yield_frame();
}
`;

// Observes the user's real keys — stays up until 'x' lands, then
// finishes on its own.
const LISTENER = `use game;
use host;
let heard = "";
while !game::quitting() && heard == "" {
    host::say("press x");
    for ev in game::events() {
        match ev {
            Ev::KeyDown { key } => { if key == "x" { heard = key; } },
            _ => {},
        }
    }
    game::yield_frame();
}
host::say("heard x");
game::yield_frame();
`;

try {
    await d.boot(BASE);
    // the tour walks to bundle pages (help, pong, tour-mimas), the dev
    // mint must have landed them
    await d.waitForBundle({ names: ['help', 'pong', 'tour-mimas'] });

    // ---- driver session: commands out, state in, self-terminate ----
    await ev(`__lit.tour.start(${JSON.stringify(DRIVER)})`);
    await d.waitFor(`__lit.tour.on()`, { timeout: 15000, label: 'driver up' });
    await d.waitFor(`__lit.tour.say() === 'boot'`, { timeout: 5000, label: 'say' });
    check('say reaches the overlay', true);

    await d.waitFor(`__lit.doc.name() === 'zz-tour-card'`, { timeout: 15000, label: 'go navigated' });
    check('host::go opened the page', true);

    await d.waitFor(`__lit.tour.say() === 'typed'`, { timeout: 15000, label: 'insert done' });
    const cardText = await ev(`__lit.cards[0]?.text ?? ''`);
    check('host::insert typed into the card', cardText.includes('let q = 6 * 7;'), JSON.stringify(cardText));
    check('host::spot ringed card 0', (await ev(`__lit.tour.spot()`)) === 0);
    check('spot ring rendered', !!(await ev(`document.querySelector('.tourspot')`)));

    await d.waitFor(`__lit.mode === 'draw'`, { timeout: 8000, label: 'press(tab) flipped mode' });
    check('host::press hit the real dispatch', true);

    await d.waitFor(`(__lit.tour.say() ?? '').startsWith('on zz-tour-card cards=')`, {
        timeout: 8000,
        label: 'queries read the host snapshot',
    });
    check('host::page/cards report live state', true);

    // the script's end ends the session, overlay goes away
    await d.waitFor(`!__lit.tour.on()`, { timeout: 8000, label: 'script end stops the driver' });
    check('finished driver cleans itself up', true);
    check('overlay gone with it', !(await ev(`document.querySelector('.tourbar')`)));

    // ---- key observation: a real press advances a waiting step ----
    await ev(`__lit.tour.start(${JSON.stringify(LISTENER)})`);
    await d.waitFor(`__lit.tour.say() === 'press x'`, { timeout: 10000, label: 'listener up' });
    await d.key('x');
    await d.waitFor(`!__lit.tour.on()`, { timeout: 8000, label: 'heard x, finished' });
    check('real keydown reaches the driver as an event', true);

    // ---- esc exit hatch ----
    // Esc unwinds outermost-first: a focused editor (the driver's
    // host::focus(0) above left one) claims it before the tour layer.
    // Blur first so this press is the tour's.
    await ev(`__lit.tour.start(${JSON.stringify(LISTENER)})`);
    await d.waitFor(`__lit.tour.on()`, { timeout: 10000, label: 'listener up again' });
    await ev(`document.activeElement?.blur?.()`);
    await d.waitFor(`!document.activeElement?.closest('.cm-editor')`, { timeout: 3000, label: 'editor blurred' });
    await d.key('Escape');
    await d.waitFor(`!__lit.tour.on()`, { timeout: 5000, label: 'esc stops the tour' });
    check('esc exits a running driver', true);

    // ---- the real tour.lina: one linear walk (afedabe) ----
    // cards → code typed live → a game → ink, acked beat by beat; esc
    // mid-walk ends it and leaves the visitor somewhere presentable.
    const TOUR = readFileSync(new URL('../games/tour.lina', import.meta.url), 'utf8');
    const sayHas = (frag, label, timeout = 15000) =>
        d.waitFor(`(__lit.tour.say() ?? '').includes(${JSON.stringify(frag)})`, { timeout, label });
    await ev(`__lit.tour.start(${JSON.stringify(TOUR)})`);
    await sayHas('endless sheet', 'tour opens with the welcome line');
    check('tour opens with the welcome beat', true);

    // narration no longer autofades, a read beat used to advance on a
    // 6.5s timer; now it waits for an ack. The line must still be up
    // past the old deadline, then a real ⏎ moves on.
    await elapse(7000, 'the old auto-fade deadline was 6.5s — the line must outlive it');
    check('narration persists past the old fade', ((await ev(`__lit.tour.say()`)) ?? '').includes('endless sheet'));
    await d.key('Enter');
    await sayHas('first: cards', '⏎ advances the beat');
    check('key ack moves the tour on', true);

    // host::go("help"), the tour walks to a page full of cards and
    // rings card 0
    await d.waitForPage('help', { timeout: 20000 });
    check('the tour walks to help', true);
    await sayHas('each box on a page is a card', 'cards beat');
    check('host::spot rings a card', await d.holds(`!!document.querySelector('.tourspot')`, { timeout: 5000 }));
    await d.key('Enter');
    await sayHas('top bar', 'move-a-card beat');
    // a click on the bar acks too
    await d.clickQuery(`document.querySelector('.tourbar')`);
    await sayHas('double-click empty paper', 'bar click acks');
    check('clicking the bar acks too', true);

    // ⏎ on the code beat walks to the visitor's scratch page, then the
    // driver types a live scene into card 0 piece by piece
    await d.key('Enter');
    await sayHas('now code', 'code beat');
    await d.key('Enter');
    await d.waitForPage('scratch', { timeout: 30000 });
    check('⏎ on the code beat opens scratch', true);
    await sayHas('a live scene', 'typing finished', 30000);
    const typed = await ev(`__lit.cards[0]?.text ?? ''`);
    check('host::insert typed the live scene', typed.includes('fn live_orbit()') && typed.includes('let size = 40.0px;'), JSON.stringify(typed.slice(0, 120)));

    // a game: the driver walks to pong and presses g for you
    await d.key('Enter');
    await d.waitForPage('pong', { timeout: 20000 });
    await d.waitFor(`__lit.game.on()`, { timeout: 20000, label: 'host::press("g") started pong' });
    check('the tour runs pong with a real g', true);
    await sayHas('arrow keys move your paddle', 'play beat');
    await d.key('Enter');
    await d.waitFor(`!__lit.game.on()`, { timeout: 15000, label: 'host::press("escape") stopped pong' });
    check('…and stops it with a real esc', true);

    // ink: back on scratch, tab hands you the pen
    await d.waitForPage('scratch', { timeout: 20000 });
    await d.waitFor(`__lit.mode === 'draw'`, { timeout: 15000, label: 'host::press("tab") → draw mode' });
    await sayHas('draw something', 'ink beat');
    check('the tour flips to the pen', true);

    // esc mid-tour: the session ends and the visitor lands on help.
    // (A still-focused scratch editor would take the first esc (the
    // outermost-first unwind) so blur it: this press is the tour's.)
    await ev(`document.activeElement?.blur?.()`);
    await d.waitFor(`!document.activeElement?.closest('.cm-editor')`, { timeout: 3000, label: 'editor blurred' });
    await d.key('Escape');
    await d.waitFor(`!__lit.tour.on()`, { timeout: 5000, label: 'esc leaves the tour' });
    check('esc stops the tour mid-walk', true);
    // Esc requests `game::quitting()` rather than yanking the slot, so
    // tour.lina's exit block (`if !w.done { … host::go("help") }`)
    // runs in the session's final frame, the visitor lands on help,
    // not the half-typed scratch page.
    check('esc mid-tour lands on help', await d.holds(`__lit.doc?.name?.() === 'help'`, { timeout: 10000 }), `on ${await ev('__lit.doc?.name?.()')}`);
} catch (e) {
    console.log('  FAIL', e.message);
    console.log('  status:', await ev(`__lit.status`));
    console.log('  say:', await ev(`__lit.tour.say()`));
    console.log('  page:', await ev(`__lit.doc?.name()`), 'tour on:', await ev(`__lit.tour.on()`), 'err:', await ev(`__lit.tour.err?.()`));
    ok = false;
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
