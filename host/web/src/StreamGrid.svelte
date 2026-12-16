<script lang="ts">
    // StreamGrid — thin Svelte 5 view over `host/web/memex/ui/streamgrid.svelte.lina`.
    // r[impl data.stream.grid]
    import ShelfBase from "./ShelfBase.svelte";
    import { StreamGridModel, type StreamGridProps } from './ui/streamgrid.gen.svelte';

    let props: StreamGridProps = $props();
    const m = new StreamGridModel(() => props);
    $effect(() => m.openEffect());
</script>

<div class="streamgrid" class:doc={props.doc}>
    {#if props.src.startsWith("base:")}
        <ShelfBase src={props.src} />
    {:else if props.src === "dbsp:meter"}
        {#if m.graph && m.meter}
            <section class="circuit">
                <h3>Paths from A <span>+{m.graph.added} / −{m.graph.removed}</span></h3>
                <div class="paths">Reachable <strong>{m.graph.nodes.join(' · ') || 'none'}</strong></div>
                <div class="controls">
                    {#each ['AB', 'AC', 'BC', 'CB', 'CD'] as edge}
                        {@const on = m.connected(edge[0], edge[1])}
                        <button data-edge={edge} aria-pressed={on} onclick={() => m.edge(edge[0], edge[1])}>
                            {on ? '−' : '+'} {edge[0]} → {edge[1]}
                        </button>
                    {/each}
                </div>
                <h3>Highest costs <span>Top 3</span></h3>
                <div>Watermark <b>{m.meter.mark}</b> · Retained <b>{m.meter.retained}</b></div>
                <table aria-label="Meter readings by cost">
                    <thead><tr><th>Tick</th><th>Units</th><th>As of</th><th>Rate</th><th>Cost</th></tr></thead>
                    <tbody>
                        {#each m.meter.rows as row}
                            <tr>{#each row as value}<td>{value}</td>{/each}</tr>
                        {/each}
                    </tbody>
                </table>
                <div>Changes · ASOF {m.meter.pairs} · Top 3 {m.meter.ranks}</div>
                <div class="controls">
                    <button class="next" onclick={() => m.advance(m.meter.mark + 1)}>Next reading</button>
                    <button class="late" disabled={m.corrected} onclick={() => m.correct()}>Set rate at {m.meter.mark - 1} to 9</button>
                </div>
            </section>
        {/if}
    {:else}
    <div class="sgbar">
        <span
            class="sgbadge"
            class:sgerr={m.info?.state === 'error'}
            data-rows={m.total}
            data-open-ms={m.info?.openMs}
            data-load-ms={m.info?.loadMs}>{m.badge}</span>
        <span class="sgdetail">{m.detail}</span>
        <label class="sggo"
            >row <input
                class="sggoin"
                inputmode="numeric"
                placeholder="#"
                aria-label="go to row"
                spellcheck="false"
                bind:value={m.gotoVal}
                onkeydown={(e) => m.gotoKey(e)}
                onpointerdown={(e) => e.stopPropagation()}
            /></label
        >
    </div>
    <!-- the scroller stands for every row; the DOM holds only the window -->
    <div
        class="sgscroll"
        bind:this={m.wrap}
        bind:clientHeight={m.viewH}
        onscroll={(e) => (m.scrollTop = (e.currentTarget as HTMLElement).scrollTop)}
        onpointerdown={(e) => e.stopPropagation()}
        tabindex="0"
        role="grid"
        aria-rowcount={m.total + 1}
        aria-label="{props.name || 'table'}: {m.badge}"
    >
        <table class="sgtab">
            <thead>
                <tr>
                    <th class="sgnum">#</th>
                    {#each m.header as h, c (c)}<th class:sgright={m.kinds[c] === 'num'}>{h}</th>{/each}
                </tr>
            </thead>
            <tbody>
                {#if m.topY > 0}<tr class="sgspc" aria-hidden="true"><td colspan={m.header.length + 1} style:height="{m.topY}px"></td></tr>{/if}
                {#each m.rows as row, i (m.win0 + i)}
                    <tr class="sgrow" class:sgsel={m.selRow === m.win0 + i} aria-rowindex={m.win0 + i + 2} data-row={m.win0 + i}>
                        <td class="sgnum">{m.rowLabel(i)}</td>
                        {#each row as v, c (c)}<td class:sgright={m.kinds[c] === 'num'} title={v}>{v}</td>{/each}
                    </tr>
                {/each}
                {#if m.botH > 0}<tr class="sgspc" aria-hidden="true"><td colspan={m.header.length + 1} style:height="{m.botH}px"></td></tr>{/if}
            </tbody>
        </table>
    </div>
    <div class="sgasks">
        {#each props.asks ?? [] as a, ai (a.line)}
            {@const ans = m.answers[ai]}
            <div class="sgask" data-ask={a.text}>
                <span class="sgq">{a.text}</span>
                {#if ans?.err}
                    <span class="sga sgerr">⚠ {ans.err}</span>
                {:else if ans?.rows.length}
                    <div class="sgans">
                        <table class="sggroup">
                            <thead><tr>{#each ans.head as h, hi (hi)}<th>{h}</th>{/each}</tr></thead>
                            <tbody>
                                {#each ans.rows as r, ri (ri)}<tr>{#each r as v, vi (vi)}<td>{v}</td>{/each}</tr>{/each}
                            </tbody>
                        </table>
                        <span class="sgmeta">{ans.matched.toLocaleString('en-US')} rows matched · {Math.round(ans.ms)} ms</span>
                    </div>
                {:else if ans}
                    <span class="sga">{ans.text}</span>
                    <span class="sgmeta">{ans.matched.toLocaleString('en-US')} rows · {Math.round(ans.ms)} ms</span>
                {:else}
                    <span class="sga">…</span>
                {/if}
            </div>
        {/each}
        {#if props.onask}
            <input
                class="sgaskin"
                placeholder="ask: sum(qty) by city · count where qty > 500 · id, price where qty > 990"
                aria-label="ask the table"
                spellcheck="false"
                bind:value={m.askVal}
                onkeydown={(e) => m.askKey(e)}
                onpointerdown={(e) => e.stopPropagation()}
            />
        {/if}
    </div>
    {/if}
</div>

<style>
    .circuit { display: grid; gap: 10px; padding: 12px; font-size: 14px; line-height: 1.4; }
    .circuit h3 { display: flex; justify-content: space-between; align-items: baseline; margin: 0; font-size: 17px; }
    .circuit h3 + .paths strong { margin-left: 8px; }
    .circuit h3 span { font-size: 14px; font-weight: 500; }
    .controls { display: flex; gap: 6px; flex-wrap: wrap; }
    .controls + h3 { border-top: 1px solid color-mix(in srgb, currentColor 22%, transparent); padding-top: 14px; }
    .controls button { font: inherit; color: inherit; background: transparent; border: 1px solid currentColor; border-radius: 7px; padding: 7px 9px; cursor: pointer; }
    .controls button[aria-pressed=true], .controls .next { background: #12685d; color: white; border-color: #12685d; }
    .controls button:disabled { opacity: 0.55; }
    .circuit table { border-collapse: collapse; width: 100%; text-align: right; }
    .circuit :is(td,th) { padding: 4px; }
    .circuit thead, .circuit tbody tr:nth-child(even) { background: color-mix(in srgb, currentColor 7%, transparent); }
    .circuit td:last-child { font-weight: bold; }
    .streamgrid {
        pointer-events: auto;
        display: flex;
        flex-direction: column;
        max-width: 100%;
        min-width: 0;
        color: var(--text);
        font-variant-numeric: tabular-nums;
    }
    :global(.card.zoomed) .streamgrid {
        flex: 1;
        min-height: 0;
    }
    .sgbar {
        display: flex;
        flex-wrap: wrap;
        align-items: baseline;
        gap: 4px 10px;
        padding: 3px 8px;
        border-bottom: 1px solid var(--border);
        min-width: 0;
    }
    .sgbadge {
        font-weight: 600;
        color: var(--accent, #b0127a);
        white-space: nowrap;
    }
    .sgerr {
        color: var(--err, #c0392b);
    }
    .sgdetail {
        color: var(--dim);
        font-size: 11px;
        min-width: 0;
        overflow-wrap: anywhere;
    }
    .sggo {
        margin-left: auto;
        color: var(--dim);
        font-size: 11px;
        white-space: nowrap;
    }
    .sggoin {
        width: 8ch;
        font: inherit;
        color: var(--text);
        background: var(--bg, transparent);
        border: 1px solid var(--border);
        border-radius: 4px;
        padding: 1px 4px;
    }
    .sgscroll {
        position: relative;
        height: min(60vh, 440px);
        overflow: auto;
        overscroll-behavior: contain;
        /* the spacer rows resize on every scroll; scroll anchoring would
           move scrollTop to compensate and fight the window */
        overflow-anchor: none;
        outline: none;
        min-width: 0;
    }
    :global(.card.zoomed) .sgscroll {
        height: auto;
        flex: 1;
        min-height: 0;
    }
    .sgtab {
        border-collapse: collapse;
        font: inherit;
        min-width: 100%;
    }
    .sgtab th {
        position: sticky;
        top: 0;
        z-index: 1;
        height: 26px;
        box-sizing: border-box;
        text-align: left;
        font-weight: 600;
        color: var(--dim);
        background: var(--input);
        padding: 0 10px 0 8px;
        border-bottom: 1px solid var(--border);
        white-space: nowrap;
    }
    .sgtab td {
        height: 24px;
        box-sizing: border-box;
        padding: 0 10px 0 8px;
        white-space: nowrap;
        max-width: 220px;
        overflow: hidden;
        text-overflow: ellipsis;
        line-height: 24px;
    }
    .sgtab tr.sgrow {
        height: 24px;
    }
    .sgtab .sgspc td {
        padding: 0;
        border: none;
    }
    .sgnum {
        color: var(--faint, var(--dim));
        text-align: right;
        user-select: none;
    }
    .sgright {
        text-align: right;
    }
    .sgtab tr.sgsel td {
        background: color-mix(in srgb, var(--accent, #b0127a) 18%, transparent);
    }
    .sgasks {
        padding: 4px 8px 6px;
        border-top: 1px solid var(--border);
        display: flex;
        flex-direction: column;
        gap: 3px;
        min-width: 0;
    }
    .sgask {
        display: flex;
        flex-wrap: wrap;
        gap: 2px 10px;
        align-items: baseline;
        min-width: 0;
    }
    .sgq {
        font-family: var(--mono, ui-monospace, monospace);
        color: var(--dim);
        overflow-wrap: anywhere;
    }
    .sga {
        font-weight: 600;
        overflow-wrap: anywhere;
    }
    .sgmeta {
        color: var(--faint, var(--dim));
        font-size: 10px;
    }
    .sgans {
        max-width: 100%;
        overflow-x: auto;
    }
    .sggroup {
        border-collapse: collapse;
        font: inherit;
    }
    .sggroup :is(th, td) {
        padding: 0 8px;
        text-align: left;
        white-space: nowrap;
    }
    .sggroup th {
        color: var(--dim);
        font-weight: 600;
    }
    .sgaskin {
        font: inherit;
        color: var(--text);
        background: transparent;
        border: 1px dashed var(--border);
        border-radius: 4px;
        padding: 2px 6px;
        min-width: 0;
        width: 100%;
        box-sizing: border-box;
    }
</style>
