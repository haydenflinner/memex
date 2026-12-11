<script lang="ts">
    // LiveCardsCard — thin Svelte 5 view over `host/web/memex/ui/livecardscard.svelte.lina`.
    import { onMount } from 'svelte';
    import VirtualCardOverlay from './VirtualCardOverlay.svelte';
    import { LIVECARD_LISTS, LiveCardsCardModel, type LiveCardsCardProps } from './ui/livecardscard.gen.svelte';

    let props: LiveCardsCardProps = $props();
    const m = new LiveCardsCardModel(() => props);
    $effect(() => m.syncListEffect());
    onMount(() => m.mount());
</script>

<div
    class="livecards"
    data-livecards-card={props.card.id}
    data-livecards-state={m.camState}
    data-livecards-error={m.error}
    data-livecards-detect-ms={m.detectMs}
    data-livecards-roundtrip-ms={m.roundtripMs}
    data-livecards-frames={m.frameCount}
    data-livecards-markers={m.markerCount}
    data-livecards-seen={m.seenCount}
    data-livecards-events={m.events.length}
    data-livecards-last-word={m.lastWord}
    data-livecards-last-latency={m.lastLatency}
    data-livecards-last-audible-latency={m.lastAudibleLatency}
    data-livecards-sound={m.lastSound}
>
    <div class="lchead">
        <div>
            <b>live printed cards</b>
            <span>fiducials on the machine spine · {m.camState}</span>
        </div>
        <button data-livecards-start disabled={!!m.stream} onclick={() => void m.startCamera()}>{m.stream ? 'camera live' : 'start camera'}</button>
        <button data-livecards-stop disabled={!m.stream} onclick={() => m.stopCamera()}>stop</button>
        <button data-livecards-hide onclick={() => (m.feedHidden = !m.feedHidden)}>{m.feedHidden ? 'show feed' : 'hide feed'}</button>
        <button data-livecards-sound-toggle onclick={() => (m.soundOn = !m.soundOn)}>{m.soundOn ? 'sound on' : 'sound off'}</button>
        <button data-livecards-test-sound onclick={() => m.testSound()}>test sound</button>
        <button data-livecards-virtual onclick={() => (m.virtualOpen = true)}>virtual card</button>
        <label>
            list
            <select data-livecards-list bind:value={m.list}>
                {#each LIVECARD_LISTS as opt}
                    <option value={opt.id}>{opt.label}</option>
                {/each}
            </select>
        </label>
    </div>

    {#if m.error}
        <div class="lcerror">{m.error}</div>
    {/if}

    <div class="lcstage">
        <canvas bind:this={m.canvasEl} width={m.canvasW} height={m.canvasH}></canvas>
        <video bind:this={m.videoEl} playsinline muted></video>
        {#if !m.stream}
            <div class="lcveil">press <b>start camera</b>, then put a printed card on the table</div>
        {/if}
    </div>

    <div class="lcmetrics">
        <span>detect {m.detectMs} ms</span>
        <span>frame → answer {m.roundtripMs} ms</span>
        <span>markers {m.markerCount}</span>
        <span>cards {m.seenCount}</span>
        <span>last flip → sound call {m.lastLatency} ms</span>
        <span>est. audible {m.lastAudibleLatency} ms</span>
    </div>

    <div class="lccolumns">
        <div>
            <h3>seen now</h3>
            {#if m.latest.length}
                {#each m.latest as obs}
                    <div class="lcseen" class:back={obs.face === 'back'}>
                        <b>{m.wordFor(obs.rank)}</b> · {obs.face} · {obs.markerCount}/2 markers
                    </div>
                {/each}
            {:else}
                <div class="lcquiet">no card locked</div>
            {/if}
        </div>
        <div>
            <h3>flip verdicts</h3>
            {#if m.events.length}
                {#each m.events as ev}
                    <div class="lcevent">
                        <b>{ev.word}</b> {ev.from} → {ev.to} · {ev.triggerMs} ms ({ev.audibleMs} ms est. audible) · {ev.sound}
                    </div>
                {/each}
            {:else}
                <div class="lcquiet">flip a card and the answer fires here</div>
            {/if}
        </div>
    </div>

    {#if m.virtualOpen}
        <VirtualCardOverlay rows={m.wordRows} list={m.list} onclose={() => (m.virtualOpen = false)} />
    {/if}
</div>

<style>
    /* The sheet leaves cards pointer-transparent in the reading view.
       This one is the page's input device, not passive ink: starting the
       camera and choosing the deck must work there too. */
    :global(.shell.readmode .card.livecards) {
        pointer-events: auto;
    }
    .livecards {
        pointer-events: auto;
        width: 720px;
        min-height: 690px;
        box-sizing: border-box;
        padding: 12px;
        border: 1px solid #28313d;
        border-radius: 8px;
        background: #11161d;
        color: #e9edf2;
        font: 13px/1.35 system-ui, sans-serif;
    }
    .lchead {
        display: flex;
        align-items: center;
        gap: 7px;
        flex-wrap: wrap;
        margin-bottom: 9px;
    }
    .lchead > div {
        margin-right: auto;
        display: flex;
        flex-direction: column;
    }
    .lchead span,
    .lcquiet {
        color: #8f9aa8;
    }
    button,
    select {
        border: 1px solid #435061;
        border-radius: 5px;
        background: #1c232d;
        color: #eef2f6;
        padding: 5px 8px;
        font: inherit;
    }
    button:disabled {
        opacity: 0.45;
    }
    label {
        display: flex;
        align-items: center;
        gap: 4px;
        color: #aeb7c2;
    }
    .lcstage {
        position: relative;
        width: 696px;
        background: #050709;
        border-radius: 6px;
        overflow: hidden;
    }
    .lcstage canvas {
        display: block;
        width: 696px;
        height: auto;
    }
    .lcstage video {
        display: none;
    }
    .lcveil {
        position: absolute;
        inset: 0;
        display: grid;
        place-items: center;
        color: #9da8b5;
        background: linear-gradient(135deg, #171c23, #0b0e12);
        min-height: 220px;
    }
    .lcerror {
        margin: 6px 0;
        color: #ff9d9d;
    }
    .lcmetrics {
        display: grid;
        grid-template-columns: repeat(3, 1fr);
        gap: 4px;
        margin: 8px 0;
        color: #b8c1cc;
        font-size: 12px;
    }
    .lccolumns {
        display: grid;
        grid-template-columns: 210px 1fr;
        gap: 12px;
    }
    h3 {
        margin: 3px 0 6px;
        font-size: 12px;
        color: #96a3b2;
        text-transform: uppercase;
        letter-spacing: 0.05em;
    }
    .lcseen,
    .lcevent {
        padding: 5px 7px;
        margin: 4px 0;
        border-radius: 5px;
        background: #1a222c;
        border-left: 3px solid #67a0ff;
    }
    .lcseen.back {
        border-left-color: #55d17d;
    }
</style>
