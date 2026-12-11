// What `use "kit"` brings into a page: the kit's definitions, not its
// checks or examples (use.defs). It replaces the kit-checks-once e2e:
// a kit's checks no longer run in a page that uses it at all.
//
//   LIT_BASE=http://127.0.0.1:5173/ ../../tools/build-lock node e2e/kitchecks_try.js
//
// Needs a wasm pkg built with `sliceImports` (`npm run wasm`).
//
// A kit page with two checks, a `let` its fn reads, an unread example
// `let`, and a pact with a law. The kit page runs its own checks and its
// own impl's law. A page that uses the kit shows its own check and the
// law on its own impl, nothing of the kit's. A kit check that fails does
// not show on the using page either.
//
// r[verify use.defs]
// r[verify use.defs.items]
// r[verify use.defs.lets]
// r[verify use.laws]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const KIT = 'zz-kc-kit';
const KIT_SRC = [
    'let factor = 2',
    'fn twice(n: int) -> int { n * factor }',
    'let example = twice(21)',
    'check twice(2) == 4',
    'check example == 42',
    'pact Even {',
    '  fn even(self) -> int',
    '  check |x| x.even() mod 2 == 0',
    '}',
    'enum KitE { A, B }',
    'impl Even for KitE { fn even(self) -> int { 4 } }',
    '',
].join('\n');
const KIT_SRC2 = KIT_SRC + 'check twice(4) == 9\n';

/// Make page `name` hold one code card `src`, run its checks, and return
/// the report as plain data.
async function page(name, src) {
    await d.openPage(name);
    await ev(`(() => {
        for (const c of __lit.cards) __lit.doc.deleteCard(c.id);
        __lit.doc.addCard(80, 400, 460, 'code', ${JSON.stringify(src)});
        __lit.doc.dirty(); __lit.syncCards();
        return 0;
    })()`);
    await ev(`(async () => { await __lit.doc.flush?.(); return 0; })()`);
    await ev(`(async () => { await __lit.runChecks(); return 0; })()`);
    await d.waitFor(`(__lit.report?.results ?? []).length > 0 || !!__lit.report?.compileError`, { timeout: 60000, label: `${name} report` });
    return ev(`JSON.parse(JSON.stringify({
        summary: __lit.report.summary,
        compileError: __lit.report.compileError,
        results: (__lit.report.results ?? []).map((r) => ({ name: r.name, ok: r.ok, line: r.line, page: r.page ?? '' })),
    }))`);
}

try {
    await d.boot(BASE);
    const has = await ev(`(async () => typeof (await __lit.mod('compile')).sliceImports)()`);
    check('the build has sliceImports', has === 'function', has);
    const kit = await page(KIT, KIT_SRC);
    check('the kit page runs its two checks and its own law', kit.results.length === 3 && kit.results.every((r) => r.ok), JSON.stringify(kit));

    const user = (n) => `use "${KIT}";\nenum Mine { C, D }\nimpl Even for Mine { fn even(self) -> int { ${n} } }\ncheck twice(${n}) == ${2 * n}\n`;
    const a = await page('zz-kc-a', user(5));
    check('page a compiles: `twice` and the `factor` it reads came in', !a.compileError, a.compileError);
    const names = a.results.map((r) => r.name);
    check('page a: its own check and the law on its own impl, nothing of the kit\'s', a.results.length === 2, JSON.stringify(names));
    const law = a.results.find((r) => /^law Even for Mine/.test(r.name));
    check('page a: the kit\'s law runs on the page\'s impl and fails (5 is odd)', !!law && !law.ok, JSON.stringify(a.results));
    check('page a: no result belongs to the kit', a.results.every((r) => r.page !== KIT && !/KitE|example/.test(r.name)), JSON.stringify(a.results));

    // the kit gains a failing check: its own page shows it, the user does not
    const kit2 = await page(KIT, KIT_SRC2);
    check('the changed kit page shows its new failure', kit2.results.some((r) => !r.ok && /twice\(4\)/.test(r.name)), JSON.stringify(kit2));
    const b = await page('zz-kc-b', user(6));
    check('page b: still only its own check and its law, both ok', b.results.length === 2 && b.results.every((r) => r.ok), JSON.stringify(b));
} catch (e) {
    check('run', false, String(e?.stack ?? e).slice(0, 400));
} finally {
    await d.close();
    await closeVite?.();
}
console.log(ok ? 'use imports definitions: all ok' : 'use imports definitions: FAILED');
process.exit(ok ? 0 : 1);
