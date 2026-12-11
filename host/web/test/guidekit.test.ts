// node test/guidekit.test.ts. The playground guide's bank and reader.
// Every exercise goes through the real checker: the broken card must
// compile and fail its checks (a red check, not a red compile), the
// fixed card must pass, and the viz card must compile beside either,
// a picture that breaks the page while the fn is wrong would hide the
// lesson behind a compile error. r[verify app.guide.bank]
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { assembleSource } from '../src/assemble.ts';
import { litResolver, web } from '../scripts/pagesrc.ts';
import {
    BANK,
    GREETING,
    SHAPES,
    authorTopic,
    authoredToExercise,
    book,
    drawingStrokes,
    exerciseById,
    exerciseOf,
    forgetBook,
    isGuidePage,
    judgeAuthored,
    learn,
    loadBook,
    nearestExercise,
    nextExercise,
    parseAuthored,
    pickHelp,
    readIntent,
    renderAuthored,
    serializeBook,
    strokeBounds,
    vizOf,
} from '../src/guidekit.ts';

await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });
let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok || !detail ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};

interface Rep {
    compileError: string | null;
    results: { ok: boolean; name: string; message: string }[];
}
const resolver = litResolver([join(web, 'games')]);
const run = (text: string): Rep => {
    const { src, missing } = assembleSource([], text, resolver);
    if (missing.length) throw new Error(`missing includes: ${missing.join(', ')}`);
    return JSON.parse(new PageHandle().runChecksSource(src));
};
const allGreen = (r: Rep) => !r.compileError && r.results.length > 0 && r.results.every((x) => x.ok);
const first = (r: Rep) => r.compileError?.split('\n')[0] ?? r.results.map((x) => `${x.ok ? '✓' : '✗'} ${x.name}`).join(' | ');

for (const ex of BANK) {
    const broken = run(ex.broken + '\n' + ex.viz);
    check(`${ex.id}: broken card compiles`, !broken.compileError, first(broken));
    check(`${ex.id}: broken card fails a check`, !broken.compileError && broken.results.some((x) => !x.ok), first(broken));
    const fixed = run(ex.fixed + '\n' + ex.viz);
    check(`${ex.id}: fixed card is all green`, allGreen(fixed), first(fixed));
    check(`${ex.id}: one line differs`, ex.broken.split('\n').filter((l, i) => l !== ex.fixed.split('\n')[i]).length === 1);
    check(`${ex.id}: cards are found by their first line`, exerciseOf(ex.broken) === ex && exerciseOf(ex.fixed) === ex && vizOf(ex.viz) === ex);
    check(`${ex.id}: the picture paints to the right of the cards`, /1[2-4]\d\d\.0px/.test(ex.viz + ex.broken));
}

// ── the reader ───────────────────────────────────────────────────────
const kind = (s: string) => readIntent(s).kind;
const topic = (s: string) => {
    const i = readIntent(s);
    return i.kind === 'topic' ? i.ex.id : i.kind;
};
check('topic: "a game"', topic('a game') === 'game');
check('topic: "I want to make music!"', topic('I want to make music!') === 'music');
check('topic: "something with words and strings"', topic('something with words and strings') === 'words');
check('topic: "numbers"', topic('numbers') === 'numbers');
check('topic: "charts and averages"', topic('charts and averages') === 'data');
check('topic: "lists"', topic('lists') === 'lists');
check('topic: "drawing"', topic('drawing') === 'drawing');
check('draw beats the drawing topic', (() => { const i = readIntent('draw me a star'); return i.kind === 'draw' && i.shape === 'star'; })());
check('draw: "draw a cat"', (() => { const i = readIntent('draw a cat'); return i.kind === 'draw' && i.shape === 'cat'; })());
check('draw of an unknown shape is the drawing topic', topic('draw a spaceship') === 'drawing');
check('look: "what did I draw?"', kind('what did I draw?') === 'look');
check('look: "what is this"', kind('what is this') === 'look');
check('picture: "make it a picture"', kind('make it a picture') === 'picture');
check('picture: "turn my drawing into an image"', kind('turn my drawing into an image') === 'picture');
check('hint', kind('hint') === 'hint' && kind("I'm stuck") === 'hint');
check('fix', kind('fix it') === 'fix' && kind('just show me the answer') === 'fix');
check('next', kind('next') === 'next' && kind('another one') === 'next');
check('surprise', kind('surprise me') === 'surprise' && kind("I don't know, you pick") === 'surprise');
check('help', kind('help') === 'help' && kind('what can you do?') === 'help');
check('viz', kind('show me a picture') === 'viz');
check('chat falls through', (() => { const i = readIntent('why is the sky blue'); return i.kind === 'chat' && i.text === 'why is the sky blue'; })());
// ── authoring ────────────────────────────────────────────────────────
const authorOf = (s: string) => { const i = readIntent(s); return i.kind === 'author' ? i.topic : i.kind; };
check('author: "an exercise about anagrams"', authorOf('an exercise about anagrams') === 'anagrams');
check('author: "make me a puzzle on roman numerals"', authorOf('make me a puzzle on roman numerals') === 'roman numerals');
check('a bank topic beats authoring: "an exercise about primes"', readIntent('an exercise about primes').kind === 'topic');
check('author: "write me a fn that counts consonants"', authorOf('write me a fn that counts consonants') === 'counts consonants');
check('a bank topic wins over authoring: "count the vowels"', readIntent('count the vowels').kind === 'topic');
check('author: a bare noun phrase', authorOf('anagrams') === 'anagrams' && authorOf('roman numerals') === 'roman numerals');
check('a bare phrase with a bank word is that topic', readIntent('prime numbers').kind === 'topic');
check('a question is chat, not a topic', authorOf('what is a closure') === 'chat');
check('a how-question is chat', authorOf('how do i start') === 'chat');
check('small talk is chat', authorOf('hi') === 'chat' && authorOf('thanks') === 'chat' && authorOf('ok cool') === 'chat');
check('a long sentence is chat', authorOf('i think the weather today is really quite nice') === 'chat');
check('a bank topic still wins over authoring', readIntent('an exercise about music').kind === 'topic');
check('authorTopic is null on a question', authorTopic('what is this') === null);
check('nearestExercise: "averages and charts" → data', nearestExercise('averages and charts')?.id === 'data');
check('nearestExercise: nothing near', nearestExercise('zzzz') === null);

// the model's format round-trips a bank entry, and the judge passes
// every bank entry (minus itself from the taken set)
for (const ex of BANK) {
    const a = parseAuthored(renderAuthored(ex));
    check(`${ex.id}: renderAuthored → parseAuthored round trip`, !!a && a.broken === ex.broken && a.fixed === ex.fixed && a.viz === ex.viz && a.title === ex.title && a.words.join() === ex.words.join() && a.links.join() === ex.links.join());
    const j = await judgeAuthored(ex, run, BANK.filter((e) => e !== ex));
    check(`${ex.id}: the judge passes it`, j.ok, j.verdict);
}
// the judge refuses what the test refuses. r[verify app.guide.author]
const base = parseAuthored(renderAuthored(BANK[0]))!;
const refuse = async (name: string, a: typeof base, why: RegExp) => {
    const j = await judgeAuthored(a, run, []);
    check(`judge refuses ${name}`, !j.ok && why.test(j.verdict), j.verdict);
};
await refuse('no bug (broken == fixed)', { ...base, broken: base.fixed }, /identical to fixed/);
await (async () => { const j = await judgeAuthored(base, run, BANK); check('judge refuses a header already in the book', !j.ok && /already in the book/.test(j.verdict), j.verdict); })();
await refuse('a bug in a check line', { ...base, broken: base.fixed.replace('check square(3) == 9', 'check square(3) == 8') }, /not the header or a check/);
await refuse('a broken card that does not compile', { ...base, broken: base.fixed.replace('x * x', 'x ** x') }, /must compile/);
await refuse('a fixed card that is still red', { ...base, fixed: base.broken, broken: base.broken.replace('x + x', 'x - x') }, /must pass every check/);
await refuse('a picture off to the left', { ...base, viz: base.viz.replace('1200.0px', '100.0px') }, /1200/);
await refuse('a missing hint', { ...base, hint: '' }, /hint/);
await refuse('a picture that never calls the fn', { ...base, viz: base.viz.replace(/square\(/g, 'cube(') }, /must call the exercise fn/);
check('parseAuthored is null without the blocks', parseAuthored('title: x\nhello') === null);
check('parseAuthored tolerates a language tag spacing and keeps fields', (() => {
    const a = parseAuthored('title: *Primes*\nwords: prime, Primes , prime number\ntask: t\nhint: h\nvizSay: v\nlinks: help-code, nope\n```broken \nfn a() -> int { 1 }\ncheck a() == 2\n```\n```fixed\nfn a() -> int { 2 }\ncheck a() == 2\n```\n```viz\n// a picture\nuse "img";\nfn live_a() -> [Img] { [] }\n```');
    return !!a && a.title === 'primes' && a.words.join('|') === 'prime|primes|prime number' && a.links.join() === 'help-code' && a.broken === 'fn a() -> int { 1 }\ncheck a() == 2\n';
})());

// the book: learned entries join every lookup and survive a reload
// through their JSON. r[verify app.guide.book]
const made = authoredToExercise({ ...base, title: 'cubes', words: ['cube', 'cubes'], broken: base.broken.replace('// square', '// cube') }, 'cube numbers');
check('authoredToExercise ids by topic and merges the topic words', made.id === 'book-cube-numbers' && made.words.includes('cube') && made.words.includes('numbers'));
learn(made);
check('a learned entry is in the book and found by id', book().length === BANK.length + 1 && exerciseById('book-cube-numbers') === made);
check('a learned entry is a topic', (() => { const i = readIntent('cubes please'); return i.kind === 'topic' && i.ex.id === 'book-cube-numbers'; })());
check('next wraps through the learned entry', nextExercise(BANK[BANK.length - 1]).id === 'book-cube-numbers' && nextExercise(made) === BANK[0]);
check('a learned entry is found by its card', exerciseOf(made.broken) === made);
const json = serializeBook();
forgetBook();
check('forgetBook empties it', book().length === BANK.length);
check('loadBook restores it from JSON', loadBook(json) === 1 && exerciseById('book-cube-numbers')?.title === 'cubes');
check('loadBook drops junk and bank ids', loadBook(JSON.stringify([{ id: 'numbers', title: 'x' }, 7, { ...made, id: 'book-ok' }])) === 1 && exerciseById('book-ok')?.title === 'cubes');
check('loadBook survives bad JSON', loadBook('{nope') === 0);
forgetBook();
check('empty is help', kind('') === 'help');
check('next wraps', nextExercise(BANK[BANK.length - 1]) === BANK[0] && nextExercise(null) === BANK[0]);
check('every id is unique', new Set(BANK.map((e) => e.id)).size === BANK.length);
check('every first line is unique', new Set(BANK.map((e) => e.broken.split('\n')[0])).size === BANK.length && new Set(BANK.map((e) => e.viz.split('\n')[0])).size === BANK.length);
check('page match by tail', isGuidePage('playground') && isGuidePage('anon-3f/playground') && !isGuidePage('playground-2'));

// ── the voice ────────────────────────────────────────────────────────
const lastPara = GREETING.split(/\n\s*\n+/).map((p) => p.trim()).filter(Boolean).at(-1) ?? '';
check('greeting ends on a bot: turn (nothing pending)', lastPara.startsWith('bot:'));
check('greeting names every topic', BANK.every((e) => GREETING.includes(`*${e.title}*`)));
check('pickHelp finds the page by words', /ink/i.test(pickHelp('how do I draw with the pen', [
    { title: 'pages & links', prose: 'A page is an infinite sheet.' },
    { title: 'ink & tools', prose: 'Press tab for the pen. Draw with the pen on the sheet.' },
])));
check('pickHelp is empty on no overlap', pickHelp('zzz', [{ title: 'a', prose: 'b' }]) === '');

// ── the stroke bank ──────────────────────────────────────────────────
for (const name of Object.keys(SHAPES)) {
    const st = drawingStrokes(name, 100, 100, 50)!;
    const b = strokeBounds(st.map((points) => ({ points })), 0)!;
    check(`shape ${name}: strokes inside its box`, st.length > 0 && b.x0 >= 74 && b.x1 <= 126 && b.y0 >= 74 && b.y1 <= 126, JSON.stringify(b));
}
check('unknown shape is null', drawingStrokes('spaceship', 0, 0, 10) === null);
check('bounds of nothing is null', strokeBounds([]) === null);

// jacks, r[verify app.guide.jacks]
{
    const { AUTHOR_COST, sayJacks, sayNoJacks, sayPosted, sayRefunded, sayHeld, sayNoLedger } = await import('../src/guidekit.ts');
    check('intent: "jacks" asks the balance', readIntent('jacks').kind === 'jacks');
    check('intent: "how many jacks do i have" asks the balance', readIntent('how many jacks do i have').kind === 'jacks');
    check('intent: "my balance" asks the balance', readIntent('my balance').kind === 'jacks');
    check('intent: "an exercise about anagrams" still authors', readIntent('an exercise about anagrams').kind === 'author');
    check('the cost is one jack', AUTHOR_COST === 1);
    check('sayJacks counts what is free to spend', sayJacks({ posted: 5, held: 2 }).startsWith('you have 3 jacks (2 jacks more held in escrow)'));
    check('sayJacks singular', sayJacks({ posted: 1, held: 0 }).startsWith('you have 1 jack.'));
    check('sayJacks without a ledger answer', /try \*jacks\* again/.test(sayJacks(null)));
    check('sayNoJacks offers the bank', /costs 1 jack and you have 0 jacks/.test(sayNoJacks(0)) && sayNoJacks(0).includes('numbers'));
    check('sayHeld, sayPosted, sayRefunded read right', sayHeld(1).startsWith('1 jack is held') && sayPosted(1, 4) === 'paid 1 jack for it; 4 jacks left.' && sayRefunded(1, 5).startsWith('your 1 jack came back'));
    check('sayNoLedger says it is free', /free/.test(sayNoLedger()));
}

console.log(failed ? `${failed} failed` : 'all ok');
process.exitCode = failed ? 1 : 0;
