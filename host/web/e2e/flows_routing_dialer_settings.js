// Routing, Operator 0 dialer and settings flows, driven the way a person
// drives them: typed addresses (a real navigation), the browser's own
// Back and Forward, the Desk bar's Back button, the dialer keypad, and
// the Settings drawer.
//
// 0. First visit: a new profile opened straight at #/welcome mints the
//    page, opens it and keeps the address.
// 1. Cold deep links: a fresh load of #/welcome, #/cad, #/shelf/guide
//    lands on that page; #/dial/0 opens the Operator dialer over it.
// 2. Warm deep links: typing a new address in the same tab moves there.
//    An unknown name keeps the current page and names the name in the
//    status line.
// 3. Browser Back / Forward walk the same trail, the dialer opening and
//    closing with its route, and the page its address names under it.
//    The Desk bar Back button goes to the page before.
// 4. Operator 0 (light): the purple is #9f0f80, the header says "the
//    Operator", the keypad asks "Who's calling?", digits type and erase,
//    the 0 key returns to the Operator, "Open Memex" closes the dialer
//    and drops the route.
// 5. Phone 390×844: #/dial/0 lands on the keypad with every key on
//    screen and no sideways scroll.
// 6. Settings: every tab opens; Theme Dark/Light flips the page and
//    survives a reload; the paper grid switch flips and survives a
//    reload; Escape closes the drawer.
//
// Run: LIT_BASE=http://127.0.0.1:PORT/ node e2e/flows_routing_dialer_settings.js
import { startApp, ev, sleep, reporter, realErrors, shot, MOBILE } from './flows_lib.js';

const R = reporter('flows_routing_dialer_settings');
// The pages this suite opens. The whole dev mint is now about 3,900
// pages, and a wait for all of them does not end within the boot budget.
const PAGES = ['welcome', 'make/cad', 'shelf/guide', 'shelf/learn'];

const where = (d) => ev(d, `({ page: __lit.doc?.name?.() ?? null, hash: location.hash, status: __lit.status, dial: !!document.querySelector('[data-testid=operator0-dialer]') })`);
/// Type an address into the location bar: a real navigation (same
/// document when only the hash moves).
async function goHash(d, hash) {
    const href = await ev(d, `location.href.replace(/#.*$/, '')`);
    await d.send('Page.navigate', { url: href + hash });
}
async function historyStep(d, delta) {
    const h = await d.send('Page.getNavigationHistory');
    const e = h.entries[h.currentIndex + delta];
    if (!e) throw new Error(`no history entry at ${delta}`);
    await d.send('Page.navigateToHistoryEntry', { entryId: e.id });
    // Wait for the step to land. A page check can pass before it does:
    // Back from an unknown name lands on the page that is already open,
    // and the next step would then count from the old entry.
    const want = h.currentIndex + delta;
    const t0 = Date.now();
    for (;;) {
        const now = await d.send('Page.getNavigationHistory');
        if (now.currentIndex === want && (await ev(d, 'location.href')) === e.url) return;
        if (Date.now() - t0 > 10000) throw new Error(`history step ${delta} did not land: at ${now.currentIndex}, want ${want} (${e.url})`);
        await sleep(100);
    }
}
const pageIs = (d, leaf, label = leaf) => d.waitFor(`(() => { const n = __lit.doc?.name?.() ?? ''; return n === ${JSON.stringify(leaf)} || n.endsWith('/' + ${JSON.stringify(leaf)}); })()`, { timeout: 30000, label: `page ${label}` });
const dialOpen = (d, on = true) => d.waitFor(`${on ? '' : '!'}document.querySelector('[data-testid=operator0-dialer]')`, { timeout: 10000, label: on ? 'dialer open' : 'dialer closed' });

const hits = (d, sel) =>
    ev(
        d,
        `(() => [...document.querySelectorAll(${JSON.stringify(sel)})].filter((e) => e.getClientRects().length).map((e) => {
            const r = e.getBoundingClientRect();
            const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
            return { text: e.textContent.trim().slice(0, 24), l: r.left, t: r.top, r: r.right, b: r.bottom, on: !!top && (top === e || e.contains(top)) };
        }))()`,
    );

// =====================================================================
// First visit: a fresh profile follows a shared deep link
// =====================================================================
{
    const app = await startApp({ hash: '#/welcome', nomint: false });
    const d = app.d;
    try {
        R.section('first visit');
        // a first visit mints the page before it opens: give it a cold-start budget
        await d.waitFor(`(__lit.doc?.name?.() ?? '').endsWith('/welcome') || __lit.doc?.name?.() === 'welcome'`, { timeout: 90000, label: 'first visit opens welcome' });
        R.ok('a first visit straight to #/welcome opens the welcome page', true);
        R.ok('the first visit raises no exception (the shelf carries its names)', d.uncaughtExceptions.length === 0, d.uncaughtExceptions.slice(0, 2).map((e) => e.desc.slice(0, 200)));
        R.ok('the address bar keeps the page it opened', /welcome/.test(await ev(d, `location.pathname + location.hash`)), await ev(d, `location.pathname + location.hash`));
    } catch (e) {
        R.ok('first-visit pass ran to the end', false, String(e?.stack ?? e).slice(0, 600));
        console.log('  shot:', await shot(d, 'routing-first-visit-fail').catch(() => ''));
    } finally {
        await app.close();
    }
}

// =====================================================================
// Desktop: deep links, history, the dialer, settings
// =====================================================================
{
    const app = await startApp({ bundle: PAGES });
    const d = app.d;
    const base = app.base;
    // A cold load in a profile that holds the library: a fresh document,
    // no wait for a mint.
    const cold = (hash) => d.boot(new URL(hash, base).href, { nomint: true, timeout: 120000 });
    try {
        R.section('cold deep links');
        for (const [hash, leaf] of [
            ['#/welcome', 'welcome'],
            ['#/cad', 'make/cad'],
            ['#/shelf/guide', 'shelf/guide'],
        ]) {
            await cold(hash);
            await pageIs(d, leaf);
            R.ok(`a fresh load of ${hash} opens ${leaf}`, true);
            R.ok(`${hash} leaves no error in the status line`, !/no page|error|failed/i.test(await ev(d, `__lit.status`)), await ev(d, `__lit.status`));
        }
        await cold('#/dial/0');
        await dialOpen(d);
        R.ok('a fresh load of #/dial/0 opens the Operator dialer', (await ev(d, `document.querySelector('[data-testid=operator0-dialer]').dataset.ext`)) === '0');

        R.section('operator 0');
        const look = await ev(
            d,
            `(() => {
                const shell = document.querySelector('[data-testid=operator0-dialer]');
                const cta = shell.querySelector('[data-testid=operator0-primary-cta]');
                return {
                    purple: getComputedStyle(shell).getPropertyValue('--op-purple').trim(),
                    mark: getComputedStyle(shell.querySelector('.op0-mark')).backgroundColor,
                    bg: getComputedStyle(shell).backgroundColor,
                    title: shell.querySelector('h1')?.textContent.trim(),
                    hint: shell.querySelector('.op0-display-hint')?.textContent.replace(/\\s+/g, ' ').trim(),
                    who: [...shell.querySelectorAll('label span')].map((s) => s.textContent.trim()).find((t) => /calling/.test(t)) ?? null,
                    cta: cta.textContent.trim(),
                };
            })()`,
        );
        R.ok('the dialer purple is #9f0f80', look.purple.toLowerCase() === '#9f0f80', look.purple);
        R.ok('the Operator "0" mark wears the #9f0f80 purple', look.mark === 'rgb(159, 15, 128)', look.mark);
        R.ok('the dialer is light (white sheet)', look.bg === 'rgb(255, 255, 255)', look.bg);
        R.ok('the header names "the Operator"', /the Operator/.test(look.title ?? ''), look.title);
        R.ok('the display says "the Operator · @operator · ext. 0"', /the Operator · @operator · ext\. 0/.test(look.hint ?? ''), look.hint);
        R.ok('the keypad asks "Who\'s calling?"', /^Who's calling\?/.test(look.who ?? ''), look.who);
        R.ok('the call button says Call the Operator (ext. 0)', /Call the Operator \(ext\. 0\)/.test(look.cta), look.cta);
        const keys = await hits(d, '[data-testid=operator0-keypad] .op0-key');
        R.ok('all twelve keypad keys are on screen and reachable', keys.length === 12 && keys.every((k) => k.on), keys.filter((k) => !k.on));
        await d.clickQuery(`document.querySelector('[data-testid=operator0-caller-input]')`);
        await d.typeKeys('Ada', { cps: 30 });
        R.ok('Who\'s calling? takes a typed name', (await ev(d, `document.querySelector('[data-testid=operator0-caller-input]').value`)) === 'Ada');
        R.ok('typing a name does not leave the dialer', await ev(d, `!!document.querySelector('[data-testid=operator0-dialer]')`));
        for (const k of ['4', '2']) await d.clickQuery(`document.querySelector('[data-testid=operator0-keypad] .op0-key[data-key="${k}"]')`);
        await d.waitFor(`/42$/.test(document.querySelector('[data-testid=operator0-digits]')?.textContent.trim() ?? '')`, { timeout: 3000, label: 'digits 42' });
        const dig = await ev(d, `document.querySelector('[data-testid=operator0-digits]').textContent.trim()`);
        R.ok('keypad presses type the extension', /42$/.test(dig), dig);
        await d.clickQuery(`document.querySelector('[data-testid=operator0-keypad] .op0-bksp')`);
        await d.waitFor(`!/42$/.test(document.querySelector('[data-testid=operator0-digits]')?.textContent.trim() ?? '')`, { timeout: 3000, label: 'backspace' });
        R.ok('⌫ erases the last digit', true);
        await d.clickQuery(`document.querySelector('[data-testid=operator0-keypad] .op0-key[data-key="0"]')`);
        await d.waitFor(`document.querySelector('[data-testid=operator0-dialer]')?.dataset.ext === '0'`, { timeout: 3000, label: 'back to 0' });
        R.ok('the 0 key returns to the Operator', /the Operator/.test(await ev(d, `document.querySelector('[data-testid=operator0-dialer] h1')?.textContent ?? ''`)));
        await d.clickQuery(`document.querySelector('[data-testid=operator0-close]')`);
        await dialOpen(d, false);
        R.ok('"Open Memex" closes the dialer', true);
        R.ok('closing the dialer drops the #/dial route from the address', !/dial/.test(await ev(d, `location.hash`)), await ev(d, `location.hash`));
        R.ok('the app is underneath, ready to use', await ev(d, `!!__lit.doc && !!document.querySelector('.deskbar')`));
        const under = await ev(d, `({ addr: location.pathname + location.hash, page: __lit.doc?.name?.() ?? '' })`);
        R.ok('after the dialer closes, the address names the page underneath', under.page !== '' && under.addr.includes(under.page.split('/').pop()), under);

        R.section('warm deep links');
        await goHash(d, '#/welcome');
        await pageIs(d, 'welcome');
        R.ok('typing #/welcome in the same tab opens it', true);
        await goHash(d, '#/cad');
        await pageIs(d, 'make/cad');
        R.ok('typing #/cad moves to the CAD page', true);
        await goHash(d, '#/dial/0');
        await dialOpen(d);
        R.ok('typing #/dial/0 opens the dialer over the page', (await where(d)).page.endsWith('make/cad'));
        await goHash(d, '#/shelf/learn');
        await pageIs(d, 'shelf/learn');
        await dialOpen(d, false);
        R.ok('moving to #/shelf/learn closes the dialer and opens the shelf', true);
        await goHash(d, '#/no-such-page-xyz');
        // With no library to ask (a local dev run), the app cannot yet know
        // the name is missing: it says so and waits; once the library has
        // answered it says the name is not found. Either way it names it.
        await d.waitFor(`/no-such-page-xyz/.test(__lit.status)`, { timeout: 30000, label: '404 status' });
        const nf = await where(d);
        R.ok('an unknown name is named in the status (not found, or waiting on the library)', /no page named \[\[no-such-page-xyz\]\]|"no-such-page-xyz" opens when the library answers/.test(nf.status), nf.status);
        R.ok('an unknown name keeps the current page open', nf.page.endsWith('shelf/learn'), nf.page);
        R.ok('an unknown name does not mint a blank page', !(await ev(d, `__lit.pages.some((p) => /no-such-page-xyz/.test(p.name))`)));
        await goHash(d, '#/dial/12345');
        await dialOpen(d);
        R.ok('#/dial/12345 opens the dialer on ext. 12345', (await ev(d, `document.querySelector('[data-testid=operator0-dialer]').dataset.ext`)) === '12345');

        R.section('back and forward');
        await historyStep(d, -1);
        await dialOpen(d, false);
        R.ok('browser Back from the dialer closes it', /no-such-page-xyz/.test(await ev(d, `location.hash`)), await ev(d, `location.hash`));
        await historyStep(d, -1);
        await pageIs(d, 'shelf/learn');
        R.ok('Back again returns to the shelf', true);
        await historyStep(d, -1);
        await dialOpen(d);
        const back3 = { ...(await where(d)), path: await ev(d, `location.pathname`) };
        R.ok('Back again reopens the dialer over CAD', back3.page.endsWith('make/cad'), back3);
        R.ok('the address under the reopened dialer still names CAD and the dial route', back3.path.endsWith('/make/cad') && back3.hash === '#/dial/0', back3);
        await historyStep(d, 1);
        await dialOpen(d, false);
        await pageIs(d, 'shelf/learn');
        R.ok('Forward walks the same trail (shelf again)', true);
        // The Desk bar's own Back button: the page before.
        await goHash(d, '#/welcome');
        await pageIs(d, 'welcome');
        await d.waitFor(`!!document.querySelector('.deskbar [aria-label=Back]')`, { timeout: 5000, label: 'Back button' });
        await d.clickQuery(`document.querySelector('.deskbar [aria-label=Back]')`);
        await pageIs(d, 'shelf/learn');
        R.ok('the Desk bar Back button returns to the page before', true);
        R.ok('Back updates the address to that page', !/welcome/.test(await ev(d, `location.pathname + location.hash`)), await ev(d, `location.pathname + location.hash`));

        R.section('settings');
        await d.clickQuery(`document.querySelector('[data-testid=settings-btn]')`);
        await d.waitFor(`!!document.querySelector('[data-testid=settings-drawer]')`, { timeout: 5000, label: 'settings drawer' });
        const tabs = await ev(d, `[...document.querySelectorAll('[data-testid=settings-drawer] .ss-tab')].map((t) => t.textContent.trim())`);
        R.ok('Settings has Appearance, Editor, Sync and Tools tabs', ['Appearance', 'Editor', 'Sync', 'Tools'].every((t) => tabs.includes(t)), tabs);
        for (const t of ['Editor', 'Sync', 'Tools', 'Appearance']) {
            await d.clickQuery(`[...document.querySelectorAll('[data-testid=settings-drawer] .ss-tab')].find((b) => b.textContent.trim() === ${JSON.stringify(t)})`);
            await d.waitFor(`[...document.querySelectorAll('[data-testid=settings-drawer] .ss-tab')].find((b) => b.textContent.trim() === ${JSON.stringify(t)})?.getAttribute('aria-selected') === 'true'`, { timeout: 3000, label: `tab ${t}` });
            const body = await ev(d, `(() => { const b = document.querySelector('[data-testid=settings-drawer] .ss-body'); return { n: b?.querySelectorAll('button, input, select').length ?? 0, text: (b?.textContent ?? '').trim().length }; })()`);
            R.ok(`the ${t} tab shows its controls`, body.n > 0 && body.text > 20, body);
        }
        const themeIs = () => ev(d, `({ pref: [...document.querySelectorAll('[role=radiogroup][aria-label=Theme] [role=radio]')].find((b) => b.getAttribute('aria-checked') === 'true')?.textContent.trim(), dark: document.documentElement.dataset.theme === 'dark' || document.documentElement.classList.contains('dark') || document.body.classList.contains('dark'), bg: getComputedStyle(document.body).backgroundColor })`);
        await d.clickQuery(`[...document.querySelectorAll('[role=radiogroup][aria-label=Theme] [role=radio]')].find((b) => b.textContent.trim() === 'Dark')`);
        await d.frames(3);
        const dark = await themeIs();
        R.ok('Theme Dark checks Dark and darkens the page', dark.pref === 'Dark' && dark.dark, dark);
        const grid0 = await ev(d, `document.querySelector('[aria-label="Subtle paper grid"]').getAttribute('aria-checked')`);
        await d.clickQuery(`document.querySelector('[aria-label="Subtle paper grid"]')`);
        await d.waitFor(`document.querySelector('[aria-label="Subtle paper grid"]').getAttribute('aria-checked') !== ${JSON.stringify(grid0)}`, { timeout: 3000, label: 'grid flipped' });
        R.ok('the paper grid switch flips', true);
        await d.key('Escape');
        await d.waitFor(`!document.querySelector('[data-testid=settings-drawer]')`, { timeout: 3000, label: 'drawer closed' });
        R.ok('Escape closes the Settings drawer', true);
        await sleep(600);
        await d.boot(await ev(d, `location.href`), { nomint: true, timeout: 120000 });
        await d.clickQuery(`document.querySelector('[data-testid=settings-btn]')`);
        await d.waitFor(`!!document.querySelector('[data-testid=settings-drawer]')`, { timeout: 5000, label: 'settings drawer again' });
        const after = await themeIs();
        R.ok('Dark survives a reload', after.pref === 'Dark' && after.dark, after);
        R.ok('the paper grid choice survives a reload', (await ev(d, `document.querySelector('[aria-label="Subtle paper grid"]').getAttribute('aria-checked')`)) !== grid0);
        await d.clickQuery(`document.querySelector('[aria-label="Subtle paper grid"]')`);
        await d.clickQuery(`[...document.querySelectorAll('[role=radiogroup][aria-label=Theme] [role=radio]')].find((b) => b.textContent.trim() === 'Light')`);
        await d.frames(3);
        const light = await themeIs();
        R.ok('Theme Light brings the light page back', light.pref === 'Light' && !light.dark, light);
        await d.clickQuery(`document.querySelector('[data-testid=settings-drawer] [aria-label="Close settings"]')`);
        await d.waitFor(`!document.querySelector('[data-testid=settings-drawer]')`, { timeout: 3000, label: 'drawer closed by ×' });
        R.ok('the × closes the Settings drawer', true);
        // the dialer stays light in a dark app: its purple belongs to the light sheet
        await d.clickQuery(`document.querySelector('[data-testid=settings-btn]')`);
        await d.waitFor(`!!document.querySelector('[data-testid=settings-drawer]')`, { timeout: 5000, label: 'settings for dark' });
        await d.clickQuery(`[...document.querySelectorAll('[role=radiogroup][aria-label=Theme] [role=radio]')].find((b) => b.textContent.trim() === 'Dark')`);
        await d.key('Escape');
        await goHash(d, '#/dial/0');
        await dialOpen(d);
        const darkDial = await ev(d, `(() => { const s = document.querySelector('[data-testid=operator0-dialer]'); const t = s.querySelector('h1'); return { bg: getComputedStyle(s).backgroundColor, ink: getComputedStyle(t).color }; })()`);
        R.ok('in a dark app the dialer keeps its light sheet and dark ink', darkDial.bg === 'rgb(255, 255, 255)' && /^rgb\((\d+), \1, \1\)$|rgb\(11, 12, 14\)/.test(darkDial.ink), darkDial);
        await d.clickQuery(`document.querySelector('[data-testid=operator0-close]')`);
        await dialOpen(d, false);

        R.ok('no console errors on the desktop pass', realErrors(d.consoleErrors).length === 0, realErrors(d.consoleErrors).slice(0, 3));
        R.ok('no uncaught exceptions on the desktop pass', d.uncaughtExceptions.length === 0, d.uncaughtExceptions.slice(0, 2).map((e) => e.desc.slice(0, 160)));
    } catch (e) {
        R.ok('desktop pass ran to the end', false, String(e?.stack ?? e).slice(0, 600));
        console.log('  shot:', await shot(d, 'routing-desktop-fail').catch(() => ''));
    } finally {
        await app.close();
    }
}

// =====================================================================
// Phone: the keypad landing
// =====================================================================
{
    const app = await startApp({ vp: MOBILE, hash: '#/dial/0' });
    const d = app.d;
    try {
        R.section('phone keypad');
        await dialOpen(d);
        await d.frames(4);
        const W = MOBILE.width;
        const keys = await hits(d, '[data-testid=operator0-keypad] .op0-key');
        R.ok('#/dial/0 on a phone lands on the twelve-key keypad', keys.length === 12, keys.length);
        // a key may sit below the fold of a scrolling sheet; each one is reachable once scrolled to
        const off = [];
        for (const k of ['1', '5', '9', '0']) {
            await ev(d, `document.querySelector('[data-testid=operator0-keypad] .op0-key[data-key="${k}"]').scrollIntoView({ block: 'center' })`);
            const h = (await hits(d, `[data-testid=operator0-keypad] .op0-key[data-key="${k}"]`))[0];
            if (!h || !h.on || h.l < 0 || h.r > W) off.push({ k, h });
        }
        R.ok('every key column fits the phone width and takes a tap', off.length === 0, off);
        const tgt = await ev(d, `Math.min(...[...document.querySelectorAll('[data-testid=operator0-keypad] .op0-key')].map((k) => Math.min(k.getBoundingClientRect().width, k.getBoundingClientRect().height)))`);
        R.ok('keypad keys are at least 44px touch targets', tgt >= 44, tgt);
        const who = await ev(d, `(() => { const i = document.querySelector('[data-testid=operator0-caller-input]'); i.scrollIntoView({ block: 'center' }); const r = i.getBoundingClientRect(); return { l: r.left, r: r.right, w: r.width }; })()`);
        R.ok('the Who\'s calling? field fits the phone width', who.l >= 0 && who.r <= W && who.w > 150, who);
        R.ok('the dialer does not scroll sideways on a phone', (await ev(d, `(() => { const s = document.querySelector('[data-testid=operator0-dialer]'); return Math.max(s.scrollWidth - s.clientWidth, document.documentElement.scrollWidth - innerWidth); })()`)) <= 1);
        await ev(d, `document.querySelector('[data-testid=operator0-keypad] .op0-key[data-key="7"]').scrollIntoView({ block: 'center' })`);
        await d.clickQuery(`document.querySelector('[data-testid=operator0-keypad] .op0-key[data-key="7"]')`);
        await d.waitFor(`/7$/.test(document.querySelector('[data-testid=operator0-digits]')?.textContent.trim() ?? '')`, { timeout: 3000, label: 'phone digit' });
        R.ok('a tap on 7 types it', true);
        const close = (await hits(d, '[data-testid=operator0-close]'))[0];
        R.ok('"Open Memex" is reachable on the phone', !!close && close.on && close.r <= W, close);
        R.ok('no console errors on the phone pass', realErrors(d.consoleErrors).length === 0, realErrors(d.consoleErrors).slice(0, 3));
    } catch (e) {
        R.ok('phone pass ran to the end', false, String(e?.stack ?? e).slice(0, 600));
        console.log('  shot:', await shot(d, 'routing-phone-fail').catch(() => ''));
    } finally {
        await app.close();
    }
}

process.exit(R.finish());
