<script lang="ts">
    // r[impl geo.card]
    // r[impl geo.ink]
    // GeoMap — thin Svelte 5 view over `host/web/memex/ui/geomap.svelte.lina`.
    import { pen } from './app/state/pen.svelte';
    import { featureLabel, geomPath, geomPoints } from './geomap';
    import { GeoMapModel, type GeoMapProps } from './ui/geomap.gen.svelte';

    let props: GeoMapProps = $props();
    const m = new GeoMapModel(() => props);
    $effect(() => m.syncCamEffect());
    $effect(() => m.indexKeyEffect());
    const pt = (lon: number, lat: number) => m.pt(lon, lat);
</script>

<div
    bind:this={m.root}
    class="geomap"
    role="group"
    aria-label={`Geographic map ${m.spec.name}; geometry is editable in the ${m.spec.source} data card`}
    style:width={`${m.vw}px`}
    style:height={`${m.vh}px`}
    data-geomap={m.spec.name}
    onpointerdown={(e) => m.down(e)}
    onpointermove={(e) => m.move(e)}
    onpointerup={(e) => m.up(e)}
    onpointercancel={(e) => m.up(e)}
    onwheel={(e) => m.wheel(e)}
>
    <div class="ocean"></div>
    {#each m.tiles as t (t.key)}
        {#if t.src}
            <img class="tile geomap-tile" alt="" src={t.src} style:left={`${t.left}px`} style:top={`${t.top}px`} style:width={`${256 * 2 ** (m.cam.zoom - t.z)}px`} style:height={`${256 * 2 ** (m.cam.zoom - t.z)}px`} draggable="false" />
        {/if}
    {/each}
    {#each m.rasters as r (r.name)}
        {#if r.src}
            <img class="tile local-raster" alt={r.name} src={r.src} style:left={`${r.x}px`} style:top={`${r.y}px`} style:width={`${r.w}px`} style:height={`${r.h}px`} draggable="false" />
        {/if}
    {/each}
    <svg class="vectors" width={m.vw} height={m.vh}>
        {#each m.features as f (f.id)}
            {@const d = geomPath(f.geom, pt)}
            {#if d}
                <path
                    data-fid={f.id}
                    data-geo-feature={f.id}
                    class:sel={f.id === m.selected}
                    class="feature"
                    {d}
                    fill={f.id === m.selected ? 'rgba(240,156,45,.34)' : 'rgba(65,125,178,.24)'}
                    stroke={f.id === m.selected ? '#a34e00' : '#235d8d'}
                    stroke-width="1.7"
                />
            {/if}
            {#each geomPoints(f.geom, pt) as p}
                <circle data-fid={f.id} data-geo-feature={f.id} class="point" cx={p[0]} cy={p[1]} r="4" />
            {/each}
        {/each}
        {#each m.strokes as st (st.k)}
            <path
                class="geoink"
                data-geoink={st.k}
                d={m.strokePath(st.s)}
                stroke={st.s.color}
                stroke-width={st.s.size}
            />
        {/each}
        {#if m.live && m.live.length > 1}
            <path class="geoink live" d={m.livePath()} stroke={pen.inkCss} stroke-width={Math.max(1.5, pen.brushSize * 80)} />
        {/if}
    </svg>
    {#each m.notes as nt (nt.k)}
        {@const p = m.pt(nt.n.lon, nt.n.lat)}
        {#if p[0] > -20 && p[0] < m.vw + 20 && p[1] > -20 && p[1] < m.vh + 20}
            <div class="geonote" data-geonote={nt.k} style:left={`${p[0]}px`} style:top={`${p[1]}px`}>{nt.n.text}</div>
        {/if}
    {/each}
    {#if m.selectedFeature}
        {@const p = m.anchor(m.selectedFeature)}
        <div class="geopop" role="group" aria-label={`Details for ${featureLabel(m.selectedFeature)}`} data-geopop={m.selectedFeature.id} style:left={`${Math.max(8, Math.min(m.vw - 245, p[0] + 10))}px`} style:top={`${Math.max(8, Math.min(m.vh - 150, p[1] + 10))}px`} onpointerdown={(e) => e.stopPropagation()}>
            <b>{featureLabel(m.selectedFeature)}</b>
            {#each Object.entries(m.selectedFeature.props).filter(([k]) => !['id', 'name', 'owner'].includes(k)).slice(0, 5) as [k, v]}
                <div><span>{k}</span> {v}</div>
            {/each}
            <div class="noteline">
                <input bind:value={m.noteDraft} aria-label={`Note for ${featureLabel(m.selectedFeature)}`} placeholder="note on this parcel" onkeydown={(e) => e.stopPropagation()} />
                <button onclick={() => m.saveNote()}>save</button>
            </div>
        </div>
    {/if}
    {#if m.spec.search}
        <div class="search" role="group" aria-label={`Local places on ${m.spec.name}`} onpointerdown={(e) => e.stopPropagation()}>
            <input aria-label="Search local places" placeholder="Search local streets and places" bind:value={m.query} onkeydown={(e) => e.stopPropagation()} />
            {#each m.matches as f (f.id)}
                <button onclick={() => m.gotoPlace(f)} onkeydown={(e) => e.stopPropagation()}>{featureLabel(f)}</button>
            {/each}
            {#if m.query.trim() && !m.matches.length}<span>No local match. Coverage is partial.</span>{/if}
        </div>
    {/if}
    {#if m.spec.index}
        <div class="index-tools" role="group" aria-label="Geographic exploration index" onpointerdown={(e) => e.stopPropagation()}>
            <button disabled={m.indexing || m.clusterCount === null} onclick={() => void m.refreshIndex()}>Refresh exploration index</button>
            <span>{m.clusterCount === null ? 'Choose a valid cluster count' : m.currentIndexKey && m.cachedIndex?.key === m.currentIndexKey ? 'Current' : 'Stale / not built'} · {m.indexMessage}</span>
        </div>
    {/if}
    <div class="credit">{m.spec.credit || (m.spec.tiles ? '© OpenStreetMap contributors' : 'No network basemap')} · z {m.cam.zoom.toFixed(1)}</div>
    {#if !m.features.length}
        <div class="empty">geomap '{m.spec.name}' — no data card named '{m.spec.source || '?'}' with a geometry column</div>
    {:else if m.bbox}
        <div class="sr-only" data-feature-count={m.features.length}>{m.features.length} features</div>
    {/if}
</div>

<style>
    .geomap {
        position: relative;
        margin: 8px;
        overflow: hidden;
        border-radius: 10px;
        border: 1px solid rgba(42, 65, 82, 0.35);
        background: #d9e9e8;
        pointer-events: auto;
        touch-action: none;
        user-select: none;
        cursor: grab;
    }
    .geomap:active { cursor: grabbing; }
    .ocean {
        position: absolute; inset: 0;
        background:
            linear-gradient(rgba(57, 99, 116, .09) 1px, transparent 1px),
            linear-gradient(90deg, rgba(57, 99, 116, .09) 1px, transparent 1px),
            #d9e9e8;
        background-size: 48px 48px;
    }
    .tile { position: absolute; opacity: .78; pointer-events: none; }
    .local-raster { opacity: 1; }
    .search { position: absolute; top: 8px; left: 8px; width: min(320px, 85%); display: grid; background: white; color: #16314a; border-radius: 6px; padding: 6px; gap: 3px; }
    .search input, .search button { width: 100%; box-sizing: border-box; min-height: 32px; font: 14px system-ui; text-align: left; color: #16314a; background: white; border: 1px solid #acbac5; border-radius: 3px; padding: 5px; }
    .search span { font: 14px system-ui; }
    .index-tools { position: absolute; bottom: 30px; left: 8px; display: grid; max-width: 80%; gap: 3px; padding: 6px; background: white; color: #173d59; border-radius: 4px; font: 12px system-ui; }
    .index-tools button { min-height: 32px; color: #173d59; background: #edf3f5; border: 1px solid #91a8b6; border-radius: 3px; font: 14px system-ui; }
    .vectors { position: absolute; inset: 0; overflow: visible; }
    .feature { pointer-events: visiblePainted; }
    .point { fill: #a33c32; stroke: white; stroke-width: 1.4; pointer-events: visiblePainted; }
    .geoink { fill: none; stroke-linecap: round; stroke-linejoin: round; opacity: .9; pointer-events: none; }
    .geoink.live { opacity: .65; }
    .geonote {
        position: absolute; transform: translate(5px, -50%);
        max-width: 170px; padding: 3px 7px; border-radius: 6px;
        background: rgba(255, 248, 205, .93); border: 1px solid rgba(111, 83, 13, .35);
        color: #40330f; font: 12px/1.25 ui-serif, Georgia, serif;
        pointer-events: none; white-space: pre-wrap;
    }
    .geopop {
        position: absolute; width: 235px; padding: 9px 10px;
        border-radius: 8px; background: rgba(255,255,250,.96);
        border: 1px solid rgba(50,60,70,.35); box-shadow: 0 4px 16px rgba(0,0,0,.18);
        font: 12px/1.35 ui-sans-serif, system-ui, sans-serif;
    }
    .geopop b { display: block; margin-bottom: 4px; }
    .geopop span { opacity: .62; }
    .noteline { display: flex; gap: 5px; margin-top: 7px; }
    .noteline input { min-width: 0; flex: 1; border: 1px solid #999; border-radius: 4px; padding: 3px 5px; font: inherit; }
    .noteline button { border: 1px solid #667; border-radius: 4px; background: #eef4f8; padding: 3px 7px; font: inherit; }
    .credit {
        position: absolute; right: 5px; bottom: 4px; padding: 2px 5px;
        border-radius: 4px; color: #26343d; background: rgba(255,255,255,.68);
        font: 10px/1.2 ui-sans-serif, system-ui, sans-serif; pointer-events: none;
    }
    .empty {
        position: absolute; left: 14px; top: 14px; max-width: 70%;
        background: rgba(255,255,255,.85); padding: 7px 9px; border-radius: 6px;
        color: #773; font: 13px ui-sans-serif, system-ui, sans-serif;
    }
    .sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); }
</style>
