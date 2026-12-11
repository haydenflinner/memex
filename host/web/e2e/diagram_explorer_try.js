// "Blow up diagram": the accessible diagram explorer, driven with real
// input on two shipped pages.
//   1. `dsa-live-list`: the `l` picture (an array-backed linked list)
//      carries its parts in words before anything opens; ⤢ opens the
//      sheet; ArrowRight/ArrowLeft walk the real `next` pointers, the
//      live region says each node and its `next`, the halo follows,
//      `+`/`0` zoom and fit, Escape closes and gives focus back.
//   2. `alphabet/l-lever`: the `#fig("beam")` Draw figure walks shape by
//      shape in reading order, groups first.
//   3. The sheet has no overflow at 1440×900 and at 390×844.
// r[verify app.a11y.diagram-graph]
// r[verify app.a11y.diagram-explorer]
process.env.LIT_DEVNET_HUB ??= 'off';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const SHOT_DIR = process.env.SHOT_DIR || '/tmp/diagram-explorer-e2e';
mkdirSync(SHOT_DIR, { recursive: true });

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const ev = (body) => d.eval(body, true);
const shot = async (file) => {
    const p = join(SHOT_DIR, file);
    writeFileSync(p, Buffer.from((await d.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
    console.log(`  shot saved: ${p}`);
};
const metrics = (width, height, mobile) =>
    d.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 2, mobile });
const scheme = (value) => d.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value }] });

/** The pin for a `let`: a floating viz pin, or the in-flow card pin. */
/** Centre an element on the sheet through the page's own plane mapping
 *  (the sheet pans by transform, not by scroll), as a reader would
 *  scroll it into view. */
const centerEl = async (expr) => {
    const plane = await ev(`(() => { const el = (${expr});
        if (!el) return null;
        const r = el.getBoundingClientRect();
        const cr = document.querySelector('canvas').getBoundingClientRect();
        return __lit.s2p(r.x + r.width / 2 - cr.x, r.y + r.height / 2 - cr.y); })()`);
    if (plane) await ev(`__lit.centerOn(${plane[0]}, ${plane[1]})`);
    await d.frames(3);
};
const pinSel = (name) => `.vizpin[data-viz-name="${name}"], .cardpin[data-scene="${name}"]`;
const live = () => ev(`document.querySelector('.dx-live')?.textContent ?? ''`);
const haloExpr = `(() => {
    const st = document.querySelector('.dx-stage');
    const item = document.getElementById(st?.getAttribute('aria-activedescendant') ?? '');
    const hr = document.querySelector('.dx-halo')?.getBoundingClientRect();
    const ir = item?.getBoundingClientRect();
    return !!(hr && ir) && Math.abs(hr.x + hr.width / 2 - (ir.x + ir.width / 2)) < 3 && Math.abs(hr.y + hr.height / 2 - (ir.y + ir.height / 2)) < 3;
})()`;
const state = async () => {
    // the halo eases to its new place: give it the transition's time
    await d.poll(haloExpr, Boolean, { timeout: 2000 });
    return rawState();
};
const rawState = () =>
    ev(`(() => {
        const st = document.querySelector('.dx-stage');
        const halo = document.querySelector('.dx-halo');
        const id = st?.getAttribute('aria-activedescendant');
        const item = id ? document.getElementById(id) : null;
        const hr = halo?.getBoundingClientRect();
        const ir = item?.getBoundingClientRect();
        return {
            active: id,
            itemLabel: item?.getAttribute('aria-label') ?? null,
            itemSelected: item?.getAttribute('aria-selected') ?? null,
            haloFocus: halo?.dataset.focus ?? null,
            // the halo's centre sits on the focused item's centre
            haloOn: !!(hr && ir) && Math.abs(hr.x + hr.width / 2 - (ir.x + ir.width / 2)) < 3 && Math.abs(hr.y + hr.height / 2 - (ir.y + ir.height / 2)) < 3,
            focusInStage: document.activeElement === st,
            zoom: document.querySelector('.dx-zoom')?.textContent?.trim() ?? null,
            crumbs: document.querySelector('.dx-crumbs')?.textContent?.trim() ?? null,
        };
    })()`);
/** Overflow of the page, the sheet, and every box inside it. */
const overflow = () =>
    ev(`(() => {
        const sheet = document.querySelector('.dx-sheet');
        const r = sheet.getBoundingClientRect();
        const doc = document.scrollingElement;
        let outside = 0, worst = '';
        for (const el of sheet.querySelectorAll('.dx-head, .dx-head *, .dx-inspect, .dx-inspect *, .dx-stage')) {
            const b = el.getBoundingClientRect();
            if (!b.width && !b.height) continue;
            const over = Math.max(0, b.right - r.right, r.left - b.left, b.bottom - r.bottom, r.top - b.top);
            if (over > outside) { outside = over; worst = el.className || el.tagName; }
        }
        const ins = sheet.querySelector('.dx-inspect');
        return {
            w: r.width, h: r.height, vw: innerWidth, vh: innerHeight,
            page: Math.max(0, doc.scrollWidth - innerWidth),
            sheetX: sheet.scrollWidth - sheet.clientWidth,
            sheetY: sheet.scrollHeight - sheet.clientHeight,
            inspectX: ins.scrollWidth - ins.clientWidth,
            outside: Math.round(outside * 10) / 10, worst: String(worst).slice(0, 60),
            stage: (() => { const s = sheet.querySelector('.dx-stage').getBoundingClientRect(); return [s.x, s.y, s.width, s.height]; })(),
            inspect: (() => { const s = ins.getBoundingClientRect(); return [s.x, s.y, s.width, s.height]; })(),
        };
    })()`);

/** Step a pin's value to its last snapshot with real presses on ▶. */
async function lastStep(name) {
    // the snapshots arrive after the first picture: wait for the stepper
    await d.waitFor(`!!document.querySelector(${JSON.stringify(pinSel(name))})?.querySelector('.vizstep-pill')`, {
        timeout: 30000,
        label: `${name} snapshot stepper`,
    });
    for (let i = 0; i < 12; i++) {
        const more = await ev(`(() => {
            const b = document.querySelector(${JSON.stringify(pinSel(name))})?.querySelector('.vizstep-btn[aria-label="Next snapshot"]');
            return !!b && !b.disabled;
        })()`);
        if (!more) return;
        await d.clickQuery(`document.querySelector(${JSON.stringify(pinSel(name))}).querySelector('.vizstep-btn[aria-label="Next snapshot"]')`);
        await d.frames(3);
    }
}

async function openList() {
    await d.openPage('dsa-live-list', { listed: true, timeout: 120000 });
    await d.waitFor(`!!document.querySelector(${JSON.stringify(pinSel('l'))})?.querySelector('.dx-open')`, {
        timeout: 60000,
        label: 'l pin with a blow-up button',
    });
    await lastStep('l');
    await d.waitFor(
        `[...document.querySelectorAll('[data-dx-graph="l"] li')].some((li) => li.getAttribute('aria-label')?.startsWith('Node val 5'))`,
        { timeout: 20000, label: 'l parts list at the last step' },
    );
}

try {
    await metrics(1440, 900, false);
    // mint only the two pages this test opens, not the whole dev bundle
    await d.boot(BASE, { bundle: ['dsa-live-list', 'alphabet/l-lever'] });
    await d.waitForApp({ timeout: 120000 });
    // light mode is the primary look: pin it, whatever the clock says
    await scheme('light');
    await d.waitFor(`document.documentElement.dataset.theme === 'light'`, { timeout: 10000, label: 'light theme' });

    // ---- 1. the live linked list, before anything opens
    await openList();
    const inline = await ev(`(() => {
        const ul = document.querySelector('[data-dx-graph="l"]');
        const r = document.querySelector('[data-dx-graph="r"]');
        const items = [...(ul?.querySelectorAll('li') ?? [])];
        return {
            role: ul?.getAttribute('role'),
            label: ul?.getAttribute('aria-label'),
            items: items.map((li) => li.getAttribute('aria-label')),
            roles: items.every((li) => li.getAttribute('role') === 'listitem'),
            rItems: [...(r?.querySelectorAll('li') ?? [])].map((li) => li.getAttribute('aria-label')),
            btn: document.querySelector(${JSON.stringify(pinSel('l'))}).querySelector('.dx-open')?.getAttribute('aria-label'),
            tip: document.querySelector(${JSON.stringify(pinSel('l'))}).querySelector('.dx-open')?.getAttribute('title'),
        };
    })()`);
    console.log('  inline l:', JSON.stringify(inline.items));
    check('l picture carries a list of its parts (no modal open)', inline.role === 'list' && inline.roles && inline.items.length >= 5, JSON.stringify(inline));
    check('the list names the head pointer', inline.items[0]?.startsWith('l: List, head points to Node val 5'), inline.items[0]);
    check('Node 5 reads its value and next target', inline.items.includes('Node val 5, next points to Node val 9 at index 1. Index 2 of 3'), JSON.stringify(inline.items));
    check('Node 3 reads its null next', inline.items.includes('Node val 3, next is null. Index 0 of 3'), JSON.stringify(inline.items));
    // `r` shows its first snapshot (L42, before any push): an empty RList
    check('r (real references) has its own parts list', inline.rItems[0]?.startsWith('r: RList'), JSON.stringify(inline.rItems));
    check('blow-up button is named and tipped', inline.btn === 'Blow up diagram l' && inline.tip === 'Explore diagram (F)', JSON.stringify(inline));

    // ---- open with a real press on ⤢
    await d.clickQuery(`document.querySelector(${JSON.stringify(pinSel('l'))}).querySelector('.dx-open')`);
    await d.waitFor(`!!document.querySelector('.dx-sheet .dx-stage')`, { timeout: 15000, label: 'explorer sheet' });
    await d.waitFor(`document.activeElement === document.querySelector('.dx-stage')`, { timeout: 5000, label: 'stage focus' });
    await d.frames(4);
    const dlg = await ev(`(() => {
        const s = document.querySelector('.dx-sheet');
        const items = [...s.querySelectorAll('[role=treeitem]')];
        return {
            role: s.getAttribute('role'), modal: s.getAttribute('aria-modal'),
            tree: document.querySelector('.dx-stage').getAttribute('role'),
            items: items.length, named: items.every((i) => (i.getAttribute('aria-label') ?? '').length > 3),
            liveRole: document.querySelector('.dx-live')?.getAttribute('aria-live'),
        };
    })()`);
    check('sheet is a modal dialog with a tree of named items', dlg.role === 'dialog' && dlg.modal === 'true' && dlg.tree === 'tree' && dlg.items >= 5 && dlg.named, JSON.stringify(dlg));
    check('live region is polite', dlg.liveRole === 'polite', JSON.stringify(dlg));
    let s = await state();
    check('focus starts on the root', s.active === 'dx-n-0' && s.focusInStage && s.haloFocus === '0', JSON.stringify(s));
    const o1 = await overflow();
    console.log('  overflow 1440:', JSON.stringify(o1));
    check('sheet is 92vw × 88vh at 1440×900', Math.abs(o1.w - 0.92 * 1440) < 2 && Math.abs(o1.h - 0.88 * 900) < 2, JSON.stringify(o1));
    check('0px overflow at 1440×900', o1.page === 0 && o1.sheetX === 0 && o1.sheetY === 0 && o1.inspectX === 0 && o1.outside === 0, JSON.stringify(o1));

    // ---- walk the real next pointers
    await d.key('ArrowRight');
    await d.frames(2);
    s = await state();
    let said = await live();
    check('ArrowRight follows head to Node 5', s.active === 'dx-n-4' && s.itemSelected === 'true', JSON.stringify(s));
    check('live region says Node 5 and its next', said.startsWith('Node val 5, next points to Node val 9'), said);
    check('halo moves to Node 5', s.haloFocus === '4' && s.haloOn, JSON.stringify(s));
    await d.key('ArrowRight');
    await d.frames(2);
    s = await state();
    said = await live();
    check('ArrowRight follows next to Node 9', s.active === 'dx-n-3' && s.haloOn, JSON.stringify(s));
    check('live region says Node 9 points to Node 3', said.startsWith('Node val 9, next points to Node val 3'), said);
    check('breadcrumb shows the walk', s.crumbs === 'l → Node(5) → Node(9)', s.crumbs);
    const paper = await ev(`getComputedStyle(document.querySelector('.dx-sheet')).backgroundColor`);
    check('light theme gives the sheet white paper', paper === 'rgb(255, 255, 255)', paper);
    await shot('desktop-1440.png');
    await d.key('ArrowRight');
    await d.frames(2);
    said = await live();
    check('ArrowRight reaches Node 3 and its null next', said.startsWith('Node val 3, next is null'), said);
    await d.key('ArrowRight');
    await d.frames(2);
    s = await state();
    said = await live();
    check('ArrowRight at null stays and says so', s.active === 'dx-n-2' && said === 'next is null. End of the chain.', `${s.active} ${said}`);
    await d.key('ArrowLeft');
    await d.frames(2);
    s = await state();
    said = await live();
    check('ArrowLeft goes back along next to Node 9', s.active === 'dx-n-3' && said.startsWith('Node val 9'), `${s.active} ${said}`);
    await d.key('Home');
    await d.frames(2);
    s = await state();
    check('Home returns to the root', s.active === 'dx-n-0' && s.haloOn && s.crumbs === 'l', JSON.stringify(s));
    await d.key('+');
    await d.frames(2);
    s = await state();
    check('+ zooms in', s.zoom === '125%', s.zoom);
    await d.key('0');
    await d.frames(2);
    s = await state();
    check('0 resets to fit', s.zoom === '100%', s.zoom);
    await d.key('Escape');
    await d.waitForGone('.dx-sheet', { timeout: 5000 });
    await d.frames(3);
    const back = (await d.poll(`document.activeElement === document.querySelector(${JSON.stringify(pinSel('l'))}).querySelector('.dx-open')`, Boolean, { timeout: 2000 })).ok;
    check('Escape closes and gives focus back to ⤢', back, String(back));

    // ---- 2. a Draw figure
    await d.openPage('alphabet/l-lever', { listed: true, timeout: 120000 });
    await d.waitFor(`!!document.querySelector('.figpin[data-scene=beam] .dx-open')`, { timeout: 60000, label: 'beam figure with ⤢' });
    const figInline = await ev(`[...document.querySelectorAll('[data-dx-graph="beam"] li')].map((li) => li.getAttribute('aria-label'))`);
    console.log('  inline beam:', JSON.stringify(figInline.slice(0, 6)));
    check('figure carries its parts in words', figInline[0]?.startsWith('Figure beam, 560 × 270 px') && figInline.some((t) => t.startsWith('load, draggable')), JSON.stringify(figInline.slice(0, 4)));
    await d.clickQuery(`document.querySelector('.figpin[data-scene=beam] .dx-open')`);
    await d.waitFor(`document.activeElement === document.querySelector('.dx-stage')`, { timeout: 15000, label: 'figure stage focus' });
    await d.frames(4);
    const figSvg = await ev(`!!document.querySelector('.dx-fig svg') && document.querySelectorAll('.dx-svg [role=treeitem]').length`);
    check('figure renders as SVG with treeitems', figSvg >= 6, String(figSvg));
    await d.key('ArrowRight');
    await d.frames(2);
    said = await live();
    check('ArrowRight reads the first shape in reading order', said.startsWith('Text “drag the load, fulcrum or effort”'), said);
    let found = false;
    for (let i = 0; i < 6 && !found; i++) {
        await d.key('ArrowRight');
        await d.frames(2);
        said = await live();
        found = said.startsWith('load, draggable');
    }
    check('ArrowRight reaches the load group', found, said);
    await d.key('ArrowDown');
    await d.frames(2);
    said = await live();
    s = await state();
    check('ArrowDown enters the group: a 44 px square', said.startsWith('Square 44 px at (158, 96)') && s.haloOn, `${said} ${JSON.stringify(s)}`);
    await d.key('Escape');
    await d.waitForGone('.dx-sheet', { timeout: 5000 });
    await d.frames(3);
    const figBack = await ev(`document.activeElement === document.querySelector('.figpin[data-scene=beam] .dx-open')`);
    check('Escape gives focus back to the figure button', figBack, String(figBack));

    // ---- 3. phone size
    await metrics(390, 844, true);
    await d.frames(6);
    await openList();
    // the phone flow scrolls natively: bring the ⤢ to the middle, clear
    // of the bottom action row, and fall back to the sheet's own pan
    const btnExpr = `[...document.querySelectorAll(${JSON.stringify(pinSel('l'))})].map((p) => p.querySelector('.dx-open')).find((b) => b && b.getBoundingClientRect().width > 0)`;
    await ev(`(${btnExpr})?.scrollIntoView({ block: 'center', inline: 'center' })`);
    await d.frames(4);
    const hitOk = await ev(`(() => { const b = (${btnExpr}); const r = b.getBoundingClientRect(); const t = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2); return t === b || b.contains(t); })()`);
    if (!hitOk) await centerEl(btnExpr);
    await d.clickQuery(btnExpr);
    await d.waitFor(`document.activeElement === document.querySelector('.dx-stage')`, { timeout: 15000, label: 'phone stage focus' });
    await d.key('ArrowRight');
    await d.key('ArrowRight');
    await d.frames(4);
    const o2 = await overflow();
    console.log('  overflow 390:', JSON.stringify(o2));
    check('0px overflow at 390×844', o2.page === 0 && o2.sheetX === 0 && o2.sheetY === 0 && o2.inspectX === 0 && o2.outside === 0, JSON.stringify(o2));
    check('inspector sits under the stage on a phone', o2.inspect[1] >= o2.stage[1] + o2.stage[3] - 1 && o2.inspect[2] >= 380, JSON.stringify(o2));
    said = await live();
    check('phone walk says Node 9 too', said.startsWith('Node val 9, next points to Node val 3'), said);
    await state();
    await shot('mobile-390.png');
    await scheme('dark');
    await d.waitFor(`document.documentElement.dataset.theme === 'dark'`, { timeout: 10000, label: 'dark theme' });
    await d.frames(4);
    const dark = await ev(`getComputedStyle(document.querySelector('.dx-sheet')).backgroundColor`);
    check('dark theme gives the sheet a dark paper', dark === 'rgb(23, 18, 26)', dark);
    await shot('mobile-390-dark.png');
    await scheme('light');
    await d.key('Escape');
    await d.waitForGone('.dx-sheet', { timeout: 5000 });
} catch (e) {
    ok = false;
    console.error('  FAIL', e?.stack ?? e);
    await shot('failure.png').catch(() => {});
} finally {
    await d.close();
    await closeVite();
}
console.log(ok ? 'diagram explorer: ok' : 'diagram explorer: FAIL');
process.exit(ok ? 0 : 1);
