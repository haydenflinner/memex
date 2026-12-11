<script lang="ts">
    import { ColorPickModel, type ColorPickProps } from './ui/colorpick.gen.svelte';

    let props: ColorPickProps = $props();
    const m = new ColorPickModel(() => props);
</script>

<div class="cpick" data-color-picker>
    <div class="widrow">
        <div
            class="sv"
            bind:this={m.field}
            style:background={`linear-gradient(to top, #000, transparent), linear-gradient(to right, #fff, hsl(${m.hsv[0]} 100% 50%))`}
            onpointerdown={(e) => m.down(e)}
            onpointermove={(e) => m.move(e)}
            onpointerup={(e) => m.up(e)}
            onpointercancel={(e) => m.up(e)}
            onkeydown={(e) => m.key(e)}
            tabindex="0"
            role="slider"
            aria-label="saturation and value"
            aria-valuenow={Math.round(m.hsv[2] * 100)}
            aria-valuetext={`saturation ${Math.round(m.hsv[1] * 100)}%, value ${Math.round(m.hsv[2] * 100)}%`}
            title="drag for saturation and value · arrow keys move the mark, shift for larger steps"
        >
            <i style:left={`${m.hsv[1] * 100}%`} style:top={`${(1 - m.hsv[2]) * 100}%`}></i>
        </div>
        <div class="side">
            <span class="now" style:background={m.hex} title="the ink colour now"></span>
            <label title="hue">
                <span>hue</span>
                <input
                    type="range"
                    min="0"
                    max="360"
                    step="1"
                    value={Math.round(m.hsv[0])}
                    aria-label="hue"
                    oninput={(e) => m.put(Number((e.currentTarget as HTMLInputElement).value), m.hsv[1], m.hsv[2])}
                />
                <b>{Math.round(m.hsv[0])}°</b>
            </label>
        </div>
    </div>
    <label class="hexrow" title="a colour as #rrggbb">
        <span>#</span>
        <input class="hex" value={m.hexDraft ?? m.hex.slice(1)} spellcheck="false" autocomplete="off" aria-label="hex colour" onfocus={() => (m.hexDraft = m.hex.slice(1))} onblur={() => (m.hexDraft = null)} oninput={(e) => m.hexInput(e)} />
    </label>
</div>

<style>
    .cpick {
        width: 100%;
        min-width: 0;
        display: flex;
        flex-direction: column;
        gap: 6px;
        padding: 3px 1px;
    }
    .widrow {
        display: flex;
        gap: 7px;
        align-items: stretch;
        min-width: 0;
    }
    .sv {
        position: relative;
        flex: 1 1 110px;
        min-width: 92px;
        height: 96px;
        border: 1px solid var(--border);
        border-radius: 5px;
        cursor: crosshair;
        touch-action: none;
        outline-offset: 2px;
    }
    .sv i {
        position: absolute;
        width: 12px;
        height: 12px;
        margin: -6px 0 0 -6px;
        border: 2px solid #fff;
        border-radius: 50%;
        box-shadow: 0 0 0 1px #0009;
        pointer-events: none;
    }
    .side {
        flex: 0 0 76px;
        display: flex;
        flex-direction: column;
        gap: 7px;
        min-width: 0;
    }
    .now {
        height: 28px;
        border: 1px solid var(--border);
        border-radius: 5px;
    }
    .side label {
        display: flex;
        flex-direction: column;
        gap: 2px;
        font-size: 11px;
        color: var(--dim);
    }
    .side input[type='range'] {
        width: 100%;
        min-width: 0;
        accent-color: var(--accent);
    }
    .side input[type='range']::-webkit-slider-runnable-track {
        background: linear-gradient(to right, #f00, #ff0, #0f0, #0ff, #00f, #f0f, #f00);
        border-radius: 3px;
    }
    .side b {
        font-weight: 400;
        text-align: right;
        font-variant-numeric: tabular-nums;
    }
    .hexrow {
        display: flex;
        align-items: center;
        gap: 3px;
        color: var(--dim);
        font-size: 12px;
    }
    .hex {
        width: 7ch;
        font: inherit;
        font-variant-numeric: tabular-nums;
        color: var(--fg);
        background: var(--input);
        border: 1px solid var(--border);
        border-radius: 4px;
        padding: 2px 4px;
        text-transform: lowercase;
    }
</style>
