<script lang="ts">
    // LayersPanel — Studio-crafted layer stack over `host/web/memex/ui/layerspanel.svelte.lina`.
    // Generous spacing, rounded layer cards, thumbnail/type badges, crisp two-line hierarchy
    // (Layer Name + Blend · Opacity% · strokes), aligned eye/lock icons, and bottom controls.
    import { app } from './app/state/app.svelte';
    import { crd } from './app/state/crd.svelte';
    import { lyr } from './app/state/lyr.svelte';
    import { vp } from './app/state/vp.svelte';
    import { BLEND_MODES, FILTER_KINDS } from './inklayers';
    import { layerLookSet, layerMaskOp, solveCurve, removeLayerRow } from './app/layers';
    import { cardHidden, cardInternal, INTERNAL_NOTE, cardLabel, pushToLayer, pullFromLayer, cardOpacity, setCardOpacity, isPicture, plateLinkedIds, togglePlateLink } from './app/plates';
    import LayerLook from './LayerLook.svelte';
    import CardLook from './CardLook.svelte';
    import { LayersPanelModel } from './ui/layerspanel.gen.svelte';

    let { studio = false, dark = false }: { studio?: boolean; dark?: boolean } = $props();
    const m = new LayersPanelModel();
</script>

<div class="lp-root" class:studio class:dark data-testid="layers-panel">
    <!-- Panel Header -->
    <header class="lp-head">
        <div class="lp-head-title">
            <h3>Layers</h3>
            <span class="lp-count">{m.totalCount}</span>
        </div>
        <div class="lp-head-actions">
            <button
                class="lp-hbtn"
                class:active={vp.viewMirror}
                data-view="mirror"
                title="Mirror canvas view left to right"
                aria-label="Mirror view"
                onclick={() => m.toggleMirror()}
            >
                <svg viewBox="0 0 16 16" aria-hidden="true">
                    <path d="M8 2 V14" stroke-dasharray="1.6 1.6" />
                    <path d="M6 4.2 L2 11.8 H6 Z" />
                    <path d="M10 4.2 L14 11.8 H10 Z" fill="currentColor" stroke="none" />
                </svg>
            </button>
            {#if studio}
                <button
                    class="lp-hbtn"
                    title="Collapse layers drawer"
                    aria-label="Close layers"
                    onclick={() => m.closeStudioDrawer()}
                >
                    <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4.2 4.2 L11.8 11.8 M11.8 4.2 L4.2 11.8" /></svg>
                </button>
            {/if}
        </div>
    </header>

    <!-- Scrollable Layer Cards -->
    <ul class="lp-list" aria-label="Layer stack">
        {#each lyr.panelRows as prow (prow.key)}
            {#if prow.kind === 'group'}
                {@const g = prow.group}
                <li
                    class="lp-card lp-group-card"
                    class:dragging={lyr.layerDrag === prow.key}
                    draggable="true"
                    ondragstart={(e) => {
                        lyr.layerDrag = prow.key;
                        e.dataTransfer?.setData('text/plain', prow.key);
                    }}
                    ondragover={(e) => { if (lyr.layerDrag) e.preventDefault(); }}
                    ondrop={(e) => { e.preventDefault(); m.dropOn(prow.key); }}
                    ondragend={() => (lyr.layerDrag = null)}
                >
                    <div class="lp-group-top">
                        <button
                            class="lp-main"
                            data-group-row={g.id}
                            title="{g.name}: click to select group members, drag to reorder group"
                            onclick={(e) => m.selectGroup(g, e.ctrlKey || e.metaKey)}
                        >
                            <span class="lp-thumb lp-thumb-group" aria-hidden="true">
                                <svg viewBox="0 0 20 20"><path d="M2.5 5.5 A1.5 1.5 0 0 1 4 4 H8 L9.6 5.8 H16 A1.5 1.5 0 0 1 17.5 7.3 V14.5 A1.5 1.5 0 0 1 16 16 H4 A1.5 1.5 0 0 1 2.5 14.5 Z" /></svg>
                            </span>
                            <span class="lp-info">
                                <span class="lp-name">{g.name}</span>
                                <span class="lp-sub">{m.groupMeta(g)}</span>
                            </span>
                        </button>
                        <div class="lp-row-acts">
                            <button
                                class="lp-act"
                                class:off={!g.visible}
                                data-group-visible={g.id}
                                title={g.visible ? 'Hide group' : 'Show group'}
                                aria-label={g.visible ? 'Hide group' : 'Show group'}
                                onclick={() => m.groupVis(g)}
                            >
                                <svg viewBox="0 0 16 16" aria-hidden="true">
                                    {#if g.visible}
                                        <path d="M1.6 8 C3.6 4.4 12.4 4.4 14.4 8 C12.4 11.6 3.6 11.6 1.6 8 Z" />
                                        <circle cx="8" cy="8" r="2" />
                                    {:else}
                                        <path d="M2.2 2.2 L13.8 13.8" />
                                        <path d="M4.2 5.2 C2.8 6.2 1.9 7.2 1.6 8 C3.6 11.6 12.4 11.6 14.4 8 C13.8 6.9 12.8 5.9 11.6 5.1" />
                                    {/if}
                                </svg>
                            </button>
                            <button
                                class="lp-act"
                                data-group-ungroup={g.id}
                                title="Ungroup layers"
                                aria-label="Ungroup"
                                onclick={() => m.groupUngroup(g.id)}
                            >
                                <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4.2 4.2 L11.8 11.8 M11.8 4.2 L4.2 11.8" /></svg>
                            </button>
                        </div>
                    </div>
                    <div class="lp-group-ctrl">
                        <input
                            class="lp-group-slider"
                            data-group-opacity={g.id}
                            type="range"
                            min="0"
                            max="100"
                            step="1"
                            value={Math.round(g.opacity * 100)}
                            aria-label="Group opacity"
                            oninput={(e) => m.groupOpacity(g, Number((e.currentTarget as HTMLInputElement).value))}
                        />
                        <button class="lp-mini" data-group-rot={g.id} title="Rotate group 15°" onclick={() => m.groupRot(g)}>15°</button>
                        <button class="lp-mini" data-group-scale={g.id} title="Scale group 110%" onclick={() => m.groupScale(g)}>110%</button>
                    </div>
                </li>
            {:else}
                {@const row = prow.member}
                <li
                    class="lp-card"
                    class:ingroup={!!prow.group}
                    class:active={!!row.layer && row.layer.id === lyr.activeLayer}
                    class:sel={lyr.stackSel.includes(row.key) || (!!row.card && crd.cardSel.includes(row.card.id))}
                    class:hidden-row={(!!row.layer && row.layer.visible === false) || (!!row.card && cardHidden(row.card))}
                    class:dragging={lyr.layerDrag === row.key}
                    draggable="true"
                    ondragstart={(e) => {
                        lyr.layerDrag = row.key;
                        e.dataTransfer?.setData('text/plain', row.key);
                    }}
                    ondragover={(e) => { if (lyr.layerDrag) e.preventDefault(); }}
                    ondrop={(e) => { e.preventDefault(); m.dropOn(row.key); }}
                    ondragend={() => (lyr.layerDrag = null)}
                >
                    {#if row.layer}
                        {@const l = row.layer}
                        {@const strokes = lyr.strokeCounts[l.id] ?? 0}
                        <button
                            class="lp-main layerrow"
                            data-layer-row={l.id}
                            class:active={l.id === lyr.activeLayer}
                            class:sel={lyr.stackSel.includes(l.id)}
                            title="{m.layerTitle(l)}: {m.layerMeta(l)} (Ctrl/Cmd-click to multi-select, drag or Alt+↑/↓ to reorder)"
                            onclick={(e) => m.selectLayer(l.id, e.ctrlKey || e.metaKey)}
                            onkeydown={(e) => {
                                if (!e.altKey || (e.key !== 'ArrowUp' && e.key !== 'ArrowDown')) return;
                                const list = e.currentTarget.closest('.lp-list');
                                if (!m.nudgeRow(row.key, e.key === 'ArrowUp' ? -1 : 1)) return;
                                e.preventDefault();
                                // The keyed list moves the row's node, and a moved
                                // node loses focus; give it back so the next
                                // Alt+arrow keeps moving the same row.
                                requestAnimationFrame(() => list?.querySelector<HTMLElement>(`[data-layer-row="${l.id}"]`)?.focus());
                            }}
                        >
                            <span
                                class="lp-thumb"
                                class:lp-thumb-fx={l.kind === 'filter'}
                                class:lp-thumb-ink={l.kind !== 'filter'}
                                class:has-ink={strokes > 0}
                                aria-hidden="true"
                            >
                                {#if l.kind === 'filter'}
                                    <svg viewBox="0 0 20 20"><circle cx="8" cy="10" r="4.8" /><circle cx="12.4" cy="10" r="4.8" /></svg>
                                {:else}
                                    <svg viewBox="0 0 28 20">
                                        <path d="M4 14.5 C7.5 6.5 11.5 15.5 15.5 8 C18.5 3.5 22 9.5 24.5 12.5" />
                                    </svg>
                                {/if}
                                {#if l.mask != null}
                                    <span class="lp-mask-dot" class:on={l.mask} title={l.mask ? 'Mask active' : 'Mask disabled'}></span>
                                {/if}
                            </span>

                            <span class="lp-info">
                                <span class="lp-name">{m.layerTitle(l)}</span>
                                <span class="lp-sub">{m.layerMeta(l)}</span>
                            </span>
                        </button>

                        <div class="lp-row-acts">
                            <button
                                class="lp-act"
                                class:off={l.visible === false}
                                title={l.visible !== false ? 'Hide layer' : 'Show layer'}
                                aria-label={l.visible !== false ? 'Hide layer' : 'Show layer'}
                                onclick={() => m.toggleVis(l)}
                            >
                                <svg viewBox="0 0 16 16" aria-hidden="true">
                                    {#if l.visible !== false}
                                        <path d="M1.6 8 C3.6 4.4 12.4 4.4 14.4 8 C12.4 11.6 3.6 11.6 1.6 8 Z" />
                                        <circle cx="8" cy="8" r="2" />
                                    {:else}
                                        <path d="M2.2 2.2 L13.8 13.8" />
                                        <path d="M4.2 5.2 C2.8 6.2 1.9 7.2 1.6 8 C3.6 11.6 12.4 11.6 14.4 8 C13.8 6.9 12.8 5.9 11.6 5.1" />
                                    {/if}
                                </svg>
                            </button>
                            <button
                                class="lp-act internaltoggle"
                                class:on={!!l.internal}
                                aria-pressed={!!l.internal}
                                title="Internal layer: {INTERNAL_NOTE}"
                                aria-label="Toggle internal layer"
                                onclick={() => m.toggleInt(l)}
                            >
                                <svg viewBox="0 0 16 16" aria-hidden="true">
                                    <rect x="3.5" y="7.2" width="9" height="6.4" rx="1.4" />
                                    <path d="M5.5 7.2 V5.2 A2.5 2.5 0 0 1 10.5 5.2 V7.2" />
                                </svg>
                            </button>
                        </div>
                    {:else if row.card}
                        {@const c = row.card}
                        <button
                            class="lp-main layerrow platetag"
                            data-card-row={`card:${c.id}`}
                            class:hiddenrow={cardHidden(c)}
                            class:sel={crd.cardSel.includes(c.id) || lyr.stackSel.includes(`card:${c.id}`)}
                            title="{m.cardTitle(c)}: click to select and center"
                            onclick={(e) => m.selectCard(c, e.shiftKey, e.ctrlKey || e.metaKey)}
                        >
                            <span class="lp-thumb lp-thumb-card" aria-hidden="true">
                                {#if isPicture(c)}
                                    <svg viewBox="0 0 20 20"><rect x="2.5" y="3.5" width="15" height="13" rx="2" /><circle cx="7" cy="8" r="1.4" /><path d="M3.5 14 L8 9.8 L11.5 13 L14 10.8 L16.5 14" /></svg>
                                {:else}
                                    <svg viewBox="0 0 20 20"><rect x="3.5" y="3" width="13" height="14" rx="2" /><path d="M6.5 7.5 H13.5 M6.5 10.5 H13.5 M6.5 13.5 H10.5" /></svg>
                                {/if}
                            </span>
                            <span class="lp-info">
                                <span class="lp-name">{m.cardTitle(c)}</span>
                                <span class="lp-sub">{m.cardMeta(c)}</span>
                            </span>
                        </button>

                        <div class="lp-row-acts">
                            <button
                                class="lp-act"
                                class:off={cardHidden(c)}
                                title={cardHidden(c) ? 'Show card' : 'Hide card'}
                                aria-label={cardHidden(c) ? 'Show card' : 'Hide card'}
                                onclick={() => m.toggleCardVis(c)}
                            >
                                <svg viewBox="0 0 16 16" aria-hidden="true">
                                    {#if !cardHidden(c)}
                                        <path d="M1.6 8 C3.6 4.4 12.4 4.4 14.4 8 C12.4 11.6 3.6 11.6 1.6 8 Z" />
                                        <circle cx="8" cy="8" r="2" />
                                    {:else}
                                        <path d="M2.2 2.2 L13.8 13.8" />
                                        <path d="M4.2 5.2 C2.8 6.2 1.9 7.2 1.6 8 C3.6 11.6 12.4 11.6 14.4 8 C13.8 6.9 12.8 5.9 11.6 5.1" />
                                    {/if}
                                </svg>
                            </button>
                            <button
                                class="lp-act internaltoggle"
                                class:on={cardInternal(c)}
                                aria-pressed={cardInternal(c)}
                                title="Internal card: {INTERNAL_NOTE}"
                                aria-label="Toggle internal card"
                                onclick={() => m.toggleCardInt(c)}
                            >
                                <svg viewBox="0 0 16 16" aria-hidden="true">
                                    <rect x="3.5" y="7.2" width="9" height="6.4" rx="1.4" />
                                    <path d="M5.5 7.2 V5.2 A2.5 2.5 0 0 1 10.5 5.2 V7.2" />
                                </svg>
                            </button>
                        </div>
                    {/if}
                </li>
            {/if}
        {/each}
    </ul>

    <!-- Active Filter / Mask / Reference Plate Details -->
    {#each lyr.layers.filter((x) => x.id === lyr.activeLayer && (x.kind === 'filter' || x.mask != null)) as al (al.id)}
        <div class="lp-detail">
            <LayerLook
                layer={al}
                schema={al.filter ? (lyr.fxSchemas?.[al.filter] ?? null) : null}
                maskPaint={lyr.maskPaint === al.id}
                compact={true}
                onlook={(p) => layerLookSet(al, p)}
                onmask={(op) => void layerMaskOp(al, op)}
                onremove={() => void removeLayerRow(al)}
                solve={solveCurve}
            />
        </div>
    {/each}

    {#each app.cards.filter((c) => c.id === lyr.lookCard && isPicture(c)) as pc (`${app.cardsDoc ?? ''}:${pc.id}`)}
        <div class="lp-detail">
            <CardLook
                card={pc}
                label={cardLabel(pc)}
                opacity={cardOpacity(pc)}
                onopacity={(v) => setCardOpacity(pc, v)}
                onplace={(under) => (under ? pushToLayer(pc) : pullFromLayer(pc))}
                activeLayer={lyr.activeLayer}
                linked={plateLinkedIds(pc).includes(lyr.activeLayer)}
                onlink={() => togglePlateLink(pc, lyr.activeLayer)}
            />
        </div>
    {/each}

    <!-- Filter picker popover (opens cleanly above footer) -->
    {#if lyr.fxMenu}
        <div class="lp-fx-pop" role="menu" aria-label="Add filter layer">
            <div class="lp-fx-head">Add filter layer</div>
            <div class="lp-fx-grid">
                {#each FILTER_KINDS as f (f.id)}
                    <button
                        class="lp-fx-item"
                        role="menuitem"
                        data-fx={f.id}
                        onclick={() => m.pickFilter(f.id)}
                    >{f.label}</button>
                {/each}
            </div>
        </div>
    {/if}

    <!-- Clean Bottom Footer: Active Brush Page Quick Bar + Blend Mode + Opacity + Add Layer/Group/Mask/Filter -->
    <footer class="lp-footer" data-layer={m.activeLayerObj?.id ?? ''}>
        {#if studio}
            <div class="lp-brush-bar" data-testid="layers-brush-bar">
                <span class="lp-brush-name" title="Active Studio brush">{m.activeBrushName()}</span>
                <div class="lp-brush-btns">
                    <button
                        class="lp-brush-act"
                        type="button"
                        data-testid="layers-edit-brush-page"
                        title="Inspect or edit this brush's live Page"
                        onclick={() => m.editActiveBrushPage()}
                    >Edit Page</button>
                    <button
                        class="lp-brush-act lp-brush-fork"
                        type="button"
                        data-testid="layers-fork-brush"
                        title="Fork as a custom Brush Page"
                        onclick={() => m.forkActiveBrushPage()}
                    >Fork</button>
                </div>
            </div>
        {/if}
        {#if m.activeLayerObj}
            <div class="lp-ctrl-grid">
                <label class="lp-field">
                    <span>Blend</span>
                    <select
                        class="lp-select blend"
                        aria-label="Blend mode"
                        value={m.activeBlend}
                        onchange={(e) => m.setBlend((e.currentTarget as HTMLSelectElement).value)}
                    >
                        {#each BLEND_MODES as [id, name] (id)}
                            <option value={id}>{name}</option>
                        {/each}
                    </select>
                </label>

                <label class="lp-field">
                    <span class="lp-field-row">
                        <span>Opacity</span>
                        <strong>{m.activeOpacityPct}%</strong>
                    </span>
                    <input
                        class="lp-range opacity"
                        type="range"
                        min="0"
                        max="100"
                        step="1"
                        aria-label="Layer opacity"
                        value={m.activeOpacityPct}
                        oninput={(e) => m.setOpacity(Number((e.currentTarget as HTMLInputElement).value))}
                    />
                </label>
            </div>
        {/if}

        <div class="lp-actions">
            <button
                class="lp-add-primary"
                title="Add new ink layer"
                aria-label="Add layer"
                onclick={() => m.newLayer()}
            >
                <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3.2 V12.8 M3.2 8 H12.8" /></svg>
                <span>Layer</span>
            </button>
            <button
                class="lp-add-btn"
                class:active={lyr.fxMenu}
                title="Add filter layer"
                aria-label="Add filter"
                onclick={() => m.toggleFxMenu()}
            >Filter</button>
            <button
                class="lp-add-btn"
                class:active={!!m.activeLayerObj && lyr.maskPaint === m.activeLayerObj.id}
                disabled={!m.activeLayerObj}
                title="Add or paint layer mask"
                aria-label="Mask"
                onclick={() => m.quickMask()}
            >Mask</button>
            <button
                class="lp-add-btn"
                data-group-create
                title="Group selected layers (Ctrl/Cmd-click multiple rows)"
                aria-label="Group selected layers"
                onclick={() => m.groupSel()}
            >Group</button>
            <button
                class="lp-add-btn"
                data-testid="layers-remove-active"
                disabled={!m.activeLayerObj || lyr.layers.length <= 1}
                title="Remove active layer"
                aria-label="Remove active layer"
                onclick={() => m.removeActive()}
            >Remove</button>
        </div>
    </footer>
</div>

<style>
    .lp-root {
        --lp-bg: var(--panel2, #ffffff);
        --lp-card-bg: var(--panel, #f2f3f5);
        --lp-card-hover: var(--input, #e9ebef);
        --lp-border: var(--border2, #d3d6dc);
        --lp-ink: var(--text, #1d1f23);
        --lp-muted: var(--dim, #545a64);
        --lp-accent: var(--accent, #9f0f80);
        --lp-accent-soft: var(--accent-soft, rgba(159, 15, 128, 0.1));
        --lp-accent-ink: var(--on-accent, #ffffff);
        --lp-thumb-bg: #ffffff;

        display: flex;
        flex-direction: column;
        height: 100%;
        min-height: 0;
        position: relative;
        background: var(--lp-bg);
        color: var(--lp-ink);
        font-family: -apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Inter', system-ui, sans-serif;
        font-variant-numeric: tabular-nums;
    }

    .lp-root.studio {
        --lp-bg: transparent;
        --lp-card-bg: #f5f6fa;
        --lp-card-hover: #eceef5;
        --lp-border: #e3e6ee;
        --lp-ink: #1d1f23;
        --lp-muted: #5a6070;
        --lp-accent: var(--accent, #9f0f80);
        --lp-accent-soft: rgba(159, 15, 128, 0.08);
        --lp-accent-ink: #ffffff;
        --lp-thumb-bg: #ffffff;
    }

    .lp-root.studio.dark {
        --lp-bg: transparent;
        --lp-card-bg: rgba(255, 255, 255, 0.045);
        --lp-card-hover: rgba(255, 255, 255, 0.085);
        --lp-border: rgba(255, 255, 255, 0.1);
        --lp-ink: #eef1f6;
        --lp-muted: #9aa3b5;
        --lp-accent: var(--bloom, #f385d1);
        --lp-accent-soft: rgba(243, 133, 209, 0.16);
        --lp-accent-ink: #170712;
        --lp-thumb-bg: #f6f7f9;
    }

    .lp-head {
        display: flex;
        align-items: center;
        justify-content: space-between;
        padding: 13px 14px 11px;
        border-bottom: 1px solid var(--lp-border);
        flex: none;
    }

    .lp-head-title {
        display: flex;
        align-items: center;
        gap: 7px;
    }

    .lp-head h3 {
        margin: 0;
        font-size: 13.5px;
        font-weight: 600;
        letter-spacing: -0.01em;
    }

    .lp-count {
        font-size: 12px;
        color: var(--lp-muted);
    }

    .lp-head-actions {
        display: flex;
        align-items: center;
        gap: 4px;
    }

    .lp-hbtn {
        width: 28px;
        height: 28px;
        border: 0;
        border-radius: 7px;
        background: transparent;
        color: var(--lp-muted);
        display: inline-flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
        transition: background-color 140ms cubic-bezier(0.22, 1, 0.36, 1), color 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .lp-hbtn:hover {
        background: var(--lp-card-hover);
        color: var(--lp-ink);
    }

    .lp-hbtn.active {
        background: var(--lp-accent-soft);
        color: var(--lp-accent);
    }

    .lp-hbtn svg {
        width: 15px;
        height: 15px;
        fill: none;
        stroke: currentColor;
        stroke-width: 1.7;
        stroke-linecap: round;
        stroke-linejoin: round;
    }

    .lp-list {
        flex: 1 1 auto;
        min-height: 0;
        overflow-y: auto;
        list-style: none;
        margin: 0;
        padding: 10px 10px 14px;
        display: flex;
        flex-direction: column;
        gap: 7px;
    }

    .lp-card {
        position: relative;
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 9px 10px;
        border-radius: 10px;
        border: 1px solid transparent;
        background: var(--lp-card-bg);
        cursor: grab;
        transition: background-color 140ms cubic-bezier(0.22, 1, 0.36, 1), border-color 140ms cubic-bezier(0.22, 1, 0.36, 1), opacity 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .lp-card:hover {
        background: var(--lp-card-hover);
    }

    .lp-card.active {
        background: var(--lp-accent-soft);
        border-color: color-mix(in srgb, var(--lp-accent) 44%, transparent);
    }

    .lp-card.active::before {
        content: '';
        position: absolute;
        left: 0;
        top: 8px;
        bottom: 8px;
        width: 3px;
        border-radius: 0 3px 3px 0;
        background: var(--lp-accent);
    }

    .lp-card.sel:not(.active) {
        border-color: color-mix(in srgb, var(--lp-accent) 32%, transparent);
    }

    .lp-card.ingroup {
        margin-left: 14px;
    }

    .lp-card.hidden-row {
        opacity: 0.52;
    }

    .lp-card.dragging {
        opacity: 0.35;
    }

    .lp-group-card {
        flex-direction: column;
        align-items: stretch;
        gap: 8px;
    }

    .lp-group-top {
        display: flex;
        align-items: center;
        gap: 8px;
    }

    .lp-group-ctrl {
        display: flex;
        align-items: center;
        gap: 6px;
        padding-top: 4px;
        border-top: 1px solid var(--lp-border);
    }

    .lp-group-slider {
        flex: 1 1 auto;
        min-width: 0;
        accent-color: var(--lp-accent);
    }

    .lp-mini {
        height: 22px;
        padding: 0 6px;
        border: 1px solid var(--lp-border);
        border-radius: 5px;
        background: transparent;
        color: var(--lp-muted);
        font-family: inherit;
        font-size: 11px;
        cursor: pointer;
    }

    .lp-mini:hover {
        background: var(--lp-card-hover);
        color: var(--lp-ink);
    }

    .lp-main {
        flex: 1 1 auto;
        min-width: 0;
        display: flex;
        align-items: center;
        gap: 10px;
        border: 0;
        padding: 0;
        background: transparent;
        color: inherit;
        font-family: inherit;
        text-align: left;
        cursor: pointer;
    }

    .lp-thumb {
        position: relative;
        width: 38px;
        height: 28px;
        border-radius: 6px;
        border: 1px solid var(--lp-border);
        background: var(--lp-thumb-bg);
        display: inline-flex;
        align-items: center;
        justify-content: center;
        flex: none;
        color: #545a64;
        overflow: hidden;
    }

    .lp-thumb-ink {
        background:
            linear-gradient(45deg, rgba(15, 23, 42, 0.05) 25%, transparent 25%, transparent 75%, rgba(15, 23, 42, 0.05) 75%),
            linear-gradient(45deg, rgba(15, 23, 42, 0.05) 25%, transparent 25%, transparent 75%, rgba(15, 23, 42, 0.05) 75%),
            var(--lp-thumb-bg);
        background-size: 8px 8px;
        background-position: 0 0, 4px 4px;
    }

    .lp-thumb-ink svg {
        width: 26px;
        height: 18px;
        fill: none;
        stroke: #9aa3b5;
        stroke-width: 1.8;
        stroke-linecap: round;
    }

    .lp-thumb-ink.has-ink svg {
        stroke: #9f0f80;
    }

    .lp-thumb-fx {
        background: rgba(159, 15, 128, 0.14);
        border-color: rgba(159, 15, 128, 0.35);
        color: var(--lp-accent);
    }

    .lp-thumb-fx svg,
    .lp-thumb-card svg,
    .lp-thumb-group svg {
        width: 16px;
        height: 16px;
        fill: none;
        stroke: currentColor;
        stroke-width: 1.7;
        stroke-linecap: round;
        stroke-linejoin: round;
    }

    .lp-thumb-card {
        background: var(--lp-card-hover);
        color: var(--lp-muted);
    }

    .lp-thumb-group {
        background: var(--lp-accent-soft);
        color: var(--lp-accent);
    }

    .lp-mask-dot {
        position: absolute;
        right: 3px;
        bottom: 3px;
        width: 7px;
        height: 7px;
        border-radius: 50%;
        border: 1px solid #170712;
        background: #9aa3b5;
    }

    .lp-mask-dot.on {
        background: var(--lp-accent);
    }

    .lp-info {
        flex: 1 1 auto;
        min-width: 0;
        display: flex;
        flex-direction: column;
        gap: 2px;
    }

    .lp-name {
        font-size: 13px;
        font-weight: 600;
        line-height: 1.25;
        color: var(--lp-ink);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .lp-sub {
        font-size: 11.5px;
        line-height: 1.25;
        color: var(--lp-muted);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .lp-row-acts {
        display: inline-flex;
        align-items: center;
        gap: 2px;
        flex: none;
    }

    .lp-act {
        width: 28px;
        height: 28px;
        border: 0;
        border-radius: 7px;
        background: transparent;
        color: var(--lp-muted);
        display: inline-flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
        transition: background-color 140ms cubic-bezier(0.22, 1, 0.36, 1), color 140ms cubic-bezier(0.22, 1, 0.36, 1), opacity 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .lp-act:hover {
        background: var(--lp-card-hover);
        color: var(--lp-ink);
    }

    .lp-act.off {
        opacity: 0.45;
    }

    .lp-act.internaltoggle {
        opacity: 0.45;
    }

    .lp-card:hover .lp-act.internaltoggle,
    .lp-act.internaltoggle.on {
        opacity: 1;
    }

    .lp-act.internaltoggle.on {
        color: var(--lp-accent);
        background: var(--lp-accent-soft);
    }

    .lp-act svg {
        width: 15px;
        height: 15px;
        fill: none;
        stroke: currentColor;
        stroke-width: 1.7;
        stroke-linecap: round;
        stroke-linejoin: round;
    }

    .lp-detail {
        padding: 8px 12px;
        border-top: 1px solid var(--lp-border);
        max-height: 210px;
        overflow-y: auto;
        flex: none;
    }

    .lp-fx-pop {
        padding: 10px 12px;
        border-top: 1px solid var(--lp-border);
        background: var(--lp-card-bg);
        flex: none;
    }

    .lp-fx-head {
        font-size: 11.5px;
        font-weight: 600;
        color: var(--lp-muted);
        margin-bottom: 8px;
    }

    .lp-fx-grid {
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 6px;
    }

    .lp-fx-item {
        height: 28px;
        padding: 0 8px;
        border: 1px solid var(--lp-border);
        border-radius: 7px;
        background: transparent;
        color: var(--lp-ink);
        font-family: inherit;
        font-size: 12px;
        text-align: left;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        cursor: pointer;
    }

    .lp-fx-item:hover {
        background: var(--lp-accent-soft);
        border-color: var(--lp-accent);
    }

    .lp-footer {
        flex: none;
        padding: 12px 14px 14px;
        border-top: 1px solid var(--lp-border);
        display: flex;
        flex-direction: column;
        gap: 12px;
    }

    .lp-ctrl-grid {
        display: flex;
        flex-direction: column;
        gap: 10px;
    }

    .lp-field {
        display: flex;
        flex-direction: column;
        gap: 5px;
        font-size: 12px;
        color: var(--lp-muted);
    }

    .lp-field-row {
        display: flex;
        justify-content: space-between;
        align-items: center;
    }

    .lp-field-row strong {
        color: var(--lp-ink);
        font-weight: 600;
    }

    .lp-select {
        width: 100%;
        height: 32px;
        padding: 0 9px;
        border: 1px solid var(--lp-border);
        border-radius: 8px;
        background: var(--lp-card-bg);
        color: var(--lp-ink);
        font-family: inherit;
        font-size: 12.5px;
    }

    .lp-range {
        width: 100%;
        margin: 0;
        accent-color: var(--lp-accent);
        cursor: pointer;
    }

    .lp-actions {
        display: grid;
        grid-template-columns: 1.25fr 1fr 1fr 1fr;
        gap: 6px;
    }

    .lp-add-primary,
    .lp-add-btn {
        height: 32px;
        border-radius: 8px;
        font-family: inherit;
        font-size: 12.5px;
        font-weight: 600;
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 4px;
        cursor: pointer;
        transition: background-color 140ms cubic-bezier(0.22, 1, 0.36, 1), border-color 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .lp-add-primary {
        border: 0;
        background: var(--lp-accent);
        color: var(--lp-accent-ink);
    }

    .lp-add-primary:hover {
        filter: brightness(1.06);
    }

    .lp-add-primary svg {
        width: 14px;
        height: 14px;
        fill: none;
        stroke: currentColor;
        stroke-width: 2.2;
        stroke-linecap: round;
    }

    .lp-add-btn {
        border: 1px solid var(--lp-border);
        background: var(--lp-card-bg);
        color: var(--lp-ink);
        font-weight: 500;
    }

    .lp-add-btn:hover {
        background: var(--lp-card-hover);
    }

    .lp-add-btn.active {
        background: var(--lp-accent-soft);
        border-color: var(--lp-accent);
        color: var(--lp-accent);
    }

    .lp-add-btn:disabled {
        opacity: 0.4;
        cursor: default;
    }

    .lp-brush-bar {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 6px;
        padding: 6px 8px;
        margin-bottom: 8px;
        border-radius: 8px;
        background: var(--lp-card-bg);
        border: 1px solid var(--lp-border);
    }

    .lp-brush-name {
        font-size: 12px;
        font-weight: 600;
        color: var(--lp-ink);
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        min-width: 0;
    }

    .lp-brush-btns {
        display: flex;
        align-items: center;
        gap: 4px;
        flex-shrink: 0;
    }

    .lp-brush-act {
        height: 24px;
        padding: 0 7px;
        border-radius: 6px;
        border: 1px solid var(--lp-border);
        background: var(--lp-bg);
        color: var(--lp-ink);
        font-family: inherit;
        font-size: 11px;
        font-weight: 550;
        cursor: pointer;
    }

    .lp-brush-act:hover {
        border-color: var(--lp-accent);
        color: var(--lp-accent);
    }

    .lp-brush-fork {
        background: var(--lp-accent);
        border-color: var(--lp-accent);
        color: var(--lp-accent-ink);
    }

    .lp-brush-fork:hover {
        color: var(--lp-accent-ink);
        filter: brightness(1.06);
    }

    @media (prefers-reduced-motion: reduce) {
        .lp-hbtn,
        .lp-card,
        .lp-act,
        .lp-add-primary,
        .lp-add-btn {
            transition: none;
        }
    }
</style>
