// Headless Chrome E2E test for Item 56:
// Page-Hosted Hierarchical Call Routing (`~<handle>/dial-route` -> root `~vannevar/dial-route`).
//
// Proves (with LIT_BRAND=vannevar, no WebGPU needed, strictly real browser input):
// 1. Opening root Call Routing Page (`~vannevar/dial-route`) renders live simulator + green checks.
// 2. Opening Dialer (`#/dial/0?owner=1`) renders Vannevar Light Mode (#ffffff + #9f0f80), "the Operator",
//    "Who's calling? (optional)", zero Nina/Mimas leaks, and "Customize call routing Page" button.
// 3. Clicking "Customize call routing Page" creates & opens the user's personal `dial-route` `.memex` Page
//    with starter Lina rules + interactive "Simulate incoming call" card + green checks.
// 4. Editing a rule live on the user's `dial-route` Page immediately changes the routing decision in the
//    Dialer for matched callers while unhandled callers still cleanly defer to `~vannevar/dial-route (root)`.
// 5. Introducing a syntax error on the user's `dial-route` Page surfaces the diagnostic and falls back
//    safely to `~vannevar/dial-route (root)` without bricking calls or throwing uncaught JS exceptions.

import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';

if (!process.env.LIT_BRAND) {
    process.env.LIT_BRAND = 'vannevar';
}

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const t0 = Date.now();
const lap = (m) => console.log(`  [${((Date.now() - t0) / 1000).toFixed(1)}s] ${m}`);

async function clearAndType(d, selector, text) {
    await d.clickEl(selector);
    await d.key('a', { modifiers: process.platform === 'darwin' ? 4 : 2 });
    await d.key('Backspace');
    const left = await d.eval(`document.querySelector(${JSON.stringify(selector)})?.value?.length ?? 0`);
    for (let i = 0; i < left; i++) {
        await d.key('Backspace');
    }
    if (text) {
        await d.typeKeys(text);
    }
}

const d = await Driver.launch({ shell: true });
// Keep the browser near noon so the starter rule for quiet hours cannot
// intercept the delegation case. Etc/GMT offsets use the POSIX sign.
const offset = new Date().getUTCHours() - 12;
await d.send('Emulation.setTimezoneOverride', { timezoneId: 'Etc/GMT' + (offset >= 0 ? '+' : '') + offset });
await d.send('Emulation.setDeviceMetricsOverride', { width: 1360, height: 900, deviceScaleFactor: 1, mobile: false });
const ev = (e) => d.eval(e, true);

try {
    // -------------------------------------------------------------------------
    // 1. Boot cleanly & open Root Call Routing Page (~vannevar/dial-route)
    // -------------------------------------------------------------------------
    await d.boot(BASE, { nomint: true, timeout: 30000 });
    lap('booted');

    await d.navigate(`${BASE}?nomint#/~vannevar/dial-route`);
    try {
        await d.waitFor(
            `(__lit.doc?.name?.() ?? '').toLowerCase().endsWith('/dial-route') && __lit.report && !__lit.reportStale && (__lit.report.results?.length ?? 0) >= 25`,
            { timeout: 30000, label: 'root ~vannevar/dial-route open and checks evaluated' },
        );
        await d.waitFor(
            `Object.keys(__lit.liveVals ?? {}).length > 0`,
            { timeout: 20000, label: 'root ~vannevar/dial-route live simulator values populated' },
        );
    } catch (e) {
        const diag = await ev(`({
            href: location.href,
            docName: __lit.doc?.name?.() ?? null,
            status: __lit.status ?? null,
            reportStale: __lit.reportStale ?? null,
            report: __lit.report ? { compileError: __lit.report.compileError, resultsLen: __lit.report.results?.length, missing: __lit.report.missing } : null,
            liveVals: __lit.liveVals ?? null,
            cards: (__lit.cards ?? []).map((c) => ({ id: c.id, kind: c.kind, len: c.text?.length ?? 0 })),
        })`);
        console.error('[diag root]', JSON.stringify({ diag, consoleErrors: d.consoleErrors, uncaught: d.uncaughtExceptions }));
        throw e;
    }
    const rootSnap = await ev(`(() => {
        const rep = __lit.report ?? {};
        const results = rep.results ?? [];
        const lv = __lit.liveVals ?? {};
        const text = document.body?.innerText || '';
        return {
            docName: __lit.doc?.name?.() ?? '',
            compileError: rep.compileError ?? null,
            totalChecks: results.length,
            allGreen: results.length >= 25 && results.every((r) => r.ok),
            simAction: lv.sim_action ?? null,
            simHandler: lv.sim_handler ?? null,
            simTrace: lv.sim_trace ?? null,
            liveValKeys: Object.keys(lv),
            hasSimulatorText: text.includes('Interactive Call Simulator') || text.includes('Root Call Routing'),
            hasWidgetCard: document.querySelectorAll('.card[data-kind="widget"], .wcard, select, input').length > 0,
        };
    })()`);
    check(
        'root ~vannevar/dial-route compiles with 0 errors and all checks green',
        !rootSnap.compileError && rootSnap.allGreen,
        JSON.stringify(rootSnap),
    );
    check(
        'root ~vannevar/dial-route renders live Call Simulator values + widgets',
        String(rootSnap.simAction || '').includes('ring_direct') &&
            String(rootSnap.simHandler || '').includes('~vannevar/dial-route') &&
            rootSnap.hasWidgetCard,
        JSON.stringify(rootSnap),
    );
    lap(`root dial-route verified (${rootSnap.totalChecks} green checks)`);

    // -------------------------------------------------------------------------
    // 2. Open Dialer (#/dial/0?owner=1) -> verify Vannevar Light Mode + brand copy
    //    -> click "Customize call routing Page" to create & open user dial-route Page
    // -------------------------------------------------------------------------
    await d.navigate(`${BASE}?nomint#/dial/0?owner=1&mode=muted`);
    await d.waitForEl('[data-testid="operator0-dialer"]', { timeout: 20000, visible: true });
    await d.waitForEl('[data-testid="operator0-customize-dial-route"]', { timeout: 15000, visible: true });

    const dialerBrand = await ev(`(() => {
        const root = document.querySelector('[data-testid="operator0-dialer"]');
        const mark = document.querySelector('.op0-mark');
        const trace = document.querySelector('[data-testid="operator0-route-trace"]');
        const txt = root?.textContent || '';
        return {
            bg: root ? getComputedStyle(root).backgroundColor : '',
            purple: mark ? getComputedStyle(mark).backgroundColor : '',
            hasOperator: txt.includes('the Operator'),
            hasWhosCalling: txt.includes("Who's calling? (optional)"),
            hasNinaLeak: /\\bNina\\b|\\bMimas\\b/.test(txt),
            traceText: trace?.textContent || '',
            handledBy: trace?.getAttribute('data-handled-by') || '',
        };
    })()`);
    check(
        'dialer uses crisp white + Redbud purple #9f0f80 with "the Operator" and "Who\'s calling? (optional)" and zero Nina/Mimas leaks',
        dialerBrand.bg === 'rgb(255, 255, 255)' &&
            dialerBrand.purple === 'rgb(159, 15, 128)' &&
            dialerBrand.hasOperator &&
            dialerBrand.hasWhosCalling &&
            !dialerBrand.hasNinaLeak,
        JSON.stringify(dialerBrand),
    );
    check(
        'dialer initially routes via root ~vannevar/dial-route',
        dialerBrand.handledBy === '~vannevar/dial-route',
        JSON.stringify(dialerBrand),
    );

    // Click "Customize call routing Page" with real mouse input!
    await d.clickEl('[data-testid="operator0-customize-dial-route"]');
    await d.waitForGone('[data-testid="operator0-dialer"]', { timeout: 15000 });
    await d.waitFor(
        `(__lit.doc?.name?.() ?? '').toLowerCase().endsWith('/dial-route')`,
        { timeout: 20000, label: 'personal dial-route page created & opened' },
    );
    await d.waitFor(
        `__lit.report && !__lit.reportStale && (__lit.report.results?.length ?? 0) >= 3 && Object.keys(__lit.liveVals ?? {}).length > 0`,
        { timeout: 25000, label: 'personal dial-route starter checks + live simulator evaluated' },
    );

    const userPageSnap = await ev(`(() => {
        const rep = __lit.report ?? {};
        const results = rep.results ?? [];
        const lv = __lit.liveVals ?? {};
        const codeCards = (__lit.cards ?? []).filter((c) => c.kind === 'code');
        const rulesCard = codeCards.find((c) => (c.text || '').includes('fn route_call'));
        return {
            docName: __lit.doc?.name?.() ?? '',
            compileError: rep.compileError ?? null,
            checksCount: results.length,
            checksOk: results.length >= 3 && results.every((r) => r.ok),
            rulesCardId: rulesCard?.id ?? '',
            hasDeferToRoot: (rulesCard?.text ?? '').includes('defer_to_root()'),
            simAction: lv.sim_action ?? null,
            simHandler: lv.sim_handler ?? null,
            hasLiveSim: Boolean(lv.sim_action && lv.sim_handler),
        };
    })()`);
    check(
        'clicking "Customize call routing Page" creates & opens personal dial-route Page with starter rules, green checks, and live simulator',
        userPageSnap.docName.endsWith('/dial-route') &&
            !userPageSnap.compileError &&
            userPageSnap.checksOk &&
            userPageSnap.hasDeferToRoot &&
            userPageSnap.hasLiveSim,
        JSON.stringify(userPageSnap),
    );
    lap(`personal page created: ${userPageSnap.docName}`);

    // -------------------------------------------------------------------------
    // 3. Edit a rule LIVE on the user's dial-route Page using real CodeMirror input:
    //    add `"@carol"` to VIP_CALLERS -> return to Dialer (Muted) -> verify live change!
    // -------------------------------------------------------------------------
    await ev(`(() => { __lit.mode = 'edit'; })()`);
    const rulesCardId = userPageSnap.rulesCardId;
    await d.waitFor(
        `!!__lit.cmView(${JSON.stringify(rulesCardId)})`,
        { timeout: 15000, label: 'rules CodeMirror mounted' },
    );

    // Move cursor right inside `const VIP_CALLERS = [` using CodeMirror view focus + real keyboard typing
    const insertPos = await ev(`(() => {
        const v = __lit.cmView(${JSON.stringify(rulesCardId)});
        const txt = v.state.doc.toString();
        const idx = txt.indexOf('"@hayden"');
        if (idx < 0) return -1;
        v.focus();
        v.dispatch({ selection: { anchor: idx } });
        return idx;
    })()`);
    check('located VIP_CALLERS rule in personal dial-route code card', insertPos >= 0, `insertPos=${insertPos}`);

    await d.clickQuery(`document.querySelector('.card[data-card-id="' + ${JSON.stringify(rulesCardId)} + '"] .cm-content')`);
    await ev(`(() => {
        const v = __lit.cmView(${JSON.stringify(rulesCardId)});
        const idx = v.state.doc.toString().indexOf('"@hayden"');
        v.dispatch({ selection: { anchor: idx } });
    })()`);
    await d.type('"@carol", ');
    await elapse(350, 'let live dial-route sync settle');

    const editedContainsCarol = await ev(`(() => {
        const c = (__lit.cards ?? []).find((x) => x.id === ${JSON.stringify(rulesCardId)});
        return (c?.text ?? '').includes('"@carol"');
    })()`);
    check('live edit persisted "@carol" into personal dial-route code card', editedContainsCarol);

    // Re-open Dialer in Muted mode -> verify @carol rings direct via personal page, while Stranger defers to root!
    await d.navigate(`${BASE}?nomint#/dial/0?owner=1&mode=muted`);
    await d.waitForEl('[data-testid="operator0-caller-input"]', { timeout: 20000, visible: true });

    await clearAndType(d, '[data-testid="operator0-caller-input"]', '@carol');
    await d.waitFor(
        `document.querySelector('[data-testid="operator0-route-trace"]')?.getAttribute('data-route-action') === 'ring_direct'`,
        { timeout: 10000, label: '@carol rings direct when Muted after live edit' },
    );
    const carolRoute = await ev(`(() => {
        const t = document.querySelector('[data-testid="operator0-route-trace"]');
        return {
            action: t?.getAttribute('data-route-action'),
            handledBy: t?.getAttribute('data-handled-by'),
            delegated: t?.getAttribute('data-delegated-to-root'),
            text: t?.textContent || '',
        };
    })()`);
    check(
        'live rule edit routes "@carol" to ring_direct via personal dial-route Page even while Muted',
        carolRoute.action === 'ring_direct' &&
            carolRoute.handledBy === '~operator/dial-route' &&
            carolRoute.delegated === 'false',
        JSON.stringify(carolRoute),
    );

    // Now test an unhandled caller ("Stranger") -> must still cleanly defer to root ~vannevar/dial-route!
    await clearAndType(d, '[data-testid="operator0-caller-input"]', 'Stranger');
    await d.waitFor(
        `document.querySelector('[data-testid="operator0-route-trace"]')?.getAttribute('data-delegated-to-root') === 'true'`,
        { timeout: 10000, label: 'Stranger defers to root ~vannevar/dial-route' },
    );
    const strangerRoute = await ev(`(() => {
        const t = document.querySelector('[data-testid="operator0-route-trace"]');
        return {
            action: t?.getAttribute('data-route-action'),
            handledBy: t?.getAttribute('data-handled-by'),
            delegated: t?.getAttribute('data-delegated-to-root'),
            fallbackError: t?.getAttribute('data-fallback-error'),
            text: t?.textContent || '',
        };
    })()`);
    check(
        'unhandled caller ("Stranger") defers cleanly to ~vannevar/dial-route (root) with explicit delegation trace',
        strangerRoute.handledBy === '~vannevar/dial-route' &&
            strangerRoute.delegated === 'true' &&
            strangerRoute.fallbackError === 'false' &&
            strangerRoute.text.includes('~operator/dial-route -> defer -> ~vannevar/dial-route (root)'),
        JSON.stringify(strangerRoute),
    );
    lap('live edit + root deferral verified in browser');

    // -------------------------------------------------------------------------
    // 4. Introduce syntax error on personal dial-route Page -> verify diagnostic
    //    surfaces in Dialer and calls fall back safely to root!
    // -------------------------------------------------------------------------
    await d.clickEl('[data-testid="operator0-customize-dial-route"]');
    await d.waitForGone('[data-testid="operator0-dialer"]', { timeout: 15000 });
    await d.waitFor(
        `(__lit.doc?.name?.() ?? '').toLowerCase().endsWith('/dial-route')`,
        { timeout: 15000, label: 're-opened personal dial-route page' },
    );
    await ev(`(() => { __lit.mode = 'edit'; })()`);
    await d.waitFor(
        `!!__lit.cmView(${JSON.stringify(rulesCardId)})`,
        { timeout: 15000, label: 'rules CodeMirror mounted for syntax-error test' },
    );
    await d.clickQuery(`document.querySelector('.card[data-card-id="' + ${JSON.stringify(rulesCardId)} + '"] .cm-content')`);
    await ev(`(() => {
        const v = __lit.cmView(${JSON.stringify(rulesCardId)});
        v.dispatch({ selection: { anchor: v.state.doc.length } });
    })()`);
    await d.key('Enter');
    await d.type('fn broken }}}');
    await elapse(400, 'let syntax error sync to dial-route store');

    await d.navigate(`${BASE}?nomint#/dial/0?owner=1&mode=offline`);
    await d.waitForEl('[data-testid="operator0-route-diagnostic"]', { timeout: 15000, visible: true });
    const errFallback = await ev(`(() => {
        const t = document.querySelector('[data-testid="operator0-route-trace"]');
        const diag = document.querySelector('[data-testid="operator0-route-diagnostic"]');
        return {
            handledBy: t?.getAttribute('data-handled-by'),
            fallbackError: t?.getAttribute('data-fallback-error'),
            action: t?.getAttribute('data-route-action'),
            diagText: diag?.textContent || '',
        };
    })()`);
    check(
        'syntax error in personal dial-route Page surfaces diagnostic and falls back safely to ~vannevar/dial-route (root)',
        errFallback.handledBy === '~vannevar/dial-route' &&
            errFallback.fallbackError === 'true' &&
            errFallback.action === 'voicemail' &&
            errFallback.diagText.includes('falling back to ~vannevar/dial-route'),
        JSON.stringify(errFallback),
    );

    check(
        'zero uncaught JS exceptions across the entire E2E flow',
        d.uncaughtExceptions.length === 0,
        d.uncaughtExceptions.map((e) => e.desc.split('\n')[0]).join('; '),
    );
} finally {
    await d.close().catch(() => {});
    await closeVite();
}

if (!ok) {
    process.exit(1);
}
console.log('dial_route_pages_try: PASS');
