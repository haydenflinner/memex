<script lang="ts">
    import { ago } from './social';
    import { fmtBytes } from './blobuse';
    import { upgradeUrl } from './app/blobstore';
    import { StorageListModel } from './ui/storagelist.gen.svelte';

    const m = new StorageListModel();
    $effect(() => m.loadEffect());
</script>

<h4>Your files on this host</h4>
{#if m.list}
    <div class="use">
        <span>{fmtBytes(m.list.used)} of {fmtBytes(m.list.cap, true)} used</span>
        <a href={upgradeUrl()} target="_blank" rel="noopener">more room</a>
    </div>
    <div class="bar" role="progressbar" aria-valuemin="0" aria-valuemax={m.list.cap} aria-valuenow={m.list.used}>
        <i style:width="{Math.min(100, (100 * m.list.used) / Math.max(1, m.list.cap))}%"></i>
    </div>
    {#each m.list.files as f (f.id)}
        <div class="line file">
            <span class="what" class:muted={!f.pages.length}>{m.label(f)}<small class="muted"> · {fmtBytes(f.bytes)} · used {ago(f.touched)}</small></span>
            <button class="ghost" disabled={m.busy === f.id} onclick={() => void m.del(f)}>delete</button>
        </div>
    {:else}
        <p class="muted small">No files yet.</p>
    {/each}
    {#if m.list.more}<p class="muted small">Only the biggest files are listed. Delete some to see the rest.</p>{/if}
{/if}
{#if m.err}<p class="muted small">{m.err}</p>{/if}
<p class="muted small">Files are pictures, recordings and other bytes your pages hold. Deleting one frees its space; a page that still uses it shows it only while a device keeps a copy.</p>

<style>
    /* The social panel's look; its styles are scoped to it. */
    h4 {
        margin: 12px 12px 4px;
        font-size: 11.5px;
        text-transform: uppercase;
        letter-spacing: 0.06em;
        opacity: 0.65;
    }
    p {
        margin: 6px 12px;
    }
    .muted {
        opacity: 0.6;
    }
    .small {
        font-size: 12px;
    }
    .line {
        display: flex;
        justify-content: space-between;
        align-items: center;
        gap: 8px;
        padding: 3px 12px;
    }
    button {
        font: inherit;
        color: inherit;
        background: var(--panel, #fff);
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 6px;
        padding: 4px 9px;
        cursor: pointer;
        min-height: 30px;
        opacity: 0.75;
    }
    button:disabled {
        opacity: 0.45;
        cursor: default;
    }
    .use {
        display: flex;
        justify-content: space-between;
        gap: 8px;
        padding: 2px 12px;
    }
    .bar {
        margin: 4px 12px 8px;
        height: 6px;
        border-radius: 3px;
        background: var(--border, #d8d2c4);
        overflow: hidden;
    }
    .bar i {
        display: block;
        height: 100%;
        background: var(--accent, #3b6fd8);
    }
    .file .what {
        flex: 1;
        min-width: 0;
        overflow-wrap: anywhere;
    }
</style>
