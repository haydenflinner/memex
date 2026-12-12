<script lang="ts">
    // r[impl app.anno]
    // AnnoLayers — the annotate chip + layer switcher popover.
    // The chip shows while annoMode is on so ink never routes silently;
    // the popover toggles each annotator's layer, strangers' public ink,
    // mine's share level, and hosts the detached-notes tray.
    import { net } from './app/state/net.svelte';
    import { annoLayers } from './ui/annolayers.gen.svelte';

    const m = annoLayers;
    let { from = 'desk' }: { from?: string } = $props();

    const MODES = [
        { id: 'off', label: 'Off', hint: 'pen draws on the page' },
        { id: 'private', label: 'Private', hint: 'your marks stay on this device' },
        { id: 'friends', label: 'Friends', hint: 'shared with your friends' },
        { id: 'public', label: 'Public', hint: 'anyone on this page sees them' },
    ];
</script>

{#if m.live}
    <span class="anno">
        <button
            class="anno-chip"
            class:on={net.annoMode !== 'off'}
            data-testid="anno-chip"
            data-mode={net.annoMode}
            title={net.annoMode === 'off' ? 'Annotate' : 'Annotating: ' + net.annoMode}
            aria-label="Annotation layers"
            aria-expanded={m.open && m.from === from}
            onclick={() => m.toggle(from)}
        >
            <svg viewBox="0 0 16 16" aria-hidden="true">
                <path d="M11.6 2.4l2 2L6 12H4v-2l7.6-7.6zM3 14h10" />
            </svg>
            {#if net.annoMode !== 'off'}<span class="anno-mode">{net.annoMode}</span>{/if}
        </button>

        {#if m.open && m.from === from}
            <div class="anno-pop" class:left={from === 'studio'} role="dialog" aria-label="Annotation layers" data-testid="anno-layers">
                <div class="anno-sec">
                    {#each MODES as md}
                        <button
                            class="anno-opt"
                            class:on={net.annoMode === md.id}
                            data-testid="anno-mode-{md.id}"
                            onclick={() => m.pick(md.id)}
                        >
                            <span class="anno-dot" aria-hidden="true"></span>
                            {md.label}
                            <span class="anno-hint">{md.hint}</span>
                        </button>
                    {/each}
                </div>

                {#if m.rows.length}
                    <div class="anno-sec">
                        <div class="anno-head">Layers</div>
                        {#each m.rows as r (r.person)}
                            <label class="anno-row" data-testid="anno-layer" data-person={r.person}>
                                <input
                                    type="checkbox"
                                    checked={!r.hidden}
                                    onchange={() => m.flip(r.person)}
                                />
                                <span class="anno-name">{r.label}</span>
                            </label>
                        {/each}
                    </div>
                {/if}

                <div class="anno-sec">
                    <label class="anno-row" data-testid="anno-showall">
                        <input type="checkbox" checked={m.showAll} onchange={() => m.flipAll()} />
                        <span class="anno-name">Public (strangers)</span>
                    </label>
                </div>

                {#if m.detached.length}
                    <div class="anno-sec">
                        <div class="anno-head">Detached notes</div>
                        {#each m.detached as n}
                            <div class="anno-row anno-note" data-testid="anno-detached">
                                <span class="anno-name">{m.who(n)}</span>
                                {#if n.me}
                                    <button class="anno-mini" data-testid="anno-place" onclick={() => m.place(n)}>place</button>
                                    <button class="anno-mini" data-testid="anno-drop" onclick={() => m.drop(n)}>drop</button>
                                {/if}
                            </div>
                        {/each}
                    </div>
                {/if}

                <div class="anno-sec">
                    <button
                        class="anno-clear"
                        data-testid="anno-clear"
                        disabled={m.mine === 0}
                        onclick={() => m.clear()}>Clear my marks</button
                    >
                </div>
            </div>
        {/if}
    </span>
{/if}

<style>
    .anno {
        position: relative;
        display: inline-flex;
    }
    .anno-chip {
        display: inline-flex;
        align-items: center;
        gap: 5px;
        padding: 4px 9px;
        border: none;
        border-radius: 999px;
        background: transparent;
        color: var(--dim, #6b7280);
        font: 500 12.5px/1 Inter, system-ui, sans-serif;
        cursor: pointer;
    }
    .anno-chip:hover {
        background: var(--hover, rgba(0, 0, 0, 0.05));
        color: var(--text, #1d1f23);
    }
    .anno-chip.on {
        color: var(--accent, #9f0f80);
        background: color-mix(in srgb, var(--accent, #9f0f80) 10%, transparent);
    }
    .anno-chip svg {
        width: 13px;
        height: 13px;
        fill: none;
        stroke: currentColor;
        stroke-width: 1.5;
        stroke-linecap: round;
        stroke-linejoin: round;
    }
    .anno-mode {
        text-transform: capitalize;
    }
    .anno-pop {
        position: absolute;
        top: calc(100% + 6px);
        right: 0;
        z-index: 40;
        width: 240px;
        padding: 6px;
        border-radius: 12px;
        border: 1px solid var(--border, rgba(0, 0, 0, 0.09));
        background: var(--panel2, #fff);
        color: var(--text, #1d1f23);
        box-shadow: 0 10px 34px rgba(15, 18, 26, 0.18);
        font: 400 13px/1.35 Inter, system-ui, sans-serif;
    }
    .anno-pop.left {
        right: auto;
        left: 0;
    }
    .anno-sec + .anno-sec {
        margin-top: 4px;
        padding-top: 4px;
        border-top: 1px solid var(--border, rgba(0, 0, 0, 0.07));
    }
    .anno-head {
        padding: 3px 8px;
        font-size: 11px;
        font-weight: 600;
        letter-spacing: 0.04em;
        text-transform: uppercase;
        color: var(--dim, #6b7280);
    }
    .anno-opt {
        display: flex;
        align-items: baseline;
        gap: 8px;
        width: 100%;
        padding: 5px 8px;
        border: none;
        border-radius: 8px;
        background: transparent;
        color: var(--text, #1d1f23);
        font: inherit;
        text-align: left;
        cursor: pointer;
    }
    .anno-opt:hover {
        background: var(--hover, rgba(0, 0, 0, 0.05));
    }
    .anno-opt .anno-dot {
        width: 7px;
        height: 7px;
        border-radius: 50%;
        border: 1.5px solid var(--dim, #6b7280);
        align-self: center;
    }
    .anno-opt.on .anno-dot {
        background: var(--accent, #9f0f80);
        border-color: var(--accent, #9f0f80);
    }
    .anno-hint {
        margin-left: auto;
        font-size: 11.5px;
        color: var(--dim, #6b7280);
    }
    .anno-row {
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 5px 8px;
        border-radius: 8px;
        cursor: pointer;
    }
    .anno-row:hover {
        background: var(--hover, rgba(0, 0, 0, 0.05));
    }
    .anno-row input {
        accent-color: var(--accent, #9f0f80);
    }
    .anno-name {
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    .anno-note .anno-name {
        flex: 1;
    }
    .anno-mini {
        padding: 2px 8px;
        border: 1px solid var(--border, rgba(0, 0, 0, 0.12));
        border-radius: 999px;
        background: var(--panel, #fff);
        color: var(--text, #1d1f23);
        font-size: 11.5px;
        cursor: pointer;
    }
    .anno-mini:hover {
        border-color: var(--accent, #9f0f80);
        color: var(--accent, #9f0f80);
    }
    .anno-clear {
        width: 100%;
        padding: 6px 8px;
        border: 1px solid var(--border, rgba(0, 0, 0, 0.12));
        border-radius: 8px;
        background: transparent;
        color: var(--text, #1d1f23);
        font: inherit;
        cursor: pointer;
    }
    .anno-clear:hover:not(:disabled) {
        border-color: var(--accent, #9f0f80);
        color: var(--accent, #9f0f80);
    }
    .anno-clear:disabled {
        opacity: 0.4;
        cursor: default;
    }
    :global(:root[data-theme='dark']) .anno-pop {
        box-shadow: 0 10px 34px rgba(0, 0, 0, 0.5);
    }
    :global(:root[data-theme='dark']) .anno-chip:hover,
    :global(:root[data-theme='dark']) .anno-row:hover,
    :global(:root[data-theme='dark']) .anno-opt:hover {
        background: var(--hover, rgba(255, 255, 255, 0.07));
    }
</style>
