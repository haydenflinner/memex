<script lang="ts">
    // A comic lettering card. The shape is host geometry; the words are
    // the prose bake, with the same screen-reader twin and read-mode
    // selection layer as any prose card. While the card is edited the
    // balloon stays and `children` (the prose editor in the balloon's
    // comic skin) takes the bake's place. r[impl comic.lettering.editor]
    import type { Snippet } from 'svelte';
    import { typstBlocks } from './a11y';
    import { textLayer } from './app/textlayer';
    import { ComicCardModel, type ComicCardProps } from './ui/comiccard.gen.svelte';

    let props: ComicCardProps & { children?: Snippet } = $props();
    const m = new ComicCardModel(() => props);
</script>

{#snippet srText(src: string)}<div class="sronly comicsr">{#each typstBlocks(src) as b}{#if b.level}<div role="heading" aria-level={b.level}>{b.text}</div>{:else}<p>{b.text}</p>{/if}{/each}</div>{/snippet}

<svg class="comicshape comicshape-{m.spec.kind}" viewBox="0 0 {m.viewBoxW} {m.viewBoxH}" preserveAspectRatio={props.children ? 'none' : 'xMidYMid meet'} aria-hidden="true">
    {#if m.shape.tail}<path d={m.shape.tail} fill={m.spec.fill} stroke={m.spec.stroke} stroke-width="2.2" stroke-linejoin="round" />{/if}
    {#if m.spec.kind === 'thought'}
        {#each m.shape.extra as d}<path {d} fill={m.spec.fill} stroke={m.spec.stroke} stroke-width="2.2" />{/each}
    {/if}
    <path d={m.shape.body} fill={m.spec.fill} stroke={m.spec.stroke} stroke-width={m.strokeWidth} stroke-linejoin="round" />
</svg>
<div
    class="comicwords"
    style:padding={m.paddingStyle}
    style:min-height="{m.layout.cardH}px"
>
    <div class="comiccontent">
        {#if props.children}
            <div class="comicedit">{@render props.children()}</div>
        {:else if props.bmp}
            {@render srText(props.bmp.sr ?? props.card.text)}
            {#if props.bmp.svg}
                <div
                    class="proseimg comicbake"
                    aria-hidden="true"
                    style:width="{props.bmp.w}px"
                    style:height="{props.bmp.h}px"
                    use:textLayer={{ svg: props.bmp.svg ?? '', sr: props.bmp.sr ?? '', on: props.readMode }} // r[impl comic.lettering.text]
                >{@html props.bmp.svg}</div>
            {:else}
                <canvas class="proseimg comicbake" aria-hidden="true" width={props.bmp.px_w ?? 1} height={props.bmp.px_h ?? 1} style:width="{props.bmp.w}px" style:height="{props.bmp.h}px"></canvas>
            {/if}
        {:else}
            <div class="prosefail">
                {#if props.error}<pre class="proseerr">{props.error}</pre>{/if}
                <pre class="proseraw">{props.card.text}</pre>
            </div>
        {/if}
    </div>
</div>

<style>

    .comicshape {
        position: absolute;
        inset: 0;
        width: 100%;
        height: 100%;
        overflow: visible;
        pointer-events: none;
        z-index: 0;
    }
    .comicwords {
        position: relative;
        z-index: 1;
        box-sizing: border-box;
    }
    .comiccontent {
        position: relative;
    }
    .comicbake {
        margin: 0 auto;
    }
    /* The editor sits on the balloon's paper: no panel of its own. */
    .comicedit :global(.card-editor),
    .comicedit :global(.cm-editor) {
        background: transparent;
    }
    /* The app-level `.sronly` rule is scoped to App.svelte, so a child
       component needs its own visually-hidden twin. */
    .comicsr {
        position: absolute;
        width: 1px;
        height: 1px;
        padding: 0;
        margin: -1px;
        overflow: hidden;
        clip: rect(0 0 0 0);
        clip-path: inset(50%);
        white-space: nowrap;
        border: 0;
    }
</style>
