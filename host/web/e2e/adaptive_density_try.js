// Adaptive-density page: the compressed report is one true letter sheet,
// its machine evidence stays out of print, and one page-defined card kind
// changes ontology with allotted width. Print is browser-generated PDF,
// not a physical print job.
// r[verify app.internal.exports] r[verify app.internal.space]
// The resize proof writes the page; keep the run out of the shared hub so
// the next run mints the bundle afresh rather than reopening that mutation.
process.env.LIT_DEVNET_HUB ??= 'off';
import { writeFileSync } from 'node:fs';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close } = await serve();
const d = await Driver.launch();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const ev = (body) => d.eval(body, true);
const json = async (body) => JSON.parse(await ev(`(async () => JSON.stringify(await (async () => { ${body} })()))()`));
const zoomId = `__lit.cards.find((c) => c.props?.name === "zoom-native-calling")?.id`;
const faceText = `(document.querySelector('[data-card-id="' + ${zoomId} + '"] .kindsvg')?.textContent ?? '')`;

async function resizeZoom(w) {
    // Do not await inside the page: the debug eval worker can keep the
    // main thread busy far longer than a CDP call may wait. The settle
    // probes below are the proof that the density pass landed.
    const h = w >= 430 ? 164 : w >= 230 ? 120 : 64;
    await ev(`(() => {
        const c = __lit.cards.find((c) => c.props?.name === "zoom-native-calling");
        __lit.doc.setCardRect(c.id, c.x, c.y, ${w}, ${h});
        __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
        return true; })()`);
}

try {
    await d.boot(BASE);
    await ev(`localStorage.setItem("literate:theme", "dark")`);
    await d.send('Page.reload', {});
    await d.waitForApp({ timeout: 120000 });
    await d.openPage('parts/adaptive-density', { listed: true, timeout: 120000 });
    await d.waitFor(`!!${zoomId}`, { timeout: 30000, label: 'adaptive-density zoomlane card minted' });
    const id = await ev(zoomId);
    await d.waitFor(`(document.querySelector('[data-card-id="${id}"] .kindsvg')?.textContent ?? '').includes("460c7a485")`, { timeout: 60000, label: 'wide zoomlane face' });

    const wide = await ev(faceText);
    check('wide allotted space keeps title, outcome and proof', wide.includes('Native WebRTC') && wide.includes('audio+video') && wide.includes('460c7a485'), wide);

    await d.waitFor(`(() => {
        const visible = __lit.cards.filter((c) => c.kind === "prose" && c.x < 1700);
        return visible.length === 14 && visible.every((c) => !!__lit.proseBmp[c.id]?.svg);
    })()`, { timeout: 120000, label: 'all visible prose baked before measuring layout' });

    const overlaps = await json(`
        const rs = [...document.querySelectorAll('.card[data-card-id]')].map((el) => {
            const c = __lit.cards.find((k) => k.id === el.dataset.cardId);
            return c && !c.internal && c.x < 1700 && c.kind !== 'paper' ? { id: c.kind + ':' + (c.props?.name ?? c.text.split('\\n')[0].slice(0, 18)), x: c.x, y: c.y, w: c.w, h: el.offsetHeight } : null;
        }).filter(Boolean);
        const bad = [];
        for (let i = 0; i < rs.length; i++) for (let j = i + 1; j < rs.length; j++) {
            const a = rs[i], b = rs[j];
            const ox = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x);
            const oy = Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y);
            if (ox > 4 && oy > 4) bad.push([a.id, b.id, Math.round(ox), Math.round(oy)]);
        }
        return { count: rs.length, bad, rows: rs.map((r) => [r.id, Math.round(r.y), Math.round(r.h), Math.round(r.y + r.h)]), bottom: Math.max(...rs.map((r) => r.y + r.h)) };`);
    check('the dense screen layout does not overlap its cards', overlaps.bad.length === 0, JSON.stringify(overlaps));
    check('the visible ontology stays inside one letter sheet', overlaps.bottom < 2200, JSON.stringify(overlaps));

    await resizeZoom(300);
    const mid = await d.settle(faceText, (t) => t.includes('audio+video') && !t.includes('460c7a485'), { timeout: 60000 });
    check('middle allotted space drops proof but keeps the claim', mid.includes('Native WebRTC') && mid.includes('audio+video') && !mid.includes('460c7a485'), mid);

    await resizeZoom(120);
    const tiny = await d.settle(faceText, (t) => t.includes('CALL') && !t.includes('audio+video'), { timeout: 60000 });
    check('narrow allotted space degrades to the token', tiny.includes('CALL') && !tiny.includes('Native WebRTC') && !tiny.includes('audio+video'), tiny);

    await resizeZoom(534);
    const restored = await d.settle(faceText, (t) => t.includes('460c7a485'), { timeout: 60000 });
    check('widening restores the full ontology', restored.includes('460c7a485'), restored);

    const faceGeo = await json(`
        const c = __lit.cards.find((c) => c.props?.name === "zoom-native-calling");
        const ts = [...document.querySelectorAll('[data-card-id="' + c.id + '"] .kindsvg text')];
        return { h: c.h, ys: ts.map((t) => Number(t.getAttribute("y"))), texts: ts.map((t) => t.textContent) };`);
    const detailY = faceGeo.texts.includes('browser↔browser audio+video; RTP measured') ? faceGeo.ys[faceGeo.texts.indexOf('browser↔browser audio+video; RTP measured')] : -1;
    const proofY = faceGeo.texts.findIndex((t) => t.includes('460c7a485'));
    check('the wide face lays detail and proof at different depths', detailY > 0 && proofY > 0 && faceGeo.ys[proofY] - detailY > 40, JSON.stringify(faceGeo));
    check('the full face carries its continuous density audit', faceGeo.texts.some((t) => /^full · screen · \d+‰$/.test(t)), JSON.stringify(faceGeo.texts));

    // A token SVG scaled up while the wide face was still landing can
    // transiently write a large fluid height. Semantic zoom is settled only
    // when the contract height has won that writeback again.
    const settledH = await d.settle(`(() => { const c = __lit.cards.find((c) => c.props?.name === "zoom-native-calling"); return c?.h ?? 0; })()`, (h) => h > 0 && h < 190, { timeout: 30000 });
    check('the wide contract height wins the fluid-height writeback', settledH > 0 && settledH < 190, String(settledH));

    const print = await json(`
        window.print = () => {};
        await __lit.printPage();
        await new Promise(r => setTimeout(r, 1500));
        const ps = document.getElementById("print-sheet");
        const sheets = ps ? [...ps.querySelectorAll(".psheet")] : [];
        const text = sheets.map((s) => s.textContent ?? '').join('\\n');
        return {
            theme: __lit.theme,
            sheets: sheets.length,
            chrome: ps ? ps.querySelectorAll(".pagetitle, .pagecut, .cardbar, .cardgrip, .pageface, .pageeye, .proselink, .cm-editor, button, a, input").length : -1,
            text,
            internal: text.includes("Record switchboard recovery evidence"),
            ledgerCount: text.includes("168 = 30 Record"),
            title: text.includes("Nina day report"),
            study: text.includes("semantic zoom"),
            zoom: text.includes("tier architecture mapped"),
            geom: __lit.cards.filter((c) => !c.internal).map((c) => [c.kind, Math.round(c.y), Math.round(c.h || 0), Math.round(c.y + (c.h || 0))]).sort((a, b) => b[3] - a[3]).slice(0, 8),
            zoomFaces: ps ? ps.querySelectorAll(".kindsvg").length : -1,
            truesize: !!ps?.classList.contains("truesize"),
            pageRule: document.getElementById("truesize-page")?.textContent ?? "",
            ruleSize: (document.getElementById("truesize-page")?.textContent.match(/size: ([\\d.]+)mm ([\\d.]+)mm/) ?? []).slice(1).map(Number),
        };`);
    check('print switches the dark page to light ink', print.theme === 'light', print.theme);
    check('the report prints as exactly one letter sheet', print.sheets === 1 && print.truesize && Math.abs((print.ruleSize?.[0] ?? 0) - 215.9) < 0.2 && Math.abs((print.ruleSize?.[1] ?? 0) - 279.4) < 0.2, JSON.stringify({ sheets: print.sheets, geom: print.geom, rule: print.pageRule, truesize: print.truesize }));
    check('the print carries the compressed report and study', print.title && print.ledgerCount && print.study, print.text.slice(0, 500));
    check('the page-defined zoom face survives as print ink', print.zoom && print.zoomFaces === 3, JSON.stringify({ zoom: print.zoom, zoomFaces: print.zoomFaces }));
    check('print re-invokes the face with the print medium', /full · print · \d+‰/.test(print.text), print.text.match(/full · [^\n]+/g)?.join(' | ') ?? 'no audit');
    check('interactive chrome drops away on paper', print.chrome === 0, String(print.chrome));
    check('the internal 168-row ledger stays out of the paper ontology', !print.internal, 'full ledger row appeared in print');

    const pdf = await d.send('Page.printToPDF', { printBackground: true, preferCSSPageSize: true }, { timeout: 120000 });
    const bytes = Buffer.from(pdf.data, 'base64');
    writeFileSync('/tmp/adaptive-density-print.pdf', bytes);
    const pages = (bytes.toString('latin1').match(/\/Type\s*\/Page[^s]/g) ?? []).length;
    check('browser print emulation produces a one-page PDF', pages === 1 && bytes.length > 10000, `pages=${pages} bytes=${bytes.length}`);

} catch (e) {
    console.error(e?.stack ?? e);
    ok = false;
} finally {
    await d.close();
    await close();
}
console.log(ok ? 'adaptive density: all passed' : 'adaptive density: FAILED');
process.exit(ok ? 0 : 1);
