<script lang="ts">
    import { SaleCardModel, type SaleCardProps } from './ui/salecard.gen.svelte';

    let props: SaleCardProps = $props();
    const m = new SaleCardModel(() => props);
</script>

<div class="sale">
    <span class="tag">◈ for sale</span>
    <span class="desc">{m.doc.desc || (m.what === 'work' ? 'commissions open' : '(unnamed)')}</span>
    <span class="price">{m.price > 0 ? `${m.price}c` : 'offers'}{#if m.price > 0}&thinsp;/&thinsp;{m.per}{/if}</span>
    {#if m.phase === 'ordered'}
        <span class="done">✓ escrowed — waiting on delivery</span>
    {:else}
        <button
            class="buy"
            disabled={!m.canPay || m.phase === 'holding'}
            title={!m.doc.to ? 'no seller named (to:)' : m.bal != null && m.bal < m.price ? `${m.bal}c — not enough` : `${m.escrowS / 3600}h refund window`}
            onclick={() => void m.buy()}
        >{m.phase === 'holding' ? 'escrowing…' : `buy · ${m.price}c`}</button>
    {/if}
    {#if m.phase === 'err'}<span class="err">{m.err}</span>{/if}
</div>

<style>
    .sale {
        display: flex;
        align-items: baseline;
        gap: 10px;
        padding: 10px 12px;
        border: 1px dashed var(--line, #8888);
        border-radius: 8px;
        font-size: 13px;
        flex-wrap: wrap;
    }
    .tag {
        color: var(--dim, #888);
        font-size: 11px;
        letter-spacing: 0.06em;
        text-transform: uppercase;
    }
    .desc {
        flex: 1;
        min-width: 120px;
    }
    .price {
        font-variant-numeric: tabular-nums;
    }
    .buy {
        border: 1px solid currentColor;
        border-radius: 6px;
        padding: 2px 10px;
        background: transparent;
        color: inherit;
        cursor: pointer;
        font: inherit;
    }
    .buy:disabled {
        opacity: 0.4;
        cursor: default;
    }
    .done {
        color: var(--ok, #4a4);
    }
    .err {
        color: var(--bad, #a44);
        font-size: 11px;
        width: 100%;
    }
</style>
