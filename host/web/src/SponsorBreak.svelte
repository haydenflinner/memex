<script lang="ts">
    import { net } from './app/state/net.svelte';
    import { portalPaint } from './app/portal';
    import { SponsorBreakModel } from './ui/sponsorbreak.gen.svelte';

    const m = new SponsorBreakModel();
    $effect(() => m.timerEffect());
    $effect(() => m.posterEffect());
</script>

{#if net.sponsorBreak && m.spec && m.visible}
    {@const b = net.sponsorBreak}
    {@const spec = m.spec}
    <div class="spb-back">
        <div class="spb-card">
            <div class="spb-head">— a word from our sponsors —</div>
            <div class="spb-name">{spec.name}</div>
            {#if spec.tag}<div class="spb-tag">{spec.tag}</div>{/if}
            {#if m.pageBmp}
                <button class="spb-page" title="open '{spec.page}'" onclick={() => m.openPage(b.ref)}>
                    <canvas use:portalPaint={m.pageBmp}></canvas>
                </button>
            {/if}
            {#if spec.url}<a class="spb-url" href={spec.url} target="_blank" rel="noreferrer">{spec.url}</a>{/if}
            <div class="spb-track"><div class="spb-bar" style:width={`${Math.min(100, (m.left / (b.total || 1)) * 100)}%`}></div></div>
            <div class="spb-foot">
                <span class="spb-left">{Math.ceil(m.left / 1000)}s{#if b.slot} · @{b.slot}{/if}</span>
                {#if spec.who}<span class="spb-who">via {spec.who.slice(0, 10)}…</span>{/if}
                <span class="spb-grow"></span>
                <button class="spb-ctl" title="skip this break" onclick={() => m.skip()}>skip ▸</button>
                <button class="spb-ctl" title="mute this sponsor (your filter)" onclick={() => m.mute()}>mute</button>
                <button class="spb-ctl" title="hide all sponsors (your filter)" onclick={() => m.adsOff()}>ads off</button>
            </div>
        </div>
    </div>
{/if}

<style>
    .spb-back {
        position: fixed;
        inset: 0;
        z-index: 60;
        display: flex;
        align-items: center;
        justify-content: center;
        background: rgba(20, 18, 10, 0.55);
        pointer-events: auto;
    }
    .spb-card {
        width: min(420px, 80vw);
        border: 1px solid #b9a96e;
        border-radius: 8px;
        background: #fdf8e7;
        padding: 16px 20px 10px;
        box-shadow: 0 8px 40px rgba(0, 0, 0, 0.4);
        font-family: inherit;
    }
    .spb-head {
        font-size: 12px;
        letter-spacing: 0.1em;
        color: #8a7742;
        text-align: center;
        margin-bottom: 8px;
    }
    .spb-name {
        font-size: 26px;
        font-weight: 700;
        text-align: center;
        color: #3a3220;
    }
    .spb-tag {
        font-size: 15px;
        font-style: italic;
        text-align: center;
        color: #5c5240;
        margin-top: 4px;
    }
    .spb-page {
        display: block;
        border: none;
        background: none;
        padding: 0;
        margin: 8px auto 0;
        cursor: pointer;
    }
    .spb-page canvas {
        display: block;
        max-width: 100%;
        max-height: 240px;
        border-radius: 6px;
    }
    .spb-url {
        font-size: 12px;
        color: #8a7742;
        text-align: center;
        display: block;
        margin-top: 6px;
    }
    .spb-track {
        height: 3px;
        background: #e8dfc0;
        border-radius: 2px;
        margin-top: 14px;
        overflow: hidden;
    }
    .spb-bar {
        height: 100%;
        background: #b9a96e;
        transition: width 0.1s linear;
    }
    .spb-foot {
        display: flex;
        gap: 10px;
        align-items: baseline;
        margin-top: 8px;
        font-size: 11px;
        color: #9b8c60;
    }
    .spb-left {
        font-variant-numeric: tabular-nums;
    }
    .spb-grow {
        flex: 1;
    }
    .spb-ctl {
        border: none;
        background: none;
        color: #9b8c60;
        font-size: 11px;
        cursor: pointer;
        text-decoration: underline;
        padding: 0;
    }
    .spb-ctl:hover {
        color: #5c5240;
    }
</style>
