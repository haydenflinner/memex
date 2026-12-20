<script lang="ts">
    import { BrushPanelModel, type BrushPanelProps } from './ui/brushpanel.gen.svelte';
    import { openBrushPage, forkBrushAsPage } from './brushpages.gen.svelte';

    let props: BrushPanelProps = $props();
    const m = new BrushPanelModel(() => props);
</script>

<div class="brushset" data-brush={props.brush}>
    {#if props.ports === null}
        <div class="dim">loading {props.brush}…</div>
    {/if}
    {#each m.shown as p (p.key)}
        {@const v = m.valueOf(p)}
        <label class="row" title={p.description || p.label}>
            <span class="lbl" class:set={p.key in props.settings}>{p.label}</span>
            {#if p.data.kind === 'scalar'}
                {@const d = p.data}
                <input
                    type="range"
                    min={d.min}
                    max={d.max}
                    step={m.step(p)}
                    value={v}
                    data-key={p.key}
                    oninput={(e) => props.onSet(p.key, Number((e.currentTarget as HTMLInputElement).value))}
                    ondblclick={() => props.onSet(p.key, d.default)}
                />
                <span class="num">{m.fmt(p, v)}</span>
            {:else if p.data.kind === 'bool'}
                <input type="checkbox" checked={v !== 0} data-key={p.key} onchange={(e) => props.onSet(p.key, (e.currentTarget as HTMLInputElement).checked ? 1 : 0)} />
            {:else}
                <select data-key={p.key} value={v} onchange={(e) => props.onSet(p.key, Number((e.currentTarget as HTMLSelectElement).value))}>
                    {#each p.data.options as o, i}<option value={i}>{o}</option>{/each}
                </select>
            {/if}
        </label>
    {/each}
    {#if props.source}
        <div class="row">
            <button class="tb" class:active={props.picking} title="tap the page where Clone copies from (or Alt-click)" onclick={() => props.onPickSource()}>⌖ source</button>
            <span class="dim">{props.picking ? 'tap the source' : props.hasSource ? 'source set' : 'no source yet'}</span>
        </div>
    {/if}
    <div class="sub dim">color mixing</div>
    <!-- r[impl paint.pigment.brush-toggle] -->
    <div class="mixrow" role="group" aria-label="Color mixing mode" data-testid="brush-mix-mode">
        {#each [
            { id: 0, slug: 'srgb', label: 'sRGB', title: 'Standard sRGB straight alpha compositing' },
            { id: 1, slug: 'linear', label: 'Linear', title: 'Linear-light RGB compositing' },
            { id: 2, slug: 'spectral', label: 'Pigment', title: 'Kubelka-Munk spectral reflectance natural pigment mixing (blue + yellow = green)' },
        ] as opt (opt.id)}
            {@const active = (props.settings['paint.mix_mode'] ?? 0) === opt.id}
            <button
                class="tb mixbtn"
                class:active={active}
                type="button"
                aria-pressed={active}
                data-mix-mode={opt.slug}
                title={opt.title}
                onclick={() => props.onSet('paint.mix_mode', opt.id)}
            >{opt.label}</button>
        {/each}
    </div>
    <div class="sub dim">colour jitter</div>
    <label class="row" title="degrees either side of the pen's hue a stroke may land">
        <span class="lbl">Hue</span>
        <input type="range" min="0" max="180" step="1" value={props.jitter.hue} data-key="jitter.hue" oninput={(e) => props.onJitter({ ...props.jitter, hue: Number((e.currentTarget as HTMLInputElement).value) })} />
        <span class="num">{Math.round(props.jitter.hue)}°</span>
    </label>
    <label class="row" title="how far a stroke's saturation may drift from the pen's">
        <span class="lbl">Saturation</span>
        <input type="range" min="0" max="1" step="0.01" value={props.jitter.sat} data-key="jitter.sat" oninput={(e) => props.onJitter({ ...props.jitter, sat: Number((e.currentTarget as HTMLInputElement).value) })} />
        <span class="num">{Math.round(props.jitter.sat * 100)}%</span>
    </label>
    <label class="row" title="how far a stroke's value may drift from the pen's">
        <span class="lbl">Value</span>
        <input type="range" min="0" max="1" step="0.01" value={props.jitter.val} data-key="jitter.val" oninput={(e) => props.onJitter({ ...props.jitter, val: Number((e.currentTarget as HTMLInputElement).value) })} />
        <span class="num">{Math.round(props.jitter.val * 100)}%</span>
    </label>
    <div class="bp-foot">
        <button class="tb" type="button" title="inspect or edit {props.brush}'s live Brush Page" onclick={() => openBrushPage(props.brush)}>Edit Page</button>
        <button class="tb" type="button" title="fork {props.brush} as a custom Brush Page" onclick={() => forkBrushAsPage(props.brush, '')}>Fork Brush</button>
        <button class="tb reset" disabled={!m.changed} title="back to {props.brush}'s own settings, no jitter" onclick={() => props.onReset()}>reset</button>
    </div>
</div>

<style>
    .brushset {
        display: flex;
        flex-direction: column;
        gap: 2px;
        padding: 4px 2px;
        font-size: 12px;
        min-width: 0;
        width: 100%;
    }
    .row {
        display: flex;
        align-items: center;
        gap: 6px;
        min-width: 0;
    }
    .lbl {
        flex: 0 0 74px;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    .lbl.set {
        font-weight: 600;
    }
    input[type='range'] {
        flex: 1;
        min-width: 0;
        accent-color: var(--accent);
    }
    .num {
        flex: 0 0 44px;
        text-align: right;
        font-variant-numeric: tabular-nums;
    }
    .sub {
        margin-top: 4px;
    }
    .mixrow {
        display: flex;
        align-items: center;
        gap: 4px;
        margin: 2px 0 4px;
    }
    .mixbtn {
        flex: 1;
        min-width: 0;
        padding: 3px 6px;
        font-size: 11px;
        text-align: center;
    }
    .mixbtn.active {
        font-weight: 600;
        border-color: var(--accent);
        background: color-mix(in srgb, var(--accent) 16%, transparent);
    }
    .dim {
        opacity: 0.65;
    }
    .bp-foot {
        display: flex;
        align-items: center;
        justify-content: flex-end;
        gap: 6px;
        margin-top: 4px;
    }
    .reset {
        margin-left: auto;
    }
</style>
