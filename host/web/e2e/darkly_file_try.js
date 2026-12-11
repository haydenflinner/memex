// `.darkly` round trip: export the page's picture, check the zip is a
// real darkly document, then drop it back on as an image card.
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { unzipSync } from 'fflate';

const { base: BASE, close: closeVite } = await serve();

let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch();
const drop = (name, delay = false) => d.eval(`(() => {
    const name = ${JSON.stringify(name)};
    if (${delay}) {
        const read = File.prototype.arrayBuffer;
        File.prototype.arrayBuffer = function () {
            if (this.name !== name) return read.call(this);
            File.prototype.arrayBuffer = read;
            const bytes = read.call(this);
            return new Promise((resolve) => { window.__releaseDarkly = () => resolve(bytes); });
        };
    }
    const dt = new DataTransfer();
    dt.items.add(new File([new Uint8Array(window.__dl.bytes)], name));
    const wrap = document.querySelector('.canvas-wrap');
    const r = wrap.getBoundingClientRect();
    wrap.dispatchEvent(new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true, clientX: r.x + 300, clientY: r.y + 300 }));
})()`);
const imageCount = `__lit.cards.filter((c) => c.kind === 'image').length`;
try {
    await d.boot(BASE);
    await d.openPage('scratch');
    // a stroke, so the export carries ink
    await d.eval(`__lit.mode = 'draw'; __lit.tool = 'draw'`);
    const r = await d.eval(`document.querySelector('.canvas-wrap').getBoundingClientRect().toJSON()`);
    const pts = Array.from({ length: 30 }, (_, i) => [r.x + 200 + i * 8, r.y + 250 + Math.sin(i / 3) * 40]);
    const strokes0 = await d.eval(`__lit.doc.strokes().length`);
    await d.stroke(pts);
    await d.waitFor(`__lit.doc.strokes().length > ${strokes0}`, { timeout: 5000, label: 'stroke landed' });

    // capture the download instead of saving it
    await d.eval(`(() => {
        window.__dl = null;
        HTMLAnchorElement.prototype.click = function () {
            const name = this.download;
            fetch(this.href).then((r) => r.arrayBuffer()).then((b) => { window.__dl = { name, bytes: [...new Uint8Array(b)] }; });
        };
    })()`);
    await d.eval(`document.querySelector('button[title^="export the picture as .darkly"]').click()`);
    await d.waitFor('window.__dl', { timeout: 20000, label: 'download' });
    const dl = await d.eval('window.__dl');
    check('export downloads scratch.darkly', dl.name === 'scratch.darkly', dl.name);
    const files = unzipSync(new Uint8Array(dl.bytes));
    const names = Object.keys(files);
    check('zip has manifest + composite + thumbnail',
        ['manifest.json', 'composite.png', 'thumbnail.png'].every((n) => names.includes(n)), names.join(','));
    const manifest = JSON.parse(new TextDecoder().decode(files['manifest.json']));
    console.log('  manifest keys:', Object.keys(manifest).join(','), '· files:', names.length);

    // drop it back on: one more image card
    const before = await d.eval(imageCount);
    await drop('art.darkly');
    const landed = await d.waitFor(`${imageCount} > ${before}`, { timeout: 10000 })
        .then(() => true).catch(() => false);
    check('dropping a .darkly adds an image card', landed, await d.eval('__lit.status'));

    const originImages = await d.eval(imageCount);
    await drop('delayed-art.darkly', true);
    await d.waitFor(`typeof window.__releaseDarkly === 'function'`, { label: 'Darkly read started' });
    await d.openPage('darkly-other');
    const otherImages = await d.eval(imageCount);
    await d.eval('window.__releaseDarkly()');
    await d.waitFor(`${imageCount} !== ${otherImages} || /page changed/.test(__lit.status)`, {
        timeout: 10000, label: 'Darkly import finished',
    });
    check('a late .darkly adds no image to the new page', await d.eval(imageCount) === otherImages, await d.eval('__lit.status'));
    await d.openPage('scratch');
    check('a late .darkly leaves the original page alone', await d.eval(imageCount) === originImages);
    // 127.0.0.1:7347, the opt-in ink-reader probe; refused is fine (smoke filters it too)
    const errs = d.consoleErrors.filter((e) => !/favicon|127\.0\.0\.1:7347/i.test(e));
    check('no console errors', !errs.length, errs.slice(0, 2).join(' | '));
} finally {
    await d.close();
    closeVite();
}
process.exitCode = ok ? 0 : 1;
