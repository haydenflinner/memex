import { Driver } from '../drive.js';
import { serve } from '../serve.js';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
try {
    await d.navigate(BASE);
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await sleep(800);
    await ev(`window.__det = []; document.addEventListener('pointerdown', (e) => __det.push([e.detail, e.button, e.clientX, e.clientY, (e.target.className||e.target.tagName||'').toString().slice(0,60)]), true)`);
    await d.click(600, 400);
    await sleep(300);
    console.log(JSON.stringify(await ev(`__det`)));
} finally {
    await d.close();
    await close();
}
