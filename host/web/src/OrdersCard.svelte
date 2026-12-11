<script lang="ts">
    import { OrdersCardModel, type OrdersCardProps } from './ui/orderscard.gen.svelte';

    let props: OrdersCardProps = $props();
    const m = new OrdersCardModel(() => props);
</script>

<div class="orders">
    <div class="ord-head">▤ orders{m.owner && m.owner !== m.me ? ` · for ${m.owner.slice(0, 10)}…` : ''}</div>

    {#each m.incoming as o (m.key(o))}
        <div class="row">
            <span class="who">{o.who.slice(0, 10)}…</span>
            <span class="desc" title={o.desc}>{o.desc}</span>
            {#if o.via}<span class="via" title="this buyer came through ad {o.via}">via ad</span>{/if}
            <span class="c">{o.c}c</span>
            {#if m.done[m.key(o)]}
                <span class="done">{m.done[m.key(o)]}</span>
            {:else if m.me === m.owner}
                <input class="ref" placeholder="page:… or blob:…" bind:value={m.deliverWhat[m.key(o)]} />
                <button disabled={m.busy[m.key(o)]} onclick={() => m.deliver(o)}>deliver</button>
            {:else}
                <span class="dim">open</span>
            {/if}
        </div>
    {/each}

    {#each m.sent as o (m.key(o))}
        {@const ds = m.deliveries.get(m.key(o)) ?? []}
        <div class="row sent">
            <span class="who">→ {o.to.slice(0, 10)}…</span>
            <span class="desc" title={o.desc}>{o.desc}</span>
            {#if o.via}<span class="via" title="you came through ad {o.via}">via ad</span>{/if}
            <span class="c">{o.c}c</span>
            {#if ds.length}<span class="deliv" title={ds[0].what}>✓ {ds[0].what}</span>{/if}
            {#if m.done[m.key(o)]}
                <span class="done">{m.done[m.key(o)]}</span>
            {:else if o.who === m.me}
                <button disabled={m.busy[m.key(o)]} onclick={() => m.pay(o)}>{ds.length ? 'pay' : 'pay anyway'}</button>
                <button disabled={m.busy[m.key(o)]} onclick={() => m.refund(o)}>refund</button>
            {/if}
        </div>
    {/each}

    {#if !m.incoming.length && !m.sent.length}
        <div class="empty">no orders — the queue is quiet</div>
    {/if}
    {#if m.err}<div class="err">{m.err}</div>{/if}
</div>

<style>
    .orders {
        border: 1px dashed var(--line, #8888);
        border-radius: 8px;
        padding: 8px 12px;
        font-size: 12px;
        max-height: 220px;
        overflow-y: auto;
    }
    .ord-head {
        color: var(--dim, #888);
        font-size: 11px;
        letter-spacing: 0.06em;
        text-transform: uppercase;
        margin-bottom: 6px;
    }
    .row {
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 3px 0;
    }
    .who {
        color: var(--dim, #888);
        font-family: monospace;
        font-size: 10px;
        min-width: 72px;
    }
    .via {
        color: var(--dim, #888);
        font-size: 10px;
        font-style: italic;
        border: 1px solid var(--line, #8888);
        border-radius: 4px;
        padding: 0 5px;
    }
    .desc {
        flex: 1;
        min-width: 80px;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    .c {
        font-variant-numeric: tabular-nums;
    }
    .ref {
        border: 1px solid var(--line, #8888);
        border-radius: 4px;
        background: transparent;
        color: inherit;
        font: inherit;
        font-size: 11px;
        padding: 1px 6px;
        width: 110px;
    }
    button {
        border: 1px solid currentColor;
        border-radius: 4px;
        background: transparent;
        color: inherit;
        cursor: pointer;
        font: inherit;
        font-size: 11px;
        padding: 1px 8px;
    }
    button:disabled {
        opacity: 0.4;
        cursor: default;
    }
    .done {
        color: var(--ok, #4a4);
    }
    .deliv {
        color: var(--ok, #4a4);
        font-size: 11px;
        max-width: 120px;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    .dim {
        color: var(--dim, #888);
        font-size: 11px;
    }
    .empty {
        color: var(--dim, #888);
        font-size: 11px;
        padding: 6px 0;
        text-align: center;
    }
    .err {
        color: var(--bad, #a44);
        font-size: 11px;
        margin-top: 4px;
    }
</style>
