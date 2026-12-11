<script lang="ts">
    import { shortPerson } from './venturekit';
    import { VentureCardModel, type VentureCardProps } from './ui/venturecard.gen.svelte';

    let props: VentureCardProps = $props();
    const m = new VentureCardModel(() => props);
    $effect(() => m.ledgerEffect());
</script>

<div class="venture">
    {#if m.venture}
        <div class="head">◆ venture — bookkeeping, not money movement</div>
        {#if m.venture.title}<div class="title">{m.venture.title}</div>{/if}
        {#if m.venture.prose}<p>{m.venture.prose}</p>{/if}
        <table>
            <thead><tr><th>role</th><th>participant</th><th>share</th><th>{m.amount}c order</th></tr></thead>
            <tbody>
                {#each m.venture.shares as s, i}
                    <tr><td>{s.role}</td><td><code>{shortPerson(s.person)}</code></td><td>{s.percent}%</td><td>{m.preview[i]?.amount ?? 0}c</td></tr>
                {/each}
            </tbody>
        </table>
        <div class="row">
            <label>order amount <input type="number" min="1" step="1" bind:value={m.amount} /> c</label>
            <button disabled={!props.hub || m.busy || m.amount <= 0} onclick={() => m.recordOrder()}>{m.busy ? 'paying…' : 'pay + record order'}</button>
        </div>
        <div class="note">Payment is one signed ledger entry per share, never a real-money transfer. A tiny order can round a small share to zero.</div>
        {#if m.venture.orders.length}
            <div class="orders">
                {#each m.venture.orders.slice(-4).reverse() as o}
                    <div><b>{o.id}</b> · {o.amount}c · {o.txs.length} ledger txs · customer <code>{shortPerson(o.customer)}</code></div>
                {/each}
            </div>
        {/if}
        {#if m.done}<div class="ok">{m.done}</div>{/if}
        {#if m.me}
            <div class="ledger">
                <div class="lhead">
                    ledger readback — entries naming you{#if m.myRoles.length} ({m.myRoles.join(', ')}){/if}{#if m.balance !== null} · balance {m.balance}c{/if}
                </div>
                {#each m.legs.slice(-6) as l (l.id)}
                    <div class="leg {l.dir}">
                        <span class="amt">{l.dir === 'received' ? '+' : '−'}{l.amount}c</span>
                        <span>{l.role}</span>
                        <span>{l.order}</span>
                        <span class="dim">{l.dir === 'received' ? 'from' : 'to'} <code>{shortPerson(l.other)}</code></span>
                        <span class="dim">tx <code>{l.id.slice(0, 8)}</code></span>
                    </div>
                {:else}
                    <div class="dim">no ledger entries for this venture name you yet</div>
                {/each}
            </div>
        {/if}
        {#if m.err}<div class="err">{m.err}</div>{/if}
    {:else}
        <div class="err">venture card needs venture:, title:, and share: lines totaling 100%</div>
    {/if}
</div>

<style>
    /* Live in draw mode too: without it the inputs and buttons are dead
       pixels and a click falls through to the canvas (cards-chart.css
       has the same opt-in). */
    .venture { pointer-events: auto; padding: 10px 12px; border: 1px solid var(--line, #8888); border-radius: 8px; font-size: 13px; display: grid; gap: 8px; }
    .head { color: var(--dim, #888); font-size: 11px; letter-spacing: .06em; text-transform: uppercase; }
    .title { font-weight: 650; }
    p { margin: 0; line-height: 1.35; white-space: pre-wrap; }
    table { border-collapse: collapse; width: 100%; }
    th, td { text-align: left; padding: 2px 8px 2px 0; border-bottom: 1px solid var(--line, #8883); }
    th { color: var(--dim, #888); font-size: 11px; font-weight: 500; }
    .row { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
    input, button { font: inherit; border: 1px solid var(--line, #8888); border-radius: 6px; padding: 3px 8px; background: transparent; color: inherit; }
    input { width: 5em; }
    button { cursor: pointer; }
    button:disabled { opacity: .45; cursor: default; }
    .note { color: var(--dim, #888); font-size: 11px; }
    .orders { border-top: 1px solid var(--line, #8885); padding-top: 6px; display: grid; gap: 4px; }
    .ok { color: var(--ok, #4a4); }
    .ledger { border-top: 1px solid var(--line, #8885); padding-top: 6px; display: grid; gap: 3px; }
    .lhead { color: var(--dim, #888); font-size: 11px; }
    .leg { display: flex; gap: 10px; align-items: baseline; flex-wrap: wrap; }
    .leg .amt { font-weight: 650; min-width: 3.2em; }
    .leg.received .amt { color: var(--ok, #4a4); }
    .dim { color: var(--dim, #888); }
    .err { color: var(--bad, #a44); }
</style>
