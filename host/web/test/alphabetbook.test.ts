// node test/alphabetbook.test.ts. The engineering alphabet as a shipped
// Nina book: twenty-six letter chapters, a shelf entry, part resolution for
// its shared kit, and a representative live chapter built through the real
// bundle machinery.
import { SHELVES } from '../src/shelves.ts';
import { recorder, server } from './bundleharness.ts';

let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? '✅' : '❌'} ${name}${ok || !detail ? '' : `. ${detail}`}`);
    if (!ok) failed++;
};

try {
    const alpha = await server.ssrLoadModule('/src/alphabet.ts');
    const chapters = alpha.ALPHABET as { name: string; cards: unknown[] }[];
    const names = chapters.map((c) => c.name);
    check('alphabet book: exactly twenty-six letter chapters', chapters.length === 26, String(chapters.length));
    check(
        'alphabet book: letters walk A through Z in order',
        names.map((n) => n[0]).join('') === 'abcdefghijklmnopqrstuvwxyz',
        names.map((n) => n[0]).join(''),
    );
    check('alphabet book: Z is honestly chosen as zener diode', names.at(-1) === 'z-zener-diode', names.at(-1));

    const bundle = await server.ssrLoadModule('/src/bundle.ts');
    const specs = bundle.bundleSpecs() as { name: string }[];
    const specNames = new Set(specs.map((s) => s.name));
    check('alphabet book: book index is bundled', specNames.has('make/alphabet'));
    check(
        'alphabet book: representative letter pages are bundled',
        specNames.has('alphabet/a-amplifier') && specNames.has('alphabet/t-tolerance') && specNames.has('alphabet/z-zener-diode'),
    );
    check('alphabet book: shared kit is a part page', specNames.has('parts/alphabet-kit'));

    const make = SHELVES.find((s) => s.id === 'make');
    check('alphabet book: the make shelf carries the book', make?.members.includes('alphabet') === true, make?.members.join(','));

    const spec = bundle.bundleSpecByName('alphabet/s-spring') as
        | { build?: (d: unknown, ctx: { paperW: number }) => Promise<void> | void }
        | undefined;
    const r = recorder();
    await spec?.build?.(r.d, { paperW: 1400 });
    const cards = r.cards;
    check(
        'alphabet book: spring chapter plants prose, code and backlink',
        cards.some((c) => c.kind === 'prose' && c.text.includes('A spring is not a symbol')) &&
            cards.some((c) => c.kind === 'prose' && c.text.includes('#fig("scale")')) &&
            cards.some((c) => c.kind === 'code' && JSON.stringify(c).includes('SpringScale')) &&
            r.texts.some((t) => t.content.includes('make/alphabet') || t.content.includes('[[alphabet')),
        cards.map((c) => c.kind).join(','),
    );
    check(
        'alphabet book: spring chapter carries livecheck metadata',
        Array.from(r.meta?.entries?.() ?? []).some(([k, v]) => k.includes('livechecks') || String(v).includes('check')),
    );
} finally {
    await server.close();
}

console.log(failed ? `\n${failed} failed` : '\nall ok');
process.exit(failed ? 1 : 0);
