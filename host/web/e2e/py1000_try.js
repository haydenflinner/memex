/**
 * Python-1000 book + vendored Python e2e. The generated book index
 * navigates as a book; the depth-proof pages mount their python cards,
 * replay the committed checks through RustPython, and import the
 * vendored source from the page vfs.
 *
 *   node e2e/py1000_try.js
 */
import { Driver } from './drive.js';
import { serve } from './serve.js';

let passed = 0;
let failed = 0;
function check(name, cond, detail = '') {
    if (cond) {
        passed++;
        console.log(`  ok   ${name}`);
    } else {
        failed++;
        console.log(`  FAIL ${name}${detail ? ` — ${detail}` : ''}`);
    }
}

const { base: BASE, close: closeVite } = await serve();
const driver = await Driver.launch({ headless: true, args: ['--window-size=1280,960'] });
const centerQuery = async (expr) => {
    await driver.eval(`(() => { const a = (${expr}); if (!a) return false; const r = a.getBoundingClientRect(); const cr = document.querySelector('canvas').getBoundingClientRect(); const [x, y] = __lit.s2p(r.left + r.width / 2 - cr.left, r.top + r.height / 2 - cr.top); __lit.centerOn(x, y); return true; })()`);
    await driver.frames(3);
};
const waitClickable = (expr, label) =>
    driver.waitFor(
        `(() => { const el = (${expr}); if (!el) return false; const r = el.getBoundingClientRect(); const x = r.left + r.width / 2, y = r.top + r.height / 2; if (!(r.width > 0 && r.height > 0) || x < 0 || y < 0 || x > innerWidth || y > innerHeight) return false; const top = document.elementFromPoint(x, y); return !!top && (top === el || el.contains(top)); })()`,
        { timeout: 10000, label },
    );
try {
    await driver.boot(BASE);

    // -- the book index and its table-composed navigation ------------------
    await driver.openPage('reference/py1000', { listed: true, timeout: 90000 });
    check(
        'py1000 index opens on the reference shelf',
        (await driver.eval(`__lit.doc.name()`)) === 'nina/reference/py1000',
        await driver.eval(`__lit.doc.name()`),
    );
    const toc = await driver.eval(`(__lit.cards ?? []).filter(c => c.kind === 'prose').map(c => c.text).join('\\n')`);
    check('index carries the editable book-order data card', await driver.eval(`__lit.cards.some(c => c.kind === 'data' && c.text.startsWith('book-order'))`));
    check('book-order composes py1000 links, not omt links', toc.includes('[[py1000/0010-pyyaml') && !toc.includes('[[omt/0010-pyyaml'), toc.slice(0, 300));
    check('book groups the pure-python candidates', toc.includes('pure python vendor candidate'), toc.slice(0, 300));

    // Follow the rendered prose link with real hit-tested input. Prose
    // links bake as `a.proselink`; clicking the bare text's center is the
    // navigation claim, not a synthetic hash change.
    const pyyamlLink = `[...document.querySelectorAll('a.proselink')].find((a) => (a.getAttribute('href') ?? '').includes('py1000/0010-pyyaml'))`;
    await driver.waitFor(`!!(${pyyamlLink})`, { timeout: 60000, label: 'pyyaml TOC prose link typeset' });
    const hasPyyamlLink = await driver.eval(`!!(${pyyamlLink})`);
    check('TOC pyyaml link rendered as a clickable prose anchor', hasPyyamlLink);
    if (hasPyyamlLink) {
        await centerQuery(pyyamlLink);
        await waitClickable(pyyamlLink, 'pyyaml prose link clickable');
        await driver.clickQuery(pyyamlLink);
        await driver.waitForPage('py1000/0010-pyyaml', { timeout: 30000 });
        check('clicking the TOC lands on the pyyaml leaf', true);
    } else {
        await driver.openPage('py1000/0010-pyyaml', { listed: true, timeout: 90000 });
    }

    // -- vendored checks, replayed by the mounted python cards --------------
    const proofs = [
        ['py1000/0010-pyyaml', 'pyyaml ok'],
        ['py1000/0029-attrs', 'attrs ok'],
        ['py1000/0134-more-itertools', 'more-itertools ok'],
        ['py1000/0011-pluggy', 'pluggy ok'],
    ];
    for (const [page, marker] of proofs) {
        if (!(await driver.eval(`__lit.doc.name()?.endsWith(${JSON.stringify(page)})`)))
            await driver.openPage(page, { listed: true, timeout: 90000 });
        await driver.waitFor(
            `[...document.querySelectorAll('.replout')].some(e => e.textContent.includes(${JSON.stringify(marker)}))`,
            { timeout: 120000, label: `${page} replay prints ${marker}` },
        );
        check(`${page} vendored check executes in browser python`, true);
        const errs = await driver.eval(`[...document.querySelectorAll('.replerr')].map(e => e.textContent).filter(Boolean)`);
        check(`${page} replay has no python errors`, errs.length === 0, errs.join(' | ').slice(0, 500));
        const files = await driver.eval(`__lit.cards.filter(c => c.kind === 'vfs').length`);
        check(`${page} carries its vendored source in a vfs card`, files > 0, String(files));
    }

    // The same Python card is callable from the page, not only replayed:
    // return to PyYAML (the proof loop ends on pluggy), type into its
    // prompt, and check that the vendored module answers.
    await driver.openPage('py1000/0010-pyyaml', { listed: true, timeout: 90000 });
    await driver.waitFor(
        `[...document.querySelectorAll('.replout')].some(e => e.textContent.includes('pyyaml ok'))`,
        { timeout: 120000, label: 'pyyaml replay visible again' },
    );
    const pyId = await driver.eval(`(__lit.cards ?? []).find((c) => c.kind === 'python')?.id`);
    check('python card exposes an input prompt', !!pyId);
    if (pyId) {
        await driver.eval(`(() => { const c = (__lit.cards ?? []).find((x) => x.id === '${pyId}'); if (!c) return false; __lit.centerOn(c.x + c.w / 2, c.y + c.h / 2); return true; })()`);
        await driver.frames(3);
        const inputQuery = `document.querySelector('[data-card-id="${pyId}"] .replinput')`;
        if (await driver.eval(`!!(${inputQuery})`)) {
            try {
                await driver.clickQuery(inputQuery);
                await driver.typeKeys('len(__import__("yaml").safe_load("a: [1,2,3]")["a"])');
                await driver.key('Enter');
                await driver.waitFor(
                    `[...document.querySelectorAll('.replout')].some(e => e.textContent.trim() === '3')`,
                    { timeout: 30000, label: 'interactive python input prints 3' },
                );
                check('interactive page python can call the vendored library', true);
            } catch (e) {
                check('interactive page python can call the vendored library', false, String(e?.message ?? e));
            }
        } else {
            check('python input is visible after centering', false);
        }
    }

    // Reflection is Python-side but real: the worker can inspect a
    // vendored module through the same vfs snapshot and report callable
    // members/signatures to the page environment.
    if (pyId) {
        const inspection = await driver.eval(
            `(async () => JSON.parse(await __lit.evalClient.pyInspect('${pyId}', [], await __lit.vfsFiles(), 'yaml')))()`,
            true,
        );
        const safeLoad = inspection?.members?.find?.((m) => m.name === 'safe_load');
        check(
            'pyInspect reflects a vendored module member',
            !!safeLoad && safeLoad.kind === 'function',
            JSON.stringify(inspection).slice(0, 300),
        );
    }

    check(
        'no unexpected console errors',
        driver.consoleErrors.filter((e) => !/127\.0\.0\.1:7347|__diff\/health/.test(e)).length === 0,
        driver.consoleErrors.slice(0, 3).join(' | '),
    );
} finally {
    await driver.close();
    closeVite();
}

console.log(`\n${passed} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);
