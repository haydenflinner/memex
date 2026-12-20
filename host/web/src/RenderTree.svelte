<script lang="ts">
    // The IRenderTree@1 interpreter (spec page.kind.rendertree): one
    // generic component draws the declarative node tree a face emits —
    // an adapter impl's `build(card)` or a page-declared `face:tree`
    // kind's `cmds.kindTrees` value. It owns no kind logic: nodes
    // dispatch `{ type, action|field, value|payload, phase, event }`
    // through `treeDispatch` and the face's `act` (or the page's `#[on]`
    // handlers) answers.
    import { untrack } from 'svelte';
    import { renderTreeMount, renderTreeUnmount, treeDispatch, treeTimer } from './app/rendertree';
    import { ansiRuns } from "./ansikit";
    import { followDest } from './app/plan9lazy.gen';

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
    const send = (ev: any) => treeDispatch(card, face, ev);
    // A rebuilt tree carries the model's value, but never fights a
    // focused input: the user's in-flight typing wins, the field picks
    // the model value up when it loses focus.
    const setval = (node: HTMLElement, v: any) => {
        (node as HTMLInputElement).value = v ?? '';
        return {
            update(nv: any) {
                if (document.activeElement !== node) (node as HTMLInputElement).value = nv ?? '';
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
</script>

{#snippet kids(n: any)}
    <!-- index keys: a rebuilt tree must reuse DOM or a focused input
         loses focus on every rebuild -->
    {#each n?.kids ?? [] as k, i (i)}{@render node(k)}{/each}
{/snippet}

{#snippet node(n: any)}
    {#if !n}
    {:else if n.el === 'vstack' || n.el === 'hstack' || n.el === 'card'}
        <div class={cls(n)} style={sty(n)} role={n.role ?? null} title={n.title ?? null} data-testid={n.testid ?? null}>{@render kids(n)}</div>
    {:else if n.el === 'text'}
        {#if n.pre}<pre class={cls(n)} style={sty(n)} title={n.title ?? null} data-testid={n.testid ?? null}>{#if n.ansi}{#each ansiRuns(n.text ?? "") as r}<span class={r.cls || null} style={r.style || null}>{r.text}</span>{/each}{:else}{n.text ?? ""}{/if}{@render kids(n)}</pre>{:else}<div class={cls(n)} style={sty(n)} title={n.title ?? null} data-testid={n.testid ?? null}>{n.text ?? ''}{@render kids(n)}</div>{/if}
    {:else if n.el === 'heading'}
        <div class={cls(n)} title={n.title ?? null} data-testid={n.testid ?? null}>{n.text ?? ''}</div>
    {:else if n.el === 'badge'}
        <span class={cls(n)} title={n.title ?? null} data-testid={n.testid ?? null}>{n.text ?? ''}</span>
    {:else if n.el === 'button'}
        <button
            type="button"
            class={cls(n)}
            disabled={!!n.disabled}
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
                aria-label={n.aria ?? n.field ?? null}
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
                placeholder={n.placeholder ?? ''}
                disabled={!!n.disabled}
                title={n.title ?? null}
                aria-label={n.aria ?? n.field ?? null}
                data-testid={n.testid ?? null}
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
                placeholder={n.placeholder ?? ''}
                disabled={!!n.disabled}
                title={n.title ?? null}
                aria-label={n.aria ?? n.field ?? null}
                data-testid={n.testid ?? null}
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
        <div class={cls(n)} style={sty(n)} title={n.title ?? null} data-testid={n.testid ?? null}>{@html n.html ?? ''}</div>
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
        <details class={cls(n)} use:setopen={n.open} data-testid={n.testid ?? null}>
            <summary onpointerdown={(e) => e.stopPropagation()}>{n.summary ?? ''}</summary>
            {@render kids(n)}
        </details>
    {:else if n.el === 'link'}
        <!-- `lit-card:` and `lit-page:` stay in the app: they focus a card or open a page -->
        <a class={cls(n)} href={n.href} target="_blank" rel="noreferrer" title={n.title ?? null} onpointerdown={(e) => e.stopPropagation()}
            onclick={(e) => { if (String(n.href ?? '').startsWith('lit-')) { e.preventDefault(); followDest(n.href); } }}>{n.text ?? n.href}</a>
    {:else}
        <!-- an unknown node degrades to a container: page-authored trees
             keep their children instead of vanishing -->
        <div class={cls(n)} title={n.title ?? null}>{@render kids(n)}{n.text ?? ''}</div>
    {/if}
{/snippet}

<!-- `data-face-local`: a split face keeps per-viewer state outside the
     page (spec ui.face.local.split); the e2e suite reads it -->
<div class="rt-root" data-face-local={tree?.local ? 'true' : null}>{@render node(tree)}</div>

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
    @import "./app/styles/desks/win98.css";
    @import "./app/styles/desks/classic-mac.css";
    @import "./app/styles/desks/tunnel.css";
    @import "./app/styles/desks/office-interop.css";
    @import "./app/styles/desks/shared-folders.css";
    @import "./app/styles/desks/impostor-demo.css";
    @import "./app/styles/desks/google-oauth.css";
    @import "./app/styles/cards-repl.css";
</style>
