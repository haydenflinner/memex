<script lang="ts">
    import { DiffViewModel, type DiffViewProps } from './ui/diffview.gen.svelte';

    let props: DiffViewProps = $props();
    const m = new DiffViewModel(() => props);
    $effect(() => m.mountEffect());
</script>

<div class="dvscrim" onclick={() => props.onclose()} role="presentation"></div>
<div class="diffpanel" role="dialog" aria-label="diff review" tabindex={-1} onkeydown={(e) => m.key(e)}>
    <div class="dvhead">
        <span class="dvtitle">{props.title}</span>
        {#if props.nav}
            {@const nav = props.nav}
            <span class="dvnav">
                <button class="dvnavbtn" title="previous interleaved card" onclick={() => nav.go((nav.i - 1 + nav.n) % nav.n)}>←</button>
                <span class="dvdim">{nav.i + 1}/{nav.n}</span>
                <button class="dvnavbtn" title="next interleaved card" onclick={() => nav.go((nav.i + 1) % nav.n)}>→</button>
            </span>
        {/if}
        <button class="dvnavbtn" title="close — esc" onclick={() => props.onclose()}>✕</button>
    </div>
    {#if props.note}
        <div class="dvnote dvdim">{props.note}</div>
    {/if}
    <div class="dvbody">
        {#if m.loading}<div class="dvwait dvdim">loading diff…</div>{/if}
        <!-- Pierre mounts foreign DOM here; nothing else may live
             inside this element (Svelte would fight over it). -->
        <div class="dvmount" bind:this={m.hostEl}></div>
    </div>
    {#if m.err}
        <div class="dverr">{m.err}</div>
    {/if}
    {#if m.mspec && props.onApply}
        {@const mspec = m.mspec}
        {@const onApply = props.onApply}
        <div class="dvfoot">
            <button class="dvbtn" title="take your side of every region" onclick={() => onApply(mspec.ours.contents)}
                >← {mspec.ours.name}</button
            >
            <button class="dvbtn" title="take their side of every region" onclick={() => onApply(mspec.theirs.contents)}
                >{mspec.theirs.name} →</button
            >
            <span class="dvleft dvdim">{m.left ? `${m.left} region${m.left === 1 ? '' : 's'} open` : 'all regions picked'}</span>
            <button
                class="dvbtn go"
                disabled={m.resolved === null || m.left !== 0}
                title={m.left ? `pick a side in every region first — ${m.left} left` : 'write the reviewed text into the card'}
                onclick={() => m.resolved !== null && onApply(m.resolved)}>apply</button
            >
        </div>
    {:else if props.onApply && props.applyLabel}
        <div class="dvfoot">
            <button class="dvbtn go" onclick={() => props.onApply?.('')}>{props.applyLabel}</button>
        </div>
    {/if}
</div>

<style>
    /* The scrim convention (.scrim lives in App.svelte, scoped there):
       dim at z 20, the dialog floats at z 30. */
    .dvscrim {
        position: fixed;
        inset: 0;
        z-index: 20;
    }
    .diffpanel {
        position: fixed;
        top: 50%;
        left: 50%;
        transform: translate(-50%, -50%);
        z-index: 30;
        width: min(880px, 92vw);
        max-height: 82vh;
        display: flex;
        flex-direction: column;
        background: var(--panel2);
        border: 1px solid var(--border);
        border-radius: 10px;
        box-shadow: 0 10px 32px var(--shadow);
        outline: none;
    }
    .dvdim {
        color: var(--dim);
    }
    .dvhead {
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 8px 10px;
        border-bottom: 1px solid var(--border);
    }
    .dvtitle {
        flex: 1;
        font: 12px ui-monospace, monospace;
        color: var(--text);
        overflow: hidden;
        white-space: nowrap;
        text-overflow: ellipsis;
    }
    .dvnav {
        display: flex;
        align-items: center;
        gap: 2px;
        font: 11px ui-monospace, monospace;
    }
    .dvnavbtn {
        background: none;
        border: none;
        color: var(--dim);
        font: 12px ui-monospace, monospace;
        padding: 2px 6px;
        border-radius: 5px;
        cursor: pointer;
    }
    .dvnavbtn:hover {
        color: var(--text);
        background: var(--input);
    }
    .dvnote {
        padding: 6px 12px 0;
        font-size: 11px;
    }
    .dvbody {
        flex: 1;
        min-height: 120px;
        overflow: auto;
        padding: 8px 10px;
        position: relative;
    }
    .dvmount {
        min-height: 1px;
    }
    .dvwait {
        padding: 30px 0;
        text-align: center;
        font-size: 12px;
    }
    .dverr {
        margin: 0 12px 10px;
        padding: 6px 8px;
        border: 1px solid var(--fail);
        border-radius: 6px;
        color: var(--fail-text);
        font: 11px ui-monospace, monospace;
    }
    .dvfoot {
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 8px 10px;
        border-top: 1px solid var(--border);
    }
    .dvfoot .dvleft {
        flex: 1;
        text-align: right;
        font-size: 11px;
    }
    .dvbtn {
        background: var(--input);
        color: var(--text);
        border: 1px solid var(--border);
        border-radius: 6px;
        padding: 4px 10px;
        font: 11px ui-monospace, monospace;
        cursor: pointer;
        max-width: 240px;
        overflow: hidden;
        white-space: nowrap;
        text-overflow: ellipsis;
    }
    .dvbtn:hover:not(:disabled) {
        border-color: var(--accent);
    }
    .dvbtn.go {
        color: var(--ok);
    }
    .dvbtn:disabled {
        color: var(--ghost);
        cursor: default;
    }
</style>
