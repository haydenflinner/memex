// Visiting posture. A foreign page (id in `nina:foreign-pages`) runs
// locally, but every cross-space effect holds for the visitor:
//
//   mount: a `use game` page opens as an ambient session (paint+sound
//       only, no link/back, no raw keys, no const writes); a `bot`
//       card stays stopped; an `image-url` doesn't fetch
//   reads: a foreign requester's `use "…"` / host::read fetch of a home
//       page holds (visit.read drives fetchPageSource, the same gate
//       include resolution runs through)
//   asks: each hold surfaces a prompt (readAsk for reads, capAsk for
//       capabilities) and Allow/Deny persists per page
//   trusted: a scripted .click() can't consent; only real input can
//   keys: a foreground foreign session's raw_keys claim waits on the
//       `keys` cap
//
//     node e2e/visit_try.js
//
// r[verify visit.hold] · r[verify visit.read] · r[verify visit.media]
// r[verify visit.ambient] · r[verify visit.bots] · r[verify visit.asks]
// r[verify visit.trusted]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let failed = false;
const ok = (name, cond, detail = '') => {
    console.log(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) failed = true;
};

const CODE = `use game
let t = 0.0s
loop {
    t += game::input().dt
    game::raw_keys(true)
    game::yield_frame()
}`;
const BOT = `loop {
    game::burst(host::bot_x(), host::bot_y(), 1.0, 10.0px/s, 2.0px, 0.5s, 1.0px/s^2, ["#ffd166"])
    game::yield_frame()
}`;
const READ_ASK = `.readask[aria-label="page read permission"]`;
const CAP_ASK = `.readask[aria-label="page capability permission"]`;
const V = '__lit.visit';

const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
try {
    await d.boot(BASE);

    // Two home pages the foreign one will want to read, then the page
    // itself: game code claiming raw keys, a bot card, a remote img.
    await d.openPage('visit-diary');
    await d.openPage('visit-secret');
    await d.openPage('visit-foreign');
    const fid = await ev(`__lit.pageId`);
    const FROM = `{ id: ${JSON.stringify(fid)}, name: 'visit-foreign' }`;
    await ev(`(() => {
        __lit.doc.addCard(60, 60, 420, 'code', ${JSON.stringify(CODE)});
        __lit.doc.addCard(60, 400, 360, 'bot', ${JSON.stringify(BOT)});
        __lit.doc.addCard(540, 60, 340, 'image', 'pic\\nimage-url https://example.invalid/pix.png\\n');
        __lit.doc.dirty();
        __lit.syncCards();
        return true;
    })()`);
    await d.waitForIdle();

    // Mark it foreign and reboot, `foreignPages` reads once at mount.
    // The boot landing mounts via mountDoc directly (no swap), so open
    // a home page first and swap onto the foreign one, the real path
    // a visitor takes.
    await ev(`localStorage.setItem('nina:foreign-pages', JSON.stringify([${JSON.stringify(fid)}]))`);
    await d.navigate(BASE);
    await d.waitForApp();
    await d.openPage('visit-diary');
    await d.openPage('visit-foreign');

    ok('the page reads as foreign', await ev(`${V}.foreign(__lit.pageId)`));
    await d.waitFor(`${V}.sess().length > 0`, { label: 'mount session' });
    ok('mount session is ambient', (await ev(`${V}.sess()[0].auto`)) === true);

    // A foreign requester can't read a home page, the fetch holds and
    // the read prompt names what was asked for.
    ok(
        'cross-space read held',
        (await ev(`${V}.read('visit-diary', ${FROM})`)) === null,
    );
    await d.waitFor(`(${V}.readAsk()?.items ?? []).includes('visit-diary')`, {
        label: 'read ask for visit-diary',
    });
    ok('held read asks instead of failing silently', true);

    // Bots held → cap prompt, not a silent skip.
    await d.waitFor(`(${V}.capAsk()?.caps ?? []).includes('bots')`, {
        label: 'bots capability ask',
    });
    ok('bot card held behind the bots cap', (await ev(`${V}.capGet(${JSON.stringify(fid)}, 'bots')`)) === null);

    // The remote image waits behind the media chip, no fetch fired.
    await d.waitFor(`(${V}.remoteHeld()?.hosts ?? []).includes('example.invalid')`, {
        label: 'remote media hold',
    });
    ok('image-url held for consent', true);

    // A scripted click must not consent.
    await ev(`document.querySelector(${JSON.stringify(READ_ASK)} + ' button')?.click()`);
    ok('untrusted click cannot grant a read', (await ev(`(${V}.readAsk()?.items ?? []).includes('visit-diary')`)) === true);
    await ev(`document.querySelector(${JSON.stringify(CAP_ASK)} + ' button')?.click()`);
    ok('untrusted click cannot grant a cap', (await ev(`(${V}.capAsk()?.caps ?? []).includes('bots')`)) === true);

    // Real input answers; both persist.
    await d.clickEl(`${READ_ASK} button`); // Allow
    await d.waitFor(`!${V}.readAsk()`, { label: 'read ask answered' });
    ok('trusted click grants the read', true);
    ok(
        'granted read now resolves',
        (await ev(`${V}.read('visit-diary', ${FROM})`)) !== null,
    );
    await d.clickEl(`${CAP_ASK} button`); // Allow
    await d.waitFor(`(${V}.capAsk()?.caps ?? []).includes('bots') === false`, {
        label: 'cap ask answered',
    });
    ok('bots cap persisted as allowed', (await ev(`${V}.capGet(${JSON.stringify(fid)}, 'bots')`)) === 'a');
    await d.waitFor(`__lit.bots().length > 0`, { label: 'bot session boots after grant' });
    ok('granted bot starts ticking', true);

    // Deny persists too: a fresh foreign session's raw_keys claim.
    await ev(`__lit.game.start()`);
    await d.waitFor(`${V}.sess().length > 0 && !${V}.sess()[0].auto`, {
        label: 'foreground session',
    });
    await d.waitFor(`(${V}.capAsk()?.caps ?? []).includes('keys')`, {
        label: 'keys capability ask',
    });
    ok('raw_keys claim held behind the keys cap', (await ev(`${V}.sess()[0].rawKeys`)) === false);
    await ev(`document.querySelector(${JSON.stringify(CAP_ASK)} + ' button')?.click()`);
    ok('untrusted click cannot grant keys', (await ev(`(${V}.capAsk()?.caps ?? []).includes('keys')`)) === true);
    await d.clickEl(`${CAP_ASK} button:nth-of-type(2)`); // Deny
    await d.waitFor(`!(${V}.capAsk()?.caps ?? []).includes('keys')`, { label: 'keys ask answered' });
    ok('denied cap persists', (await ev(`${V}.capGet(${JSON.stringify(fid)}, 'keys')`)) === 'd');
    ok('raw keys stay off after deny', (await ev(`${V}.sess()[0].rawKeys`)) === false);

    // A still-ungranted home page stays unread.
    ok(
        'ungranted page stays held',
        (await ev(`${V}.read('visit-secret', ${FROM})`)) === null,
    );
} catch (e) {
    console.log(`FAIL ${e.message}`);
    failed = true;
} finally {
    await d.close();
    await closeVite();
}
process.exit(failed ? 1 : 0);
