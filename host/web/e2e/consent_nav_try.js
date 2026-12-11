// Consent prompts stay with their page (visit.asks.page) and fit a
// thumb (visit.asks.thumb). A foreign page's bot card holds behind the
// `bots` cap — the prompt that shows:
//
//   nav away: a pending ask drops unanswered — no grant, no refusal
//   nav back: the held work re-asks, the prompt returns by itself
//   late hold: an ask fired after the reader left never surfaces
//   thumb: Allow/Deny are at least 44px tall on a 390px phone
//   desktop: the compact strip is unchanged
//
//     node e2e/consent_nav_try.js
//
// r[verify visit.asks.page] · r[verify visit.asks.thumb]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { writeFileSync } from 'node:fs';

const shot = async (d, name) => {
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`/tmp/${name}.png`, Buffer.from(s.data, 'base64'));
    console.log(`shot: /tmp/${name}.png`);
};

const { base: BASE, close: closeVite } = await serve();
let failed = false;
const ok = (name, cond, detail = '') => {
    console.log(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) failed = true;
};

const BOT = `loop {
    game::burst(host::bot_x(), host::bot_y(), 1.0, 10.0px/s, 2.0px, 0.5s, 1.0px/s^2, ["#ffd166"])
    game::yield_frame()
}`;
const CAP_ASK = `.readask[aria-label="page capability permission"]`;
const V = '__lit.visit';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/// One fixture: a home page and a foreign page whose bot card holds.
const seed = async (d) => {
    const ev = (e) => d.eval(e, true);
    await d.openPage('consent-home');
    await d.openPage('consent-foreign');
    const fid = await ev(`__lit.pageId`);
    await ev(`(() => {
        __lit.doc.addCard(60, 60, 360, 'bot', ${JSON.stringify(BOT)});
        __lit.doc.dirty();
        __lit.syncCards();
        return true;
    })()`);
    await d.waitForIdle();
    await ev(`localStorage.setItem('nina:foreign-pages', JSON.stringify([${JSON.stringify(fid)}]))`);
    await d.navigate(BASE);
    await d.waitForApp();
    await d.openPage('consent-home');
    await d.openPage('consent-foreign');
    return fid;
};

// ---- nav leg: the prompt belongs to the page that asked ------------
const d = await Driver.launch({ headless: true });
try {
    const ev = (e) => d.eval(e, true);
    await d.boot(BASE);
    const fid = await seed(d);

    await d.waitFor(`(${V}.capAsk()?.caps ?? []).includes('bots')`, {
        label: 'bots capability ask',
    });
    ok('foreign bot card held behind a prompt', true);

    // Leaving drops it: nothing answered, nothing was granted or denied.
    await d.openPage('consent-home');
    ok('nav away drops the pending ask', (await ev(`${V}.capAsk()`)) === null);
    ok('drop is a not-now, not a denial', (await ev(`${V}.capGet(${JSON.stringify(fid)}, 'bots')`)) === null);

    // Coming back, the held bot re-asks on its own mount path.
    await d.openPage('consent-foreign');
    await d.waitFor(`(${V}.capAsk()?.caps ?? []).includes('bots')`, {
        label: 'ask returns with its page',
    });
    ok('returning re-asks the unanswered hold', true);

    // A hold the old page fires after the swap never surfaces over the
    // new one — trip the gate against the doc the reader already left.
    await d.openPage('consent-home');
    await ev(`__lit.visit.capGate('peers', ${JSON.stringify(fid)})`);
    await sleep(300);
    ok(
        'a late hold from the left page never surfaces',
        (await ev(`${V}.capAsk()`)) === null,
    );
} catch (e) {
    console.log(`FAIL ${e.message}`);
    failed = true;
} finally {
    await d.close();
}

// ---- phone leg: Allow/Deny fit a thumb -----------------------------
const pd = await Driver.launch({ headless: true });
try {
    await pd.send('Emulation.setDeviceMetricsOverride', {
        width: 390, height: 844, deviceScaleFactor: 2, mobile: true,
    });
    await pd.send('Emulation.setTouchEmulationEnabled', { enabled: true }).catch(() => {});
    await pd.boot(BASE);
    await seed(pd);
    await pd.waitFor(`(${V}.capAsk()?.caps ?? []).includes('bots')`, {
        label: 'phone: bots capability ask',
    });
    const sizes = await pd.eval(
        `[...document.querySelectorAll(${JSON.stringify(CAP_ASK)} + ' button')].map((b) => { const r = b.getBoundingClientRect(); return [r.width, r.height]; })`,
        true,
    );
    ok('phone: two answers on screen', sizes.length === 2, JSON.stringify(sizes));
    ok(
        'phone: answers at least 44px tall',
        sizes.every(([, h]) => h >= 44),
        JSON.stringify(sizes),
    );
    await shot(pd, 'consent-phone');
} catch (e) {
    console.log(`FAIL ${e.message}`);
    failed = true;
} finally {
    await pd.close();
}

// ---- desktop leg: the compact strip is unchanged --------------------
const dd = await Driver.launch({ headless: true });
try {
    await dd.boot(BASE);
    await seed(dd);
    await dd.waitFor(`(${V}.capAsk()?.caps ?? []).includes('bots')`, {
        label: 'desktop: bots capability ask',
    });
    const sizes = await dd.eval(
        `[...document.querySelectorAll(${JSON.stringify(CAP_ASK)} + ' button')].map((b) => { const r = b.getBoundingClientRect(); return [r.width, r.height]; })`,
        true,
    );
    ok('desktop: two answers on screen', sizes.length === 2, JSON.stringify(sizes));
    ok(
        'desktop: strip stays compact',
        sizes.every(([, h]) => h < 40),
        JSON.stringify(sizes),
    );
    await shot(dd, 'consent-desktop');
} catch (e) {
    console.log(`FAIL ${e.message}`);
    failed = true;
} finally {
    await dd.close();
    await closeVite();
}
process.exit(failed ? 1 : 0);
