<script lang="ts">
    // VlmTest — thin Svelte 5 view over `host/web/memex/ui/vlmtest.svelte.lina`.
    import { VLM_MODELS, VlmTestModel } from './ui/vlmtest.gen.svelte';

    const m = new VlmTestModel();
</script>

<svelte:window onpaste={(e) => m.onPaste(e)} />

<main>
    <h1>VLM handwriting test</h1>
    <p class="muted">
        Models download from Hugging Face into the browser cache on first load —
        nothing touches a server. WebGPU recommended; wasm works but is slow for
        the 200M+ models. <a href="/sd.html">→ SD img2img page</a>
    </p>

    <section class="row">
        {#each VLM_MODELS as specItem}
            <button
                class="card"
                class:active={m.selected === specItem.key}
                onclick={() => m.onPick(specItem.key)}
            >
                <strong>{specItem.name}</strong>
                <span class="muted small">{specItem.params}</span>
                <span class="small">{specItem.blurb}</span>
            </button>
        {/each}
    </section>

    <section class="row bar">
        <label>
            device:
            <select bind:value={m.device}>
                <option value="webgpu" disabled={!m.webgpuOk}>webgpu</option>
                <option value="wasm">wasm</option>
            </select>
        </label>
        <button onclick={() => void m.loadModel()} disabled={m.loading}>
            {m.loading ? 'downloading…' : m.loaded ? `reload ${m.spec(m.selected).name}` : `load ${m.spec(m.selected).name}`}
        </button>
        <span class="muted small">{m.status}{m.loadedRepo ? ` — ${m.loadedRepo}` : ''}</span>
    </section>

    {#if Object.keys(m.progress).length}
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
            <span>Draw here (a single line reads best):</span>
            <button onclick={() => m.clearCanvas()}>clear</button>
            <button onclick={() => m.saveSample()} disabled={!m.activeImageUrl()}>save as sample</button>
            <label class="muted small">
                or upload:
                <input type="file" accept="image/*" onchange={(e) => m.onFile(e)} />
            </label>
        </div>
        <canvas
            bind:this={m.canvas}
            width="1400"
            height="220"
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

    <section>
        <div class="row bar">
            <span>samples</span>
            {#if m.samples.length}
                <button onclick={() => void m.runAll()} disabled={!m.loaded || m.busy}>
                    run all with {m.spec(m.selected).name}
                </button>
            {/if}
        </div>
        {#if m.samples.length}
            <div class="samples">
                {#each m.samples as s (s.id)}
                    <div class="sample" class:active={m.activeSampleId === s.id}>
                        <button class="sthumb" onclick={() => m.pickSample(s)} title="use this sample">
                            <img src={s.dataUrl} alt={s.name} />
                        </button>
                        <input
                            class="sname"
                            value={s.name}
                            onchange={(e) => m.renameSample(s, (e.target as HTMLInputElement).value)}
                        />
                        <button class="sdel" onclick={() => m.delSample(s.id)} title="delete">×</button>
                    </div>
                {/each}
            </div>
        {:else}
            <div class="muted small">
                nothing saved yet — draw or upload, then "save as sample" to build a
                reusable set you can run every model against.
            </div>
        {/if}
    </section>

    {#if m.spec(m.selected).usesPrompt}
        <section class="row bar">
            <label class="prompt-label">
                prompt:
                <input class="prompt" bind:value={m.prompt} />
            </label>
        </section>
    {/if}

    <section class="row bar">
        <button class="run" onclick={() => void m.run()} disabled={!m.loaded || m.busy}>
            {m.busy ? 'running…' : 'recognize'}
        </button>
        {#if m.inferMs > 0}<span class="muted small">{(m.inferMs / 1000).toFixed(2)}s</span>{/if}
    </section>

    {#if m.output}
        <section class="out">
            <h2>output</h2>
            <pre>{m.output}</pre>
        </section>
    {/if}

    {#if m.samples.length && m.resultModelKeys.length}
        <section class="results">
            <div class="row bar">
                <h2>results — samples × models</h2>
                <button
                    class="muted small"
                    onclick={() => m.clearResults()}>clear</button
                >
            </div>
            <table>
                <thead>
                    <tr>
                        <th></th>
                        {#each m.resultModelKeys as mk}
                            <th>{m.modelName(mk)}</th>
                        {/each}
                    </tr>
                </thead>
                <tbody>
                    {#each m.samples as s (s.id)}
                        <tr>
                            <td>
                                <button class="sthumb" onclick={() => m.pickSample(s)}>
                                    <img src={s.dataUrl} alt={s.name} />
                                </button>
                                <div class="muted small">{s.name}</div>
                            </td>
                            {#each m.resultModelKeys as mk}
                                <td class="rcard">{m.results[s.id]?.[mk]?.text ?? '—'}</td>
                            {/each}
                        </tr>
                    {/each}
                </tbody>
            </table>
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
    .card {
        flex: 1;
        min-width: 200px;
        display: flex;
        flex-direction: column;
        gap: 4px;
        text-align: left;
        padding: 10px 12px;
        border: 1px solid #444;
        border-radius: 8px;
        background: #1a1a1a;
        color: inherit;
        cursor: pointer;
    }
    .card.active {
        border-color: #7ab;
        background: #1c2430;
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
    input.prompt {
        font: inherit;
        background: #1a1a1a;
        color: inherit;
        border: 1px solid #444;
        border-radius: 6px;
        padding: 4px 8px;
    }
    .prompt-label {
        display: flex;
        gap: 8px;
        align-items: center;
        flex: 1;
    }
    input.prompt {
        flex: 1;
    }
    canvas {
        width: 100%;
        height: 220px;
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
        max-width: 220px;
    }
    .sample.active {
        border-color: #7ab;
        background: #1c2430;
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
        max-width: 200px;
        max-height: 60px;
    }
    .sname {
        font: inherit;
        font-size: 11px;
        background: transparent;
        color: inherit;
        border: 1px solid #333;
        border-radius: 4px;
        padding: 2px 4px;
        width: 100%;
    }
    .sdel {
        font-size: 11px;
        padding: 1px 6px;
        align-self: flex-end;
    }
    .results table {
        width: 100%;
        border-collapse: collapse;
        font-size: 12px;
    }
    .results th,
    .results td {
        border: 1px solid #333;
        padding: 6px 8px;
        vertical-align: top;
        text-align: left;
    }
    .results th {
        background: #1c2430;
    }
    .rcard {
        white-space: pre-wrap;
        word-break: break-word;
    }
    .out pre {
        background: #111;
        border: 1px solid #333;
        border-radius: 6px;
        padding: 10px;
        white-space: pre-wrap;
        font-size: 15px;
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
