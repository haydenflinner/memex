// Comic panels sync: alice cuts her page into panels and draws a stroke
// clipped to one of them. She shares the page with bob, and bob's replica
// holds the same panels and the stroke with the same panel clip, so both
// readers draw the same picture.
//
// r[verify comic.panels.sync]
//
//     node e2e/comic_panels_sync_try.js
import { elapse } from './drive.js';
import { startNet } from './livenet.js';
import { acceptSent } from './sent.js';

const net = await startNet();
const [A, B] = await net.browsers(2);
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const N = (expr) => `__lit.network()${expr}`;
const until = (d, expr, label, timeout = 30000) => d.waitFor(expr, { timeout, label });
const js = JSON.stringify;
const panelsOf = (d) => d.eval(`__lit.doc.page.metaKeys().filter((k) => k.startsWith("panel:")).map((k) => JSON.parse(__lit.doc.page.metaGet(k)).pts.length).sort()`, true);

try {
    for (const d of [A, B]) await d.boot(net.url);
    for (const d of [A, B]) await until(d, N('.connected'), 'linked to the host', 120000);
    for (const [d, name] of [[A, 'alicep'], [B, 'bobp']]) {
        await d.eval(N(`.create(${js(name)})`), true);
        const err = await d.eval(N(`.claim(${js(name)})`), true);
        if (err) throw new Error(`claim ${name}: ${err}`);
    }

    // alice: two panels (top and bottom) and a stroke clipped to the top one
    await A.openPage('comic-sync');
    const top = [[40, 40], [760, 40], [760, 494], [40, 494]];
    const bot = [[40, 506], [760, 506], [760, 1060], [40, 1060]];
    await A.eval(`__lit.doc.page.metaEdit(${js(JSON.stringify({ set: { 'panel:top': JSON.stringify({ pts: top }), 'panel:bot': JSON.stringify({ pts: bot }) } }))}); __lit.doc.dirty(); __lit.syncCards()`, true);
    await A.eval(`(() => {
        const p = __lit.doc.page;
        const id = p.beginStroke("canvas", 0.2, 0.7, 0.5, 1, 0.05, "Ink Pen", false, ${js(JSON.stringify({ panel: top }))});
        for (let y = 300; y <= 700; y += 20) p.pushPoint(id, 200, y, 0.5, y, 0, 0, 0);
        p.endStroke(id); __lit.doc.dirty(); return id;
    })()`, true);
    ok('alice has two panels', js(await panelsOf(A)) === js([4, 4]), js(await panelsOf(A)));
    const aLocal = await A.eval('__lit.doc.id');
    await until(A, `!!${N(`.rosterOf(${js(aLocal)})`)}`, 'the page gets a roster', 60000);
    await A.eval(N(`.share('@bobp', 'write')`), true);
    await acceptSent(B, { name: 'comic-sync' });
    await until(B, `__lit.pages.some((p) => p.name === 'comic-sync' && p.id.startsWith('library-'))`, 'the share reaches bob', 90000);
    const mirror = await B.eval(`__lit.pages.find((p) => p.name === 'comic-sync' && p.id.startsWith('library-')).id`);
    for (let i = 0; i < 10; i++) {
        if (await B.eval(`__lit.doc && __lit.doc.id === ${js(mirror)}`, true)) break;
        await B.eval(`__lit.openPageId(${js(mirror)})`, true);
        await elapse(3000, 'the mirror fills');
    }
    await until(B, `__lit.doc.strokes().length > 0`, 'bob reads the stroke', 90000);
    ok('bob sees the same two panels', js(await panelsOf(B)) === js([4, 4]), js(await panelsOf(B)));
    const bs = await B.eval(`(() => { const s = __lit.doc.strokes()[0]; return s ? { n: s.points.length, panel: s.panel ?? null } : null; })()`, true);
    ok('bob\'s copy of the stroke keeps its panel clip', !!bs && js(bs.panel) === js(top), js(bs));
    const borders = await B.eval(`document.querySelectorAll('svg.panelguide polygon').length`);
    ok('bob\'s view draws both borders', borders === 2, String(borders));
} catch (e) {
    results.push(`FAIL threw — ${e instanceof Error ? e.message : e}`);
} finally {
    for (const r of results) console.log(r);
    const fails = results.filter((r) => r.startsWith('FAIL')).length;
    console.log(`${results.length - fails}/${results.length} ok`);
    await net.stop();
    process.exit(fails ? 1 : 0);
}
