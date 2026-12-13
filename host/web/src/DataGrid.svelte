<script lang="ts">
    // DataGrid — thin Svelte 5 view over `host/web/memex/ui/datagrid.svelte.lina`.
    // r[impl data.store.grid]
    import { DataGridModel, grabs, type DataGridProps } from './ui/datagrid.gen.svelte';

    let props: DataGridProps = $props();
    const m = new DataGridModel(() => props);
    $effect(() => m.primeEffect());
</script>

<!-- pointer-events: this is the one part of a draw-mode `data` cell
     that takes the mouse (the name row above it stays the drag
     handle). tabindex -1: clicks focus it for the sheet keys. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
    class="datagrid"
    class:doc={props.doc}
    class:transposed={m.tp}
    class:store={!!m.store}
    bind:this={m.wrap}
    bind:clientHeight={m.viewH}
    tabindex="-1"
    role="grid"
    aria-label="editable data table"
    onkeydown={(e) => m.gridKey(e)}
    onscroll={(e) => (m.scrollTop = (e.target as HTMLElement).scrollTop)}
    onpaste={(e) => m.gridPaste(e)}
    onpointerover={(e) => m.colHover(e)}
    onpointerleave={() => props.oncolhover?.(null)}
>
    {#if m.tp}
        <!-- on its side: a row per column, headers down the left -->
        <table class="datatab">
            <tbody>
                {#each m.header as h, dr (dr)}
                    <tr>
                        <th
                            class:dgsel={m.sel?.dr === dr && m.sel?.dc === 0}
                            class:dgehi={props.hi?.has(dr)}
                            style={props.hi?.has(dr) ? `--d:${props.hi.get(dr)!.toFixed(2)}` : ''}
                            title="double-click to rename"
                            onpointerdown={(e) => m.cellDown(e, dr, 0)}
                            ondblclick={() => m.cellDbl(dr, 0)}
                        >{h}{#if m.editing(dr, 0)}<input
                                    class="dgedit"
                                    bind:value={m.editVal}
                                    use:grabs={m.edit?.all ?? false}
                                    onkeydown={(e) => m.editKey(e)}
                                    onblur={() => m.commitEdit()}
                                    spellcheck="false"
                                />{/if}</th
                        >{#each m.rows as row, dc (dc)}<td
                                class:dgsel={m.sel?.dr === dr && m.sel?.dc === dc + 1}
                                title={row[dr] || undefined}
                                onpointerdown={(e) => m.cellDown(e, dr, dc + 1)}
                                ondblclick={() => m.cellDbl(dr, dc + 1)}
                            >{row[dr]}{#if m.editing(dr, dc + 1)}<input
                                        class="dgedit"
                                        bind:value={m.editVal}
                                        use:grabs={m.edit?.all ?? false}
                                        onkeydown={(e) => m.editKey(e)}
                                        onblur={() => m.commitEdit()}
                                        spellcheck="false"
                                    />{/if}</td
                            >{/each}
                    </tr>
                {/each}
            </tbody>
        </table>
    {:else}
        <table class="datatab">
            <thead>
                <tr>
                    {#each m.header as h, dc (dc)}
                        <th
                            class:dgflex={m.columns[dc] === 'wrap'}
                            class:dgsel={m.sel?.dr === 0 && m.sel?.dc === dc}
                            class:dgehi={props.hi?.has(dc)}
                            style={props.hi?.has(dc) ? `--d:${props.hi.get(dc)!.toFixed(2)}` : ''}
                            title="double-click to rename"
                            onpointerdown={(e) => m.cellDown(e, 0, dc)}
                            ondblclick={() => m.cellDbl(0, dc)}
                        >{h}{#if m.editing(0, dc)}<input
                                    class="dgedit"
                                    bind:value={m.editVal}
                                    use:grabs={m.edit?.all ?? false}
                                    onkeydown={(e) => m.editKey(e)}
                                    onblur={() => m.commitEdit()}
                                    spellcheck="false"
                                />{/if}</th
                        >{/each}
                </tr>
            </thead>
            <tbody>
                {#if m.store}
                    <!-- 📒/table-store/grid: sealed rows then the tail as
                         one table, but only the scroll window's rows are
                         in the DOM — spacer rows stand in for the rest -->
                    {#if m.win0 > 0}<tr class="dgspc"><td colspan={m.C} style={`height:${m.win0 * m.rowH}px`}></td></tr>{/if}
                    {#each { length: Math.max(0, m.win1 - m.win0) } as _row, wi}
                        {@const lr = m.win0 + wi}
                        {@const dr = lr + 1}
                        <tr class:dgsealed={m.sealedDr(dr)} title={m.sealedDr(dr) ? 'sealed — read-only' : null}>
                            {#each { length: m.C } as _c, dc}
                                {@const v = m.at(dr, dc)}
                                <td
                                    class:dgsel={m.sel?.dr === dr && m.sel?.dc === dc}
                                    title={v || undefined}
                                    onpointerdown={(e) => m.cellDown(e, dr, dc)}
                                    ondblclick={() => m.cellDbl(dr, dc)}
                                >{#if m.linkOf(v)}<a class="dglink" href={m.linkOf(v)} target="_blank" rel="noopener noreferrer" onpointerdown={(e) => e.stopPropagation()} onclick={(e) => m.openCellLink(e, v)}>{v}</a>{:else}{v}{/if}{#if m.editing(dr, dc)}<input
                                            class="dgedit"
                                            bind:value={m.editVal}
                                            use:grabs={m.edit?.all ?? false}
                                            onkeydown={(e) => m.editKey(e)}
                                            onblur={() => m.commitEdit()}
                                            spellcheck="false"
                                        />{/if}</td
                                >{/each}
                        </tr>
                    {/each}
                    {#if m.win1 < m.bodyN}<tr class="dgspc"><td colspan={m.C} style={`height:${(m.bodyN - m.win1) * m.rowH}px`}></td></tr>{/if}
                {:else}
                    {#each m.rows as row, dr (dr)}
                        <tr>
                            {#each row as v, dc (dc)}
                                <td
                                    class:dgflex={m.columns[dc] === 'wrap'}
                                    class:dgid={m.columns[dc] === 'id'}
                                    class:dgsel={m.sel?.dr === dr + 1 && m.sel?.dc === dc}
                                    title={v || undefined}
                                    onpointerdown={(e) => m.cellDown(e, dr + 1, dc)}
                                    ondblclick={() => m.cellDbl(dr + 1, dc)}
                                    onclick={(e) => m.showFullCell(e, v)}
                                ><span class="dgvalue">{#if m.linkOf(v)}<a class="dglink" href={m.linkOf(v)} target="_blank" rel="noopener noreferrer" onpointerdown={(e) => e.stopPropagation()} onclick={(e) => m.openCellLink(e, v)}>{v}</a>{:else}{v}{/if}</span>{#if m.editing(dr + 1, dc)}<input
                                            class="dgedit"
                                            bind:value={m.editVal}
                                            use:grabs={m.edit?.all ?? false}
                                            onkeydown={(e) => m.editKey(e)}
                                            onblur={() => m.commitEdit()}
                                            spellcheck="false"
                                        />{/if}</td
                                >{/each}
                        </tr>
                    {/each}
                    {#if m.pv?.dropped}
                        <tr><td colspan={m.header.length} class="datamore">… {m.pv.dropped} more rows</td></tr>
                    {/if}
                {/if}
            </tbody>
        </table>
    {/if}
    <div class="dgctl">
        <button title="add a row" onpointerdown={(e) => e.stopPropagation()} onclick={() => m.addRow()}
            >+ row</button
        >
        <button title="add a column" onpointerdown={(e) => e.stopPropagation()} onclick={() => m.addCol()}
            >+ col</button
        >
        <button title="download this table as csv" onpointerdown={(e) => e.stopPropagation()} onclick={() => m.download()}
            >⤓ csv</button
        >
        <button title="download this table as an Excel workbook" onpointerdown={(e) => e.stopPropagation()} onclick={() => m.downloadXls()}
            >⤓ xlsx</button
        >
        {#if m.store}
            <button
                title="seal the tail into a segment and merge small segments"
                onpointerdown={(e) => e.stopPropagation()}
                onclick={() => props.oncompact?.()}>⬡ compact</button
            >
            <span class="dgro" class:dgroflash={m.roNote}>
                ⬡ {m.sealedN.toLocaleString()} sealed rows — read-only · edits land in the tail
            </span>
        {/if}
    </div>
</div>
{#if m.fit}
    <section class="dgfullcell" popover="auto" aria-label="Full cell value" bind:this={m.fullCell}>
        <button type="button" aria-label="Close full cell value" onclick={() => m.fullCell?.hidePopover()}>×</button>
        <div>{m.fullValue}</div>
    </section>
{/if}

<style>
    /* Mirrors the `.datatab` rules App.svelte scopes to its own
       elements — component styles don't inherit the parent's scope. */
    .datagrid {
        pointer-events: auto;
        outline: none;
        overflow-x: auto;
        max-width: 100%;
    }
    .datagrid.doc:not(.transposed) .datatab {
        width: 100%;
    }
    .datagrid.doc:not(.transposed) .datatab td {
        white-space: normal;
        max-width: none;
        overflow-wrap: break-word;
    }
    .datatab {
        border-collapse: collapse;
        font: inherit;
        color: var(--text);
    }
    .datatab th {
        position: relative;
        text-align: left;
        font-weight: 600;
        color: var(--dim);
        padding: 2px 10px 2px 8px;
        border-bottom: 1px solid var(--border);
        white-space: nowrap;
        cursor: default;
        user-select: none;
    }
    .datagrid:not(.store) .datatab td { height: 36px; }
    .datatab td {
        position: relative;
        padding: 1px 10px 1px 8px;
        white-space: nowrap;
        max-width: 220px;
        overflow: hidden;
        text-overflow: ellipsis;
        cursor: default;
        user-select: none;
    }
    .datagrid:not(.store, .transposed) .datatab {
        width: 100%;
        font-family: system-ui, sans-serif;
        font-variant-numeric: tabular-nums;
    }
    .datagrid:not(.store, .transposed) .datatab :is(th, td) {
        padding: 3px 8px;
        vertical-align: top;
    }
    .datagrid:not(.store, .transposed) .datatab :is(th, td):not(.dgflex, .datamore) {
        width: 1%;
        max-width: none;
    }
    .datagrid:not(.store, .transposed) {
        overflow-x: auto;
    }
    /* A URL cell is a link. It keeps the cell's one-line box: no wrap, no
       taller row when it is pressed. */
    .dglink {
        color: var(--accent, #b0127a);
        text-decoration: underline;
        text-underline-offset: 2px;
        white-space: nowrap;
        cursor: pointer;
        pointer-events: auto;
    }

    .dgflex .dgvalue {
        min-width: 144px;
        max-width: 280px;
        display: -webkit-box;
        -webkit-box-orient: vertical;
        -webkit-line-clamp: 3;
        line-clamp: 3;
        overflow: hidden;
        white-space: normal;
        overflow-wrap: anywhere;
    }
    .dgid .dgvalue {
        display: block;
        max-width: 14ch;
        overflow: hidden;
        text-overflow: ellipsis;
    }
    .dgfullcell {
        position: fixed;
        inset: auto 0 max(16px, env(safe-area-inset-bottom)) 0;
        width: min(440px, calc(100% - 32px));
        max-height: 35dvh;
        box-sizing: border-box;
        padding: 10px 14px 14px;
        border: 1px solid var(--border);
        border-radius: 8px;
        background: var(--paper);
        color: var(--text);
        box-shadow: 0 4px 20px #0003;
        font: 14px/1.5 system-ui, sans-serif;
        white-space: pre-wrap;
        overflow-wrap: anywhere;
        pointer-events: auto;
    }
    .dgfullcell button {
        float: right;
        margin-left: 8px;
        min-width: 32px;
        min-height: 32px;
        border: 1px solid var(--border);
        border-radius: 4px;
        background: var(--input);
        color: inherit;
        font: inherit;
    }
    .datatab tbody tr:nth-child(even) {
        background: var(--editor-bg85);
    }
    .datagrid.doc {
        font-size: 16px;
    }
    .datagrid.doc .datatab td,
    .datagrid.doc .datatab th {
        padding: 3px 12px 3px 10px;
    }
    .datamore {
        color: var(--faint);
        font-style: italic;
    }
    /* store mode: the grid itself scrolls and only the window's rows
       exist; the spacers hold the rest of the table's height */
    .datagrid.store {
        overflow-y: auto;
        max-height: min(70vh, 560px);
    }
    .datatab .dgspc td {
        padding: 0;
        border: none;
    }
    /* a sealed row: same cells, dimmer, and the cursor says no edits */
    .datatab tr.dgsealed td {
        color: var(--dim);
        cursor: not-allowed;
    }
    .dgro {
        align-self: center;
        color: var(--faint);
        font-size: 11px;
        font-style: italic;
        padding-left: 4px;
    }
    .dgroflash {
        color: var(--accent);
    }
    /* dependency-lit header. The warm glow a const decl gets in the
       editor (cm-dephi), here on the column it feeds */
    .datatab th.dgehi {
        background: rgba(245, 166, 35, calc(0.15 + var(--d, 0.5) * 0.55));
        animation: dgpulse 0.9s ease-in-out infinite;
    }
    @keyframes dgpulse {
        50% {
            background: rgba(245, 166, 35, calc(0.05 + var(--d, 0.5) * 0.2));
        }
    }
    /* the selected cell. Inside the border so the table doesn't shift */
    .dgsel {
        outline: 1.5px solid var(--accent);
        outline-offset: -1.5px;
    }
    .datagrid:focus-within .dgsel {
        outline-color: var(--accent);
    }
    /* in-place editor: an overlay input,
       covers the cell, commits on blur/Enter, Esc walks away */
    .dgedit {
        position: absolute;
        inset: 0;
        box-sizing: border-box;
        font: inherit;
        color: var(--text);
        background: var(--input);
        border: none;
        outline: 1.5px solid var(--accent);
        padding: inherit;
        caret-color: var(--accent);
        user-select: text;
    }
    .datagrid:not(.store, .transposed) .dgedit {
        width: 100%;
    }
    .dgctl {
        display: flex;
        gap: 4px;
        padding: 3px 6px 4px;
    }
    .dgctl button {
        border: 1px solid var(--border);
        background: var(--input);
        color: var(--text);
        border-radius: 3px;
        font-size: 11px;
        line-height: 1;
        padding: 1px 7px;
        cursor: pointer;
    }
    .dgctl button:hover {
        color: var(--accent);
        border-color: var(--accent);
    }
    /* a finger needs 24px (WCAG 2.5.8; the corpus sweep's phone.targets) */
    @media (pointer: coarse) {
        .dgctl button {
            min-height: 24px;
            font-size: 12px;
        }
    }
    @media print {
        .dgctl,
        .dgfullcell {
            display: none !important;
        }
    }
</style>
