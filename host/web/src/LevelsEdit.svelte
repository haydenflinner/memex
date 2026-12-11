<script lang="ts">
    // r[impl ink.layer.curves]
    import { LEVELS_S, LevelsEditModel, type LevelsEditProps } from './ui/levelsedit.gen.svelte';

    let props: LevelsEditProps = $props();
    const m = new LevelsEditModel(() => props);
</script>

<svg bind:this={m.svg} class="curve" width={LEVELS_S} height={LEVELS_S} role="application" aria-label="levels: drag the black point, the white point or the gamma handle" onpointermove={(e) => m.move(e)} onpointerup={() => m.up()} onpointercancel={() => m.up()}>
    <rect x="0" y="0" width={LEVELS_S} height={LEVELS_S} rx="4" class="bg" />
    <path d="M{m.sx(0)},{m.sy(0)} L{m.sx(1)},{m.sy(1)}" class="diag" />
    <polyline points={m.polylinePoints()} fill="none" stroke="#ffffff" stroke-width="2" />
    {#each m.handles as item (item.h)}
        <circle cx={m.sx(item.x)} cy={m.sy(item.y)} r="5" fill="#ffffff" stroke="#000000" stroke-width="1" class="knot" data-handle={item.h} role="slider" aria-valuenow={item.x} tabindex="-1" onpointerdown={(e) => m.down(e, item.h)} />
    {/each}
</svg>

<style>
    .curve {
        display: block;
        touch-action: none;
        user-select: none;
    }
    .bg {
        fill: #1d1e22;
    }
    .diag {
        stroke: rgba(255, 255, 255, 0.18);
        stroke-dasharray: 3 3;
    }
    .knot {
        cursor: grab;
        outline: none;
    }
</style>
