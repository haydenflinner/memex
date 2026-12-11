// Phone game consumption: at a phone viewport the app is a reader/player
// (mobile chrome, collapsed rail), a `use game` page gets the fat ▶,
// play jumps straight to fullscreen, and the stage letterboxes inside
// the phone screen.
//
//     node e2e/phone_games_try.js
import { Driver } from './drive.js';

const BASE = process.env.LIT_PROBE_BASE ?? 'http://localhost:5173/';
const d = await Driver.launch({ headless: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ok = true;
const check = (n, c, det = '') => {
    console.log(`  ${c ? 'ok' : 'FAIL'} ${n}${c ? '' : ` — ${det}`}`);
    if (!c) ok = false;
};

// The smallest legal game: a dark stage + a counter, ticked by the
// frame loop. `use game` is what lights the play affordances.
const SRC = `use game;

struct W { t: s }
let w = W { t = 0.0s };
while !game::quitting() {
    w = W { t = w.t + game::input().dt };
    game::rect(0.0px, 0.0px, 1280.0px, 720.0px, "#181818", "", 0.0px);
    game::text(60.0px, 80.0px, "phone game check", 42.0px, "#e0e0e0");
    game::yield_frame();
}
`;

const PAGE = 'phonetest-game';
let cardId = null;

try {
    // A real phone viewport: 390×844 CSS px (iPhone 14/15), mobile UA
    // traits so `max-width:640px` and any coarse-pointer paths match.
    await d.send('Emulation.setDeviceMetricsOverride', {
        width: 390, height: 844, deviceScaleFactor: 2, mobile: true,
    });
    await d.send('Emulation.setTouchEmulationEnabled', { enabled: true }).catch(() => {});

    // The devnet lands on the keeper's yard; pages mint only on the
    // local desk.
    await d.boot(`${BASE}?desk`);
    // Landing side-effects (connect → lens) can still flip state for a
    // moment after __lit exists, not a waitFor-able condition.
    await sleep(2000);
    check('phone viewport reads as mobile', (await d.eval('__lit.mobile')) === true);
    await d.eval(`__lit.mode = 'edit'`);

    // Author the game page: a fresh page carrying one code card.
    await d.eval(`__lit.openPage(${JSON.stringify(PAGE)})`);
    await d.waitFor(`__lit.doc && __lit.doc.name() === ${JSON.stringify(PAGE)}`, {
        timeout: 15000,
        label: 'game page open',
    });
    cardId = await d.eval(`(() => {
        const id = __lit.doc.addCard(60, 120, 700, 'code', ${JSON.stringify(SRC)});
        __lit.doc.dirty(); __lit.syncCards(); return id;
    })()`);
    await d.waitFor(`document.querySelector('.mobplay')`, { timeout: 10000, label: 'fat play mounted' });
    check('fat play button shows on a game page', true);

    await d.eval(`document.querySelector('.mobplay').click()`);
    await d.waitFor(`__lit.game.on()`, { timeout: 30000, label: 'game session up' });
    check('game session started from the phone play', true);
    await d.waitFor(`__lit.game.fs()`, { timeout: 10000, label: 'fullscreen game' });
    check('play carried to fullscreen on the phone', true);

    // The stage letterboxes inside the phone screen, mounted, visible,
    // and not wider than the viewport.
    const stage = await d.eval(`(() => {
        const cv = [...document.querySelectorAll('canvas')].find((c) => {
            const r = c.getBoundingClientRect();
            return r.width > 50 && r.height > 50;
        });
        if (!cv) return null;
        const r = cv.getBoundingClientRect();
        return { w: r.width, h: r.height, x: r.x, y: r.y };
    })()`);
    check('game stage is on screen', !!stage, JSON.stringify(stage));
    if (stage) {
        check(
            'stage letterboxes inside the phone viewport',
            stage.w <= 390.5 && stage.h <= 844.5 && stage.x >= -1 && stage.y >= -1,
            JSON.stringify(stage),
        );
    }

    const errs = (d.consoleErrors ?? []).filter((e) => !/127\.0\.0\.1:7347|favicon|ERR_CONNECTION_REFUSED/.test(e));
    check('no app console errors', errs.length === 0, errs.slice(0, 3).join(' | '));
} finally {
    // Leave the world as found: drop the minted page (card first so the
    // doc is empty), flush, then re-open welcome.
    try {
        if (cardId) {
            await d.eval(`(() => { __lit.doc.deleteCard(${JSON.stringify(cardId)}); __lit.doc.dirty(); __lit.doc.flush(); })()`);
        }
        await d.eval(`__lit.deletePage()`).catch(() => {});
        await sleep(2000); // the debounced push (~800ms) must ship the tombstone before close
        await d.eval(`__lit.openPage('welcome')`).catch(() => {});
    } catch {}
    await d.close();
}
process.exit(ok ? 0 : 1);
