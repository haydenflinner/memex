<script lang="ts">
    // VisionCard — thin Svelte 5 view over `host/web/memex/ui/visioncard.svelte.lina`.
    import { onDestroy } from 'svelte';
    import { VISION_TABLE, VisionCardModel, type VisionCardProps } from './ui/visioncard.gen.svelte';

    let props: VisionCardProps = $props();
    const m = new VisionCardModel(() => props);
    onDestroy(() => m.destroy());
</script>

<section
    class="visioncard"
    data-vision-card={props.card.id}
    data-vision-state={m.visionState}
    data-vision-engine={m.engineState}
    data-vision-error={m.error}
    data-vision-objects={m.objectCount}
    data-vision-texts={m.textCount}
    data-vision-rows={m.rows.length}
    data-vision-wrote={m.wroteRows}
    data-vision-table-card={m.tableCardId}
    data-vision-inference-ms={m.inferenceMs}
    data-vision-image={m.imageName}
    data-vision-seq={m.pending}
>
    <div class="vhead">
        <div>
            <b>local vision</b>
            <span>Mirage 2-bit · wasm on this device</span>
        </div>
        <label class="upload">upload image<input bind:this={m.fileInput} data-vision-file type="file" accept="image/*" onchange={(e) => void m.fileChosen(e)} /></label>
        {#if m.stream}
            <button data-vision-capture onclick={() => void m.captureCamera()}>capture frame</button>
            <button data-vision-stop onclick={() => m.stopCamera()}>stop camera</button>
        {:else}
            <button data-vision-camera onclick={() => void m.startCamera()}>start camera</button>
        {/if}
    </div>
    <div class="vmeta">
        <span>{m.visionState}</span><span>engine {m.engineState}</span><span>{m.imageName || 'no image yet'}</span>
        {#if m.inferenceMs}<span>{m.inferenceMs} ms</span>{/if}
        {#if m.wroteRows}<span>{m.wroteRows} rows → {VISION_TABLE}</span>{/if}
    </div>
    {#if m.error}<div class="verror" role="alert">{m.error}</div>{/if}
    <div class="vstage">
        <canvas bind:this={m.canvasEl}></canvas>
        <video bind:this={m.videoEl} muted playsinline class:hidden={!m.stream}></video>
        {#if !m.imageName && !m.stream}<div class="veil">upload an image or capture one camera frame — inference is local, pixels are not uploaded</div>{/if}
    </div>
    {#if m.rows.length}
        <div class="vrows">
            {#each m.rows.slice(0, 12) as r}
                <div class="vrow"><b>{r.kind}</b> <span>{r.kind === 'text' ? r.text : r.name}</span> <em>{r.score}</em></div>
            {/each}
        </div>
    {/if}
    {#if m.reasoning}<details class="vraw"><summary>model reasoning (generated text, inspect critically)</summary><pre>{m.reasoning}</pre></details>{/if}
    {#if m.rawJson}<details class="vraw"><summary>raw Mirage JSON</summary><pre>{m.rawJson}</pre></details>{/if}
</section>

<style>
    .visioncard { pointer-events: auto; height: 100%; overflow: auto; padding: 10px; color: #ecf2ef; font: 13px/1.35 system-ui, sans-serif; }
    .vhead { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
    .vhead > div:first-child { margin-right: auto; display: grid; }
    .vhead span, .vmeta { color: #aab8b0; font-size: 11px; }
    button, .upload { border: 1px solid #668; border-radius: 6px; background: #22332d; color: #f4fff9; padding: 5px 9px; font: inherit; cursor: pointer; }
    .upload input { position: absolute; width: 1px; height: 1px; opacity: 0; pointer-events: none; }
    .vmeta { display: flex; gap: 12px; flex-wrap: wrap; margin: 7px 0; }
    .verror { color: #ffd5d5; background: #5a2020; border-radius: 6px; padding: 6px; margin: 6px 0; }
    .vstage { position: relative; background: #111; border-radius: 8px; min-height: 150px; display: grid; place-items: center; overflow: hidden; }
    canvas { max-width: 100%; height: auto; display: block; }
    video { width: 100%; max-height: 360px; }
    video.hidden { display: none; }
    .veil { position: absolute; inset: 0; display: grid; place-items: center; padding: 20px; text-align: center; color: #91a49a; }
    .vrows { display: grid; gap: 4px; margin-top: 8px; }
    .vrow { display: flex; gap: 8px; align-items: baseline; border-bottom: 1px solid #33423a; padding-bottom: 3px; }
    .vrow b { color: #79d896; min-width: 52px; }
    .vrow span { flex: 1; overflow-wrap: anywhere; }
    .vrow em { color: #aab8b0; font-style: normal; font-size: 11px; }
    .vraw { margin-top: 8px; color: #b8c7bf; }
    .vraw pre { white-space: pre-wrap; max-height: 150px; overflow: auto; font-size: 10px; }
</style>
