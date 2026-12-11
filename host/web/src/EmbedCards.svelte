<script lang="ts">
    import { onMount } from 'svelte';
    import EmbedNodeView from './EmbedNode.svelte';
    import { EmbedCardsModel, type EmbedCardsProps } from './ui/embedcards.gen.svelte';

    let props: EmbedCardsProps = $props();
    const m = new EmbedCardsModel(() => props);
    $effect(() => m.cardsEffect());
    onMount(() => m.mount());
</script>

<div class="embed-projection">
    {#if m.loading}<p role="status">Loading embedded pages…</p>{/if}
    {#if m.error}<p role="alert">Embedded pages could not load: {m.error}</p><button onclick={() => void m.refresh()}>Retry</button>{/if}
    {#each m.nodes as node}<EmbedNodeView {node} />{/each}
</div>

<style>
    .embed-projection { pointer-events: auto; user-select: text; max-height: 640px; overflow: auto; }
    :global(.cards.phoneflow) .embed-projection { zoom: calc(1 / var(--fz, 1)); }
    button { min-height: 36px; }
</style>
