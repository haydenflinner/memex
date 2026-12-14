<script lang="ts">
    // StudioDeskChrome — Procreate/Figma-inspired Studio Desk overlay over `studiodesk.svelte.lina`.
    // Slim floating left tool pill with progressive disclosure popovers + collapsible right Layers drawer.
    import type { Snippet } from 'svelte';
    import { pen } from './app/state/pen.svelte';
    import { ui } from './app/state/ui.svelte';
    import { deskmode } from './app/state/deskmode.gen.svelte';
    import { PALETTE } from './lenses';
    import { BRUSH_GROUPS, needsSource } from './brushkit';
    import { displayColor, to255 } from './app/theme';
    import { penSettingsFor, setPenSetting, setJitter, resetPen } from './app/pen';
    import { STAB_MAX } from './stabilize';
    import { SYM_LABEL } from './symmetry';
    import BrushPanel from './BrushPanel.svelte';
    import ColorPick from './ColorPick.svelte';
    import AnnoLayers from './AnnoLayers.svelte';
    import SpriteLensOverlay from './SpriteLensOverlay.gen.svelte';
    import { StudioDeskModel } from './ui/studiodesk.gen.svelte';
    import { brushPages } from './brushpages.gen.svelte';

    let { layers }: { layers: Snippet } = $props();
    const m = new StudioDeskModel();
</script>

{#if !ui.readMode}
    <!-- Slim floating left tool pill -->
    <div class="st-pill" class:st-dark={deskmode.studioIsDark} role="toolbar" aria-label="Studio tools" data-testid="studio-tool-pill">
        <button
            class="st-tool"
            aria-pressed={m.activeTool === 'cursor'}
            title="Select / Cursor (V)"
            aria-label="Cursor"
            onclick={() => m.selectTool('cursor')}
        >
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4.2 2.2 L12.8 8.8 L8.5 9.2 L10.4 13.6 L8.6 14.3 L6.7 9.9 L4.2 12.4 Z" /></svg>
        </button>

        <button
            class="st-tool"
            aria-pressed={m.activeTool === 'brush'}
            title="Brush: {pen.brush} (click again for brush settings)"
            aria-label="Brush"
            onclick={() => m.selectTool('brush')}
        >
            <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M3 17l1-5L14 2l4 4L8 16zM11 5l4 4M4 12l4 4"/></svg>
        </button>

        <AnnoLayers from="studio" />
        <SpriteLensOverlay mode="chip" from="studio" />

        <button
            class="st-tool"
            aria-pressed={m.activeTool === 'eraser'}
            title="Eraser"
            aria-label="Eraser"
            onclick={() => m.selectTool('eraser')}
        >
            <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M7 17l-5-5L12 2l6 6-9 9H7Zm-1-9 6 6m-3 3h9"/></svg>
        </button>

        <button
            class="st-tool"
            aria-pressed={m.activeTool === 'fill'}
            title="Fill: tap a closed region to fill it with the ink color"
            aria-label="Fill"
            onclick={() => m.selectTool('fill')}
        >
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2.6 7.6 L7.6 2.6 L12.6 7.6 L7.6 12.6 Z" /><path d="M2.6 7.6 L12.6 7.6" /><path d="M13.6 9.6 Q14.8 11.8 13.6 13 Q12.4 11.8 13.6 9.6 Z" /></svg>
        </button>

        <button
            class="st-tool"
            aria-pressed={m.activeTool === 'select'}
            title="Stroke Lasso (L)"
            aria-label="Lasso"
            onclick={() => m.selectTool('select')}
        >
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 2.4 C12.4 2.4 14.2 4.8 13.4 7.4 C12.6 10 9.6 10.6 7 10.4 C4.2 10.2 2 8.6 2.6 6.1 C3.2 3.6 5.6 2.4 8 2.4 Z" stroke-dasharray="2.4 1.8" /><path d="M5.4 10.3 C4.6 11.7 4.8 13 5.8 13.9" /></svg>
        </button>

        <button
            class="st-tool"
            aria-pressed={m.activeTool === 'move'}
            title="Move (W)"
            aria-label="Move"
            onclick={() => m.selectTool('move')}
        >
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 1.8 V14.2 M1.8 8 H14.2 M5.6 4.2 L8 1.8 L10.4 4.2 M5.6 11.8 L8 14.2 L10.4 11.8 M4.2 5.6 L1.8 8 L4.2 10.4 M11.8 5.6 L14.2 8 L11.8 10.4" /></svg>
        </button>

        <button
            class="st-tool"
            aria-pressed={m.activeTool === 'transform'}
            title="Transform (X)"
            aria-label="Transform"
            onclick={() => m.selectTool('transform')}
        >
            <svg viewBox="0 0 16 16" aria-hidden="true"><rect x="3.2" y="3.2" width="9.6" height="9.6" rx="1.2" /><rect x="6.4" y="6.4" width="3.2" height="3.2" /></svg>
        </button>

        <span class="st-sep" aria-hidden="true"></span>

        <button
            class="st-tool"
            aria-pressed={pen.sym.mode !== 'off'}
            data-sym={pen.sym.mode}
            title="Symmetry: {SYM_LABEL[pen.sym.mode]}"
            aria-label="Symmetry"
            onclick={() => m.cycleSym()}
        >
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 1.8 V14.2" stroke-dasharray="2 2" /><path d="M5.8 4.2 Q2.4 8 5.8 11.8 M10.2 4.2 Q13.6 8 10.2 11.8" /></svg>
        </button>

        <button
            class="st-swatch-btn"
            aria-expanded={deskmode.studioPopover === 'color'}
            title="Ink color"
            aria-label="Ink color"
            style:background={pen.inkCss}
            onclick={() => m.togglePopover('color')}
        ></button>
    </div>

    <!-- Progressive disclosure popovers beside the slim pill -->
    {#if deskmode.studioPopover === 'brush'}
        <div class="st-pop" class:st-dark={deskmode.studioIsDark} role="dialog" aria-label="Brush settings" tabindex="-1">
            <div class="st-pop-head">
                <span>Brush: {pen.brush}</span>
                <button class="st-pop-x" aria-label="Close brush settings" onclick={() => m.closePopover()}>×</button>
            </div>

            <div class="st-weights" role="group" aria-label="Stroke weight">
                {#each [1, 3, 5, 10] as size}
                    <button title="Size {size}%" aria-label="Size {size}%" aria-pressed={m.sizePct === size}
                        onclick={() => m.setBrushSize(size)}>
                        <svg width="32" height="14" aria-hidden="true"><path d="M6 7h20" stroke="currentColor" stroke-width={size} stroke-linecap="round"/></svg>
                    </button>
                {/each}
            </div>
            <label class="st-slider">
                <span><span>Size</span><strong>{m.sizePct}%</strong></span>
                <input
                    type="range"
                    min="1"
                    max="60"
                    step="1"
                    value={m.sizePct}
                    oninput={(e) => m.setBrushSize(Number((e.currentTarget as HTMLInputElement).value))}
                />
            </label>

            <label class="st-slider">
                <span><span>Stabilizer</span><strong>{pen.stabStrength === 0 ? 'Off' : pen.stabStrength}</strong></span>
                <input
                    type="range"
                    min="0"
                    max={STAB_MAX}
                    step="1"
                    value={pen.stabStrength}
                    oninput={(e) => m.setStab(Number((e.currentTarget as HTMLInputElement).value))}
                />
            </label>

            <div class="st-brush-grid">
                {#each BRUSH_GROUPS as grp (grp.name)}
                    <div class="st-brush-head">{grp.name}</div>
                    {#each grp.brushes as b (b)}
                        <button
                            class="st-brush-chip"
                            aria-pressed={pen.brush === b}
                            title={b}
                            class:active={pen.brush === b}
                            onclick={() => m.chooseBrush(b)}
                        >{b}</button>
                    {/each}
                {/each}
            </div>

            {#if brushPages.customBrushes.length > 0}
                <div class="st-brush-sec" data-testid="studio-custom-brushes">
                    <div class="st-brush-sec-head">Custom Brushes</div>
                    <div class="st-brush-grid">
                        {#each brushPages.customBrushes as cb (cb.pageName)}
                            <button
                                class="st-brush-chip st-brush-custom"
                                class:active={pen.brush === cb.name}
                                data-custom-brush={cb.name}
                                title="{cb.name} ({cb.pageName})"
                                onclick={() => m.chooseBrush(cb.name)}
                            >{cb.name}</button>
                        {/each}
                    </div>
                </div>
            {/if}

            <div class="st-brush-acts">
                <button
                    class="st-bp-btn"
                    type="button"
                    data-testid="edit-brush-page"
                    title="Inspect and edit {pen.brush}'s live Brush Page"
                    onclick={() => m.editBrushPage()}
                >Edit Brush Page</button>
                <button
                    class="st-bp-btn st-bp-primary"
                    type="button"
                    data-testid="fork-brush-page"
                    title="Fork {pen.brush} as a custom Brush Page"
                    onclick={() => m.forkBrushPage()}
                >Fork Brush</button>
            </div>
            <button
                class="st-bp-link"
                type="button"
                data-testid="open-brush-studio"
                onclick={() => m.openBrushLibrary()}
            >Open Brush Studio Library →</button>

            {#if pen.brushPorts}
                <div class="st-adv">
                    <BrushPanel
                        brush={pen.brush}
                        ports={pen.brushPorts}
                        settings={penSettingsFor(pen.brush)}
                        jitter={pen.jitter}
                        source={needsSource(pen.brush)}
                        hasSource={!!pen.cloneSrc}
                        picking={pen.pickingSource}
                        onSet={setPenSetting}
                        onJitter={setJitter}
                        onReset={resetPen}
                        onPickSource={() => (pen.pickingSource = !pen.pickingSource)}
                    />
                </div>
            {/if}
        </div>
    {:else if deskmode.studioPopover === 'color'}
        <div class="st-pop" class:st-dark={deskmode.studioIsDark} role="dialog" aria-label="Color picker" tabindex="-1">
            <div class="st-pop-head">
                <span>Ink Color</span>
                <button class="st-pop-x" aria-label="Close color picker" onclick={() => m.closePopover()}>×</button>
            </div>
            <div class="st-swatches">
                {#each PALETTE as color, i (i)}
                    <button
                        class="st-dot"
                        aria-label="Color swatch {i + 1}"
                        title="Color swatch {i + 1}"
                        aria-pressed={color.every((v, j) => v === pen.inkColor[j])}
                        style:background={`rgb(${to255(displayColor(color)).slice(0, 3).join(' ')})`}
                        onclick={() => m.chooseSwatch(color)}
                    ></button>
                {/each}
            </div>
            <ColorPick
                color={pen.inkColor}
                onChange={(c) => m.chooseSwatch(c)}
            />
        </div>
    {/if}

    <!-- Collapsible right Layers drawer trigger + Studio Layers drawer -->
    <button
        class="st-layers-toggle"
        class:st-dark={deskmode.studioIsDark}
        class:open={deskmode.studioLayersOpen}
        data-testid="studio-layers-toggle"
        aria-expanded={deskmode.studioLayersOpen}
        title="Toggle layers drawer"
        onclick={() => m.toggleLayers()}
    >
        <svg viewBox="0 0 16 16" aria-hidden="true">
            <path d="M8 2.4 L14 5.6 L8 8.8 L2 5.6 Z" />
            <path d="M2 8.4 L8 11.6 L14 8.4" />
            <path d="M2 11 L8 14.2 L14 11" />
        </svg>
        <span>Layers</span>
        <span class="st-count">{m.layerCount}</span>
    </button>

    {#if deskmode.studioLayersOpen}
        <aside
            class="st-layers-drawer"
            class:st-dark={deskmode.studioIsDark}
            aria-label="Studio layers"
            data-testid="studio-layers-drawer"
        >
            {@render layers()}
        </aside>
    {/if}
{/if}

<style>
    .st-pill {
        position: absolute;
        left: 16px;
        top: 50%;
        transform: translateY(-50%);
        max-height: calc(100% - 24px);
        box-sizing: border-box;
        z-index: 26;
        display: flex;
        flex-direction: column;
        align-items: center;
        gap: 4px;
        padding: 8px 6px;
        border-radius: 16px;
        background: rgba(255, 255, 255, 0.96);
        backdrop-filter: blur(14px);
        border: 1px solid rgba(29, 31, 35, 0.1);
        box-shadow: 0 12px 32px rgba(15, 23, 42, 0.11), 0 1px 3px rgba(15, 23, 42, 0.06);
    }

    .st-pill.st-dark {
        background: rgba(26, 29, 36, 0.94);
        border-color: rgba(255, 255, 255, 0.12);
        box-shadow: 0 16px 40px rgba(0, 0, 0, 0.45);
    }

    .st-tool {
        width: 36px;
        height: 36px;
        border: 0;
        border-radius: 10px;
        background: transparent;
        color: #545a64;
        display: inline-flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
        transition: background-color 140ms cubic-bezier(0.22, 1, 0.36, 1), color 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .st-tool:hover {
        background: rgba(15, 23, 42, 0.06);
        color: #1d1f23;
    }

    .st-tool[aria-pressed='true'] {
        background: var(--accent-fill, #9f0f80);
        color: #ffffff;
    }

    .st-dark .st-tool {
        color: #9fa8b8;
    }

    .st-dark .st-tool:hover {
        background: rgba(255, 255, 255, 0.1);
        color: #ffffff;
    }

    .st-dark .st-tool[aria-pressed='true'] {
        background: var(--bloom, #f385d1);
        color: #170712;
    }

    .st-tool svg {
        width: 20px;
        height: 20px;
        flex-shrink: 0;
        fill: none;
        stroke: currentColor;
        stroke-width: 1.5;
        stroke-linecap: round;
        stroke-linejoin: round;
    }

    .st-sep {
        width: 22px;
        height: 1px;
        background: rgba(15, 23, 42, 0.1);
        margin: 3px 0;
    }

    .st-dark .st-sep {
        background: rgba(255, 255, 255, 0.12);
    }

    .st-swatch-btn {
        width: 28px;
        height: 28px;
        border-radius: 50%;
        border: 2px solid #ffffff;
        box-shadow: 0 0 0 1px rgba(15, 23, 42, 0.18), 0 2px 6px rgba(15, 23, 42, 0.15);
        margin: 3px 0 1px;
        cursor: pointer;
        transition: transform 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .st-dark .st-swatch-btn {
        border-color: rgba(255, 255, 255, 0.88);
        box-shadow: 0 2px 8px rgba(0, 0, 0, 0.45);
    }

    .st-swatch-btn:hover {
        transform: scale(1.08);
    }

    .st-pop {
        position: absolute;
        left: 72px;
        top: 50%;
        transform: translateY(-50%);
        z-index: 28;
        width: min(282px, calc(100% - 84px));
        box-sizing: border-box;
        max-height: calc(100% - 32px);
        overflow-y: auto;
        padding: 14px;
        border-radius: 14px;
        background: rgba(255, 255, 255, 0.98);
        backdrop-filter: blur(16px);
        border: 1px solid rgba(29, 31, 35, 0.1);
        box-shadow: 0 18px 44px rgba(15, 23, 42, 0.14);
        color: #1d1f23;
        font-family: -apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Inter', system-ui, sans-serif;
        display: flex;
        flex-direction: column;
        gap: 12px;
    }

    .st-pop.st-dark {
        background: rgba(26, 29, 36, 0.96);
        border-color: rgba(255, 255, 255, 0.12);
        box-shadow: 0 20px 52px rgba(0, 0, 0, 0.52);
        color: #eef1f6;
    }

    .st-pop-head {
        display: flex;
        align-items: center;
        justify-content: space-between;
        font-size: 13px;
        font-weight: 600;
    }

    .st-pop-x {
        width: 26px;
        height: 26px;
        border: 0;
        border-radius: 6px;
        background: transparent;
        color: #545a64;
        font-size: 16px;
        cursor: pointer;
    }

    .st-pop-x:hover {
        background: rgba(15, 23, 42, 0.06);
        color: #1d1f23;
    }

    .st-dark .st-pop-x {
        color: #9fa8b8;
    }

    .st-dark .st-pop-x:hover {
        background: rgba(255, 255, 255, 0.1);
        color: #ffffff;
    }

    .st-weights {
        display: flex;
        padding: 3px;
        background: var(--input);
        border-radius: 12px;
    }
    .st-weights button {
        flex: 1;
        border: 0;
        border-radius: 9px;
        min-height: 34px;
        color: var(--dim);
        background: transparent;
        cursor: pointer;
    }
    .st-weights button:hover { background: var(--panel); }
    .st-weights button[aria-pressed='true'] { background: var(--accent-fill); color: var(--on-accent); }
    .st-slider {
        display: flex;
        flex-direction: column;
        gap: 6px;
        font-size: 12.5px;
        color: #545a64;
    }

    .st-dark .st-slider {
        color: #a9b2c3;
    }

    .st-slider > span {
        display: flex;
        justify-content: space-between;
    }

    .st-slider strong {
        color: #1d1f23;
        font-weight: 600;
    }

    .st-dark .st-slider strong {
        color: #ffffff;
    }

    .st-slider input[type='range'] {
        width: 100%;
        accent-color: var(--accent, #9f0f80);
    }

    .st-dark .st-slider input[type='range'] {
        accent-color: var(--bloom, #f385d1);
    }

    .st-brush-grid {
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 6px;
    }

    .st-brush-head {
        grid-column: 1 / -1;
        margin-top: 4px;
        font-size: 10.5px;
        font-weight: 600;
        letter-spacing: 0.04em;
        text-transform: uppercase;
        color: #6b717c;
    }

    .st-dark .st-brush-head {
        color: #9aa3b2;
    }

    .st-brush-chip {
        padding: 6px 8px;
        border: 1px solid rgba(15, 23, 42, 0.1);
        border-radius: 8px;
        background: #f5f6f9;
        color: #1d1f23;
        font-family: inherit;
        font-size: 12px;
        text-align: left;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        cursor: pointer;
    }

    .st-brush-chip:hover {
        background: #ebedf2;
    }

    .st-brush-chip.active {
        background: rgba(159, 15, 128, 0.1);
        border-color: var(--accent, #9f0f80);
        color: var(--accent, #9f0f80);
        font-weight: 600;
    }

    .st-dark .st-brush-chip {
        border-color: rgba(255, 255, 255, 0.1);
        background: rgba(255, 255, 255, 0.05);
        color: #d7dde8;
    }

    .st-dark .st-brush-chip:hover {
        background: rgba(255, 255, 255, 0.12);
    }

    .st-brush-sec {
        display: flex;
        flex-direction: column;
        gap: 6px;
    }

    .st-brush-sec-head {
        font-size: 10.5px;
        font-weight: 650;
        text-transform: uppercase;
        letter-spacing: 0.04em;
        color: #9f0f80;
    }

    .st-dark .st-brush-sec-head {
        color: #f385d1;
    }

    .st-brush-custom {
        border-color: rgba(159, 15, 128, 0.24);
    }

    .st-brush-acts {
        display: grid;
        grid-template-columns: 1fr 1fr;
        gap: 6px;
    }

    .st-bp-btn {
        height: 30px;
        padding: 0 8px;
        border-radius: 8px;
        border: 1px solid rgba(15, 23, 42, 0.14);
        background: #ffffff;
        color: #1d1f23;
        font-family: inherit;
        font-size: 11.5px;
        font-weight: 600;
        cursor: pointer;
        white-space: nowrap;
    }

    .st-bp-btn:hover {
        border-color: #9f0f80;
        color: #9f0f80;
    }

    .st-bp-primary {
        background: #9f0f80;
        border-color: #9f0f80;
        color: #ffffff;
    }

    .st-bp-primary:hover {
        background: #860c6b;
        border-color: #860c6b;
        color: #ffffff;
    }

    .st-dark .st-bp-btn {
        background: rgba(255, 255, 255, 0.08);
        border-color: rgba(255, 255, 255, 0.14);
        color: #eef1f6;
    }

    .st-dark .st-bp-primary {
        background: #f385d1;
        border-color: #f385d1;
        color: #170712;
    }

    .st-bp-link {
        border: 0;
        background: transparent;
        color: #9f0f80;
        font-family: inherit;
        font-size: 11.5px;
        font-weight: 550;
        text-align: left;
        padding: 2px 0;
        cursor: pointer;
    }

    .st-bp-link:hover {
        text-decoration: underline;
    }

    .st-dark .st-bp-link {
        color: #f385d1;
    }

    .st-dark .st-brush-chip.active {
        background: rgba(243, 133, 209, 0.2);
        border-color: var(--bloom, #f385d1);
        color: #ffffff;
    }

    .st-swatches {
        display: grid;
        grid-template-columns: repeat(4, 1fr);
        gap: 10px;
        justify-items: center;
    }

    .st-dot {
        width: 28px;
        height: 28px;
        border-radius: 50%;
        border: 2px solid rgba(15, 23, 42, 0.14);
        cursor: pointer;
        transition: transform 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .st-dot[aria-pressed='true'] {
        outline: 2px solid currentColor;
        outline-offset: 2px;
        color: inherit;
    }

    .st-dark .st-dot {
        border-color: rgba(255, 255, 255, 0.2);
    }

    .st-dark .st-dot[aria-pressed='true'] {
        border-color: #ffffff;
    }

    .st-adv {
        border-top: 1px solid rgba(15, 23, 42, 0.08);
        padding-top: 8px;
    }

    .st-dark .st-adv {
        border-top-color: rgba(255, 255, 255, 0.08);
    }

    .st-layers-toggle {
        position: absolute;
        right: 16px;
        top: 14px;
        z-index: 27;
        height: 34px;
        padding: 0 12px;
        border-radius: 10px;
        border: 1px solid rgba(29, 31, 35, 0.1);
        background: rgba(255, 255, 255, 0.96);
        backdrop-filter: blur(12px);
        color: #1d1f23;
        font-family: -apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Inter', system-ui, sans-serif;
        font-size: 13px;
        font-weight: 500;
        display: inline-flex;
        align-items: center;
        gap: 7px;
        cursor: pointer;
        box-shadow: 0 6px 20px rgba(15, 23, 42, 0.09);
        transition: background-color 140ms cubic-bezier(0.22, 1, 0.36, 1), border-color 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .st-layers-toggle:hover {
        background: #ffffff;
        border-color: rgba(29, 31, 35, 0.18);
    }

    .st-layers-toggle.open {
        border-color: rgba(159, 15, 128, 0.38);
    }

    .st-layers-toggle.st-dark {
        border-color: rgba(255, 255, 255, 0.12);
        background: rgba(26, 29, 36, 0.94);
        color: #eef1f6;
        box-shadow: 0 8px 24px rgba(0, 0, 0, 0.35);
    }

    .st-layers-toggle.st-dark:hover {
        background: rgba(38, 42, 52, 0.96);
    }

    .st-layers-toggle.st-dark.open {
        border-color: rgba(243, 133, 209, 0.45);
    }

    .st-layers-toggle svg {
        width: 15px;
        height: 15px;
        fill: none;
        stroke: currentColor;
        stroke-width: 1.75;
        stroke-linecap: round;
        stroke-linejoin: round;
    }

    .st-count {
        font-size: 12px;
        color: #545a64;
        font-variant-numeric: tabular-nums;
    }

    .st-dark .st-count {
        color: #9fa8b8;
    }

    .st-layers-drawer {
        position: absolute;
        right: 16px;
        top: 56px;
        bottom: 48px;
        width: 288px;
        z-index: 26;
        border-radius: 14px;
        background: rgba(255, 255, 255, 0.97);
        backdrop-filter: blur(16px);
        border: 1px solid rgba(29, 31, 35, 0.1);
        box-shadow: 0 18px 46px rgba(15, 23, 42, 0.12), 0 1px 3px rgba(15, 23, 42, 0.06);
        color: #1d1f23;
        display: flex;
        flex-direction: column;
        overflow: hidden;
    }

    .st-layers-drawer.st-dark {
        background: rgba(24, 27, 34, 0.96);
        border-color: rgba(255, 255, 255, 0.11);
        box-shadow: 0 22px 56px rgba(0, 0, 0, 0.5);
        color: #eef1f6;
    }

    @media (max-height: 490px) {
        .st-pill { overflow-y: auto; }
        .st-tool, .st-swatch-btn { flex-shrink: 0; }
    }
    @media (max-width: 640px) {
        .st-pop {
            left: 60px;
            width: min(310px, calc(100% - 72px));
            top: calc(50% + 20px);
            max-height: calc(100% - 72px);
        }
        .st-brush-chip { padding: 6px 5px; }
        .st-pill {
            left: 10px;
            padding: 6px 4px;
            gap: 2px;
        }
        .st-tool {
            width: 32px;
            height: 32px;
        }
        .st-layers-drawer {
            right: 10px;
            left: 58px;
            width: auto;
            top: 52px;
            bottom: 58px;
        }
        .st-layers-toggle {
            right: 10px;
            top: 10px;
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .st-tool,
        .st-swatch-btn,
        .st-dot,
        .st-layers-toggle {
            transition: none;
        }
    }
</style>
