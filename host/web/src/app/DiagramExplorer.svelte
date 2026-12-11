<script lang="ts">
    // "Blow up diagram": the most-of-screen explorer. A thin view; the
    // state, the keys and the words live in `nina/app/diagramexplorer`
    // and the graph in `nina/diagrama11y`.
    // r[impl app.a11y.diagram-explorer]
    import {
        explorer,
        explorerClose,
        explorerFocus,
        explorerKey,
        explorerZoom,
        explorerReset,
        explorerSound,
        explorerFull,
        explorerWheel,
        explorerDragStart,
        explorerDragMove,
        explorerDragEnd,
        haloBox,
    } from './diagramexplorer.gen.svelte';
    import { walkText } from '../diagrama11y.gen.ts';

    let sheet: HTMLElement | undefined = $state();
    let stage: HTMLElement | undefined = $state();
    // The sheet loads lazily, after the press that opened it: take the
    // focus once the stage is in the page.
    $effect(() => {
        stage?.focus();
    });
    const g = $derived(explorer.graph);
    const node = $derived(g ? g.nodes[explorer.focus] : null);
    const halo = $derived(g ? haloBox(g, explorer.focus) : null);
    const scene = $derived(explorer.scene);
    const vb = $derived(scene ? `0 0 ${scene.w} ${scene.h}` : `${explorer.figX} ${explorer.figY} ${explorer.figW} ${explorer.figH}`);
    const vbW = $derived(scene ? scene.w : explorer.figW);
    const vbH = $derived(scene ? scene.h : explorer.figH);
    const haloPad = $derived(Math.max(3, (vbW || 100) / 160));
    const order = $derived(g ? g.nodes.filter((n) => n.has_box && n.id !== g.root) : []);
    const walk = $derived(g ? walkText(g, explorer.walk) : '');
    const level = (id: number) => (g ? g.nodes[id].depth + 1 : 1);
    const nid = (id: number) => `dx-n-${id}`;

    function onFullChange() {
        explorer.full = !!document.fullscreenElement;
    }
</script>

<svelte:document onfullscreenchange={onFullChange} />

<div class="dx-veil" role="presentation" onpointerdown={(e) => { if (e.target === e.currentTarget) explorerClose(); }}>
    <div
        class="dx-sheet"
        class:dx-full={explorer.full}
        bind:this={sheet}
        role="dialog"
        aria-modal="true"
        aria-labelledby="dx-title"
        aria-describedby="dx-help"
        tabindex="-1"
        onkeydown={(e) => explorerKey(e, sheet ?? null)}
    >
        <header class="dx-head">
            <span class="dx-mark" aria-hidden="true">⤢</span>
            <h2 id="dx-title">{explorer.title}</h2>
            <span class="dx-kind">{g?.kind === 'figure' ? 'figure' : g?.kind === 'array' ? 'list' : 'live value'}</span>
            <div class="dx-tools" role="toolbar" aria-label="Diagram view">
                <button type="button" title="Zoom out (−)" aria-label="Zoom out" onclick={() => explorerZoom(0.8)}>−</button>
                <span class="dx-zoom" aria-hidden="true">{Math.round(explorer.zoom * 100)}%</span>
                <button type="button" title="Zoom in (+)" aria-label="Zoom in" onclick={() => explorerZoom(1.25)}>+</button>
                <button type="button" title="Fit (0)" aria-label="Reset zoom to fit" onclick={explorerReset}>Fit</button>
                <button type="button" class="dx-sound" title="Sound (S)" aria-label="Sound" aria-pressed={explorer.sound} onclick={explorerSound}>{explorer.sound ? '♪ on' : '♪ off'}</button>
                <button type="button" title={explorer.full ? 'Leave fullscreen (F)' : 'Fullscreen (F)'} aria-label={explorer.full ? 'Leave fullscreen' : 'Fullscreen'} aria-pressed={explorer.full} onclick={() => explorerFull(sheet ?? null)}>{explorer.full ? '⤡' : '⛶'}</button>
                <button type="button" class="dx-close" title="Close (Esc)" aria-label="Close diagram explorer" onclick={explorerClose}>✕</button>
            </div>
        </header>
        <div class="dx-body">
            <div
                class="dx-stage"
                bind:this={stage}
                role="tree"
                tabindex="0"
                aria-label="{explorer.title} diagram, {g?.nodes.length ?? 0} parts"
                aria-activedescendant={nid(explorer.focus)}
                onwheel={explorerWheel}
                onpointerdown={explorerDragStart}
                onpointermove={explorerDragMove}
                onpointerup={explorerDragEnd}
                onpointercancel={explorerDragEnd}
            >
                {#if g}
                    <div class="dx-canvas" style:transform="translate({explorer.panX}px, {explorer.panY}px) scale({explorer.zoom})">
                        {#if !scene}
                            <div class="dx-fig">{@html explorer.figSvg}</div>
                        {/if}
                        <svg class="dx-svg" viewBox={vb} preserveAspectRatio="xMidYMid meet" role="presentation">
                            <defs>
                                <marker id="dx-arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
                                    <path d="M0 0 L10 5 L0 10 z" class="dx-arrowhead" />
                                </marker>
                            </defs>
                            {#if scene}
                                {#each scene.arrows as a, ai (ai)}
                                    <path class="dx-edge dx-edge-{a.kind}" d={a.d} marker-end={a.kind === 'ptr' ? 'url(#dx-arrow)' : undefined} />
                                    {#if a.name}<text class="dx-edge-label" x={a.lx} y={a.ly} text-anchor="middle">{a.name}</text>{/if}
                                {/each}
                                {#each scene.boxes as b (b.id)}
                                    <!-- svelte-ignore a11y_click_events_have_key_events (the keyboard path is the stage: aria-activedescendant + arrow keys) -->
                                    <g
                                        id={nid(b.id)}
                                        class="dx-node"
                                        class:dx-on={b.id === explorer.focus}
                                        role="treeitem"
                                        tabindex="-1"
                                        aria-level={level(b.id)}
                                        aria-selected={b.id === explorer.focus}
                                        aria-label={g.nodes[b.id].label}
                                        onpointerdown={(e) => e.stopPropagation()}
                                        onclick={() => explorerFocus(b.id)}
                                    >
                                        <rect x={b.x} y={b.y} width={b.w} height={b.h} rx="8" class="dx-box dx-box-{b.role}" />
                                        <text x={b.x + b.w / 2} y={b.y + 22} text-anchor="middle" class="dx-box-title">{b.title.length > 18 ? b.title.slice(0, 17) + '…' : b.title}</text>
                                        {#if b.sub}<text x={b.x + b.w / 2} y={b.y + 40} text-anchor="middle" class="dx-box-sub">{b.sub.length > 20 ? b.sub.slice(0, 19) + '…' : b.sub}</text>{/if}
                                    </g>
                                {/each}
                            {:else}
                                <!-- one transparent hit box per figure part, in figure units -->
                                <g
                                    id={nid(g.root)}
                                    role="treeitem"
                                    tabindex="-1"
                                    aria-level="1"
                                    aria-selected={g.root === explorer.focus}
                                    aria-label={g.nodes[g.root].label}
                                ></g>
                                {#each order as n (n.id)}
                                    <!-- svelte-ignore a11y_click_events_have_key_events (the keyboard path is the stage: aria-activedescendant + arrow keys) -->
                                    <rect
                                        id={nid(n.id)}
                                        class="dx-hit"
                                        role="treeitem"
                                        tabindex="-1"
                                        aria-level={level(n.id)}
                                        aria-selected={n.id === explorer.focus}
                                        aria-label={n.label}
                                        x={n.x}
                                        y={n.y}
                                        width={Math.max(n.w, 4)}
                                        height={Math.max(n.h, 4)}
                                        onpointerdown={(e) => e.stopPropagation()}
                                        onclick={() => explorerFocus(n.id)}
                                    />
                                {/each}
                            {/if}
                            {#if halo}
                                <rect
                                    class="dx-halo"
                                    data-focus={explorer.focus}
                                    x={halo.x - haloPad}
                                    y={halo.y - haloPad}
                                    width={halo.w + haloPad * 2}
                                    height={halo.h + haloPad * 2}
                                    rx={haloPad * 2}
                                    style:stroke-width="{Math.max(2, vbW / 320)}px"
                                    aria-hidden="true"
                                />
                            {/if}
                        </svg>
                    </div>
                {/if}
            </div>
            <aside class="dx-inspect" aria-label="Focused part">
                {#if g && node}
                    <nav class="dx-crumbs" aria-label="Path">{walk}</nav>
                    <p class="dx-said" data-focus={explorer.focus}>{node.label}</p>
                    {#if explorer.note}<p class="dx-note">{explorer.note}</p>{/if}
                    {#if node.out.length}
                        <h3>Points to</h3>
                        <div class="dx-chips">
                            {#each node.out as e, ei (ei)}
                                {#if e.to >= 0}
                                    <button type="button" class="dx-chip" onclick={() => explorerFocus(e.to)}>{e.name} → {g.nodes[e.to].name}</button>
                                {:else}
                                    <span class="dx-chip dx-chip-null">{e.name} {e.cycle ? '↺ earlier node' : '→ null'}</span>
                                {/if}
                            {/each}
                        </div>
                    {/if}
                    {#if node.inc.length}
                        <h3>Pointed to by</h3>
                        <div class="dx-chips">
                            {#each node.inc as e, ei (ei)}
                                <button type="button" class="dx-chip" onclick={() => explorerFocus(e.from)}>{g.nodes[e.from].name} —{e.name}→</button>
                            {/each}
                        </div>
                    {/if}
                    {#if node.children.length && node.out.length === 0}
                        <h3>Parts</h3>
                        <div class="dx-chips">
                            {#each node.children.slice(0, 24) as c (c)}
                                <button type="button" class="dx-chip" onclick={() => explorerFocus(c)}>{g.nodes[c].name}</button>
                            {/each}
                        </div>
                    {/if}
                    {#if node.fields.length}
                        <h3>Fields</h3>
                        <ul class="dx-fields">{#each node.fields as f}<li>{f}</li>{/each}</ul>
                    {/if}
                {/if}
                <p class="dx-help" id="dx-help">
                    <kbd>←</kbd><kbd>→</kbd> follow pointers · <kbd>↑</kbd><kbd>↓</kbd> parent and parts · <kbd>Home</kbd> start ·
                    <kbd>+</kbd><kbd>−</kbd><kbd>0</kbd> zoom · <kbd>S</kbd> sound · <kbd>F</kbd> fullscreen · <kbd>Esc</kbd> close
                </p>
            </aside>
        </div>
        <div class="dx-live" role="status" aria-live="polite" aria-atomic="true">{explorer.live}</div>
    </div>
</div>

<style>
    .dx-veil {
        position: fixed;
        inset: 0;
        z-index: 9000;
        display: grid;
        place-items: center;
        background: rgba(24, 10, 22, 0.42);
        backdrop-filter: blur(2px);
    }
    .dx-sheet {
        --dx-ink: #1d1720;
        --dx-sub: #6b5d68;
        --dx-line: #e7dde5;
        --dx-paper: #ffffff;
        --dx-tint: #fbf4fa;
        --dx-brand: #9f0f80;
        box-sizing: border-box;
        width: 92vw;
        height: 88vh;
        max-width: 92vw;
        display: flex;
        flex-direction: column;
        background: var(--dx-paper);
        color: var(--dx-ink);
        border-radius: 14px;
        box-shadow: 0 24px 80px rgba(40, 0, 32, 0.35), 0 0 0 1px rgba(159, 15, 128, 0.18);
        overflow: hidden;
        outline: none;
    }
    .dx-sheet.dx-full,
    .dx-sheet:fullscreen {
        width: 100vw;
        height: 100vh;
        max-width: 100vw;
        border-radius: 0;
    }
    .dx-head {
        display: flex;
        align-items: center;
        gap: 10px;
        min-width: 0;
        padding: 10px 14px;
        border-bottom: 1px solid var(--dx-line);
        flex-wrap: wrap;
    }
    .dx-mark {
        color: var(--dx-brand);
        font-size: 18px;
    }
    .dx-head h2 {
        margin: 0;
        font-size: 16px;
        font-weight: 650;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    .dx-kind {
        font-size: 12px;
        color: var(--dx-sub);
        padding: 2px 8px;
        border-radius: 999px;
        background: var(--dx-tint);
    }
    .dx-tools {
        margin-left: auto;
        display: flex;
        align-items: center;
        gap: 4px;
        flex-wrap: wrap;
    }
    .dx-tools button {
        min-width: 34px;
        height: 34px;
        padding: 0 10px;
        border: 1px solid var(--dx-line);
        border-radius: 8px;
        background: var(--dx-paper);
        color: var(--dx-ink);
        font: inherit;
        font-size: 14px;
        cursor: pointer;
    }
    .dx-tools button:hover {
        border-color: var(--dx-brand);
    }
    .dx-tools button:focus-visible,
    .dx-chip:focus-visible {
        outline: 2px solid var(--dx-brand);
        outline-offset: 2px;
    }
    .dx-tools button[aria-pressed='true'] {
        background: var(--dx-brand);
        border-color: var(--dx-brand);
        color: #fff;
    }
    .dx-zoom {
        font-size: 12px;
        color: var(--dx-sub);
        min-width: 40px;
        text-align: center;
        font-variant-numeric: tabular-nums;
    }
    .dx-body {
        flex: 1;
        min-height: 0;
        display: flex;
    }
    .dx-stage {
        position: relative;
        flex: 1;
        min-width: 0;
        overflow: hidden;
        background:
            radial-gradient(circle, rgba(159, 15, 128, 0.07) 1px, transparent 1.2px) 0 0 / 22px 22px,
            var(--dx-paper);
        cursor: grab;
        outline: none;
        touch-action: none;
    }
    .dx-stage:focus-visible {
        box-shadow: inset 0 0 0 2px rgba(159, 15, 128, 0.45);
    }
    .dx-stage:active {
        cursor: grabbing;
    }
    .dx-canvas {
        position: absolute;
        inset: 16px;
        transform-origin: 50% 50%;
    }
    .dx-fig,
    .dx-svg {
        position: absolute;
        inset: 0;
        width: 100%;
        height: 100%;
    }
    .dx-fig :global(svg) {
        width: 100%;
        height: 100%;
        display: block;
    }
    .dx-svg {
        overflow: visible;
    }
    .dx-edge {
        fill: none;
        stroke: #8a7a87;
        stroke-width: 1.6px;
        vector-effect: non-scaling-stroke;
    }
    .dx-edge-tree {
        stroke: #d6c9d3;
        stroke-dasharray: 3 3;
    }
    .dx-edge-null,
    .dx-edge-cycle {
        stroke: #b9a9b5;
    }
    .dx-arrowhead {
        fill: #8a7a87;
    }
    .dx-edge-label {
        font-size: 11px;
        fill: var(--dx-sub);
        font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    }
    .dx-node {
        cursor: pointer;
    }
    .dx-box {
        fill: var(--dx-paper);
        stroke: #b8a7b4;
        stroke-width: 1.4px;
    }
    .dx-box-root {
        fill: var(--dx-tint);
    }
    .dx-box-array,
    .dx-box-cell {
        stroke-dasharray: 4 3;
    }
    .dx-node.dx-on .dx-box {
        fill: #fdf0fa;
        stroke: var(--dx-brand);
    }
    .dx-box-title {
        font-size: 14px;
        font-weight: 650;
        fill: var(--dx-ink);
        font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    }
    .dx-box-sub {
        font-size: 11px;
        fill: var(--dx-sub);
        font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    }
    .dx-hit {
        fill: transparent;
        cursor: pointer;
    }
    .dx-halo {
        fill: rgba(159, 15, 128, 0.08);
        stroke: var(--dx-brand);
        vector-effect: non-scaling-stroke;
        pointer-events: none;
        filter: drop-shadow(0 0 6px rgba(159, 15, 128, 0.55));
        transition: x 140ms ease, y 140ms ease, width 140ms ease, height 140ms ease;
    }
    .dx-inspect {
        box-sizing: border-box;
        width: 320px;
        flex: none;
        overflow: auto;
        padding: 14px 16px;
        border-left: 1px solid var(--dx-line);
        background: var(--dx-tint);
        font-size: 14px;
    }
    .dx-crumbs {
        font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
        font-size: 12px;
        color: var(--dx-brand);
        overflow-wrap: anywhere;
    }
    .dx-said {
        margin: 10px 0;
        font-size: 16px;
        line-height: 1.45;
        overflow-wrap: anywhere;
    }
    .dx-note {
        margin: 0 0 10px;
        color: var(--dx-sub);
        font-size: 13px;
    }
    .dx-inspect h3 {
        margin: 14px 0 6px;
        font-size: 11px;
        text-transform: uppercase;
        letter-spacing: 0.06em;
        color: var(--dx-sub);
    }
    .dx-chips {
        display: flex;
        flex-wrap: wrap;
        gap: 6px;
    }
    .dx-chip {
        border: 1px solid rgba(159, 15, 128, 0.35);
        background: var(--dx-paper);
        color: var(--dx-ink);
        border-radius: 999px;
        padding: 4px 10px;
        font: 12px ui-monospace, SFMono-Regular, Menlo, monospace;
        cursor: pointer;
        max-width: 100%;
        overflow-wrap: anywhere;
        text-align: left;
    }
    .dx-chip:hover {
        border-color: var(--dx-brand);
        color: var(--dx-brand);
    }
    .dx-chip-null {
        cursor: default;
        color: var(--dx-sub);
        border-style: dashed;
    }
    .dx-fields {
        margin: 0;
        padding-left: 18px;
        font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
        font-size: 12px;
    }
    .dx-help {
        margin-top: 18px;
        font-size: 12px;
        color: var(--dx-sub);
        line-height: 1.9;
    }
    .dx-help kbd {
        display: inline-block;
        min-width: 1.4em;
        padding: 0 4px;
        margin-right: 2px;
        border: 1px solid var(--dx-line);
        border-radius: 4px;
        background: var(--dx-paper);
        text-align: center;
        font: 11px ui-monospace, SFMono-Regular, Menlo, monospace;
    }
    .dx-live {
        position: absolute;
        width: 1px;
        height: 1px;
        margin: -1px;
        overflow: hidden;
        clip: rect(0 0 0 0);
        white-space: nowrap;
    }
    @media (max-width: 720px) {
        .dx-sheet {
            width: 100vw;
            max-width: 100vw;
            height: 100dvh;
            border-radius: 0;
        }
        .dx-body {
            flex-direction: column;
        }
        .dx-inspect {
            width: 100%;
            max-height: 40%;
            border-left: 0;
            border-top: 1px solid var(--dx-line);
        }
        .dx-zoom {
            display: none;
        }
        .dx-tools button {
            min-width: 44px;
            height: 44px;
        }
    }
    /* the app's own theme (System, Light or Dark: app/theme), not the
       OS alone */
    :global(:root[data-theme='dark']) .dx-sheet {
        --dx-ink: #f3e9f1;
        --dx-sub: #b9a6b5;
        --dx-line: #3a2c37;
        --dx-paper: #17121a;
        --dx-tint: #211821;
        --dx-brand: #e05cc6;
    }
    :global(:root[data-theme='dark']) .dx-fig {
        background: #fbfaf6;
        border-radius: 10px;
    }
    :global(:root[data-theme='dark']) .dx-box {
        stroke: #6f5d6b;
    }
    :global(:root[data-theme='dark']) .dx-node.dx-on .dx-box {
        fill: #3a1534;
    }
    @media (prefers-reduced-motion: reduce) {
        .dx-halo {
            transition: none;
        }
    }
</style>
