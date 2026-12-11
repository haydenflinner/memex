// node test/fontcatalog.test.ts. Curated catalog integrity and the pure
// normalization formula. Font binaries are deliberately not in git.
import { readFileSync } from 'node:fs';
import { curatedTypeFamily, normalizeMetrics } from '../src/fontnorm.ts';
import { rawPageTextTypeRules, typeMeasure } from '../src/typemeasure.ts';

let failed = 0;
const fail = (name: string, detail: string) => {
    failed++;
    console.log(`❌ ${name}\n${detail}`);
};
const ok = (name: string, cond: boolean, detail = '') => {
    if (!cond) fail(name, detail);
};

const catalog = JSON.parse(readFileSync(new URL('../public/fonts/catalog.json', import.meta.url), 'utf8'));
const fonts = catalog.fonts;
ok('catalog has useful breadth', fonts.length >= 12 && fonts.length <= 24, `got ${fonts.length}`);
ok('reference exists', fonts.some((f) => f.id === catalog.referenceFont), catalog.referenceFont);
ok('reference is bundled', fonts.find((f) => f.id === catalog.referenceFont)?.bundled === true, 'the offline default must justify bundling');
ok('ids unique', new Set(fonts.map((f) => f.id)).size === fonts.length, 'duplicate font id');
ok('families unique', new Set(fonts.map((f) => f.family)).size === fonts.length, 'duplicate family');
for (const f of fonts) {
    for (const key of ['family', 'label', 'genre', 'url', 'sha256', 'license', 'licenseUrl', 'upstreamUrl', 'version', 'attribution']) {
        ok(`${f.id} has ${key}`, typeof f[key] === 'string' && f[key].length > 0, JSON.stringify(f));
    }
    ok(`${f.id} sha shape`, /^[0-9a-f]{64}$/.test(f.sha256), f.sha256);
    ok(`${f.id} open license`, /^OFL|^Apache/.test(f.license), f.license);
}
const genres = fonts.map((f) => f.genre).join('\n');
for (const needle of ['neutral sans', 'humanist sans', 'serif', 'slab', 'monospace', 'pixel', 'handwriting', 'narrow', 'wide']) {
    ok(`genre ${needle}`, genres.includes(needle), genres);
}
ok('binaries not bundled', fonts.filter((f) => f.bundled).length === 1, 'only the justified reference face is bundled');
ok('formula documented', catalog.normalization.formula.includes('vertical^0.65'), catalog.normalization.formula);
ok('failure modes documented', catalog.normalization.limits.length >= 3, 'normalization limits missing');

const reference = { xHeightEm: 0.48, avgAdvanceEm: 0.48, textHeightEm: 1.1 };
const same = normalizeMetrics(reference, reference, 0.65);
ok('reference normalization identity scale', Math.abs(same.scale - 1) < 1e-9, JSON.stringify(same));
ok('reference normalization identity leading', Math.abs(same.leadingEm - 0.65) < 1e-9, JSON.stringify(same));

const narrowLarge = { xHeightEm: 0.54, avgAdvanceEm: 0.39, textHeightEm: 1.15 };
const n = normalizeMetrics(reference, narrowLarge, 0.65);
ok('narrow font scales downward but not by nominal width alone', n.scale < 1 && n.scale > 0.75, JSON.stringify(n));
const pitch = n.scale * (narrowLarge.textHeightEm + n.unclampedLeadingEm);
ok('leading targets reference pitch', Math.abs(pitch - n.referencePitchEm) < 1e-9, `${pitch} vs ${n.referencePitchEm}`);

const pixel = { xHeightEm: 0.72, avgAdvanceEm: 0.9, textHeightEm: 1.4 };
const p = normalizeMetrics(reference, pixel, 0.65);
ok('stress face is clamped', p.scale >= 0.55, JSON.stringify(p));
ok('leading is clamped positive', p.leadingEm >= 0.05, JSON.stringify(p));

const family = curatedTypeFamily([{ text: '¶type size 13 leading 0.65 margin 8 font "IBM Plex Sans" fontscale 0.95 leadingem 0.62\n\nbody' }]);
ok('type directive family parses', family === 'IBM Plex Sans', String(family));
ok('no type directive family', curatedTypeFamily([{ text: 'plain card' }]) === null, 'plain cards do not request fonts');
ok('unmarked type card does not request catalog font', curatedTypeFamily([{ text: '¶type size 13 leading 0.65\n#set text(font: "Inter")' }]) === null, 'hand-written Typst font settings are outside the catalog contract');

const measured = typeMeasure([{ text: '¶type size 15 leading 0.8 margin 12 font "JetBrains Mono" fontscale 0.9 leadingem 1.04\n\nbody' }]);
ok('type measure parses owned page authority', measured.owned && measured.size === 15 && measured.leading === 0.8 && measured.margin === 12, JSON.stringify(measured));
ok('type measure projects normalized editor font size', Math.abs(measured.editorFontPx - 13.5) < 1e-9, JSON.stringify(measured));
ok('type measure keeps machine leading out of editor line height', Math.abs(measured.editorLineHeight - 1.6) < 1e-9, JSON.stringify(measured));
ok('type measure exposes catalog family in editor css stack', measured.editorFontStack.startsWith("'JetBrains Mono'"), measured.editorFontStack);
const unmarked = typeMeasure([{ text: '¶type size 15 leading 0.8 margin 12\n#set text(font: "Inter")' }]);
ok('unmarked hand-written font does not scale editor body', unmarked.font === null && unmarked.editorFontPx === 15, JSON.stringify(unmarked));
const escaped = typeMeasure([{ text: '¶type font "A\\\\B" fontscale 1.2' }]);
ok('type measure unescapes machine directive family quoting', escaped.font === 'A\\B', JSON.stringify(escaped));
const rawRules = rawPageTextTypeRules(measured, 20);
ok('raw page text keeps explicit geometry but applies normalized catalog scale', rawRules.includes('size: 18.000pt'), rawRules);
ok('raw page text uses catalog family and corrected leading', rawRules.includes('font: "JetBrains Mono"') && rawRules.includes('leading: 1.040em'), rawRules);
const plainRaw = rawPageTextTypeRules(typeMeasure([{ text: 'plain' }]), 20);
ok('raw page text without catalog keeps explicit size and ordinary font chain', plainRaw.includes('size: 20.000pt') && !plainRaw.includes('font:'), plainRaw);
// prose.ts re-exports the module ejected from memex/app/prose.lina; read the source.
const proseSource = readFileSync(new URL('../memex/app/prose.lina', import.meta.url), 'utf8');
ok('refreshPageTexts consumes the shared raw-text type rules', proseSource.includes('rawPageTextTypeRules(typem, t.size)'), 'raw page text bypassed typeMeasure');
ok('raw page text bake cache varies with page typography', proseSource.includes('typem.fontScale') && proseSource.includes('typem.fontLeading'), 'changing ¶type would reuse a stale raw text bake');

console.log(failed ? `\n${failed} failed` : 'font catalog tests passed');
process.exit(failed ? 1 : 0);
