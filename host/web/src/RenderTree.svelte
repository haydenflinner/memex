<script lang="ts">
    // The IRenderTree@1 interpreter (spec page.kind.rendertree): one
    // generic component draws the declarative node tree a face emits —
    // an adapter impl's `build(card)` or a page-declared `face:tree`
    // kind's `cmds.kindTrees` value. It owns no kind logic: nodes
    // dispatch `{ type, action|field, value|payload, phase, event }`
    // through `treeDispatch` and the face's `act` (or the page's `#[on]`
    // handlers) answers.
    import { untrack } from 'svelte';
    import {
        dispatchCasFiles,
        loadPortalPage,
        openCasFilePicker,
        renderTreeMount,
        renderTreeUnmount,
        resolveCasBlobUrl,
        treeDispatch,
        treeTimer,
    } from './app/rendertree';
    import { ansiRuns } from "./ansikit";
    import { followDest } from './app/plan9lazy.gen';
    import { cmReadOnlyCode } from './app/cardeditorlazy.gen.svelte';

    let { tree, card, face }: { tree: any; card: any; face: any } = $props();

    // r[impl perf.interactive.no-input-debounce]
    // Local DOM input/caret stay immediate (0 ms); downstream VM/CRDT sync
    // coalesces to the next animation frame with zero artificial debounce delay.
    let pendingInput: { field: any; value: string; event: Event; raf: number } | null = null;

    const flushPendingInput = () => {
        if (!pendingInput) return;
        const p = pendingInput;
        cancelAnimationFrame(p.raf);
        pendingInput = null;
        send({ type: 'input', field: p.field, value: p.value, event: p.event, phase: 'input' });
    };

    const mountId = $derived(card?.id ?? '');
    const mountKind = $derived(card?.kind ?? '');
    const mountFace = $derived(face?.mode === 'page' ? (face.adapter ?? 'page') : face);
    const scopeId = $derived(
        'rt-scope-' + String(card?.id ?? 'card').replace(/[^a-zA-Z0-9_-]/g, '_')
    );

    const SAFE_DATA_ATTR = /^data-[a-zA-Z0-9_-]+$/;
    // r[impl ui.face.props-attrs]
    const applyAttrs = (el: Element, attrs: Record<string, unknown> | null | undefined) => {
        let applied: string[] = [];
        const sync = (next: Record<string, unknown> | null | undefined) => {
            const nextKeys: string[] = [];
            if (next && typeof next === 'object') {
                for (const [k, v] of Object.entries(next)) {
                    if (SAFE_DATA_ATTR.test(k) && v != null) {
                        el.setAttribute(k, String(v));
                        nextKeys.push(k);
                    }
                }
            }
            for (const prev of applied) {
                if (!nextKeys.includes(prev)) el.removeAttribute(prev);
            }
            applied = nextKeys;
        };
        sync(attrs);
        return {
            update(next: Record<string, unknown> | null | undefined) {
                sync(next);
            },
            destroy() {
                for (const prev of applied) el.removeAttribute(prev);
                applied = [];
            },
        };
    };

    // r[impl ui.face.scoped-css]
    const sanitizeScopedCss = (raw: string): string =>
        String(raw ?? '').replace(/<\/style/gi, '<\\/style');

    const mountScopedStyle = (host: HTMLElement, spec: { css: string; scope: string }) => {
        const styleEl = document.createElement('style');
        const apply = (next: { css: string; scope: string }) => {
            const safe = sanitizeScopedCss(next.css).trim();
            styleEl.setAttribute('data-rt-scope', next.scope);
            styleEl.textContent = safe ? `@scope (.${next.scope}) {\n${safe}\n}` : '';
        };
        apply(spec);
        host.replaceChildren(styleEl);
        return {
            update(next: { css: string; scope: string }) {
                apply(next);
            },
            destroy() {
                styleEl.remove();
            },
        };
    };

    // r[impl ui.face.svg-delegation]
    const sanitizeSvgTree = (root: Element) => {
        const scripts = Array.from(root.querySelectorAll('script'));
        for (const s of scripts) s.remove();
        const walk = (el: Element) => {
            if (el.tagName.toLowerCase() === 'script') {
                el.remove();
                return;
            }
            for (const attr of Array.from(el.attributes)) {
                const name = attr.name.toLowerCase();
                const val = attr.value.trim().toLowerCase();
                if (name.startsWith('on') || ((name === 'href' || name === 'xlink:href') && val.startsWith('javascript:'))) {
                    el.removeAttribute(attr.name);
                }
            }
            for (const child of Array.from(el.children)) walk(child);
        };
        walk(root);
    };

    const resolveSvgHit = (target: Element): string => {
        const hitEl = target.closest('[data-action], [data-hit], [data-ss-node], [data-ss-macro]');
        if (!hitEl) return '';
        const act = hitEl.getAttribute('data-action');
        if (act) return act;
        const hit = hitEl.getAttribute('data-hit');
        if (hit) return hit;
        const ssNode = hitEl.getAttribute('data-ss-node');
        if (ssNode != null && ssNode !== '') return `node:${ssNode}`;
        const ssMacro = hitEl.getAttribute('data-ss-macro');
        if (ssMacro != null && ssMacro !== '') return `macro:${ssMacro}`;
        return '';
    };

    const mountSafeSvg = (host: HTMLElement, spec: { html: string; action: any }) => {
        let current = spec;
        let lastHtml = '';
        const renderSvg = (raw: string) => {
            const text = String(raw ?? '').trim();
            if (text === lastHtml && host.firstElementChild?.tagName.toLowerCase() === 'svg') return;
            lastHtml = text;
            if (!text.startsWith('<svg')) {
                host.replaceChildren();
                return;
            }
            const doc = new DOMParser().parseFromString(text, 'image/svg+xml');
            const root = doc.documentElement;
            if (!root || root.tagName.toLowerCase() !== 'svg' || doc.querySelector('parsererror')) {
                host.replaceChildren();
                return;
            }
            sanitizeSvgTree(root);
            const imported = document.importNode(root, true);
            host.replaceChildren(imported);
        };
        const onClick = (e: MouseEvent) => {
            if (!current.action) return;
            const target = e.target;
            if (!(target instanceof Element)) return;
            const hitVal = resolveSvgHit(target);
            if (!hitVal) return;
            e.stopPropagation();
            flushPendingInput();
            send({ type: 'click', action: current.action, payload: hitVal, value: hitVal, event: e, phase: 'click' });
        };
        host.addEventListener('click', onClick);
        renderSvg(spec.html);
        return {
            update(next: { html: string; action: any }) {
                current = next;
                renderSvg(next.html);
            },
            destroy() {
                host.removeEventListener('click', onClick);
                host.replaceChildren();
            },
        };
    };

    $effect(() => {
        void mountId;
        void mountKind;
        void mountFace;
        const c = untrack(() => card);
        const f = untrack(() => face);
        renderTreeMount(c, f);
        return () => {
            flushPendingInput();
            renderTreeUnmount(c, f);
        };
    });

    const cls = (n: any) => {
        let c = 'rt' + (n?.el ? ` rt-${n.el}` : '');
        for (const s of n?.style ?? []) c += ` rt-${s}`;
        return n?.cls ? `${c} ${n.cls}` : c;
    };
    const sty = (n: any) => {
        if (!n) return null;
        const s: string[] = [];
        if (n.grow) s.push('flex:1');
        if (n.gap != null) s.push(`gap:${n.gap}px`);
        if (n.align) s.push(`align-items:${n.align}`);
        if (n.jc) s.push(`justify-content:${n.jc}`);
        if (n.pad != null) s.push(`padding:${n.pad}px`);
        if (n.w != null) s.push(`width:${n.w}px`);
        if (n.h != null) s.push(`min-height:${n.h}px`);
        return s.length ? s.join(';') : null;
    };
    // r[impl ui.face.aria-placeholder]
    // Never let internal positional `ui:0/...` field addresses shadow a human placeholder (B07).
    const inputAria = (n: any): string | null => {
        if (n?.aria) return String(n.aria);
        if (n?.placeholder) return String(n.placeholder);
        if (n?.title) return String(n.title);
        if (n?.field && !String(n.field).startsWith('ui:')) return String(n.field);
        return null;
    };

    // r[impl ui.face.cas-file-drop]
    // Shared CAS file/image drop, picker, and paste state for all ui::Face cards.
    let casDragOverKey = $state<string | null>(null);
    const LEGACY_DROPZONE_SEL = '[data-cas-drop], .audion-dropzone, .oi-dropzone, .rb-dropzone, .vs-dropzone, .sf-dropzone';

    const extractTransferFiles = (dt: DataTransfer | null | undefined): File[] => {
        if (!dt) return [];
        const out: File[] = [];
        if (dt.files && dt.files.length > 0) {
            for (let i = 0; i < dt.files.length; i++) {
                const f = dt.files[i];
                if (f) out.push(f);
            }
        } else if (dt.items && dt.items.length > 0) {
            for (let i = 0; i < dt.items.length; i++) {
                const item = dt.items[i];
                if (item && item.kind === 'file') {
                    const f = item.getAsFile();
                    if (f) out.push(f);
                }
            }
        }
        return out;
    };

    const handleCasFileList = (files: File[], targetField: string, ev: Event) => {
        if (!files.length) return;
        flushPendingInput();
        void dispatchCasFiles(card, face, files, targetField, ev);
    };

    const handleRootDragOver = (e: DragEvent) => {
        const target = e.target;
        if (!(target instanceof Element)) return;
        const zone = target.closest(`.rt-file-drop, ${LEGACY_DROPZONE_SEL}`);
        if (!zone) return;
        e.preventDefault();
        zone.classList.add('rt-drop-active');
    };

    const handleRootDragLeave = (e: DragEvent) => {
        const target = e.target;
        if (!(target instanceof Element)) return;
        const zone = target.closest(`.rt-file-drop, ${LEGACY_DROPZONE_SEL}`);
        if (zone) zone.classList.remove('rt-drop-active');
    };

    const handleRootDrop = (e: DragEvent) => {
        const target = e.target;
        if (!(target instanceof Element)) return;
        const dropNode = target.closest('.rt-file-drop');
        if (dropNode) return; // Handled directly by the file_drop element.
        const zone = target.closest(LEGACY_DROPZONE_SEL);
        if (!zone) return;
        e.preventDefault();
        e.stopPropagation();
        zone.classList.remove('rt-drop-active');
        const files = extractTransferFiles(e.dataTransfer);
        const field = zone.getAttribute('data-cas-field') ?? '';
        handleCasFileList(files, field, e);
    };

    const handleRootPaste = (e: ClipboardEvent) => {
        const files = extractTransferFiles(e.clipboardData);
        if (!files.length) return;
        const root = e.currentTarget instanceof Element ? e.currentTarget : null;
        const pasteDrop = root?.querySelector('[data-cas-paste="1"], .rt-file-drop[data-cas-field]');
        if (!pasteDrop) return;
        const field = pasteDrop.getAttribute('data-cas-field') ?? '';
        if (!field) return;
        e.preventDefault();
        handleCasFileList(files, field, e);
    };

    const handleRootClick = (e: MouseEvent) => {
        const target = e.target;
        if (!(target instanceof Element)) return;
        if (target.closest('button, input, textarea, select, a, .rt-file-drop')) return;
        const zone = target.closest('.rb-dropzone, .vs-dropzone');
        if (!zone) return;
        const accept = zone.getAttribute('data-cas-accept')
            ?? (zone.classList.contains('vs-dropzone') ? 'video/*,audio/*' : '.csv,.txt,.tsv,image/*,.pdf');
        const multiple = zone.classList.contains('rb-dropzone');
        openCasFilePicker(card, accept, multiple, zone.getAttribute('data-cas-field') ?? '');
    };

    // r[impl ui.face.live-portal]
    // Live portal preview state: Desktop/Phone (390×844) viewport toggle, CAS blob URLs,
    // live CRDT EmbedNode cache, clipboard copy confirmation, and zoom lightbox.
    let portalViewport = $state<Record<string, 'desktop' | 'phone'>>({});
    let portalCopyState = $state<Record<string, string>>({});
    let lightbox = $state<{ src: string; title: string; zoomed: boolean } | null>(null);

    const portalKeyOf = (n: any) =>
        `${String(n?.value ?? 'auto')}|${String(n?.href ?? '')}|${String(n?.placeholder ?? n?.aria ?? '')}`;

    const portalViewportOf = (n: any): 'desktop' | 'phone' => {
        const k = portalKeyOf(n);
        if (portalViewport[k]) return portalViewport[k];
        return String(n?.summary ?? '').toLowerCase() === 'phone' ? 'phone' : 'desktop';
    };

    const setPortalViewport = (n: any, vp: 'desktop' | 'phone') => {
        portalViewport = { ...portalViewport, [portalKeyOf(n)]: vp };
    };

    const resolvePortalMode = (n: any): string => {
        const m = String(n?.value ?? 'auto').trim().toLowerCase();
        if (m && m !== 'auto') return m;
        const href = String(n?.href ?? '').trim().toLowerCase();
        if (href.startsWith('blob:') || href.startsWith('data:image/')) return 'blob_image';
        if (href.endsWith('.memex') || href.startsWith('memex:') || href.startsWith('page:')) return 'memex_page';
        if (href.endsWith('.html') || href.endsWith('.htm')) return 'html';
        if (href.endsWith('.pdf') || href.startsWith('data:application/pdf;')) return 'pdf';
        return 'code';
    };

    const copyPortalText = async (n: any) => {
        const k = portalKeyOf(n);
        const raw = String(n?.text ?? '');
        if (!navigator?.clipboard?.writeText) {
            portalCopyState = { ...portalCopyState, [k]: 'Clipboard unavailable' };
            return;
        }
        try {
            await navigator.clipboard.writeText(raw);
            portalCopyState = { ...portalCopyState, [k]: 'Copied' };
            setTimeout(() => {
                if (portalCopyState[k] === 'Copied') {
                    portalCopyState = { ...portalCopyState, [k]: '' };
                }
            }, 1800);
        } catch {
            portalCopyState = { ...portalCopyState, [k]: 'Copy failed' };
        }
    };

    const closeLightbox = () => {
        lightbox = null;
    };

    const send = (ev: any) => treeDispatch(card, face, ev);
    // r[impl page.kind.rendertree] A rebuilt tree carries the model's
    // value. The field takes it only when the model value changes, and
    // never while the field has focus: the user's typing wins. A redraw
    // with an unchanged model value writes nothing (Svelte can call
    // `update` with the same value). The user's newer text can still
    // wait in the message queue, and the older model value would blank
    // the field until that message runs.
    const setval = (node: HTMLElement, v: any) => {
        let model = v ?? '';
        (node as HTMLInputElement).value = model;
        return {
            update(nv: any) {
                const next = nv ?? '';
                if (next === model) return;
                model = next;
                if (document.activeElement !== node) (node as HTMLInputElement).value = next;
            },
        };
    };
    const setopen = (node: HTMLDetailsElement, v: boolean | undefined) => {
        if (v != null) node.open = !!v;
        return {
            update(nv: boolean | undefined) {
                if (nv != null) node.open = !!nv;
            },
        };
    };
    const press = (e: Event, n: any) => {
        flushPendingInput();
        send({ type: 'click', action: n.action, payload: n.payload, event: e, phase: 'click' });
    };
    const inpCoalesced = (e: Event, n: any) => {
        const value = (e.currentTarget as HTMLInputElement).value;
        if (pendingInput && pendingInput.field !== n.field) {
            flushPendingInput();
        } else if (pendingInput) {
            pendingInput.value = value;
            pendingInput.event = e;
            return;
        }
        const field = n.field;
        const entry = { field, value, event: e, raf: 0 };
        entry.raf = requestAnimationFrame(() => {
            if (pendingInput === entry) {
                pendingInput = null;
                send({ type: 'input', field: entry.field, value: entry.value, event: entry.event, phase: 'input' });
            }
        });
        pendingInput = entry;
    };
    const inpCommit = (e: Event, n: any) => {
        flushPendingInput();
        send({ type: 'input', field: n.field, value: (e.currentTarget as HTMLInputElement).value, event: e, phase: 'change' });
    };
    const inpKey = (e: KeyboardEvent, n: any) => {
        if (e.key === 'Enter') flushPendingInput();
        if (face?.mode === 'page' && String(n?.field ?? '').startsWith('ui:')) return;
        send({ type: 'key', key: e.key, field: n.field, event: e });
    };
    const inpBlur = (e: FocusEvent, n: any) => {
        flushPendingInput();
        send({ type: 'blur', field: n.field, event: e });
    };

    // r[impl ui.shaped.primitives]
    // Free-form shaped GUI helpers (`stage`, `along`, `shape`, `surface`).
    const stageDims = (n: any): [number, number] => {
        const w = Number(n?.min) > 0 ? Number(n.min) : 640;
        const h = Number(n?.max) > 0 ? Number(n.max) : 480;
        return [w, h];
    };
    const stageSty = (n: any) => {
        const [w, h] = stageDims(n);
        const base = sty(n);
        const parts = [`--rt-stage-w:${w}`, `--rt-stage-h:${h}`, `aspect-ratio:${w}/${h}`];
        if (base) parts.push(base);
        return parts.join(';');
    };
    const alongSty = (n: any, sw: number, sh: number) => {
        const raw = String(n?.value ?? '0,0,0').split(',');
        const x = Number(raw[0] ?? 0) || 0;
        const y = Number(raw[1] ?? 0) || 0;
        const ang = Number(raw[2] ?? 0) || 0;
        const leftPct = sw > 0 ? (x / sw) * 100 : 0;
        const topPct = sh > 0 ? (y / sh) * 100 : 0;
        const rot = n?.summary === 'auto' && Math.abs(ang) > 0.01 ? ` rotate(${ang}deg)` : '';
        return `left:${leftPct.toFixed(4)}%;top:${topPct.toFixed(4)}%;transform:translate(-50%,-50%)${rot}`;
    };
    const surfaceSty = (n: any) => {
        const spec = String(n?.value ?? '').trim();
        const parts: string[] = [];
        if (spec.startsWith('css:')) {
            parts.push(`background:${spec.slice(4).trim()}`);
        }
        const base = sty(n);
        if (base) parts.push(base);
        return parts.length ? parts.join(';') : null;
    };
    let shapeDrag: { id: number; field: any; startX: number; startY: number; moved: boolean } | null = null;
    const shapeDown = (e: PointerEvent, n: any) => {
        e.stopPropagation();
        if (!n?.area || n?.disabled) return;
        const el = e.currentTarget as Element;
        if (el && 'setPointerCapture' in el) {
            try { (el as HTMLElement).setPointerCapture(e.pointerId); } catch {}
        }
        shapeDrag = { id: e.pointerId, field: n.field, startX: e.clientX, startY: e.clientY, moved: false };
    };
    const shapeMove = (e: PointerEvent, n: any) => {
        if (!shapeDrag || shapeDrag.id !== e.pointerId || shapeDrag.field !== n.field) return;
        const dx = Math.round(e.clientX - shapeDrag.startX);
        const dy = Math.round(e.clientY - shapeDrag.startY);
        if (Math.abs(dx) > 2 || Math.abs(dy) > 2) shapeDrag.moved = true;
        if (!shapeDrag.moved) return;
        send({
            type: 'input',
            field: n.field,
            value: `drag:${dx},${dy},${Math.round(e.clientX)},${Math.round(e.clientY)}`,
            event: e,
            phase: 'input',
        });
    };
    const shapeUp = (e: PointerEvent, n: any) => {
        if (!shapeDrag || shapeDrag.id !== e.pointerId || shapeDrag.field !== n.field) return;
        const d = shapeDrag;
        shapeDrag = null;
        if (d.moved) {
            const dx = Math.round(e.clientX - d.startX);
            const dy = Math.round(e.clientY - d.startY);
            send({
                type: 'input',
                field: n.field,
                value: `drag:${dx},${dy},${Math.round(e.clientX)},${Math.round(e.clientY)}`,
                event: e,
                phase: 'change',
            });
        }
    };
</script>

{#snippet kids(n: any, sw = 640, sh = 480)}
    <!-- index keys: a rebuilt tree must reuse DOM or a focused input
         loses focus on every rebuild -->
    {#each n?.kids ?? [] as k, i (i)}{@render node(k, sw, sh)}{/each}
{/snippet}

{#snippet node(n: any, sw = 640, sh = 480)}
    {#if !n}
    {:else if n.el === 'style'}
        <span class="rt-style-host" hidden use:mountScopedStyle={{ css: n.text ?? '', scope: scopeId }}></span>
    {:else if n.el === 'vstack' || n.el === 'hstack' || n.el === 'card'}
        <div class={cls(n)} style={sty(n)} role={n.role ?? null} title={n.title ?? null} data-theme={n.theme || null} data-testid={n.testid ?? null} use:applyAttrs={n.attrs}>{@render kids(n, sw, sh)}</div>
    {:else if n.el === 'stage'}
        {@const dims = stageDims(n)}
        <div
            class={cls(n)}
            style={stageSty(n)}
            role={n.role ?? 'group'}
            aria-label={n.aria ?? null}
            title={n.title ?? null}
            data-theme={n.theme || null}
            data-testid={n.testid ?? null}
            data-stage-w={dims[0]}
            data-stage-h={dims[1]}
            use:applyAttrs={n.attrs}
        >{@render kids(n, dims[0], dims[1])}</div>
    {:else if n.el === 'along'}
        <div
            class={cls(n)}
            style={alongSty(n, sw, sh)}
            data-theme={n.theme || null}
            data-along-path={n.href ?? ''}
            data-along-t={n.min ?? 0}
            data-testid={n.testid ?? null}
            use:applyAttrs={n.attrs}
        >{@render kids(n, sw, sh)}</div>
    {:else if n.el === 'surface'}
        <div
            class={cls(n)}
            style={surfaceSty(n)}
            data-theme={n.theme || null}
            data-surface={n.value ?? ''}
            data-surface-kind={n.text ?? 'preset'}
            aria-hidden="true"
            data-testid={n.testid ?? null}
            use:applyAttrs={n.attrs}
        ></div>
    {:else if n.el === 'shape'}
        {@const interactive = !n.disabled}
        <svg
            class={`${cls(n)} rt-shape-svg`}
            viewBox={`0 0 ${sw} ${sh}`}
            preserveAspectRatio="xMidYMid meet"
            aria-hidden={interactive ? null : 'true'}
            data-testid={n.testid ?? null}
        >
            <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
            <path
                class="rt-shape-hit"
                d={n.href ?? ''}
                fill={n.value || 'transparent'}
                stroke={n.summary || 'none'}
                stroke-width={n.text || '1'}
                role={interactive ? 'button' : null}
                tabindex={interactive ? 0 : null}
                aria-label={n.aria ?? null}
                data-shape-drag={n.area ? '1' : null}
                onpointerdown={(e) => shapeDown(e, n)}
                onpointermove={(e) => shapeMove(e, n)}
                onpointerup={(e) => shapeUp(e, n)}
                onclick={(e) => {
                    if (!interactive) return;
                    e.stopPropagation();
                    press(e, n);
                }}
                onkeydown={(e) => {
                    if (!interactive) return;
                    if (e.key === 'Enter' || e.key === ' ') {
                        e.preventDefault();
                        press(e, n);
                    }
                }}
            ></path>
        </svg>
    {:else if n.el === 'codeblock'}
        <div class={cls(n)} data-code-lang={n.value ?? 'text'} data-copy-code={n.text ?? ''} use:cmReadOnlyCode={{ code: n.text ?? '', lang: n.value ?? 'text' }}></div>
    {:else if n.el === 'code'}
        <code class={cls(n)} style={sty(n)} title={n.title ?? null} data-testid={n.testid ?? null}>{n.text ?? ''}{@render kids(n)}</code>
    {:else if n.el === 'span'}
        <span class={cls(n)} style={sty(n)} title={n.title ?? null} data-testid={n.testid ?? null}>{n.text ?? ''}{@render kids(n)}</span>
    {:else if n.el === 'strong'}
        <strong class={cls(n)} style={sty(n)} title={n.title ?? null} data-testid={n.testid ?? null}>{n.text ?? ''}{@render kids(n)}</strong>
    {:else if n.el === 'table_box'}
        <div class="rt-scroll"><table class={cls(n)} data-testid={n.testid ?? null}>{@render kids(n)}</table></div>
    {:else if n.el === 'thead'}
        <thead>{@render kids(n)}</thead>
    {:else if n.el === 'tbody'}
        <tbody>{@render kids(n)}</tbody>
    {:else if n.el === 'tr'}
        <tr>{@render kids(n)}</tr>
    {:else if n.el === 'th'}
        <th class={cls(n)}>{n.text ?? ''}{@render kids(n)}</th>
    {:else if n.el === 'td'}
        <td class={cls(n)}>{n.text ?? ''}{@render kids(n)}</td>
    {:else if n.el === 'text'}
        {#if n.pre}<pre class={cls(n)} style={sty(n)} title={n.title ?? null} data-theme={n.theme || null} data-testid={n.testid ?? null} use:applyAttrs={n.attrs}>{#if n.ansi}{#each ansiRuns(n.text ?? "") as r}<span class={r.cls || null} style={r.style || null}>{r.text}</span>{/each}{:else}{n.text ?? ""}{/if}{@render kids(n)}</pre>{:else}<div class={cls(n)} style={sty(n)} title={n.title ?? null} data-theme={n.theme || null} data-testid={n.testid ?? null} use:applyAttrs={n.attrs}>{n.text ?? ''}{@render kids(n)}</div>{/if}
    {:else if n.el === 'heading'}
        <div class={cls(n)} title={n.title ?? null} data-theme={n.theme || null} data-testid={n.testid ?? null} use:applyAttrs={n.attrs}>{n.text ?? ''}</div>
    {:else if n.el === 'badge'}
        <span class={cls(n)} title={n.title ?? null} data-theme={n.theme || null} data-testid={n.testid ?? null} use:applyAttrs={n.attrs}>{n.text ?? ''}</span>
    {:else if n.el === 'button'}
        <button
            type="button"
            class={cls(n)}
            disabled={!!n.disabled}
            title={n.title ?? null}
            aria-label={n.aria ?? n.text ?? null}
            data-theme={n.theme || null}
            data-testid={n.testid ?? null}
            use:applyAttrs={n.attrs}
            onpointerdown={(e) => e.stopPropagation()}
            onmousedown={(e) => {
                if (n.prevent) e.preventDefault();
                if (n.down) {
                    flushPendingInput();
                    send({ type: 'click', action: n.action, payload: n.payload, event: e, phase: 'down' });
                }
            }}
            onclick={(e) => {
                if (!n.down) press(e, n);
            }}
        >
            {n.text ?? ''}{@render kids(n)}
        </button>
    {:else if n.el === 'item'}
        <div
            class={cls(n)}
            role="button"
            tabindex={n.disabled ? -1 : 0}
            title={n.title ?? null}
            aria-label={n.aria ?? n.text ?? null}
            data-testid={n.testid ?? null}
            onpointerdown={(e) => e.stopPropagation()}
            onmousedown={(e) => {
                if (n.prevent) e.preventDefault();
                if (n.down) {
                    flushPendingInput();
                    send({ type: 'click', action: n.action, payload: n.payload, event: e, phase: 'down' });
                }
            }}
            onclick={(e) => {
                if (!n.down) press(e, n);
            }}
            onkeydown={(e) => {
                if (e.key === 'Enter' || e.key === ' ') {
                    e.preventDefault();
                    press(e, n);
                }
            }}
        >
            {n.text ?? ''}{@render kids(n)}
        </div>
    {:else if n.el === 'input'}
        {#if n.options}
            <select
                class={cls(n)}
                use:setval={n.value ?? ''}
                disabled={!!n.disabled}
                title={n.title ?? null}
                aria-label={inputAria(n)}
                data-testid={n.testid ?? null}
                onpointerdown={(e) => e.stopPropagation()}
                onchange={(e) => inpCommit(e, n)}
            >
                {#each n.options as o ((o?.value ?? o))}
                    <option value={o?.value ?? o}>{o?.label ?? o?.value ?? o}</option>
                {/each}
            </select>
        {:else if n.rows || n.area}
            <textarea
                class={cls(n)}
                rows={n.rows ?? 1}
                use:setval={n.value ?? ''}
                placeholder={n.placeholder || null}
                disabled={!!n.disabled}
                title={n.title ?? null}
                aria-label={inputAria(n)}
                data-theme={n.theme || null}
                data-testid={n.testid ?? null}
                use:applyAttrs={n.attrs}
                spellcheck="false"
                onpointerdown={(e) => e.stopPropagation()}
                oninput={(e) => inpCoalesced(e, n)}
                onchange={(e) => inpCommit(e, n)}
                onkeydown={(e) => inpKey(e, n)}
                onblur={(e) => inpBlur(e, n)}
            ></textarea>
        {:else}
            <input
                type={n.num ? 'number' : (n.type ?? 'text')}
                class={cls(n)}
                use:setval={n.value ?? ''}
                placeholder={n.placeholder || null}
                disabled={!!n.disabled}
                title={n.title ?? null}
                aria-label={inputAria(n)}
                data-theme={n.theme || null}
                data-testid={n.testid ?? null}
                use:applyAttrs={n.attrs}
                min={n.min ?? null}
                max={n.max ?? null}
                step={n.step ?? null}
                spellcheck="false"
                onpointerdown={(e) => e.stopPropagation()}
                oninput={(e) => inpCoalesced(e, n)}
                onchange={(e) => inpCommit(e, n)}
                onkeydown={(e) => inpKey(e, n)}
                onblur={(e) => inpBlur(e, n)}
            />
        {/if}
    {:else if n.el === 'file_drop'}
        {@const dropField = String(n.field ?? n.action ?? '')}
        {@const dropMode = String(n.value ?? 'both')}
        {@const dropAccept = String(n.summary ?? '*/*')}
        {#if dropMode === 'button'}
            <button
                type="button"
                class={`${cls(n)} rt-file-drop rt-file-drop-btn`}
                disabled={!!n.disabled}
                title={n.title ?? n.placeholder ?? 'Attach file or image'}
                aria-label={n.aria ?? n.text ?? 'Attach file'}
                data-cas-field={dropField}
                data-cas-paste="1"
                data-testid={n.testid ?? null}
                use:applyAttrs={n.attrs}
                onpointerdown={(e) => e.stopPropagation()}
                onclick={(e) => {
                    e.stopPropagation();
                    if (!n.disabled) openCasFilePicker(card, dropAccept, true, dropField);
                }}
                ondragover={(e) => {
                    e.preventDefault();
                    casDragOverKey = dropField;
                }}
                ondragleave={() => {
                    if (casDragOverKey === dropField) casDragOverKey = null;
                }}
                ondrop={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    casDragOverKey = null;
                    handleCasFileList(extractTransferFiles(e.dataTransfer), dropField, e);
                }}
            >{n.text ?? '+'}</button>
        {:else}
            <div
                class={`${cls(n)} rt-file-drop ${casDragOverKey === dropField ? 'rt-file-drop-over' : ''}`}
                role="button"
                tabindex={n.disabled ? -1 : 0}
                title={n.title ?? null}
                aria-label={n.aria ?? n.text ?? 'Drop or choose files'}
                data-cas-field={dropField}
                data-cas-paste="1"
                data-testid={n.testid ?? null}
                use:applyAttrs={n.attrs}
                onpointerdown={(e) => e.stopPropagation()}
                onclick={(e) => {
                    e.stopPropagation();
                    if (!n.disabled) openCasFilePicker(card, dropAccept, true, dropField);
                }}
                onkeydown={(e) => {
                    if (!n.disabled && (e.key === 'Enter' || e.key === ' ')) {
                        e.preventDefault();
                        openCasFilePicker(card, dropAccept, true, dropField);
                    }
                }}
                ondragenter={(e) => {
                    e.preventDefault();
                    casDragOverKey = dropField;
                }}
                ondragover={(e) => {
                    e.preventDefault();
                    casDragOverKey = dropField;
                }}
                ondragleave={() => {
                    if (casDragOverKey === dropField) casDragOverKey = null;
                }}
                ondrop={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    casDragOverKey = null;
                    handleCasFileList(extractTransferFiles(e.dataTransfer), dropField, e);
                }}
                onpaste={(e) => {
                    const pasted = extractTransferFiles(e.clipboardData);
                    if (pasted.length > 0) {
                        e.preventDefault();
                        e.stopPropagation();
                        handleCasFileList(pasted, dropField, e);
                    }
                }}
            >
                <span class="rt-file-drop-label">{n.text ?? 'Drop files or click to choose'}</span>
                {#if n.placeholder && n.placeholder !== n.text}
                    <span class="rt-file-drop-hint">{n.placeholder}</span>
                {/if}
            </div>
        {/if}
    {:else if n.el === 'portal'}
        {@const pMode = resolvePortalMode(n)}
        {@const pTitle = String(n.placeholder ?? n.aria ?? n.title ?? n.href ?? 'Preview')}
        {@const pVp = portalViewportOf(n)}
        {@const pKey = portalKeyOf(n)}
        <section
            class={`${cls(n)} rt-portal`}
            data-portal-mode={pMode}
            data-portal-viewport={pVp}
            data-testid={n.testid ?? null}
            use:applyAttrs={n.attrs}
        >
            <header class="rt-portal-bar">
                <span class="rt-portal-title">{pTitle}</span>
                <span class="rt-portal-controls">
                    {#if pMode === 'memex_page' || pMode === 'html'}
                        <button
                            type="button"
                            class={`rt-button rt-portal-vp-btn ${pVp === 'desktop' ? 'selected' : ''}`}
                            aria-label="Desktop"
                            onclick={() => setPortalViewport(n, 'desktop')}
                        >Desktop</button>
                        <button
                            type="button"
                            class={`rt-button rt-portal-vp-btn ${pVp === 'phone' ? 'selected' : ''}`}
                            aria-label="Phone 390px"
                            onclick={() => setPortalViewport(n, 'phone')}
                        >Phone 390px</button>
                    {:else if pMode === 'code' || pMode === 'markdown'}
                        <button
                            type="button"
                            class="rt-button rt-portal-copy-btn"
                            onclick={() => void copyPortalText(n)}
                        >{portalCopyState[pKey] || 'Copy'}</button>
                    {/if}
                </span>
            </header>
            <div class={`rt-portal-body ${pVp === 'phone' && (pMode === 'memex_page' || pMode === 'html') ? 'rt-portal-vp-phone' : 'rt-portal-vp-desktop'}`}>
                {#if pMode === 'memex_page'}
                    {@const pageTarget = String(n.href ?? '').replace(/^(?:memex:|page:)/i, '').trim()}
                    {#await Promise.all([loadPortalPage(pageTarget), import('./EmbedNode.svelte')])}
                        <div class="rt-portal-status">Loading live page {pageTarget}…</div>
                    {:then [embedNode, embedMod]}
                        {@const EmbedNode = embedMod.default}
                        {#if embedNode?.page}
                            <EmbedNode node={embedNode} />
                        {:else}
                            <div class="rt-portal-status" role="status">{embedNode?.error || `Page '${pageTarget}' unavailable`}</div>
                        {/if}
                    {:catch err}
                        <div class="rt-portal-status rt-danger" role="alert">Live page preview failed: {String(err)}</div>
                    {/await}
                {:else if pMode === 'blob_image'}
                    {#await resolveCasBlobUrl(String(n.href ?? ''), String(n.summary ?? 'image/png'), 'image')}
                        <div class="rt-portal-status">Loading image…</div>
                    {:then imgUrl}
                        {#if imgUrl}
                            <div class="rt-portal-img-wrap">
                                <img class="rt-portal-img" src={imgUrl} alt={pTitle} />
                                <button
                                    type="button"
                                    class="rt-button rt-portal-zoom-btn"
                                    onclick={() => { lightbox = { src: imgUrl, title: pTitle, zoomed: false }; }}
                                >Expand</button>
                            </div>
                        {:else}
                            <div class="rt-portal-status" role="status">CAS image unavailable ({n.href || 'empty ref'}).</div>
                        {/if}
                    {:catch err}
                        <div class="rt-portal-status rt-danger" role="alert">Image load failed: {String(err)}</div>
                    {/await}
                {:else if pMode === 'html'}
                    <iframe
                        class="rt-portal-iframe"
                        sandbox="allow-scripts"
                        srcdoc={String(n.text ?? '')}
                        title={pTitle}
                    ></iframe>
                {:else if pMode === 'pdf'}
                    {#await resolveCasBlobUrl(String(n.href ?? ''), 'application/pdf', 'pdf')}
                        <div class="rt-portal-status">Loading PDF…</div>
                    {:then pdfUrl}
                        {#if pdfUrl}
                            <iframe class="rt-portal-iframe" sandbox="" src={pdfUrl} title={pTitle}></iframe>
                        {:else}
                            <div class="rt-portal-status" role="status">PDF preview unavailable.</div>
                        {/if}
                    {/await}
                {:else}
                    <div
                        class="rt-portal-code"
                        data-code-lang={n.summary || 'text'}
                        data-copy-code={n.text ?? ''}
                        use:cmReadOnlyCode={{ code: n.text ?? '', lang: n.summary || 'text' }}
                    ></div>
                {/if}
            </div>
        </section>
    {:else if n.el === 'toggle'}
        <label class={cls(n)} title={n.title ?? null} data-testid={n.testid ?? null}>
            <input
                type="checkbox"
                checked={!!n.value}
                disabled={!!n.disabled}
                aria-label={n.aria ?? n.text ?? n.field ?? null}
                onpointerdown={(e) => e.stopPropagation()}
                onchange={(e) => send({ type: 'toggle', field: n.field, value: (e.currentTarget as HTMLInputElement).checked, event: e, phase: 'change' })}
            />
            <span>{n.text ?? ''}</span>
        </label>
    {:else if n.el === "timer"}
        <div use:treeTimer={n}><progress class="rt-progress" max="1"></progress><span></span></div>
    {:else if n.el === "progress"}
        <progress class={cls(n)} max="1" value={n.value}></progress>
    {:else if n.el === "alert"}
        <div class={cls(n)} role="alert">{n.text}</div>
    {:else if n.el === 'table'}
        <div class="rt-scroll"><table class={cls(n)} data-testid={n.testid ?? null}>
            {#if n.head?.length}
                <thead><tr>{#each n.head as h}<th>{h}</th>{/each}</tr></thead>
            {/if}
            <tbody>
                {#each n.rows ?? [] as r}
                    <tr>
                        {#each r as c}
                            <td>{#if c && typeof c === 'object'}{@render node(c)}{:else}{c}{/if}</td>
                        {/each}
                    </tr>
                {/each}
            </tbody>
        </table></div>
    {:else if n.el === 'divider'}
        <div class={cls(n)}></div>
    {:else if n.el === 'spacer'}
        <div class={cls(n)} style={(n.h ? `min-height:${n.h}px` : 'flex:1') + (sty(n) ? ';' + sty(n) : '')}></div>
    {:else if n.el === 'svg'}
        <div
            class={cls(n)}
            style={sty(n)}
            title={n.title ?? null}
            aria-label={n.aria ?? null}
            data-theme={n.theme || null}
            data-testid={n.testid ?? null}
            use:applyAttrs={n.attrs}
            use:mountSafeSvg={{ html: n.html ?? '', action: n.action }}
        ></div>
    {:else if n.el === 'mount'}
        {@const act = n.use}
        {#if typeof act === 'function'}
            {#if n.tag === 'canvas'}
                <canvas class={cls(n)} use:act={n.arg}></canvas>
            {:else}
                <div class={cls(n)} use:act={n.arg}></div>
            {/if}
        {/if}
    {:else if n.el === 'details'}
        <details class={cls(n)} use:setopen={n.open} data-theme={n.theme || null} data-testid={n.testid ?? null} use:applyAttrs={n.attrs}>
            <summary onpointerdown={(e) => e.stopPropagation()}>{n.summary ?? ''}</summary>
            {@render kids(n)}
        </details>
    {:else if n.el === 'link'}
        <!-- `lit-card:` and `lit-page:` stay in the app: they focus a card or open a page -->
        <a class={cls(n)} href={n.href} target="_blank" rel="noreferrer" title={n.title ?? null} data-theme={n.theme || null} use:applyAttrs={n.attrs} onpointerdown={(e) => e.stopPropagation()}
            onclick={(e) => { if (String(n.href ?? '').startsWith('lit-')) { e.preventDefault(); followDest(n.href); } }}>{n.text ?? n.href}</a>
    {:else}
        <!-- an unknown node degrades to a container: page-authored trees
             keep their children instead of vanishing -->
        <div class={cls(n)} title={n.title ?? null} data-theme={n.theme || null} use:applyAttrs={n.attrs}>{@render kids(n)}{n.text ?? ''}</div>
    {/if}
{/snippet}

<!-- `data-face-local`: a split face keeps per-viewer state outside the
     page (spec ui.face.local.split); the e2e suite reads it -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
    class={`rt-root ${scopeId}`}
    data-face-local={tree?.local ? 'true' : null}
    ondragover={handleRootDragOver}
    ondragleave={handleRootDragLeave}
    ondrop={handleRootDrop}
    onpaste={handleRootPaste}
    onclick={handleRootClick}
>{@render node(tree)}</div>

{#if lightbox}
    <div
        class="rt-portal-lightbox"
        role="dialog"
        aria-modal="true"
        aria-label={lightbox.title}
        tabindex="-1"
        onclick={(e) => { if (e.target === e.currentTarget) closeLightbox(); }}
        onkeydown={(e) => { if (e.key === 'Escape') closeLightbox(); }}
    >
        <div class="rt-portal-lightbox-bar">
            <span>{lightbox.title}</span>
            <span>
                <button
                    type="button"
                    class="rt-button"
                    onclick={() => { if (lightbox) lightbox = { ...lightbox, zoomed: !lightbox.zoomed }; }}
                >{lightbox.zoomed ? 'Fit' : 'Zoom 2×'}</button>
                <button type="button" class="rt-button" onclick={closeLightbox}>Close</button>
            </span>
        </div>
        <div class="rt-portal-lightbox-stage">
            <img
                class={`rt-portal-lightbox-img ${lightbox.zoomed ? 'zoomed' : ''}`}
                src={lightbox.src}
                alt={lightbox.title}
            />
        </div>
    </div>
{/if}

<style>
    @import "./app/styles/cards-rendertree.css";
    @import "./app/styles/desks/vault.css";
    @import "./app/styles/desks/diagram.css";
    @import "./app/styles/desks/trace-harness.css";
    @import "./app/styles/desks/bots.css";
    @import "./app/styles/desks/quick-commands.css";
    @import "./app/styles/desks/workspaces.css";
    @import "./app/styles/desks/requests-tray.css";
    @import "./app/styles/desks/vidscram.css";
    @import "./app/styles/desks/tunnel.css";
    @import "./app/styles/desks/office-interop.css";
    @import "./app/styles/desks/shared-folders.css";
    @import "./app/styles/desks/impostor-demo.css";
    @import "./app/styles/desks/google-oauth.css";
    @import "./app/styles/cards-repl.css";
</style>
