<script lang="ts">
    // r[impl ink.gradient-stroke.editor]
    import { DRIVERS, SPACES, PRESETS, DEFAULT_PERIOD, cmapCss, sorted, twoStops, type StrokeCmap } from './gradient';
    import { GradientPenModel, type GradientPenProps } from './ui/gradientpen.gen.svelte';
    import { spectralMixRgba } from './paint/spectral.gen.ts';

    let props: GradientPenProps = $props();
    const m = new GradientPenModel(() => props);

    function stripCss(c: StrokeCmap): string {
        if (c.space !== 'spectral') return cmapCss(c, props.show);
        const stops = sorted(c).stops;
        if (stops.length < 2) return cmapCss(c, props.show);
        const parts: string[] = [];
        for (let i = 0; i < stops.length - 1; i++) {
            const a = stops[i];
            const b = stops[i + 1];
            const subSteps = 6;
            for (let k = 0; k < subSteps; k++) {
                if (i > 0 && k === 0) continue;
                const f = k / subSteps;
                const pos = (a[0] + (b[0] - a[0]) * f) * 100;
                const mcol = spectralMixRgba(a[1], a[2], a[3], a[4], b[1], b[2], b[3], b[4], f);
                const [r, g, bl, al] = props.show([mcol[0], mcol[1], mcol[2], mcol[3]]);
                parts.push(`rgb(${Math.round(r * 255)} ${Math.round(g * 255)} ${Math.round(bl * 255)} / ${al}) ${pos.toFixed(1)}%`);
            }
        }
        const last = stops[stops.length - 1];
        const [lr, lg, lb, la] = props.show([last[1], last[2], last[3], last[4]]);
        parts.push(`rgb(${Math.round(lr * 255)} ${Math.round(lg * 255)} ${Math.round(lb * 255)} / ${la}) ${(last[0] * 100).toFixed(1)}%`);
        return `linear-gradient(to right, ${parts.join(', ')})`;
    }
</script>

<div class="gpen" data-gradient-pen>
    <div class="row">
        <label class="on" title="gradient stroke: each stroke runs through these colours instead of the ink colour">
            <input type="checkbox" checked={props.pen.on} onchange={(e) => m.toggleOn((e.currentTarget as HTMLInputElement).checked)} />
            gradient
        </label>
        {#if props.pen.on && m.stops.length > 2}
            <button class="mini" title="remove the picked stop" aria-label="remove stop" onclick={() => m.remove()}>✕</button>
        {/if}
    </div>
    <!-- tap the strip for a new stop, drag a stop to move it -->
    <div
        class="strip"
        class:off={!props.pen.on}
        bind:this={m.strip}
        style:background="{stripCss(m.cmap)}, repeating-conic-gradient(#bbb 0 25%, #eee 0 50%) 0 0 / 10px 10px"
        onpointerdown={(e) => m.stripDown(e)}
        role="slider"
        tabindex="0"
        aria-label="gradient stops: tap to add a stop"
        aria-valuenow={m.sel}
        title="tap to add a stop · drag a stop to move it · pick a colour below to recolour it"
    >
        {#each m.stops as s, i (i)}
            <button
                class="stop"
                class:sel={i === m.sel}
                style:left="{s[0] * 100}%"
                style:background={m.css(m.stopColor(i))}
                aria-label="stop {i + 1}"
                data-stop={i}
                onpointerdown={(e) => m.stopDown(e, i)}
                onpointermove={(e) => m.stopMove(e)}
                onpointerup={(e) => m.stopUp(e)}
                onpointercancel={(e) => m.stopUp(e)}
                ondblclick={() => m.remove()}
            ></button>
        {/each}
    </div>
    <div class="row sw">
        {#each props.palette as c}
            <button class="sq" style:background={m.css(c)} title="colour the picked stop" aria-label="stop colour" onclick={() => m.recolor(c)}></button>
        {/each}
        <button class="sq ink" style:background={m.css(props.ink)} title="the ink colour for the picked stop" aria-label="ink colour for stop" onclick={() => m.recolor(props.ink)}>✎</button>
    </div>
    <div class="row">
        {#each DRIVERS as d}
            <button class="mini" class:active={m.cmap.by === d.by} title={d.title} data-driver={d.by} onclick={() => m.set({ by: d.by })}>{d.label}</button>
        {/each}
    </div>
    {#if m.cmap.by === 'distance'}
        <div class="row">
            <input
                type="range"
                min="40"
                max="3000"
                step="10"
                value={m.cmap.period ?? DEFAULT_PERIOD}
                aria-label="gradient pass length"
                title="how far the stroke goes for one pass of the colours"
                oninput={(e) => m.set({ period: +(e.currentTarget as HTMLInputElement).value })}
            />
            <span class="num">{Math.round(m.cmap.period ?? DEFAULT_PERIOD)}</span>
            <button class="mini" class:active={!!m.cmap.mirror} title="every other pass runs back, so the colours never jump" onclick={() => m.set({ mirror: !m.cmap.mirror })}>mirror</button>
        </div>
    {/if}
    <div class="row">
        {#each SPACES as s}
            <button class="mini" class:active={(m.cmap.space ?? 'srgb') === s.space} title={s.title} onclick={() => m.set({ space: s.space })}>{s.label}</button>
        {/each}
    </div>
    <div class="row">
        {#each PRESETS as p}
            <button class="preset" style:background={cmapCss(p.cmap, props.show)} title="{p.name} gradient" data-preset={p.name} onclick={() => m.preset(p.cmap)}>{p.name}</button>
        {/each}
        <button class="preset" style:background={cmapCss(twoStops(props.ink, [1, 1, 1, 1]), props.show)} title="the ink colour to white, start to end" onclick={() => m.presetInk()}>ink</button>
    </div>
</div>

<style>
    .gpen {
        display: flex;
        flex-direction: column;
        gap: 6px;
        min-width: 200px;
        font-size: 12px;
    }
    .row {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: 4px;
    }
    .on {
        display: flex;
        align-items: center;
        gap: 4px;
        flex: 1;
    }
    .strip {
        position: relative;
        height: 22px;
        margin: 0 7px 8px;
        border-radius: 4px;
        border: 1px solid rgb(0 0 0 / 0.25);
        cursor: copy;
        touch-action: none;
    }
    .strip.off {
        opacity: 0.45;
    }
    .stop {
        position: absolute;
        top: 12px;
        width: 14px;
        height: 18px;
        margin-left: -7px;
        padding: 0;
        border: 2px solid #fff;
        border-radius: 3px 3px 7px 7px;
        box-shadow: 0 0 0 1px rgb(0 0 0 / 0.5);
        cursor: ew-resize;
        touch-action: none;
    }
    .stop.sel {
        border-color: #222;
        box-shadow: 0 0 0 2px #fff;
        z-index: 1;
    }
    .sq {
        width: 18px;
        height: 18px;
        padding: 0;
        border: 1px solid rgb(0 0 0 / 0.3);
        border-radius: 3px;
        font-size: 10px;
        line-height: 1;
        color: #fff;
        text-shadow: 0 0 2px #000;
    }
    .mini {
        padding: 1px 6px;
        border-radius: 4px;
        border: 1px solid rgb(0 0 0 / 0.2);
        background: transparent;
        color: inherit;
        font-size: 11px;
    }
    .mini.active {
        background: rgb(0 0 0 / 0.12);
        border-color: rgb(0 0 0 / 0.5);
    }
    .preset {
        flex: 1;
        min-width: 44px;
        padding: 2px 4px;
        border-radius: 4px;
        border: 1px solid rgb(0 0 0 / 0.25);
        color: #fff;
        font-size: 10px;
        text-shadow: 0 0 2px #000;
    }
    .num {
        min-width: 32px;
        text-align: right;
        font-variant-numeric: tabular-nums;
    }
    input[type='range'] {
        flex: 1;
        min-width: 80px;
    }
</style>
