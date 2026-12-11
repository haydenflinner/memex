<script lang="ts">
    // r[impl ink.layer.blend] r[impl ink.layer.mask] r[impl ink.layer.filter]
    // r[impl ink.layer.curves]
    import { BLEND_MODES } from './inklayers';
    import CurveEdit from './CurveEdit.svelte';
    import LevelsEdit from './LevelsEdit.svelte';
    import { LayerLookModel, type LayerLookProps } from './ui/layerlook.gen.svelte';

    let props: LayerLookProps = $props();
    const m = new LayerLookModel(() => props);
</script>

<div class="look" data-layer={props.layer.id}>
    {#if !props.compact}
    <div class="row">
        <select
            class="blend"
            title="blend mode — how this layer mixes with what is under it"
            value={props.layer.blend ?? 'normal'}
            onchange={(e) => props.onlook({ blend: (e.currentTarget as HTMLSelectElement).value })}
        >
            {#each BLEND_MODES as [id, name] (id)}
                <option value={id}>{name}</option>
            {/each}
        </select>
        <input
            class="opacity"
            type="range"
            min="0"
            max="100"
            step="1"
            title="opacity {Math.round((props.layer.opacity ?? 1) * 100)}%"
            value={Math.round((props.layer.opacity ?? 1) * 100)}
            oninput={(e) => props.onlook({ opacity: Number((e.currentTarget as HTMLInputElement).value) / 100 })}
        />
        <span class="pct">{Math.round((props.layer.opacity ?? 1) * 100)}%</span>
    </div>
    {/if}
    {#if props.layer.kind === 'filter'}
        <div class="row head">
            <span class="fx">{m.fxName}</span>
            <span class="sp"></span>
            <button class="b" title="delete this filter layer" onclick={() => props.onremove()}>✕</button>
        </div>
        {#if m.tone.length}
            <div class="row prm">
                <span class="pn">channel</span>
                <select value={m.channel} data-channel onchange={(e) => (m.channel = (e.currentTarget as HTMLSelectElement).value)}>
                    {#each m.tone as t (t.name)}
                        <option value={t.name}>{m.label(t)}</option>
                    {/each}
                </select>
            </div>
            {#if m.tone[0].kind === 'curve'}
                <CurveEdit
                    knots={m.knotsOf(m.channel)}
                    solve={props.solve}
                    onchange={(k, c) => m.setCurve(k, c)}
                />
            {:else}
                <LevelsEdit value={m.levelsOf(m.channel)} onchange={(v) => m.setParam(m.channel, v)} />
            {/if}
        {/if}
        {#each props.schema ?? [] as p (p.name)}
            {#if p.kind === 'list'}
                {@const l = m.listOf(p)}
                {#each l as e, i (i)}
                    <div class="entry" data-entry={i}>
                        <div class="row head">
                            <span class="pn">{m.label(p)} {i + 1}</span>
                            <span class="sp"></span>
                            <button class="b" title="remove this one" onclick={() => m.removeListEntry(p, i)}>✕</button>
                        </div>
                        {#each m.items(p) as f (f.name)}
                            {#if f.kind === 'vec2'}
                                {@const mx = f.max ?? 64}
                                {@const o = Array.isArray(e[f.name]) ? (e[f.name] as number[]) : [0, 0]}
                                {#each [0, 1] as axis (axis)}
                                    <label class="row prm">
                                        <span class="pn">{m.label(f)} {axis ? 'y' : 'x'}</span>
                                        <input type="range" min={-mx} max={mx} step={mx / 200} value={o[axis]} oninput={(ev) => { const n = [...o]; n[axis] = Number((ev.currentTarget as HTMLInputElement).value); m.setEntry(p, i, f.name, n); }} />
                                    </label>
                                {/each}
                            {:else if f.kind === 'float' || f.kind === 'int'}
                                {@const lo = f.min ?? 0}
                                {@const hi = f.max ?? 1}
                                <label class="row prm">
                                    <span class="pn">{m.label(f)}</span>
                                    <input type="range" min={lo} max={hi} step={f.kind === 'int' ? 1 : (hi - lo) / 200} value={m.num(e[f.name], m.num(f.default, lo))} oninput={(ev) => m.setEntry(p, i, f.name, Number((ev.currentTarget as HTMLInputElement).value))} />
                                </label>
                            {:else if f.kind === 'color'}
                                <label class="row prm">
                                    <span class="pn">{m.label(f)}</span>
                                    <input type="color" value={m.hex(e[f.name] ?? f.default)} oninput={(ev) => m.setEntry(p, i, f.name, m.unhex((ev.currentTarget as HTMLInputElement).value))} />
                                </label>
                            {/if}
                        {/each}
                    </div>
                {/each}
                {#if l.length < (p.max ?? 8)}
                    <button class="b" title="add another" onclick={() => m.addListEntry(p)}>+ {m.label(p)}</button>
                {/if}
            {:else if p.kind === 'float' || p.kind === 'int'}
                {@const lo = p.min ?? 0}
                {@const hi = p.max ?? 1}
                {@const v = m.num(m.params[p.name], m.num(p.default, lo))}
                <label class="row prm">
                    <span class="pn">{m.label(p)}</span>
                    <input
                        type="range"
                        min={lo}
                        max={hi}
                        step={p.kind === 'int' ? 1 : (hi - lo) / 200}
                        value={v}
                        data-param={p.name}
                        oninput={(e) => m.setParam(p.name, Number((e.currentTarget as HTMLInputElement).value))}
                    />
                </label>
            {:else if p.kind === 'bool'}
                <label class="row prm">
                    <span class="pn">{m.label(p)}</span>
                    <input
                        type="checkbox"
                        checked={m.params[p.name] === undefined ? p.default === true : m.params[p.name] === true}
                        onchange={(e) => m.setParam(p.name, (e.currentTarget as HTMLInputElement).checked)}
                    />
                </label>
            {:else if p.kind === 'enum' && m.opts(p).length}
                <label class="row prm">
                    <span class="pn">{m.label(p)}</span>
                    <select
                        value={m.num(m.params[p.name], m.num(p.default, 0))}
                        onchange={(e) => m.setParam(p.name, Number((e.currentTarget as HTMLSelectElement).value))}
                    >
                        {#each m.opts(p) as o, i (o)}
                            <option value={i}>{o}</option>
                        {/each}
                    </select>
                </label>
            {/if}
        {/each}
    {/if}
    {#if !props.compact || props.layer.mask != null}
    <div class="row">
        {#if props.layer.mask == null}
            <button class="b" title="add a mask: paint black to hide this layer, white to show it again" onclick={() => props.onmask('add')}>+ mask</button>
        {:else}
            <span class="pn">mask</span>
            <button
                class="b"
                class:on={props.maskPaint}
                title={props.maskPaint ? 'the pen paints the mask (black hides, white shows) — click to paint ink again' : 'paint the mask with the pen: black hides, white shows'}
                onclick={() => props.onmask('paint')}>{props.maskPaint ? '✎ mask' : '✎'}</button
            >
            <button
                class="b"
                title={props.layer.mask ? 'the mask is on — click to turn it off' : 'the mask is off — click to turn it on'}
                onclick={() => props.onmask(props.layer.mask ? 'off' : 'on')}>{props.layer.mask ? '●' : '○'}</button
            >
            {#if props.layer.kind !== 'filter'}
                <button class="b" title="apply: dark mask strokes become eraser strokes on the layer, light ones drop" onclick={() => props.onmask('apply')}>apply</button>
            {/if}
            <button class="b" title="delete the mask and its strokes" onclick={() => props.onmask('remove')}>✕</button>
        {/if}
    </div>
    {/if}
</div>

<style>
    .look {
        display: flex;
        flex-direction: column;
        gap: 8px;
        padding: 4px 0;
        font-size: 12px;
        color: var(--lp-ink, var(--text));
    }
    .row {
        display: flex;
        align-items: center;
        gap: 8px;
    }
    .sp {
        flex: 1;
    }
    .blend,
    select {
        background: var(--lp-card-bg, var(--input));
        color: var(--lp-ink, var(--text));
        border: 1px solid var(--lp-border, var(--border));
        border-radius: 6px;
        font: inherit;
        padding: 4px 6px;
        min-width: 0;
    }
    .opacity,
    .prm input[type='range'] {
        flex: 1;
        min-width: 40px;
        accent-color: var(--lp-accent, var(--accent));
    }
    .pct {
        width: 3.2em;
        text-align: right;
        color: var(--lp-muted, var(--dim));
        font-variant-numeric: tabular-nums;
    }
    .pn {
        color: var(--lp-muted, var(--dim));
        min-width: 5em;
    }
    .fx {
        font-weight: 600;
    }
    .entry {
        border-left: 2px solid var(--lp-border, var(--border3, #ddd));
        padding-left: 8px;
        display: flex;
        flex-direction: column;
        gap: 4px;
    }
    .b {
        border: 1px solid var(--lp-border, var(--border));
        background: var(--lp-card-bg, var(--input));
        color: var(--lp-muted, var(--faint));
        border-radius: 6px;
        padding: 3px 8px;
        cursor: pointer;
        font: inherit;
        transition: background-color 140ms cubic-bezier(0.22, 1, 0.36, 1), color 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }
    .b:hover,
    .b.on {
        color: var(--lp-ink, var(--text));
        background: var(--lp-card-hover, var(--input));
    }
    .b.on {
        border-color: var(--lp-accent, var(--accent));
    }
    @media (prefers-reduced-motion: reduce) {
        .b {
            transition: none;
        }
    }
</style>
