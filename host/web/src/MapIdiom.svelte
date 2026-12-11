<script lang="ts">
    // r[impl nav.map-idiom]
    // MapIdiom — thin Svelte 5 view over `host/web/memex/ui/mapidiom.svelte.lina`.
    import { onDestroy } from 'svelte';
    import { MapIdiomModel, shortMapName, type MapIdiomProps } from './ui/mapidiom.gen.svelte';

    let props: MapIdiomProps = $props();
    const m = new MapIdiomModel(() => props);
    onDestroy(() => m.destroy());
</script>

<svg
    bind:this={m.svg}
    class="graphmap mapidiom"
    viewBox={`${props.cam.x - 640 / props.cam.k} ${props.cam.y - 420 / props.cam.k} ${1280 / props.cam.k} ${840 / props.cam.k}`}
    role="application"
    aria-label="page map — hold still then drag toward a page, release to travel; hover and hold blooms inner pages"
    onwheel={(e) => m.wheel(e)}
    onpointerdown={(e) => m.down(e)}
    onpointermove={(e) => m.move(e)}
    onpointerup={(e) => m.up(e)}
    onpointercancel={(e) => m.cancel(e)}
    onpointerleave={() => m.leave()}
    ondblclick={() => props.fit()}
>
    {#each props.edges as e}
        <line
            class="gedge"
            class:lit={e.lit}
            x1={e.a.x + e.a.w / 2} y1={e.a.y + e.a.h / 2}
            x2={e.b.x + e.b.w / 2} y2={e.b.y + e.b.h / 2}
        />
    {/each}

    {#if m.bloom}
        <g class="bloomlines" pointer-events="none">
            {#each m.petals as p (p.id)}
                <line x1={m.bloom.anchor.x} y1={m.bloom.anchor.y} x2={p.cx} y2={p.cy} />
            {/each}
        </g>
    {/if}

    {#each props.nodes as n (n.id)}
        <g
            class="gnode"
            class:dim={n.match === false}
            class:cur={n.id === props.currentId}
            class:root={m.rootFlag(n.id)}
            class:waytarget={m.press?.target?.id === n.id}
            transform="translate({n.x},{n.y})"
            data-map-node={n.id}
            onkeydown={(e) => m.key(e, n.id)}
            role="button"
            tabindex="-1"
        >
            <title>{n.name} — hold and drag toward it, release to travel</title>
            <rect width={n.w} height={n.h} rx="12" />
            <text x="12" y={n.h / 2 + 5}>{n.name}<tspan class="gchip">{m.chipText(n.id)}</tspan></text>
        </g>
    {/each}

    {#if m.bloom}
        {#each m.petals as p (p.id)}
            {@const sc = 1 / props.cam.k}
            <g
                class="gbloompetal"
                class:member={p.kind === 'member'}
                class:waytarget={m.press?.target?.id === p.id}
                transform="translate({p.cx},{p.cy}) scale({sc})"
                data-map-node={p.id}
                role="button"
                tabindex="-1"
                onkeydown={(e) => m.key(e, p.id)}
            >
                <title>{p.name} — bloom {p.kind}, release a travel drag here to open it</title>
                <rect x={-p.w / 2} y={-p.h / 2} width={p.w} height={p.h} rx="15" />
                <text y="5">{shortMapName(p.name)}</text>
            </g>
        {/each}
    {/if}

    {#if m.press?.mode === 'travel'}
        {@const t = m.press.target}
        {@const sx = m.press.originCenter.x}
        {@const sy = m.press.originCenter.y}
        {@const prog = t ? Math.max(0.12, t.progress) : 0}
        {@const tx = t ? sx + (t.mapX - sx) * prog : m.press.map.x}
        {@const ty = t ? sy + (t.mapY - sy) * prog : m.press.map.y}
        <g class="travelink" pointer-events="none">
            <line class="maptrace" x1={sx} y1={sy} x2={m.press.map.x} y2={m.press.map.y} />
            {#if t}
                <line class="maproute" class:commit={t.commit} x1={sx} y1={sy} x2={t.mapX} y2={t.mapY} />
            {/if}
            <g class="traveler" transform="translate({tx},{ty}) scale({1 / props.cam.k})">
                <circle class="travelbody" r="10" />
                <circle class="traveleye" cx="-3.2" cy="-1.5" r="1.2" />
                <circle class="traveleye" cx="3.2" cy="-1.5" r="1.2" />
                <path class="travelsmile" d="M -3.8 2.4 Q 0 5 3.8 2.4" />
            </g>
        </g>
    {/if}
</svg>

<style>
    .mapidiom {
        flex: 1;
        min-height: 0;
        border: 1px solid var(--border);
        border-radius: 6px;
        background: var(--panel);
        cursor: grab;
        touch-action: none;
        user-select: none;
    }
    .mapidiom:active {
        cursor: grabbing;
    }
    .gedge {
        stroke: var(--border);
        stroke-width: 1;
        opacity: 0.45;
    }
    .gedge.lit {
        stroke: var(--accent);
        opacity: 0.7;
    }
    .gnode {
        cursor: pointer;
    }
    .gnode rect {
        fill: var(--panel2);
        stroke: var(--border);
        stroke-width: 1;
    }
    .gnode text {
        fill: var(--text);
        font-size: 15px;
        user-select: none;
        pointer-events: none;
    }
    .gnode.root rect {
        stroke: var(--accent);
        stroke-width: 1.6;
    }
    .gnode.cur rect {
        fill: color-mix(in srgb, var(--accent) 18%, var(--panel2));
        stroke: var(--accent);
    }
    .gnode.dim {
        opacity: 0.12;
    }
    .gchip {
        fill: var(--accent);
        font-size: 12px;
    }
    .gnode.waytarget rect,
    .gbloompetal.waytarget rect {
        stroke: var(--accent);
        stroke-width: 3;
        filter: drop-shadow(0 0 8px color-mix(in srgb, var(--accent) 45%, transparent));
    }
    .bloomlines line {
        stroke: color-mix(in srgb, var(--accent) 46%, transparent);
        stroke-width: 2;
        stroke-dasharray: 2 7;
        stroke-linecap: round;
    }
    .gbloompetal {
        cursor: pointer;
        transform-box: fill-box;
    }
    .gbloompetal rect {
        fill: color-mix(in srgb, var(--panel2) 78%, var(--accent));
        stroke: var(--accent);
        stroke-width: 1.4;
    }
    .gbloompetal.member rect {
        fill: color-mix(in srgb, var(--panel2) 86%, #e9a7c3);
        stroke: #d66f9d;
    }
    .gbloompetal text {
        fill: var(--text);
        font-size: 13px;
        text-anchor: middle;
        pointer-events: none;
    }
    .maptrace {
        stroke: color-mix(in srgb, var(--text) 35%, transparent);
        stroke-width: 2;
        stroke-dasharray: 3 8;
        stroke-linecap: round;
    }
    .maproute {
        stroke: color-mix(in srgb, var(--accent) 65%, transparent);
        stroke-width: 4;
        stroke-linecap: round;
        stroke-dasharray: 8 7;
        opacity: 0.8;
    }
    .maproute.commit {
        stroke: var(--accent);
        opacity: 1;
    }
    .travelbody {
        fill: #ffd36d;
        stroke: #7a4c00;
        stroke-width: 1.5;
    }
    .traveleye {
        fill: #382800;
    }
    .travelsmile {
        fill: none;
        stroke: #382800;
        stroke-width: 1.4;
        stroke-linecap: round;
    }
</style>
