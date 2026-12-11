// Browser proof for the low-ink slice: the bundled proof page compiles,
// its scene paints, and real canvas pixels show the low-ink panel carrying
// much less filled-pixel coverage than the same solid panel.
// r[verify page.scene.lowink]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { writeFileSync } from 'node:fs';

const own = process.env.LIT_BASE ? null : await serve();
const BASE = process.env.LIT_BASE ?? own.base;
const d = await Driver.launch({ args: ['--window-size=1440,1100'] });
const ev = (expression) => d.eval(expression, true);
let ok = true;
const check = (name, passed, detail = '') => {
    console.log(`  ${passed ? 'ok' : 'FAIL'} ${name}${passed ? '' : ` — ${detail}`}`);
    if (!passed) ok = false;
};
try {
    await d.boot(BASE);
    await d.openPage('typesetting/lowink-proof', { listed: true, timeout: 120000 });
    await d.waitFor(`document.querySelector('.cardpin[data-scene="lowinkproof"] canvas')`, { timeout: 120000, label: 'lowinkproof canvas' });
    await d.waitFor(`(() => { const c = document.querySelector('.cardpin[data-scene="lowinkproof"] canvas'); return c && c.width > 100 && c.height > 100; })()`, { timeout: 120000, label: 'lowinkproof canvas sized' });
    await d.frames(4);
    const result = await ev(`(() => {
        const pin = (__lit.cardPins ?? []).find((p) => p.name === 'lowinkproof');
        const cnv = document.querySelector('.cardpin[data-scene="lowinkproof"] canvas');
        if (!pin || !cnv) return { error: 'missing pin or canvas', pin: !!pin, canvas: !!cnv };
        const specs = pin.specs ?? [];
        let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
        const take = (x, y) => { x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y); };
        let skipTo = 0, onlyViews = true;
        for (let i = 0; i < specs.length; i++) {
            const s = specs[i];
            if (i < skipTo) continue;
            if (['tf', 'expand', 'cam', 'layer'].includes(s.kind)) continue;
            const m = s.transform;
            const pt = (x, y) => m && m.length === 6 ? [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]] : [x, y];
            const box = (x, y, w, h) => { for (const q of [[x,y],[x+w,y],[x,y+h],[x+w,y+h]]) take(...pt(...q)); };
            if (s.kind === 'view') { box(s.x ?? 0, s.y ?? 0, s.w ?? 0, s.h ?? 0); skipTo = i + 1 + (s.n ?? 0); continue; }
            onlyViews = false;
            if (s.kind === 'line') { take(...pt(s.x ?? 0, s.y ?? 0)); take(...pt(s.x2 ?? 0, s.y2 ?? 0)); }
            else if (s.kind === 'path') for (const q of s.points ?? []) take(...pt(...q));
            else if (s.kind === 'text') box(s.x ?? 0, (s.y ?? 0) - (s.size ?? 12), (s.text?.length ?? 0) * (s.size ?? 12) * 0.6, s.size ?? 12);
            else box(s.x ?? 0, s.y ?? 0, s.w ?? 0, s.h ?? 0);
        }
        if (!(x1 > x0) || !(y1 > y0)) return { error: 'empty bounds', specs: specs.length };
        const pad = onlyViews ? 0 : 6;
        const view = [x0 - pad, y0 - pad, x1 - x0 + pad * 2, y1 - y0 + pad * 2];
        const k = Math.min(cnv.width / view[2], cnv.height / view[3]);
        const data = cnv.getContext('2d').getImageData(0, 0, cnv.width, cnv.height).data;
        const region = (x, y, w, h) => {
            const rx = Math.round((x - view[0]) * k), ry = Math.round((y - view[1]) * k);
            const rw = Math.round(w * k), rh = Math.round(h * k);
            let ink = 0, total = 0, alpha = 0;
            for (let yy = Math.max(0, ry); yy < Math.min(cnv.height, ry + rh); yy++) {
                for (let xx = Math.max(0, rx); xx < Math.min(cnv.width, rx + rw); xx++) {
                    const a = data[(yy * cnv.width + xx) * 4 + 3];
                    total++;
                    alpha += a;
                    if (a > 32) ink++;
                }
            }
            return { coverage: ink / total, mean_alpha: alpha / total / 255, pixels: total, box: [rx, ry, rw, rh] };
        };
        // The two panels are the same geometry. Only their bodies are
        // measured, excluding the shared caption at y=216.
        const normal = region(26, 56, 246, 142);
        const lowink = region(332, 56, 246, 142);
        const explicit = region(638, 56, 220, 142);
        return {
            pin: pin.name,
            specs: specs.length,
            hatch_specs: specs.filter((s) => s.hatch).length,
            compileError: __lit.report?.compileError ?? null,
            canvas: [cnv.width, cnv.height],
            view,
            normal,
            lowink,
            explicit,
            reduction_fraction: normal.coverage ? 1 - lowink.coverage / normal.coverage : null,
        };
    })()`);
    console.log(`LOWINK_BROWSER_JSON ${JSON.stringify(result)}`);
    check('bundled proof page is listed and opens', !result.error, JSON.stringify(result));
    check('proof page compiles in the browser', !result.compileError, result.compileError ?? '');
    check('the scene carries hatch metadata', result.hatch_specs >= 5, String(result.hatch_specs));
    check('canvas pixels are rendered', result.normal?.pixels > 10000 && result.lowink?.pixels > 10000, JSON.stringify([result.normal?.pixels, result.lowink?.pixels]));
    check('normal panel is mostly covered', result.normal?.coverage > 0.85, String(result.normal?.coverage));
    check('low-ink panel is sparse', result.lowink?.coverage < result.normal?.coverage * 0.35, `${result.lowink?.coverage} vs ${result.normal?.coverage}`);
    check('measured coverage reduction exceeds 65 percent', result.reduction_fraction > 0.65, String(result.reduction_fraction));
    const shot = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/lowink-proof-browser.png', Buffer.from(shot.data, 'base64'));
    console.log('  screenshot /tmp/lowink-proof-browser.png');
} finally {
    await d.close();
    own?.close?.();
}
process.exit(ok ? 0 : 1);
