<script lang="ts">
    import { onDestroy } from 'svelte';
    import { CameraMarkersCardModel, type CameraMarkersCardProps } from './ui/cameramarkerscard.gen.svelte';

    let props: CameraMarkersCardProps = $props();
    const m = new CameraMarkersCardModel(() => props);
    $effect(() => m.pageEffect());
    onDestroy(() => m.stop());
</script>

<section data-camera-markers data-state={m.cameraState} data-marker-ids={JSON.stringify(m.ids)}>
    <h3>Camera marker input</h3>
    <p>Raw timestamped marker ids and corners are available to this page through host::markers(). The page defines what they mean.</p>
    <button data-camera-start onclick={() => m.start('webcam')}>Start webcam</button>
    <button data-camera-stop onclick={() => m.stop()}>Stop</button>
    <label>Relay <input bind:value={m.relay} aria-label="Camera relay URL" /></label>
    <button onclick={() => m.start('relay')}>Read relay frames</button>
    <video bind:this={m.video} muted playsinline style="width:100%;max-height:320px"></video>
    <p>{m.cameraState} · {m.ids.length} markers · {m.detectMs.toFixed(1)} ms detection</p>
    {#if m.error}<p role="alert">{m.error}</p>{/if}
</section>

<style>
    /* The sheet leaves cards pointer-transparent in the reading view.
       This card is the page's input device, not passive ink: its camera
       buttons and the relay field must take a press there too (the same
       rule the old LiveCardsCard carried). */
    :global(.shell.readmode .card.livecards) {
        pointer-events: auto;
    }
    section {
        pointer-events: auto;
    }
</style>
