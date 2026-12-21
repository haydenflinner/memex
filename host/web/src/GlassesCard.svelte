<script lang="ts">
    import { glasses } from './app/state/glasses.svelte';
    import {
        glassesCaptureStill,
        glassesMockPause,
        glassesMockResume,
        glassesMockStart,
        glassesMockStop,
        glassesRelayConnect,
        glassesSendDing,
    } from './app/glasses';
    import { GlassesCardModel, type GlassesCardProps } from './ui/glassescard.gen.svelte';

    let props: GlassesCardProps = $props();
    const m = new GlassesCardModel(() => props);
    $effect(() => m.frameEffect());
</script>

<div class="glassescard" data-glasses-card>
    <div class="ghead">
        <div class="gicon">◉</div>
        <div class="gtitlewrap">
            <div class="gtitle">
                {m.title}
                {#if !glasses.adapter || glasses.adapter === 'mock' || glasses.deviceId === 'memex-mock-glasses'}
                    <span class="gsim" data-glasses-sim-badge>Mock Glasses Simulator</span>
                {/if}
            </div>
            <div class="gsub" data-glasses-phase>{glasses.phase}{glasses.deviceId ? ` · ${glasses.deviceId}` : ''}</div>
        </div>
        {#if !glasses.mockRunning}
            <button class="gbtn primary" data-glasses-start title="Start synthetic mock glasses video and mic simulator" onpointerdown={(e) => m.stop(e)} onclick={glassesMockStart}>Start simulator</button>
        {:else if glasses.phase === 'started'}
            <button class="gbtn" data-glasses-pause title="Pause mock glasses simulator" onpointerdown={(e) => m.stop(e)} onclick={glassesMockPause}>Pause simulator</button>
        {:else if glasses.phase === 'paused'}
            <button class="gbtn primary" data-glasses-resume title="Resume mock glasses simulator" onpointerdown={(e) => m.stop(e)} onclick={glassesMockResume}>Resume simulator</button>
        {/if}
        {#if glasses.mockRunning}
            <button class="gbtn" data-glasses-stop title="Stop mock glasses simulator" onpointerdown={(e) => m.stop(e)} onclick={() => glassesMockStop()}>Stop simulator</button>
        {/if}
    </div>

    <div class="gbody">
        <div class="gpreviewwrap">
            <canvas bind:this={m.canvas} class="gpreview" data-glasses-preview width="180" height="320"></canvas>
            {#if !glasses.lastVideo}<div class="gnovideo">no frames yet</div>{/if}
        </div>
        <div class="gstats">
            <div><b>{glasses.videoFrames}</b> video frames <span class="faint">{glasses.lastVideo ? `${glasses.lastVideo.width}×${glasses.lastVideo.height} ${glasses.lastVideo.codec}` : ''}</span></div>
            <div><b>{glasses.audioFrames}</b> mic frames <span class="faint">16 kHz PCM s16le</span></div>
            <div class="meter" aria-label="microphone level"><span style:width="{m.pct}%"></span></div>
            <div><b>{glasses.meshTx}</b> mesh datagrams out · <b>{glasses.meshRx}</b> frames in</div>
            {#if glasses.lastVideoFrom}<div class="faint">latest frame from {glasses.lastVideoFrom}</div>{/if}
            {#if m.drawErr}<div class="bad">preview: {m.drawErr}</div>{/if}
            {#if glasses.lastError}<div class="bad" data-glasses-error>{glasses.lastError}</div>{/if}
        </div>
    </div>

    <div class="gactions">
        <button class="gbtn" data-glasses-relay onpointerdown={(e) => m.stop(e)} onclick={() => glassesRelayConnect()}>android relay</button>
        <button class="gbtn" data-glasses-ding onpointerdown={(e) => m.stop(e)} onclick={glassesSendDing}>ding back</button>
        <button class="gbtn" data-glasses-capture onpointerdown={(e) => m.stop(e)} onclick={() => void glassesCaptureStill()}>capture still</button>
        <span class="faint">{glasses.audioOuts} audio-out messages {glasses.outPlaying ? '· playing' : ''}</span>
    </div>

    <div class="gevents" data-glasses-events>
        {#each glasses.events.slice(-4).reverse() as ev}
            <div>{ev.type} · {new Date(ev.atMs).toLocaleTimeString()}</div>
        {/each}
    </div>
</div>

<style>
    .glassescard {
        pointer-events: auto;
        margin: 8px;
        padding: 12px;
        border: 1px solid color-mix(in srgb, currentColor 22%, transparent);
        border-radius: 14px;
        background: color-mix(in srgb, currentColor 4%, transparent);
        font-family: inherit;
    }
    .ghead { display: flex; align-items: center; gap: 10px; }
    .gicon {
        width: 36px; height: 36px; border-radius: 50%;
        display: grid; place-items: center;
        background: #273f68; color: white; font-size: 19px;
    }
    .gtitlewrap { flex: 1; min-width: 0; }
    .gtitle { font-weight: 680; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; display: flex; align-items: center; gap: 6px; }
    .gsim {
        display: inline-block;
        padding: 1px 7px;
        border-radius: 999px;
        font-size: 10.5px;
        font-weight: 600;
        background: color-mix(in srgb, #c98a12 18%, transparent);
        color: #8f5e05;
        border: 1px solid color-mix(in srgb, #c98a12 45%, transparent);
        flex: none;
    }
    .gsub { font-size: 12px; opacity: 0.68; font-family: ui-monospace, monospace; }
    .gbtn {
        border: 1px solid color-mix(in srgb, currentColor 30%, transparent);
        background: transparent; color: inherit; border-radius: 999px;
        padding: 6px 11px; cursor: pointer; white-space: nowrap;
    }
    .gbtn.primary { background: #315fa8; border-color: #315fa8; color: white; }
    .gbody { display: flex; gap: 14px; margin-top: 12px; align-items: stretch; }
    .gpreviewwrap {
        position: relative; width: 126px; min-width: 126px; aspect-ratio: 9 / 16;
        border-radius: 10px; overflow: hidden; background: #111820;
        border: 1px solid rgba(0, 0, 0, 0.24);
    }
    .gpreview { width: 100%; height: 100%; object-fit: cover; display: block; }
    .gnovideo {
        position: absolute; inset: 0; display: grid; place-items: center;
        color: rgba(255, 255, 255, 0.65); font-size: 12px; text-align: center; padding: 12px;
    }
    .gstats { flex: 1; display: flex; flex-direction: column; gap: 7px; font-size: 12.5px; min-width: 0; }
    .meter { height: 7px; border-radius: 999px; overflow: hidden; background: color-mix(in srgb, currentColor 13%, transparent); }
    .meter span { display: block; height: 100%; background: #4e9e68; transition: width 90ms linear; }
    .gactions { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; margin-top: 11px; }
    .gevents { margin-top: 9px; font-size: 11px; opacity: 0.66; font-family: ui-monospace, monospace; display: grid; gap: 2px; }
    .faint { opacity: 0.65; }
    .bad { color: #a33c32; }
</style>
