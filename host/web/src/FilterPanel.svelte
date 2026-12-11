<script lang="ts">
    import { FILTER_REGISTRY, type FilterParamDef } from './app/filterkit';
    import { fx } from './app/state/fx.svelte';
    import { FILTER_SCOPES, FilterPanelModel } from './ui/filterpanel.gen.svelte';

    const m = new FilterPanelModel();
</script>

{#if fx.panel}
    <section class="filterpanel" aria-label="print filter">
        <header>
            <div>
                <b>print filter</b>
                <small>{m.scope === 'app' ? 'this session only' : 'saved in the page · syncs'}</small>
            </div>
            <button class="x" title="close" onclick={() => (fx.panel = false)}>✕</button>
        </header>

        <div class="scopes" role="tablist" aria-label="filter scope">
            {#each FILTER_SCOPES as s}
                <button role="tab" aria-selected={m.scope === s} class:on={m.scope === s} onclick={() => (m.scope = s)}>{s}</button>
            {/each}
        </div>

        {#if m.scope === 'card'}
            {#if m.cards.length}
                <label class="pick">
                    <span>card</span>
                    <select bind:value={m.pickedCard} aria-label="card to filter">
                        {#each m.cards as c (c.id)}<option value={c.id}>{m.cardName(c.id)}</option>{/each}
                    </select>
                </label>
            {:else}
                <p class="note">No visible cards on this page.</p>
            {/if}
        {/if}

        <div class="looks">
            <button class:on={!m.active} onclick={() => m.choose(null)} title="no rendering filter">plain</button>
            {#each FILTER_REGISTRY as f (f.id)}
                <button class:on={m.active?.filter.id === f.id} onclick={() => m.choose(f.id)} title={f.summary}>
                    <span class="dots" aria-hidden="true"></span>{f.id === 'nina.comic' ? 'comic' : 'halftone'}
                </button>
            {/each}
        </div>

        {#if m.active}
            {@const active = m.active}
            <div class="params">
                {#each Object.entries(active.filter.params as Record<string, FilterParamDef>) as [key, def] (key)}
                    {#if def.kind === 'number'}
                        <label title={def.hint}>
                            <span>{def.label}<b>{Number(active.entry.params[key] ?? def.def).toFixed(key === 'angle' || key === 'dotSize' ? 0 : 2)}</b></span>
                            <input
                                type="range"
                                min={def.min}
                                max={def.max}
                                step={def.step}
                                value={Number(active.entry.params[key] ?? def.def)}
                                oninput={(e) => m.put(key, def, (e.currentTarget as HTMLInputElement).value)}
                            />
                        </label>
                    {/if}
                {/each}
            </div>
            <p class="note">
                {#if m.scope === 'card'}
                    This card keeps the setting in its replicated props. If the page or app is already filtered, the outer print wins.
                {:else if m.scope === 'page'}
                    The page carries this look. A pinned copy and every replica carry the same tuning.
                {:else}
                    Host chrome is included. This is display state for this session; it does not replicate.
                {/if}
            </p>
        {:else}
            <p class="note">Pick halftone or comic. The filter is data: dot size, angle, palette and ink edges move with the scope you choose.</p>
        {/if}
        {#if fx.perfNote}<p class="perf">{fx.perfNote}</p>{/if}
    </section>
{/if}

<style>
    .filterpanel {
        position: fixed;
        right: 12px;
        bottom: 48px;
        z-index: 86;
        width: min(300px, calc(100vw - 24px));
        padding: 10px;
        color: var(--text);
        background: color-mix(in srgb, var(--panel) 94%, #f2ead8 6%);
        border: 1px solid var(--border);
        border-radius: 12px;
        box-shadow: 0 18px 42px -20px rgb(0 0 0 / 55%);
        font: 13px/1.35 system-ui, sans-serif;
    }
    header {
        display: flex;
        align-items: start;
        justify-content: space-between;
        gap: 10px;
        margin-bottom: 8px;
    }
    header b {
        display: block;
        font-size: 14px;
        letter-spacing: 0.01em;
    }
    header small {
        color: var(--dim);
        font-size: 11px;
    }
    .x {
        border: 0;
        background: transparent;
        color: var(--dim);
        cursor: pointer;
    }
    .scopes,
    .looks {
        display: grid;
        grid-template-columns: repeat(3, 1fr);
        gap: 4px;
        margin-bottom: 8px;
    }
    .scopes button,
    .looks button {
        border: 1px solid var(--border3);
        border-radius: 999px;
        background: transparent;
        color: var(--text);
        padding: 5px 7px;
        font: inherit;
        cursor: pointer;
    }
    .scopes button.on,
    .looks button.on {
        color: var(--accent-text, #fff);
        background: var(--accent);
        border-color: var(--accent);
    }
    .looks button {
        display: flex;
        justify-content: center;
        align-items: center;
        gap: 5px;
    }
    .dots {
        width: 12px;
        height: 12px;
        border-radius: 50%;
        background:
            radial-gradient(circle at 35% 35%, currentColor 0 1.3px, transparent 1.8px),
            radial-gradient(circle at 68% 35%, currentColor 0 1px, transparent 1.5px),
            radial-gradient(circle at 35% 68%, currentColor 0 1px, transparent 1.5px),
            radial-gradient(circle at 68% 68%, currentColor 0 1.6px, transparent 2px);
        opacity: 0.85;
    }
    .pick {
        display: grid;
        grid-template-columns: auto 1fr;
        gap: 7px;
        align-items: center;
        margin: 0 0 8px;
        color: var(--dim);
    }
    select {
        width: 100%;
        min-width: 0;
        color: var(--text);
        background: var(--panel);
        border: 1px solid var(--border3);
        border-radius: 6px;
        padding: 4px;
        font: inherit;
    }
    .params {
        display: flex;
        flex-direction: column;
        gap: 7px;
        padding: 8px 0 2px;
        border-top: 1px solid var(--border3);
    }
    .params label {
        display: flex;
        flex-direction: column;
        gap: 2px;
    }
    .params label > span {
        display: flex;
        justify-content: space-between;
        color: var(--dim);
        font-size: 11px;
    }
    .params b {
        color: var(--text);
        font-weight: 500;
    }
    input[type='range'] {
        width: 100%;
        accent-color: var(--accent);
    }
    .note,
    .perf {
        margin: 8px 0 0;
        color: var(--dim);
        font-size: 11px;
    }
    .perf {
        color: #795b00;
    }
</style>
