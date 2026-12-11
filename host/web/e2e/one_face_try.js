// One face (🎨/one-face). A page has one face and a show-code setting.
// Hiding code takes the code cards off the sheet and the print, and moves
// nothing else. An internal prose card and an internal ink layer show to
// the author with a badge, and stay out of the print and the page bake.
// r[verify app.face.one] r[verify app.face.show-code] r[verify app.face.still]
// r[verify app.internal] r[verify app.internal.exports] r[verify app.internal.space]
// r[verify app.internal.badge]
import { createServer } from 'node:http';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { mkdtempSync, readFileSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../../..');
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

// `--app-only` / `--bake-only` run one half, so each fits a lock hold.
const want = (part) => !process.argv.includes(part === 'app' ? '--bake-only' : '--app-only');

// ---- the app ---------------------------------------------------------
if (want('app')) {
const { base: BASE, close } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const json = async (body) => JSON.parse(await ev(`(async () => JSON.stringify(await (async () => { ${body} })()))()`));

// a kept prose card, an internal prose card, a code card; a blue stroke on
// the base ink layer and a red one on an internal layer
const SETUP = `
    await __lit.openPage("one-face-e2e"); await new Promise(r => setTimeout(r, 1500));
    for (const c of [...__lit.cards]) __lit.doc.deleteCard(c.id);
    const kept = __lit.doc.addCard(150, 150, 700, "prose", "= Kept prose");
    const secret = __lit.doc.addCard(150, 500, 700, "prose", "= Secret note");
    const code = __lit.doc.addCard(150, 900, 700, "code", "let price = 25 * 4\\n");
    __lit.doc.setCardInternal(secret, true);
    if (!__lit.doc.layers().some((l) => l.id === "ink-int")) __lit.doc.addLayer("ink-int", "internal ink");
    __lit.doc.page.setLayerInternal("ink-int", true);
    const seg = (y, r, g, b) => ({ r, g, b, a: 1, size: 40, brush: "pen", erase: false,
        points: Array.from({ length: 40 }, (_, i) => [200 + i * 15, y, 0.5, i * 16]) });
    __lit.doc.page.addStrokes("ink-int", JSON.stringify([seg(1500, 0.95, 0.05, 0.05)]));
    __lit.doc.page.addStrokes("canvas", JSON.stringify([seg(1800, 0.05, 0.1, 0.95)]));
    __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
    await new Promise(r => setTimeout(r, 6000));
    window.print = () => {};
    return { kept, secret, code };`;

// what is on the sheet now, and where the kept card sits
const SHEET = (ids) => `
    const el = (id) => document.querySelector('.cards .card[data-card-id="' + id + '"]');
    const k = el(${JSON.stringify(ids.kept)});
    const s = el(${JSON.stringify(ids.secret)});
    return {
        showCode: __lit.showCode,
        code: !!el(${JSON.stringify(ids.code)}),
        secret: !!s,
        badge: !!s?.querySelector(".internalbadge"),
        kept: k ? [k.style.left, k.style.top, k.style.width] : null,
        peek: !!document.querySelector(".frontpeek"),
        chip: [...document.querySelectorAll("button.pageface")].map((b) => b.textContent.trim()),
    };`;

// print, then read the print DOM: text, the kept card's place, ink colours
const PRINT = (ids) => `
    await __lit.printPage();
    await new Promise(r => setTimeout(r, 1500));
    const ps = document.getElementById("print-sheet");
    const sheet = ps?.querySelector(".psheet");
    const dom = sheet?.querySelector(".psheetdom");
    const text = dom?.textContent ?? "";
    const k = dom?.querySelector('.card[data-card-id="' + ${JSON.stringify(ids.kept)} + '"]');
    let red = 0, blue = 0;
    const ink = sheet?.querySelector("canvas");
    if (ink) {
        const g = ink.getContext("2d").getImageData(0, 0, ink.width, ink.height).data;
        for (let i = 0; i < g.length; i += 4) {
            if (g[i] > 200 && g[i + 1] < 80 && g[i + 2] < 80) red++;
            if (g[i + 2] > 200 && g[i] < 80 && g[i + 1] < 120) blue++;
        }
    }
    window.dispatchEvent(new Event("afterprint"));
    return { kept: text.includes("Kept prose"), secret: text.includes("Secret note"), code: text.includes("let price"),
             keptAt: k ? [k.style.left, k.style.top] : null, red, blue };`;

const CHIP = `[...document.querySelectorAll("button.pageface")].find((b) => /code [☑☐]/.test(b.textContent)).click()`;

try {
    await d.boot(BASE);
    const ids = await json(SETUP);

    const a = await json(SHEET(ids));
    check('the author starts with code shown', a.showCode === true, JSON.stringify(a));
    check('one face: no front peek beside the sheet', a.peek === false);
    check('the chip is show code, not a face flip', a.chip.some((t) => /code [☑☐]/.test(t)) && !a.chip.some((t) => /front|back/.test(t)), JSON.stringify(a.chip));
    check('the author sees the internal card', a.secret);
    check('the internal card wears its badge', a.badge);

    const p1 = await json(PRINT(ids));
    check('code shown: the print carries the code', p1.code, JSON.stringify(p1));
    check('the print leaves the internal card out', p1.kept && !p1.secret, JSON.stringify(p1));
    check('the print leaves the internal ink layer out', p1.red === 0 && p1.blue > 500, `red ${p1.red} blue ${p1.blue}`);

    await ev(CHIP);
    await d.waitFor(`__lit.showCode === false`, { timeout: 5000, label: 'code hidden' });
    const b = await json(SHEET(ids));
    check('code hidden: the code card leaves the sheet', b.code === false, JSON.stringify(b));
    check('code hidden: the kept card has not moved', JSON.stringify(b.kept) === JSON.stringify(a.kept), `${JSON.stringify(a.kept)} → ${JSON.stringify(b.kept)}`);
    check('code hidden: the author still sees the internal card', b.secret && b.badge);

    const p2 = await json(PRINT(ids));
    check('code hidden: the print drops the code', !p2.code, JSON.stringify(p2));
    check('code hidden: the print keeps every other card where it was', JSON.stringify(p2.keptAt) === JSON.stringify(p1.keptAt), `${JSON.stringify(p1.keptAt)} vs ${JSON.stringify(p2.keptAt)}`);
    check('code hidden: the internal card and layer stay out', !p2.secret && p2.red === 0 && p2.blue > 500, JSON.stringify(p2));

    await ev(CHIP);
    await d.waitFor(`__lit.showCode === true`, { timeout: 5000, label: 'code shown again' });
} catch (e) {
    check('app run', false, e?.stack ?? String(e));
}
await d.close();
await close();
}

// ---- the page bake ---------------------------------------------------
// A stand-in body answers `readpage` with an internal prose card, so the
// bake's own filter is under test, whatever thin build is deployed.
const CARDS = [
    { id: 'c1', kind: 'code', x: 100, y: 100, w: 600, h: 0, text: 'let a = 2\nlet b = a * 21' },
    { id: 'p1', kind: 'prose', x: 100, y: 300, w: 600, h: 0, text: '= The answer is #m.b' },
    { id: 'p2', kind: 'prose', x: 100, y: 600, w: 600, h: 0, internal: true, text: '= Secret: a is #m.a' },
];
const bridge = createServer((req, res) => {
    let body = '';
    req.on('data', (c) => (body += c));
    req.on('end', () => {
        const { op } = JSON.parse(body || '{}');
        res.setHeader('content-type', 'application/json');
        res.end(JSON.stringify(op === 'readpage' ? { ok: true, result: { roster: 'e2e', cards: CARDS } } : { ok: false, error: `no ${op} here` }));
    });
});
if (want('bake')) {
await new Promise((r) => bridge.listen(0, '127.0.0.1', r));
try {
    const out = mkdtempSync(join(tmpdir(), 'one-face-bake-'));
    // async: the stand-in body answers on this process's event loop.
    // page.lina is written before the compile: its echo list is the holes
    // the kept prose reads. meta.json (what html.mjs renders) exists only
    // when the compile also succeeds.
    let refused = '';
    try {
        await promisify(execFile)('node', ['tools/bake/bake-page.mjs', '@e2e/one-face', out, '--port', String(bridge.address().port), '--force'], { cwd: ROOT });
    } catch (e) {
        refused = String(e?.stderr ?? e).split('\n').find((l) => l.startsWith('bake: refused')) ?? String(e);
    }
    const mim = readFileSync(join(out, 'page.lina'), 'utf8');
    const echoed = mim.slice(mim.indexOf('// the holes the prose reads')).split('\n').slice(1).filter(Boolean);
    check("the bake reads only the reader prose's holes", JSON.stringify(echoed) === '["b"]', JSON.stringify(echoed));
    if (existsSync(join(out, 'meta.json'))) {
        const meta = JSON.parse(readFileSync(join(out, 'meta.json'), 'utf8'));
        check('the bake keeps the reader prose', meta.prose.some((c) => c.id === 'p1'), JSON.stringify(meta.prose.map((c) => c.id)));
        check('the bake leaves the internal prose out', !meta.prose.some((c) => c.id === 'p2') && !JSON.stringify(meta).includes('Secret'), JSON.stringify(meta.prose.map((c) => c.id)));
    } else {
        console.log(`  note: the compile step refused, so no meta.json to read: ${refused.slice(0, 160)}`);
    }
} catch (e) {
    check('bake run', false, e?.stack ?? String(e));
}
bridge.close();
}

console.log(ok ? 'one_face: all ok' : 'one_face: FAILED');
process.exit(ok ? 0 : 1);
