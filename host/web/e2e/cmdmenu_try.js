/** Drive the SPC cmd-menu: open, filter, mnemonic-pin, run. */
import { writeFileSync } from 'node:fs';
import { Driver, settled } from './drive.js';
import { serve } from './serve.js';

// LITERATE_BASE: point at a server you already run; else the runner's
// LIT_BASE, else a scratch vite (serve.js)
const { base: BASE, close: closeVite } = process.env.LITERATE_BASE
    ? { base: process.env.LITERATE_BASE, close: () => {} }
    : await serve();

let pass = 0, fail = 0;
const ok = (cond, label) => {
    if (cond) { pass++; console.log(`  ok  ${label}`); }
    else { fail++; console.log(`FAIL  ${label}`); }
};

const rows = async (driver) =>
    driver
        .eval(`JSON.stringify([...document.querySelectorAll('.cmdrow')].map(r => r.textContent))`)
        .then(JSON.parse);
const clearQuery = () =>
    driver.eval(`(document.querySelector('.cmdq').value='', document.querySelector('.cmdq').dispatchEvent(new Event('input',{bubbles:true})))`, true);
const menuOpen = `!!document.querySelector('.cmdmenu') && document.activeElement === document.querySelector('.cmdmenu input')`;

const driver = await Driver.launch();
try {
    await driver.boot(BASE);
    await driver.waitFor(
        `(window.__lit.pages ?? []).some(p => (p.name === 'dsa-sort' || p.name.endsWith('/dsa-sort')))`,
        { timeout: 90000, label: 'seeded' },
    );
    // the editor-SPC-leader path needs vim keys, off by default.
    await driver.eval('__lit.toggleVim()');
    await driver.openPage('dsa-sort', { listed: true });
    // dsa-sort is a slide deck that autoplays its game session; run/stop
    // below must start one, not toggle the deck off
    await driver.holds(`__lit.game.on()`, { timeout: 3000 });
    if (await driver.eval(`__lit.game.on()`, true)) {
        await driver.eval(`__lit.game.stop()`, true);
        await driver.waitFor(`!__lit.game.on()`, { timeout: 5000, label: 'deck autoplay stopped' });
    }

    // global SPC opens the menu
    await driver.key(' ');
    ok(await driver.holds(menuOpen, { timeout: 5000 }), 'SPC opens the cmd-menu');

    const all = await rows(driver);
    ok(all.some((r) => r.includes('checkpoint')), 'SPC f s checkpoint row present');

    // "page sw" fuzzy-finds the global page-switcher row
    await driver.type('page sw');
    const pageRows = await settled(() => rows(driver), (rs) => rs.some((r) => r.includes('page switcher')));
    ok(pageRows.some((r) => r.includes('page switcher')), 'global page-switcher row found');
    await clearQuery();
    await settled(() => rows(driver), (rs) => rs.length === all.length);

    // fuzzy filter: "extr" narrows to extract function (input is autofocused)
    await driver.type('extr');
    const filtered = await settled(() => rows(driver), (rs) => rs.length >= 1 && rs.every((r) => !r.includes('checkpoint')) && rs[0]?.includes('extract'));
    ok(filtered.length >= 1 && filtered.every((r) => !r.includes('checkpoint')), 'fuzzy "extr" filters');
    ok(filtered[0]?.includes('extract'), 'extract fn is the top hit');

    // reset the query, then mnemonic pin: "gg" → game → run/stop on top
    await clearQuery();
    await settled(() => rows(driver), (rs) => rs.length === all.length);
    await driver.type('gg');
    const pinned = await driver.settle(`document.querySelector('.cmdrow')?.textContent ?? ''`, (t) => t.includes('run/stop'), { timeout: 3000 });
    ok(pinned.includes('run/stop'), `mnemonic gg pins run/stop (got ${JSON.stringify(pinned.slice(0, 40))})`);

    const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/cmdmenu.png', Buffer.from(shot.data, 'base64'));
    console.log('shot: /tmp/cmdmenu.png');

    // Enter runs the top hit, game starts
    await driver.key('Enter');
    ok(await driver.holds(`__lit.game.tiles().length > 0`, { timeout: 15000 }), 'Enter ran run/stop — a session started');
    ok(!(await driver.eval(`!!document.querySelector('.cmdmenu')`)), 'menu closed after run');

    // stop the game so the editor can take keys again
    await driver.key('g');
    await driver.waitFor(`!__lit.game.on()`, { timeout: 10000, label: 'g stops the game' });

    // editor path: Tab → edit mode, click the code card, Esc → normal,
    // SPC → menu opens with the card captured (peek/extract enabled)
    // Tab is the Edit chip's shortcut only after a pointer press (until
    // then it moves focus, the keyboard-only way in): stand in for one.
    await driver.eval(`window.dispatchEvent(new PointerEvent('pointerdown', { pointerType: 'mouse' })); 1`);
    await driver.key('Tab');
    await driver.waitFor(`__lit.mode === 'edit'`, { timeout: 5000, label: 'Tab → edit mode' });
    const card = await driver.eval(
        `JSON.stringify(__lit.cards.find(c => c.kind === 'code') ?? null)`,
    ).then(JSON.parse);
    // The click must land on the code card's own text: centre the card,
    // then aim at a point of its editor that no other element covers (on
    // dsa-sort a prose card's link overlay sits over the old aim point,
    // card corner + (80, 30)).
    await driver.eval(`__lit.centerOn(${card.x + 80}, ${card.y + 30})`, true);
    const aim = await driver.poll(
        `(() => {
            const ed = [...document.querySelectorAll('[data-card-id="${card.id}"] .cm-content')].find((e) => e.getBoundingClientRect().width > 0);
            if (!ed) return null;
            const r = ed.getBoundingClientRect();
            for (let fy = 0.1; fy < 0.9; fy += 0.1)
                for (let fx = 0.1; fx < 0.9; fx += 0.1) {
                    const x = Math.max(0, r.left) + (Math.min(innerWidth, r.right) - Math.max(0, r.left)) * fx;
                    const y = Math.max(0, r.top) + (Math.min(innerHeight, r.bottom) - Math.max(0, r.top)) * fy;
                    if (ed.contains(document.elementFromPoint(x, y))) return [x, y];
                }
            return null;
        })()`,
        Boolean,
        { timeout: 10000 },
    );
    if (!aim.ok) throw new Error('no uncovered point of the code card\'s editor to click');
    const [cx, cy] = aim.value;
    await driver.click(cx, cy);
    await driver.waitFor(`!!document.activeElement?.closest('[data-card-id="${card.id}"] .cm-editor')`, { timeout: 5000, label: 'click focused the code card' });
    await driver.key('Escape'); // insert → normal
    await driver.waitFor(`document.activeElement?.closest('.cm-editor')?.dataset.mode === 'normal'`, { timeout: 5000, label: 'normal mode' });
    await driver.key(' ');
    ok(await driver.holds(menuOpen, { timeout: 5000 }), 'editor SPC opens the cmd-menu');
    const peekOff = await driver.eval(
        `[...document.querySelectorAll('.cmdrow')].find(r => r.textContent.includes('peek'))?.classList.contains('off') ?? true`,
    );
    ok(!peekOff, 'card-scoped commands enabled with a live card');
    await driver.key('Escape');

    // and the armed leader didn't leak: typing is normal-mode again.
    // 'i' would enter insert if leader were still armed it'd be ignored
    ok(await driver.holds(`!document.querySelector('.cmdmenu')`, { timeout: 3000 }), 'esc closed the menu');
} finally {
    await driver.close();
    closeVite();
}
console.log(`${pass} ok, ${fail} fail`);
process.exit(fail ? 1 : 0);
