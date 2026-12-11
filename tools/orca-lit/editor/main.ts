// The read-only Nina view of a `.memex` file. The frame holds no Nina code:
// it sends the text to the plugin's worker, which parses it with the app's
// chapter parser and typesets prose and code with the app's typesetter,
// and it lays the cards out down one column, as the app's reading view
// stacks a chapter. Editing stays in Orca's Source view.
import type { ArtifactRef, Baked, ViewCard } from '../src/protocol.ts';

const PART = 15000; // characters: three bytes each stays under the 64 KiB message cap

const style = document.createElement('style');
style.textContent = `
:root { --nina: #9f0f80; --paper: #ffffff; --paper-ink: #1b1b1b; }
@supports (color: oklch(50% 0.2 340)) { :root { --nina: oklch(48% 0.22 340); } }
html.dark { --nina: oklch(74% 0.19 340); --paper: #17151a; --paper-ink: #e8e6ea; }
* { box-sizing: border-box; }
body { margin: 0; background: var(--orca-background); color: var(--orca-foreground);
  font: 13px/1.45 var(--orca-font-sans, system-ui, sans-serif); }
header { position: sticky; top: 0; z-index: 2; display: flex; align-items: baseline; gap: 10px;
  padding: 8px 16px; background: var(--orca-background); border-bottom: 1px solid var(--orca-border); }
header b { color: var(--nina); letter-spacing: .02em; }
header .meta { color: var(--orca-muted-foreground); font-size: 12px; }
header .bar { flex: 1; }
main { max-width: 780px; margin: 0 auto; padding: 18px 16px 64px; display: flex; flex-direction: column; gap: 14px; }
.card { position: relative; background: var(--paper); color: var(--paper-ink); border-radius: 6px;
  border: 1px solid var(--orca-border); padding: 14px 16px; overflow: hidden; }
.card .chip { position: absolute; top: 6px; right: 8px; font: 600 10px/1 var(--orca-font-sans, sans-serif);
  text-transform: uppercase; letter-spacing: .08em; color: var(--orca-muted-foreground); }
.card .chip i { font-style: normal; font-weight: 400; text-transform: none; letter-spacing: 0; margin-left: 6px; }
.card.prose { border-color: transparent; }
.card.code { padding: 6px 8px; }
.pic svg { display: block; width: 100%; height: auto; }
html.dark .pic svg { filter: invert(.92) hue-rotate(180deg); }
.pic.pending pre.src { opacity: .45; }
.imagebox img { display: block; max-width: 100%; height: auto; border-radius: 3px; }
.imgnote { margin-top: 5px; font-size: 11px; color: var(--orca-muted-foreground); }
.imgnote.warn { color: var(--orca-destructive); }
.pagehead { margin: 18px 0 -6px; padding-bottom: 6px; border-bottom: 1px solid var(--orca-border); }
.pagehead b { display: block; color: var(--nina); font-size: 16px; }
.pagehead span { display: block; color: var(--orca-muted-foreground); font-size: 11px; }
pre.src { margin: 0; white-space: pre-wrap; word-break: break-word; font: 12px/1.5 var(--orca-font-mono, ui-monospace, monospace); }
.err { margin: 0 0 8px; padding: 6px 8px; border-left: 3px solid var(--orca-destructive); font-size: 12px;
  color: var(--orca-foreground); background: color-mix(in srgb, var(--orca-destructive) 8%, transparent); white-space: pre-wrap; }
.tname { font-weight: 600; margin-bottom: 6px; }
.tscroll { overflow-x: auto; }
table { border-collapse: collapse; font: 12px/1.4 var(--orca-font-mono, ui-monospace, monospace); }
th, td { text-align: left; padding: 3px 10px 3px 0; border-bottom: 1px solid color-mix(in srgb, var(--paper-ink) 14%, transparent); vertical-align: top; }
th { font-weight: 600; } th .unit { font-weight: 400; opacity: .6; }
.ask { margin-top: 6px; font: 12px var(--orca-font-mono, monospace); opacity: .8; }
.md :first-child { margin-top: 0; } .md :last-child { margin-bottom: 0; }
.md a, .pic a { color: var(--nina); }
.empty { color: var(--orca-muted-foreground); text-align: center; padding: 40px; }
`;
document.head.append(style);
const header = document.createElement('header');
header.innerHTML = `<b>Nina</b><span class="meta" id="count"></span><span class="bar"></span><span class="meta" id="state"></span>`;
const main = document.createElement('main');
document.body.append(header, main);
const count = header.querySelector('#count')!;
const state = header.querySelector('#state')!;

const esc = (s: string) => s.replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]!);

/// An SVG string from the typesetter as a node: parsed, never run.
/// Typeset pictures stay inline so their document links still work;
/// scripts, foreignObject, event handlers and javascript URLs are removed
/// before the node enters the sandboxed frame.
function svgNode(svg: string): Element | null {
    const doc = new DOMParser().parseFromString(svg, 'image/svg+xml');
    const el = doc.documentElement;
    if (el.nodeName !== 'svg') return null;
    el.querySelectorAll('script, foreignObject').forEach((n) => n.remove());
    el.querySelectorAll('*').forEach((n) => {
        for (const a of [...n.attributes]) {
            const v = a.value.trim().toLowerCase();
            if (a.name.toLowerCase().startsWith('on') || v.startsWith('javascript:')) n.removeAttribute(a.name);
        }
    });
    return document.importNode(el, true);
}

type ArtAnswer = { part: number; chunks: number; mime: string; encoding: string; text: string };
const artifactReads = new Map<string, Promise<string>>();
/// Fetch one content-addressed artifact in bounded chunks. The frame
/// concatenates transport text here; it never asks for one large answer.
function artifactText(ref: ArtifactRef): Promise<string> {
    let got = artifactReads.get(ref.id);
    if (!got) {
        got = (async () => {
            const parts: string[] = [];
            for (let part = 0; part < ref.chunks; part++) {
                const r: ArtAnswer = await orca.plugin.request('lit.art', { id: ref.id, part }, { timeoutMs: 120_000 });
                if (r.part !== part || r.chunks !== ref.chunks || r.mime !== ref.mime || r.encoding !== ref.encoding) throw new Error('artifact chunk metadata changed');
                parts.push(r.text);
            }
            return parts.join('');
        })();
        artifactReads.set(ref.id, got);
    }
    return got;
}

function bytesFromBase64(text: string): Uint8Array {
    const bin = atob(text);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
    return out;
}

async function mountImage(el: HTMLElement, c: ViewCard) {
    const box = el.querySelector('.imagebox');
    if (!box) return;
    const fail = (why: string) => {
        box.innerHTML = `<div class="err">${esc(why)}</div><pre class="src">${esc(c.source)}</pre>`;
    };
    const ref = c.image?.artifact;
    if (!ref) {
        fail(c.image?.unavailable ?? 'this standalone file does not carry the image bytes');
        return;
    }
    try {
        const text = await artifactText(ref);
        const bytes = ref.encoding === 'base64' ? bytesFromBase64(text) : new TextEncoder().encode(text);
        // File images are mounted as <img> blob URLs. An SVG loaded this
        // way is an image resource, not inline active content; its links
        // are deliberately not interactive in the read-only frame.
        const url = URL.createObjectURL(new Blob([bytes.buffer as ArrayBuffer], { type: ref.mime }));
        const img = document.createElement('img');
        img.src = url;
        img.alt = c.source.split('\n', 1)[0] || 'image';
        const note = document.createElement('div');
        note.className = `imgnote${c.image?.warning ? ' warn' : ''}`;
        note.textContent = c.image?.warning ? `${c.image.warning} · showing current bytes` : `${ref.mime} · ${Math.round(ref.bytes / 1024)} KiB · read-only`;
        box.replaceChildren(img, note);
    } catch (e) {
        fail(e instanceof Error ? e.message : String(e));
    }
}

function cardEl(c: ViewCard): HTMLElement {
    const el = document.createElement('section');
    el.className = `card ${c.kind}`;
    el.dataset.i = String(c.i);
    const chip = `<span class="chip">${esc(c.kind === 'code' ? 'nina' : c.kind)}${c.note ? `<i>${esc(c.note)}</i>` : ''}</span>`;
    // until its bake arrives a typeset card shows its source, dimmed
    if (c.typeset) el.innerHTML = `${c.kind === 'prose' ? '' : chip}<div class="pic pending"><pre class="src">${esc(c.source)}</pre></div>`;
    else if (c.kind === 'image') {
        el.innerHTML = `${chip}<div class="imagebox"><pre class="src">${esc(c.source)}</pre></div>`;
        void mountImage(el, c);
    } else if (c.html !== undefined) el.innerHTML = `${chip}<div class="${c.kind === 'markdown' ? 'md' : 'data'}">${c.html}</div>`;
    else el.innerHTML = `${chip}<pre class="src">${esc(c.source)}</pre>`;
    return el;
}

async function showBaked(b: Baked, cards: ViewCard[]) {
    const el = main.querySelector<HTMLElement>(`.card[data-i="${b.i}"]`);
    const pic = el?.querySelector('.pic');
    if (!el || !pic) return;
    pic.classList.remove('pending');
    let node: Element | null = null;
    let error = b.error;
    if (!error && b.artifact) {
        try {
            if (b.artifact.encoding !== 'utf8') throw new Error('a typeset picture arrived in binary encoding');
            node = svgNode(await artifactText(b.artifact));
        } catch (e) {
            error = e instanceof Error ? e.message : String(e);
        }
    }
    if (node) pic.replaceChildren(node);
    else {
        const src = cards[b.i]?.source ?? '';
        pic.innerHTML = `<div class="err">${esc(error ?? 'the typesetter returned no picture')}</div><pre class="src">${esc(src)}</pre>`;
    }
}

/// Best-effort document path extraction across Orca's editor event shapes.
/// The worker uses only the containing directory as the root for relative
/// image references; without it those references become clear placeholders.
function pathString(x: unknown): string | undefined {
    if (typeof x === 'string' && x.startsWith('/')) return x;
    if (typeof x === 'string' && x.startsWith('file://')) return decodeURIComponent(new URL(x).pathname);
    if (!x || typeof x !== 'object') return undefined;
    const o = x as Record<string, unknown>;
    for (const k of ['path', 'fileName', 'filename']) {
        const v = o[k];
        if (typeof v === 'string' && v.startsWith('/')) return v;
    }
    return pathString(o.uri) ?? pathString(o.document);
}
function baseOf(x: unknown): string | undefined {
    const p = pathString(x);
    if (!p) return undefined;
    const cut = p.lastIndexOf('/');
    return cut > 0 ? p.slice(0, cut) : '/';
}

let generation = 0;
async function render(text: string, docEvent?: unknown) {
    const gen = ++generation;
    const doc = `d${gen}-${Math.random().toString(36).slice(2, 10)}`;
    const parts = Math.max(1, Math.ceil(text.length / PART));
    state.textContent = 'reading…';
    try {
        for (let i = 0; i < parts; i++) {
            await orca.plugin.request('lit.put', { doc, i, n: parts, text: text.slice(i * PART, (i + 1) * PART) });
            if (gen !== generation) return;
        }
        const base = baseOf(docEvent) ?? baseOf(documentApi);
        const { cards } = await orca.plugin.request('lit.open', { doc, base });
        if (gen !== generation) return;
        const nodes: HTMLElement[] = [];
        let lastPage = '';
        for (const c of cards) {
            if (c.page && c.page.name !== lastPage) {
                lastPage = c.page.name;
                const h = document.createElement('div');
                h.className = 'pagehead';
                const title = c.page.title && c.page.title !== c.page.name ? c.page.title : c.page.name;
                const n = c.page.cards ? ` · ${c.page.cards} cards` : '';
                h.innerHTML = `<b>${esc(title)}</b><span>${esc(c.page.name)}${n} · source export · static view</span>`;
                nodes.push(h);
            }
            nodes.push(cardEl(c));
        }
        main.replaceChildren(...nodes);
        if (!cards.length) main.innerHTML = `<div class="empty">This file has no cards yet.</div>`;
        const todo = cards.filter((c) => c.typeset).length;
        const pageCount = new Set(cards.map((c) => c.page?.name).filter(Boolean)).size;
        count.textContent = `${cards.length} card${cards.length === 1 ? '' : 's'}${pageCount ? ` · ${pageCount} pages` : ''} · read-only`;
        let done = 0;
        let from: number | null = 0;
        while (from !== null) {
            state.textContent = todo ? `typesetting ${done}/${todo}` : '';
            const r: { baked: Baked[]; next: number | null } = await orca.plugin.request('lit.bake', { doc, from }, { timeoutMs: 120_000 });
            if (gen !== generation) return;
            for (const b of r.baked) await showBaked(b, cards);
            done += r.baked.length;
            from = r.next;
        }
        state.textContent = '';
    } catch (e) {
        if (gen !== generation) return;
        const err = e as { code?: string; message?: string };
        console.error(`nina-lit: render failed (${err.code}): ${err.message}`);
        state.textContent = '';
        main.innerHTML = `<div class="err">Nina could not render this file (${esc(err.code ?? 'error')}): ${esc(err.message ?? String(e))}</div><pre class="src">${esc(text)}</pre>`;
    }
}

// Links in prose: the web ones open outside Orca; the rest do nothing here.
main.addEventListener('click', (ev) => {
    const a = (ev.target as Element).closest('a');
    if (!a) return;
    ev.preventDefault();
    const href = a.getAttribute('href') ?? a.getAttribute('xlink:href') ?? '';
    if (/^https?:\/\//.test(href)) void orca.shell?.openExternal(href);
});

const documentApi = orca.document;
if (!documentApi) throw new Error('this file runs as a custom editor');
let timer: ReturnType<typeof setTimeout> | undefined;
documentApi.onDidChange((d) => {
    if (d.content.kind !== 'text') return;
    const text = d.content.text;
    clearTimeout(timer);
    timer = setTimeout(() => void render(text, d), generation ? 300 : 0);
});
