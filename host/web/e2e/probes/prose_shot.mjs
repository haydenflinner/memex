/** Look at a prose card up close. Resolution check for the TODO. */
import { writeFileSync } from 'node:fs';
import { Driver } from '../drive.js';

const BASE = process.env.LITERATE_BASE ?? 'http://localhost:5173';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const driver = await Driver.launch();
try {
    await driver.navigate(BASE);
    await driver.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await driver.waitFor(
        `(window.__lit.pages ?? []).some(p => p.name === 'dsa-sort')`,
        { timeout: 90000, label: 'dsa seeded' },
    );
    await driver.eval(`__lit.openPage('dsa-sort')`, true);
    await sleep(2500);
    const dpr = await driver.eval('window.devicePixelRatio');
    const cards = await driver
        .eval(`JSON.stringify(__lit.cards.map(c => ({k: c.kind, x: c.x, y: c.y, w: c.w})))`)
        .then(JSON.parse);
    console.log('dpr:', dpr, 'cards:', JSON.stringify(cards.slice(0, 6)));
    const prose = cards.find((c) => c.k === 'prose');
    const shot0 = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/prose-full.png', Buffer.from(shot0.data, 'base64'));
    console.log('shot: /tmp/prose-full.png');
    // zoom in on the prose card: pan is a screen-space offset (device px)
    // from screen-center; page center is (827, 1169.5).
    const px = prose.x + prose.w / 2, py = prose.y + 40;
    const z = 2.4;
    await driver
        .eval(`__lit.setView(${-(px - 827) * z}, ${-(py - 1169.5) * z}, ${z})`, true)
        .catch(() => {});
    await sleep(600);
    const s = await driver.eval(`JSON.stringify(__lit.p2s(${prose.x}, ${prose.y}))`);
    console.log('prose card top-left at css:', s);
    // a11y: the sr-only twin carries readable text; the nav carries links
    const sr = await driver.eval(
        `document.querySelector('.card.prose .sronly')?.textContent?.slice(0, 60) ?? 'NONE'`,
    );
    console.log('sr prose:', sr);
    const nav = await driver.eval(
        `JSON.stringify([...document.querySelectorAll('nav.sronly button')].map(b => b.textContent.trim()))`,
    );
    console.log('sr nav links:', nav);
    const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/prose-closeup.png', Buffer.from(shot.data, 'base64'));
    console.log('shot: /tmp/prose-closeup.png');
} finally {
    await driver.close();
}
