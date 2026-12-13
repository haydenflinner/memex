<script lang="ts">
    // The `plate` kind's registered host face (ICardFace@1
    // `structured`): the pushed-to-layer card — its pixels live on the
    // page canvas and this frame keeps the edit-mode handles (rename,
    // resize, pull back up). Reduced-GPU mode shows the payload like an
    // image card.
    import type { PageCard } from './page';
    import { app } from './app/state/app.svelte';
    import { ui } from './app/state/ui.svelte';
    import { imageName } from './cardpayload';
    import { imageSrc } from './app/remotemedia';
    import { cardOpacity } from './app/plates';
    import { renameImageCard, spriteGripDown, spriteGripMove, spriteGripUp } from './app/sprites';
    import { pressThrough } from './app/links';
    import { onPointerDown } from './app/pointer';
    import { cardEditing } from './app/editmode';

    let { card }: { card: PageCard } = $props();
</script>

<div class="plateframe">
    {#if app.gpuReduced && imageSrc(card.text)}
        <!-- Reduced mode: the pixels never reach a raster layer, so
             the payload shows like an image card would. The inner
             frame clips — plateframe itself can't, its edit-mode
             name input overhangs the top. -->
        <div class="degplate" style:opacity={cardOpacity(card) < 1 ? cardOpacity(card) : undefined}>
        {#if card.crop}
            {@const cw = Math.max(card.crop[2] - card.crop[0], 1e-4)}
            {@const ch = Math.max(card.crop[3] - card.crop[1], 1e-4)}
            <img
                class="cardimg crop"
                src={imageSrc(card.text)}
                alt={imageName(card.text)}
                draggable="false"
                onpointerdown={(e) => pressThrough(e, ui.phoneFlow, onPointerDown)}
                style="width:{100 / cw}%;height:{100 / ch}%;left:{(-card.crop[0] / cw) * 100}%;top:{(-card.crop[1] / ch) * 100}%"
            />
        {:else}
            <img class="cardimg" src={imageSrc(card.text)} alt={imageName(card.text)} draggable="false" onpointerdown={(e) => pressThrough(e, ui.phoneFlow, onPointerDown)} />
        {/if}
        </div>
    {/if}
    {#if cardEditing(card.id)}
        <input
            class="imagename"
            value={imageName(card.text)}
            placeholder="image-name-here"
            spellcheck="false"
            oninput={(e) => renameImageCard(card.id, e.currentTarget.value)}
            onpointerdown={(e) => e.stopPropagation()}
        />
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
            class="spritegrip imagegrip"
            title="drag to resize"
            onpointerdown={(e) => spriteGripDown(e, card.id)}
            onpointermove={spriteGripMove}
            onpointerup={spriteGripUp}
            onpointercancel={spriteGripUp}
        ></div>
    {:else}
        <span class="imagetag">▤ {imageName(card.text)}</span>
    {/if}
</div>
