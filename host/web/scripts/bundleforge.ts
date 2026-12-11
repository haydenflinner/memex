// Forged bundle pages, headless and lazy. A `use "pagerank-paper"`
// line names a page that exists only as a bundle spec chapter — no
// loose `.memex`/`.lina` answers it. The live desk mints the page from
// bundle.ts; here the same spec builders run in the harness's
// recording Doc, so pair/litscan resolve exactly what the app splices.
//
// Booting the vite SSR server costs seconds, so it happens on the
// first name loose resolution cannot answer, once per forger. Loose
// files stay ahead in the resolution order (warmedResolver, pagesrc.ts)
// and a page with no forged includes never pays.
//
// The resolution mirrors bundlecompile: full lowercase name first,
// then the leaf (`use "pagerank-paper"` finds `pagerank/pagerank-paper`),
// first spec wins. What splices in is the page's OWN source — the code
// cards' concat in canonical order — the same source fetchPageSource
// reads in the app.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { leafOf } from '../src/shelves.ts';

type Spec = { name: string; url?: string; build?: (d: unknown, ctx: unknown) => unknown };
/// The PageHandle surface forging uses — passed in so this module never
/// double-initializes the wasm the caller already loaded.
type Handles = {
    empty(): { addCard(x: number, y: number, w: number, kind: string, text: string): number; setCardRect(id: number, x: number, y: number, w: number, h: number): void; source(): string };
    load(bytes: Uint8Array): { cardsJson(): string };
};

export interface Forger {
    /// The forged page's own source for `name` (full or leaf), or null
    /// when no bundle spec answers it. Boot failures answer null too —
    /// a missing include is the same verdict loose resolution gives.
    resolve(name: string): Promise<string | null>;
    /// Close the vite server when it booted. Safe to call either way.
    close(): Promise<void>;
}

export function createForger(PageHandle: Handles): Forger {
    let boot: Promise<{ specs: Spec[]; recorder: () => { d: unknown; cards: { x: number; y: number; w: number; h?: number; kind: string; text: string }[] }; server: { close(): Promise<void> }; web: string }> | null = null;
    const cache = new Map<string, string | null>();

    const load = () =>
        (boot ??= (async () => {
            const harness = await import('../test/bundleharness.ts');
            const bundle = await harness.server.ssrLoadModule('/src/bundle.ts');
            return { specs: bundle.bundleSpecs() as Spec[], recorder: harness.recorder, server: harness.server, web: harness.web };
        })());

    return {
        async resolve(name) {
            const key = name.toLowerCase();
            if (cache.has(key)) return cache.get(key)!;
            let out: string | null = null;
            try {
                const { specs, recorder, web } = await load();
                const byLeaf = new Map<string, Spec>();
                for (const s of specs) if (!byLeaf.has(leafOf(s.name.toLowerCase()))) byLeaf.set(leafOf(s.name.toLowerCase()), s);
                const spec =
                    specs.find((s) => s.name.toLowerCase() === key) ??
                    (key.includes('/') ? undefined : byLeaf.get(key));
                if (spec) {
                    let cards: { x: number; y: number; w: number; h?: number; kind: string; text: string }[];
                    if (spec.url) {
                        const h = PageHandle.load(new Uint8Array(readFileSync(join(web, spec.url.split('?')[0]))));
                        cards = JSON.parse(h.cardsJson());
                    } else {
                        const r = recorder();
                        await spec.build!(r.d, { paperW: 1600 });
                        cards = r.cards;
                    }
                    // the card order and the code concat a real page gives
                    const h = PageHandle.empty();
                    for (const c of cards) {
                        const id = h.addCard(c.x, c.y, c.w, c.kind, c.text);
                        if (c.h) h.setCardRect(id, c.x, c.y, c.w, c.h);
                    }
                    out = h.source();
                }
            } catch {
                out = null;
            }
            cache.set(key, out);
            return out;
        },
        async close() {
            if (boot) await (await boot).server.close().catch(() => {});
        },
    };
}
