// node test/featurebook.test.ts. The repository feature inventory as a
// Nina book: every `.memex` file is a chapter, repository file links become
// in-book page links or GitHub links, examples remain non-executable,
// and the bundle exposes the book at its guide-shelf index.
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
    const inventoryNames = readdirSync(new URL('../../../docs/features', import.meta.url))
        .filter((f) => /^\d{3}-.+\.memex$/.test(f))
        .map((f) => f.replace(/\.memex$/, ''))
        .sort();
    const chapters = features.FEATURES as {
        name: string;
        title: string;
        cards: { kind: string; text: string }[];
    }[];
    check('feature book: every inventory file is a chapter', chapters.length === inventoryNames.length, String(chapters.length));
    // Numeric prefixes are ordering hints and may repeat when independent
    // lanes collide. The full stem is the identity.
    check('feature book: full inventory stems are unique', new Set(inventoryNames).size === inventoryNames.length);
    check(
        'feature book: first and last chapters keep the migration order',
        chapters.map((c) => c.name).join('\n') === inventoryNames.join('\n') && chapters.some((c) => c.name === '132-write-it-twice'),
        `${chapters[0]?.name} … ${chapters.at(-1)?.name}`,
    );
    check(
        'feature book: examples do not become executable code cards',
        chapters.flatMap((c) => c.cards).every((c) => c.kind !== 'code'),
    );
    const language = chapters.find((c) => c.name === '036-the-language');
    check(
        'feature book: ```text examples stay verbatim non-executable cards',
        language?.cards.some((c) => c.kind === 'text' && c.text.includes('let pv = 25kW;')) === true &&
            !language.cards.some((c) => c.kind === 'prose' && c.text.includes('let pv = 25kW;')),
        language?.cards.map((c) => c.kind).join(','),
    );
    const index = chapters[0]?.cards.find((c) => c.kind === 'prose')?.text ?? '';
    const pageLinks = [...index.matchAll(/\[\[features\/(\d{3}-[^\]|]+)\|/g)].map((m) => m[1]);
    check('feature book: index links walk the book', pageLinks.length === chapters.length - 1 && pageLinks[0].startsWith('001-') && pageLinks.at(-1) === chapters.at(-1)?.name, String(pageLinks.length));
    check('feature book: index carries the source map as data', chapters[0]?.cards.some((c) => c.kind === 'data' && c.text.startsWith('source_map')) === true);
    check(
        'feature book: repository links open their canonical source',
        index.includes('#link("https://github.com/haydenflinner/dsa/blob/master/docs/tour.memex")[the tour]') &&
            index.includes('#link("https://github.com/haydenflinner/dsa/blob/master/host/deploy/README.memex")[deployment guide]'),
    );
    check('feature book: inventory links do not keep relative file targets in-app', !/#link\("(?:\.\.\/|\d{3}-)/.test(chapters.map((c) => c.cards.map((x) => x.text).join('\n')).join('\n')));

    const bundle = await server.ssrLoadModule('/src/bundle.ts');
    const specs = bundle.bundleSpecs() as { name: string; title?: string }[];
    const names = new Set(specs.map((s) => s.name));
    check('feature book: the guide shelf has its index', names.has('guide/features'));
    check('feature book: chapter pages live in the features namespace', names.has('features/000-index') && names.has('features/132-write-it-twice'));
    const guideMembers = SHELVES.find((s) => s.id === 'guide')?.members ?? [];
    check(
        'feature book: the book sits on the guide shelf before the markdown docs bin',
        guideMembers.indexOf('features') >= 0 && guideMembers.indexOf('features') === guideMembers.indexOf('docs') - 1,
        guideMembers.join(','),
    );

    const spec = bundle.bundleSpecByName('features/001-proof-oriented-bitsets-verus-lean-and-nina') as
        | { build?: (d: unknown, ctx: { paperW: number }) => Promise<void> | void }
        | undefined;
    const r = recorder();
    await spec?.build?.(r.d, { paperW: 1600 });
    const texts = r.texts.map((t) => t.content);
    const cards = r.cards;
    check('feature book: a chapter claims the guide index', texts.includes('[[guide/features]]'), texts.slice(0, 4).join(','));
    check(
        'feature book: a chapter plants its prose and previous/next navigation',
        cards.some((c) => c.kind === 'prose' && c.text.includes('== Proof-oriented bitsets')) &&
            cards.some(
                (c) =>
                    c.kind === 'prose' &&
                    c.text.includes('← [[features/000-index|0 · What this thing does]]') &&
                    c.text.includes('[[features/002-nina-syntax-a-line-may-lead-with-an-operator|2 · Nina syntax: a line may lead with an operator]] →'),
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
    const opted = plugin.load.call({ addWatchFile: () => {} }, vid) ?? '';
    delete process.env.LIT_FEATURE_BOOK;
    check('feature book: LIT_FEATURE_BOOK=1 opts a build in', opted.includes('000-index') && opted.includes('132-write-it-twice'));
} finally {
    await server.close();
}

console.log(failed ? `\n${failed} failed` : '\nall ok');
process.exit(failed ? 1 : 0);
