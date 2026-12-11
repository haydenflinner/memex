<script lang="ts">
    import { onDestroy } from 'svelte';
    import { DealCameraCardModel } from './ui/dealcameracard.gen.svelte';

    const m = new DealCameraCardModel();
    onDestroy(() => m.stop());
</script>

<section data-deal-camera data-state={m.cameraState} data-markers={m.markerCount} data-layout={JSON.stringify(m.layout)}>
    <h3>Read a physical Deal table</h3>
    <p>One player's mat. Center cards upright without covering the corner markers. Only visible cards are known; stacks and turn state are not inferred.</p>
    <button data-deal-camera-start onclick={() => m.start('webcam')}>Start webcam</button>
    <button data-deal-camera-stop onclick={() => m.stop()}>Stop</button>
    <label>Glasses relay <input bind:value={m.relay} aria-label="Glasses relay URL" /></label>
    <button onclick={() => m.start('relay')}>Read glasses frames</button>
    <video bind:this={m.video} muted playsinline style="width:100%;max-height:320px"></video>
    <p>{m.cameraState} · {m.markerCount} markers · {m.detectMs.toFixed(1)} ms detection</p>
    {#if m.error}<p role="alert">{m.error}</p>{/if}
    <pre style="white-space:pre-wrap;max-height:400px;overflow:auto">{m.layout ? JSON.stringify(m.layout, null, 2) : 'No current observation'}</pre>
</section>
