// Scratch: verify printed image placement in the PDF (top-left anchored).
import { Driver } from '../drive.js';
import { serve } from '../serve.js';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import { createServer } from 'node:net';
import zlib from 'node:zlib';

const web = join(dirname(fileURLToPath(import.meta.url)), '../..');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const driver = await Driver.launch();
try {
    await driver.navigate(BASE);
    await driver.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await driver.eval(`__lit.openPage('pong')`, true);
    await driver.waitFor(`__lit.doc.name() === 'pong'`, { timeout: 15000 });
    await driver.eval('window.print = () => 0');
    await driver.eval(`document.querySelector('button[aria-label="print page"]')?.click()`, true);
    await driver.waitFor(`!!document.querySelector('#print-sheet img')`, { timeout: 10000 });

    for (const label of ['default', 'zero']) {
        const { data } = await driver.send('Page.printToPDF', {
            printBackground: true,
            preferCSSPageSize: true,
            ...(label === 'zero' ? { marginTop: 0, marginBottom: 0, marginLeft: 0, marginRight: 0 } : {}),
        });
        const buf = Buffer.from(data, 'base64');
        const str = buf.toString('latin1');
        const streams = [...str.matchAll(/stream\r?\n([\s\S]*?)endstream/g)]
            .map(m => { try { return zlib.inflateSync(Buffer.from(m[1], 'latin1')).toString('latin1'); } catch { return ''; } })
            .filter(Boolean);
        // largest-scale cm before /X Do = image placement
        let best = null;
        for (const s of streams) {
            for (const m of s.matchAll(/([\d.]+) ([\d.]+) ([\d.]+) ([\d.]+) ([\d.]+) ([\d.]+) cm/g)) {
                if (+m[1] > 100 && (!best || +m[1] > +best[1])) best = m;
            }
        }
        if (best) {
            const w = (+best[1]) * 25.4 / 72, x = (+best[5]) * 25.4 / 72;
            const y = (279.4 - (+best[6]) * 25.4 / 72) - (+best[4]) * 25.4 / 72;
            console.log(label, `img: ${w.toFixed(2)}mm wide, x=${x.toFixed(2)}mm, top=${y.toFixed(2)}mm`);
        } else console.log(label, 'no image cm found');
    }
} finally {
    driver.close();
    closeVite();
}
