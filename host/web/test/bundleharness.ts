// bundleharness. The shipped bundle loaded in node, for the suites that
// read every page a bundle spec forges (bundlelinks, bundlecompile).
//
// bundle.ts imports vite assets (`?raw`, `?url`, `import.meta.glob`), so
// it loads through a vite SSR server. The three modules that need the
// browser wasm (page.ts, pageforge.ts, media.ts) are stubbed: a builder
// paints a recording Doc instead, and callers read baked `.loro` pages
// separately.

import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createServer } from 'vite';

export const web = join(dirname(fileURLToPath(import.meta.url)), '..');

const STUB: Record<string, string> = Object.fromEntries(
    Object.entries({
        'src/page.ts': 'export class Doc {}',
        'src/pageforge.ts':
            'export const bundlePageId = (n) => "bnd" + n; export const bakedPage = async () => null; export const mintPage = async () => null;',
        'src/media.ts': 'export const storeBytes = () => "blob:stub";',
        // vite hands windows ids forward-slashed; key the map the same way
    }).map(([k, v]) => [resolve(web, k).replaceAll('\\', '/'), v]),
);
// The mimas sibling checkout's std source, imported ?raw by ninabook —
// ?raw never reaches `load`, so it's a virtual module instead.
const VIRT = '\0stub:';
const VIRT_SRC: Record<string, string> = { [`${VIRT}approx.lina`]: 'export default "";' };
export const server = await createServer({
    root: web,
    logLevel: 'silent',
    appType: 'custom',
    server: { middlewareMode: true, hmr: false, watch: null },
    optimizeDeps: { noDiscovery: true, include: [] },
    plugins: [
        {
            name: 'stub-wasm',
            enforce: 'pre',
            resolveId: (source: string) => (source.includes('approx.lina') ? `${VIRT}approx.lina` : null),
            load: (id: string) =>
                VIRT_SRC[id] ??
                STUB[
                    id.split('?')[0]
                        .replaceAll('\\', '/')
                        // out-of-root files resolve as /@fs/<abs path>
                        .replace(/^\/@fs/, '')
                        .replace(/^\/+(?=[A-Za-z]:\/)/, '')
                ],
        },
    ],
});
// Builders fetch media/index.json and remote clips. Offline here: a miss.
(globalThis as { location?: unknown }).location = { href: 'http://localhost/' };
globalThis.fetch = (async () => new Response(null, { status: 404 })) as typeof fetch;

export type Text = { content: string; x: number; y: number };
export type Card = {
    id: string;
    kind: string;
    text: string;
    x: number;
    y: number;
    w: number;
    h: number;
    hidden?: boolean;
    internal?: boolean;
    script?: string;
    props?: Record<string, string>;
};

/// The Doc surface the builders touch, recording what they write.
export function recorder() {
    let n = 0;
    const texts: Text[] = [];
    const cards: Card[] = [];
    const meta = new Map<string, string>();
    // seeded ink (inkseed.ts): a page that ships strokes writes them here
    const strokes: unknown[] = [];
    const d = {
        page: {
            metaSet: (k: string, v: string) => void meta.set(k, v),
            metaGet: (k: string) => meta.get(k),
            capsAdd: () => `cap${n++}`,
            addStrokes: (_layer: string, json: string) => void strokes.push(...(JSON.parse(json) as unknown[])),
        },
        strokes: () => strokes,
        layers: () => [{ id: 'canvas' }],
        upsertText: (t: Text) => void texts.push({ content: t.content, x: t.x, y: t.y }),
        texts: () => texts.map((t, i) => ({ ...t, id: `t${i}` })),
        removeText: () => {},
        addCard: (x: number, y: number, w: number, kind: string, text: string) => {
            const id = `c${n++}`;
            cards.push({ id, kind, text, x, y, w, h: 0 });
            return id;
        },
        setCardRect: (id: string, _x: number, _y: number, _w: number, h: number) => {
            const c = cards.find((c) => c.id === id);
            if (c) c.h = h;
        },
        // HC2: a card's own script, properties, and paint visibility
        // (bundle.ts seeds them).
        setCardScript: (id: string, script: string) => {
            const c = cards.find((c) => c.id === id);
            if (c) c.script = script;
        },
        setCardProp: (id: string, k: string, v: string | null) => {
            const c = cards.find((c) => c.id === id);
            if (c) c.props = { ...(c.props ?? {}), ...(v == null ? {} : { [k]: v }) };
        },
        setCardHidden: (id: string, hidden: boolean) => {
            const c = cards.find((c) => c.id === id);
            if (c) c.hidden = hidden;
        },
        setCardInternal: (id: string, internal: boolean) => {
            const c = cards.find((c) => c.id === id);
            if (c) c.internal = internal;
        },
        cards: () => cards,
        deleteCard: (id: string) => {
            const i = cards.findIndex((c) => c.id === id);
            if (i >= 0) cards.splice(i, 1);
        },
        setName: () => {},
        dirty: () => {},
        flush: () => {},
    };
    return { d, texts, cards, meta };
}
