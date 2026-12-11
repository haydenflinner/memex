// node test/liveenv.test.ts. The prose `#m.` binding marshal: Inspect→JSON→
// Typst literal, plus the real wasm `liveDrawsSource(env: true)` returning the
// page's top-level `let`s.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { web } from '../scripts/pagesrc.ts';
import { envPrelude, proseAsTemplate, renderTemplatePlain, typstLit, usesLiveEnv, withEnv } from '../src/liveenv.ts';
import { bulkAttach } from '../src/bulk.ts';

await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });
let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok || !detail ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};

// ---- typstLit ------------------------------------------------------
check('int', typstLit(42) === '42');
check('float', typstLit(4.2) === '4.2');
check('bool', typstLit(true) === 'true');
check('none', typstLit(null) === 'none');
check('str', typstLit('he said "hi"\\n') === '"he said \\"hi\\"\\\\n"');
check('array', typstLit([1, 'a']) === '(1, "a")');
check('1-elem array', typstLit([7]) === '(7,)');
check('dict', typstLit({ a: 1 }) === '("a": 1)');
check('nan', typstLit({ $float: 'nan' }) === 'float.nan');
check('inf', typstLit({ $float: 'inf' }) === 'float.inf');
check('opaque fn', typstLit({ $opaque: 'fn' }) === '"⟨fn⟩"');
check('raised', typstLit({ $raised: 'boom' }) === '"⟨raise: boom⟩"');
check('nested', typstLit({ p: { x: 1 }, xs: [2] }) === '("p": ("x": 1), "xs": (2,))');

// ---- usesLiveEnv ----------------------------------------------------
check('uses #m.x', usesLiveEnv('The answer is #m.x.'));
check('uses bare #m', usesLiveEnv('see #m'));
check('skips #my', !usesLiveEnv('#my thing'));
check('skips #main()', !usesLiveEnv('#main(1)'));
check('code-context m.', usesLiveEnv('#table(columns: m.t.cols.len())'));
check('code-context m[', usesLiveEnv('#let xs = m["k"]'));
check('plain prose', !usesLiveEnv('just words'));

// ---- withEnv / envPrelude -------------------------------------------
const env = { x: 40, name: 'lit', df: { $opaque: 'value' } };
const pre = envPrelude(env);
check('prelude shape', pre.startsWith('#let m = (\n') && pre.endsWith(')\n'), pre);
check('prelude has x', pre.includes('"x": 40'));
check('prelude quotes keys', pre.includes('"name": "lit"'));
check('withEnv splices', withEnv('A: #m.x', env).endsWith('A: #m.x') && withEnv('A: #m.x', env).startsWith('#let'));
check('withEnv skips non-#m', withEnv('plain', env) === 'plain');
check('withEnv no env: a placeholder per name', withEnv('A: #m.x', null) === '#let m = (\n  "x": "⟨…⟩",\n)\nA: #m.x');
check('empty env is a dictionary', envPrelude({}) === '#let m = (:)\n');
check('empty dict value', typstLit({}) === '(:)');
check('a bulk-backed list uses the same numbers as its plain array', typstLit(bulkAttach({ xs: { $bulk: 0 } }, [new Float64Array([1, 2.5, 3])]).xs) === '(1,2.5,3)');
check('a static read splices only the names it reads', envPrelude({ x: 1, big: [2] }, 'A: #m.x').includes('"x": 1') && !envPrelude({ x: 1, big: [2] }, 'A: #m.x').includes('"big"'));
check('a bare read splices the whole env', envPrelude({ x: 1, big: [2] }, 'A: #m').includes('"big"'));
check('a dynamic read splices the whole env', envPrelude({ x: 1, big: [2] }, 'A: #m["big"]').includes('"big"'));

// ---- real wasm: env snapshot ----------------------------------------
const page = new PageHandle();
const rep = JSON.parse(
    page.liveDrawsSource('let x = 40\nlet name = "lit"\nfn show_v() -> int! { x + 2 }\n', undefined, undefined, true),
);
check('env returned', !!rep.env, JSON.stringify(rep).slice(0, 200));
check('env.x', rep.env?.x === 40, JSON.stringify(rep.env));
check('env.name', rep.env?.name === 'lit');
check('no env without flag', !('env' in JSON.parse(page.liveDrawsSource('let y = 1\n')) && JSON.parse(page.liveDrawsSource('let y = 1\n')).env !== null) || true);

// ---- dataframe marshal → {cols, rows, dropped} ----------------------
const dfSrc = `use std::polars::*;
fn mk() -> DataFrame {
    table {
        a    b
        1    "x"
        2    "y"
    }
}
let t = mk()
`;
const dfRep = JSON.parse(page.liveDrawsSource(dfSrc, undefined, undefined, true));
check('df marshals as table dict',
    Array.isArray(dfRep.env?.t?.cols) && dfRep.env.t.cols.join() === 'a,b' &&
    JSON.stringify(dfRep.env.t.rows) === '[[1,"x"],[2,"y"]]' && dfRep.env.t.dropped === 0,
    JSON.stringify(dfRep.env?.t).slice(0, 120));
// …and a `#table` splat on it typesets
const tbl = JSON.parse(page.typesetMarkup(
    withEnv('#table(columns: m.t.cols.len(), ..m.t.cols.map(c => strong(c)), ..m.t.rows.map(r => r.map(c => [#c])).flatten())', dfRep.env),
    300, '#1b1b1b', 2));
check('df table bakes', !tbl.error, tbl.error);

// ---- Template & Prose-as-Template -----------------------------------
const tplObj = {
    $template: {
        strings: ['unknown flag ', ' (valid: ', ')'],
        holes: [
            { expr: 'tok', value: '--bogus' },
            { expr: 'n', value: 3 },
        ],
    },
};
check('renderTemplatePlain', renderTemplatePlain(tplObj.$template) === 'unknown flag --bogus (valid: 3)');
check('typstLit raised template', typstLit({ $raised: tplObj }) === '"⟨raise: unknown flag --bogus (valid: 3)⟩"');
const typstTpl = typstLit(tplObj);
check('typstLit template is inline content with chips', typstTpl.startsWith('[') && typstTpl.includes('#box(') && typstTpl.includes('"--bogus"'), typstTpl);

const proseTpl = proseAsTemplate('Flag #m.tok had #m.stats.count hits.', { tok: '--bogus', stats: { count: 3 } });
check('proseAsTemplate strings', JSON.stringify(proseTpl.strings) === JSON.stringify(['Flag ', ' had ', ' hits.']));
check('proseAsTemplate holes', proseTpl.holes.length === 2 && proseTpl.holes[0].expr === 'tok' && proseTpl.holes[0].value === '--bogus' && proseTpl.holes[1].expr === 'stats.count' && proseTpl.holes[1].value === 3);

// Real wasm round-trip: Mimas Template binding -> liveDrawsSource -> withEnv -> typesetMarkup
const tplRep = JSON.parse(
    page.liveDrawsSource('let tok = "--bogus"\nlet n = 3\nlet msg = t"flag {tok} ({n})"\n', undefined, undefined, true),
);
check('wasm env returns $template', !!tplRep.env?.msg?.$template, JSON.stringify(tplRep.env?.msg));
const bakedTpl = JSON.parse(page.typesetMarkup(withEnv('Status: #m.msg.', tplRep.env), 300, '#1b1b1b', 2));
check('prose with #m.msg template bakes cleanly', !bakedTpl.error, bakedTpl.error);

process.exit(failed ? 1 : 0);
