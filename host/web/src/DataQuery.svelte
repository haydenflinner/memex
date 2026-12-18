<script lang="ts">
    import {
        DATA_QUERY_AGGS,
        DATA_QUERY_MARKS,
        DATA_QUERY_OPS,
        DataQueryModel,
        type DataQueryProps,
    } from './ui/dataquery.gen.svelte';

    let props: DataQueryProps = $props();
    const m = new DataQueryModel(() => props);
</script>

<div class="symhead">
    <span class="symkind">query</span>
    <b>▦ {props.name}</b>
    <span class="symdim" style:flex="1"></span>
    <button onclick={() => props.onclose()}>×</button>
</div>

{#if !m.okCols.length}
    <div class="symdim">no queryable columns — headers must be identifier-shaped (`kwh`, not `kwh (kWh)` carries one though)</div>
{:else}
    <div class="dqrow">
        <span class="dqlabel">cols</span>
        {#each m.cols as c (c.name)}
            <label class="dqcol" class:dqnum={c.num} title={c.ok ? (c.num ? 'numeric column' : 'column') : 'not a queryable name'}>
                <input
                    type="checkbox"
                    disabled={!c.ok}
                    checked={m.selCols.has(c.name)}
                    onchange={() => m.toggleCol(c.name)}
                />{c.name}</label
            >
        {/each}
    </div>

    {#each m.filters as f, i (i)}
        <div class="dqrow">
            <span class="dqlabel">filter</span>
            <select bind:value={f.col}>
                {#each m.okCols as c}<option value={c}>{c}</option>{/each}
            </select>
            <select bind:value={f.op}>
                {#each DATA_QUERY_OPS as o}<option value={o}>{o}</option>{/each}
            </select>
            <input class="dqval" bind:value={f.val} placeholder={m.colOf(f.col)?.num ? '42' : '"text"'} />
            <button title="drop this filter" onclick={() => m.dropFilter(i)}>−</button>
        </div>
    {/each}
    <div class="dqrow">
        <button onclick={() => m.addFilter()}>+ filter</button>
        <span class="dqlabel">sort</span>
        <select bind:value={m.sortCol}>
            <option value="">—</option>
            {#each m.okCols as c}<option value={c}>{c}</option>{/each}
        </select>
        <select bind:value={m.sortDesc} disabled={!m.sortCol}>
            <option value={true}>desc</option>
            <option value={false}>asc</option>
        </select>
        <span class="dqlabel">take</span>
        <input class="dqtake" bind:value={m.takeN} placeholder="n" />
    </div>

    <div class="dqrow">
        <span class="dqlabel">group</span>
        <select bind:value={m.groupCol}>
            <option value="">—</option>
            {#each m.okCols as c}<option value={c}>{c}</option>{/each}
        </select>
        {#each m.aggs as a, i (i)}
            <select bind:value={a.fn}>
                {#each DATA_QUERY_AGGS as g}<option value={g}>{g}</option>{/each}
            </select>
            {#if a.fn !== 'count'}
                <select bind:value={a.col}>
                    {#each m.okCols as c}<option value={c}>{c}</option>{/each}
                </select>
            {/if}
            <button title="drop" onclick={() => m.dropAgg(i)}>−</button>
        {/each}
        <button disabled={!m.groupCol} onclick={() => m.addAgg()}>+ agg</button>
        <label class="dqcol"><input type="checkbox" bind:checked={m.distinct} />distinct</label>
    </div>

    <div class="dqrow">
        <span class="dqlabel">derive</span>
        <input class="dqval" bind:value={m.deriveText} placeholder="new_col = expr — bare names are columns, $x is a let" />
    </div>

    <div class="dqrow">
        <span class="dqlabel">chart</span>
        <select bind:value={m.mark}>
            {#each DATA_QUERY_MARKS as mk}<option value={mk}>{mk}</option>{/each}
        </select>
        <span class="dqlabel">x</span>
        <select bind:value={m.xCol}>
            <option value="">—</option>
            {#each m.okCols as c}<option value={c}>{c}</option>{/each}
        </select>
        <span class="dqlabel">y</span>
        <select bind:value={m.yCol}>
            <option value="">—</option>
            {#each m.okCols as c}<option value={c}>{c}</option>{/each}
        </select>
    </div>

    <pre class="dqsrc">{m.tableSrc}</pre>
    {#if m.chartSrc}<pre class="dqsrc dqchart">{m.chartSrc}</pre>{/if}

    <div class="symactions">
        <input class="dqfn" bind:value={m.fnName} spellcheck="false" />
        <button onclick={() => props.onemit(m.tableSrc)}>+ table card</button>
        <button disabled={!m.chartSrc} title={m.chartSrc ? 'emit a Gribouille plot card' : 'pick an x and y column first'} onclick={() => m.emitChart()}>+ plot card</button>
        <button onclick={() => m.copy()}>{m.copied ? 'copied ✓' : 'copy'}</button>
    </div>
{/if}

<style>
    /* The panel chrome (.symmenu position/border) is the host's, these
       style only this component's innards. */
    .symhead {
        display: flex;
        gap: 8px;
        align-items: baseline;
    }
    .symkind,
    .symdim {
        opacity: 0.6;
    }
    .symactions {
        display: flex;
        gap: 6px;
        flex-wrap: wrap;
        margin-top: 4px;
    }
    button {
        font: inherit;
        color: inherit;
        background: var(--panel);
        border: 1px solid var(--border);
        border-radius: 4px;
        padding: 2px 8px;
        cursor: pointer;
        min-height: 24px;
    }
    button:disabled {
        opacity: 0.4;
        cursor: default;
    }
    input,
    select {
        background: var(--panel);
        color: var(--text);
        border: 1px solid var(--border);
        border-radius: 4px;
        font: inherit;
        padding: 1px 5px;
        min-width: 0;
    }
    select {
        max-width: 130px;
    }
    input[type='checkbox'] {
        accent-color: var(--text);
    }
    .dqrow {
        display: flex;
        gap: 5px;
        align-items: center;
        flex-wrap: wrap;
        margin: 3px 0;
    }
    .dqlabel {
        opacity: 0.55;
    }
    .dqcol {
        display: inline-flex;
        gap: 3px;
        align-items: center;
        white-space: nowrap;
    }
    .dqcol.dqnum {
        text-decoration: underline dotted var(--border);
        text-underline-offset: 3px;
    }
    .dqval {
        flex: 1;
        min-width: 90px;
    }
    .dqtake {
        width: 44px;
    }
    .dqfn {
        width: 130px;
        flex: none;
    }
    .dqsrc {
        margin: 4px 0 0;
        padding: 5px 7px;
        background: var(--panel);
        border: 1px solid var(--border);
        border-radius: 4px;
        white-space: pre-wrap;
        font-size: 11px;
        line-height: 1.35;
        color: var(--dim);
    }
    .dqchart {
        border-style: dashed;
    }
</style>
