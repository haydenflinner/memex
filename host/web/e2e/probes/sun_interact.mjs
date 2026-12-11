// SUNDAY round 1d/2. Interaction details:
//  a) focus/activeElement after openPage (does `g` get swallowed?)
//  b) stale status after esc-stopping a game
//  c) prose overlap check over the rail on the welcome page
//  d) click a real [[link]]
//  e) Tab → edit mode, double-click blank paper → new card, type, run
//  f) undo/redo rail buttons
//  g) theme toggle
//  h) narrow viewport (390px phone width)
import { Driver } from '../drive.js';
import { mkdirSync, writeFileSync } from 'node:fs';
const OUT = '/tmp/sun';
mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const shot = async (name) => {
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`${OUT}/${name}.png`, Buffer.from(s.data, 'base64'));
    console.log(`  shot ${name}`);
};
try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
    await d.navigate('http://localhost:5173/');
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 300000 });
    await sleep(800);

    // a) focus after openPage
    await ev(`__lit.openPage('tetris')`);
    await d.waitFor(`__lit.doc.name() === 'tetris'`, { timeout: 15000 });
    await sleep(500);
    console.log('a) activeElement after openPage:', await ev(`document.activeElement?.tagName + '.' + document.activeElement?.className`));

    // b) stale status after esc
    await d.key('g');
    await d.waitFor('__lit.game.on()', { timeout: 8000 });
    await d.key('Escape');
    await sleep(700);
    console.log('b) after esc: on?', await ev('__lit.game.on()'), '| status:', JSON.stringify(await ev('__lit.status')));

    // c) Notes/prose overlap check on welcome
    await ev(`__lit.openPage('welcome')`);
    await d.waitFor(`/(?:^|\\/)welcome$/.test(__lit.doc.name() ?? '')`, { timeout: 15000 });
    await sleep(800);
    const notes = await ev(`(() => {
        const els = [...document.querySelectorAll('*')].filter(e => e.offsetParent && /Notes|Prose is typeset/.test(e.textContent||'') && e.children.length < 8);
        return els.slice(-6).map(e => ({tag: e.tagName, cls: e.className, r: (() => { const b = e.getBoundingClientRect(); return [Math.round(b.x),Math.round(b.y),Math.round(b.width),Math.round(b.height)]; })()}));
    })()`);
    console.log('c) notes-ish elements:', JSON.stringify(notes));

    // d) click a [[link]]. On the help index there are dportlink/link rows
    await ev(`__lit.openPage('help')`);
    await d.waitFor(`__lit.doc.name() === 'help'`, { timeout: 15000 });
    await sleep(900);
    const link = await ev(`(() => {
        const el = [...document.querySelectorAll('*')].find(e => e.offsetParent && /^help-cards/.test(e.textContent||'') && e.children.length < 4);
        if (!el) return null;
        const r = el.getBoundingClientRect();
        return {tag: el.tagName, cls: String(el.className).slice(0,60), x: r.left + 60, y: r.top + r.height/2};
    })()`);
    console.log('d) link candidate:', JSON.stringify(link));
    if (link) {
        await d.click(link.x, link.y);
        await sleep(1200);
        console.log('   after click: page =', await ev('__lit.doc.name()'));
        await shot('30-link-click');
    }

    // e) edit mode: Tab, double-click blank paper, new card, type mimas
    await ev(`__lit.openPage('sun-interact-scratch')`);
    await d.waitFor(`__lit.doc.name() === 'sun-interact-scratch'`, { timeout: 15000 });
    await sleep(500);
    await d.key('Tab');
    await sleep(500);
    console.log('e) mode after Tab:', await ev('__lit.mode'));
    const pt = await ev(`__lit.p2s(800, 1500)`);
    console.log('   plane->screen 800,1500:', JSON.stringify(pt));
    if (pt) {
        await d.mouse('mousePressed', pt[0], pt[1]); await d.mouse('mouseReleased', pt[0], pt[1]);
        await d.mouse('mousePressed', pt[0], pt[1], { clickCount: 2 }); await d.mouse('mouseReleased', pt[0], pt[1]);
        await sleep(800);
        const ncards = await ev('__lit.cards.length');
        console.log('   cards after dblclick:', ncards);
        await d.type('let demo = 21 * 2;');
        await sleep(900);
        await shot('31-new-card');
        console.log('   status:', JSON.stringify(await ev('__lit.status')), '| report:', JSON.stringify(await ev('__lit.report')).slice(0, 200));
        // hover the name for dbgtip? check live value path
        console.log('   card text now:', JSON.stringify((await ev('__lit.cards.map(c=>c.text)')).slice(-1)[0]));
    }

    // f) undo/redo buttons
    const undoBtn = await ev(`(() => { const b = [...document.querySelectorAll('button')].find(b => /undo/i.test(b.title||'')); return b ? {title: b.title, disabled: b.disabled, cls: b.className} : null; })()`);
    console.log('f) undo button:', JSON.stringify(undoBtn));
    if (undoBtn) {
        await d.clickQuery(`[...document.querySelectorAll('button')].find(b => /undo/i.test(b.title||''))`);
        await sleep(600);
        console.log('   after undo: last card text:', JSON.stringify((await ev('__lit.cards.map(c=>c.text)')).slice(-1)[0]));
    }

    // g) theme toggle
    await ev(`__lit.theme = 'dark'`);
    await sleep(900);
    await shot('32-dark');
    await ev(`__lit.theme = 'light'`);
    await sleep(400);

    // h) narrow viewport
    await d.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await sleep(1200);
    await shot('33-narrow');
    console.log('h) narrow: zoom=', await ev('__lit.zoom'), 'status:', JSON.stringify(await ev('__lit.status')));
    const rail = await ev(`(() => { const a = document.querySelector('aside'); return a ? a.getBoundingClientRect().toJSON() : null; })()`);
    console.log('   rail rect:', JSON.stringify(rail));
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });

    for (const e of d.consoleErrors) console.log('  console.error:', e);
} catch (e) {
    console.log('FAIL', e.message);
    await shot('99-interact-fail');
    for (const e of d.consoleErrors) console.log('  console.error:', e);
} finally {
    await d.close();
}
