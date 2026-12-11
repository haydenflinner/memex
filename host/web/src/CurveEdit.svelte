<script lang="ts">
    // r[impl ink.layer.curves]
    import { CURVE_S, CurveEditModel, type CurveEditProps } from './ui/curveedit.gen.svelte';

    let props: CurveEditProps = $props();
    const m = new CurveEditModel(() => props);
    $effect(() => m.syncEffect());
</script>

<svg
    bind:this={m.svg}
    class="curve"
    width={CURVE_S}
    height={CURVE_S}
    role="application"
    aria-label="tone curve: drag a knot, double-click to add or remove one"
    onpointermove={(e) => m.move(e)}
    onpointerup={() => m.up()}
    onpointercancel={() => m.up()}
    ondblclick={(e) => m.dbl(e, null)}
>
    <rect x="0" y="0" width={CURVE_S} height={CURVE_S} rx="4" class="bg" />
    <path d="M{m.sx(0)},{m.sy(0)} L{m.sx(1)},{m.sy(1)}" class="diag" />
    <polyline points={m.polylinePoints()} fill="none" stroke="#ffffff" stroke-width="2" />
    {#each m.local as k, i (i)}
        <circle
            cx={m.sx(k[0])}
            cy={m.sy(k[1])}
            r="5"
            fill="#ffffff"
            stroke="#000000"
            stroke-width="1"
            class="knot"
            data-knot={i}
            role="slider"
            aria-valuenow={k[1]}
            tabindex="-1"
            onpointerdown={(e) => m.down(e, i)}
            ondblclick={(e) => m.dbl(e, i)}
        />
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
