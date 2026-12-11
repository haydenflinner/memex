// edit-mode flow done right: Tab, find an on-screen blank-paper point,
// dblclick → new card, type mimas, see live eval, undo/redo buttons,
// delete the card after. Plus: the margin [[games]] book link and the
// ▶ check button.
import { Driver } from '../drive.js';
import { mkdirSync, writeFileSync } from 'node:fs';
const OUT = '/tmp/sun';
mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const shot = async (n) => {
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`${OUT}/${n}.png`, Buffer.from(s.data, 'base64'));
    console.log(`  shot ${n}`);
};
try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
    await d.navigate('http://localhost:5173/');
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 300000 });
    await sleep(900);
    await ev(`__lit.openPage('sun-edit-scratch')`);
    await d.waitFor(`__lit.doc.name() === 'sun-edit-scratch'`, { timeout: 20000 });
    await sleep(700);

    // pick a blank spot: on the paper (canvas/cards under the point),
    // not on a card, scan the screen grid
    const spot = await ev(`(() => {
        for (let y = 400; y < 880; y += 40)
            for (let x = 60; x < 1230; x += 40) {
                if (__lit.at(x, y) !== null) continue;
                const p = __lit.s2p(x, y);
                // must be on the paper sheet, not the void
                if (!p || p[0] < 0 || p[0] > 1654 || p[1] < 0 || p[1] > 2339) continue;
                return { sx: x, sy: y, plane: p };
            }
        return null;
    })()`);
    console.log('blank spot:', JSON.stringify(spot));

    await d.key('Tab');
    await sleep(400);
    console.log('mode:', await ev('__lit.mode'), '| tool:', await ev('__lit.tool'));
    // App.svelte:3483, dblclick-create needs tool==='draw'; try cursor first, then draw
    const n0 = await ev('__lit.cards.length');
    // a real double-click: click count 1 then 2
    await d.mouse('mousePressed', spot.sx, spot.sy, { clickCount: 1 });
    await d.mouse('mouseReleased', spot.sx, spot.sy);
    await d.mouse('mousePressed', spot.sx, spot.sy, { clickCount: 2 });
    await d.mouse('mouseReleased', spot.sx, spot.sy);
    await sleep(900);
    const n1 = await ev('__lit.cards.length');
    console.log(`cards ${n0} → ${n1} after dblclick (tool=cursor)`);
    if (n1 === n0) {
        await ev(`__lit.tool = 'draw'`);
        await sleep(200);
        await d.mouse('mousePressed', spot.sx, spot.sy, { clickCount: 1 });
        await d.mouse('mouseReleased', spot.sx, spot.sy);
        await d.mouse('mousePressed', spot.sx, spot.sy, { clickCount: 2 });
        await d.mouse('mouseReleased', spot.sx, spot.sy);
        await sleep(900);
        console.log(`cards ${n1} → ${await ev('__lit.cards.length')} after dblclick (tool=draw)`);
    }
    if ((await ev('__lit.cards.length')) > n0) {
        await d.type('let demo = 21 * 2;');
        await sleep(1400);
        await shot('50-edit-card');
        console.log('new card text:', JSON.stringify((await ev('__lit.cards.map(c=>c.text)')).at(-1)));
        console.log('status:', JSON.stringify(await ev('__lit.status')));
        // undo via the rail button (should now be enabled)
        const dis = await ev(`(() => { const b=[...document.querySelectorAll('button')].find(b=>/^undo/i.test(b.title||'')); return b?b.disabled:null; })()`);
        console.log('undo disabled?', dis);
        if (dis === false) {
            await d.clickQuery(`[...document.querySelectorAll('button')].find(b=>/^undo/i.test(b.title||''))`);
            await sleep(600);
            console.log('after undo: cards', await ev('__lit.cards.length'), 'text:', JSON.stringify((await ev('__lit.cards.map(c=>c.text)')).at(-1)).slice(0, 80));
            const redo = await ev(`(() => { const b=[...document.querySelectorAll('button')].find(b=>/^redo/i.test(b.title||'')); return b?{disabled:b.disabled}:null; })()`);
            console.log('redo:', JSON.stringify(redo));
            if (redo && !redo.disabled) {
                await d.clickQuery(`[...document.querySelectorAll('button')].find(b=>/^redo/i.test(b.title||''))`);
                await sleep(500);
                console.log('after redo:', JSON.stringify((await ev('__lit.cards.map(c=>c.text)')).at(-1)).slice(0, 80));
            }
        }
        // clean up: select card + delete? try Cmd+A in card then Delete via card ✕
        const del = await ev(`(() => { const b=[...document.querySelectorAll('.card button, .cardbar button')].filter(b=>/del|close|✕|×|remove/i.test((b.title||'')+b.textContent)); return b.map(x=>x.title||x.textContent); })()`);
        console.log('card delete-ish buttons:', JSON.stringify(del));
    } else {
        await shot('50-edit-fail');
        console.log('dblclick did not make a card');
    }

    // margin book link on a game page
    await ev(`__lit.openPage('pong')`);
    await d.waitFor(`__lit.doc.name() === 'pong'`, { timeout: 20000 });
    await sleep(700);
    const g = (await ev(`__lit.doc.texts().map(t=>({x:t.x,y:t.y,c:t.content}))`)).find(t => t.c === 'games' || /^\[\[games\]\]/.test(t.c));
    console.log('margin link text:', JSON.stringify(g));
    if (g) {
        const s = await ev(`__lit.p2s(${g.x + 20}, ${g.y + 10})`);
        await d.click(s[0], s[1]);
        await sleep(1000);
        console.log('after margin-link click →', await ev('__lit.doc.name()'));
    }

    // ▶ check button on a scratch page with checks
    await ev(`__lit.openPage('sun-edit-scratch')`);
    await d.waitFor(`__lit.doc.name() === 'sun-edit-scratch'`, { timeout: 20000 });
    await ev(`(() => { const c = __lit.cards.find(x => x.kind === 'code'); if (c && !c.text.includes('check ')) { __lit.doc.spliceCard(c.id, c.text.length, 0, '\\nlet sq = 4 * 4\\ncheck sq == 16\\n'); __lit.doc.dirty(); __lit.syncCards(); } })()`);
    await sleep(600);
    await d.clickQuery(`[...document.querySelectorAll('button')].find(b=>/run checks/.test(b.title||''))`);
    await sleep(1600);
    console.log('after ▶checks: status', JSON.stringify(await ev('__lit.status')), '| report:', JSON.stringify(await ev('__lit.report')).slice(0, 300));
    await shot('51-checks');

    for (const e of d.consoleErrors) console.log('  console.error:', e);
} catch (e) {
    console.log('FAIL', e.message);
    await shot('99-edit-fail');
    for (const e of d.consoleErrors) console.log('  console.error:', e);
} finally {
    await d.close();
}
