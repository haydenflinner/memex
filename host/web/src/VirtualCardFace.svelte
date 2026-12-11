<script lang="ts">
    import { onMount } from 'svelte';
    import {
        VCF_BLUE,
        VCF_CELL,
        VCF_FAINT,
        VCF_H,
        VCF_INK,
        VCF_MS,
        VCF_MX,
        VCF_MY1,
        VCF_MY2,
        VCF_QUIET,
        VCF_W,
        vcfPt,
        VirtualCardFaceModel,
        type VirtualCardFaceProps,
    } from './ui/virtualcardface.gen.svelte';

    const notoSansUrl = `${import.meta.env.BASE_URL}fonts/noto/NotoSans-VF.ttf`;

    let props: VirtualCardFaceProps = $props();
    const m = new VirtualCardFaceModel(() => props, notoSansUrl);
    onMount(() => {
        void m.mount();
    });
</script>

<svg
    data-virtual-card-svg
    data-rank={props.rank}
    data-face={props.face}
    data-top-id={m.topId}
    data-bottom-id={m.bottomId}
    data-font-ready={m.fontReady}
    data-flora-count={m.floraShapes.length}
    class:turned={props.turned ?? false}
    viewBox={props.turned ? `0 0 ${VCF_H} ${VCF_W}` : `0 0 ${VCF_W} ${VCF_H}`}
    xmlns="http://www.w3.org/2000/svg"
    role="img"
    aria-label={`${props.word} ${props.face} printed card`}
>
    <g transform={props.turned ? `translate(0 ${VCF_W}) rotate(-90)` : undefined}>
        <rect x="0" y="0" width={VCF_W} height={VCF_H} fill="#fffefa" stroke={VCF_BLUE} stroke-width={vcfPt(1.7)} />

        <!-- top fiducial: quiet zone, black border, exact payload cells -->
        <rect x={VCF_MX - VCF_QUIET} y={VCF_MY1 - VCF_QUIET} width={VCF_MS + 2 * VCF_QUIET} height={VCF_MS + 2 * VCF_QUIET} fill="white" />
        <rect x={VCF_MX} y={VCF_MY1} width={VCF_MS} height={VCF_MS} fill="black" data-marker-id={m.topId} />
        {#each m.topCells as c}
            <rect x={VCF_MX + c.x * VCF_CELL} y={VCF_MY1 + c.y * VCF_CELL} width={VCF_CELL + 0.01} height={VCF_CELL + 0.01} fill="white" />
        {/each}

        <!-- bottom copy: same face and rank, role bit set -->
        <rect x={VCF_MX - VCF_QUIET} y={VCF_MY2 - VCF_QUIET} width={VCF_MS + 2 * VCF_QUIET} height={VCF_MS + 2 * VCF_QUIET} fill="white" />
        <rect x={VCF_MX} y={VCF_MY2} width={VCF_MS} height={VCF_MS} fill="black" data-marker-id={m.bottomId} />
        {#each m.bottomCells as c}
            <rect x={VCF_MX + c.x * VCF_CELL} y={VCF_MY2 + c.y * VCF_CELL} width={VCF_CELL + 0.01} height={VCF_CELL + 0.01} fill="white" />
        {/each}

        {#if props.face === 'front'}
            <text
                x={VCF_W / 2}
                y={VCF_H / 2 - 20}
                font-family="Noto Sans, Arial, sans-serif"
                font-size={m.frontSize()}
                font-weight="700"
                fill={VCF_INK}
                text-anchor="middle"
                dominant-baseline="central"
            >{props.word}</text>
            <ellipse cx={47.5} cy={148.5} rx={5.5} ry={5.5} fill="white" stroke={VCF_INK} stroke-width={vcfPt(1.25)} />
            <line x1={54} y1={148.5} x2={302} y2={148.5} stroke={VCF_INK} stroke-width={vcfPt(1.45)} stroke-linecap="round" />
            <path d={`M 302 148.5 l ${-12 * Math.SQRT1_2} ${-12 * Math.SQRT1_2} M 302 148.5 l ${-12 * Math.SQRT1_2} ${12 * Math.SQRT1_2}`} stroke={VCF_INK} stroke-width={vcfPt(1.45)} stroke-linecap="round" fill="none" />
            {#each m.floraShapes as shape}
                {#if shape.kind === 'F'}
                    <polygon points={m.pointString(shape.points)} fill={shape.color} />
                {:else if shape.kind === 'C'}
                    <polygon points={m.pointString(shape.points)} fill="none" stroke={shape.color} stroke-width={vcfPt(0.42)} />
                {:else}
                    <path d={m.pathString(shape.points)} fill="none" stroke={shape.color} stroke-width={vcfPt(0.42)} />
                {/if}
            {/each}
            {#each m.beads as bead}
                <circle cx={bead.x} cy={bead.y} r="2.6" fill={bead.color} stroke="white" stroke-width={vcfPt(0.35)} data-letter={bead.ch} />
            {/each}
            <text x="12" y={VCF_H - 7} font-family="Noto Sans, Arial, sans-serif" font-size={vcfPt(5.5)} fill={VCF_FAINT}>nina sight words · {props.label} · front {props.rank}</text>
        {:else}
            <text x={VCF_W / 2 - 12} y={VCF_H / 2 - 25} font-family="Noto Sans, Arial, sans-serif" font-size={vcfPt(11)} fill={VCF_FAINT} text-anchor="middle" dominant-baseline="central">answer side</text>
            <text x={VCF_W / 2 - 12} y={VCF_H / 2 + 10} font-family="Noto Sans, Arial, sans-serif" font-size={m.backSize()} font-weight="700" fill={VCF_INK} text-anchor="middle" dominant-baseline="central">{props.word}</text>
            <text x="12" y={VCF_H - 7} font-family="Noto Sans, Arial, sans-serif" font-size={vcfPt(5.5)} fill={VCF_FAINT}>flip sounds the letters · back {props.rank}</text>
        {/if}
    </g>
</svg>

<style>
    svg {
        display: block;
        width: 100%;
        height: 100%;
        background: white;
        box-shadow: 0 0 0 1px rgba(255, 255, 255, 0.2), 0 14px 42px rgba(0, 0, 0, 0.55);
    }
</style>
