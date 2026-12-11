import assert from 'node:assert/strict';
import { registerHooks } from 'node:module';
import test from 'node:test';

const card = { id: 'answer', kind: 'code', text: 'check 1 == 1' };
const app = {
    doc: { name: () => 'exercise', source: () => card.text, page: { metaGet: () => undefined } },
    cards: [card],
    reportStale: true,
    report: { compileError: null, summary: 'previous report', results: [] },
};
const previousReport = app.report;
const report = {
    compileError: null,
    summary: '1/1 checks ok',
    results: [{ name: 'answer', line: 1, left: '1', right: '1', ok: true }],
};
const compile = (own = card.text) => ({ src: own, own, foreign: [], missing: [], errors: [], gen: [], cppDiags: [] });
let assemble = async () => compile();
let evaluate = async (_source: string) => report;
const events: string[] = [];
const noop = () => {};
const rt = { hasWidgets: false, widgetLinked: {} };

const dependencies: Record<string, Record<string, unknown>> = {
    '../page': {},
    '../syntaxview': { viewLineOf: noop },
    '../syntaxcore.gen.ts': { viewLineOf: noop },
    './cmbridge.gen.ts': { cmRt: () => ({ setChecks: {} }) },
    '../covgutter': { setChecks: {} },
    './cardreg': { cardViews: new Map() },
    './state/app.svelte': { app },
    './state/desk.svelte': { desk: { pageName: 'exercise' } },
    './state/ide.svelte': { ide: { specDrift: [] } },
    './state/rt.svelte': { rt },
    './gpugate': { checkKey: () => 'answer' },
    './usepins': { specStamp: noop },
    './prose': { evalChecks: (src: string) => evaluate(src), debounceLive: noop },
    './pages': { gotoPage: noop },
    './compile': {
        compileSource: () => assemble(),
        includeOnly: () => false,
        markCompileError: noop,
        markCompileWarnings: noop,
        foreignOwner: noop,
        execFxAt: noop,
        flushExecFx: noop,
    },
    './tables': { cardLineSpans: () => [], jumpToLine: noop },
    './bakes': { pageIdFor: noop },
    '../shipstamp': { shipOf: noop, shipFingerprint: noop },
    './events': { emit: (event: string) => events.push(event) },
};

// checks.ts and widgetlink.ts re-export their ejected .gen.ts twins, which hold the imports.
const checksUrl = new URL('../src/app/checks.gen.ts', import.meta.url).href;
const widgetLinkUrl = new URL('../src/app/widgetlink.gen.ts', import.meta.url).href;
const mocks = new Map(Object.entries(dependencies).map(([path, exports]) => [
    path,
    `data:text/javascript,${encodeURIComponent(
        `import { dependencies } from '${import.meta.url}';\n` +
        Object.keys(exports).map((name) => `export const ${name} = dependencies[${JSON.stringify(path)}].${name};`).join('\n'),
    )}`,
]));
export { dependencies };

async function loadChecks() {
    const hooks = registerHooks({
        resolve(specifier, context, nextResolve) {
            if (context.parentURL === checksUrl && (specifier === './widgetlink' || specifier === './widgetlink.gen.ts'))
                return { url: widgetLinkUrl, shortCircuit: true };
            if (context.parentURL === widgetLinkUrl && specifier === '../widgetkit')
                return nextResolve('../widgetkit.ts', context);
            const url = (context.parentURL === checksUrl || context.parentURL === widgetLinkUrl) && mocks.get(specifier);
            return url ? { url, shortCircuit: true } : nextResolve(specifier, context);
        },
    });
    const [{ runChecks }, { applySetLink }] = await Promise.all([
        import('../src/app/checks.gen.ts'),
        import('../src/app/widgetlink.gen.ts'),
    ]).finally(() => hooks.deregister());
    return { runChecks, applySetLink };
}

test('an in-flight verdict cannot replace the report after a same-page edit', async () => {
    const { runChecks } = await loadChecks();
    const started = Promise.withResolvers<string>();
    const reply = Promise.withResolvers<typeof report>();
    evaluate = (src) => {
        started.resolve(src);
        return reply.promise;
    };
    const run = runChecks();
    assert.equal(await started.promise, 'check 1 == 1');
    card.text = 'check 1 == 2';
    app.reportStale = true;
    reply.resolve(report);
    await run;

    assert.equal(app.reportStale, true, 'the verdict predates the edit');
    assert.equal(app.report, previousReport);
    assert.deepEqual(events, []);

    evaluate = async (src) => {
        assert.equal(src, 'check 1 == 2');
        return { ...report, summary: '0/1 checks ok', results: [{ ...report.results[0], ok: false }] };
    };
    await runChecks();
    assert.equal(app.reportStale, false, 'a verdict for the edited source is current');
    assert.equal(app.report.summary, '0/1 checks ok');
    assert.deepEqual(events, ['compiled', 'checks-done']);
});

test('an edit during source assembly cannot clear the stale report on the no-code path', async () => {
    const { runChecks } = await loadChecks();
    app.report = previousReport;
    app.reportStale = true;
    card.text = '';
    const compiled = compile();
    const reply = Promise.withResolvers<typeof compiled>();
    assemble = () => reply.promise;
    const run = runChecks();
    card.text = 'check 1 == 1';
    app.reportStale = true;
    reply.resolve(compiled);
    await run;

    assert.equal(app.reportStale, true, 'the empty source predates the edit');
    assert.equal(app.report, previousReport);
});

test('an unmatched link preset does not discard the opening check verdict', async () => {
    const { runChecks, applySetLink } = await loadChecks();
    app.report = previousReport;
    app.reportStale = true;
    card.text = 'check 1 == 2';
    assemble = async () => compile();
    evaluate = async () => ({ ...report, summary: '0/1 checks ok', results: [{ ...report.results[0], ok: false }] });

    const run = runChecks();
    assert.deepEqual(applySetLink({ missing: '3' }), []);
    await run;

    assert.equal(app.reportStale, false, 'the unmatched preset did not change the checked source');
    assert.equal(app.report.summary, '0/1 checks ok');
});
