<script lang="ts">
    // HandwritingCard — the handwriting face: a writing surface whose
    // strokes stay in the card's `ink` line and whose SmolVLM read
    // caches on the `read` line. Everything else lives in
    // app/hwcard + app/hwink + hwr.svelte; this view just wires them.
    import { vp } from './app/state/vp.svelte';
    import { crd } from './app/state/crd.svelte';
    import { hwr } from './hwr.svelte';
    import { cardEditing } from './app/editmode';
    import { hwParse, hwInkHash, hwCanvasH } from './app/hwcard';
    import { hwPaint, hwDown, hwMove, hwUp, hwRead, hwClear } from './app/hwink';

    let { card }: { card: any } = $props();
    let hw = $derived(hwParse(card.text));
</script>

<!-- A writing surface, not a text card: strokes stay in the `ink` line
     of the card text and SmolVLM's read caches on the `read` line.
     Write on it — 800ms after the pen lifts the ink rasterizes →
     model → `read <hash> text`. -->
<div class="hwframe">
    <canvas
        class="hwink"
        data-card={card.id}
        width={Math.round(card.w * vp.dpr)}
        height={Math.round(hwCanvasH(card) * vp.dpr)}
        style:width="{card.w}px"
        style:height="{hwCanvasH(card)}px"
        use:hwPaint={`${card.text}|${card.w}x${card.h ?? 0}`}
        onpointerdown={(e) => hwDown(e, card)}
        onpointermove={(e) => hwMove(e, card)}
        onpointerup={(e) => hwUp(e, card)}
        onpointercancel={(e) => hwUp(e, card)}
    ></canvas>
    <div class="hwfoot">
        <span class="hwread">
            {#if crd.hwReading.has(card.id)}
                reading…
            {:else if hw.read && hw.readHash !== hwInkHash(hw.strokes)}
                {hw.read} <span class="hwstale" title="ink changed since this read">◌</span>
            {:else}
                {hw.read}
            {/if}
        </span>
        {#if hwr.phase !== 'ready'}
            <span class="muted small">{hwr.phase === 'off' ? 'write to load SmolVLM' : hwr.detail}</span>
        {/if}
        {#if cardEditing(card.id)}
            <button
                class="audiobtn"
                title="re-read the ink"
                onpointerdown={(e) => { e.stopPropagation(); if (e.button === 0) void hwRead(card.id); }}
            >⟲</button>
            <button
                class="audiobtn"
                title="clear the ink"
                onpointerdown={(e) => { e.stopPropagation(); if (e.button === 0) hwClear(card); }}
            >✕</button>
        {/if}
    </div>
</div>
