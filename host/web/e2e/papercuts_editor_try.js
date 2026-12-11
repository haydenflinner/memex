// Editor papercuts the user hit while writing a page, through real input
// (host/web/lessons/devlog-papercuts-2026-12-04.memex):
//   1. Entering and leaving a prose card leaves its text where it was:
//      the format bar floats over the page, and the click that enters
//      the card puts the caret on the line under the pointer.
//   2. A press right of a line, inside the editor frame or on the paper
//      beside it, puts the caret at the end of that line; a press away
//      from the card's lines still leaves edit.
//   3. Enter pressed again and again moves the text below down, in the
//      editor and in the typeset picture alike.
//   4. Export page saves `<page name>.loro`, not `page.loro`.
//   5. The browser's own print, with the screen in the dark theme,
//      prints in the light theme and gives the dark theme back after.
import { mkdtempSync, existsSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { PNG } from 'pngjs';
import { Driver, eventually } from './drive.js';
import { serve } from './serve.js';

const PAGE = 'zz-papercuts';
const LINE = 13 * 1.3; // one body line of the bake, page units (proseskin PROSE_LINE)
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ args: ['--window-size=1400,900'] });
const results = [];
const T0 = Date.now();
const ok = (name, cond, detail = '') =>
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}  (${((Date.now() - T0) / 1000).toFixed(1)}s)`);
const ev = (expr) => d.eval(expr, true);
const js = JSON.stringify;
const dl = mkdtempSync(join(tmpdir(), 'papercuts-dl-'));

/// Rows of text in a screen rect: [top, bottom] runs of rows with more
/// than 3 bright pixels. The bake and the editor draw the same glyphs,
/// so the runs line up when the text has not moved.
async function bands(r) {
    const shot = await d.send('Page.captureScreenshot', { format: 'png' });
    const png = PNG.sync.read(Buffer.from(shot.data, 'base64'));
    const out = [];
    let start = -1;
    for (let y = Math.max(0, Math.floor(r.top)); y < Math.min(png.height, Math.ceil(r.bottom)); y++) {
        let n = 0;
        for (let x = Math.max(0, Math.floor(r.left)); x < Math.min(png.width, Math.ceil(r.right)); x++) {
            const i = (y * png.width + x) * 4;
            if ((png.data[i] + png.data[i + 1] + png.data[i + 2]) / 3 > 150) n++;
        }
        if (n > 3 && start < 0) start = y;
        if (n <= 3 && start >= 0) {
            out.push([start, y]);
            start = -1;
        }
    }
    return out;
}

/// The line the caret is on, and the caret's offset in it.
const caret = `(() => {
    const v = __lit.cmView(CARD);
    if (!v || !v.hasFocus) return { focused: false, mode: __lit.mode };
    const head = v.state.selection.main.head;
    const line = v.state.doc.lineAt(head);
    return { focused: true, mode: __lit.mode, line: line.text, off: head - line.from };
})()`;

try {
    // a dark screen, as the user's was
    await d.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }] });
    await d.boot(BASE);
    await d.openPage(PAGE);
    const card = await ev(`(() => {
        for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id);
        const id = __lit.doc.addCard(40, 40, 400, 'prose',
            '= Tour\\n\\nFirst paragraph of the tour.\\n\\n== Sub head\\n\\nBody under the sub head.\\n\\n=== Small head\\n\\nSecond paragraph ends here.');
        __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
        return id;
    })()`);
    const CARD = js(card);
    const cardSel = `.card[data-card-id="${card}"]`;
    const q = (s) => s.replaceAll('CARD', CARD);
    await d.waitFor(`!!__lit.proseBmp[${CARD}] && !!document.querySelector('${cardSel} .proseimg svg')`, { timeout: 60000, label: 'the prose card baked' });
    await ev(`__lit.centerOn(240, 120)`);
    await d.frames(4);
    // zoom in on the card with ctrl + wheel, the way a person does
    const c0 = await ev(`(() => { const r = document.querySelector('${cardSel}').getBoundingClientRect(); return { x: r.left + 20, y: r.top + 20 }; })()`);
    for (let i = 0; i < 8 && (await ev(`__lit.zoom`)) < 1.8; i++) {
        await d.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: c0.x, y: c0.y, deltaX: 0, deltaY: -200, modifiers: 2 });
        await d.frames(4);
    }
    const z = await ev(`__lit.zoom`);
    const rectNow = `(() => { const r = document.querySelector('${cardSel}').getBoundingClientRect(); return { left: r.left, top: r.top, right: r.right, bottom: r.bottom }; })()`;
    /// The card's screen rect once the view has stopped moving (a zoom
    /// eases in over a few frames): the same rect three frames running.
    const rect = async () => {
        let last = '';
        for (let i = 0; i < 60; i++) {
            const r = await ev(rectNow);
            const k = JSON.stringify(r);
            if (k === last) return r;
            last = k;
            await d.frames(3);
        }
        return ev(rectNow);
    };
    const r0 = await rect();
    ok('zoomed in to read the lines', z >= 1.8, `zoom ${z}`);
    const textBox = (r) => ({ left: r.left + 4, right: r.left + 380 * z, top: r.top - 2, bottom: r.top + 260 * z });

    // -- 1. entering and leaving does not move the text ---------------
    // r[verify app.edit.chrome-outset]
    const read = await bands(textBox(r0));
    ok('the reading face shows six lines of text', read.length === 6, js(read));
    const second = read[read.length - 1];
    await d.click(r0.left + 40 * z, (second[0] + second[1]) / 2);
    await d.waitFor(q(`__lit.cmView(CARD)?.hasFocus`), { label: 'the prose editor took the caret' });
    await d.frames(4);
    const at = await ev(q(caret));
    ok('the click that enters the card puts the caret on the line under it', at.line === 'Second paragraph ends here.', js(at));
    const edit = await bands(textBox(r0));
    const moved = read.map((b, i) => (edit[i] ? edit[i][0] - b[0] : NaN));
    ok('entering edit leaves every line where it was (±1 px)', edit.length === read.length && moved.every((m) => Math.abs(m) <= 1), `moved ${js(moved)} at zoom ${z.toFixed(2)}`);
    const bar = await ev(`(() => { const b = document.querySelector('${cardSel} .cm-pbar').getBoundingClientRect(); const c = document.querySelector('${cardSel}').getBoundingClientRect(); return { barBottom: b.bottom, cardTop: c.top, h: b.height }; })()`);
    ok('the format bar sits above the card, not in it', bar.h > 0 && bar.barBottom <= bar.cardTop, js(bar));
    await d.key('Escape');
    await d.waitFor(q(`!__lit.cmView(CARD)?.hasFocus`), { label: 'Escape left the card' });
    await d.frames(6);
    const back = await bands(textBox(r0));
    const moved2 = read.map((b, i) => (back[i] ? back[i][0] - b[0] : NaN));
    ok('leaving edit leaves every line where it was (±1 px)', back.length === read.length && moved2.every((m) => Math.abs(m) <= 1), js(moved2));

    // -- 2. a press beside a line keeps the caret ---------------------
    // r[verify app.edit.press-in-frame]
    const first = read[1];
    await d.click(r0.left + 40 * z, (first[0] + first[1]) / 2);
    await d.waitFor(q(`__lit.cmView(CARD)?.hasFocus`), { label: 'the editor took the caret again' });
    const rf = await ev(`(() => { const r = document.querySelector('${cardSel} .cm-editor').getBoundingClientRect(); return { left: r.left, right: r.right, top: r.top, bottom: r.bottom }; })()`);
    await d.click(rf.right - 6, (first[0] + first[1]) / 2);
    await d.frames(3);
    const inFrame = await ev(q(caret));
    ok('a press in the frame right of a line puts the caret at its end', inFrame.focused && inFrame.line === 'First paragraph of the tour.' && inFrame.off === inFrame.line.length, js(inFrame));
    const body = read[3];
    await d.click(rf.right + 40, (body[0] + body[1]) / 2);
    await d.frames(3);
    const beside = await ev(q(caret));
    ok('a press on the paper beside a line puts the caret at its end', beside.focused && beside.line === 'Body under the sub head.' && beside.off === beside.line.length, js(beside));
    await d.key('x');
    const typed = await ev(`__lit.doc.cards().find((c) => c.id === ${CARD}).text`);
    ok('typing after that press lands at the line end', typed.includes('Body under the sub head.x'), js(typed));
    await d.key('Backspace');
    await d.click(rf.right + 40, rf.bottom + 60 * z);
    await d.frames(3);
    const below = await ev(q(caret));
    ok('a press below the card still leaves edit', !below.focused, js(below));

    // -- 3. Enter moves the text below down ---------------------------
    // r[verify prose.blank-lines.space]
    const h0 = await ev(`__lit.proseBmp[${CARD}].h`);
    await d.frames(6);
    const r1 = await rect();
    const now = await bands(textBox(r1));
    const last = now[now.length - 1];
    await d.click(r1.left + 40 * z, (last[0] + last[1]) / 2);
    await d.waitFor(q(`__lit.cmView(CARD)?.hasFocus`), { label: 'the editor took the caret for Enter' });
    await d.key('Home');
    const lineTop = q(`(() => { const v = __lit.cmView(CARD); return v.coordsAtPos(v.state.doc.length).top; })()`);
    const before = await ev(lineTop);
    for (let i = 0; i < 3; i++) await d.key('Enter');
    await d.frames(4);
    const after = await ev(lineTop);
    const want = 3 * LINE * z;
    ok('three Enters move the last line down three lines in the editor', Math.abs(after - before - want) <= 2, `moved ${(after - before).toFixed(1)} px, wanted ${want.toFixed(1)}`);
    await d.key('Escape');
    await d.waitFor(`Math.abs(__lit.proseBmp[${CARD}].h - ${h0 + 3 * LINE}) < 0.5`, { timeout: 30000, label: `the bake grew by three lines (${(3 * LINE).toFixed(1)})` }).catch(() => {});
    const h1 = await ev(`__lit.proseBmp[${CARD}].h`);
    ok('the typeset picture grows by the same three lines', Math.abs(h1 - h0 - 3 * LINE) < 0.5, `bake ${h0.toFixed(1)} → ${h1.toFixed(1)}, wanted +${(3 * LINE).toFixed(1)}`);
    await d.frames(6);
    const grown = await bands(textBox(r1));
    const shift = grown.length ? grown[grown.length - 1][0] - last[0] : NaN;
    ok('on the page the last line sits three lines lower', Math.abs(shift - want) <= 2, `moved ${shift} px, wanted ${want.toFixed(1)}`);

    // -- 4. export saves under the page's name ------------------------
    // r[verify app.export.page.name]
    await d.send('Browser.setDownloadBehavior', { behavior: 'allow', downloadPath: dl, eventsEnabled: true });
    await d.key(' ');
    await d.waitFor(`!!document.querySelector('.cmdmenu input')`, { timeout: 5000, label: 'the command menu' });
    await d.typeKeys('export page');
    await d.settle(`[...document.querySelectorAll('.cmdrow')].some((r) => r.textContent.includes('export page (.loro)'))`, (t) => t === true, { timeout: 3000 });
    await d.clickQuery(`[...document.querySelectorAll('.cmdrow')].find((r) => r.textContent.includes('export page (.loro)'))`);
    await eventually(async () => existsSync(join(dl, `${PAGE}.loro`)) && !readdirSync(dl).some((f) => f.endsWith('.crdownload')), { timeout: 15000, interval: 200 });
    const files = existsSync(dl) ? readdirSync(dl) : [];
    ok(`export page saves ${PAGE}.loro`, files.includes(`${PAGE}.loro`), `saved ${js(files)}`);

    // -- 5. the browser's own print prints light ----------------------
    // r[verify ink.print.browser.light]
    // A listener added after the app's sees the print as the browser
    // lays it out: `beforeprint` handlers run before the print layout.
    await ev(`(() => {
        window.__printSeen = null;
        window.addEventListener('beforeprint', () => {
            const fills = [...document.querySelectorAll('#print-sheet .proseimg svg [fill]')].map((e) => e.getAttribute('fill').toLowerCase());
            window.__printSeen = {
                theme: document.documentElement.dataset.theme,
                sheet: !!document.querySelector('#print-sheet .psheetdom .card'),
                head: !!document.querySelector('#print-sheet .print-head'),
                title: !!document.querySelector('#print-sheet .pagetitle'),
                fills: [...new Set(fills)].slice(0, 6),
            };
        }, { once: true });
    })()`);
    const theme0 = await ev(`document.documentElement.dataset.theme`);
    const pdf = await d.send('Page.printToPDF', { printBackground: true, preferCSSPageSize: true }, { timeout: 90000 });
    const seen = await ev(`window.__printSeen`);
    ok('the screen was dark before the print', theme0 === 'dark', theme0);
    ok('the browser print lays out in the light theme', seen?.theme === 'light' && seen.sheet, js(seen));
    ok('the print stamps no title over the sheet', seen && !seen.head && !seen.title, js(seen));
    ok('the printed prose is in the light ink', seen && seen.fills.length > 0 && seen.fills.every((f) => f === '#1b1b1b' || f === 'none' || f.startsWith('url')), js(seen?.fills));
    ok('the print produced a page', (pdf?.data?.length ?? 0) > 1000, `${pdf?.data?.length} base64 chars`);
    await d.waitFor(`document.documentElement.dataset.theme === 'dark'`, { timeout: 5000, label: 'the dark theme came back' }).catch(() => {});
    ok('the dark theme comes back after the print', (await ev(`document.documentElement.dataset.theme`)) === 'dark');
} catch (e) {
    results.push(`FAIL ${e?.stack ?? e}`);
} finally {
    await d.close();
    await closeVite();
    rmSync(dl, { recursive: true, force: true });
}
for (const r of results) console.log(`  ${r}`);
const failed = results.filter((r) => r.startsWith('FAIL')).length;
console.log(failed ? `papercuts_editor: ${failed} FAILED` : 'papercuts_editor: all ok');
process.exit(failed ? 1 : 0);
