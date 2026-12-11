<script lang="ts">
    // EmbedTest — thin Svelte 5 view over `host/web/memex/ui/embedtest.svelte.lina`.
    import { EMBED_MODELS, EmbedTestModel } from './ui/embedtest.gen.svelte';

    const m = new EmbedTestModel();
</script>

<svelte:window onpaste={(e) => m.onPaste(e)} />

<main>
    <h1>Ink-by-embedding test</h1>
    <p class="muted">
        An embedding model, not a transcriber — it reads ink by <em>matching</em>:
        your drawing embeds as an image, the candidate words embed as text, and the
        closest cosines are the guess. Teach labeled samples and it matches your own
        writing (image↔image). Pick EmbeddingGemma 2 or SigLIP 2 and the same ink
        A/Bs the two spaces. Weights download once into the browser cache.
        <a href="/vlm.html">→ VLM bench</a>
    </p>

    <section class="row bar">
        <label>
            model:
            <select bind:value={m.modelId} onchange={() => m.onModelSwitch()}>
                {#each EMBED_MODELS as mod}
                    <option value={mod.id}>{mod.label} ({mod.approx})</option>
                {/each}
            </select>
        </label>
        <label>
            device:
            <select bind:value={m.device}>
                <option value="webgpu" disabled={!m.webgpuOk}>webgpu</option>
                <option value="wasm">wasm</option>
            </select>
        </label>
        <button onclick={() => void m.loadModel()} disabled={m.loading}>
            {m.loading ? 'downloading…' : m.model ? 'reload model' : 'load model'}
        </button>
        <span class="muted small">{m.status}</span>
        <label class="muted small">
            <input type="checkbox" bind:checked={m.autoRead} /> auto-read on pen-up
        </label>
    </section>

    {#if Object.keys(m.progress).length && !m.model}
        <section class="progress">
            {#each Object.entries(m.progress) as [file, pct]}
                {#if file !== 'done'}
                    <div class="prow">
                        <span class="fname">{file.split('/').pop()}</span>
                        <div class="bar-track"><div class="bar-fill" style="width:{pct}%"></div></div>
                        <span class="muted small">{pct}%</span>
                    </div>
                {/if}
            {/each}
        </section>
    {/if}

    <section>
        <div class="row bar">
            <span>Draw a word or shape:</span>
            <button onclick={() => m.clearCanvas()}>clear</button>
            <label class="muted small">
                or upload:
                <input type="file" accept="image/*" onchange={(e) => m.onFile(e)} />
            </label>
            <span class="gap"></span>
            <input class="teachname" placeholder="label…" bind:value={m.teachName} />
            <button onclick={() => void m.teach()} disabled={!m.model || m.busy || (!m.hasInk && !m.uploadedUrl)}>
                teach as
            </button>
        </div>
        <canvas
            bind:this={m.canvas}
            width="1400"
            height="260"
            onpointerdown={(e) => m.pointerDown(e)}
            onpointermove={(e) => m.pointerMove(e)}
            onpointerup={() => m.pointerUp()}
            onpointerleave={() => m.pointerUp()}
        ></canvas>
        {#if m.uploadedUrl}
            <div class="muted small">using uploaded image:</div>
            <img class="preview" src={m.uploadedUrl} alt="uploaded" />
        {/if}
    </section>

    <section class="row bar">
        <button class="run" onclick={() => void m.readInk()} disabled={!m.model || m.busy}>
            {m.busy ? 'reading…' : 'read it'}
        </button>
        {#if m.inferMs > 0}<span class="muted small">{(m.inferMs / 1000).toFixed(2)}s</span>{/if}
    </section>

    {#if m.ranks.length}
        <section>
            <h2>readout — cosine ×100</h2>
            <div class="ranks">
                {#each m.ranks as r}
                    <div class="rank" class:sample={r.kind === 'sample'}>
                        <span class="rlabel">
                            {#if r.kind === 'sample'}✎{/if}
                            {r.label}
                        </span>
                        <div class="bar-track">
                            <div class="bar-fill" style="width:{Math.max(0, r.score * 100)}%"></div>
                        </div>
                        <span class="muted small">{r.score.toFixed(3)}</span>
                    </div>
                {/each}
            </div>
        </section>
    {/if}

    <section class="twocol">
        <div>
            <div class="row bar"><h2>candidates</h2>
                <span class="muted small">one per line — embedded once, cached</span>
            </div>
            <textarea class="cands" bind:value={m.candidatesText} spellcheck="false"></textarea>
            <label class="row bar muted small">
                text prefix:
                <input class="prefix" bind:value={m.prefix} placeholder='e.g. title: none | text: ' />
            </label>
        </div>
        <div>
            <div class="row bar"><h2>taught samples</h2>
                <span class="muted small">only this model's space ranks</span>
            </div>
            {#if m.samples.length}
                <div class="samples">
                    {#each m.activeSamples as s (s.id)}
                        <div class="sample">
                            <img class="sthumb" src={s.dataUrl} alt={s.name} />
                            <div class="srow">
                                <span class="sname">{s.name}</span>
                                <button class="sdel" onclick={() => m.delSample(s.id)} title="delete">×</button>
                            </div>
                        </div>
                    {/each}
                </div>
            {:else}
                <div class="muted small">
                    none yet — write something, give it a label, hit "teach as".
                    New ink is then ranked against these by image↔image cosine.
                </div>
            {/if}
        </div>
    </section>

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
    .gap {
        flex: 1;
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
    select,
    textarea,
    input.prefix,
    input.teachname {
        font: inherit;
        background: #1a1a1a;
        color: inherit;
        border: 1px solid #444;
        border-radius: 6px;
        padding: 4px 8px;
    }
    input.teachname {
        width: 140px;
    }
    input.prefix {
        flex: 1;
    }
    canvas {
        width: 100%;
        height: 260px;
        background: #fff;
        border-radius: 6px;
        touch-action: none;
        cursor: crosshair;
    }
    .preview {
        max-width: 100%;
        max-height: 220px;
        background: #fff;
        border-radius: 6px;
        margin-top: 6px;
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
        width: 260px;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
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
    .ranks {
        font-size: 13px;
    }
    .rank {
        display: flex;
        gap: 8px;
        align-items: center;
        margin: 3px 0;
    }
    .rank .rlabel {
        width: 200px;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        text-align: right;
    }
    .rank.sample .rlabel {
        color: #7ab;
    }
    .twocol {
        display: grid;
        grid-template-columns: 1fr 1fr;
        gap: 16px;
    }
    .cands {
        width: 100%;
        box-sizing: border-box;
        height: 220px;
        resize: vertical;
        font-size: 12px;
    }
    .samples {
        display: flex;
        gap: 10px;
        flex-wrap: wrap;
        margin: 6px 0;
    }
    .sample {
        display: flex;
        flex-direction: column;
        gap: 4px;
        padding: 6px;
        border: 1px solid #444;
        border-radius: 8px;
        background: #1a1a1a;
        max-width: 160px;
    }
    .sthumb {
        background: #fff;
        border-radius: 4px;
        max-width: 148px;
        max-height: 60px;
    }
    .srow {
        display: flex;
        gap: 4px;
        align-items: center;
    }
    .sname {
        font-size: 11px;
        flex: 1;
        overflow: hidden;
        text-overflow: ellipsis;
    }
    .sdel {
        font-size: 11px;
        padding: 1px 6px;
    }
    .log {
        margin-top: 16px;
        font-size: 11px;
        color: #888;
        max-height: 160px;
        overflow-y: auto;
    }
    :global(body) {
        background: #141414;
        margin: 0;
    }
</style>
