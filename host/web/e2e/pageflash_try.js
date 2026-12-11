// Page-nav flash: turning between two pages must never show the bare
// sheet. The outgoing page's painted surfaces (canvas layers, DOM
// cards, the game display's last frame) stay up until the incoming
// page has landed, then swap in one beat.
//
// Hops between two `use game` pages (the slide visuals ARE the shared
// LittleJS display) via both nav paths: the switcher's openPage and
// the in-game `game::link` arrow (game.hold('arrowright')). A frame
// where every surface is empty at once (no DOM cards, no doc layers,
// no display) is the blank beat this guards.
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

try {
    await d.navigate(BASE);
    await d.waitFor('window.__lit && __lit.doc && __lit.engine', { timeout: 240000 });
    await d.waitFor(`(__lit.pages || []).some((p) => (p.name === 'mel-1' || p.name.endsWith('/mel-1')))`, {
        timeout: 60000,
        label: 'mel seeded',
    });
    await d.openPage('mel-1', { listed: true });
    // A slide page's dominant surface is its running game display,
    // wait for frames before starting, so the probe measures a nav
    // between two live pages, not a boot straggler.
    await d
        .waitFor(`__lit.game.on() && __lit.game.frames() > 5`, { timeout: 90000 })
        .catch(() => console.log('  (game session did not start — continuing)'));
    // settle: every prose card baked (proseBmp only holds clean typesets)
    await d.holds(`__lit.cards.filter((c) => c.kind === 'prose').every((c) => !!__lit.proseBmp?.[c.id])`, { timeout: 10000 });

    // Two samplers: rAF (~16ms) for the DOM/canvas read, plus a
    // setTimeout(0) poll (~4ms clamped), a display hide→show that fits
    // inside one frame still counts, so sample tighter than vsync.
    await ev(`(() => {
        window.__probe = [];
        window.__probeOn = true;
        const sample = () => {
            const gr = document.getElementById('littlejs-root');
            const r = {
                t: performance.now(),
                doc: __lit.doc?.name?.() ?? '',
                cards: document.querySelectorAll('.cards > .card').length,
                prose: document.querySelectorAll('.cards .proseimg').length,
                gameOn: !!__lit.game?.on?.(),
                grVis: !!gr && getComputedStyle(gr).display !== 'none',
                layers: -1,
            };
            __probe.push(r);
            __lit.engine?.api
                .layerTree()
                .then((t) => (r.layers = (t.layers || []).length))
                .catch(() => {});
        };
        const raf = () => {
            if (!window.__probeOn) return;
            sample();
            requestAnimationFrame(raf);
        };
        const poll = () => {
            if (!window.__probeOn) return;
            sample();
            setTimeout(poll, 0);
        };
        requestAnimationFrame(raf);
        setTimeout(poll, 0);
        return true;
    })()`);

    const hops = 6;
    for (let i = 0; i < hops; i++) {
        const target = i % 2 === 0 ? 'mel-2' : 'mel-1';
        // The real slide-nav paths: mel-1 passes `keys=false` (arrows
        // aim the drum) so its › chevron is a click at x≥944,y∈340-430;
        // mel-2's ← arrow is a `game::link` hop. Both run the session's
        // own link path — stopGame + openPage + startGame, same as a
        // user. openPage exercises the switcher path when no session
        // is up.
        if (await ev(`__lit.game.on()`)) {
            if (i % 2 === 0)
                await ev(`(() => {
                    __lit.game.queue({ kind: 'mouse_down', x: 980, y: 385, button: 0 });
                    __lit.game.queue({ kind: 'mouse_up', x: 980, y: 385, button: 0 });
                })()`);
            else
                await ev(`(() => { __lit.game.hold('arrowleft'); __lit.game.release('arrowleft'); })()`);
        } else {
            await ev(`__lit.openPage('${target}')`);
        }
        await d.waitFor(`__lit.doc.name() === '${target}'`, { timeout: 40000 });
        // Don't settle the game session fully between hops, real
        // navigation doesn't wait for it either; the probe cares
        // about the in-flight window.
        await elapse(250, 'the probe samples the in-flight window after each hop — time is the measurement');
    }
    await ev(`window.__probeOn = false`);

    const probe = await ev(`window.__probe`);
    console.log(`  sampled ${probe.length} frames over ${hops} hops`);
    // A "blank beat" = a sample where the displayed page carries nothing:
    // no rendered card overlays and a compositor holding paper alone
    // (layerTree resolves a tick late, a -1 layer row just means the
    // probe outran the drain, it's not blankness by itself).
    const blanks = probe.filter((r) => r.cards === 0 && r.layers <= 1 && r.layers !== -1);
    const cardDips = probe.filter((r) => r.cards === 0);
    // Game-display gap: both pages are `use game`, so the display, a
    // running session's frames or the outgoing one's held last frame,
    // must cover the whole window between hop request and settle.
    // Samples where it's hidden mid-nav are the page-turn blank.
    const gameGaps = probe.filter((r) => !r.gameOn && !r.grVis);
    console.log(
        `  samples: 0-cards=${cardDips.length} paper-only=${blanks.length} game-display-hidden=${gameGaps.length}`,
    );
    if (blanks.length) console.log('  blank frames:', JSON.stringify(blanks.slice(0, 8)));
    if (gameGaps.length) console.log('  gap frames:', JSON.stringify(gameGaps.slice(0, 8)));
    check('no blank-page beat during page turns', blanks.length === 0);
    check('DOM card set never empties mid-turn', cardDips.length === 0);
    check('game display never hidden mid-turn (old frame holds until the next lands)', gameGaps.length === 0);
} catch (e) {
    console.log('  FAIL', e.message);
    ok = false;
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
