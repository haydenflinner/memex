<script lang="ts">
    import { portalPaint } from './app/portal';
    import { livePortalCanvas } from './app/portals';
    import { SponsorCardModel, type SponsorCardProps } from './ui/sponsorcard.gen.svelte';

    let props: SponsorCardProps = $props();
    const m = new SponsorCardModel(() => props);
    $effect(() => m.posterEffect());
    $effect(() => m.liveResetEffect());
</script>

{#if !m.spec}
    <!-- No creative anywhere: an open slot. The market knows it exists. -->
    <div class="sp-open">▢ ad space · {m.doc.slot ? `@${m.doc.slot}` : 'unslotted'} · list on #market</div>
{:else if m.hidden}
    <!-- your filter, not a deletion -->
    <button class="sp-chip" title="your filter hid this — undo" onclick={() => m.unhide()}>
        ▢ ad{#if m.spec.name} · {m.spec.name}{/if} — show
    </button>
{:else}
    {@const spec = m.spec}
    <div class="sp-card" title={m.why || undefined}>
        <div class="sp-head">— a word from our sponsors —</div>
        <div class="sp-name">{spec.name}</div>
        {#if spec.tag}<div class="sp-tag">{spec.tag}</div>{/if}
        {#if spec.page && m.live && m.adCard}
            <!-- playable in place: the page's own session, pointer fed -->
            <canvas class="sp-live" use:livePortalCanvas={m.adCard}></canvas>
        {:else if m.pageBmp}
            <button class="sp-page" title="play '{spec.page}' here — visit opens the page" onclick={() => (m.live = true)}>
                <canvas use:portalPaint={m.pageBmp}></canvas>
            </button>
        {:else if spec.art}<div class="sp-art">art: {spec.art}</div>{/if}
        {#if spec.url}<a class="sp-url" href={spec.url} target="_blank" rel="noreferrer">{spec.url}</a>{/if}
        <div class="sp-foot">
            {#if spec.who}<span class="sp-who">via {spec.who.slice(0, 10)}…</span>{/if}
            {#if m.doc.to}<span class="sp-to">for {m.doc.to}</span>{/if}
            {#if m.doc.slot}<span class="sp-slot">@{m.doc.slot}</span>{/if}
            <span class="sp-grow"></span>
            {#if m.resolved.ref}
                <button class="sp-ctl" title="sign 'I saw this' — the count the market keeps" onclick={() => m.sawIt()}>{m.acked ? 'seen ✓' : 'saw it'}</button>
            {/if}
            {#if spec.page}
                <button class="sp-ctl" title="open '{spec.page}' — the real page" onclick={() => m.visit()}>visit ↗</button>
            {/if}
            <button class="sp-ctl" title="mute this sponsor (your filter)" onclick={() => m.mute()}>mute</button>
            <button class="sp-ctl" title="hide all sponsors (your filter)" onclick={() => m.adsOff()}>ads off</button>
        </div>
    </div>
{/if}

<style>
    .sp-card {
        border: 1px dashed #b9a96e;
        border-radius: 6px;
        background: #fdf8e7;
        padding: 8px 12px;
        font-family: inherit;
    }
    .sp-head {
        font-size: 11px;
        letter-spacing: 0.08em;
        color: #8a7742;
        text-align: center;
        margin-bottom: 4px;
    }
    .sp-name {
        font-size: 18px;
        font-weight: 700;
        text-align: center;
    }
    .sp-tag {
        font-size: 13px;
        font-style: italic;
        text-align: center;
        color: #5c5240;
    }
    .sp-page {
        display: block;
        border: none;
        background: none;
        padding: 0;
        margin: 4px auto 0;
        cursor: pointer;
    }
    .sp-page canvas {
        display: block;
        max-width: 100%;
        max-height: 160px;
        border-radius: 4px;
    }
    .sp-live {
        display: block;
        width: 100%;
        height: 180px;
        margin-top: 4px;
        border-radius: 4px;
        cursor: pointer;
        touch-action: none;
    }
    .sp-art,
    .sp-url {
        font-size: 11px;
        color: #8a7742;
        text-align: center;
        display: block;
        margin-top: 2px;
    }
    .sp-foot {
        display: flex;
        gap: 8px;
        align-items: baseline;
        margin-top: 6px;
        font-size: 10px;
        color: #9b8c60;
    }
    .sp-grow {
        flex: 1;
    }
    .sp-ctl {
        border: none;
        background: none;
        color: #9b8c60;
        font-size: 10px;
        cursor: pointer;
        text-decoration: underline;
        padding: 0;
    }
    .sp-ctl:hover {
        color: #5c5240;
    }
    .sp-chip {
        border: 1px dashed #ccc;
        border-radius: 4px;
        background: none;
        color: #999;
        font-size: 11px;
        padding: 2px 8px;
        cursor: pointer;
    }
    .sp-open {
        border: 1px dashed #ddd;
        border-radius: 4px;
        color: #bbb;
        font-size: 11px;
        padding: 6px 8px;
        text-align: center;
    }
</style>
