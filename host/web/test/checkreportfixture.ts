import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { EditorState } from '@codemirror/state';
import { createServer, type Plugin } from 'vite';
import type { CheckMark } from '../src/covgutter.ts';
import type { CheckReport } from '../src/page.ts';

type Card = { id: string; kind: string; text: string };

const appDir = fileURLToPath(new URL('../src/app/', import.meta.url)).replaceAll('\\', '/');
const web = fileURLToPath(new URL('../', import.meta.url)).replaceAll('\\', '/');
const stubs: Record<string, string> = {
    'state/app.svelte.ts': 'export const app = {}',
    'state/ide.svelte.ts': 'export const ide = { specDrift: [] }',
    // desk.svelte reaches graph -> atlas -> fullglue -> the whole app; checks reads only pageName.
    'state/desk.svelte.ts': "export const desk = { pageName: 'lesson' }",
    // checks reaches CodeMirror's effects through the runtime bridge the editor registers.
    'cmbridge.gen.ts': "import { setChecks } from '../covgutter.ts'; export const cmRt = () => ({ setChecks });",
    'state/rt.svelte.ts': 'export const rt = {}',
    'gpugate.ts': 'export const checkKey = (r) => r.name',
    'usepins.ts': 'export const specStamp = () => {}',
    'prose.ts': 'export const input = {}; export const evalChecks = () => input.report',
    'pages.ts': 'export const gotoPage = () => {}',
    'bakes.ts': 'export const pageIdFor = () => {}',
    '../shipstamp.ts': 'export const shipOf = () => {}, shipFingerprint = () => {}',
    'compile.ts': `
        export const input = { own: 'code', foreign: [] }, includeOnly = () => false;
        export const compileSource = () => ({ ...input, gen: [], errors: [], missing: [] });
        export const markCompileError = () => {}, markCompileWarnings = () => {};
        export const foreignOwner = (foreign, line) => foreign.findLast(f => f.start <= line);
        export const fx = [], execFxAt = (id, pos) => fx.push([id, pos]), flushExecFx = () => {};
    `,
};

export async function checkReportFixture(plugins: Plugin[] = []) {
    const server = await createServer({
        configFile: false,
        root: web,
        logLevel: 'silent',
        resolve: {
            alias: {
                'literate-wasm-lite': resolve(web, '../wasm/pkg-lite/literate_wasm.js'),
            },
        },
        server: { middlewareMode: true, watch: null, ws: false },
        plugins: [
            ...plugins,
            {
                name: 'check-report-fixture',
                load(id) {
                    const norm = id.split('?')[0].replaceAll('\\', '/').replace(/^\/@fs/, '').replace(/^\/+(?=[A-Za-z]:\/)/, '');
                    const path = norm.startsWith(appDir) ? norm.slice(appDir.length) : norm === `${web}src/shipstamp.ts` ? '../shipstamp.ts' : '';
                    return stubs[path];
                },
            },
        ],
    });
    const load = (id: string) => server.ssrLoadModule(`/src/${id}.ts`);
    const [{ runChecks }, { app }, { rt }, { cardViews }, { setChecks }, { setSyntaxStyle, toView }, { fx, input: compile }, { input: evalInput }] =
        await Promise.all(['app/checks', 'app/state/app.svelte', 'app/state/rt.svelte', 'app/cardreg', 'covgutter', 'syntaxview', 'app/compile', 'app/prose'].map(load));
    const marks = new Map<string, CheckMark[]>();
    function mount(cards: Card[], style: 'braces' | 'indent' = 'braces') {
        setSyntaxStyle(style);
        app.cards = cards;
        app.doc = { id: 'lesson', name: () => 'lesson', source: () => cards.map((c) => c.text).join('\n'), page: { metaGet: () => undefined } };
        Object.assign(rt, { ownPad: 0, ownSegLines: [], hasWidgets: false });
        cardViews.clear();
        marks.clear();
        for (const { id, kind, text } of cards) {
            const state = EditorState.create({ doc: toView(text, kind) });
            cardViews.set(id, { state, dispatch: ({ effects }: { effects: { is(type: unknown): boolean; value: CheckMark[] | null } }) => {
                if (!effects.is(setChecks)) return;
                if (effects.value) marks.set(id, effects.value);
                else marks.delete(id);
            } });
        }
    }
    function report(report: CheckReport, foreign: { start: number; page: string }[] = [], own = 'code') {
        evalInput.report = report;
        Object.assign(compile, { foreign, own });
        fx.length = 0;
        return runChecks();
    }
    return { app, rt, server, marks, fx: fx as [string, number][], mount, report };
}
