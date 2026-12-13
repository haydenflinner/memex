<script lang="ts">
    // The `sheet` kind's registered host face (ICardFace@1 `structured`):
    // the sheetview chrome the App.svelte `card.kind === 'sheet'` branch
    // used to draw — a draggable name header plus the lazy SheetCard grid.
    import type { PageCard } from './page';
    import { sheetNameOf } from './sheetlazy.gen';
    import { app } from './app/state/app.svelte';
    import { crd } from './app/state/crd.svelte';
    import { vp } from './app/state/vp.svelte';
    import { cardDragStart, cardDragMove, cardDragEnd } from './app/carddrag';
    import { cardInside } from './app/containers';
    import { toggleCardZoom } from './app/presentmode';

    let { card }: { card: PageCard } = $props();
</script>

<div class="sheetview">
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
        class="dataname"
        title="worksheet — drag to move"
        onpointerdown={(e) => {
            if ((e.target as HTMLElement).closest('button,input')) return;
            if (!app.cards.some((k) => k.kind === 'container' && cardInside(card, k)))
                cardDragStart(e, card.id);
        }}
        onpointermove={cardDragMove}
        onpointerup={cardDragEnd}
        onpointercancel={cardDragEnd}
    ><span class="datanametxt">▤ {sheetNameOf(card.text)}</span><span class="datasheettag">'{sheetNameOf(card.text)}'!A1 · data("{sheetNameOf(card.text)}")</span><span
            class="databtns"
            ><button
                class="databtn"
                title={vp.cardZoom === card.id
                    ? 'back to the page — esc also backs out'
                    : 'expand — fullscreen the sheet (esc backs out)'}
                onclick={() => toggleCardZoom(card.id)}
                ><svg class="expi" viewBox="0 0 16 16" width="13" height="13" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M9.3 2.7 H13.3 V6.7 M13.3 2.7 L8.7 7.3 M6.7 13.3 H2.7 V9.3 M2.7 13.3 L7.3 8.7"/></svg></button
            ></span
        ></div>
    {#if crd.sheetEval}
        {#await import('./SheetCard.svelte') then { default: SheetCard }}
            <SheetCard {card} ev={crd.sheetEval} tabs={crd.sheetTabs} />
        {/await}
    {:else}
        <div class="datahint">sheet not evaluated</div>
    {/if}
</div>
