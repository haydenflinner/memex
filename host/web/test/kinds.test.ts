// node test/kinds.test.ts. H9: the kind table (`host/kinds.json`,
// `src/kinds.ts`) gives the same answers the hand-kept lists gave: the
// height estimate for every kind, the phone-flow sets, the boot classes,
// the code and eager kinds, the watch list, the colours and the dropdown.
// `md` is now one kind with `markdown` (an alias), on purpose.
// It loads through a vite SSR server: cardsize.ts imports without
// extensions.
// r[verify page.kind.table]
// r[verify page.kind.alias]
// r[verify page.kind.default-face]
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createServer } from 'vite';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
let fails = 0;
const ok = (name: string, cond: boolean, detail = '') => {
    console.log(`${cond ? 'ok  ' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) fails++;
};
const same = (a: Iterable<string>, b: Iterable<string>) => {
    const x = [...new Set(a)].sort(), y = [...new Set(b)].sort();
    return JSON.stringify(x) === JSON.stringify(y) ? '' : `${JSON.stringify(x)} vs ${JSON.stringify(y)}`;
};

const server = await createServer({
    root: web,
    logLevel: 'silent',
    appType: 'custom',
    server: { middlewareMode: true, hmr: false, watch: null },
    optimizeDeps: { noDiscovery: true, include: [] },
});
try {
    const K = await server.ssrLoadModule('/src/kinds.ts');
    const { estCardHeight } = await server.ssrLoadModule('/src/cardsize.ts');
    const { widgetSpec } = await server.ssrLoadModule('/src/widgetkit.ts');
    const { levelSpec } = await server.ssrLoadModule('/src/levelkit.ts');
    const { dataCardUrl, zarrCardRef } = await server.ssrLoadModule('/src/datakit.ts');
    const { DOC_SOURCES, docRef } = await server.ssrLoadModule('/src/mdoc.ts');
    const { codeSketchMarks } = await server.ssrLoadModule('/src/sketchbox.ts');

    // The estimate before the table, kept verbatim as the reference.
    function oldHeight(kind: string, text: string): number {
        if (kind === 'container') return 110;
        // `slide` frames are a 16:9 stage (present.ts).
        if (kind === 'slide') return 720;
        // `world` cards are a 3D viewport, taller than the usual frame.
        if (kind === 'world') return 560;
        // `fight` cards are the soft-body arena, a touch shallower.
        if (kind === 'fight') return 460;
        // `gem`, the showcase scene, same tall viewport.
        if (kind === 'gem') return 620;
        // `sim` cards show the sweep header + a grid of state tiles.
        if (kind === 'sim') return 236;
        // video cards are a 4:3-ish player + the caption bar.
        if (kind === 'video') return 260;
        // a `file` card shows its PDF, a page's proportions.
        if (kind === 'file') return 640;
        // `model` and `cad` cards are turntable viewports.
        if (kind === 'model' || kind === 'cad') return 300;
        // a `web` card is an inert stub now (replay removed, docs/devlog/removed.md).
        if (kind === 'web') return 80;
        // a `frame` card is a live embedded page — a game or a tool wants
        // a working viewport, not a thumbnail.
        if (kind === 'frame') return 560;
        // a `game` card is the dock the running display lands on.
        if (kind === 'game') return 560;
        // a `handwriting` card is an ink canvas + the read line.
        if (kind === 'handwriting') return 190;
        // a `flip` card is canvas + frame strip + transport.
        if (kind === 'flip') return 250;
        // A `// simtape` card is lanes + scrubber, tape lines would
        // typeset tall, but the card never renders them.
        if (kind === 'prose' && text.trimStart().startsWith('// simtape')) return 330;
        // log rows are taller than source lines, inputs + echo outputs
        if (kind === 'repl' || kind === 'shell' || kind === 'python')
            return 110 + text.split('\n').length * 44;
        // A `bot` card reads like code until mounted; its draw-mode
        // self is just the badge chip.
        if (kind === 'bot') return 44 + text.split('\n').length * 26;
        // A chat window: log + input, fixed working height.
        if (kind === 'chat') return 300;
        // Prompt card: composer + optional reply.
        if (kind === 'prompt') return 220;
        // A word from our sponsors: banner + creative + the mute row.
        if (kind === 'sponsor') return 110;
        // A storefront row: for-sale tag, desc, price, buy.
        if (kind === 'sale') return 120;
        // The market console: a header plus order rows (scrolls inside).
        if (kind === 'orders') return 160;
        // workbook cells (wbkit.ts): `mcq` is question + one row per option,
        // `answer` is question + a write box.
        if (kind === 'mcq')
            return 96 + text.split('\n').filter((l) => /^[a-z]\)\s/.test(l)).length * 34;
        if (kind === 'answer') return 180;
        // a `js` card reads like code in edit mode; its draw-mode self is
        // whatever `init`/`view` mounts — the source height is the honest
        // estimate.
        if (kind === 'code' || kind === 'cpp' || kind === 'goose' || kind === 'chart' || kind === 'js')
            return (
                44 +
                text.split('\n').length * (kind === 'chart' ? 22 : 26) +
                // a `/// sketch` marker's line is already counted — add the
                // slot it mounts under the code, minus that row
                codeSketchMarks(text).reduce((a, s) => a + s.height - 26 + 20, 0)
            );
        if (kind === 'widget') {
            const s = widgetSpec(text);
            return s?.kind === 'form' ? 48 + s.fields.length * 32 + (s.target ? 34 : 0) : 52;
        }
        // a `level` card is grid*tile px of map + the palette/tool row
        if (kind === 'level') {
            const s = levelSpec(text);
            return Math.max(1, s.grid.length) * s.tile + 56;
        }
        if (kind === 'data') {
            const rows = Math.max(0, text.split('\n').length - 1);
            // a remote card's frame is the url line + a JSON head,
            // taller than its handful of text lines suggests
            // 0b966c7f5 made the frame taller (144 base, 28 px a row) to stop first-load overlaps
            return (dataCardUrl(text) ?? zarrCardRef(text) ? 210 : 0) + 144 + Math.min(rows, 14) * 28 + (rows > 14 ? 24 : 0);
        }
        // a `sheet` card is a scrolled viewport, fixed working height
        // regardless of how big the workbook inside is
        if (kind === 'sheet') return 480;
        if (kind === 'markdown') {
            // md wraps like prose; `#` heads run taller, ``` fences
            // are literal lines, a `doc:` ref is the whole bundled doc
            const ref = docRef(text);
            const t = ref ? (DOC_SOURCES.get(ref) ?? '') : text;
            let h = 20,
                para = 0,
                fence = false;
            const flush = () => {
                if (para > 0) h += Math.ceil(para / 110) * 21;
                para = 0;
            };
            for (const line of t.split('\n')) {
                if (line.startsWith('```')) {
                    flush();
                    fence = !fence;
                } else if (fence) h += 20;
                else if (/^#{1,4}\s/.test(line)) {
                    flush();
                    h += 38;
                } else if (!line.trim()) flush();
                else para += line.length + 1;
            }
            flush();
            return h;
        }
        // prose: the typesetter soft-wraps single newlines into
        // paragraphs, so count wrapped lines per paragraph, one raw
        // line is not one rendered line
        let h = 20;
        let para = 0;
        const flush = () => {
            if (para > 0) h += Math.ceil(para / 110) * 21;
            para = 0;
        };
        for (const line of text.split('\n')) {
            if (line.startsWith('=')) {
                flush();
                h += 36;
            } else if (!line.trim()) flush();
            else para += line.length + 1;
        }
        flush();
        return h;
    }


    const texts = ['', 'a\nb\nc', '// simtape\nx', '## H\n\nhi', 'a) one\nb) two\nq', 't\nh\n1\n2', '= T\n\nhi', 'x\n/// sketch 80\ny'];
    const kinds = [...K.KIND_DEFS.map((k: { id: string }) => k.id), 'unknown-kind'];
    // Kinds that came after the table. The old match never knew them, so
    // each one is checked against the height its row gives. A new kind
    // goes here and in each set below that its row joins.
    const ADDED_HEIGHT: Record<string, (t: string) => number> = {
        webkey: () => 330, // bf25cc40a
        venture: () => 330, // bf25cc40a
        device: () => 116, // 354f3e5f1
        geomap: () => 420, // a7b122bba
        proof: (t) => 44 + t.split('\n').length * 22, // 86520d3c1
        glasses: () => 330, // 2bbbbded8
        voxel: () => 640, // 6ef2cf859
        printproj: () => 560, // 8107a2e0b
        livecards: () => 716, // ae7df5b70
        vision: () => 560,
        metrics: () => 560, // 1093788d7
        notary: () => 900, // 26b3c9e97
        text: (t) => 44 + t.split('\n').length * 26,
        tty: () => 430, // 04964ab78 — the face is a fixed-height terminal grid
        bento: (t) => 44 + t.split('\n').length * 26, // ed871fec8
    };
    let diffs: string[] = [];
    for (const k of kinds) {
        if (k === 'button' || k === 'field') continue; // new with the table
        const want = ADDED_HEIGHT[k] ?? ((t: string) => oldHeight(k, t));
        for (const t of texts) if (estCardHeight(k, t) !== want(t)) diffs.push(`${k} ${JSON.stringify(t)}: ${estCardHeight(k, t)} vs ${want(t)}`);
    }
    ok('estCardHeight answers what the old match answered, every kind', diffs.length === 0, diffs.slice(0, 12).join('; '));
    ok('md is markdown now (it was prose)', estCardHeight('md', '## H\n\nhi') === oldHeight('markdown', '## H\n\nhi'));

    const d = (want: string[], got: Iterable<string>, name: string) => { const e = same(got, want); ok(name, !e, e); };
    d(['goose', 'proof', 'spawn', 'paper', 'eye', 'layout', 'container', 'bento'], K.FLOW_HIDE_SET, 'FLOW_HIDE');
    d(['code', 'cpp', 'repl', 'shell', 'python'], K.FLOW_SOURCE_SET, 'FLOW_SOURCE');
    // Each set is the hand-kept list, then the kinds added since (see ADDED_HEIGHT).
    d(['widget', 'data', 'md', 'markdown', 'chat', 'form', 'table', 'mcq', 'answer', 'vfs', 'sheet', 'sim',
        'webkey', 'venture', 'geomap', 'printproj', 'livecards', 'vision', 'metrics', 'notary', 'tty'], K.FLOW_NATIVE_SET, 'FLOW_NATIVE');
    d(['prose|sprite|audio|video|frame|image|plate|handwriting|flip|portal|container|spawn|slide|world|fight|gem|model|chart|code|markdown|data|js|table|seq|link|canvas|game|text'.split('|'),
        'device', 'geomap', 'speech', 'voxel', 'printproj', 'livecards', 'vision'].flat(), K.BOOT_KINDS, 'boot classes');
    d(['code', 'cpp', 'goose', 'repl', 'shell', 'python', 'spawn', 'bento'], K.CODE_KIND_SET, 'CODE_KINDS');
    d(['code', 'goose', 'cpp', 'bento'], K.EAGER_KIND_SET, 'EAGER_KINDS');
    // The comic lettering kinds (36f507ce7) typeset like prose and are watched.
    d(['prose', 'markdown', 'md', 'speech', 'thought', 'caption', 'shout'], K.WATCH_KIND_SET, 'WATCH_KINDS (+ md)');
    d(['data', 'chart', 'table', 'repl', 'shell', 'python', 'sim', 'game', 'world', 'live', 'widget', 'portal', 'cpp', 'goose',
        'glasses', 'voxel', 'tty', 'bento'], K.PULL_KIND_SET, 'FULL_PULL_KINDS');
    // 13 hand-kept colours (with md), plus 13 from the added kinds.
    ok('KIND_COLORS', K.KIND_COLOR.code === '#31456b' && K.KIND_COLOR.video === '#31556b' && K.KIND_COLOR.md === '#5a5648' && Object.keys(K.KIND_COLOR).length === 26,
        `${Object.keys(K.KIND_COLOR).length} colours`);
    d(['code', 'prose', 'data', 'chart', 'image', 'sheet', 'speech', 'glasses'], K.MAIN_KIND_IDS, 'main dropdown kinds');
    // A group's place is its first row in the table: comic and print rows
    // sit above media, objects (geomap) above languages, people at the end.
    const groups = K.MORE_KIND_GROUPS.map((g: { label: string }) => g.label).join('|');
    ok('more groups keep their order', groups === 'more: comic|more: print|more: media|more: objects|more: languages|more: assistant|more: layout|more: games and worlds|more: money|more: people', groups);
    ok('canonicalKind md → markdown', K.canonicalKind('md') === 'markdown' && K.canonicalKind('code') === 'code');
    ok('default face: field and unknown kinds (button is the kit\'s); not code', K.hasDefaultFace('button') && !K.isTableKind('button') && K.hasDefaultFace('field') && K.hasDefaultFace('pedal') && !K.hasDefaultFace('code') && !K.hasDefaultFace('md'));
    ok('memo/poster default to text for an unknown kind', (K.kindDef('pedal').memo ?? 'text') === 'text' && K.kindDef('markdown').memo === 'text' && K.kindDef('container').memo === 'skip');
} finally {
    await server.close();
}
console.log(fails ? `\n${fails} failed` : '\nall ok');
process.exit(fails ? 1 : 0);
