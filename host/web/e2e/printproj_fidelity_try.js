// Raster fidelity harness for the live pamphlet march: extract the browser's
// composed SVG pages, rasterize them and the golden v14 PDF at the same
// geometry, and report per-page pixel metrics. This is measurement code, not
// an eyeball screenshot.
// r[verify print.projection.fidelity]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { mkdirSync, writeFileSync, readFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { PNG } from 'pngjs';

const OUT = process.env.PRINTPROJ_FIDELITY_OUT ?? '/tmp/livepamphlet-fidelity';
const GOLDEN = process.env.PAMPHLET_GOLDEN ?? '/private/tmp/ppreview/pamphlet-v14.pdf';
const WIDTH = 825;
const HEIGHT = 1275;
const DPI = 150;

const { base: BASE, close: closeVite } = process.env.LIT_BASE
    ? { base: process.env.LIT_BASE, close: () => {} }
    : await serve();
let pass = 0, fail = 0;
const ok = (cond, label) => {
    if (cond) { pass++; console.log(`  ok  ${label}`); }
    else { fail++; console.log(`FAIL  ${label}`); }
};
const sh = (cmd, args) => execFileSync(cmd, args, { stdio: ['ignore', 'pipe', 'pipe'] });
const lens = `document.querySelector('.printproj')`;
const attr = (a) => `(${lens}?.getAttribute('${a}') ?? '')`;

mkdirSync(`${OUT}/live-svg`, { recursive: true });
mkdirSync(`${OUT}/live-png`, { recursive: true });
mkdirSync(`${OUT}/golden-png`, { recursive: true });
mkdirSync(`${OUT}/diff`, { recursive: true });

function comparePngs(aPath, bPath, diffPath) {
    const a = PNG.sync.read(readFileSync(aPath));
    const b = PNG.sync.read(readFileSync(bPath));
    if (a.width !== b.width || a.height !== b.height) {
        return { error: `shape ${a.width}x${a.height} != ${b.width}x${b.height}` };
    }
    const n = a.width * a.height;
    const diff = new PNG({ width: a.width, height: a.height });
    let sum = 0, sq = 0, over8 = 0, over32 = 0, max = 0;
    for (let i = 0; i < n; i++) {
        const o = i * 4;
        const dr = Math.abs(a.data[o] - b.data[o]);
        const dg = Math.abs(a.data[o + 1] - b.data[o + 1]);
        const db = Math.abs(a.data[o + 2] - b.data[o + 2]);
        const d = (dr + dg + db) / 3;
        sum += d;
        sq += d * d;
        if (d > max) max = d;
        if (d > 8) over8++;
        if (d > 32) over32++;
        diff.data[o] = Math.min(255, d * 5);
        diff.data[o + 1] = Math.max(0, 180 - d * 3);
        diff.data[o + 2] = Math.max(0, 180 - d * 3);
        diff.data[o + 3] = 255;
    }
    writeFileSync(diffPath, PNG.sync.write(diff));
    return {
        mean: sum / n,
        rmse: Math.sqrt(sq / n),
        max,
        gt8: over8 / n,
        gt32: over32 / n,
    };
}

const driver = await Driver.launch();
try {
    await driver.boot(BASE);
    await driver.eval(`__lit.publishBundle({ dryRun: true, noTapes: true, only: ['printproj/live-pamphlet'] })`, true, 120000);
    await driver.openPage('printproj/live-pamphlet', { timeout: 60000 });
    await driver.waitFor(`!!${lens}`, { timeout: 30000, label: 'print projection card mounted' });
    await driver.waitFor(`Number(${attr('data-print-pages')}) === 16`, { timeout: 180000, label: 'all sixteen live print pages composed' });
    await driver.waitFor(`${attr('data-print-busy')} === 'false'`, { timeout: 240000, label: 'leaf and imposed print artifacts finished' });
    const err = await driver.eval(attr('data-print-error'));
    ok(!err, 'the live v14 composition completed without a typeset error');
    const state = await driver.eval(`(() => ({ edition: ${attr('data-print-edition')}, output: ${attr('data-print-output')}, chars: Number(${attr('data-print-chars')}), calls: ${attr('data-print-calls')}, leafMs: Number(${attr('data-print-leaf-ms')}), imposedMs: Number(${attr('data-print-imposed-ms')}), imposedBytes: Number(${attr('data-print-imposed-bytes')}) }))()`);
    console.log('  live state:', JSON.stringify(state));
    const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(new URL('../../../docs/devlog/printproj-fidelity-browser.png', import.meta.url), Buffer.from(shot.data, 'base64'));

    const svgs = await driver.eval(`Array.from(document.querySelectorAll('.printpage svg')).map((x) => x.outerHTML)`);
    ok(svgs.length === 16, `the browser exposed ${svgs.length} vector pages`);
    for (let i = 0; i < svgs.length; i++) {
        const no = String(i + 1).padStart(2, '0');
        writeFileSync(`${OUT}/live-svg/page-${no}.svg`, svgs[i]);
    }

    const blobB64 = async (download) => driver.eval(`(async () => {
        const a = document.querySelector('.printprojhead a[download="${download}"]');
        if (!a) return '';
        const res = await fetch(a.href);
        const bytes = new Uint8Array(await res.arrayBuffer());
        let bin = '';
        for (let i = 0; i < bytes.length; i += 32768) bin += String.fromCharCode(...bytes.subarray(i, i + 32768));
        return btoa(bin);
    })()`, true, 30000);
    const pdfB64 = await blobB64('pamphlet-live.pdf');
    ok(!!pdfB64, 'the live projection exposes a downloadable PDF artifact');
    if (pdfB64) {
        writeFileSync(`${OUT}/live.pdf`, Buffer.from(pdfB64, 'base64'));
        sh('pdftoppm', ['-r', String(DPI), '-png', `${OUT}/live.pdf`, `${OUT}/live-png/page`]);
    }
    const imposedB64 = await blobB64('pamphlet-imposed-live.pdf');
    ok(!!imposedB64, 'the live projection exposes a duplex-imposed PDF artifact');
    if (imposedB64) {
        writeFileSync(`${OUT}/imposed-live.pdf`, Buffer.from(imposedB64, 'base64'));
        mkdirSync(`${OUT}/imposed-live-png`, { recursive: true });
        mkdirSync(`${OUT}/imposed-golden-png`, { recursive: true });
        sh('pdftoppm', ['-r', String(DPI), '-png', `${OUT}/imposed-live.pdf`, `${OUT}/imposed-live-png/page`]);
        sh('pdftoppm', ['-r', String(DPI), '-png', new URL('../../../tools/paperprint/imposed.pdf', import.meta.url).pathname, `${OUT}/imposed-golden-png/page`]);
    }

    sh('pdftoppm', ['-r', String(DPI), '-png', GOLDEN, `${OUT}/golden-png/page`]);
    const metrics = [];
    for (let i = 1; i <= 16; i++) {
        const no = String(i).padStart(2, '0');
        const m = comparePngs(`${OUT}/live-png/page-${no}.png`, `${OUT}/golden-png/page-${no}.png`, `${OUT}/diff/page-${no}.png`);
        metrics.push({ page: i, ...m });
        if (m.error) console.log(`  page ${no}: ${m.error}`);
        else console.log(`  page ${no}: mean=${m.mean.toFixed(3)} rmse=${m.rmse.toFixed(3)} max=${m.max.toFixed(1)} gt8=${(100 * m.gt8).toFixed(2)}% gt32=${(100 * m.gt32).toFixed(2)}%`);
    }
    const imposedMetrics = [];
    if (imposedB64) {
        for (let i = 1; i <= 8; i++) {
            const m = comparePngs(`${OUT}/imposed-live-png/page-${i}.png`, `${OUT}/imposed-golden-png/page-${i}.png`, `${OUT}/diff/imposed-${i}.png`);
            imposedMetrics.push({ page: i, ...m });
            if (m.error) console.log(`  imposed ${i}: ${m.error}`);
            else console.log(`  imposed ${i}: mean=${m.mean.toFixed(3)} rmse=${m.rmse.toFixed(3)} gt32=${(100 * m.gt32).toFixed(2)}%`);
        }
    }
    writeFileSync(`${OUT}/metrics.json`, JSON.stringify({ state, width: WIDTH, height: HEIGHT, dpi: DPI, metrics, imposedMetrics }, null, 2));
    const badShapes = metrics.filter((m) => m.error).length + imposedMetrics.filter((m) => m.error).length;
    const worst32 = Math.max(...metrics.filter((m) => !m.error).map((m) => m.gt32), 0);
    const worstMean = Math.max(...metrics.filter((m) => !m.error).map((m) => m.mean), 0);
    ok(badShapes === 0, 'all live and golden rasters share the v14 page geometry');
    console.log(`  summary: worst mean=${worstMean.toFixed(3)}, worst gt32=${(100 * worst32).toFixed(2)}%`);
    console.log(`  evidence: ${OUT}`);
} finally {
    await driver.close();
    await closeVite();
}
console.log(`${pass} passed, ${fail} failed`);
process.exit(fail ? 1 : 0);
