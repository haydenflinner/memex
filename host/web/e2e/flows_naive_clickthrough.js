// Naive-user adversarial clickthrough: a curious, slightly chaotic person
// presses every visible piece of chrome on every desk, in Read and Edit,
// on a desktop (1440×900) and a phone (390×844).
//
//     node e2e/flows_naive_clickthrough.js            # both viewports
//     node e2e/flows_naive_clickthrough.js mobile     # one viewport
//     LIT_BASE=http://127.0.0.1:5347/ node e2e/flows_naive_clickthrough.js
//
// After each press it asks:
//   * dead click   — did any observable state change (DOM shape, aria
//                    state, focus, input values, page/desk/mode/tool/view)?
//   * clipping     — does every open popover, menu and dialog stay inside
//                    the viewport?
//   * exceptions   — did the press raise an uncaught exception or a
//                    console error?
// Per desk × mode it also checks that no visible chrome control is
// covered by another (its center is hittable), that no two chrome
// controls overlap, that nothing scrolls the page sideways, and that
// typing into the page title, the Drive search, a code editor and a
// prose editor never fires a global hotkey (`m` opens the graph, `b`
// picks the brush, `z` undoes, `[`/`]` flip pages, …).
//
// Presses use real input (`clickQuery` hit-tests first), never a
// synthetic element click.
import { DESKTOP, MOBILE, DESK_IDS, reporter, startApp, scratchPage, clickDesk, clickMode, ev, realErrors, shot } from './flows_lib.js';

const want = process.argv.slice(2);
const VIEWPORTS = [DESKTOP, MOBILE].filter((v) => !want.length || want.includes(v.name));
const R = reporter('flows_naive_clickthrough');

// Controls a naive person may press but a suite must not: they leave the
// app, sign out, delete data, or open the OS print/fullscreen path that
// headless Chrome cannot return from. Each is covered by its own suite.
const DANGER = /delete|remove page|sign out|log ?out|forget|wipe|reset|erase|clear all|uninstall|download|export|print|present|fullscreen|install|copy link|publish|go live|leave/i;

// The typing hotkeys a focused text field must swallow (commands.lina DEFAULT_KEYS).
const HOTKEYS = 'mbwlxzyg[]=-';

/// Observable app state we compare around a typing burst.
const STATE = `(() => ({ desk: __lit.deskUi.get(), tool: __lit.tool, mode: __lit.mode, page: __lit.doc.name(), zoom: Math.round(__lit.zoom * 1000), graph: !!document.querySelector('.graphview, .pagegraph, [data-testid=page-graph]'), cards: __lit.cards.length }))()`;

// Overlays a press left open that Escape did not close: [{ after, open }].
const stuck = [];

async function restore(d, deskId, mode, page, after = '') {
    // Escape first (what a person does): it must close whatever a press opened.
    await d.key('Escape').catch(() => {});
    await d.frames(1);
    const left = await ev(d, `__flows.pops().filter((p) => !/deskbar|db-desk-wrap/.test(p.path))`).catch(() => []);
    if (after && left.length) {
        // a second Escape is fair (the first may have left a field), a third is not
        await d.key('Escape').catch(() => {});
        await d.frames(1);
        const still = await ev(d, `__flows.pops()`).catch(() => []);
        if (still.length) stuck.push({ after, open: still.map((p) => p.label + ' ' + p.path.split(' > ').slice(-2).join(' > ')) });
    }
    await ev(d, `(() => { __lit.deskUi.closeOverlays(); document.activeElement?.blur?.(); })()`).catch(() => {});
    if (await ev(d, `!!document.fullscreenElement`)) await ev(d, `document.exitFullscreen()`).catch(() => {});
    if (await ev(d, `!!__lit.present?.()`).catch(() => false)) await d.key('Escape').catch(() => {});
    if ((await ev(d, `__lit.doc.name()`)) !== page) await d.openPage(page, { timeout: 20000 });
    if ((await ev(d, `__lit.deskUi.get()`)) !== deskId) await clickDesk(d, deskId);
    await clickMode(d, mode);
    await d.frames(2);
}

/// True once the state signature moves off `before`; then waits for it
/// to hold still for 200ms, so a sheet that mounts after a lazy import is
/// on screen before the next check (and before Escape).
async function waitChange(d, before, ms = 1500) {
    const t0 = Date.now();
    let changed = false;
    let last = before;
    let stableSince = Date.now();
    while (Date.now() - t0 < ms + (changed ? 1000 : 0)) {
        const now = await ev(d, `__flows.sig()`);
        if (now !== before) changed = true;
        if (now !== last) {
            last = now;
            stableSince = Date.now();
        } else if (changed && Date.now() - stableSince >= 200) {
            return true;
        }
        await new Promise((r) => setTimeout(r, 50));
    }
    return changed;
}

/// Static layout checks for the current desk × mode.
async function layoutChecks(d, tag) {
    const occ = await ev(d, `__flows.occluded('chrome')`);
    R.ok(`${tag}: every visible chrome control is reachable at its center`, occ.length === 0, occ.slice(0, 4));
    const ov = await ev(d, `__flows.overlaps('chrome')`);
    R.ok(`${tag}: no two chrome controls overlap`, ov.length === 0, ov.slice(0, 4));
    const off = await ev(d, `__flows.offscreen('chrome')`);
    R.ok(`${tag}: no chrome control is cut off at the viewport edge`, off.length === 0, off.slice(0, 4));
    const clip = await ev(d, `__flows.clipped()`);
    R.ok(`${tag}: open popovers stay inside the viewport`, clip.length === 0, clip.slice(0, 3));
    const cut = await ev(d, `__flows.cutCards()`);
    R.ok(`${tag}: no card is cut off at the canvas edge`, cut.length === 0, cut.slice(0, 3));
    const ox = await ev(d, `__flows.pageOverflowX()`);
    R.ok(`${tag}: the page does not scroll sideways`, ox <= 1, `${ox}px wider than the viewport`);
}

/// Focus `target` with a real press, type the hotkeys, assert nothing global fired.
async function typingCheck(d, tag, what, targetExpr, { textOf, cleanup } = {}) {
    const exists = await ev(d, `(() => { const el = (${targetExpr}); return !!el && __flows.vis(el); })()`);
    if (!exists) return R.info(`${tag}: ${what} is not on screen here, typing check skipped`);
    // An editor openEditor already focused takes the keys as it is; a
    // second press could land on a drawer the person opened over it.
    const focused = await ev(d, `(() => { const el = (${targetExpr}); return !!el && (el === document.activeElement || el.contains(document.activeElement)); })()`);
    if (!focused) await d.clickQuery(targetExpr);
    await d.frames(2);
    const before = await ev(d, STATE);
    const probe = `q${HOTKEYS}`;
    await d.typeKeys(probe, { cps: 40 });
    await d.frames(3);
    const after = await ev(d, STATE);
    const landed = textOf ? await ev(d, textOf) : '';
    const fired = Object.keys(before).filter((k) => k !== 'cards' && before[k] !== after[k]);
    R.ok(`${tag}: typing into ${what} fires no global hotkey`, fired.length === 0 && !after.graph, { fired, before, after });
    if (textOf) R.ok(`${tag}: typed keys land in ${what}`, String(landed).includes('q' + HOTKEYS.slice(0, 4)), String(landed).slice(-60));
    if (cleanup) await cleanup();
}

async function runViewport(vp) {
    R.section(`${vp.name} ${vp.width}x${vp.height}`);
    const app = await startApp({ vp });
    const { d } = app;
    const page = 'zz-flows';
    try {
        await scratchPage(d, page);
        R.lap('booted, scratch page open');
        const tested = new Set();
        for (const deskId of DESK_IDS) {
            for (const mode of ['read', 'edit']) {
                const tag = `${vp.name}/${deskId}/${mode}`;
                await restore(d, deskId, mode, page);
                const errs0 = d.consoleErrors.length;
                await layoutChecks(d, tag);

                // Press every control once (header controls once per mode, desk chrome once per desk × mode).
                const list = await ev(d, `__flows.controls('chrome')`);
                let pressed = 0;
                const dead = [];
                const clippedAfter = [];
                const thrown = [];
                for (const c of list) {
                    const inHeader = c.path.includes('header.deskbar') || c.path.includes('deskbar');
                    const key = `${inHeader ? '' : deskId}/${inHeader ? mode : mode}/${c.path}/${c.label}`;
                    if (tested.has(key)) continue;
                    tested.add(key);
                    if (c.role === 'radio' && c.checked === 'true') continue;
                    if (DANGER.test(c.label)) continue;
                    if (c.tag === 'a' && /^https?:/.test(await ev(d, `(__flows.el(${c.id})?.getAttribute('href') || '')`))) continue;
                    // re-resolve: an earlier press may have re-rendered the chrome
                    const found = await ev(
                        d,
                        `(() => { const cs = __flows.controls('chrome'); const m = cs.find((x) => x.path === ${JSON.stringify(c.path)} && x.label === ${JSON.stringify(c.label)}); return m ? m.id : -1; })()`,
                    );
                    if (found < 0) continue;
                    const before = await ev(d, `__flows.sig()`);
                    const exc0 = d.uncaughtExceptions.length;
                    if (process.env.FLOWS_DEBUG) console.log(`    press ${tag} ${c.label}`);
                    try {
                        await d.clickQuery(`__flows.el(${found})`);
                    } catch (e) {
                        dead.push({ label: c.label, why: String(e.message).slice(0, 160) });
                        await restore(d, deskId, mode, page);
                        continue;
                    }
                    pressed++;
                    const changed = await waitChange(d, before);
                    if (!changed) dead.push({ label: c.label, path: c.path });
                    await d.frames(2);
                    const clip = await ev(d, `__flows.clipped()`);
                    if (clip.length) clippedAfter.push({ after: c.label, clip: clip.slice(0, 2) });
                    if (d.uncaughtExceptions.length > exc0) thrown.push({ after: c.label, exc: d.uncaughtExceptions.slice(exc0).map((x) => x.desc.split('\n')[0]) });
                    await restore(d, deskId, mode, page, `${tag} ${c.label}`);
                    const blocking = await ev(d, `__flows.pops()`).catch(() => []);
                    if (blocking.length) {
                        stuck.push({ after: `${tag} ${c.label} (after closeOverlays)`, open: blocking.map((p) => p.label + ' ' + p.path.split(' > ').slice(-2).join(' > ')) });
                        for (let i = 0; i < 3 && (await ev(d, `__flows.pops().length`)); i++) await d.key('Escape');
                    }
                }
                R.ok(`${tag}: ${pressed} presses, zero dead clicks`, dead.length === 0, dead);
                R.ok(`${tag}: every popover a press opened stayed inside the viewport`, clippedAfter.length === 0, clippedAfter);
                R.ok(`${tag}: zero uncaught exceptions from presses`, thrown.length === 0, thrown);

                // Typing must never leak into global hotkeys.
                await restore(d, deskId, mode, page);
                if (mode === 'edit') {
                    await typingCheck(d, tag, 'the page title', `document.querySelector('.db-title')`, {
                        textOf: `document.querySelector('.db-title')?.value`,
                        cleanup: async () => { await d.key('Escape'); await restore(d, deskId, mode, page); },
                    });
                }
                // The Drive picker's search box.
                await ev(d, `__lit.deskUi.openDrive('recent')`);
                await d.waitFor(`!!document.querySelector('[data-testid=drive-picker] .dp-search')`, { timeout: 5000, label: 'drive search' }).catch(() => {});
                await typingCheck(d, tag, 'the Drive search', `document.querySelector('[data-testid=drive-picker] .dp-search')`, {
                    textOf: `document.querySelector('[data-testid=drive-picker] .dp-search')?.value`,
                    cleanup: async () => restore(d, deskId, mode, page),
                });
                if (mode === 'edit') {
                    for (const kind of ['prose', 'code']) {
                        const opened = await openEditor(d, kind);
                        if (!opened) {
                            R.info(`${tag}: no way to open the ${kind} editor by pressing its card here`);
                            continue;
                        }
                        await typingCheck(d, tag, `the ${kind} editor`, `document.querySelector('.card .cm-editor.cm-focused .cm-content')`, {
                            textOf: `__lit.doc.cards().find((c) => c.kind === ${JSON.stringify(kind)})?.text ?? ''`,
                            cleanup: async () => { await d.key('Escape'); await scratchReset(d); await restore(d, deskId, mode, page); },
                        });
                    }
                }
                const errs = realErrors(d.consoleErrors.slice(errs0));
                R.ok(`${tag}: zero console errors`, errs.length === 0, errs.slice(0, 4));
                if (R.failed.some((f) => f.name.startsWith(tag))) await shot(d, `naive-${tag}`);
            }
        }
        R.ok(`${vp.name}: Escape closes every popover, menu and sheet a press opened`, stuck.length === 0, stuck.slice(0, 8));
        stuck.length = 0;
        R.ok(`${vp.name}: zero uncaught exceptions overall`, d.uncaughtExceptions.length === 0, d.uncaughtExceptions.map((x) => x.desc.split('\n')[0]).slice(0, 4));
    } finally {
        await app.close();
    }
}

/// Put the scratch page's cards back after a typing burst.
async function scratchReset(d) {
    await ev(d, `(() => {
        const want = { prose: '= Flows scratch\\n\\nA paragraph a person would write.', code: 'let n = 41 + 1\\ncheck n == 42\\n' };
        for (const [kind, text] of Object.entries(want)) {
            const c = __lit.doc.cards().find((x) => x.kind === kind);
            if (c && c.text !== text) __lit.doc.spliceCard(c.id, 0, c.text.length, text);
        }
        __lit.doc.dirty(); __lit.syncCards();
    })()`).catch(() => {});
}

/// Open a card's editor the way a person does: a press on the text, then a
/// double press if that did not do it. True once its editor has focus.
async function openEditor(d, kind) {
    const where = await ev(d, `(() => {
        const c = __lit.cards.find((x) => x.kind === ${JSON.stringify(kind)});
        const el = c && document.querySelector('.card[data-card-id="' + c.id + '"]');
        if (!el) return null;
        const r = el.getBoundingClientRect();
        const x = Math.min(innerWidth - 4, Math.max(4, r.left + Math.min(40, r.width / 2)));
        const y = Math.min(innerHeight - 4, Math.max(4, r.top + Math.min(r.height / 2, 24)));
        return { id: c.id, x, y };
    })()`);
    if (!where) return false;
    const focused = `!!document.querySelector('.card[data-card-id="${where.id}"] .cm-editor.cm-focused')`;
    await d.click(where.x, where.y);
    if (await d.waitFor(focused, { timeout: 1500, label: `${kind} editor` }).then(() => true, () => false)) return true;
    await d.click(where.x, where.y, { clickCount: 2 });
    return d.waitFor(focused, { timeout: 1500, label: `${kind} editor` }).then(() => true, () => false);
}

try {
    for (const vp of VIEWPORTS) await runViewport(vp);
} catch (e) {
    R.ok('suite ran to the end', false, String(e?.stack || e).slice(0, 600));
}
process.exit(R.finish());
