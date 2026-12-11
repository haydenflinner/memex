// diag: screenshot the adv-room prose region, analyze text sharpness in-page
import { Driver } from '../drive.js';
import { serve } from '../serve.js';
import { readFileSync } from 'node:fs';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
try {
    await d.navigate(BASE);
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await ev(`if (__lit.game.on()) __lit.game.stop()`);
    await ev(`__lit.openPage('adv-room')`);
    await d.waitFor(`__lit.doc.name() === 'adv-room'`, { timeout: 30000 });
    await ev(`__lit.setView(262, 169, 0.6)`);
    await sleep(2500);
    // find where the prose actually lands: scan a tall strip below the room
    const box = await ev(`(() => {
        // prose markup is at (80,700) w=600; bake height unknown, probe
        // a few y's with p2s to bracket it
        return {
            tl: __lit.p2s(80, 695), br: __lit.p2s(680, 800),
            zoom: __lit.zoom, dpr: devicePixelRatio,
        };
    })()`);
    console.log('prose screen box:', JSON.stringify(box));
    const clip = {
        x: Math.floor(box.tl[0]) - 4, y: Math.floor(box.tl[1]) - 4,
        width: Math.ceil(box.br[0] - box.tl[0]) + 8, height: Math.ceil(box.br[1] - box.tl[1]) + 8,
        scale: 1,
    };
    const s = await d.send('Page.captureScreenshot', { format: 'png', clip });
    const b64 = s.data;
    // analyze in-page: decode, sample row luminance transitions
    const stats = await ev(`(async () => {
        const img = new Image();
        img.src = 'data:image/png;base64,${b64}';
        await img.decode();
        const c = document.createElement('canvas');
        c.width = img.width; c.height = img.height;
        const g = c.getContext('2d');
        g.drawImage(img, 0, 0);
        const px = g.getImageData(0, 0, c.width, c.height).data;
        // per-row: count dark-ish pixels (text ink) and local contrast
        const rows = [];
        for (let y = 0; y < c.height; y += 2) {
            let ink = 0, lo = 255, hi = 0;
            for (let x = 0; x < c.width; x += 2) {
                const i = (y * c.width + x) * 4;
                const l = 0.299 * px[i] + 0.587 * px[i + 1] + 0.114 * px[i + 2];
                if (l < 140) ink++;
                if (l < lo) lo = l; if (l > hi) hi = l;
            }
            if (ink > 3) rows.push({ y, ink, lo: Math.round(lo), hi: Math.round(hi) });
        }
        // sample column profiles inside the busiest text row
        const hot = rows.reduce((a, b) => (b.ink > a.ink ? b : a), rows[0] ?? { y: 0 });
        const prof = [];
        if (rows.length) {
            for (let x = 0; x < c.width; x += 1) {
                const i = (hot.y * c.width + x) * 4;
                prof.push(Math.round(0.299 * px[i] + 0.587 * px[i + 1] + 0.114 * px[i + 2]));
            }
        }
        // transitions across text edges, crisp text toggles fast
        let trans = 0;
        for (let i = 1; i < prof.length; i++) if (Math.abs(prof[i] - prof[i - 1]) > 40) trans++;
        return { w: c.width, h: c.height, textRows: rows.length, hot, trans, profSample: prof.slice(0, 60) };
    })()`);
    console.log('analysis:', JSON.stringify(stats));
    writeFileSync2('/tmp/adv-prose.png', b64);
} finally {
    await d.close();
    await closeVite();
}
function writeFileSync2(p, b64) {
    readFileSync; // noop
    import('node:fs').then((fs) => fs.writeFileSync(p, Buffer.from(b64, 'base64')));
}
