<script lang="ts">
    // r[impl medium.shorts]
    import UiIcon from './UiIcon.svelte';
    import { ShortsFeedModel, type ShortsFeedProps } from './ui/shortsfeed.gen.svelte';

    let props: ShortsFeedProps = $props();
    const m = new ShortsFeedModel(() => props);
    $effect(() => m.feedEffect());
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div class="shorts" role="region" aria-label="{props.title || 'shorts'}: video feed" tabindex="0" onkeydown={(e) => m.onkey(e)}>
    <div class="feed" bind:this={m.feed} tabindex="-1">
        {#each props.items as item, i (item.id)}
            {@const url = props.urlOf(item)}
            <section class="item" data-i={i}>
                <div class="frame" class:wide={(m.aspect[i] ?? 0) > 1} style:--ar={m.aspect[i] ?? 9 / 16}>
                    {#if url}
                        <!-- svelte-ignore a11y_media_has_caption (captions are burned into these clips) -->
                        <video
                            bind:this={m.videos[i]}
                            src={url}
                            playsinline
                            loop
                            preload={Math.abs(i - m.current) <= 1 ? 'auto' : 'metadata'}
                            onclick={() => m.toggle()}
                            oncanplay={(e) => m.onCanPlay(i, e.currentTarget)}
                            onloadedmetadata={(e) => m.onLoadedMetadata(i, e.currentTarget)}
                            ontimeupdate={(e) => m.onTimeUpdate(i, e.currentTarget)}
                        ></video>
                    {:else}
                        <div class="missing">this clip isn't on this server</div>
                    {/if}
                    <div class="info">
                        <div class="count">{i + 1} / {props.items.length}</div>
                        <div class="title">{item.title}</div>
                        {#if item.about}<div class="about">{item.about}</div>{/if}
                        {#if item.id.startsWith('ad:')}<div class="adtag">sponsored</div>{/if}
                    </div>
                    {#if m.paused && i === m.current}<div class="pausemark"><UiIcon name="pause" size={64} /></div>{/if}
                    <div class="bar"><div class="fill" style:width="{(m.progress[i] ?? 0) * 100}%"></div></div>
                </div>
            </section>
        {:else}
            <section class="item"><div class="missing">no clips on this page yet: add a video card</div></section>
        {/each}
    </div>
    <div class="rail">
        <button class="railbtn" title="close (Esc): the page's sheet" onclick={() => props.onclose()}>✕</button>
        <button class="railbtn" title="sound (m)" onclick={() => m.toggleSound()}><UiIcon name={m.muted ? 'speakerOff' : 'speaker'} size={20} /></button>
        <button class="railbtn" title="previous (↑)" disabled={m.current === 0} onclick={() => m.go(m.current - 1)}>↑</button>
        <button class="railbtn" title="next (↓)" disabled={m.current >= props.items.length - 1} onclick={() => m.go(m.current + 1)}>↓</button>
    </div>
</div>

<style>
    .shorts {
        position: fixed;
        inset: 0;
        z-index: 9000;
        background: #000;
        color: #fff;
        outline: none;
        font-family: Inter, system-ui, sans-serif;
    }
    .feed {
        height: 100dvh;
        overflow-y: auto;
        scroll-snap-type: y mandatory;
        overscroll-behavior: contain;
        outline: none;
        scrollbar-width: none;
    }
    .item {
        height: 100dvh;
        scroll-snap-align: start;
        scroll-snap-stop: always;
        display: grid;
        place-items: center;
    }
    .frame {
        position: relative;
        height: min(100dvh, calc((100vw - 96px) / var(--ar)));
        aspect-ratio: var(--ar);
        background: #111;
        overflow: hidden;
        border-radius: 12px;
    }
    video {
        width: 100%;
        height: 100%;
        object-fit: contain;
        display: block;
        cursor: pointer;
    }
    /* the title sits on a dark scrim in the bottom band, which the
       portrait renders keep clear of burned-in captions */
    .info {
        position: absolute;
        left: 0;
        right: 0;
        bottom: 0;
        padding: 40px 16px 20px;
        pointer-events: none;
        background: linear-gradient(transparent, rgba(0, 0, 0, 0.78) 45%);
        text-shadow: 0 1px 3px rgba(0, 0, 0, 0.6);
    }
    /* a landscape episode burns its captions into the bottom band, so its
       title sits at the top instead */
    .wide .info {
        top: 0;
        bottom: auto;
        padding: 16px 16px 40px;
        background: linear-gradient(rgba(0, 0, 0, 0.72) 50%, transparent);
    }
    .count {
        font-size: 13px;
        opacity: 0.75;
    }
    .title {
        font-size: 20px;
        font-weight: 700;
        margin-top: 2px;
    }
    .about {
        font-size: 15px;
        opacity: 0.9;
        margin-top: 4px;
    }
    .adtag {
        display: inline-block;
        margin-top: 6px;
        font-size: 10px;
        letter-spacing: 0.08em;
        text-transform: uppercase;
        opacity: 0.6;
        border: 1px solid rgba(255, 255, 255, 0.4);
        border-radius: 4px;
        padding: 1px 6px;
    }
    .pausemark {
        position: absolute;
        inset: 0;
        display: grid;
        place-items: center;
        opacity: 0.7;
        pointer-events: none;
    }
    .bar {
        position: absolute;
        left: 0;
        right: 0;
        bottom: 0;
        height: 4px;
        background: rgba(255, 255, 255, 0.25);
    }
    .fill {
        height: 100%;
        background: #fff;
    }
    .missing {
        height: 100%;
        display: grid;
        place-items: center;
        padding: 24px;
        text-align: center;
        opacity: 0.7;
    }
    .rail {
        position: fixed;
        right: 16px;
        top: 50%;
        transform: translateY(-50%);
        display: flex;
        flex-direction: column;
        gap: 12px;
    }
    .railbtn {
        width: 48px;
        height: 48px;
        border-radius: 50%;
        border: none;
        background: rgba(255, 255, 255, 0.16);
        color: #fff;
        font-size: 20px;
        cursor: pointer;
    }
    .railbtn:disabled {
        opacity: 0.3;
        cursor: default;
    }
    .railbtn:focus-visible {
        outline: 2px solid #fff;
    }
</style>
