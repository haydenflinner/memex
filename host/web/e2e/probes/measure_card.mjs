// Scratch: measure where a code card's first-line text lands vs card.y.
import { Driver } from '../drive.js';
import { serve } from '../serve.js';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import { createServer } from 'node:net';

const web = join(dirname(fileURLToPath(import.meta.url)), '../..');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const driver = await Driver.launch();
try {
    await driver.navigate(BASE);
    await driver.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await driver.eval(`__lit.openPage('stampprobe')`, true);
    await driver.waitFor(`__lit.doc.name() === 'stampprobe'`, { timeout: 15000 });
    await driver.waitFor(`!!document.querySelector('.cm-content')`, { timeout: 8000 });
    await driver.eval(`__lit.mode = 'edit'`);
    await driver.eval(`document.querySelector('.cm-content').focus()`);
    await driver.type('let x = 1;');
    await sleep(300);
    await driver.eval(`__lit.mode = 'draw'`);

    // On-screen truth: first line box + first glyph in plane coords.
    const res = await driver.eval(`(() => {
        const card = __lit.doc.cards()[0];
        const line = document.querySelector('.card .cm-line');
        const r = line.getBoundingClientRect();
        const range = document.createRange();
        const textNode = line.firstChild?.nodeType === 3 ? line.firstChild : line.querySelector('*')?.firstChild;
        if (textNode) range.selectNodeContents(textNode);
        const gr = range.getBoundingClientRect();
        return { cardY: card.y, cardX: card.x,
                 lineTopCss: r.top, lineLeftCss: r.left,
                 glyphTopCss: gr.top, glyphLeftCss: gr.left };
    })()`);
    const probe = await driver.eval(`(() => {
        const [ax, ay] = __lit.p2s(0, 0);
        const [bx, by] = __lit.p2s(100, 100);
        return { ax, ay, bx, by };
    })()`);
    const inv = (cx, cy) => {
        const z = (probe.bx - probe.ax) / 100;
        return [(cx - probe.ax) / z, (cy - probe.ay) / z];
    };
    const screen = {
        glyphTop: inv(0, res.glyphTopCss)[1],
        glyphLeft: inv(res.glyphLeftCss, 0)[0],
        lineTop: inv(0, res.lineTopCss)[1],
        lineLeft: inv(res.lineLeftCss, 0)[0],
    };
    console.log('screen plane coords:', JSON.stringify(screen), 'card:', res.cardX, res.cardY);

    // Now the print bitmap: run printPage (stub window.print), decode the img.
    await driver.eval('window.print = () => 0');
    await driver.eval(`document.querySelector('button[aria-label="print page"]')?.click()`, true);
    await driver.waitFor(`!!document.querySelector('#print-sheet img')`, { timeout: 10000 });
    const stamp = await driver.eval(`(async () => {
        const img = document.querySelector('#print-sheet img');
        const bmp = await createImageBitmap(img);
        const c = new OffscreenCanvas(bmp.width, bmp.height);
        const cx = c.getContext('2d');
        cx.drawImage(bmp, 0, 0);
        const d = cx.getImageData(0, 0, bmp.width, bmp.height).data;
        let top = -1, left = -1;
        for (let y = 0; y < bmp.height && top < 0; y++)
            for (let x = 0; x < bmp.width; x++)
                if (d[(y * bmp.width + x) * 4] < 150) { top = y; break; }
        for (let x = 0; x < bmp.width && left < 0; x++)
            for (let y = 0; y < bmp.height; y++)
                if (d[(y * bmp.width + x) * 4] < 150) { left = x; break; }
        return { top, left };
    })()`, true);
    console.log('stamped glyph top-left in bitmap:', JSON.stringify(stamp));
    console.log('delta vs screen glyph:', (stamp.top - screen.glyphTop).toFixed(1), 'px vert,', (stamp.left - screen.glyphLeft).toFixed(1), 'px horiz');
} finally {
    driver.close();
    closeVite();
}
