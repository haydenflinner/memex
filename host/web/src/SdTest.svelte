<script lang="ts">
    // SdTest — thin Svelte 5 view over `host/web/memex/ui/sdtest.svelte.lina`.
    import { SdTestModel } from './ui/sdtest.gen.svelte';

    const m = new SdTestModel();
</script>

<svelte:window onpaste={(e) => m.paste(e)} />

<main>
    <h1>SD 1.5 — img2img / text2img</h1>
    <p class="muted">
        Stable Diffusion 1.5 via raw onnxruntime-web + WebGPU (transformers.js has no
        diffusion pipeline). ~4.3GB fp32 download on first load.
        <a href="/vlm.html">→ handwriting page</a>
    </p>

    <section class="row bar">
        <button onclick={() => void m.loadAll()} disabled={m.loading || !m.webgpuOk}>
            {m.loading ? 'downloading…' : m.sessions ? 'reload models' : 'load models (4.3GB)'}
        </button>
        <span class="muted small">{m.status}</span>
        {#if !m.webgpuOk}<span class="muted small">WebGPU unavailable</span>{/if}
    </section>

    {#if Object.keys(m.progress).length}
        <section class="progress">
            {#each Object.entries(m.progress) as [file, pct]}
                <div class="prow">
                    <span class="fname">{file}</span>
                    <div class="bar-track"><div class="bar-fill" style="width:{pct}%"></div></div>
                    <span class="muted small">{pct}%</span>
                </div>
            {/each}
        </section>
    {/if}

    <section>
        <div class="row bar">
            <span>source image (optional — leave empty for text2img):</span>
            <label class="muted small">
                upload:
                <input type="file" accept="image/*" onchange={(e) => m.onFile(e)} />
            </label>
            <button onclick={() => (m.srcUrl = null)} disabled={!m.srcUrl}>clear source</button>
        </div>
        <div class="row">
            {#if m.srcUrl}
                <div>
                    <img class="srcimg" src={m.srcUrl} alt="source" />
                    <div class="muted small">source</div>
                </div>
            {/if}
            {#if m.samples.length}
                <div class="muted small">
                    or from saved samples:
                    <div class="samples">
                        {#each m.samples as s (s.id)}
                            <button class="sthumb" onclick={() => (m.srcUrl = s.dataUrl)} title={s.name}>
                                <img src={s.dataUrl} alt={s.name} />
                            </button>
                        {/each}
                    </div>
                </div>
            {/if}
        </div>
    </section>

    <section>
        <label class="prow-label">
            prompt:
            <input class="prompt" bind:value={m.prompt} />
        </label>
        <label class="prow-label">
            negative:
            <input class="prompt" bind:value={m.negative} />
        </label>
        <div class="row bar">
            <label>steps <input type="number" bind:value={m.steps} min="1" max="50" /></label>
            <label
                >guidance <input
                    type="number"
                    bind:value={m.guidance}
                    min="1"
                    max="20"
                    step="0.5"
                /></label
            >
            <label
                >strength <input
                    type="number"
                    bind:value={m.strength}
                    min="0.05"
                    max="1"
                    step="0.05"
                /></label
            >
            <label>seed <input type="number" bind:value={m.seed} /></label>
        </div>
        <div class="muted small hints">
            <span><b>steps</b> — denoise iterations. 20–30 is the sweet spot;
                below ~10 falls apart, above ~40 is wasted time on SD1.5.</span>
            <span><b>guidance</b> — how hard it follows your prompt (CFG).
                ~7 is standard; 3–5 = loose/dreamy, 12+ = literal and often
                oversaturated.</span>
            <span><b>strength</b> — img2img only: how much of the source is
                replaced. 0.2 = light cleanup, 0.5–0.7 = restyle, 0.9+ =
                barely resembles the input.</span>
            <span><b>seed</b> — same seed + same settings = same image.
                Change it to reroll.</span>
        </div>
    </section>

    <section class="row bar">
        <button class="run" onclick={() => void m.generate()} disabled={!m.sessions || m.busy}>
            {m.busy ? 'generating…' : 'generate'}
        </button>
        <span class="muted small">{m.stepInfo}</span>
        {#if m.genMs > 0}<span class="muted small">{(m.genMs / 1000).toFixed(1)}s</span>{/if}
    </section>

    {#if m.outUrl}
        <section>
            <h2>output</h2>
            <img class="outimg" src={m.outUrl} alt="generated" />
            <div class="row bar">
                <a href={m.outUrl} download="sd-output.png"><button>download</button></a>
                <button onclick={() => m.saveAsSample()}>save as sample</button>
                <button onclick={() => (m.srcUrl = m.outUrl)}>use as source</button>
            </div>
        </section>
    {/if}

    <section class="log">
        {#each m.logLines as line}
            <div>{line}</div>
        {/each}
    </section>
</main>

<style>
    main {
        max-width: 780px;
        margin: 24px auto;
        padding: 0 16px;
        font-family: ui-monospace, Menlo, monospace;
        color: #e6e6e6;
    }
    h1 {
        font-size: 20px;
    }
    h2 {
        font-size: 14px;
        margin: 0 0 6px;
    }
    a {
        color: #7ab;
    }
    .muted {
        color: #999;
    }
    .small {
        font-size: 12px;
    }
    .row {
        display: flex;
        gap: 10px;
        align-items: center;
        flex-wrap: wrap;
        margin: 12px 0;
    }
    .bar {
        font-size: 13px;
    }
    button {
        font: inherit;
        padding: 6px 12px;
        border: 1px solid #555;
        border-radius: 6px;
        background: #222;
        color: inherit;
        cursor: pointer;
    }
    button:disabled {
        opacity: 0.5;
        cursor: default;
    }
    button.run {
        background: #2b4d2f;
        border-color: #4a7;
    }
    input.prompt {
        font: inherit;
        flex: 1;
        background: #1a1a1a;
        color: inherit;
        border: 1px solid #444;
        border-radius: 6px;
        padding: 4px 8px;
    }
    input[type='number'] {
        font: inherit;
        width: 70px;
        background: #1a1a1a;
        color: inherit;
        border: 1px solid #444;
        border-radius: 6px;
        padding: 4px 8px;
    }
    .hints {
        display: flex;
        flex-direction: column;
        gap: 2px;
        max-width: 640px;
        margin-top: 4px;
    }
    .prow-label {
        display: flex;
        gap: 8px;
        align-items: center;
        margin: 8px 0;
        font-size: 13px;
    }
    .srcimg {
        max-width: 256px;
        max-height: 256px;
        background: #fff;
        border-radius: 6px;
    }
    .outimg {
        width: 512px;
        max-width: 100%;
        border-radius: 6px;
    }
    .samples {
        display: flex;
        gap: 6px;
        flex-wrap: wrap;
        margin-top: 4px;
    }
    .sthumb {
        padding: 0;
        border: none;
        background: #fff;
        border-radius: 4px;
        overflow: hidden;
        line-height: 0;
    }
    .sthumb img {
        max-width: 120px;
        max-height: 40px;
    }
    .progress {
        font-size: 11px;
        margin: 8px 0;
    }
    .prow {
        display: flex;
        gap: 8px;
        align-items: center;
        margin: 2px 0;
    }
    .fname {
        width: 140px;
    }
    .bar-track {
        flex: 1;
        height: 6px;
        background: #333;
        border-radius: 3px;
    }
    .bar-fill {
        height: 100%;
        background: #4a7;
        border-radius: 3px;
    }
    .log {
        margin-top: 16px;
        font-size: 11px;
        color: #888;
        font-family: ui-monospace, monospace;
    }
</style>
