// A `.memex` file as Nina shows it, for a read-only view outside the app.
//
// The cards come from the app's own chapter parser (`parseChapter`), and
// prose and code cards are typeset by the app's own typesetter (the
// host/typeset-wasm module) under the page's `typePrelude`, the same way
// the app's refreshProse and tools/checkpage.mjs bake them. Code cards go
// through `codeBlockTypst`, the print path's Mimas highlighter, so a code
// card here looks like a code card on a printed page. Data cards are the
// app's `parseTable` model as an HTML table; markdown cards go through
// `marked`, as `mdoc.ts` does.
//
// Nothing here runs a page's program: checks, live values and scenes need
// the eval module and the live page. Those cards show their source and
// say so.
import { parseChapter, type ChapterCard } from '../../../host/web/src/chapter.ts';
import { typePrelude } from '../../../host/web/src/typeprelude.ts';
import { codeBlockTypst } from '../../../host/web/src/linahl.ts';
import { parseTable } from '../../../host/web/src/tablekit.ts';
import { usesLiveEnv, envPrelude } from '../../../host/web/src/liveenv.ts';
import { wbMarkup } from '../../../host/web/src/wbcells.ts';
import { isTapeCard, imageName, imagePayload, imageCardUrl } from '../../../host/web/src/cardpayload.ts';
import { isEditTapeCard } from '../../../host/web/src/edittape.ts';
import { isTriggerCard } from '../../../host/web/src/triggers.ts';
import { marked } from 'marked';
import { containerChapterCards, type LitContainer, type LitPage } from '../../../host/web/src/litcontainer.ts';

/// The typeset module's two calls this view needs.
export interface Typesetter {
    typesetSvg(markup: string, w: number, ink?: string, files?: string): string;
}

/// One card of the page, before or after its bake.
export interface ViewCard {
    i: number;
    kind: string;
    /// what the view shows when there is no bake: the card's source
    source: string;
    /// html for data and markdown cards, made at parse time
    html?: string;
    /// true for cards the typesetter bakes (prose, code)
    typeset: boolean;
    /// a short note under the kind chip ("exercise", "shown as source")
    note?: string;
    /// image cards: their resolved bytes, or why the standalone file cannot resolve them
    image?: { form: string; artifact?: ArtifactRef; unavailable?: string; warning?: string };
    /// container cards: the page they belong to (the first card carries the count)
    page?: { name: string; title?: string; index: number; cards?: number; losses?: string[] };
}

export type ArtifactEncoding = 'utf8' | 'base64';
/// A picture stored in the worker and fetched by chunks, never inline in
/// a `lit.bake` answer. `bytes` is the decoded byte length; chunks carry
/// text in the artifact's encoding.
export interface ArtifactRef {
    id: string;
    mime: string;
    encoding: ArtifactEncoding;
    bytes: number;
    chunks: number;
}
export type ArtifactSink = (text: string, mime: string, encoding?: ArtifactEncoding) => ArtifactRef;

export interface Baked {
    i: number;
    artifact?: ArtifactRef;
    w?: number;
    h?: number;
    error?: string;
}

export type ImageSpec =
    | { form: 'embedded'; mime: string; data: string }
    | { form: 'blob'; token: string }
    | { form: 'url'; url: string }
    | { form: 'path'; path: string }
    | { form: 'name'; name: string };

const IMAGE_PATH = /\.(png|jpe?g|gif|webp|avif|svg)$/i;
/// What an image card can mean in a standalone `.memex` file.
export function imageSpec(text: string): ImageSpec {
    const payload = imagePayload(text);
    if (payload) {
        if (payload.data.startsWith('blob:')) return { form: 'blob', token: payload.data };
        return { form: 'embedded', mime: payload.mime, data: payload.data };
    }
    const url = imageCardUrl(text);
    if (url) return { form: 'url', url };
    const name = imageName(text);
    if (IMAGE_PATH.test(name) && !/^[a-z]+:/i.test(name)) return { form: 'path', path: name };
    return { form: 'name', name };
}

/// The width the app gives a prose card, in pt. The view scales the SVG
/// to its column, so this sets the measure, not the size on screen.
export const CARD_W = 520;
const INK = '#1b1b1b';

const esc = (s: string) => s.replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]!);

const LABEL = /<([\p{L}\p{N}_][\p{L}\p{N}_\-.:]*)>/gu;
const labelsIn = (t: string) => new Set([...t.matchAll(LABEL)].map((m) => m[1]));

/// Kinds the view cannot show without the live page.
const LIVE_KINDS = new Set(['chart', 'widget', 'game', 'geomap', 'metrics', 'notary', 'printproj', 'sheet', 'vfs', 'shell', 'goose']);

function tableHtml(text: string): string {
    const t = parseTable(text);
    if (!t.cols.length) return `<pre class="src">${esc(text)}</pre>`;
    const head = t.cols
        .map((c) => `<th>${esc(c.label)}${c.unit ? ` <span class="unit">${esc(c.unit)}</span>` : ''}</th>`)
        .join('');
    const body = t.rows.map((r) => `<tr>${r.map((v) => `<td>${esc(v)}</td>`).join('')}</tr>`).join('');
    const asks = t.asks.map((a) => `<div class="ask">${esc(a.text)}</div>`).join('');
    const name = t.name ? `<div class="tname">${esc(t.name)}</div>` : '';
    return `${name}<div class="tscroll"><table><thead><tr>${head}</tr></thead><tbody>${body}</tbody></table></div>${asks}`;
}

/// `marked` output with the parts a read-only view must not carry:
/// scripts, inline handlers and `javascript:` links.
export function safeHtml(html: string): string {
    return html
        .replace(/<script[\s\S]*?<\/script>/gi, '')
        .replace(/\son\w+\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)/gi, '')
        .replace(/(href|src)\s*=\s*("|')\s*javascript:[^"']*\2/gi, '$1="#"');
}

/// Chapter cards in reading order, with their bake plan.
export function viewChapter(chapter: ChapterCard[]): ViewCard[] {
    return chapter.map((c, i): ViewCard => {
        const base = { i, kind: c.kind, source: c.text };
        if (c.kind === 'prose') {
            if (isTapeCard(c as never) || isEditTapeCard(c as never) || isTriggerCard(c as never))
                return { ...base, typeset: false, note: 'shown as source' };
            return { ...base, typeset: true };
        }
        if (c.kind === 'code') return c.answer !== undefined ? { ...base, typeset: true, note: 'exercise' } : { ...base, typeset: true };
        if (c.kind === 'data') return { ...base, typeset: false, html: tableHtml(c.text) };
        if (c.kind === 'markdown') return { ...base, typeset: false, html: safeHtml(marked.parse(c.text, { async: false }) as string) };
        if (c.kind === 'image') return { ...base, typeset: false, note: 'image' };
        if (LIVE_KINDS.has(c.kind)) return { ...base, typeset: false, note: 'needs the live page; shown as source' };
        return { ...base, typeset: false, note: 'shown as source' };
    });
}

/// The cards of a `.memex` text, in reading order, with their bake plan.
export function viewCards(text: string): { cards: ViewCard[]; chapter: ChapterCard[] } {
    const chapter = parseChapter(text);
    return { cards: viewChapter(chapter), chapter };
}

/// Bakes the typeset cards of one page. It keeps the page's prelude and
/// a cache by exact Typst input, so an edit re-typesets only the cards
/// it changed.
export class PageBake {
    readonly cards: ViewCard[];
    private readonly chapter: ChapterCard[];
    private readonly base: string;
    private readonly labels: Map<number, Set<string>>;

    constructor(
        text: string,
        private readonly ts: Typesetter,
        private readonly cache: Map<string, Baked> = new Map(),
        private readonly sink?: ArtifactSink,
    ) {
        const v = viewCards(text);
        this.cards = v.cards;
        this.chapter = v.chapter;
        this.base = typePrelude(this.chapter);
        this.labels = new Map(this.cards.filter((c) => c.kind === 'prose' && c.typeset).map((c) => [c.i, labelsIn(c.source)]));
    }

    /// A bake from exact container cards, without a lossy detour through
    /// serializeChapter. This is object construction rather than parsing:
    /// kind and text are already the exported source.
    static fromChapter(chapter: ChapterCard[], ts: Typesetter, cache: Map<string, Baked> = new Map(), sink?: ArtifactSink): PageBake {
        const p = Object.create(PageBake.prototype) as PageBake;
        p.cards = viewChapter(chapter);
        p.chapter = chapter;
        p.base = typePrelude(chapter);
        p.labels = new Map(p.cards.filter((c) => c.kind === 'prose' && c.typeset).map((c) => [c.i, labelsIn(c.source)]));
        p.ts = ts;
        p.cache = cache;
        p.sink = sink;
        return p;
    }

    /// The Typst input for card `i`: what the app's refreshProse sends,
    /// with stand-ins for labels other cards define, so a cross-card
    /// `@ref` is not an error here.
    input(i: number): string {
        const c = this.chapter[i];
        if (c.kind === 'code') return codeBlockTypst(c.text);
        const mine = this.labels.get(i) ?? new Set<string>();
        const foreign = new Set<string>();
        for (const [j, ls] of this.labels) if (j !== i) for (const l of ls) if (!mine.has(l)) foreign.add(l);
        const stand = foreign.size ? [...foreign].map((l) => `#metadata(none)<${l}>`).join('') + '\n' : '';
        const env = usesLiveEnv(c.text) ? envPrelude(null, c.text) : '';
        return this.base + stand + env + wbMarkup(c.text);
    }

    bake(i: number): Baked {
        const key = this.input(i);
        const hit = this.cache.get(key);
        if (hit) return { ...hit, i };
        let out: Baked;
        try {
            const d = JSON.parse(this.ts.typesetSvg(key, CARD_W, INK));
            out = d.error
                ? { i, error: String(d.error) }
                : this.sink
                  ? { i, artifact: this.sink(String(d.svg), 'image/svg+xml', 'utf8'), w: d.w, h: d.h }
                  : { i, error: 'the worker has no picture artifact channel' };
        } catch (e) {
            out = { i, error: e instanceof Error ? e.message : String(e) };
        }
        if (this.cache.size > 400) this.cache.delete(this.cache.keys().next().value!);
        this.cache.set(key, out);
        return out;
    }
}

/// All pages of a multi-page container behind the same small interface the
/// worker uses for one page. Card indexes are global for transport; each
/// page keeps its own prelude, labels and bake cache.
export class ContainerBake {
    readonly cards: ViewCard[] = [];
    private readonly at = new Map<number, { page: PageBake; i: number }>();

    constructor(
        readonly container: LitContainer,
        ts: Typesetter,
        cache: Map<string, Baked> = new Map(),
        sink?: ArtifactSink,
    ) {
        let gi = 0;
        for (const p of container.pages as LitPage[]) {
            const bake = PageBake.fromChapter(containerChapterCards(p), ts, cache, sink);
            for (const local of bake.cards) {
                const card: ViewCard = {
                    ...local,
                    i: gi,
                    page: { name: p.name, ...(p.title !== undefined ? { title: p.title } : {}), index: p.index, ...(local.i === 0 ? { cards: p.cards.length, ...(p.losses ? { losses: p.losses } : {}) } : {}) },
                };
                this.at.set(gi, { page: bake, i: local.i });
                this.cards.push(card);
                gi++;
            }
        }
    }

    bake(i: number): Baked {
        const at = this.at.get(i);
        if (!at) return { i, error: `no container card ${i}` };
        return { ...at.page.bake(at.i), i };
    }
}
