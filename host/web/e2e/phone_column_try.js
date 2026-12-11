// The phone column in the reading view (390 × 844, touch): code shows
// on a document page, folds on an app page, a game never floats over
// the text, and the touch tap rule holds (a swipe that starts on a link,
// a fold row or a card scrolls the column and opens nothing; a tap
// opens it). Touches go through CDP `Input.dispatchTouchEvent`, so the
// browser's own scroll and click logic decides, as on a phone.
//
//   LIT_BASE=http://127.0.0.1:5191/ node e2e/phone_column_try.js
//   SHOTS=/some/dir node e2e/phone_column_try.js
//
// r[verify app.phone.flow.source] r[verify app.phone.flow.fold]
// r[verify app.read.game] r[verify app.read.tap] r[verify app.read.touch]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { writeFileSync, mkdirSync } from 'node:fs';

const { base, close } = await serve();
const SHOTS = process.env.SHOTS ?? null;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
let ok = true;
const check = (n, c, det = '') => {
    console.log(`  ${c ? 'ok' : 'FAIL'} ${n}${c ? '' : ` — ${det}`}`);
    if (!c) ok = false;
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const d = await Driver.launch({ reader: true });
const shot = async (name) => {
    if (!SHOTS) return;
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`${SHOTS}/${name}.png`, Buffer.from(s.data, 'base64'));
};
const touch = (type, pts) =>
    d.send('Input.dispatchTouchEvent', { type, touchPoints: pts.map(([x, y]) => ({ x, y, id: 1, radiusX: 4, radiusY: 4, force: 1 })) });
/// A finger lands at (x, y) and slides dy px (negative: up, the column
/// scrolls down), then lifts.
async function swipe(x, y, dx, dy) {
    await touch('touchStart', [[x, y]]);
    const n = 12;
    for (let i = 1; i <= n; i++) {
        await touch('touchMove', [[x + (dx * i) / n, y + (dy * i) / n]]);
        await sleep(16);
    }
    await touch('touchEnd', []);
    await sleep(500);
}
async function tap(x, y) {
    await touch('touchStart', [[x, y]]);
    await sleep(60);
    await touch('touchEnd', []);
    await sleep(600);
}
const colTop = () => d.eval(`document.querySelector('.cards.phoneflow')?.scrollTop ?? -1`);
/// The centre of the first element matching `sel` that sits fully on
/// screen below the bar, after scrolling it there.
async function onScreen(sel) {
    return d.eval(`(() => {
        const el = [...document.querySelectorAll(${JSON.stringify(sel)})].find((e) => e.getBoundingClientRect().height > 0);
        if (!el) return null;
        el.scrollIntoView({ block: 'center' });
        const r = el.getBoundingClientRect();
        return [Math.round(r.left + Math.min(r.width / 2, 60)), Math.round(r.top + r.height / 2)];
    })()`);
}

try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await d.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
    await d.boot(base, { bundle: true });

    console.log('a document page: nu/nu-quick-tour');
    await d.openPage('nu/nu-quick-tour', { timeout: 60000 });
    await d.waitFor(`!!document.querySelector('.cards.phoneflow')`, { timeout: 20000, label: 'column' });
    // r[verify app.phone.flow.label]
    const writeLane = await d.eval(`(() => {
        const col = document.querySelector('.cards.phoneflow');
        const write = document.querySelector('.quickcap');
        return write && {
            clipBottom: col.getBoundingClientRect().top + col.clientTop + col.clientHeight,
            writeTop: write.getBoundingClientRect().top,
        };
    })()`);
    check('the column clips above Write so it cannot cover card labels',
        !!writeLane && writeLane.clipBottom <= writeLane.writeTop, JSON.stringify(writeLane));
    const actionLane = await d.eval(`(() => {
        const col = document.querySelector('.cards.phoneflow');
        const row = document.querySelector('.phone-actions.actionrow');
        if (!row) return null;
        const controls = [...row.querySelectorAll('.heraldbubble, .joincap, .quickcap, .mobplay, .phonereaderbtn')]
            .map(el => el.getBoundingClientRect());
        return {
            clipBottom: col.getBoundingClientRect().top + col.clientTop + col.clientHeight,
            controls: controls.map(r => ({ top: r.top, left: r.left, right: r.right })),
            width: innerWidth,
        };
    })()`);
    check('phone controls fit below the column without covering cards or one another',
        !!actionLane && actionLane.controls.length >= 3 && actionLane.controls.every((r, i) =>
            r.top >= actionLane.clipBottom && r.left >= (actionLane.controls[i - 1]?.right ?? 0) &&
            r.right <= actionLane.width), JSON.stringify(actionLane));
    await d.eval(`document.querySelector('.phonereaderbtn').focus()`);
    await d.key('Enter');
    const menuHit = await d.eval(`(() => {
        const r = document.querySelector('.heraldbubble').getBoundingClientRect();
        const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
        return { menuOwnsHit: !!hit?.closest('.phonemenu, .prscrim'), hit: hit?.outerHTML.slice(0, 160) };
    })()`);
    check('the page menu or its scrim covers the herald', menuHit.menuOwnsHit, menuHit.hit);
    await d.key('Escape');
    await sleep(2000);
    const src = await d.eval(`[...document.querySelectorAll('.cards.phoneflow > .card.flowsource')].map((c) => {
        const r = c.getBoundingClientRect(); return { w: Math.round(r.width), h: Math.round(r.height), folded: c.classList.contains('flowfolded') }; })`);
    check('its source cards are in the column', src.length > 0, JSON.stringify(src));
    check('none folded, all shown at the column width', src.every((c) => !c.folded && c.h > 30 && c.w >= 340 && c.w <= 362), JSON.stringify(src));
    const sideways = () => d.eval(`(() => { const c = document.querySelector('.cards.phoneflow'); return c.scrollWidth - c.clientWidth; })()`);
    check('the page does not scroll sideways (WCAG 1.4.10)', (await sideways()) <= 1, String(await sideways()));
    await shot('column-doc');

    console.log('a lesson: htc/htc-pictures (code cards)');
    await d.openPage('htc/htc-pictures', { timeout: 60000 });
    await sleep(2500);
    const code = await d.eval(`(() => {
        const c = [...document.querySelectorAll('.cards.phoneflow > .card.flowsource')].find((c) => c.querySelector('.cm-line'));
        if (!c) return null;
        const line = c.querySelector('.cm-line');
        const sc = c.querySelector('.cm-scroller');
        return { fz: getComputedStyle(line).fontSize, folded: c.classList.contains('flowfolded'), w: Math.round(c.getBoundingClientRect().width), sw: sc.scrollWidth, cw: sc.clientWidth, ws: getComputedStyle(line).whiteSpace };
    })()`);
    check('a code card shows its lines, unfolded, at the column width', !!code && !code.folded && code.w >= 340, JSON.stringify(code));
    check('its lines do not wrap', code?.ws === 'pre', JSON.stringify(code));
    check('…and the page still does not scroll sideways', (await sideways()) <= 1, String(await sideways()));

    // a long line scrolls sideways inside the card under a finger
    const wide = await d.eval(`(() => {
        const c = [...document.querySelectorAll('.cards.phoneflow > .card.flowsource')].find((c) => { const s = c.querySelector('.cm-scroller'); return s && s.scrollWidth > s.clientWidth + 20; });
        if (!c) return null;
        c.scrollIntoView({ block: 'center' });
        const s = c.querySelector('.cm-scroller'); s.scrollLeft = 0;
        const r = s.getBoundingClientRect();
        c.dataset.e2eWide = '1';
        return [Math.round(r.left + r.width * 0.7), Math.round(r.top + Math.min(r.height / 2, 30))];
    })()`);
    if (wide) {
        await swipe(wide[0], wide[1], -150, 0);
        const left = await d.eval(`document.querySelector('[data-e2e-wide] .cm-scroller').scrollLeft`);
        check('a sideways swipe on a long line scrolls it', left > 20, `scrollLeft ${left}`);
        const t0 = await colTop();
        await swipe(wide[0], wide[1], 0, -250);
        check('an up swipe on the same code scrolls the column', (await colTop()) > t0 + 50, `${t0} → ${await colTop()}`);
    } else console.log('  (no code line wider than the column on this page: the sideways case is skipped)');

    // a swipe that starts on a link scrolls; a tap follows it
    const link = await onScreen('.cards.phoneflow .proselink');
    if (link) {
        const page = await d.eval(`__lit.doc.name()`);
        const t0 = await colTop();
        await swipe(link[0], link[1], 0, -220);
        check('a swipe that starts on a link scrolls the column', (await colTop()) > t0 + 50, `${t0} → ${await colTop()}`);
        check('…and does not follow it', (await d.eval(`__lit.doc.name()`)) === page);
        const l2 = await onScreen('.cards.phoneflow .proselink');
        await tap(l2[0], l2[1]);
        await sleep(1500);
        check('a tap on a link follows it', (await d.eval(`__lit.doc.name()`)) !== page, await d.eval(`__lit.doc.name()`));
    } else check('the lesson has a link to swipe on', false);

    console.log('a docs page: docs/doc-nina-lit (monospace blocks)');
    await d.openPage('docs/doc-nina-lit', { timeout: 60000 });
    await sleep(2500);
    const pre = await d.eval(`(() => {
        const el = [...document.querySelectorAll('.cards.phoneflow pre, .cards.phoneflow .cm-scroller')].find((e) => e.scrollWidth > e.clientWidth + 20);
        if (!el) return null;
        el.scrollIntoView({ block: 'center' });
        el.scrollLeft = 0;
        el.dataset.e2ePre = '1';
        const r = el.getBoundingClientRect();
        return [Math.round(r.left + r.width * 0.7), Math.round(r.top + Math.min(r.height / 2, 30))];
    })()`);
    if (pre) {
        await swipe(pre[0], pre[1], -150, 0);
        const left = await d.eval(`document.querySelector('[data-e2e-pre]').scrollLeft`);
        const what = await d.eval(`(() => { const e = document.querySelector('[data-e2e-pre]'); return e.tagName + '.' + e.className + ' in ' + e.closest('.card')?.className; })()`);
        check('a sideways swipe on a wide monospace block scrolls it', left > 20, `scrollLeft ${left} on ${what}`);
    } else console.log('  (no monospace block wider than the column on this page)');

    console.log('an app page: games/mimo');
    await d.openPage('games/mimo', { timeout: 60000 });
    await sleep(3000);
    const fold = await d.eval(`(() => { const b = document.querySelector('.cards.phoneflow .flowfold'); return b ? { text: b.textContent.trim(), expanded: b.getAttribute('aria-expanded') } : null; })()`);
    check('its code is a folded row, not dropped', !!fold && /code · \d+ lines/.test(fold.text) && fold.expanded === 'false', JSON.stringify(fold));
    const floating = await d.eval(`[...document.querySelectorAll('canvas')].some((c) => { const p = c.parentElement; const r = c.getBoundingClientRect(); return r.width > 150 && r.height > 150 && getComputedStyle(p).position === 'absolute' && getComputedStyle(p).display !== 'none' && !p.closest('.card'); })`);
    check('no game window floats over the column', !floating);
    check('▶ play is offered', await d.eval(`!!document.querySelector('.mobplay')`));
    await shot('column-app');

    const row = await onScreen('.cards.phoneflow .flowfold');
    const t0 = await colTop();
    await swipe(row[0], row[1], 0, -200);
    check('a swipe that starts on the fold row scrolls the column', (await colTop()) > t0 + 50, `${t0} → ${await colTop()}`);
    check('…and leaves it folded', (await d.eval(`document.querySelector('.flowfold').getAttribute('aria-expanded')`)) === 'false');
    const row2 = await onScreen('.cards.phoneflow .flowfold');
    await tap(row2[0], row2[1]);
    const opened = await d.eval(`(() => { const b = document.querySelector('.flowfold'); const c = b.closest('.card'); return { exp: b.getAttribute('aria-expanded'), lines: c.querySelectorAll('.cm-line').length, shown: getComputedStyle(c.querySelector('.card-editor')).display }; })()`);
    check('a tap opens it in place, the code readable', opened.exp === 'true' && opened.lines > 3 && opened.shown !== 'none', JSON.stringify(opened));
    check('the open code keeps the page from scrolling sideways', (await sideways()) <= 1, String(await sideways()));
    await shot('column-app-open');

    // a sprite caption no longer copies on a press
    const cap = await onScreen('.cards.phoneflow .spritecopy');
    if (cap) {
        await d.eval(`__lit.status = ''`);
        await swipe(cap[0], cap[1], 0, -150);
        check('a swipe across a sprite caption copies nothing', !/copied/.test(await d.eval(`__lit.status`)), await d.eval(`__lit.status`));
        check('a reader sees no rename button', await d.eval(`!document.querySelector('.cards.phoneflow button.spritecapname')`));
    }

    // ▶ play opens the game full screen; leaving full screen stops it
    // a real tap: a game start wants a trusted gesture
    const play = await onScreen('.mobplay');
    await tap(play[0], play[1]);
    await d.waitFor(`document.querySelector('.shell.gamefs') !== null`, { timeout: 45000, label: 'game full screen' }).catch(() => {});
    const fs = await d.eval(`!!document.querySelector('.shell.gamefs')`);
    check('▶ play opens the game full screen', fs);
    await shot('column-app-play');
} finally {
    await d.close?.();
    await close?.();
}
console.log(ok ? 'phone column: all ok' : 'phone column: FAILURES');
process.exit(ok ? 0 : 1);
