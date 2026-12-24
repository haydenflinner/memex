// node test/chapters.test.ts. Every DCIC chapter through the real wasm:
// its `where` checks all pass (strictly), each picture draws without
// a runtime or Typst error, and every prose card typesets.
import { readFileSync, readdirSync, existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { parseChapter } from '../src/chapter.ts';
import { includes } from '../src/includes.ts';
import { inShard, isShard0, shardCount, shardIndex } from './shard.ts';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });

let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok || !detail ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};

const kit = readFileSync(join(web, 'lessons/dcic-kit.lina'), 'utf8');
const page = new PageHandle();
const dir = join(web, 'lessons/dcic');
// run.mjs shards this loop across processes (TEST_SHARD/TEST_SHARDS);
// standalone it runs every chapter.
const allChapters = readdirSync(dir)
    .filter((f) => f.endsWith('.memex'))
    .sort();
// a scan that finds no chapter checks nothing, so it must fail
check('the scan finds the DCIC chapters', allChapters.length >= 20, `${allChapters.length} .memex files in ${dir}`);
const litFiles = allChapters.filter((_, i) => inShard(i));
if (shardCount > 1) console.log(`shard ${shardIndex + 1}/${shardCount}: ${litFiles.length} chapters`);
for (const f of litFiles) {
    const cards = parseChapter(readFileSync(join(dir, f), 'utf8'));
    const own = cards.filter((c) => c.kind === 'code').map((c) => c.text).join('\n\n');
    // a chapter gets the kit only if it asks (`use "dcic-kit";`), as in the app
    const src = includes(own, 'dcic-kit') ? own + '\n\n' + kit : own;
    const rep = JSON.parse(page.runChecksSource(src));
    check(`${f}: compiles`, !rep.compileError, rep.compileError?.split('\n')[0]);
    const bad = (rep.results ?? []).filter((r: { ok: boolean }) => !r.ok);
    check(`${f}: ${rep.results?.length ?? 0} checks pass`, (rep.results?.length ?? 0) > 0 && !bad.length,
        bad.map((b: { left: string; message: string }) => `${b.left}: ${b.message}`).slice(0, 3).join(' | '));
    const live = JSON.parse(page.liveDrawsSource(src, undefined, undefined, true));
    // every picture: a `show_` panel's, and each `let` that draws beside itself
    const panels = [
        ...(live.scenes ?? []).filter((s: { name: string }) => s.name.startsWith('show_')),
        ...Object.entries(live.envDraw ?? {}).map(([name, prims]) => ({ name, prims })),
    ];
    const errs = [
        ...panels.flatMap((s: { name: string; error?: string; prims: { kind: string; text?: string }[] }) => [
            ...(s.error ? [`${s.name}: ${s.error}`] : []),
            ...s.prims.filter((p) => p.kind === 'text' && /^typst:/.test(p.text ?? '')).map((p) => `${s.name}: ${p.text}`),
        ]),
        // a faulting top-level `let` stops the run before every binding after it
        ...(live.prints ?? []).filter((p: { warn?: boolean }) => p.warn).map((p: { line: number; text: string }) => `line ${p.line}: ${p.text}`),
    ];
    check(`${f}: ${panels.length} pictures draw`, !errs.length, errs.slice(0, 2).join(' | '));
    const prose = cards.filter((c) => c.kind === 'prose');
    const badProse = prose
        .map((c) => [c.text.slice(0, 30), JSON.parse(page.typesetMarkup(c.text, 820, '#1b1b1b', 4)).error])
        .filter((r) => r[1]);
    check(`${f}: ${prose.length} prose cards typeset`, !badProse.length, JSON.stringify(badProse).slice(0, 200));
}
// the list-equality bug this book once tripped over. One shard runs it
if (isShard0) {
    const vac = JSON.parse(page.runChecksSource('check 1 + [1, 2].len() == 99'));
    check('a wrong list check fails', vac.results?.[0]?.ok === false);
}

console.log(failed ? `${failed} failed` : 'all ok');
process.exitCode = failed ? 1 : 0;
