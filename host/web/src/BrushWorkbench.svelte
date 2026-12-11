<script lang="ts">
    // BrushWorkbench — Interactive direct-manipulation Studio Brush Page workbench.
    // Crisp white + Redbud purple (#9f0f80) Vannevar Light Mode Studio aesthetic.
    // Powered by the Lina+Bento paint engine (WebGL2/CPU — zero WebGPU required).
    import { onMount } from 'svelte';
    import {
        BrushWorkbenchModel,
        DAB_SIZE,
        CURVE_W,
        CURVE_H,
        CURVE_PAD,
        PAD_W,
        PAD_H,
        SCRATCH_W,
        SCRATCH_H,
        WORKBENCH_SWATCHES,
    } from './ui/brushworkbench.gen.svelte';
    import { brushPages } from './brushpages.gen.svelte';

    const m = new BrushWorkbenchModel();

    onMount(() => {
        m.syncFromStore();
        void m.initScratchpad();
        return () => m.destroyScratchpad();
    });

    $effect(() => {
        void brushPages.version;
        void brushPages.activePageBrush;
        m.syncFromStore();
    });
</script>

{#if brushPages.activePageBrush || brushPages.activePageDiag}
    {@const ent = brushPages.activePageBrush}
    {@const diag = brushPages.activePageDiag}
    <section
        class="bw-root"
        data-testid="brush-workbench"
        aria-label="Brush Studio Workbench"
    >
        <header class="bw-head">
            <div class="bw-title-group">
                <span class="bw-badge" class:custom={ent?.sourceKind === 'custom'}>
                    {ent?.sourceKind === 'custom' ? 'Custom Brush Page' : 'Root Brush Page'}
                </span>
                <h2 class="bw-name">{ent?.name ?? 'Brush Page'}</h2>
                {#if ent?.base && ent.base.toLowerCase() !== ent.name.toLowerCase()}
                    <span class="bw-inherit">inherits {ent.base}</span>
                {/if}
                {#if diag}
                    <span class="bw-status bw-status-err" data-testid="brush-diag-badge">
                        Syntax diagnostic — Studio keeps last valid brush
                    </span>
                {:else}
                    <span class="bw-status bw-status-ok" data-testid="brush-sync-badge">
                        Synced to Studio
                    </span>
                {/if}
            </div>
            <div class="bw-actions">
                <button
                    class="bw-btn"
                    type="button"
                    data-testid="workbench-open-library"
                    onclick={() => m.openLibrary()}
                >Library</button>
                <button
                    class="bw-btn"
                    type="button"
                    data-testid="workbench-fork-brush"
                    onclick={() => m.forkCurrent()}
                >Fork Brush</button>
                <button
                    class="bw-btn bw-btn-primary"
                    type="button"
                    data-testid="workbench-use-studio"
                    onclick={() => m.useInStudio()}
                >Use in Studio</button>
            </div>
        </header>

        {#if diag}
            <div class="bw-diag" role="alert" data-testid="brush-page-diagnostic">
                <strong>Line {diag.line}:{diag.col}</strong> — {diag.error}
                <span class="bw-diag-note">Studio remains active with the last valid brush profile until fixed.</span>
            </div>
        {/if}

        <div class="bw-grid">
            <!-- Panel A: Direct-Manipulation Dab & Grain Preview -->
            <div class="bw-panel bw-dab-panel">
                <div class="bw-panel-head">
                    <span>Dab &amp; Grain</span>
                    <span class="bw-meta">soft {Math.round(m.localSoftness * 100)}% · asp {Math.round(m.localAspect * 100)}%</span>
                </div>
                <div class="bw-dab-stage" style:width="{DAB_SIZE}px" style:height="{DAB_SIZE}px">
                    <canvas
                        bind:this={m.dabCanvas}
                        class="bw-dab-cv"
                        data-testid="brush-dab-preview"
                        width={DAB_SIZE}
                        height={DAB_SIZE}
                    ></canvas>
                    <svg
                        class="bw-dab-overlay"
                        width={DAB_SIZE}
                        height={DAB_SIZE}
                        viewBox="0 0 {DAB_SIZE} {DAB_SIZE}"
                        aria-label="Direct dab softness and aspect handles"
                    >
                        <circle
                            cx={DAB_SIZE / 2}
                            cy={DAB_SIZE / 2}
                            r={Math.max(3, (DAB_SIZE * 0.34) * (1 - m.localSoftness))}
                            fill="none"
                            stroke="#9f0f80"
                            stroke-width="1.25"
                            stroke-dasharray="3 2"
                            opacity="0.78"
                        />
                        <circle
                            class="bw-handle"
                            data-testid="dab-softness-handle"
                            cx={m.softnessHandleX()}
                            cy={m.softnessHandleY()}
                            r="5.5"
                            role="slider"
                            aria-label="Drag radially to adjust softness"
                            aria-valuenow={Math.round(m.localSoftness * 100)}
                            tabindex="0"
                            onpointerdown={(e) => m.onDabHandleDown(e, 'softness')}
                            onpointermove={(e) => m.onDabHandleMove(e)}
                            onpointerup={() => m.onDabHandleUp()}
                            onpointercancel={() => m.onDabHandleUp()}
                        />
                        <circle
                            class="bw-handle bw-handle-aspect"
                            data-testid="dab-aspect-handle"
                            cx={m.aspectHandleX()}
                            cy={m.aspectHandleY()}
                            r="5"
                            role="slider"
                            aria-label="Drag to adjust nib aspect and angle"
                            aria-valuenow={Math.round(m.localAspect * 100)}
                            tabindex="0"
                            onpointerdown={(e) => m.onDabHandleDown(e, 'aspect')}
                            onpointermove={(e) => m.onDabHandleMove(e)}
                            onpointerup={() => m.onDabHandleUp()}
                            onpointercancel={() => m.onDabHandleUp()}
                        />
                    </svg>
                </div>
                <div class="bw-hint">Drag ring for softness · top handle for nib angle</div>
            </div>

            <!-- Panel B: Interactive Pressure Curve + 2D Tactile Pads -->
            <div class="bw-panel bw-curve-panel">
                <div class="bw-panel-head">
                    <span>Pressure Curve</span>
                    <span class="bw-meta">drag knots directly</span>
                </div>
                <div class="bw-curve-row">
                    <svg
                        bind:this={m.curveSvg}
                        class="bw-curve-svg"
                        data-testid="brush-curve-editor"
                        width={CURVE_W}
                        height={CURVE_H}
                        viewBox="0 0 {CURVE_W} {CURVE_H}"
                        role="application"
                        aria-label="Brush pressure response curve"
                        onpointermove={(e) => m.onCurveMove(e)}
                        onpointerup={() => m.onCurveUp()}
                        onpointercancel={() => m.onCurveUp()}
                    >
                        <rect x="0" y="0" width={CURVE_W} height={CURVE_H} rx="8" fill="#ffffff" stroke="#e4e6ec" />
                        {#each [0.25, 0.5, 0.75] as g}
                            <line
                                x1={m.cx(g)}
                                y1={CURVE_PAD}
                                x2={m.cx(g)}
                                y2={CURVE_H - CURVE_PAD}
                                stroke="#f1f3f7"
                            />
                            <line
                                x1={CURVE_PAD}
                                y1={m.cy(g)}
                                x2={CURVE_W - CURVE_PAD}
                                y2={m.cy(g)}
                                stroke="#f1f3f7"
                            />
                        {/each}
                        <line
                            x1={m.cx(0)}
                            y1={m.cy(0)}
                            x2={m.cx(1)}
                            y2={m.cy(1)}
                            stroke="#d8dce6"
                            stroke-dasharray="3 3"
                        />
                        <polyline
                            points={m.curvePolyline()}
                            fill="none"
                            stroke="#9f0f80"
                            stroke-width="2.4"
                            stroke-linecap="round"
                            stroke-linejoin="round"
                        />
                        {#each m.localCurve as pt, i (i)}
                            <circle
                                class="bw-handle"
                                data-curve-knot={i}
                                cx={m.cx(pt[0])}
                                cy={m.cy(pt[1])}
                                r="5.5"
                                role="slider"
                                aria-label="Pressure knot {i + 1}"
                                aria-valuenow={Math.round(pt[1] * 100)}
                                tabindex="0"
                                onpointerdown={(e) => m.onCurveKnotDown(e, i)}
                            />
                        {/each}
                    </svg>

                    <div class="bw-pads">
                        <div
                            bind:this={m.grainPadEl}
                            class="bw-pad"
                            data-testid="brush-grain-pad"
                            style:width="{PAD_W}px"
                            style:height="{PAD_H}px"
                            role="application"
                            aria-label="Scatter and paper grain pad"
                            onpointerdown={(e) => m.onPadDown(e, 'grainpad')}
                            onpointermove={(e) => m.onPadMove(e, 'grainpad')}
                            onpointerup={() => m.onPadUp('grainpad')}
                            onpointercancel={() => m.onPadUp('grainpad')}
                        >
                            <span class="bw-pad-lbl">Grain / Scatter</span>
                            <span
                                class="bw-pad-dot"
                                style:left="{Math.min(100, (m.localScatter / 0.35) * 100)}%"
                                style:top="{(1 - m.localGrain) * 100}%"
                            ></span>
                            <span class="bw-pad-val">{Math.round(m.localGrain * 100)}% · {Math.round(m.localScatter * 100)}%</span>
                        </div>

                        <div
                            bind:this={m.wetPadEl}
                            class="bw-pad"
                            data-testid="brush-wet-pad"
                            style:width="{PAD_W}px"
                            style:height="{PAD_H}px"
                            role="application"
                            aria-label="Flow and wetness pad"
                            onpointerdown={(e) => m.onPadDown(e, 'wetpad')}
                            onpointermove={(e) => m.onPadMove(e, 'wetpad')}
                            onpointerup={() => m.onPadUp('wetpad')}
                            onpointercancel={() => m.onPadUp('wetpad')}
                        >
                            <span class="bw-pad-lbl">Wet / Flow</span>
                            <span
                                class="bw-pad-dot"
                                style:left="{((m.localFlow - 0.05) / 0.95) * 100}%"
                                style:top="{(1 - m.localWetness) * 100}%"
                            ></span>
                            <span class="bw-pad-val">{Math.round(m.localWetness * 100)}% · {Math.round(m.localFlow * 100)}%</span>
                        </div>
                    </div>
                </div>
            </div>

            <!-- Panel C: Live Test-Stroke Scratchpad Canvas -->
            <div class="bw-panel bw-scratch-panel">
                <div class="bw-panel-head">
                    <span>Test-Stroke Scratchpad</span>
                    <div class="bw-scratch-tools">
                        <div class="bw-swatches" role="group" aria-label="Scratchpad ink color">
                            {#each WORKBENCH_SWATCHES as sw, i (sw.name)}
                                <button
                                    type="button"
                                    class="bw-swatch"
                                    class:active={m.swatchIdx === i}
                                    style:background={sw.hex}
                                    title={sw.name}
                                    aria-label={sw.name}
                                    onclick={() => m.pickSwatch(i)}
                                ></button>
                            {/each}
                        </div>
                        <button
                            type="button"
                            class="bw-mini"
                            data-testid="scratchpad-sample"
                            onclick={() => m.drawSampleStroke()}
                        >Sample</button>
                        <button
                            type="button"
                            class="bw-mini"
                            data-testid="scratchpad-clear"
                            onclick={() => m.clearScratchpad()}
                        >Clear</button>
                    </div>
                </div>
                <canvas
                    bind:this={m.scratchCanvas}
                    class="bw-scratch-cv"
                    data-testid="brush-scratchpad"
                    width={SCRATCH_W}
                    height={SCRATCH_H}
                    onpointerdown={(e) => m.onScratchDown(e)}
                    onpointermove={(e) => m.onScratchMove(e)}
                    onpointerup={() => m.onScratchUp()}
                    onpointercancel={() => m.onScratchUp()}
                ></canvas>
            </div>
        </div>
    </section>
{/if}

<style>
    .bw-root {
        background: #ffffff;
        border: 1px solid #e4e6ec;
        border-radius: 14px;
        padding: 14px 16px;
        margin: 10px 0 14px;
        box-shadow: 0 6px 22px rgba(15, 23, 42, 0.06);
        color: #1c1e24;
        font-family: -apple-system, BlinkMacSystemFont, 'Inter', sans-serif;
        max-width: 920px;
    }

    .bw-head {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 10px;
        flex-wrap: wrap;
        padding-bottom: 10px;
        border-bottom: 1px solid #eef0f4;
        margin-bottom: 12px;
    }

    .bw-title-group {
        display: flex;
        align-items: center;
        gap: 8px;
        flex-wrap: wrap;
    }

    .bw-badge {
        font-size: 10.5px;
        font-weight: 600;
        text-transform: uppercase;
        letter-spacing: 0.04em;
        padding: 2px 7px;
        border-radius: 999px;
        background: #f5f6fa;
        color: #4b5263;
        border: 1px solid #e4e6ec;
    }

    .bw-badge.custom {
        background: rgba(159, 15, 128, 0.09);
        color: #9f0f80;
        border-color: rgba(159, 15, 128, 0.28);
    }

    .bw-name {
        margin: 0;
        font-size: 15px;
        font-weight: 650;
        color: #16181d;
    }

    .bw-inherit {
        font-size: 11.5px;
        color: #6b7280;
    }

    .bw-status {
        font-size: 11px;
        font-weight: 550;
        padding: 2px 8px;
        border-radius: 999px;
    }

    .bw-status-ok {
        background: #ecfdf5;
        color: #0f766e;
    }

    .bw-status-err {
        background: #fef2f2;
        color: #b91c1c;
    }

    .bw-actions {
        display: flex;
        align-items: center;
        gap: 6px;
    }

    .bw-btn {
        height: 28px;
        padding: 0 11px;
        border-radius: 8px;
        border: 1px solid #dcdfe8;
        background: #ffffff;
        color: #1f2430;
        font-size: 12px;
        font-weight: 550;
        cursor: pointer;
        transition: border-color 120ms ease, background 120ms ease;
    }

    .bw-btn:hover {
        border-color: #9f0f80;
        background: #faf6fa;
    }

    .bw-btn-primary {
        background: #9f0f80;
        border-color: #9f0f80;
        color: #ffffff;
    }

    .bw-btn-primary:hover {
        background: #860c6b;
        border-color: #860c6b;
    }

    .bw-diag {
        margin-bottom: 12px;
        padding: 8px 11px;
        border-radius: 9px;
        background: #fef2f2;
        border: 1px solid #fecaca;
        color: #991b1b;
        font-size: 12px;
        display: flex;
        flex-wrap: wrap;
        gap: 6px;
        align-items: baseline;
    }

    .bw-diag-note {
        color: #7f1d1d;
        opacity: 0.85;
        font-size: 11px;
    }

    .bw-grid {
        display: grid;
        grid-template-columns: auto auto minmax(260px, 1fr);
        gap: 12px;
        align-items: start;
    }

    @media (max-width: 820px) {
        .bw-grid {
            grid-template-columns: 1fr;
        }
    }

    .bw-panel {
        background: #ffffff;
        border: 1px solid #eaecf2;
        border-radius: 10px;
        padding: 9px 10px;
        display: flex;
        flex-direction: column;
        gap: 6px;
    }

    .bw-panel-head {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 8px;
        font-size: 11.5px;
        font-weight: 600;
        color: #374151;
    }

    .bw-meta {
        font-weight: 450;
        color: #6b7280;
        font-variant-numeric: tabular-nums;
        font-size: 11px;
    }

    .bw-dab-stage {
        position: relative;
        border-radius: 8px;
        overflow: hidden;
        border: 1px solid #e4e6ec;
        background: #ffffff;
        user-select: none;
        touch-action: none;
    }

    .bw-dab-cv,
    .bw-dab-overlay {
        position: absolute;
        inset: 0;
        display: block;
    }

    .bw-handle {
        fill: #ffffff;
        stroke: #9f0f80;
        stroke-width: 2.2;
        cursor: grab;
    }

    .bw-handle:active {
        cursor: grabbing;
        fill: #9f0f80;
    }

    .bw-handle-aspect {
        stroke: #1c1e24;
    }

    .bw-hint {
        font-size: 10.5px;
        color: #6b7280;
        text-align: center;
    }

    .bw-curve-row {
        display: flex;
        align-items: stretch;
        gap: 8px;
    }

    .bw-curve-svg {
        display: block;
        touch-action: none;
        user-select: none;
    }

    .bw-pads {
        display: flex;
        flex-direction: column;
        justify-content: space-between;
        gap: 8px;
    }

    .bw-pad {
        position: relative;
        border-radius: 8px;
        border: 1px solid #e4e6ec;
        background: linear-gradient(135deg, #ffffff 0%, #f9f6fa 100%);
        cursor: crosshair;
        touch-action: none;
        user-select: none;
        overflow: hidden;
    }

    .bw-pad-lbl {
        position: absolute;
        top: 4px;
        left: 6px;
        font-size: 9.5px;
        font-weight: 600;
        color: #6b7280;
        pointer-events: none;
    }

    .bw-pad-val {
        position: absolute;
        bottom: 3px;
        right: 5px;
        font-size: 9.5px;
        color: #4b5563;
        font-variant-numeric: tabular-nums;
        pointer-events: none;
    }

    .bw-pad-dot {
        position: absolute;
        width: 10px;
        height: 10px;
        border-radius: 50%;
        background: #9f0f80;
        border: 2px solid #ffffff;
        box-shadow: 0 1px 4px rgba(159, 15, 128, 0.35);
        transform: translate(-50%, -50%);
        pointer-events: none;
    }

    .bw-scratch-tools {
        display: flex;
        align-items: center;
        gap: 6px;
    }

    .bw-swatches {
        display: flex;
        align-items: center;
        gap: 4px;
    }

    .bw-swatch {
        width: 15px;
        height: 15px;
        border-radius: 50%;
        border: 1.5px solid rgba(0, 0, 0, 0.14);
        cursor: pointer;
        padding: 0;
    }

    .bw-swatch.active {
        box-shadow: 0 0 0 2px #ffffff, 0 0 0 3.5px #9f0f80;
    }

    .bw-mini {
        height: 22px;
        padding: 0 7px;
        border-radius: 6px;
        border: 1px solid #dcdfe8;
        background: #ffffff;
        color: #374151;
        font-size: 11px;
        font-weight: 500;
        cursor: pointer;
    }

    .bw-mini:hover {
        border-color: #9f0f80;
        color: #9f0f80;
    }

    .bw-scratch-cv {
        display: block;
        width: 100%;
        height: 164px;
        border-radius: 8px;
        border: 1px solid #e4e6ec;
        background: #ffffff;
        cursor: crosshair;
        touch-action: none;
    }
</style>
