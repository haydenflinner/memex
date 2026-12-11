<script lang="ts">
    // r[impl print.projection.live]
    import { onMount } from 'svelte';
    import { PrintProjCardModel, type PrintProjCardProps } from './ui/printprojcard.gen.svelte';

    const notoSansUrl = `${import.meta.env.BASE_URL}fonts/noto/NotoSans-VF.ttf`;

    let props: PrintProjCardProps = $props();
    const m = new PrintProjCardModel(() => props, notoSansUrl);
    onMount(() => m.mount());
</script>

<div
    class="printproj"
    data-print-pages={m.pages.length}
    data-print-edition={m.edition}
    data-print-chars={m.sourceChars}
    data-print-output={m.outputKey}
    data-print-pdf-bytes={m.pdfBytes}
    data-print-imposed-bytes={m.imposedBytes}
    data-print-leaf-ms={m.leafMs}
    data-print-imposed-ms={m.imposedMs}
    data-print-invariants={`${m.invariantOk}/${m.invariantTotal}`}
    data-print-invariant-failures={m.invariantFailures}
    data-print-trace={m.printTrace.slice(-36).join('|')}
    data-print-tick={m.changeTick}
    data-print-pending={m.pendingKey}
    data-print-busy={m.busy}
    data-print-calls={m.bakeCalls}
    data-print-done={m.bakeDone}
    data-print-error={m.error}
>
    <div class="printprojhead">
        <span>print projection</span>
        <span>
            {m.busy ? 'composing…' : m.error ? 'error' : `${m.pages.length} page${m.pages.length === 1 ? '' : 's'} · live`}
            {#if m.invariantTotal}
                {' · '}
                <span class:invbad={m.invariantFailures.length > 0}>checks {m.invariantOk}/{m.invariantTotal}</span>
            {/if}
            {#if m.pdfUrl && !m.busy && !m.error}
                {' · '}<a href={m.pdfUrl} download="pamphlet-live.pdf">pdf {Math.round(m.pdfBytes / 1024)}k</a>
            {/if}
            {#if m.imposedUrl && !m.busy && !m.error}
                {' · '}<a href={m.imposedUrl} download="pamphlet-imposed-live.pdf">imposed {Math.round(m.imposedBytes / 1024)}k</a>
            {/if}
        </span>
    </div>
    {#if m.error}
        <pre class="printerr">{m.error}</pre>
    {:else if m.pages.length}
        <div class="printpages">
            {#each m.pages as p, i (i)}
                <div class="printpage" style:aspect-ratio="{p.w} / {p.h}" data-page-no={i + 1}>
                    {@html p.svg}
                    <span>{i + 1}</span>
                </div>
            {/each}
        </div>
    {:else}
        <div class="printwaiting">waiting for the first composition…</div>
    {/if}
</div>

<style>
    .printproj {
        margin: 4px;
        border: 1px solid #9a8fb2;
        border-radius: 5px;
        background: #f7f4ee;
        color: #24212b;
        overflow: hidden;
    }
    .printprojhead a {
        color: inherit;
    }
    .printprojhead .invbad {
        color: #8b1f2d;
        font-weight: 700;
    }
    .printprojhead {
        display: flex;
        justify-content: space-between;
        gap: 12px;
        padding: 5px 8px;
        background: #e9e2f2;
        color: #53466d;
        font: 11px/1.2 ui-monospace, monospace;
        text-transform: uppercase;
        letter-spacing: 0.04em;
    }
    .printpages {
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 8px;
        padding: 8px;
    }
    .printpage {
        position: relative;
        overflow: hidden;
        background: white;
        box-shadow: 0 1px 5px rgba(30, 20, 10, 0.22);
    }
    .printpage :global(svg) {
        display: block;
        width: 100%;
        height: auto;
    }
    .printpage span {
        position: absolute;
        right: 3px;
        bottom: 2px;
        padding: 0 3px;
        border-radius: 3px;
        background: rgba(255, 255, 255, 0.82);
        color: #776f87;
        font: 9px/1.2 ui-monospace, monospace;
    }
    .printerr {
        margin: 0;
        padding: 10px;
        color: #8f1f1f;
        white-space: pre-wrap;
        font: 11px/1.35 ui-monospace, monospace;
    }
    .printwaiting {
        padding: 16px;
        color: #776f87;
        font-size: 12px;
    }
</style>
