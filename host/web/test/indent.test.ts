// node test/indent.test.ts. The projection's contract, checked on every
// bundled page plus hand-written cases.
import { readdirSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { project, unproject, splicesBetween } from '../src/indent.ts';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
let failed = 0;
const fail = (name: string, detail: string) => {
    failed++;
    console.log(`❌ ${name}\n${detail}`);
};

function firstDiff(a: string, b: string): string {
    const al = a.split('\n');
    const bl = b.split('\n');
    for (let i = 0; i < Math.max(al.length, bl.length); i++)
        if (al[i] !== bl[i])
            return `  line ${i + 1}:\n    want ${JSON.stringify(al[i])}\n    got  ${JSON.stringify(bl[i])}`;
    return '  (identical?)';
}

// 1. Round trip: every bundled page survives project → unproject.
let files = 0;
let projectedBlocks = 0;
let totalBraceLines = 0;
for (const dir of ['games', 'lessons', 'mel', 'story']) {
    let names: string[] = [];
    try {
        names = readdirSync(join(web, dir)).filter((f) => f.endsWith('.lina'));
    } catch {
        continue;
    }
    for (const f of names) {
        const src = readFileSync(join(web, dir, f), 'utf8');
        const { text } = project(src);
        const back = unproject(text);
        files++;
        if (back !== src) fail(`round trip ${dir}/${f}`, firstDiff(src, back));
        const braceLines = src.split('\n').filter((l) => /^\s*\}/.test(l)).length;
        totalBraceLines += braceLines;
        projectedBlocks += braceLines - text.split('\n').filter((l) => /^\s*\}/.test(l)).length;
    }
}
console.log(`round trip: ${files} files · ${projectedBlocks}/${totalBraceLines} closing-brace lines carried by indentation`);

// 2. Hand cases: view → braces.
const cases: [string, string, string][] = [
    [
        'def + if/elif/else',
        `def f(x: int) -> int:
    if x > 0:
        1
    elif x < 0:
        -1
    else:
        0
`,
        `fn f(x: int) -> int {
    if x > 0 {
        1
    } else if x < 0 {
        -1
    } else {
        0
    }
}
`,
    ],
    [
        'match arms with block bodies',
        `match ev:
    Ev::KeyDown { key } =>
        if key == "r":
            return init();
    _ => {},
`,
        `match ev {
    Ev::KeyDown { key } => {
        if key == "r" {
            return init();
        }
    },
    _ => {},
}
`,
    ],
    [
        'struct literal braces stay; blank lines stay outside the close',
        `struct W:
    x: float,

def init() -> W:
    W { x = 0.0 }

let w = init();
`,
        `struct W {
    x: float,
}

fn init() -> W {
    W { x = 0.0 }
}

let w = init();
`,
    ],
    [
        'colons inside strings and comments are not headers',
        `let s = "if x:";
# while y:
if s == "a:b":
    a(); # done:
`,
        `let s = "if x:";
// while y:
if s == "a:b" {
    a(); // done:
}
`,
    ],
    [
        'one-liners; `::` paths are not the header colon',
        `if dt > DT_CAP: dt = DT_CAP;
while not game::quitting(): game::yield_frame();
def sq(n: int) -> int: n * n
if a { 1 } else { 2 }
let v = if a { 1 } else { 2 };
`,
        `if dt > DT_CAP { dt = DT_CAP; }
while !game::quitting() { game::yield_frame(); }
fn sq(n: int) -> int { n * n }
if a { 1 } else { 2 }
let v = if a { 1 } else { 2 };
`,
    ],
    [
        'and / or / not — operators convert, n2t-style calls stay calls',
        `while not game::quitting():
    if a and b or not c: go();
let x = and(a, not(b));
if x != 1: y = not done;
`,
        `while !game::quitting() {
    if a && b || !c { go(); }
}
let x = and(a, not(b));
if x != 1 { y = !done; }
`,
    ],
    [
        'headers that span lines',
        `def snap(state: [int], fr: [int],
         at: int) -> int:
    if a and
       b:
        go();
    at
`,
        `fn snap(state: [int], fr: [int],
         at: int) -> int {
    if a &&
       b {
        go();
    }
    at
}
`,
    ],
    [
        'comments as #, True/False/None; doc comments, attributes, paths and URLs stay',
        `# a note
let ok = True; # trailing
let none = None;
let m = Mode::None;
/// doc comment
#[tests]
let url = "http://a.b"; # and a "quote
`,
        `// a note
let ok = true; // trailing
let none = null;
let m = Mode::None;
/// doc comment
#[tests]
let url = "http://a.b"; // and a "quote
`,
    ],
    [
        'half-typed header with no body yet',
        `def f():
`,
        `fn f() {
}
`,
    ],
];
for (const [name, view, want] of cases) {
    const got = unproject(view);
    if (got !== want) fail(`unproject: ${name}`, firstDiff(want, got));
    // and the braces project back to the view we started from
    const again = project(want).text;
    if (again !== view)
        fail(`project: ${name}`, firstDiff(view, again));
}

// 3. Fuzz: the contract holds for ANY stored text. Brace-mode users
// type half-finished code too. Mutate bundled pages with the chars
// that matter to the scanner and check the round trip still holds.
{
    let seed = 7;
    const rnd = (n: number) => {
        seed = (seed * 1103515245 + 12345) & 0x7fffffff;
        return seed % n;
    };
    const alphabet = ['{', '}', '\n', ' ', ':', '=>', '"', '//', '/*', '*/', '    ', 'else', 'if x', ',', ' && ', ' and ', '(', ')', 'def ', '!', ' not ', ' true', '#', 'None', ' // x'];
    const corpus: string[] = [];
    for (const dir of ['games', 'lessons'])
        for (const f of readdirSync(join(web, dir)).filter((f) => f.endsWith('.lina')))
            corpus.push(readFileSync(join(web, dir, f), 'utf8'));
    let tries = 0;
    let bad = 0;
    for (let t = 0; t < 3000 && bad < 3; t++) {
        let s = corpus[rnd(corpus.length)];
        // work on a window so each try is quick
        const start = rnd(Math.max(1, s.length - 1500));
        s = s.slice(start, start + 1500);
        for (let k = rnd(4) + 1; k > 0; k--) {
            const at = rnd(s.length + 1);
            if (rnd(2)) s = s.slice(0, at) + alphabet[rnd(alphabet.length)] + s.slice(at);
            else s = s.slice(0, at) + s.slice(at + 1 + rnd(3));
        }
        tries++;
        // write-back: applying splicesBetween(orig, mutated) rebuilds it
        {
            const orig = corpus[0].slice(0, 1500);
            let r = orig;
            for (const sp of splicesBetween(orig, s)) r = r.slice(0, sp.index) + sp.insert + r.slice(sp.index + sp.del);
            const r2 = (() => {
                let x = s;
                for (const sp of splicesBetween(s, orig)) x = x.slice(0, sp.index) + sp.insert + x.slice(sp.index + sp.del);
                return x;
            })();
            if (r !== s || r2 !== orig) {
                bad++;
                fail(`splicesBetween #${t}`, 'applying the splices did not reproduce the target');
                (globalThis as any).__lastBad = s;
            }
        }
        const back = unproject(project(s).text);
        if (back !== s) {
            bad++;
            fail(`fuzz #${t}`, firstDiff(s, back) + `\n  --- source ---\n${s.split('\n').slice(0, 0).join('\n')}`);
            (globalThis as any).__lastBad = s;
        }
    }
    console.log(`fuzz: ${tries} mutated sources, ${bad} broke the round trip`);
    if (bad) {
        const { writeFileSync } = await import('node:fs');
        writeFileSync('/tmp/indent-fuzz-case.lina', (globalThis as any).__lastBad);
        console.log('  last failing source → /tmp/indent-fuzz-case.lina');
    }
}

console.log(failed ? `${failed} failed` : 'all ok');
process.exitCode = failed ? 1 : 0;
