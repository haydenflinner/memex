<script lang="ts">
    // The `file` kind's registered host face (ICardFace@1
    // `structured`): a file on the page — a name line, then
    // `file <mime> <data>`. A PDF shows in the browser's own viewer;
    // a streamed file rides the media worker's chunked transfer.
    import type { PageCard } from './page';
    import UiIcon from './UiIcon.svelte';
    import { app } from './app/state/app.svelte';
    import { crd } from './app/state/crd.svelte';
    import { filePayload, fileName } from './filecard';
    import { fileSize, xferLine } from './bigfile';
    import { dataUrl } from './media';
    import { cardDensity } from './app/density';
    import { streamFile, hostHoldsAll, saveFile, sendAgain } from './app/bigfiles';

    let { card }: { card: PageCard } = $props();

    const fp = $derived(filePayload(card.text));
    const sf = $derived(crd.blobTick >= 0 ? streamFile(card.text, app.doc?.id) : null);
    const furl = $derived(fp && !sf ? dataUrl(fp.mime, fp.data, 'pdf') : null);
    const fd = $derived(cardDensity(card));
</script>

{#if fd?.variant === 'token'}
    {@const fs = fileSize(card.text)}
    <div class="densitytokenface filetoken" data-density-variant={fd.variant} title={fd.reason}><UiIcon name="file" /> {fileName(card.text)} {#if fs}<span>{Math.round(fs / 1024)}k</span>{/if}</div>
{:else if fd?.variant === 'summary'}
    {@const fs = fileSize(card.text)}
    <div class="densityfilesum" data-density-variant={fd.variant} title={fd.reason}>
        <strong><UiIcon name="file" /> {fileName(card.text)}</strong>
        <span>{sf ? 'streamed file' : fp?.mime || 'file'}{fs ? ` · ${Math.round(fs / 1024)}k` : ''}</span>
        <em>full viewer opens at a wider allotment</em>
    </div>
{:else}
{#if sf}
    <!-- A streamed file (docs/medium.md "Big files"): any size, any
         type. The download is the browser's own: the media worker
         streams the parts to it, so nothing sits whole in memory. -->
    {@const fsize = fileSize(card.text)}
    <div class="fileframe filestream" data-phase={sf.xfer?.phase ?? (hostHoldsAll(card.text) ? 'held' : 'named')}>
        <div class="filebar">
            <span class="filename"><UiIcon name="file" /> {fileName(card.text)}</span>
            {#if sf.xfer?.phase === 'here' && sf.xfer.why}
                <button class="filebtn" title="send the file to the host again" onclick={() => sendAgain(sf.manifest)}>send again</button>
            {/if}
            {#if sf.url}
                <a class="filebtn filedl" href={sf.url} onclick={(e) => saveFile(e, sf.url!)}>download</a>
            {/if}
        </div>
        <div class="filestate">
            {#if sf.xfer}
                {xferLine(sf.xfer, fsize)}
            {:else if hostHoldsAll(card.text)}
                {xferLine({ phase: 'held', size: fsize ?? 0, done: fsize ?? 0 }, fsize)}
            {:else}
                {xferLine(undefined, fsize)} — sent from the sender's device while their tab is open
            {/if}
        </div>
        {#if sf.xfer && (sf.xfer.phase === 'reading' || sf.xfer.phase === 'sending')}
            <progress class="filebarp" max={sf.xfer.size} value={sf.xfer.done}></progress>
        {/if}
    </div>
{:else}
    <div class="fileframe">
        <div class="filebar">
            <span class="filename"><UiIcon name="file" /> {fileName(card.text)}</span>
            {#if furl}
                <a class="filebtn" href={furl} target="_blank" rel="noopener">open</a>
                <a class="filebtn" href={furl} download={fileName(card.text)}>download</a>
            {/if}
        </div>
        {#if furl}
            <iframe class="fileview" src={furl} title={fileName(card.text)}></iframe>
        {:else}
            <div class="vidempty">{fp ? "this file isn't on this server" : 'no file yet'}</div>
        {/if}
    </div>
{/if}
{/if}
