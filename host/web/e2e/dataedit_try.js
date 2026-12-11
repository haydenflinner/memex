// Data-card spreadsheet controls (draw mode):
//   1. dblclick a body card → the .dgedit overlay opens; typing +
//      Enter commits through the card's text (one splice, undoable).
//   2. Sheet keys: Enter steps down, Tab steps right, arrows move,
//      Home/End and Ctrl+arrow hit the edges.
//   3. Header th's rename the same way; +row / +col grow the table
//      (a new column opens its header editor).
//   4. TSV paste splices a block in at the selection; Escape cancels
//      an open edit without touching the text.
//   5. The name tab: double-press opens the rename, committing through
//      the same whole-card write; the ⤒ button loads a .csv/.tsv file.
//   6. PgUp/PgDn jump a screenful; ⤢ opens the fullscreen overlay,
//      same grid, edits write back, esc closes.
import { Driver, eventually, settled } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);

let id = null;
const cardText = () => ev(`__lit.cards.find((c) => c.id === '${id}')?.text`);
const selPos = () =>
    ev(`(() => {
        const s = document.querySelector('[data-card-id="${id}"] .dgsel');
        if (!s) return null;
        const tr = s.closest('tr');
        const inBody = !!s.closest('tbody');
        return { tag: s.tagName, col: s.cardIndex, row: tr.rowIndex, body: inBody };
    })()`);
const dblAt = async (expr) => {
    const box = await ev(`(() => { const el = (${expr}); if (!el) return null; const r = el.getBoundingClientRect(); return [r.left + r.width/2, r.top + r.height/2]; })()`);
    if (!box) throw new Error('no element for dblclick');
    await d.click(box[0], box[1]);
    await d.mouse('mousePressed', box[0], box[1], { clickCount: 2 });
    await d.mouse('mouseReleased', box[0], box[1], { clickCount: 2 });
};

try {
    await d.boot(BASE);
    await d.openPage('zz-dataedit');

    // A small table to drive.
    id = await ev(`(() => {
        const cid = __lit.doc.addCard(120, 900, 520, 'data', 'bills\\na,b\\n1,2\\n3,4');
        __lit.doc.dirty();
        __lit.syncCards();
        return cid;
    })()`);
    await d.waitFor(
        `!!document.querySelector('[data-card-id="${id}"] .datagrid')`,
        { timeout: 10000, label: 'datagrid mounted' },
    );
    await ev(`__lit.centerOn(120 + 260, 900 + 80)`);
    await d.frames();

    const td = (r, c) => `document.querySelector('[data-card-id="${id}"] .datatab tbody tr:nth-child(${r}) td:nth-child(${c})')`;
    const th = (c) => `document.querySelector('[data-card-id="${id}"] .datatab thead th:nth-child(${c})')`;
    const long = 'A long note that does not fit in the visible table cell. '.repeat(12).trim();
    const text = await cardText();
    await ev(`__lit.doc.spliceCard("${id}", 0, ${text.length}, ${JSON.stringify(text.replace('1,2', long + ',2'))}); __lit.doc.dirty(); __lit.syncCards();`);
    check('a long cell wraps and still exposes its full value on hover', await d.holds(
        `(() => { const cell = ${td(1, 1)}; const value = cell?.querySelector('.dgvalue'); return cell?.title === ${JSON.stringify(long)} && value?.scrollHeight > value.clientHeight && getComputedStyle(value).webkitLineClamp === '3'; })()`,
        { timeout: 3000 },
    ));
    await ev(`__lit.doc.spliceCard("${id}", 0, ${text.length + long.length - 1}, ${JSON.stringify(text)}); __lit.doc.dirty(); __lit.syncCards();`);
    await d.waitFor(`${td(1, 1)}?.textContent === '1'`);

    const wide = await ev(`(() => {
        const header = 'key,id,stage,at,cycles,elapsed_seconds,provenance,note,source';
        const row = 'a'.repeat(180) + ',' + 'env.a-very-long-identifier-that-needs-a-prefix' +
            ',compile,2026-12-07T02:21:36Z,1,30,measured,A long note,https://example.com/' + 'a'.repeat(80);
        const cid = __lit.doc.addCard(800, 900, 520, 'data', 'wide\\n' + header + '\\n' + row);
        __lit.doc.dirty();
        __lit.syncCards();
        return cid;
    })()`);
    check('inline grid scrolls instead of squeezing readable columns', await d.holds(
        `(() => {
            const view = document.querySelector('[data-card-id="${wide}"] .dataview');
            const table = view?.querySelector('.datatab');
            const header = table?.tHead?.rows[0];
            const key = table?.tBodies[0]?.rows[0]?.cells[0];
            const idValue = key?.parentElement.cells[1].querySelector('.dgvalue');
            return header?.cells.length === 9 && table.scrollWidth > view.clientWidth &&
                [...header.cells].every(th => th.scrollWidth <= th.clientWidth) &&
                [0, 7, 8].every(i => key.parentElement.cells[i].querySelector('.dgvalue').clientWidth >= 144) &&
                [2, 3, 4, 5, 6].every(i => {
                    const cell = key.parentElement.cells[i];
                    return getComputedStyle(cell).whiteSpace === 'nowrap' && cell.scrollWidth <= cell.clientWidth;
                }) &&
                key.querySelector('.dgvalue')?.scrollHeight > key.querySelector('.dgvalue')?.clientHeight &&
                key.title === 'a'.repeat(180) && idValue.scrollWidth > idValue.clientWidth &&
                idValue.parentElement.title === 'env.a-very-long-identifier-that-needs-a-prefix';
        })()`,
        { timeout: 3000 },
    ));

    const wideCard = `[data-card-id="${wide}"]`;
    const viewport = await ev('({ width: innerWidth, height: innerHeight, deviceScaleFactor: devicePixelRatio, mobile: false })');
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
    await ev(`__lit.centerOn(1060, 980)`);
    await d.frames();
    const expand = `document.querySelector('${wideCard} .dataexpand')`;
    await d.clickQuery(expand);
    check('Expand fits all nine columns in a desktop viewport', await d.holds(
        `(() => {
            const grid = document.querySelector('.zoomed${wideCard} .datagrid');
            return grid?.querySelector('thead tr').cells.length === 9 && grid.scrollWidth === grid.clientWidth;
        })()`, { timeout: 3000 },
    ));
    await d.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
    const keyCell = `document.querySelector('.zoomed${wideCard} tbody td')`;
    const popup = `document.querySelector('${wideCard} .dgfullcell:popover-open')`;
    await d.tapQuery(keyCell);
    check('touch selects a clipped cell and shows its full text', await d.holds(
        `${keyCell}?.classList.contains('dgsel') && ${popup}?.lastElementChild.textContent === 'a'.repeat(180)`,
        { timeout: 3000 },
    ));
    const closeFull = `(${popup})?.querySelector('button')`;
    if (await ev(`!!(${closeFull})`)) await d.tapQuery(closeFull);
    check('touch dismisses the full value without clearing selection', await d.holds(
        `!(${popup}) && ${keyCell}?.classList.contains('dgsel')`, { timeout: 3000 },
    ));
    await d.send('Emulation.setTouchEmulationEnabled', { enabled: false });
    await d.clickQuery(expand);
    await d.waitFor(`!document.querySelector('.zoomed${wideCard}')`, { label: 'wide card closed' });
    await d.send('Emulation.setDeviceMetricsOverride', viewport);
    await ev(`__lit.centerOn(380, 980)`);
    await d.frames();

    // 1, dblclick card (1,1)="1", type 9, Enter → text + move down.
    await dblAt(td(1, 1));
    await d.waitFor(`!!document.querySelector('[data-card-id="${id}"] .dgedit')`, { label: 'editor open' });
    await d.type('9');
    await d.key('Enter');
    check('dblclick-edit commits to card text', await eventually(async () => (await cardText()) === 'bills\na,b\n9,2\n3,4'), await cardText());
    let p = await selPos();
    check('Enter steps down', p?.tag === 'TD' && p?.row === 2 && p?.col === 0, JSON.stringify(p));
    check('hover reveals the full cell value after an edit', (await ev(`${td(1, 1)}?.title`)) === '9');

    // 2, tab right, arrows, edges. (Two data rows: dr 0 is the header
    // line, so the body tops out at rowIndex 2.)
    await d.key('Tab');
    p = await settled(selPos, (p) => p?.row === 2 && p?.col === 1);
    check('Tab steps right', p?.row === 2 && p?.col === 1, JSON.stringify(p));
    await d.key('ArrowUp');
    p = await settled(selPos, (p) => p?.row === 1 && p?.col === 1);
    check('arrow moves', p?.row === 1 && p?.col === 1, JSON.stringify(p));
    await d.key('ArrowDown');
    p = await settled(selPos, (p) => p?.row === 2 && p?.col === 1);
    check('ArrowDown → last row', p?.row === 2 && p?.col === 1, JSON.stringify(p));
    await d.key('Home');
    p = await settled(selPos, (p) => p?.col === 0);
    check('Home → row start', p?.col === 0, JSON.stringify(p));
    await d.key('End');
    p = await settled(selPos, (p) => p?.col === 1);
    check('End → row end', p?.col === 1, JSON.stringify(p));
    await d.key('ArrowUp', { modifiers: 2 }); // Ctrl
    p = await settled(selPos, (p) => p?.tag === 'TH');
    check('Ctrl+Up → header line', p?.tag === 'TH', JSON.stringify(p));
    // Shift-Tab off the top-left clamps, doesn't leave the grid.
    await d.key('ArrowLeft', { modifiers: 2 });
    await d.key('Tab', { modifiers: 8 });
    p = await settled(selPos, (p) => p?.tag === 'TH' && p?.col === 0);
    check('Shift-Tab clamps at the corner', p?.tag === 'TH' && p?.col === 0, JSON.stringify(p));

    // 3, header rename via dblclick (select-all, so typing replaces).
    await dblAt(th(1));
    await d.waitFor(`!!document.querySelector('[data-card-id="${id}"] .dgedit')`, { label: 'header editor' });
    await d.type('alpha');
    await d.key('Enter');
    check('header rename commits', await eventually(async () => (await cardText()) === 'bills\nalpha,b\n9,2\n3,4'), await cardText());

    // Escape cancels: edit "9" → "99" → Esc keeps "9".
    await dblAt(td(1, 1));
    await d.waitFor(`!!document.querySelector('[data-card-id="${id}"] .dgedit')`, { label: 'editor open 2' });
    await d.type('99');
    await d.key('Escape');
    // negative check: wait for the editor to close, then the text must be unchanged
    await d.waitForGone(`[data-card-id="${id}"] .dgedit`);
    check('Escape cancels the edit', (await cardText()) === 'bills\nalpha,b\n9,2\n3,4', await cardText());

    // 4. +row appends an empty row; +col appends a named column and
    // opens its header editor for renaming.
    await ev(`(() => {
        const b = [...document.querySelectorAll('[data-card-id="${id}"] .dgctl button')]
            .find((x) => x.textContent === '+ row');
        b.click();
    })()`);
    check('+row appends a row', await eventually(async () => (await cardText()) === 'bills\nalpha,b\n9,2\n3,4\n,'), await cardText());
    p = await selPos();
    check('+row selects the new row', p?.row === 3 && p?.body, JSON.stringify(p));

    await ev(`(() => {
        const b = [...document.querySelectorAll('[data-card-id="${id}"] .dgctl button')]
            .find((x) => x.textContent === '+ col');
        b.click();
    })()`);
    check('+col appends a named column', await eventually(async () => (await cardText()) === 'bills\nalpha,b,col_3\n9,2,\n3,4,\n,,'), await cardText());
    await d.waitFor(`!!document.querySelector('[data-card-id="${id}"] .dgedit')`, { label: 'new-col editor' });
    await d.type('gamma');
    await d.key('Enter');
    check('new column renames on commit', await eventually(async () => (await cardText()) === 'bills\nalpha,b,gamma\n9,2,\n3,4,\n,,'), await cardText());

    // 5, TSV paste into the grid at the selection (row 1, col 1).
    await ev(`(() => { (${td(1, 1)}).dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0 })); })()`);
    await settled(selPos, (p) => p?.row === 1 && p?.col === 0);
    await ev(`(() => {
        const g = document.querySelector('[data-card-id="${id}"] .datagrid');
        const dt = new DataTransfer();
        dt.setData('text/plain', '7\\t8\\n9\\t10');
        g.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }));
    })()`);
    check(
        'TSV paste splices a block at the selection',
        await eventually(async () => (await cardText()) === 'bills\nalpha,b,gamma\n7,8,\n9,10,\n,,'),
        await cardText(),
    );
    p = await selPos();
    check('paste selects its bottom-right', p?.row === 2 && p?.col === 1, JSON.stringify(p));

    // A paste extending past the edge grows the table.
    await ev(`(() => { (${td(3, 3)}).dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0 })); })()`);
    await settled(selPos, (p) => p?.row === 3 && p?.col === 2);
    await ev(`(() => {
        const g = document.querySelector('[data-card-id="${id}"] .datagrid');
        const dt = new DataTransfer();
        dt.setData('text/plain', '11\\t12');
        g.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }));
    })()`);
    check(
        'paste past the edge grows the table',
        await eventually(async () => (await cardText()) === 'bills\nalpha,b,gamma,col_4\n7,8,,\n9,10,,\n,,11,12'),
        await cardText(),
    );

    // 6, name-tab rename: a double-press on the tab opens an input
    // seeded with the name (selected); typing + Enter rewrites the
    // card's first line and leaves the CSV untouched.
    await dblAt(`document.querySelector('[data-card-id="${id}"] .dataname')`);
    await d.waitFor(`!!document.querySelector('[data-card-id="${id}"] .datanameedit')`, {
        label: 'name editor',
    });
    await d.type('ledger');
    await d.key('Enter');
    check(
        'name-tab rename rewrites line 1',
        await eventually(async () => (await cardText()) === 'ledger\nalpha,b,gamma,col_4\n7,8,,\n9,10,,\n,,11,12'),
        await cardText(),
    );

    // 7, the ⤒ button's file pick re-baselines the table. (The pick
    // itself is a real <input type=file> change, headless just swallows
    // the dialog the click asks for.)
    const big = 'p,q\n' + Array.from({ length: 40 }, (_, i) => `r${i + 1},v${i + 1}`).join('\n');
    await ev(`(() => {
        [...document.querySelectorAll('[data-card-id="${id}"] .databtn')]
            .find((b) => b.textContent === '⤒').click();
    })()`);
    await ev(`(() => {
        const dt = new DataTransfer();
        dt.items.add(new File(['h\\th\\n1\\t2\\n3\\t4'], 'up.tsv'));
        const fi = document.querySelector('input.datafile');
        fi.files = dt.files;
        fi.dispatchEvent(new Event('change', { bubbles: true }));
    })()`);
    check(
        'file load splices TSV→CSV, name kept',
        await eventually(async () => (await cardText()) === 'ledger\nh,h\n1,2\n3,4'),
        await cardText(),
    );
    // …and a big CSV the same way, also the table PgDn wants.
    await ev(`(() => {
        [...document.querySelectorAll('[data-card-id="${id}"] .databtn')]
            .find((b) => b.textContent === '⤒').click();
    })()`);
    await ev(`(() => {
        const dt = new DataTransfer();
        dt.items.add(new File([${JSON.stringify(big)}], 'up.csv', { type: 'text/csv' }));
        const fi = document.querySelector('input.datafile');
        fi.files = dt.files;
        fi.dispatchEvent(new Event('change', { bubbles: true }));
    })()`);
    check('file load splices a big CSV', await eventually(async () => (await cardText()) === `ledger\n${big}`), await cardText());

    // 8, pgUp/PgDn jump a screenful (measured off the rendered rows,
    // mirroring pageRows()).
    await ev(`(() => { (${td(1, 1)}).dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0 })); })()`);
    await settled(selPos, (p) => p?.row === 1 && p?.col === 0);
    const pr = await ev(`(() => {
        const g = document.querySelector('[data-card-id="${id}"] .datagrid');
        const rh = g.querySelector('.datatab tr').getBoundingClientRect().height;
        let view = window.innerHeight;
        for (let n = g.parentElement; n; n = n.parentElement) {
            const oy = getComputedStyle(n).overflowY;
            if (oy === 'auto' || oy === 'scroll') { view = n.clientHeight; break; }
        }
        return Math.max(1, Math.floor(view / rh) - 1);
    })()`);
    check('a screenful is > 1 row', pr > 1, String(pr));
    await d.key('PageDown');
    p = await settled(selPos, (p) => p?.row === 1 + pr && p?.col === 0);
    check('PageDown jumps a screenful', p?.row === 1 + pr && p?.col === 0, JSON.stringify({ p, pr }));
    await d.key('PageUp');
    p = await settled(selPos, (p) => p?.row === 1 && p?.col === 0);
    check('PageUp jumps back', p?.row === 1 && p?.col === 0, JSON.stringify({ p, pr }));
    await d.key('ArrowDown', { modifiers: 2 }); // Ctrl+Down → last row (dr 40)
    await settled(selPos, (p) => p?.row === 40);
    await d.key('PageUp');
    p = await settled(selPos, (p) => p?.row === 40 - pr);
    check('PageUp climbs a screenful from the bottom', p?.row === 40 - pr, JSON.stringify({ p, pr }));

    // 9. ⤢ fullscreens the card in place (the `.datazoom` overlay was
    // replaced by the any-card zoom in 7238012: the card box itself
    // gets `.zoomed`): same grid, edits land through the same write
    // path, esc backs out (also when the grid is hot).
    const zoomed = `!!document.querySelector('.card.zoomed[data-card-id="${id}"]')`;
    const zoomBtn = `document.querySelector('[data-card-id="${id}"] .dataexpand')`;
    await ev(`${zoomBtn}.click()`);
    await d.waitFor(zoomed, { label: 'card zoomed' });
    await d.key('Escape');
    // APP BUG: a focused grid's Esc only blurs the grid, dataGrid.svelte
    // (`case 'Escape'`) preventDefaults it, and App.svelte's editor key
    // layer skips its `cardZoom` unwind when `e.defaultPrevented`, so the
    // zoom needs a second Esc. The ⤢ title promises "esc backs out".
    check('esc backs out of the zoom', await d.holds(`!(${zoomed})`, { timeout: 3000 }));
    if (await ev(zoomed)) await d.key('Escape'); // keep the walk going past the bug
    await d.waitFor(`!(${zoomed})`, { timeout: 3000, label: 'zoom closed' });

    await ev(`${zoomBtn}.click()`);
    await d.waitFor(zoomed, { label: 'card zoomed again' });
    // edit inside the zoomed grid → commits to the card's text
    await dblAt(td(1, 1));
    await d.waitFor(`!!document.querySelector('[data-card-id="${id}"] .dgedit')`, { label: 'zoomed editor' });
    await d.type('zz');
    await d.key('Enter');
    const edited =
        `ledger\np,q\nzz,v1\n` + Array.from({ length: 39 }, (_, i) => `r${i + 2},v${i + 2}`).join('\n');
    check('zoomed edit writes back', await eventually(async () => (await cardText()) === edited), await cardText());
    // PgDn inside the zoomed grid scrolls its body to keep up
    const scrolled = `(() => {
        for (const el of document.querySelectorAll('[data-card-id="${id}"] *')) {
            const oy = getComputedStyle(el).overflowY;
            if ((oy === 'auto' || oy === 'scroll') && el.scrollTop > 0) return el.scrollTop;
        }
        return 0;
    })()`;
    await d.key('PageDown');
    await d.key('PageDown');
    check('zoomed scroll follows the selection', await d.holds(`${scrolled} > 0`, { timeout: 3000 }), String(await ev(scrolled)));
    await d.key('Escape');
    check('esc backs out from a hot grid', await d.holds(`!(${zoomed})`, { timeout: 3000 })); // same APP BUG as above
    if (await ev(zoomed)) await d.key('Escape');

    // The page-level Tab shortcut must not fire while the grid is hot.
    check('grid kept draw mode', (await ev(`__lit.mode`)) === 'draw', await ev(`__lit.mode`));

} catch (e) {
    console.log('  FAIL', e.message);
    ok = false;
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
