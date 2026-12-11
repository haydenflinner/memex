// Curated fonts in the real browser: fetch/hash/cache a catalog face,
// extract metrics through the rebuilt typeset wasm, write the page-owned
// normalized ¶type directive, rebake prose, then reload with upstream font
// hosts blocked and prove the content-addressed cache re-injects the face.
//
//   ../../tools/build-lock node e2e/fontcatalog_try.js
//
// This is deliberately a browser proof, not a pure-formula test. It does
// not claim live canvas text or every print projection is normalized.
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const d = await Driver.launch();
const ev = (expr) => d.eval(expr, true);

try {
    console.log('  … booting app');
    await d.boot(BASE);
    await d.openPage('zz-fontcatalog');
    console.log('  … page open');

    const id = await ev(`(() => {
        const id = __lit.doc.addCard(120, 900, 420, 'prose', '= Font catalog probe\\n\\nOrdinary prose, 1,234.50 mm and a little inline code, gives the metric normalization something ordinary to lay out.');
        __lit.doc.dirty();
        __lit.syncCards();
        __lit.kick();
        return id;
    })()`);
    console.log('  … waiting for baseline prose bake');
    await d.waitFor(`!!__lit.proseBmp["${id}"]?.svg`, { label: 'baseline prose bake', timeout: 60000 });
    console.log('  … applying JetBrains Mono through the catalog');
    await ev(`window.__fontBefore = __lit.proseBmp["${id}"].svg; true`);

    const applied = await ev(`(async () => {
        const m = await __lit.mod('fontcatalog');
        const r = await m.applyCuratedFont('jetbrains-mono');
        return {
            family: r.entry.family,
            scale: r.normalization.scale,
            leadingEm: r.normalization.leadingEm,
            vertical: r.normalization.verticalFactor,
            horizontal: r.normalization.horizontalFactor,
            metricsFamily: r.metrics.family,
        };
    })()`);
    check('catalog font fetched, sha256-verified, measured and injected', applied?.family === 'JetBrains Mono' && applied.metricsFamily === 'JetBrains Mono', JSON.stringify(applied));
    check('normalization factors are finite and non-identity for mono', Number.isFinite(applied?.scale) && Number.isFinite(applied?.leadingEm) && Math.abs(applied.scale - 1) > 0.01, JSON.stringify(applied));

    await d.waitFor(`__lit.cards.some((c) => c.text.startsWith('¶type') && c.text.includes('font "JetBrains Mono"') && c.text.includes('fontscale'))`, { label: 'page-owned type directive written', timeout: 15000 });
    const directive = await ev(`__lit.cards.find((c) => c.text.startsWith('¶type'))?.text ?? ''`);
    check('directive carries normalized size scale and leading', /fontscale\s+[\d.]+/.test(directive) && /leadingem\s+[\d.]+/.test(directive), directive.split('\n')[0]);

    const prelude = await ev(`(async () => (await __lit.mod('typeprelude')).typePrelude(__lit.cards))()`);
    const setRule = /#set text\(font: "JetBrains Mono", size: ([\d.]+)pt\)/.exec(prelude);
    const leadRules = [...prelude.matchAll(/#set par\(leading: ([\d.]+)em\)/g)];
    const leadRule = leadRules.at(-1);
    check('type prelude emits machine font exactly once at normalized size', !!setRule && Math.abs(Number(setRule[1]) - 13 * applied.scale) < 0.02, `${setRule?.[0]} prelude=${prelude.slice(-300)}`);
    check('type prelude emits corrected leading after the base leading rule', leadRules.length >= 2 && !!leadRule && Math.abs(Number(leadRule[1]) - applied.leadingEm) < 0.02, `${leadRule?.[0]} count=${leadRules.length} prelude=${prelude.slice(-300)}`);

    await d.waitFor(`(() => { const b = __lit.proseBmp["${id}"]; return !!(b?.svg && b.svg !== window.__fontBefore); })()`, { label: 'prose rebaked under curated directive', timeout: 60000 });
    const rebaked = await ev(`(() => { const b = __lit.proseBmp["${id}"]; return { svg: !!b?.svg, error: b?.error ?? null }; })()`);
    check('rebased prose bake completed without a typeset error', rebaked.svg && !rebaked.error, JSON.stringify(rebaked));

    console.log('  … directive applied; waiting for saves before offline-cache reload');
    await d.waitForIdle();
    // Reload with every upstream font host blocked. The first selection had
    // to use the network; this pass must use IndexedDB bytes keyed by sha256.
    await d.send('Network.enable');
    await d.send('Network.setBlockedURLs', { urls: ['*raw.githubusercontent.com*', '*github.com*'] });
    console.log('  … booting app');
    await d.boot(BASE);
    await d.openPage('zz-fontcatalog');
    console.log('  … page open');
    await d.waitFor(`!!__lit.proseBmp["${id}"]?.svg`, { label: 'reload prose bake', timeout: 60000 });
    const reloaded = await ev(`(async () => {
        const m = await __lit.mod('fontcatalog');
        return { loaded: m.isCuratedFontLoaded('JetBrains Mono'), directive: m.curatedTypeFamily(__lit.cards) };
    })()`);
    check('reload offline-cache path reinjected the directive font', reloaded.loaded === true && reloaded.directive === 'JetBrains Mono', JSON.stringify(reloaded));
} catch (e) {
    check('run', false, String(e?.stack ?? e));
} finally {
    await d.close();
    closeVite();
}

console.log(ok ? 'font catalog: all ok' : 'font catalog: FAILED');
process.exit(ok ? 0 : 1);
