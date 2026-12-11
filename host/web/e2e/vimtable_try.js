// Const tables vs vim keys: a run of literal consts renders as a
// table, but vim users operate on lines the table hides (counted `G`,
// `dd`, visual selection). While vim keys are on every run renders as
// source; when vim exits the tables return, except the run the caret
// sits in, which defers until the caret leaves. Two cards prove the
// per-editor fan-out, a third card created mid-vim proves create-time.
import { Driver } from './drive.js';
import { serve } from './serve.js';

// The `// head` first line keeps each run off position 0, so an
// untouched editor's caret never counts as inside its run.
const SRC_A = `// head
const speed = 4.0;
const size = 12.0;
fn init() -> int { 0 }
`;
const SRC_B = `// head
const width = 40.0;
const height = 30.0;
fn other() -> int { 1 }
`;
const SRC_C = `// head
const alpha = 1.0;
const beta = 2.0;
fn third() -> int { 2 }
`;

const { base: BASE, close } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const tables = () => ev(`document.querySelectorAll('.cm-consttable').length`);
try {
    await d.boot(BASE, { bundle: true });
    await d.waitFor(`(window.__lit.pages ?? []).length > 0`, { timeout: 120000, label: 'shelf' });
    const page = `vimtable-${Date.now() % 100000}`;
    await ev(`__lit.agentOp('goto', { page: '${page}', create: true })`);
    await d.waitFor(`__lit.doc && __lit.doc.name() === '${page}'`, { timeout: 20000, label: 'fresh page' });

    const ids = await ev(`(() => {
        for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id);
        const a = __lit.doc.addCard(60, 60, 400, 'code', ${JSON.stringify(SRC_A)});
        const b = __lit.doc.addCard(60, 420, 400, 'code', ${JSON.stringify(SRC_B)});
        __lit.doc.dirty();
        __lit.syncCards();
        __lit.kick();
        __lit.cmView(a);
        __lit.cmView(b);
        return { a, b };
    })()`);
    check('test cards created', !!ids?.a && !!ids?.b, JSON.stringify(ids));

    await d.waitFor(`document.querySelectorAll('.cm-consttable').length === 2`, { timeout: 10000, label: 'both runs tabulate' })
        .catch(async () => check('both runs tabulate', false, `count ${await tables()}`));
    check('both runs tabulate', (await tables()) === 2);

    // Vim keys on: every table opens back to source, in every editor.
    await ev(`__lit.toggleVim()`);
    const opened = await d.waitFor(`document.querySelectorAll('.cm-consttable').length === 0`, { timeout: 5000, label: 'tables open under vim' }).catch(() => false);
    check('tables open under vim', !!opened, `count ${await tables()}`);
    const srcVisible = await ev(`(() => {
        const v = __lit.cmView('${ids.a}');
        return [...v.dom.querySelectorAll('.cm-line')].some((l) => l.textContent.includes('const speed'));
    })()`);
    check('const source lines visible under vim', srcVisible === true);

    // A card created while vim is on never forms its table.
    const idc = await ev(`(() => {
        const c = __lit.doc.addCard(500, 60, 400, 'code', ${JSON.stringify(SRC_C)});
        __lit.doc.dirty();
        __lit.syncCards();
        __lit.kick();
        __lit.cmView(c);
        return c;
    })()`);
    await d.waitFor(`__lit.cmView('${idc}')?.dom.querySelectorAll('.cm-line').length > 2`, { timeout: 5000, label: 'third editor mounted' });
    const cTable = await ev(`__lit.cmView('${idc}')?.dom.querySelectorAll('.cm-consttable').length`);
    const cSrc = await ev(`[...__lit.cmView('${idc}').dom.querySelectorAll('.cm-line')].some((l) => l.textContent.includes('const alpha'))`);
    check('card created under vim never tabulates', cTable === 0 && cSrc === true, `tables ${cTable} src ${cSrc}`);

    // Vim off: all three tables form, the carets sit outside the runs.
    await ev(`__lit.toggleVim()`);
    const reformed = await d.waitFor(`document.querySelectorAll('.cm-consttable').length === 3`, { timeout: 5000, label: 'tables return on vim exit' }).catch(() => false);
    check('tables return on vim exit', !!reformed, `count ${await tables()}`);

    // Caret inside a run when vim exits: that run defers, the others
    // tabulate. The deferral ends when the caret leaves the run.
    await ev(`__lit.toggleVim()`);
    await d.waitFor(`document.querySelectorAll('.cm-consttable').length === 0`, { timeout: 5000, label: 'open again' });
    await ev(`(() => {
        const v = __lit.cmView('${ids.a}');
        const at = v.state.doc.toString().indexOf('speed');
        v.dispatch({ selection: { anchor: at } });
        v.focus();
    })()`);
    await ev(`__lit.toggleVim()`);
    await d.waitFor(`document.querySelectorAll('.cm-consttable').length === 2`, { timeout: 5000, label: 'other runs tabulate' }).catch(() => false);
    const deferral = await ev(`(() => {
        const a = __lit.cmView('${ids.a}').dom.querySelectorAll('.cm-consttable').length;
        const b = __lit.cmView('${ids.b}').dom.querySelectorAll('.cm-consttable').length;
        return { a, b, all: document.querySelectorAll('.cm-consttable').length };
    })()`);
    check("caret's run defers on vim exit", deferral?.a === 0 && deferral?.b === 1 && deferral?.all === 2, JSON.stringify(deferral));
    await ev(`(() => {
        const v = __lit.cmView('${ids.a}');
        v.dispatch({ selection: { anchor: v.state.doc.length } });
    })()`);
    const deferred = await d.waitFor(`__lit.cmView('${ids.a}').dom.querySelectorAll('.cm-consttable').length === 1`, { timeout: 5000, label: 'table forms once caret leaves' }).catch(() => false);
    check('table forms once caret leaves', !!deferred, `count ${await tables()}`);

    const errs = (d.consoleErrors ?? []).filter((e) => !/WebGPU|webgpu|favicon|7347|__diff\/health/i.test(e));
    check('no console errors', errs.length === 0, errs.slice(0, 3).join(' | '));
} catch (e) {
    console.log(`  FAIL exception — ${e.message}`);
    if (d.consoleErrors?.length) console.log(`  console: ${d.consoleErrors.slice(0, 5).join(' | ')}`);
    ok = false;
}
await ev(`__lit.vimKeys && __lit.toggleVim()`).catch(() => {});
await d.close();
await close();
console.log(ok ? 'all checks passed' : 'FAILURES');
process.exit(ok ? 0 : 1);
