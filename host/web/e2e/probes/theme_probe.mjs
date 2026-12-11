// probe: open a slide deck in light + dark theme, sample the game
// canvas pixels, does the stage follow the theme or fight it?
import { Driver } from '../drive.js';
import { serve } from '../serve.js';
import { writeFileSync } from 'node:fs';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);

// sample a grid of pixels from the game canvas → hex colors
const SAMPLE = `(() => {
    const root = document.getElementById('littlejs-root');
    const cnv = root && root.querySelector('canvas');
    if (!cnv) return null;
    const ctx = cnv.getContext('2d');
    if (!ctx) return 'no 2d ctx';
    const pts = [[0.1,0.1],[0.5,0.25],[0.5,0.5],[0.3,0.6],[0.8,0.8],[0.95,0.5]];
    return pts.map(([fx,fy]) => {
        const p = ctx.getImageData(Math.floor(cnv.width*fx), Math.floor(cnv.height*fy), 1, 1).data;
        return '#'+[...p.slice(0,3)].map(v=>v.toString(16).padStart(2,'0')).join('');
    });
})()`;

const page = process.argv[2] ?? 'ce-vs-mse';
try {
    await d.navigate(BASE);
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await sleep(1000);
    await ev(`__lit.openPage('${page}')`);
    await d.waitFor(`__lit.doc.name() === '${page}'`, { timeout: 30000 });
    await sleep(600);
    if (!(await ev(`__lit.game.on()`))) await ev(`__lit.game.start()`);
    await d.waitFor(`__lit.game.on() && __lit.game.frames() > 10`, { timeout: 30000, label: 'game running' });
    await sleep(800);

    await ev(`__lit.theme = 'light'`);
    await sleep(400);
    console.log('light:', JSON.stringify(await ev(SAMPLE)));
    const s1 = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`/tmp/${page}-light.png`, Buffer.from(s1.data, 'base64'));

    await ev(`__lit.theme = 'dark'`);
    await sleep(600);
    console.log('dark :', JSON.stringify(await ev(SAMPLE)));
    const s2 = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`/tmp/${page}-dark.png`, Buffer.from(s2.data, 'base64'));

    const errs = (d.consoleErrors ?? []).filter((e) => !/fetch|network|CORS/i.test(e));
    if (errs.length) console.log('errors:', errs.join('\n'));
} finally {
    await d.close();
    await closeVite();
}
