// The conning display (`lessons/applied/conning.memex`) end to end, with real
// input: the page compiles and its checks and its kits' checks pass with no
// lint warning; the display draws with the imported OpenBridge day colours;
// dragging the rudder-order widget with the keyboard redraws it; scene text carries
// numeric weight into the Canvas2D font string; picking the night palette repaints
// its ground in the night token. It saves the day
// display's canvas for `openbridge/compare.js` (CONNING_SHOT=<path>).
// r[verify applied.conning]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
const tokens = JSON.parse(readFileSync(join(web, 'openbridge/imported.json'), 'utf8')).tokens;
const hex = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
const SHOT = process.env.CONNING_SHOT ?? join(web, '.devnet/openbridge/nina-conning.png');

const { base, close } = await serve();
const d = await Driver.launch({ args: ['--window-size=1440,1000'] });
const ev = (s) => d.eval(s, true);
let failed = 0;
const check = (name, good, detail = '') => { console.log(`  ${good ? 'ok' : 'FAIL'} ${name}${good ? '' : ` — ${detail}`}`); if (!good) failed++; };
const t0 = Date.now();
const lap = (m) => console.log(`  [${((Date.now() - t0) / 1000).toFixed(1)}s] ${m}`);
const card = (kind, name) => ev(`JSON.parse(JSON.stringify(__lit.cards.find(c=>c.kind===${JSON.stringify(kind)}&&c.text.startsWith(${JSON.stringify(name + '\n')}))))`);
const center = async (id) => {
    await d.waitFor(`(async()=>{if(!__lit.centerCard(${JSON.stringify(id)}))return false;await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));const r=document.querySelector('[data-card-id="'+${JSON.stringify(id)}+'"]')?.getBoundingClientRect();return r&&r.top>=16&&r.bottom<=innerHeight-16;})()`, { timeout: 30000, label: 'card settles in the viewport' });
    await d.frames(4);
};
const widget = async (name) => { const c = await card('widget', name); await center(c.id); return `[data-card-id="${c.id}"] .wgt`; };
const CANVAS = `.cardpin[data-scene="conning"] canvas`;
/// The scene canvas as a PNG data URL.
const shot = () => ev(`document.querySelector(${JSON.stringify(CANVAS)})?.toDataURL('image/png') ?? ''`);
/// The colour at scene point (x, y): the canvas holds the scene at 2 px a
/// scene px on a margin, so find the margin from the first opaque pixel.
const at = (x, y) => ev(`(() => {
    const c = document.querySelector(${JSON.stringify(CANVAS)}); if (!c) return null;
    const o = document.createElement('canvas'); o.width = c.width; o.height = c.height;
    const og = o.getContext('2d'); og.drawImage(c, 0, 0);
    const d = og.getImageData(0, 0, o.width, o.height).data;
    let m = 0; while (m < o.width && d[(m * o.width + m) * 4 + 3] === 0) m++;
    const k = (o.width - 2 * m) / 1536;
    const i = (Math.round(m + ${y} * k) * o.width + Math.round(m + ${x} * k)) * 4;
    return [d[i], d[i + 1], d[i + 2]];
})()`);
const near = (a, b, tol = 3) => !!a && a.every((v, i) => Math.abs(v - b[i]) <= tol);
try {
    await d.boot(base, { bundle: true });
    lap('booted');
    // Record every Canvas2D font shorthand the first paint assigns. The
    // hook sits on the prototype before the page opens, so the conning
    // canvas's own paint is the evidence — no renderer reimplementation.
    await ev(`(() => {
        if (window.__fontLog) return true;
        const d = Object.getOwnPropertyDescriptor(CanvasRenderingContext2D.prototype, 'font');
        const log = [];
        window.__fontLog = log;
        Object.defineProperty(CanvasRenderingContext2D.prototype, 'font', {
            configurable: true,
            get() { return d.get.call(this); },
            set(v) { if (log.length < 10000) log.push(String(v)); d.set.call(this, v); },
        });
        return true;
    })()`);
    await d.openPage('conning', { listed: true, timeout: 180000 });
    await d.waitFor(`!!document.querySelector(${JSON.stringify(CANVAS)})`, { timeout: 180000, label: 'the display draws' });
    lap('display');

    // ---- it compiles, its checks pass, no lint ----
    await ev('__lit.runChecks()');
    await d.waitFor('__lit.report && (__lit.report.compileError || (__lit.report.results ?? []).length > 0)', { timeout: 120000, label: 'checks ran' });
    const rep = await ev('JSON.parse(JSON.stringify(__lit.report))');
    check('the page compiles', !rep.compileError, String(rep.compileError).slice(0, 300));
    check('every page check passes', rep.results.length >= 3 && rep.results.every((r) => r.ok), `${rep.results.length} results; ` + JSON.stringify(rep.results.filter((r) => !r.ok)).slice(0, 400));
    check('no lint warning', !(rep.compileWarnings ?? []).length, JSON.stringify(rep.compileWarnings ?? []).slice(0, 300));
    const parts = await ev('__lit.liveEnv?.parts');
    check('the display is hundreds of shapes', parts > 300, String(parts));
    const shown = await ev('__lit.liveEnv?.shown_count');
    console.log(`  shown: ${shown} distinct quantities and states`);
    check('the display shows at least 60 distinct quantities', shown >= 60, String(shown));

    // ---- real font weight reaches the running renderer ----
    const pins = await ev('JSON.parse(JSON.stringify(__lit.cardPins))');
    const pin = pins.find((p) => p.name === 'conning');
    const texts = (pin?.specs ?? []).filter((t) => t.kind === 'text' && t.text);
    const weighted = texts.filter((t) => (t.weight ?? 400) >= 600);
    const regular = texts.filter((t) => !t.weight || t.weight < 600);
    console.log(`  text specs: ${texts.length}, weighted: ${weighted.length}, sample weight=${weighted[0]?.weight}`);
    check('the pinned scene has text specs', texts.length > 40, String(texts.length));
    check('semibold HMI text reaches the browser as weight 600', weighted.length >= 20 && weighted.every((t) => t.weight === 600), JSON.stringify(weighted.slice(0, 4)));
    check('ordinary HMI text remains unweighted', regular.length >= 20, `${regular.length} regular of ${texts.length}`);
    const fonts = await ev('window.__fontLog ?? []');
    const weightedFonts = fonts.filter((f) => /(?:^|\s)600\s/.test(f));
    const plainFonts = fonts.filter((f) => /^\d+(?:\.\d+)?px ui-monospace, monospace$/.test(f));
    console.log(`  canvas fonts: ${fonts.length}, weighted: ${weightedFonts.length}, plain: ${plainFonts.length}, sample=${weightedFonts[0]}`);
    check('the scene canvas paint assigns real 600-weight font strings', weightedFonts.length >= 20, JSON.stringify(fonts.slice(0, 8)));
    check('ordinary scene text keeps the historical monospace font string', plainFonts.length >= 20, JSON.stringify(fonts.slice(0, 8)));

    // ---- day colours from the OpenBridge tokens ----
    const day = tokens.day;
    check('outer margin is the day ground token', near(await at(1.5, 400), hex(day['border-outline-color'])), JSON.stringify(await at(1.5, 400)));
    check('a panel is the day container token', near(await at(760, 120), hex(day['container-background-color'])), JSON.stringify(await at(760, 120)));
    check('the bar is the day global container token', near(await at(800, 20), hex(day['container-global-color'])), JSON.stringify(await at(800, 20)));
    const png0 = await shot();
    mkdirSync(dirname(SHOT), { recursive: true });
    writeFileSync(SHOT, Buffer.from(png0.split(',')[1], 'base64'));
    writeFileSync(SHOT.replace(/\.png$/, '.json'), JSON.stringify({ page: 'applied/conning', parts, shown: await ev('__lit.liveEnv?.shown') }, null, 1) + '\n');
    lap(`saved ${SHOT}`);

    // ---- the rudder order: keyboard on the real slider ----
    const rud = await widget('rudder_order');
    await d.clickEl(rud + ' input[type=range]');
    await d.key('End');
    await d.waitFor('__lit.liveEnv?.rudder_order === 35', { timeout: 60000, label: 'rudder order at the stop' });
    await d.waitFor(`document.querySelector(${JSON.stringify(CANVAS)})?.toDataURL('image/png') !== ${JSON.stringify(png0)}`, { timeout: 60000, label: 'the display redraws' });
    check('the rudder order redraws the display', true);

    // ---- night palette: a real click on the radio ----
    const pal = await widget('palette');
    await d.clickEl(pal + ' .wgtchoice:nth-child(3) input[type=radio]');
    await d.waitFor('__lit.liveEnv?.palette === "night"', { timeout: 60000, label: 'night picked' });
    const night = tokens.night;
    await d.waitFor(`(() => { const c = document.querySelector(${JSON.stringify(CANVAS)}); return !!c; })()`, { timeout: 30000 });
    let got = null;
    for (let i = 0; i < 60 && !near(got, hex(night['container-background-color'])); i++) { got = await at(760, 120); await new Promise((r) => setTimeout(r, 500)); }
    check('night repaints a panel in the night container token', near(got, hex(night['container-background-color'])), JSON.stringify(got) + ' want ' + night['container-background-color']);

    // ---- the ferry: the same panels compose for a second case ----
    await d.openPage('conning-ferry', { listed: true, timeout: 180000 });
    await d.waitFor(`!!document.querySelector(${JSON.stringify(CANVAS)}) && __lit.liveEnv?.shown_count > 0`, { timeout: 180000, label: 'the ferry display draws' });
    await ev('__lit.runChecks()');
    await d.waitFor('__lit.report && (__lit.report.compileError || (__lit.report.results ?? []).length > 0)', { timeout: 120000, label: 'ferry checks ran' });
    const frep = await ev('JSON.parse(JSON.stringify(__lit.report))');
    check('the ferry page compiles and its checks pass', !frep.compileError && frep.results.length >= 3 && frep.results.every((r) => r.ok), String(frep.compileError ?? '').slice(0, 200) + JSON.stringify(frep.results.filter((r) => !r.ok)).slice(0, 300));
    check('the ferry page has no lint warning', !(frep.compileWarnings ?? []).length, JSON.stringify(frep.compileWarnings ?? []).slice(0, 300));
    const fshown = await ev('__lit.liveEnv?.shown_count');
    console.log(`  ferry shown: ${fshown}`);
    check('the ferry display shows at least 60 distinct quantities', fshown >= 60, String(fshown));
    const fpng = await shot();
    const FSHOT = SHOT.replace(/\.png$/, '-ferry.png');
    writeFileSync(FSHOT, Buffer.from(fpng.split(',')[1], 'base64'));
    writeFileSync(FSHOT.replace(/\.png$/, '.json'), JSON.stringify({ page: 'applied/conning-ferry', parts: await ev('__lit.liveEnv?.parts'), shown: await ev('__lit.liveEnv?.shown') }, null, 1) + '\n');
    lap(`saved ${FSHOT}`);

    // ---- the darkly live layer accepts the same metadata ----
    // Conning itself is a pinned picture (Canvas2D). A `live_*` fn is the
    // other Nina scene path: its prims replace a darkly vector layer, so
    // this scratch page proves the wasm protocol did not drop wght there.
    const probeSrc = [
        'struct WNode { kind: str, x: float, y: float, text: str, size: float, fill: str, align: str, weight: int, family: str, stretch: float }',
        'fn wt(y: float, text: str, weight: int, family: str) -> WNode {',
        '    WNode { kind = "text", x = 24.0, y, text, size = 32.0, fill = "#ffffff", align = "left", weight, family, stretch = 100.0 }',
        '}',
        'fn live_weightprobe() -> [WNode] {',
        '    [wt(80.0, "SEMIBOLD", 600, "Noto Sans"), wt(124.0, "REGULAR", 400, "")]',
        '}',
    ].join('\n');
    await d.openPage('zz-fontweight-live', { timeout: 120000 });
    await ev(`(() => {
        for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id);
        __lit.addCard(48, 48, 640, 'code', ${JSON.stringify(probeSrc)});
        __lit.syncCards();
        __lit.kick();
        return 1;
    })()`);
    await d.waitFor(`(async () => {
        const id = __lit.live?.layer;
        if (id == null || !__lit.engine) return false;
        const r = await __lit.engine.api.textObjects({ id }).catch(() => null);
        return (r?.objects ?? []).some((t) => t.content === 'SEMIBOLD');
    })()`, { timeout: 120000, label: 'the live weight probe reaches the vector layer' });
    const liveId = await ev('__lit.live?.layer ?? -1');
    const vectorTexts = await ev(`(async () => JSON.parse(JSON.stringify((await __lit.engine.api.textObjects({ id: ${liveId} })).objects ?? [])))()`);
    const sem = vectorTexts.find((t) => t.content === 'SEMIBOLD');
    const reg = vectorTexts.find((t) => t.content === 'REGULAR');
    console.log(`  darkly vector texts: ${vectorTexts.length}, semibold wght=${sem?.variations?.wght}, family=${sem?.font_family}`);
    check('live vector text reaches darkly as wght 600', sem?.variations?.wght === 600, JSON.stringify(sem ?? null));
    check('live vector family reaches darkly', sem?.font_family === 'Noto Sans', JSON.stringify(sem ?? null));
    check('regular live vector text carries no weight axis', !!reg && !(reg.variations?.wght), JSON.stringify(reg ?? null));

    const errs = d.consoleErrors.filter((e) => !/favicon|127\.0\.0\.1:7347|__diff\/health|pkg-lite is stale|\/src\/bundle\.ts/i.test(e));
    check('no console errors', !errs.length, errs.slice(0, 3).join(' | '));
} finally {
    await d.close();
    lap('closed');
    close();
}
process.exit(failed ? 1 : 0);
