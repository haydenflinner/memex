// node test/corpusguide.test.ts. Corpus inspection is both a host tool
// and shipped Nina evidence: the generated inspector parses, the curated
// money entry stays executable, the devlog is present, and the bundle
// exposes the parts pages agents are told to use.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { recorder, server, web } from './bundleharness.ts';

let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? '✅' : '❌'} ${name}${ok || !detail ? '' : `. ${detail}`}`);
    if (!ok) failed++;
};

try {
    const mod = await server.ssrLoadModule('/src/corpuspages.ts');
    const chapters = mod.CORPUS_PAGES as { name: string; title: string; cards: { kind: string; text: string }[] }[];
    check('corpus pages: inspector, money primer and devlog parse', chapters.length === 3, chapters.map((c) => c.name).join(','));
    const inspector = chapters.find((c) => c.name === 'corpus-inspector');
    const inspectorText = inspector?.cards.map((c) => c.text).join('\n') ?? '';
    check(
        'corpus pages: inspector carries the index as data',
        ['corpus_pages', 'corpus_functions', 'corpus_types', 'corpus_links'].every((x) => inspectorText.includes(x)),
    );
    check(
        'corpus pages: inspector has live Nina query examples',
        inspector?.cards.some((c) => c.kind === 'code' && c.text.includes('corpus_functions') && c.text.includes('query {')) === true,
    );
    check(
        'corpus pages: inspector carries the explored/frontier visual contract',
        inspectorText.includes('state_graph_frontier_contract') && inspectorText.includes('empty yoke') && inspectorText.includes('translucent grey'),
    );
    const money = chapters.find((c) => c.name === 'corpus-money-fx-risk');
    const moneyText = money?.cards.map((c) => c.text).join('\n') ?? '';
    check(
        'corpus pages: money primer keeps checked FX code and model limits',
        moneyText.includes('fn usd_to_eur') && moneyText.includes('check receivable_usd') && moneyText.includes('linear unhedged exposure only'),
    );
    const devlog = chapters.find((c) => c.name === 'devlog-corpus-2026-12-06');
    const devlogText = devlog?.cards.map((c) => c.text).join('\n') ?? '';
    check(
        'corpus pages: devlog carries benchmark and decision evidence',
        devlogText.includes('benchmark_rows') && devlogText.includes('Fine-tuning decision card') && devlogText.includes('Lazy state graphs') && devlogText.includes('frontier face'),
    );

    const bundle = await server.ssrLoadModule('/src/bundle.ts');
    const specs = bundle.bundleSpecs() as { name: string; build?: (d: unknown, ctx: { paperW: number }) => Promise<void> | void }[];
    const names = new Set(specs.map((s) => s.name));
    check(
        'corpus pages: bundle ships every page in parts',
        ['parts/corpus-inspector', 'parts/corpus-money-fx-risk', 'parts/devlog-corpus-2026-12-06'].every((x) => names.has(x)),
    );
    const spec = specs.find((s) => s.name === 'parts/corpus-money-fx-risk');
    const r = recorder();
    await spec?.build?.(r.d, { paperW: 1600 });
    check(
        'corpus pages: money page forges as an ordinary document',
        r.cards.some((c) => c.kind === 'code' && c.text.includes('fn receivable_usd')) && r.cards.some((c) => c.kind === 'data' && c.text.includes('corpus_entry')),
        r.cards.map((c) => c.kind).join(','),
    );

    const skill = readFileSync(join(web, '../../.devin/skills/nina-harness/SKILL.md'), 'utf8');
    const agents = readFileSync(join(web, '../../AGENTS.md'), 'utf8');
    check(
        'corpus pages: agent instructions name the real query and graph limits',
        skill.includes('--involving Img') && skill.includes('Do not call it openCypher') && agents.includes('node scripts/corpus-query.mjs --involving TypeName'),
    );
} finally {
    await server.close();
}

console.log(failed ? `\n${failed} failed` : '\nall ok');
process.exit(failed ? 1 : 0);
