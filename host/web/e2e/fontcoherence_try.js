// Font/theme coherence harness: one representative prose corpus under
// metric-diverse catalog faces. For every face it measures the same
// document in the Typst card bake, the CodeMirror source editor, and a
// fixed-page print projection, then reports drift instead of asserting
// pixel equality.
//
//   ../../tools/build-lock node e2e/fontcoherence_try.js
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const corpus = [
    '= Coherence corpus',
    '',
    'Nina pages mix ordinary prose, numbers, inline `code`, and references. Invoices total 1,234.50, measurements span 18-42 mm, and readers scan headings before paragraphs.',
    '',
    'Typography is the rhythm of lines, the length of a measure, and the number of page turns a reader must make. *Strong text* and //emphasized text// should keep their places when a page changes face.',
    '',
    '- A bullet with enough words to wrap in a narrow card',
    '- Another bullet with 123.456 units and a plain hyphenated compound',
    '',
    '== Small heading',
    '',
    'The editor, the baked card, and the print projection are three views of one document. Their geometry need not be identical, but their drift must be bounded and inspectable.',
].join('\n');

const d = await Driver.launch();
const ev = (expr) => d.eval(expr, true);

async function measureAt(id, label) {
    await d.frames(2);
    const expr = String.raw`(async () => {
        const id = ${JSON.stringify(id)};
        const label = ${JSON.stringify(label)};
        __lit.mode = 'edit';
        const { crd } = await __lit.mod('crd');
        crd.editCardId = id;
        await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
        __lit.mountAllCardViews();
        const v = __lit.cmView(id);
        if (!v) return { label, error: 'no editor view' };
        v.measure?.();
        let editorH = 0;
        for (let ln = 1; ln <= v.state.doc.lines; ln++) editorH += v.lineBlockAt(v.state.doc.line(ln).from).height;
        const scrollerCss = getComputedStyle(v.scrollDOM);
        const contentCss = getComputedStyle(v.contentDOM);
        editorH += parseFloat(contentCss.paddingTop) + parseFloat(contentCss.paddingBottom);
        const bake = __lit.proseBmp[id];
        const type = __lit.cards.find((c) => c.text.startsWith('¶type'))?.text.split('\n', 1)[0] ?? '';
        const grab = (re, fallback) => { const m = re.exec(type); return m ? Number(m[1]) : fallback; };
        const family = /\bfont\s+"([^"]+)"/.exec(type)?.[1] ?? null;
        const size = grab(/\bsize\s+([\d.]+)/, 13);
        const leading = grab(/\bleading\s+([\d.]+)/, 0.65);
        const scale = grab(/\bfontscale\s+([\d.]+)/, 1);
        const fontLeading = grab(/\bleadingem\s+([\d.]+)/, leading);
        const body = ${JSON.stringify(corpus)} + '\n\n';
        let source = '#set page(width: 420pt, height: 680pt, margin: 8pt)\n#set text(size: ' + size + 'pt)\n#set par(leading: ' + leading + 'em)\n';
        if (family) source += '#set text(font: "' + family + '", size: ' + (size * scale).toFixed(3) + 'pt)\n#set par(leading: ' + fontLeading.toFixed(3) + 'em)\n';
        source += body.repeat(8);
        const pagesJson = await __lit.typesetClient.typesetPages(source).catch((e) => JSON.stringify({ error: String(e?.message ?? e) }));
        const fixed = JSON.parse(pagesJson);
        const expectedPx = family ? size * scale : size;
        return {
            label,
            family,
            editorH,
            bakeH: bake?.h ?? 0,
            bakeError: __lit.proseErr?.[id] ?? null,
            fixedPages: fixed.pages?.length ?? 0,
            fixedError: fixed.error ?? null,
            ratio: bake?.h ? editorH / bake.h : 0,
            fontFamily: scrollerCss.fontFamily,
            fontSize: parseFloat(scrollerCss.fontSize),
            expectedPx,
            lineHeight: scrollerCss.lineHeight,
            firstLineH: v.contentDOM.querySelector('.cm-line')?.getBoundingClientRect().height ?? 0,
            domFont: family ? document.fonts.check('13px "' + family + '"', 'x') : true,
            horizontalClip: v.scrollDOM.scrollWidth > v.scrollDOM.clientWidth + 1,
            clientW: v.scrollDOM.clientWidth,
            scrollW: v.scrollDOM.scrollWidth,
        };
    })()`;
    return await ev(expr);
}

try {
    console.log('  … booting app');
    await d.boot(BASE);
    await d.openPage('zz-fontcoherence');
    const id = await ev(`(() => {
        const id = __lit.doc.addCard(120, 900, 420, 'prose', ${JSON.stringify(corpus)});
        __lit.doc.dirty();
        __lit.syncCards();
        __lit.kick();
        return id;
    })()`);
    console.log('  … waiting for reference bake');
    await d.waitFor(`!!__lit.proseBmp["${id}"]?.svg`, { label: 'reference bake', timeout: 60000 });
    const rows = [await measureAt(id, 'libertinus-reference')];
    await ev(`window.__cohPrev = __lit.proseBmp["${id}"].svg; true`);

    for (const font of ['inter', 'jetbrains-mono', 'barlow-condensed', 'michroma']) {
        console.log(`  … applying ${font}`);
        const applied = await ev(`(async () => {
            const m = await __lit.mod('fontcatalog');
            const r = await m.applyCuratedFont(${JSON.stringify('FONT')});
            return { family: r.entry.family, scale: r.normalization.scale, leadingEm: r.normalization.leadingEm };
        })()`.replace('FONT', font));
        check(`${font} applies with finite normalization`, Number.isFinite(applied?.scale) && Number.isFinite(applied?.leadingEm), JSON.stringify(applied));
        await d.waitFor(`(() => { const b = __lit.proseBmp["${id}"]; return !!(b?.svg && b.svg !== window.__cohPrev); })()`, { label: `${font} rebake`, timeout: 60000 });
        rows.push(await measureAt(id, font));
        await ev(`window.__cohPrev = __lit.proseBmp["${id}"].svg; true`);
    }

    console.log('  font                         bakeH  editorH ratio pages sizePx linePx firstH dom clip');
    for (const r of rows) {
        console.log(
            `  ${String(r.label).padEnd(28)} ${String(r.bakeH?.toFixed?.(1)).padStart(6)} ${String(r.editorH?.toFixed?.(1)).padStart(8)} ${String(r.ratio?.toFixed?.(3)).padStart(6)} ${String(r.fixedPages).padStart(5)} ${String(r.fontSize?.toFixed?.(2)).padStart(6)} ${r.lineHeight} ${r.firstLineH?.toFixed?.(1)} ${r.domFont ? 'yes' : 'NO '} ${r.horizontalClip ? 'YES' : 'no'}`,
        );
    }
    const valid = rows.filter((r) => r.bakeH > 0 && r.editorH > 0);
    const spread = (xs) => (Math.max(...xs) - Math.min(...xs)) / (xs.reduce((a, b) => a + b, 0) / xs.length);
    const bakeSpread = spread(valid.map((r) => r.bakeH));
    const editorSpread = spread(valid.map((r) => r.editorH));
    const ratioSpread = spread(valid.map((r) => r.ratio));
    const pageSpread = Math.max(...valid.map((r) => r.fixedPages)) - Math.min(...valid.map((r) => r.fixedPages));
    console.log(`  spread bake=${(bakeSpread * 100).toFixed(1)}% editor=${(editorSpread * 100).toFixed(1)}% ratio=${(ratioSpread * 100).toFixed(1)}% fixed-pages=${pageSpread}`);

    check('every face baked and measured in editor', valid.length === rows.length && rows.length === 5, JSON.stringify(rows.map((r) => [r.label, r.error, r.bakeError])));
    check('fixed-page projections compiled without errors', rows.every((r) => !r.fixedError && r.fixedPages > 0), JSON.stringify(rows.map((r) => [r.label, r.fixedError, r.fixedPages])));
    check('catalog faces are registered in the browser DOM', rows.slice(1).every((r) => r.domFont), JSON.stringify(rows.map((r) => [r.label, r.family, r.domFont])));
    check('editor uses the directive family', rows.slice(1).every((r) => r.fontFamily.includes(r.family)), JSON.stringify(rows.map((r) => [r.label, r.family, r.fontFamily])));
    check('editor font size follows normalization scale', rows.every((r) => Math.abs(r.fontSize - r.expectedPx) < 0.08), JSON.stringify(rows.map((r) => [r.label, r.fontSize, r.expectedPx])));
    check('editor text wraps instead of clipping horizontally', rows.every((r) => !r.horizontalClip), JSON.stringify(rows.map((r) => [r.label, r.clientW, r.scrollW])));
    check('bake height drift is bounded across metric-diverse faces', bakeSpread < 0.25, `${(bakeSpread * 100).toFixed(1)}%`);
    check('editor/bake height relationship is coherent', ratioSpread < 0.2, `${(ratioSpread * 100).toFixed(1)}%`);
    check('fixed-page count stays within one page across faces', pageSpread <= 1, String(pageSpread));
} catch (e) {
    check('run', false, String(e?.stack ?? e));
} finally {
    await d.close();
    closeVite();
}

console.log(ok ? 'font coherence: all ok' : 'font coherence: FAILED');
process.exit(ok ? 0 : 1);
