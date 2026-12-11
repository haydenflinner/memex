// Drive the `level` card's tile editor inside a live game page
// (brawl): flip into edit mode, pick a palette frame off the
// sprite-sheet strip, then stamp / drag / line / rect / fill / pick /
// erase on the map canvas and bank the grid through the ⬡ vortex
// chip. Every move is asserted against the card's CSV text. The same
// text `level_grid`/`level()` compile from, so a landed brush is a
// landed game change.
//
//   node e2e/level_try.js
//
// Synthetic PointerEvents (not CDP Input.*) feed the canvas so tile
// coords map straight through getBoundingClientRect, no pan/zoom
// math, and the card doesn't need to be on screen.
import { Driver, settled } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();

let pass = 0;
let failed = 0;
const check = (name, ok, extra = '') => {
    if (ok) {
        pass++;
        console.log(`  ok  ${name}`);
    } else {
        failed++;
        console.log(`FAIL  ${name}  ${extra}`);
    }
};

const d = await Driver.launch({ headless: true });
const ev = (expr, awaitPromise = true) => d.eval(expr, awaitPromise);

try {
    await d.boot(BASE);
    await d.waitForBundle({ names: ['brawl'] });
    await d.openPage('brawl');

    // Page-side helpers: parse a level card's text back into a spec,
    // and fire a pointer event at a tile coordinate.
    await ev(`(() => {
        window.__lvParse = (id) => {
            const c = __lit.cards.find((x) => x.id === id);
            if (!c) return null;
            const lines = c.text.split('\\n');
            const name = lines[0].trim();
            let tile = 24;
            const grid = [];
            for (const raw of lines.slice(1)) {
                const l = raw.trimEnd();
                if (!l.trim() && !grid.length) continue;
                const t = /^tile\\s+(\\d+)/.exec(l);
                if (t) { tile = +t[1]; continue; }
                if (/^[\\d,.\\s-]*$/.test(l))
                    grid.push(l === '' ? [-1] : l.split(',').map((f) => (f.trim() === '' || f.trim() === '.' ? -1 : parseInt(f.trim()) || 0)));
            }
            const w = Math.max(0, ...grid.map((r) => r.length));
            for (const r of grid) while (r.length < w) r.push(-1);
            return { name, tile, grid, w, h: grid.length, text: c.text };
        };
        // One pointer event aimed at tile (tx,ty) of the card's canvas.
        window.__lvFire = (id, type, tx, ty, btn = 0) => {
            const cnv = document.querySelector('[data-card-id="' + id + '"] .levelmap');
            const s = window.__lvParse(id);
            if (!cnv || !s) return null;
            const r = cnv.getBoundingClientRect();
            const wTiles = cnv.width / s.tile;
            const hTiles = cnv.height / s.tile;
            const x = r.left + ((tx + 0.5) / wTiles) * r.width;
            const y = r.top + ((ty + 0.5) / hTiles) * r.height;
            cnv.dispatchEvent(new PointerEvent(type, {
                bubbles: true, cancelable: true, composed: true,
                clientX: x, clientY: y, button: btn, buttons: btn === 0 ? 1 : 2,
                pointerId: 7, isPrimary: true,
            }));
            return [Math.round(x), Math.round(y)];
        };
        // Click palette frame i, offsetX is the picker, and synthetic
        // events don't always compute it, so force it.
        window.__lvPal = (id, i) => {
            const pal = document.querySelector('[data-card-id="' + id + '"] .levelpal');
            if (!pal) return false;
            const r = pal.getBoundingClientRect();
            const e = new PointerEvent('pointerdown', {
                bubbles: true, cancelable: true, clientX: r.left + i * 28 + 14, clientY: r.top + 14,
                button: 0, buttons: 1, pointerId: 8, isPrimary: true,
            });
            Object.defineProperty(e, 'offsetX', { get: () => i * 28 + 14 });
            pal.dispatchEvent(e);
            return true;
        };
        window.__lvTool = (id, t) => {
            const b = document.querySelector('[data-card-id="' + id + '"] .leveltools .lvlbtn[title="' + t + ' brush"]');
            if (!b) return false;
            b.click();
            return true;
        };
        // First grid tile matching pred, the tests hunt empty spots.
        window.__lvFind = (id, v) => {
            const s = window.__lvParse(id);
            for (let y = 0; y < s.h; y++) for (let x = 0; x < s.w; x++) if (s.grid[y][x] === v) return [x, y];
            return null;
        };
    })()`);

    // ——— a fresh level card on the game page, walled so every brush
    // has a deterministic playground (fill pockets are enclosed, a
    // flood into open space would repaint half the seeded arena) ———
    //   row0  wall 0×12          row3  wall
    //   row1  0 + 10 open + 0    row4  3-col wall, 6 open, 3-col wall
    //   row2  0 + 10 open + 0    row5  same as row4
    //                          row6  wall
    const lvText = [
        'testmap',
        'sheet tiles',
        'tile 24',
        'solid 0',
        '0,0,0,0,0,0,0,0,0,0,0,0',
        '0,,,,,,,,,,0',
        '0,,,,,,,,,,0',
        '0,0,0,0,0,0,0,0,0,0,0,0',
        '0,0,0,,,,,,,0,0,0',
        '0,0,0,,,,,,,0,0,0',
        '0,0,0,0,0,0,0,0,0,0,0,0',
    ].join('\n');
    const lvlId = await ev(`(() => {
        const id = __lit.doc.addCard(2200, 120, 320, 'level', ${JSON.stringify(lvText)});
        __lit.doc.setCardRect(id, 2200, 120, 320, 200);
        __lit.doc.dirty();
        __lit.syncCards();
        return id;
    })()`);
    check('level card created on the game page', !!lvlId, JSON.stringify(lvlId));
    const lvl = { id: lvlId };
    await ev(`__lit.centerOn(2200 + 160, 120 + 100)`);
    await d.waitFor(`document.querySelector('[data-card-id="${lvl.id}"] .levelmap')`, {
        timeout: 8000,
        label: 'level canvas',
    });
    check('level canvas in DOM', true);
    await ev(`__lit.mode = 'edit'`);
    await d.waitFor(`__lit.mode === 'edit'`, { timeout: 8000, label: 'edit mode' });
    await d.waitFor(`document.querySelector('[data-card-id="${lvl.id}"] .leveltools')`, {
        timeout: 8000,
        label: 'level tools row',
    });
    check('edit mode shows the tools row', true);

    const tools = await ev(`[...document.querySelectorAll('[data-card-id="${lvl.id}"] .leveltools .lvlbtn')].map((b) => b.title)`);
    check(
        'six brushes + undo/redo + vortex chip',
        tools.length === 9 &&
            JSON.stringify(tools.slice(0, 6)) ===
                JSON.stringify(['stamp brush', 'erase brush', 'line brush', 'rect brush', 'fill brush', 'pick brush']) &&
            tools[6].startsWith('undo the last edit') &&
            tools[7].startsWith('redo') &&
            tools[8].startsWith('bank the map'),
        JSON.stringify(tools),
    );
    const hdrs = await ev(`(() => {
        const q = (s) => document.querySelector('[data-card-id="${lvl.id}"] .leveltools ' + s);
        return {
            name: q('.levelname')?.value, sheet: q('.levelsheet')?.value,
            tile: q('.leveltile')?.value, solid: q('.levelsolid')?.value,
            pal: !!q('.levelpal'),
        };
    })()`);
    check('header fields populated', hdrs.name === 'testmap' && hdrs.sheet === 'tiles' && +hdrs.tile > 0 && !!hdrs.pal, JSON.stringify(hdrs));

    // The palette bakes the sheet's frames async, clicks before its
    // width lands are no-ops (n=0), so wait for at least 4 frames.
    await d.waitFor(`(document.querySelector('[data-card-id="${lvl.id}"] .levelpal')?.width ?? 0) >= 112`, {
        timeout: 30000,
        label: 'palette frames baked',
    });

    // ——— palette pick + stamp ———
    check('palette pick fires', await ev(`__lvPal('${lvl.id}', 2)`));
    const src0 = (await ev(`__lit.agentOp('source')`)).src;
    await ev(`__lvFire('${lvl.id}', 'pointerdown', 1, 1)`);
    await ev(`__lvFire('${lvl.id}', 'pointerup', 1, 1)`);
    const g1 = await settled(async () => await ev(`__lvParse('${lvl.id}').grid[1][1]`), (g1) => g1 === 2);
    check('stamp lands the picked frame', g1 === 2, `grid[1][1] = ${g1}`);
    const src1 = (await ev(`__lit.agentOp('source')`)).src;
    check('stamp reaches compiled source (level_grid)', src0 !== src1 && /fn level_grid/.test(src1));

    // ——— drag-stamp walks a line of tiles ———
    await ev(`__lvFire('${lvl.id}', 'pointerdown', 3, 1)`);
    await ev(`__lvFire('${lvl.id}', 'pointermove', 4, 1)`);
    await ev(`__lvFire('${lvl.id}', 'pointermove', 5, 1)`);
    await ev(`__lvFire('${lvl.id}', 'pointerup', 5, 1)`);
    const dragRow = await settled(async () => await ev(`__lvParse('${lvl.id}').grid[1].slice(3, 6)`), (dragRow) => JSON.stringify(dragRow) === '[2,2,2]');
    check('drag-stamp paints every tile it crosses', JSON.stringify(dragRow) === '[2,2,2]', JSON.stringify(dragRow));

    // ——— line brush: anchored span commits on release ———
    check('line tool selects', await ev(`__lvTool('${lvl.id}', 'line')`));
    await ev(`__lvFire('${lvl.id}', 'pointerdown', 1, 2)`);
    await ev(`__lvFire('${lvl.id}', 'pointermove', 5, 2)`);
    const mid = await settled(async () => await ev(`__lvParse('${lvl.id}').grid[2][3]`), (mid) => mid === -1);
    check('line ghosts without committing mid-drag', mid === -1, `mid=${mid}`);
    await ev(`__lvFire('${lvl.id}', 'pointerup', 5, 2)`);
    const lineRow = await settled(async () => await ev(`__lvParse('${lvl.id}').grid[2].slice(1, 6)`), (lineRow) => JSON.stringify(lineRow) === '[2,2,2,2,2]');
    check('line commits on release', JSON.stringify(lineRow) === '[2,2,2,2,2]', JSON.stringify(lineRow));

    // ——— rect brush fills the dragged span ———
    check('rect tool selects', await ev(`__lvTool('${lvl.id}', 'rect')`));
    await ev(`__lvFire('${lvl.id}', 'pointerdown', 7, 1)`);
    await ev(`__lvFire('${lvl.id}', 'pointermove', 8, 2)`);
    await ev(`__lvFire('${lvl.id}', 'pointerup', 8, 2)`);
    const rect = await settled(async () => await ev(`[...__lvParse('${lvl.id}').grid[1].slice(7, 9), ...__lvParse('${lvl.id}').grid[2].slice(7, 9)]`), (rect) => JSON.stringify(rect) === '[2,2,2,2]');
    check('rect fills all four tiles', JSON.stringify(rect) === '[2,2,2,2]', JSON.stringify(rect));

    // ——— flood fill takes a same-tile region ———
    check('fill tool selects', await ev(`__lvTool('${lvl.id}', 'fill')`));
    await ev(`__lvPal('${lvl.id}', 3)`);
    await ev(`__lvFire('${lvl.id}', 'pointerdown', 4, 4)`);
    await ev(`__lvFire('${lvl.id}', 'pointerup', 4, 4)`);
    const pocket = await settled(async () => await ev(`[...__lvParse('${lvl.id}').grid[4].slice(3, 9), ...__lvParse('${lvl.id}').grid[5].slice(3, 9)]`), (pocket) => JSON.stringify(pocket) === '[3,3,3,3,3,3,3,3,3,3,3,3]');
    check(
        'flood fill paints its walled pocket',
        JSON.stringify(pocket) === '[3,3,3,3,3,3,3,3,3,3,3,3]',
        JSON.stringify(pocket),
    );
    const outside = await ev(`__lvParse('${lvl.id}').grid[1][1]`);
    check('fill stays inside its pocket', outside === 2, `grid[1][1]=${outside}`);

    // ——— ↶ undoes the fill as ONE step, the rect gesture before it
    // survives (each pointer gesture breaks the splice coalescing) ———
    await ev(`document.querySelector('[data-card-id="${lvl.id}"] .leveltools .lvlbtn[title^="undo"]').click()`);
    await d.waitFor(`__lvParse('${lvl.id}').grid[4][4] === -1`, { timeout: 15000, label: 'fill undone' });
    const afterUndo = await ev(`({
        pocket: __lvParse('${lvl.id}').grid[4].slice(3, 9).every((t) => t === -1),
        rect: __lvParse('${lvl.id}').grid[1][7],
    })`);
    check('undo reverts the whole flood fill', afterUndo.pocket === true, JSON.stringify(afterUndo));
    check('undo leaves the earlier rect gesture alone', afterUndo.rect === 2, `grid[1][7]=${afterUndo.rect}`);

    // ——— ↷ brings the fill back ———
    await ev(`document.querySelector('[data-card-id="${lvl.id}"] .leveltools .lvlbtn[title^="redo"]').click()`);
    await d.waitFor(`__lvParse('${lvl.id}').grid[4][4] === 3`, { timeout: 15000, label: 'fill redone' });
    check('redo restores the fill', true);

    // ——— eyedropper: pick picks the tile under the click ———
    check('pick tool selects', await ev(`__lvTool('${lvl.id}', 'pick')`));
    await ev(`__lvFire('${lvl.id}', 'pointerdown', 4, 4)`);
    await ev(`__lvFire('${lvl.id}', 'pointerup', 4, 4)`); // synthetic events run their handlers synchronously
    // pick snaps back to stamp; the next stamp should land frame 3
    await ev(`__lvFire('${lvl.id}', 'pointerdown', 9, 1)`);
    await ev(`__lvFire('${lvl.id}', 'pointerup', 9, 1)`);
    const pRes = await settled(async () => await ev(`__lvParse('${lvl.id}').grid[1][9]`), (pRes) => pRes === 3);
    check('eyedropper picks the tile id under the click', pRes === 3, `stamped=${pRes}`);

    // ——— erase clears back to empty ———
    check('erase tool selects', await ev(`__lvTool('${lvl.id}', 'erase')`));
    await ev(`__lvFire('${lvl.id}', 'pointerdown', 9, 1)`);
    await ev(`__lvFire('${lvl.id}', 'pointerup', 9, 1)`);
    const eRes = await settled(async () => await ev(`__lvParse('${lvl.id}').grid[1][9]`), (eRes) => eRes === -1);
    check('erase clears the tile', eRes === -1, `tile=${eRes}`);

    // ——— ⬡ banks the map through the tape codec into a vortex line ———
    const bankBtn = `[data-card-id="${lvl.id}"] .leveltools .lvlbtn[title^="bank the map"]`;
    await ev(`document.querySelector('${bankBtn}').click()`);
    await d.waitFor(`__lvParse('${lvl.id}').text.includes('vortex')`, { timeout: 90000, label: 'vortex bank' });
    check('⬡ banks a vortex blob line', true);
    // the very next brush edit drops the stale blob
    await ev(`__lvTool('${lvl.id}', 'stamp')`);
    await ev(`__lvFire('${lvl.id}', 'pointerdown', 10, 2)`);
    await ev(`__lvFire('${lvl.id}', 'pointerup', 10, 2)`);
    const stale = await settled(async () => await ev(`__lvParse('${lvl.id}').text.includes('vortex')`), (stale) => stale === false);
    check('a brush edit after banking drops the stale blob', stale === false);

    // ——— leaving edit mode collapses back to the caption ———
    await ev(`__lit.mode = 'draw'`);
    const cap = await settled(async () => await ev(`document.querySelector('[data-card-id="${lvl.id}"] .levelcap')?.textContent`), (cap) => /▦\s*testmap/.test(cap ?? ''));
    check('draw mode shows the level caption', /▦\s*testmap/.test(cap ?? ''), cap);
    const toolsGone = await ev(`!document.querySelector('[data-card-id="${lvl.id}"] .leveltools')`);
    check('tools row hidden outside edit mode', toolsGone === true);

    console.log(`\n${pass} passed, ${failed} failed`);
    process.exitCode = failed ? 1 : 0;
} finally {
    await d.close();
    closeVite();
}
