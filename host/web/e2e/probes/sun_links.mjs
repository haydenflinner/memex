// links: click a real [[link]] on the help index (plane coords → screen),
// and audit the `mimas` last-slide [[ ]] links TODO says are dead.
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

    await ev(`__lit.openPage('help')`);
    await d.waitFor(`__lit.doc.name() === 'help'`, { timeout: 20000 });
    await sleep(1000);
    const texts = await ev(`__lit.doc.texts().map(t => ({x: Math.round(t.x), y: Math.round(t.y), size: t.size, content: t.content.slice(0,60)}))`);
    console.log('help texts:', JSON.stringify(texts, null, 1).slice(0, 3000));

    // find the help-cards row and click it (plain click, no ⌘ per recent change?)
    const row = texts.find((t) => /help-cards/.test(t.content));
    if (row) {
        const s = await ev(`__lit.p2s(${row.x + 80}, ${row.y + 10})`);
        console.log('click at screen', JSON.stringify(s), 'for', row.content);
        await d.click(s[0], s[1]);
        await sleep(1400);
        console.log('after click →', await ev('__lit.doc.name()'));
        await shot('41-link-nav');
    }

    // back, then ⌘-click too (old contract)
    await ev(`__lit.openPage('help')`);
    await d.waitFor(`__lit.doc.name() === 'help'`, { timeout: 20000 });
    await sleep(800);
    if (row) {
        const s = await ev(`__lit.p2s(${row.x + 80}, ${row.y + 10})`);
        await d.mouse('mousePressed', s[0], s[1], { modifiers: 8 }); // cmd
        await d.mouse('mouseReleased', s[0], s[1], { modifiers: 8 });
        await sleep(1200);
        console.log('after ⌘-click →', await ev('__lit.doc.name()'));
    }

    // mimas last slide: find [[ ]] texts and test each
    await ev(`__lit.openPage('mimas')`);
    await d.waitFor(`__lit.doc.name() === 'mimas'`, { timeout: 20000 });
    await sleep(1200);
    const mtexts = await ev(`__lit.doc.texts().map(t => ({x: Math.round(t.x), y: Math.round(t.y), size: t.size, content: t.content}))`);
    const links = mtexts.filter((t) => /\[\[/.test(t.content));
    console.log('mimas link texts:', JSON.stringify(links, null, 1).slice(0, 2000));
    await shot('42-mimas');
    for (const e of d.consoleErrors) console.log('  console.error:', e);
} catch (e) {
    console.log('FAIL', e.message);
    for (const e of d.consoleErrors) console.log('  console.error:', e);
} finally {
    await d.close();
}
