<script lang="ts">
    // The `model` and `cad` kinds' registered host faces (ICardFace@1
    // `structured`) — the turntable chrome the two App.svelte branches
    // drew. `model` shows a 3D file (fetch, held-host consent gate, a
    // MapAnything scan, or a generated mesh); `cad` shows a `use cad`
    // part with STEP/STL export buttons. Both keep the `modelMount`
    // orbit control.
    import type { PageCard } from './page';
    import UiIcon from './UiIcon.svelte';
    import { crd } from './app/state/crd.svelte';
    import { modelName, modelPayload, modelCardUrl, modelGen, cadName, cadFile } from './cardpayload';
    import { scanNames, scanUrl, geoLine } from './scankit';
    import { modelHeldHost, loadHeldModel } from './app/remotemedia';
    import { scanPending, kickScan, rescanScan } from './app/gen.svelte';
    import { modelMount, cadDownload } from './app/models';

    let { card }: { card: PageCard } = $props();
</script>

{#if card.kind === 'cad'}
    <!-- A `use cad` part: `cad-gen <expr>` names a Mimas expr
         evaluating to a `Cad` shape; the turntable mounts its
         `.mesh()`, `step` downloads `.step()`'s AP214 export. -->
    <div
        class="modelframe"
        title={`cad '${cadName(card.text) || 'part'}' — drag to orbit`}
        use:modelMount={{ c: card, tick: crd.modelGenTick }}
    >
        {#if crd.modelGenScenes.get(card.id) === undefined}
            <span class="modelcap">generating…</span>
        {:else if crd.modelGenScenes.get(card.id) instanceof Error}
            <span class="modelcap">cad failed</span>
        {/if}
        <button
            class="cadstep"
            title="export STEP AP214"
            onpointerdown={(e) => e.stopPropagation()}
            onclick={(e) => {
                e.stopPropagation();
                void cadDownload(card, 'step');
            }}>step</button
        >
        <button
            class="cadstep cadstl"
            title="export ASCII STL"
            onpointerdown={(e) => e.stopPropagation()}
            onclick={(e) => {
                e.stopPropagation();
                void cadDownload(card, 'stl');
            }}>stl</button
        >
        <span class="modeltag">{cadName(card.text) ?? cadFile(card.text) ?? 'cad'}</span>
    </div>
{:else}
    <!-- A 3D file on the page: the mesh turns slowly on a soft
         contact shadow — an object sitting on the paper. Drag
         orbits, the wheel zooms. three.js + the format loader
         load lazily. -->
    <div
        class="modelframe"
        title={`model '${modelName(card.text) || 'model'}' — drag to orbit`}
        use:modelMount={{ c: card, tick: crd.modelGenTick }}
    >
        {#if !modelPayload(card.text)}
            {#if modelHeldHost(card.text)}
                <!-- remote mesh waits for a click — same consent
                     gate as images -->
                <button
                    class="imgheld"
                    title="this model loads from another site — loading it tells that site you're viewing"
                    onpointerdown={(e) => e.stopPropagation()}
                    onclick={(e) => {
                        e.stopPropagation();
                        loadHeldModel(card);
                    }}>◆ load model from {modelHeldHost(card.text)}</button
                >
            {:else if scanNames(card.text) !== null}
                <!-- A photo set waiting to scan — the kick already
                     fired on view for own pages; this is the
                     retry/manual path and the visitor's consent
                     gate. -->
                <button
                    class="imgheld gencap"
                    title={`scan: ${(scanNames(card.text) ?? []).join(' ') || 'every image card'} — runs on a MapAnything companion${scanUrl(card.text) ? ` at ${scanUrl(card.text)}` : ''}`}
                    onpointerdown={(e) => e.stopPropagation()}
                    onclick={(e) => {
                        e.stopPropagation();
                        kickScan(card, true);
                    }}>{scanPending.has(card.id) ? crd.scanPhase.get(card.id) || '…' : '◈'} {modelName(card.text) || 'scan'}</button
                >
            {:else}
                <span class="modelcap">
                    {modelCardUrl(card.text)
                        ? `fetching ${modelName(card.text) || 'model'}…`
                        : modelGen(card.text)
                          ? crd.modelGenScenes.get(card.id) instanceof Error
                              ? 'gen failed'
                              : 'generating…'
                          : 'model-name-here'}
                </span>
            {/if}
        {/if}
        {#if scanNames(card.text) !== null && modelPayload(card.text)}
            <button
                class="genregen scanregen"
                title={`↻ re-scan — ${(scanNames(card.text) ?? []).join(' ') || 'every image card'}`}
                onpointerdown={(e) => e.stopPropagation()}
                onclick={(e) => {
                    e.stopPropagation();
                    rescanScan(card);
                }}>{scanPending.has(card.id) ? '…' : '↻'}</button
            >
        {/if}
        {#if geoLine(card.text) && modelPayload(card.text)}
            <!-- It stands in the world at its geo (spot.world.prop)
                 — take me there. -->
            <button
                class="propgeo"
                title="this model stands in the world at its geo — take me there"
                onpointerdown={(e) => e.stopPropagation()}
                onclick={(e) => {
                    e.stopPropagation();
                    const g = geoLine(card.text);
                    if (g) location.hash = `#/@${g.lat},${g.lon}`;
                }}><UiIcon name="globe" /></button
            >
        {/if}
        <span class="modeltag">{modelName(card.text)}</span>
    </div>
{/if}
