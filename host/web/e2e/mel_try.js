// Book + Mel e2e: boot fresh, let seeds run, then verify.
//  1. every mel leaf claims `mel` (ws.book), dsa/game pages claim theirs
//  2. the switcher folds members: `mel` once, no mel-N/dsa-N/game rows
//  3. the book index opens and links out; a leaf game runs
// Usage: node e2e/mel_try.js [leaf] [--fs] [--keys=key,key,...]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { writeFileSync } from 'node:fs';

const [leaf = 'mel-1', ...args] = process.argv.slice(2);
const { base: BASE, close: closeVite } = await serve();

let pass = 0, fail = 0;
const ok = (cond, label) => {
    if (cond) { pass++; console.log(`  ok  ${label}`); }
    else { fail++; console.log(`FAIL  ${label}`); }
};

const driver = await Driver.launch();
// let the running game step `n` more frames
const steps = async (n) => {
    const f0 = await driver.eval('__lit.game.frames()');
    await driver.holds(`!__lit.game.on() || __lit.game.frames() >= ${f0 + n}`, { timeout: 8000 });
};
try {
    await driver.boot(BASE, { bundle: true });
    await driver.waitFor(
        `(window.__lit.pages ?? []).some(p => (p.name === 'mel' || p.name.endsWith('/mel')))`,
        { timeout: 90000, label: 'mel seeded' },
    );
    // Claims land when the boot's dev mint (App.svelte pubBundle) records
    // the minted pages' margin links. Wait until the mel claims are in.
    const swept = await driver.holds(
        `Object.values(__lit.book).filter(b => b === 'work/mel').length >= 9`,
        { timeout: 30000 },
    );
    ok(swept, 'book claims swept for the minted mel leaves (>=9)');

    const pages = await driver.eval('JSON.stringify(__lit.pages.map(p => p.name))').then(JSON.parse);
    const book = await driver.eval('JSON.stringify(__lit.book)').then(JSON.parse);
    const filtered = await driver.eval('JSON.stringify(__lit.filtered.map(r => ({n: r.name, m: r.members ?? 0})))').then(JSON.parse);
    const names = filtered.map((r) => r.n);
    const workRow = filtered.find((r) => r.n === 'shelf/work');
    const learnRow = filtered.find((r) => r.n === 'shelf/learn');
    const playRow = filtered.find((r) => r.n === 'shelf/play');

    console.log('— claims —');
    const pageByName = {};
    for (const p of await driver.eval('JSON.stringify(__lit.pages)').then(JSON.parse))
        pageByName[p.name] = p.id;
    for (const n of ['mel-0','mel-photo','mel-1','mel-2','mel-3','mel-4','mel-5','mel-6','mel-kit']) {
        ok(book[pageByName[`mel/${n}`]] === 'work/mel', `${n} claims work/mel`);
    }
    const dsaClaims = Object.values(book).filter((b) => b === 'learn/dsa').length;
    const gameClaims = Object.values(book).filter((b) => b === 'play/games').length;
    // a room's own `[[adv]]` back link can be its first margin link, the
    // bare claim finds `play/adv` by its tail
    const advClaims = Object.values(book).filter((b) => b === 'play/adv' || b === 'adv').length;
    ok(dsaClaims >= 20, `dsa has ${dsaClaims} members (>=20)`);
    ok(gameClaims >= 10, `games has ${gameClaims} members (>=10)`);
    ok(advClaims >= 19, `adv has ${advClaims} members (>=19)`);
    ok(book[pageByName['play/adv']] === 'shelf/play', 'adv index page claims its shelf');
    ok(Object.values(book).filter((b) => b === 'adv-theme').length === 0,
        'no page claims adv-theme (margin rule spares utility links)');

    console.log('— switcher (no query) —');
    // The mel, dsa, games and adv books fold into their shelves.
    ok(workRow && workRow.m >= 5, `work shelf row present with ${workRow?.m} members`);
    ok(learnRow && learnRow.m >= 5, `learn shelf row present with ${learnRow?.m} members`);
    ok(playRow && playRow.m >= 3, `play shelf row present with ${playRow?.m} members`);
    ok(!names.some((n) => /^(mel|dsa|adv|games)\//.test(n)), 'no book leaf rows leaked');
    ok(!names.some((n) => /^(work\/mel|learn\/dsa|play\/games|play\/adv)$/.test(n)), 'no book rows leaked past their shelf');
    ok(!names.includes('man/man-kit'), 'man-kit folded under its book');

    console.log('— switcher query "sort" —');
    await driver.eval('__lit.openMenu()');
    await driver.waitFor(`document.activeElement === document.querySelector('.pagemenu input')`, { timeout: 5000, label: 'switcher input focused' });
    await driver.type('sort');
    const q = await driver.settle('__lit.filtered.map(r => r.name.slice(r.name.lastIndexOf("/") + 1))', (v) => v.includes('dsa-sort'), { timeout: 5000 });
    // A query skips the book fold entirely, 'sort' surfaces the
    // dsa-sort leaves directly rather than the folded 'dsa' row.
    // (other books have sort pages too now (nu-sorting) so check the
    // dsa leaves surface and the folded `dsa` row doesn't stand in)
    ok(q.includes('dsa-sort') && q.includes('dsa-sort-hw') && !q.includes('dsa'),
        `query 'sort' surfaces leaves unfolded: ${q.slice(0, 6)}`);
    await driver.key('Escape');
    await driver.waitForGone('.pagemenu', { timeout: 5000 });

    console.log('— navigation —');
    await driver.openPage('mel', { listed: true });
    ok(true, 'book page opens');
    const hash = await driver.eval('location.hash');
    ok(decodeURIComponent(hash).startsWith('#/work/mel@'), `url carries page+view: ${hash}`);
    await driver.eval(`location.hash = '#/mel-2'`, true);
    const hashed = await driver
        .waitFor(`__lit.doc.name()?.split('/').pop() === 'mel-2'`, { timeout: 10000, label: 'hash nav' })
        .then(() => true).catch(() => false);
    ok(hashed, 'editing the url hash navigates to mel-2');
    await driver.openPage(leaf, { listed: true });
    ok(true, `leaf ${leaf} opens by name`);
    await driver.eval('__lit.game.start()', true);
    const running = await driver
        .waitFor('__lit.game.frames() > 3', { timeout: 8000, label: 'running' })
        .then(() => true)
        .catch(() => false);
    ok(running, `${leaf} game runs`);
    if (running) {
        if (leaf === 'mel-1') {
            // 'p' toggles the random-fetch stream, and must kick off
            // the first fetch itself when the drum is idle.
            await driver.key('p');
            const streamed = await driver
                .waitFor(`(__lit.game.rep()?.prims ?? []).some(p => /average \\([1-9]/.test(p.text ?? ''))`,
                    { timeout: 12000, label: 'auto fetches' })
                .then(() => true).catch(() => false);
            ok(streamed, `'p' starts the random-fetch stream`);
        }
        if (leaf === 'mel-3') {
            const noted = await driver
                .waitFor(`(__lit.game.rep()?.prims ?? []).some(p => (p.text ?? '').includes('card is a ten'))`,
                    { timeout: 8000, label: 'ten note' })
                .then(() => true).catch(() => false);
            ok(noted, `mel-3 explains '0' is the ten`);
        }
        if (args.includes('--fs')) await driver.eval('__lit.game.fullscreen()', true);
        const keysArg = args.find((a) => a.startsWith('--keys='));
        if (keysArg) {
            const KNOWN = { space: ' ', arrowup: 'ArrowUp', arrowdown: 'ArrowDown',
                arrowleft: 'ArrowLeft', arrowright: 'ArrowRight' };
            for (const k of keysArg.slice(7).split(',')) {
                await driver.key(KNOWN[k] ?? k);
                await steps(3);
            }
        }
        await steps(30); // let the scene settle into the screenshot
        const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
        writeFileSync(`/tmp/mel-${leaf}.png`, Buffer.from(shot.data, 'base64'));
        console.log(`shot: /tmp/mel-${leaf}.png`);
    }

    console.log('— game::link hop —');
    // mel-0's chapter nav: ArrowRight in game view links to the next
    // book member, the host swaps doc and replaces the session.
    await driver.openPage('mel-0', { listed: true });
    await driver.eval('__lit.game.start()', true);
    await driver.waitFor('__lit.game.frames() > 3', { timeout: 8000, label: 'mel-0 running' });
    await driver.key('ArrowRight');
    const hopped = await driver
        .waitFor(`__lit.doc.name()?.split('/').pop() === 'mel-photo'`, { timeout: 10000, label: 'hop' })
        .then(() => true).catch(() => false);
    ok(hopped, 'ArrowRight in mel-0 links to mel-photo');
    if (hopped) {
        const rerun = await driver
            .waitFor(`__lit.game.tiles()[0]?.name?.split('/').pop() === 'mel-photo' && __lit.game.frames() > 3`,
                { timeout: 10000, label: 'mel-photo session' })
            .then(() => true).catch(() => false);
        ok(rerun, 'mel-photo game replaces the session');
        // the photo slide's › hops onward to the drum
        await driver.key('ArrowRight');
        const hopped2 = await driver
            .waitFor(`__lit.doc.name()?.split('/').pop() === 'mel-1'`, { timeout: 10000, label: 'hop2' })
            .then(() => true).catch(() => false);
        ok(hopped2, 'ArrowRight in mel-photo links to mel-1');
    }

    console.log('— references —');
    await driver.openPage('mel-6', { listed: true });
    const refs = await driver
        .waitFor(`(document.querySelector('.card.prose .sronly')?.textContent ?? '').includes('e-basteln.de')`,
            { timeout: 15000, label: 'references baked' })
        .then(() => true).catch(() => false);
    ok(refs, 'mel-6 prose carries the reference list');

    console.log('— adv present-mode —');
    // adv-room has no `use game`: `g` plays it through the present shim
    // (live_scene + links). ArrowRight walks the adv book.
    await driver.openPage('adv-room', { listed: true });
    await driver.eval('__lit.game.start()', true);
    // The ambient adv-theme also runs on open, the check must name
    // the presented session, not just "something is stepping".
    const presented = await driver
        .waitFor(`__lit.game.tiles().some(t => t.name?.split('/').pop() === 'adv-room') && __lit.game.frames() > 3`,
            { timeout: 8000, label: 'adv-room presented' })
        .then(() => true).catch(() => false);
    ok(presented, 'adv-room runs under the present shim');
    if (presented) {
        await steps(20); // let the scene settle into the screenshot
        const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
        writeFileSync('/tmp/adv-present.png', Buffer.from(shot.data, 'base64'));
        console.log('shot: /tmp/adv-present.png');
        await driver.key('ArrowRight');
        const walked = await driver
            .waitFor(`__lit.doc.name()?.split('/').pop() === 'adv-door'`, { timeout: 10000, label: 'book walk' })
            .then(() => true).catch(() => false);
        // (the walk follows the adv book's claimed members, fails with
        // the claims APP BUG above)
        ok(walked, 'ArrowRight walks the book to adv-door');
        // The shim's ↩ chip is game::back() — the host's page trail
        // should carry us back to adv-room, session and all.
        if (walked) {
            await driver.waitFor(`__lit.game.tiles().some(t => t.name?.split('/').pop() === 'adv-door')`,
                { timeout: 8000, label: 'adv-door presented' }).catch(() => {});
            await driver.eval(`__lit.game.queue({ kind: 'mouse_down', x: 66, y: 66, button: 'left' })`, true);
            const backed = await driver
                .waitFor(`__lit.doc.name()?.split('/').pop() === 'adv-room' && __lit.game.tiles().some(t => t.name?.split('/').pop() === 'adv-room')`,
                    { timeout: 10000, label: 'back to adv-room' })
                .then(() => true).catch(() => false);
            ok(backed, 'shim ↩ chip walks the page trail back to adv-room');
        }
    }
    //, a11y: canvas ink is pixels, so prose gets an sr-only text twin and
    // the page's [[links]] a real focusable nav. dsa-sort links dsa-kit
    // and its book's index in its margin, by their full names.
    await driver.openPage('dsa-sort', { listed: true });
    const srProse = await driver.waitFor(
        `(document.querySelector('.card.prose .sronly')?.textContent ?? '').length > 20`,
        { label: 'sr prose', timeout: 15000 }).then(() => true).catch(() => false);
    ok(srProse, 'prose card exposes screen-reader text');
    const srNav = await driver.eval(
        `[...document.querySelectorAll('nav.sronly button')].map(b => b.textContent.trim())`,
    );
    ok(JSON.stringify([...srNav].sort()) === '["dsa/dsa-kit","learn/dsa"]',
        `sr nav lists the page's links (got ${JSON.stringify(srNav)})`);
    if (srNav.includes('dsa/dsa-kit')) {
        await driver.eval(
            `[...document.querySelectorAll('nav.sronly button')].find(b => b.textContent.trim() === 'dsa/dsa-kit').click()`,
            true,
        );
        const navved = await driver
            .waitFor(`__lit.doc.name()?.split('/').pop() === 'dsa-kit'`, { timeout: 10000, label: 'sr nav' })
            .then(() => true).catch(() => false);
        ok(navved, 'sr nav button follows the link');
    }
    console.log('errors:', JSON.stringify(driver.consoleErrors.slice(0, 6)));
    console.log(`${pass} ok, ${fail} fail`);
    if (fail) process.exitCode = 1;
} finally {
    driver.proc.kill('SIGKILL');
    closeVite();
}
