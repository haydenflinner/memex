// node test/lessonkit.test.ts. The guide's lesson over the `dcic`
// chapters. Every chapter becomes steps; every code step's mutants go
// through the real checker until one passes the judge (broken compiles
// and fails a check, fixed is green, one fn line differs). The yield
// is printed per chapter and must not collapse. r[verify app.guide.lesson]
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { assembleSource } from '../src/assemble.ts';
import { parseChapter } from '../src/chapter.ts';
import { litResolver, web } from '../scripts/pagesrc.ts';
import { readIntent } from '../src/guidekit.ts';
import {
    candidatesOf,
    chatProse,
    findChapter,
    lessonAsIs,
    lessonExercise,
    lessonSteps,
    pickCandidate,
    sayStep,
    sections,
    type LessonChapter,
} from '../src/lessonkit.ts';

let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok || !detail ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};

// The chapters in the book's order, read the way `dcic.ts` lists them.
const reg = readFileSync(join(web, 'src/dcic.gen.ts'), 'utf8');
const files = new Map<string, string>();
for (const m of reg.matchAll(/import (\w+) from '\.\.\/lessons\/dcic\/([\w-]+)\.memex\?raw'/g)) files.set(m[1], m[2]);
const chapters: LessonChapter[] = [];
for (const m of reg.matchAll(/lit\('([\w-]+)', '([^']+)', (\w+)\)/g)) {
    const file = files.get(m[3]);
    if (!file) throw new Error(`no import for ${m[3]}`);
    chapters.push({ name: m[1], title: m[2], cards: parseChapter(readFileSync(join(web, 'lessons/dcic', file + '.memex'), 'utf8')) });
}
check('every dcic lesson file is registered', readdirSync(join(web, 'lessons/dcic')).filter((f) => f.endsWith('.memex')).length === chapters.length, `${chapters.length}`);

// prose
const p = chatProse('= 3.1 Title\n\n_Adapted from_ #link("u")[_x_] blah.\n\n== Numbers\n\nStart simple: *3 + 5*. See #link("https://x")[the book].\n\n- one\n- two\n\n=== Sub\n\nMore.');
check('chatProse unwraps links, folds lists and subheadings, drops the title line', p === 'Start simple: *3 + 5*. See the book. — one — two *Sub.* More.', p);
const long = chatProse('a sentence. '.repeat(100), 120);
check('chatProse cuts at a sentence', long.endsWith('. …') && long.length <= 125, `${long.length}`);
const secs = sections('= 3.1 Title\n\nintro here.\n\n== One\n\nbody one.\n\n== Two\n\nbody two.', '3.1 title');
check('sections split at == and keep the intro as a continuation', secs.length === 3 && secs[0].title === '3.1 title' && secs[0].cont && secs[1].title === 'One' && !secs[1].cont && secs[2].body === 'body two.', JSON.stringify(secs));

// mutants
const card = 'fn f(a: int, b: int) -> int {\n    let s = "a + b";\n    a + b\n}\ncheck f(2, 3) == 5';
const cands = candidatesOf(card, '// the playground — §0 f — one thing here is wrong. fix it until the checks turn green.');
check('the arith rule flips the operator outside strings', cands[0]?.kind === 'arith' && cands[0].broken.includes('    a - b') && cands[0].broken.includes('"a + b"'), JSON.stringify(cands[0]));
check('a candidate differs from fixed in one line', cands.every((c) => c.broken.split('\n').filter((l, i) => l !== c.fixed.split('\n')[i]).length === 1));
check('hints name the fn and the card line, not the fix', cands.every((c) => c.hint.includes('`f`') && /line \d/.test(c.hint) && !c.hint.includes('a + b')));

// intents
check('intent: "teach me the book" is a lesson', readIntent('teach me the book').kind === 'lesson');
check('intent: "chapter 4" is a lesson', readIntent('chapter 4').kind === 'lesson');
check('intent: "where am i" is where', readIntent('where am i').kind === 'where');
check('intent: "stop the lesson" is stop', readIntent('stop the lesson').kind === 'stop');
check('intent: "skip" is next', readIntent('skip').kind === 'next');
check('intent: a bank topic still wins over the book', readIntent('numbers').kind === 'topic');
check('findChapter: "chapter 4" → 4.1', findChapter('chapter 4', chapters) === chapters.findIndex((c) => c.title.startsWith('4.1')));
check('findChapter: "4.2" → cleaning', chapters[findChapter('4.2', chapters)].name === 'dcic-cleaning');
check('findChapter: "teach me tables" → 4.1', chapters[findChapter('teach me tables', chapters)].name === 'dcic-tables');
check('findChapter: nothing named → -1', findChapter('the book', chapters) === -1);

const plans = chapters.map((ch) => {
    const steps = lessonSteps(ch);
    check(`${ch.name}: has steps`, steps.length > 0 && steps.every((s) => s.say || s.card));
    return { ch, steps };
});
if (process.argv.includes('--content-only')) {
    console.log(failed ? `${failed} failed` : 'all ok');
    process.exit(failed ? 1 : 0);
}

const { default: init, PageHandle } = await import('../../wasm/pkg/literate_wasm.js');
await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });
const resolver = litResolver([join(web, 'games')]);
const run = (text: string) => {
    const { src, missing } = assembleSource([], text, resolver);
    if (missing.length) return { compileError: `missing includes: ${missing.join(', ')}`, results: [] };
    return JSON.parse(new PageHandle().runChecksSource(src));
};

// every chapter through the judge
let totalSteps = 0, totalCode = 0, totalPassed = 0, totalShown = 0;
const rows: string[] = [];
for (const { ch, steps } of plans) {
    const code = steps.filter((s) => s.card);
    let passed = 0;
    const kinds: Record<string, number> = {};
    let shown = 0;
    for (const s of code) {
        const { k, asIs } = await pickCandidate(ch, s, run);
        if (k >= 0) {
            passed++;
            const ex = lessonExercise(ch, s, k);
            kinds[s.candidates[k].kind] = (kinds[s.candidates[k].kind] ?? 0) + 1;
            check(`${ch.name} step ${s.i}: the step line reads`, sayStep(ch, s, ex, false).includes('one line of the fn is wrong'));
        } else if (asIs) shown++;
        else console.log(`     ${ch.name} step ${s.i}: neither breaks nor compiles alone — ${run(lessonAsIs(ch, s).fixed).compileError?.split('\n')[0]}`);
    }
    rows.push(`${ch.name.padEnd(20)} steps ${String(steps.length).padStart(2)}  code ${String(code.length).padStart(2)}  exercises ${String(passed).padStart(2)}  as-is ${String(shown).padStart(2)}  ${Object.entries(kinds).map(([k, n]) => `${k}:${n}`).join(' ')}`);
    totalSteps += steps.length;
    totalCode += code.length;
    totalPassed += passed;
    totalShown += shown;
}
console.log(rows.join('\n'));
console.log(`total: ${totalSteps} steps, ${totalCode} code steps, ${totalPassed} judged exercises`);
check('the book yields exercises', totalPassed >= 80, `${totalPassed}`);
check('nearly every code step can be planted', totalShown + totalPassed >= totalCode * 0.95, `${totalShown + totalPassed}/${totalCode}`);

console.log(failed ? `${failed} failed` : 'all ok');
process.exit(failed ? 1 : 0);
