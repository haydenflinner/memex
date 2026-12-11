// node test/harnessguide.test.ts. The Nina harness guide is both a
// shipped book and the installable skill's source of truth: every
// chapter parses, the capability data uses its controlled status words,
// the book lands on the guide shelf, and the skill points at the same
// pages without overstating the operator seam.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { SHELVES } from '../src/shelves.ts';
import { recorder, server, web } from './bundleharness.ts';

let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? '✅' : '❌'} ${name}${ok || !detail ? '' : `. ${detail}`}`);
    if (!ok) failed++;
};

const STATUS = new Set(['shipped', 'partial', 'seam', 'absent']);

try {
    const harness = await server.ssrLoadModule('/src/harnessbook.ts');
    const chapters = harness.HARNESS_CHAPTERS as {
        name: string;
        title: string;
        cards: { kind: string; text: string }[];
    }[];
    check('harness guide: six chapters parse', chapters.length === 6, String(chapters.length));
    check(
        'harness guide: chapter names stay explicit',
        chapters.every((c) => c.name.startsWith('nina-harness-')),
        chapters.map((c) => c.name).join(','),
    );
    check(
        'harness guide: every chapter carries prose',
        chapters.every((c) => c.cards.some((card) => card.kind === 'prose')),
    );
    const dataText = chapters.flatMap((c) => c.cards.filter((card) => card.kind === 'data').map((card) => card.text)).join('\n');
    check('harness guide: capability matrix is data', dataText.includes('harness_capabilities'));
    check('harness guide: agent surface matrix is data', dataText.includes('agent_surface_matrix'));
    check('harness guide: operator state chart is data', dataText.includes('operator_state_chart'));
    const statuses = [...dataText.matchAll(/\b(shipped|partial|seam|absent)\b/g)].map((m) => m[1]);
    check('harness guide: controlled status words appear', statuses.length >= 12 && statuses.every((s) => STATUS.has(s)), String(statuses.length));

    const operator = chapters.find((c) => c.name === 'nina-harness-operator-dial-zero');
    const operatorText = operator?.cards.map((c) => c.text).join('\n') ?? '';
    check(
        'harness guide: operator card documents the full dial-0 cycle',
        operatorText.includes('anyone else dials 0') && operatorText.includes('owner dials 0') && operatorText.includes('agent dials 0'),
    );
    check(
        'harness guide: operator card keeps quantitative deferral and modeling scope',
        operatorText.includes('operator_deferral_contract') && operatorText.includes('sequence-diagram card') && operatorText.includes('state-chart card'),
    );
    check(
        'harness guide: operator card does not claim implementation',
        operatorText.includes('No quantitative scheduler is implemented here') && operatorText.includes('No first-class sequence-diagram or state-chart card is implemented here'),
    );

    const bundle = await server.ssrLoadModule('/src/bundle.ts');
    const specs = bundle.bundleSpecs() as { name: string; title?: string; build?: (d: unknown, ctx: { paperW: number }) => Promise<void> | void }[];
    const names = new Set(specs.map((s) => s.name));
    check('harness guide: guide shelf index ships', names.has('guide/nina-harness'));
    check(
        'harness guide: every chapter page ships in the harness namespace',
        chapters.every((c) => names.has(`harness/${c.name}`)),
    );
    const guideMembers = SHELVES.find((s) => s.id === 'guide')?.members ?? [];
    check(
        'harness guide: the book sits before the Nina book on the guide shelf',
        guideMembers.indexOf('nina-harness') >= 0 && guideMembers.indexOf('nina-harness') === guideMembers.indexOf('nina-book') - 1,
        guideMembers.join(','),
    );

    const spec = bundle.bundleSpecByName('harness/nina-harness-workspace');
    const r = recorder();
    await spec?.build?.(r.d, { paperW: 1600 });
    check(
        'harness guide: a chapter claims its index and plants its example',
        r.texts.some((t) => t.content === '[[guide/nina-harness]]') && r.cards.some((c) => c.kind === 'data' && c.text.startsWith('agent_run_log')),
        r.texts.slice(0, 4).map((t) => t.content).join(','),
    );

    const skill = readFileSync(join(web, '../../.devin/skills/nina-harness/SKILL.md'), 'utf8');
    check('harness guide: skill package names the book', skill.includes('guide/nina-harness'));
    check(
        'harness guide: skill package points at every chapter',
        chapters.every((c) => skill.includes(`harness/${c.name}`)),
    );
    check(
        'harness guide: skill package keeps the honest gaps',
        skill.includes('Sequence-diagram and state-chart cards are named scope') && skill.includes('operator channel is a design seam'),
    );
} finally {
    await server.close();
}

console.log(failed ? `\n${failed} failed` : '\nall ok');
process.exit(failed ? 1 : 0);
