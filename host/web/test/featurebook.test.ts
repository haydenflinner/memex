// node test/featurebook.test.ts. The repository feature inventory as a
// Nina book: every plain-slug `.memex` file is a chapter (zero `^\d+-`
// numeric prefixes), `features/index` comes first with auto-derived section
// links, repository file links become in-book page links or GitHub links,
// examples remain non-executable, and the bundle exposes the book at its
// guide-shelf index.
import { readdirSync } from 'node:fs';
import { SHELVES } from '../src/shelves.ts';
import { recorder, server } from './bundleharness.ts';

let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? '✅' : '❌'} ${name}${ok || !detail ? '' : `. ${detail}`}`);
    if (!ok) failed++;
};

try {
    const features = await server.ssrLoadModule('/src/features.ts');
    const allMemexFiles = readdirSync(new URL('../../../docs/features', import.meta.url))
        .filter((f) => f.endsWith('.memex'))
        .sort();
    const numberedFiles = allMemexFiles.filter((f) => /^\d+-/.test(f));
    const invalidSlugs = allMemexFiles.filter((f) => !/^[a-z0-9-]+\.memex$/.test(f));
    check(
        'feature book: zero docs/features/*.memex files start with digits (\\d+-)',
        numberedFiles.length === 0,
        numberedFiles.slice(0, 5).join(', '),
    );
    check(
        'feature book: every docs/features/*.memex filename is a plain slug',
        invalidSlugs.length === 0,
        invalidSlugs.slice(0, 5).join(', '),
    );

    const stems = allMemexFiles.map((f) => f.replace(/\.memex$/, ''));
    const expectedOrder = [
        ...(stems.includes('index') ? ['index'] : []),
        ...stems.filter((s) => s !== 'index').sort(),
    ];
    const chapters = features.FEATURES as {
        name: string;
        title: string;
        cards: { kind: string; text: string }[];
    }[];
    check('feature book: every inventory file is a chapter', chapters.length === expectedOrder.length, String(chapters.length));
    check('feature book: full inventory stems are unique', new Set(stems).size === stems.length);
    check(
        'feature book: index is first and remaining chapters sort deterministically by stem',
        chapters[0]?.name === 'index' &&
            chapters.map((c) => c.name).join('\n') === expectedOrder.join('\n') &&
            chapters.some((c) => c.name === 'write-it-twice'),
        `${chapters[0]?.name} … ${chapters.at(-1)?.name}`,
    );
    check(
        'feature book: chapter titles drop legacy numeric prefixes',
        chapters[0]?.title === 'What this thing does' && chapters.every((c) => !/^\d+\s+·\s+/.test(c.title)),
        chapters[0]?.title,
    );
    check(
        'feature book: examples do not become executable code cards',
        chapters.flatMap((c) => c.cards).every((c) => c.kind !== 'code'),
    );
    const language = chapters.find((c) => c.name === 'the-language');
    check(
        'feature book: ```text examples stay verbatim non-executable cards',
        language?.cards.some((c) => c.kind === 'text' && c.text.includes('let pv = 25kW;')) === true &&
            !language.cards.some((c) => c.kind === 'prose' && c.text.includes('let pv = 25kW;')),
        language?.cards.map((c) => c.kind).join(','),
    );
    const index = chapters[0]?.cards.find((c) => c.kind === 'prose')?.text ?? '';
    const pageLinks = [...index.matchAll(/\[\[features\/([a-z0-9-]+)\|/g)].map((m) => m[1]);
    check(
        'feature book: auto-derived index links walk all chapters',
        pageLinks.length === chapters.length - 1 &&
            pageLinks.join('\n') === chapters.slice(1).map((c) => c.name).join('\n'),
        String(pageLinks.length),
    );
    check('feature book: index carries the source map as data', chapters[0]?.cards.some((c) => c.kind === 'data' && c.text.startsWith('source_map')) === true);
    check(
        'feature book: repository links open their canonical source',
        index.includes('#link("https://github.com/haydenflinner/dsa/blob/master/docs/tour.memex")[the tour]') &&
            index.includes('#link("https://github.com/haydenflinner/dsa/blob/master/host/deploy/README.memex")[deployment guide]'),
    );
    check(
        'feature book: inventory links do not keep relative file targets in-app',
        !/#link\("(?:\.\.\/|[a-z0-9-]+\.memex")/.test(chapters.map((c) => c.cards.map((x) => x.text).join('\n')).join('\n')),
    );

    const bundle = await server.ssrLoadModule('/src/bundle.ts');
    const specs = bundle.bundleSpecs() as { name: string; title?: string }[];
    const names = new Set(specs.map((s) => s.name));
    check('feature book: the guide shelf has its index', names.has('guide/features'));
    check(
        'feature book: chapter pages resolve in the features namespace',
        names.has('features/index') &&
            names.has('features/write-it-twice') &&
            names.has('features/the-language') &&
            names.has('features/proof-oriented-bitsets-verus-lean-and-nina'),
    );
    const guideMembers = SHELVES.find((s) => s.id === 'guide')?.members ?? [];
    check(
        'feature book: the book sits on the guide shelf before the markdown docs bin',
        guideMembers.indexOf('features') >= 0 && guideMembers.indexOf('features') === guideMembers.indexOf('docs') - 1,
        guideMembers.join(','),
    );

    const targetIdx = chapters.findIndex((c) => c.name === 'proof-oriented-bitsets-verus-lean-and-nina');
    const prevCh = targetIdx > 0 ? chapters[targetIdx - 1] : undefined;
    const nextCh = targetIdx >= 0 && targetIdx + 1 < chapters.length ? chapters[targetIdx + 1] : undefined;
    const spec = bundle.bundleSpecByName('features/proof-oriented-bitsets-verus-lean-and-nina') as
        | { build?: (d: unknown, ctx: { paperW: number }) => Promise<void> | void }
        | undefined;
    const r = recorder();
    await spec?.build?.(r.d, { paperW: 1600 });
    const texts = r.texts.map((t) => t.content);
    const cards = r.cards;
    check('feature book: a chapter claims the guide index', texts.includes('[[guide/features]]'), texts.slice(0, 4).join(','));
    check(
        'feature book: a chapter plants its prose and previous/next navigation',
        prevCh !== undefined &&
            nextCh !== undefined &&
            cards.some((c) => c.kind === 'prose' && c.text.includes('== Proof-oriented bitsets')) &&
            cards.some(
                (c) =>
                    c.kind === 'prose' &&
                    c.text.includes(`← [[features/${prevCh.name}|${prevCh.title}]]`) &&
                    c.text.includes(`[[features/${nextCh.name}|${nextCh.title}]] →`),
            ),
        cards.map((c) => `${c.kind}:${c.text.slice(0, 30)}`).join('; '),
    );

    const cfgmod = await server.ssrLoadModule('/vite.config.ts');
    const cfg = await cfgmod.default({ command: 'build', mode: 'lit' });
    const plugin = cfg.plugins.flat().find((p: { name?: string }) => p.name === 'lit-features') as {
        resolveId: (id: string) => string | null;
        load: (this: { addWatchFile: (f: string) => void }, id: string) => string | null;
    };
    const vid = plugin.resolveId('virtual:lit-features');
    check(
        'feature book: production excludes internal inventory by default',
        vid !== null && plugin.load.call({ addWatchFile: () => {} }, vid) === 'export const chapters = {};',
    );
    process.env.LIT_FEATURE_BOOK = '1';
    const opted = vid !== null ? (plugin.load.call({ addWatchFile: () => {} }, vid) ?? '') : '';
    delete process.env.LIT_FEATURE_BOOK;
    check('feature book: LIT_FEATURE_BOOK=1 opts a build in', opted.includes('"index"') && opted.includes('"write-it-twice"'));
} finally {
    await server.close();
}

console.log(failed ? `\n${failed} failed` : '\nall ok');
process.exit(failed ? 1 : 0);
