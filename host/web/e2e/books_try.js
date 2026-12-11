/**
 * Shelves / books / switcher e2e. Shipped pages are named by where they
 * live and claim their book, book indexes claim their shelf, the
 * switcher starts at the shelves and folds two levels, the parts bin
 * lists only when searched for, old bare names still land, and menu
 * cursors wrap at the edges.
 *
 *   node e2e/books_try.js
 */
import { Driver, eventually } from './drive.js';
import { serve } from './serve.js';

let passed = 0;
let failed = 0;
function check(name, cond, detail = '') {
    if (cond) {
        passed++;
        console.log(`  ok   ${name}`);
    } else {
        failed++;
        console.log(`  FAIL ${name}${detail ? ` — ${detail}` : ''}`);
    }
}

const { base: BASE, close: closeVite } = await serve();

const driver = await Driver.launch({ headless: true });
try {
    await driver.boot(BASE, { bundle: true });
    // Seeds reconcile async, wait for the help book's last leaf.
    await driver.waitFor(
        `__lit.pages.some(p => (p.name === 'help-menu' || p.name.endsWith('/help-menu')))`,
        { timeout: 30000 },
    );

    // -- names and claims ----------------------------------------------------
    // r[verify bundle.ns]
    // A shipped page is the site owner's: `nina/games/pong`. The checks
    // below name pages as the bundle does, without the owner.
    const full = await driver.eval(`__lit.pages.map(p => p.name)`);
    check('every shipped page is under nina/', full.filter((n) => n.startsWith('nina/')).length > 100 && !full.includes('games/pong'), `${full.filter((n) => n.startsWith('nina/')).length} of ${full.length}`);
    const names = full.map((n) => n.replace(/^nina\//, ''));
    for (const n of ['shelf/play', 'shelf/make', 'play/games', 'games/pong', 'make/man', 'man/man-kit', 'man/tidy-tables', 'guide/help', 'help/help-pages', 'parts/game-kit', 'learn/n2t', 'n2t/hack'])
        check(`page '${n}' seeded`, names.includes(n));
    check('no shipped page keeps a bare common word', !['pong', 'games', 'help', 'man', 'game-kit', 'curriculum'].some((n) => names.includes(n)));
    const claimsOf = async (ns, want) =>
        driver.eval(`(() => {
            const b = __lit.book;
            const ps = __lit.pages.filter(p => p.name.startsWith(${JSON.stringify('nina/' + ns + '/')}));
            return ps.length > 1 && ps.every(p => b[p.id] === ${JSON.stringify(want)});
        })()`);
    check('man leaves claim [[make/man]]', await eventually(() => claimsOf('man', 'make/man'), { timeout: 30000 }));
    check('help leaves claim [[guide/help]]', await claimsOf('help', 'guide/help'));
    check('nand2tetris leaves claim [[learn/n2t]]', await claimsOf('n2t', 'learn/n2t'));
    check(
        'book indexes claim their shelf',
        await driver.eval(`(() => {
            const b = __lit.book, id = (n) => __lit.pages.find(p => p.name === 'nina/' + n)?.id;
            return b[id('make/man')] === 'shelf/make' && b[id('play/games')] === 'shelf/play' && b[id('learn/dsa')] === 'shelf/learn';
        })()`),
    );

    // r[verify shelf.dsa-split]
    await driver.openPage('learn/dsa', { listed: true });
    check(
        'dsa index lists dsa only',
        await driver.holds(`(() => {
            const rows = __lit.doc.texts().map(t => t.content.trim()).filter(t => t.startsWith('[[') && !t.startsWith('[[shelf/'));
            return rows.length > 10 && rows.every(t => t.startsWith('[[dsa/dsa-'));
        })()`, { timeout: 3000 }),
    );
    // r[verify shelf.games-only]
    await driver.openPage('play/games', { listed: true });
    const gameRows = `__lit.doc.texts().map(t => t.content.trim()).filter(t => t.startsWith('[[') && !t.startsWith('[[shelf/'))`;
    check(
        'games index lists only games',
        await driver.holds(`(() => {
            const rows = ${gameRows};
            return rows.length > 10 && rows.every(t => t.startsWith('[[games/')) && !rows.some(t => /kit|samples|artbank/.test(t));
        })()`, { timeout: 3000 }),
        // the rows that are not a game, or all of them when there are too few
        await driver.eval(`(() => { const rows = ${gameRows}; const bad = rows.filter(t => !t.startsWith('[[games/') || /kit|samples|artbank/.test(t)); return (bad.length ? bad : rows).slice(0, 6).join(' ') + ' (' + rows.length + ' rows)'; })()`),
    );

    // r[verify bundle.old-names]
    // An old bare name still opens the shipped page it was.
    await driver.eval(`__lit.openPage('tidy-tables')`, true);
    await driver.waitFor(`__lit.doc.name() === 'nina/man/tidy-tables'`, { timeout: 15000, label: 'tidy-tables lands on man/tidy-tables' });
    check('old name [[tidy-tables]] lands on man/tidy-tables', true);
    await driver.eval(`location.hash = '#/fur-elise'`);
    await driver.waitFor(`__lit.doc.name() === 'nina/music/fur-elise'`, { timeout: 15000, label: '#/fur-elise lands on music/fur-elise' });
    check('old deep link #/fur-elise lands on music/fur-elise', true);

    // r[verify shelf.front-door]
    await driver.openPage('welcome', { listed: true });
    check(
        'the front door lists the six shelves',
        await driver.holds(`(() => {
            const t = __lit.doc.texts().map(t => t.content).join(' ');
            return ['play', 'learn', 'guide', 'work', 'make', 'reference'].every(s => t.includes('[[nina.family/shelf/' + s + '|'));
        })()`, { timeout: 3000 }),
    );
    // r[verify nav.host-fallback] With no host answering (this run has
    // none), a shelf link opens the desk's own shelf page and mints no
    // blank `nina.family/…` page.
    await driver.eval(`__lit.openPage('nina.family/shelf/play')`, true);
    await driver.waitFor(`__lit.doc.name() === 'nina/shelf/play'`, { timeout: 15000, label: 'shelf link lands on shelf/play' }).catch(() => {});
    check('a shelf link with no host lands on the desk\'s shelf/play', (await driver.eval(`__lit.doc.name()`)) === 'nina/shelf/play', await driver.eval(`__lit.doc.name()`));
    check('…and mints no nina.family/shelf/play page', !(await driver.eval(`__lit.pages.some((p) => p.name === 'nina.family/shelf/play')`)));

    // -- switcher: shelves, two levels --------------------------------------
    // r[verify shelf.fold]
    const rowsNow = `[...document.querySelectorAll('.pagemenu .pgrow')].map(r => r.textContent.trim())`;
    await driver.eval('__lit.openMenu()');
    await driver.waitFor(`!!document.querySelector('.pagemenu')`, { timeout: 8000 });
    const top = await driver.eval(rowsNow);
    check(
        'browse mode starts at the shelves',
        ['play', 'learn', 'guide', 'work', 'make', 'reference'].every((s) => top.includes(s)),
        top.join(', '),
    );
    check(
        'books, leaves and the parts bin fold away',
        !['games', 'man', 'pong', 'man-kit', 'parts', 'game-kit', 'help'].some((n) => top.includes(n)),
        top.join(', '),
    );
    // → on the `make` shelf opens its books, → on `man` opens its pages.
    const go = async (label) => {
        const i = await driver.eval(`(${rowsNow}).indexOf(${JSON.stringify(label)})`);
        const at = await driver.eval(`[...document.querySelectorAll('.pagemenu .pgrow')].findIndex(r => r.classList.contains('sel'))`);
        for (let k = at; k < i; k++) await driver.key('ArrowDown');
        for (let k = at; k > i; k--) await driver.key('ArrowUp');
    };
    await go('make');
    await driver.key('ArrowRight');
    check(
        '→ on a shelf lists its books',
        await eventually(async () => {
            const m = await driver.eval(`[...document.querySelectorAll('.pagemenu .pgrow.member')].map(r => r.textContent.trim())`);
            return ['man', 'gpu', 'drawing-with-nina', 'cad'].every((n) => m.includes(n));
        }),
    );
    check('a shelf\'s book rows carry their own ▤ expander', await driver.eval(`document.querySelectorAll('.pagemenu li .booktag').length >= 7`));
    await go('man');
    await driver.key('ArrowRight');
    check(
        '→ on a book under its shelf lists its pages, a level deeper',
        await eventually(async () => await driver.eval(`[...document.querySelectorAll('.pagemenu .pgrow.member.deep')]
            .some(r => r.textContent.trim() === 'tidy-tables')`)),
    );
    await driver.key('ArrowLeft');
    check(
        '← collapses the book again',
        await eventually(async () => await driver.eval(`document.querySelectorAll('.pagemenu .pgrow.member.deep').length === 0`)),
    );
    await go('make');
    await driver.key('ArrowLeft');
    check(
        '← collapses the shelf',
        await eventually(async () => await driver.eval(`document.querySelectorAll('.pagemenu .pgrow.member').length === 0`)),
    );

    // r[verify shelf.parts]
    // The parts bin lists when asked for.
    await driver.type('game-kit');
    check(
        'search finds a kit in the parts bin',
        await eventually(async () => (await driver.eval(rowsNow)).some((r) => r.startsWith('game-kit'))),
    );
    for (let i = 0; i < 8; i++) await driver.key('Backspace');
    await driver.type('parts');
    check(
        'searching the bin by name lists its pages',
        await eventually(async () => {
            const r = await driver.eval(rowsNow);
            return r.some((x) => x.startsWith('parts')) && r.some((x) => x.startsWith('img')) && r.some((x) => x.startsWith('samples'));
        }),
    );
    for (let i = 0; i < 5; i++) await driver.key('Backspace');

    // a query unfolds, the leaf itself is reachable
    await driver.type('tidy');
    check(
        'search surfaces a folded leaf',
        await eventually(async () => (await driver.eval(rowsNow)).some((r) => r.startsWith('tidy-tables'))),
    );
    // the cursor sits on ＋ new (a query no page is named), ↓ wraps to
    // the top row, then down to the leaf
    // ＋ new renders first, the rows after it keep their order
    const at = await driver.eval(`[...document.querySelectorAll('.pagemenu .pgrow:not(.new)')].map(r => r.textContent.trim()).findIndex(r => r.startsWith('tidy-tables'))`);
    await driver.key('ArrowDown');
    for (let k = 0; k < at; k++) await driver.key('ArrowDown');
    await driver.key('Enter');
    await driver.waitFor(`__lit.doc.name() === 'nina/man/tidy-tables'`, { timeout: 8000 });
    check('⏎ opened the leaf', true);

    // -- ＋ new survives the full-text hits --------------------------------
    // r[verify app.pages.menu-fast.enter] A name no page has: ＋ new is the
    // first row and selected, and stays selected when the full-text hits
    // land after the typing pause (they used to shift the index onto a
    // content match, and ⏎ opened that page instead of creating one).
    await driver.eval('__lit.openMenu()');
    await driver.waitFor(`!!document.querySelector('.pagemenu')`, { timeout: 8000 });
    await driver.type('my first page');
    await new Promise((r) => setTimeout(r, 2500));
    const newRow = await driver.eval(`(() => { const r = document.querySelector('.pagemenu .pgrow'); return { first: r?.classList.contains('new'), sel: r?.classList.contains('sel'), n: document.querySelectorAll('.pagemenu .pgrow').length }; })()`);
    check('＋ new is the first row and selected after the hits land', newRow.first && newRow.sel, JSON.stringify(newRow));
    await driver.key('Enter');
    await driver.waitFor(`__lit.doc.name() === 'my first page'`, { timeout: 8000 });
    check('⏎ created the page', true);
    // r[verify app.open.title-visible] A new page opens with its title on
    // screen below the tools, and the start-typing card in view.
    await new Promise((r) => setTimeout(r, 1200));
    const fresh = await driver.eval(`(() => {
        const t = document.querySelector('.pagetitle .pt')?.getBoundingClientRect();
        const a = document.querySelector('aside')?.getBoundingClientRect();
        const h = document.querySelector('.blankhint')?.getBoundingClientRect();
        const top = a && a.width > a.height ? a.bottom : 0;
        return { title: t && t.top >= top - 2 && t.bottom < innerHeight, hint: !!h && h.top >= top - 2 && h.bottom < innerHeight, t: t && Math.round(t.top), top: Math.round(top) };
    })()`);
    check('the new page shows its title below the tools', fresh.title, JSON.stringify(fresh));
    check('…and the start-typing card in view', fresh.hint, JSON.stringify(fresh));
    // r[verify app.newcard.below] The toolbar's ＋, clicked, adds the card
    // under the last card in view, in its column.
    await driver.eval(`(() => { const c = __lit.cards[0]; __lit.doc.spliceCard(c.id, 0, 0, 'let a = 1'); __lit.doc.dirty(); __lit.syncCards(); })()`);
    await new Promise((r) => setTimeout(r, 600));
    await driver.eval(`document.querySelector('.newcard').click()`);
    await driver.waitFor(`!!document.querySelector('.cmdq')`, { timeout: 5000, label: 'kind menu' });
    await driver.key('Enter');
    await new Promise((r) => setTimeout(r, 800));
    const placed = await driver.eval(`(() => { const cs = __lit.cards.slice().sort((a, b) => a.y - b.y); return cs.map((c) => [Math.round(c.x), Math.round(c.y), Math.round(c.h)]); })()`);
    check('＋ puts the new card under the last one, same column', placed.length === 2 && placed[1][0] === placed[0][0] && placed[1][1] > placed[0][1], JSON.stringify(placed));
    // leave the new card, so the keys below reach the page, not the editor
    await driver.key('Escape');
    await driver.eval(`(document.activeElement)?.blur?.()`);
    await driver.key('Escape');
    await driver.eval(`__lit.mode = 'draw'`);
    await driver.openPage('welcome');

    // -- cursor wrap ---------------------------------------------------------
    await driver.eval('__lit.openMenu()');
    await driver.waitFor(`!!document.querySelector('.pagemenu')`, { timeout: 8000 });
    const rowCount = await driver.eval(`document.querySelectorAll('.pagemenu .pgrow').length`);
    await driver.key('ArrowUp'); // from row 0 → wraps to the last row
    check(
        'switcher ↑ wraps to the last row',
        await eventually(async () => await driver.eval(`(() => {
            const rows = [...document.querySelectorAll('.pagemenu .pgrow')];
            return rows[rows.length - 1].classList.contains('sel');
        })()`)),
    );
    await driver.key('ArrowDown'); // wraps back to row 0
    check(
        'switcher ↓ wraps to the first row',
        await eventually(async () => await driver.eval(`document.querySelector('.pagemenu .pgrow').classList.contains('sel')`)),
    );
    await driver.key('Escape');

    // -- ␣ menu: wrap + help -------------------------------------------------
    await driver.key(' ');
    await driver.waitFor(`!!document.querySelector('.cmdq')`, { timeout: 8000 });
    await driver.key('ArrowUp');
    check(
        'cmd menu ↑ wraps to the last row',
        await eventually(async () => await driver.eval(`(() => {
            const rows = [...document.querySelectorAll('.cmdrow')];
            return rows.length > 1 && rows[rows.length - 1].classList.contains('sel');
        })()`)),
    );
    await driver.type('help');
    await driver.waitFor(`/help/.test(document.querySelector('.cmdrow')?.textContent ?? '')`, { timeout: 5000, label: 'help row on top' });
    await driver.key('Enter');
    await driver.waitFor(`__lit.doc.name() === 'nina/guide/help'`, { timeout: 8000 });
    check("␣ help lands on the 'help' book", true);
    check(
        'help index lists its leaves',
        await driver.eval(`__lit.doc.texts().some(t => t.content.trim().startsWith('[[help/help-pages|'))`),
    );

    check(
        'no unexpected console errors',
        // 127.0.0.1:7347, the opt-in ink-reader probe; refused is fine
        driver.consoleErrors.filter((e) => !/127\.0\.0\.1:7347/.test(e)).length === 0,
        driver.consoleErrors.slice(0, 3).join(' | '),
    );
} finally {
    await driver.close();
    closeVite();
}

console.log(`\n${passed} passed, ${failed} failed`);
// The exit code is the result. Without it a failed run answered 0, and
// a handle left open kept the process alive until the build lock's limit.
process.exit(failed ? 1 : 0);
