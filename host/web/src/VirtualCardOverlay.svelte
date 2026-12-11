<script lang="ts">
    import { onMount } from 'svelte';
    import VirtualCardFace from './VirtualCardFace.svelte';
    import { VirtualCardOverlayModel, type VirtualCardOverlayProps } from './ui/virtualcardoverlay.gen.svelte';

    let props: VirtualCardOverlayProps = $props();
    const m = new VirtualCardOverlayModel(() => props);
    onMount(() => m.mount());
</script>

<div
    bind:this={m.rootEl}
    class="virtualshade"
    data-virtual-overlay
    data-virtual-face={m.face}
    data-virtual-rank={m.current?.rank ?? 0}
    data-virtual-word={m.current?.word ?? ''}
    data-virtual-index={m.index}
    data-virtual-count={m.deck.length}
    data-virtual-sensor={m.sensor}
    data-virtual-beta={m.beta ?? ''}
    data-virtual-z={m.z ?? ''}
    data-virtual-turned={m.turned}
>
    <div class="vbar">
        <button data-virtual-exit onclick={() => props.onclose()}>exit</button>
        <button data-virtual-enable disabled={m.sensor === 'listening'} onclick={() => void m.enableSensors()}>{m.sensor === 'listening' ? 'flip live' : 'enable flip'}</button>
        <button data-virtual-flip onclick={() => m.flip()}>flip</button>
        <button data-virtual-turn onclick={() => m.cycleTurn()}>{m.turnMode}</button>
        <button data-virtual-fullscreen onclick={() => void m.trueFullscreen()}>full</button>
        <span>{m.current ? `${m.index + 1}/${m.deck.length} · ${m.current.word}` : 'empty list'}</span>
    </div>
    {#if m.sensorError}<div class="vsensorerr">{m.sensorError}</div>{/if}

    <div class="vstage" role="application" aria-label="virtual printed card" onpointerdown={(e) => m.stageDown(e)} onpointerup={(e) => m.stageUp(e)}>
        <button class="edge left" data-virtual-prev aria-label="previous card" onclick={() => m.edgeTap(-1)}></button>
        <button class="edge right" data-virtual-next aria-label="next card" onclick={() => m.edgeTap(1)}></button>
        {#if m.current}
            <div class="cardbox" style:width={`${m.fit.width}px`} style:height={`${m.fit.height}px`}>
                <VirtualCardFace word={m.current.word} label={m.current.label} rank={m.current.rank} flora={m.current.flora ?? ''} artH={m.current.artH ?? 0} face={m.face} turned={m.turned} />
            </div>
        {:else}
            <div class="empty">no rows in {props.list}</div>
        {/if}
    </div>
    <div class="vfoot">
        <span>{m.face} · sensor {m.sensor}{m.beta == null ? '' : ` · β ${m.beta.toFixed(0)}°`}{m.z == null ? '' : ` · z ${m.z.toFixed(1)}`}</span>
        <button data-virtual-invert-z onclick={() => m.toggleInvertZ()}>{m.invertZ ? 'z inverted' : 'invert z'}</button>
    </div>
</div>

<style>
    .virtualshade {
        position: fixed;
        inset: 0;
        z-index: 90;
        display: flex;
        flex-direction: column;
        background: #030405;
        color: #eef2f6;
        font: 14px/1.3 system-ui, sans-serif;
        pointer-events: auto;
        user-select: none;
        -webkit-user-select: none;
        touch-action: none;
    }
    .vbar,
    .vfoot {
        min-height: 38px;
        box-sizing: border-box;
        display: flex;
        align-items: center;
        gap: 7px;
        padding: 5px 8px;
        background: rgba(8, 10, 13, 0.92);
        z-index: 3;
    }
    .vbar span,
    .vfoot span {
        margin-left: auto;
        color: #9eabb9;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }
    .vfoot {
        min-height: 28px;
        font-size: 11px;
    }
    .vfoot button {
        font-size: 10px;
        padding: 2px 5px;
    }
    button {
        border: 1px solid #4b5562;
        border-radius: 5px;
        background: #171d24;
        color: #f3f6f8;
        padding: 5px 8px;
        font: inherit;
    }
    button:disabled {
        opacity: 0.5;
    }
    .vsensorerr {
        color: #ff9d9d;
        padding: 3px 8px;
        background: #170c0c;
        z-index: 3;
    }
    .vstage {
        position: relative;
        flex: 1;
        display: grid;
        place-items: center;
        overflow: hidden;
        touch-action: none;
    }
    .cardbox {
        position: relative;
        z-index: 1;
    }
    .edge {
        position: absolute;
        top: 0;
        bottom: 0;
        width: 26%;
        z-index: 2;
        border: 0;
        border-radius: 0;
        background: transparent;
        opacity: 0;
        cursor: pointer;
    }
    .edge.left {
        left: 0;
    }
    .edge.right {
        right: 0;
    }
    .empty {
        color: #9eabb9;
    }
</style>
