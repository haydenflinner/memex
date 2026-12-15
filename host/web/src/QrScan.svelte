<script lang="ts">
    // QrScan — thin Svelte 5 view over `host/web/memex/ui/qrscan.svelte.lina`.
    import { QrScanModel, type QrScanProps } from './ui/qrscan.gen.svelte';

    let props: QrScanProps = $props();
    const m = new QrScanModel(() => props);
    $effect(() => m.mount());
</script>

{#if m.usable}
    <button type="button" class="qrscan-btn" data-testid="scan-qr" disabled={m.phase === 'starting'} onclick={() => void m.start()}>
        <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"
            ><path d="M4 9V5a1 1 0 0 1 1-1h4M15 4h4a1 1 0 0 1 1 1v4M20 15v4a1 1 0 0 1-1 1h-4M9 20H5a1 1 0 0 1-1-1v-4M8 12h8" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" /></svg
        >
        {m.phase === 'starting' ? 'Opening the camera…' : 'Scan QR code'}
    </button>
{/if}
{#if m.note && m.phase === 'idle'}<p class="qrscan-note" data-testid="scan-qr-note">{m.note}</p>{/if}

{#if m.phase === 'looking' || m.phase === 'found'}
    <div class="qrscan-veil" role="dialog" aria-label="Scan a QR code">
        <div class="qrscan-card">
            {#if m.phase === 'found'}
                <h3>Code read</h3>
                <p class="qrscan-summary" data-testid="scan-qr-summary">{m.summary}</p>
                <div class="qrscan-row">
                    <button type="button" onclick={() => m.again()}>Scan again</button>
                    <button type="button" class="go" data-testid="scan-qr-continue" onclick={() => m.go()}>Continue</button>
                </div>
            {:else}
                <div class="qrscan-view">
                    <video bind:this={m.video} autoplay playsinline muted></video>
                    <div class="qrscan-aim" aria-hidden="true"></div>
                </div>
                <p class="qrscan-help" data-testid="scan-qr-help">{m.note || 'Point the camera at the QR code.'}</p>
                <div class="qrscan-row">
                    <button type="button" data-testid="scan-qr-cancel" onclick={() => m.cancel()}>Cancel</button>
                </div>
            {/if}
        </div>
    </div>
{/if}

<style>
    .qrscan-btn {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 8px;
        font: inherit;
        min-height: 44px;
        padding: 9px 14px;
        border-radius: 8px;
        border: 1px solid var(--wc-line, var(--border, #c8c3b4));
        background: var(--wc-btn, var(--panel, #fffdf8));
        color: var(--wc-fg, var(--text, #26282e));
        cursor: pointer;
        touch-action: manipulation;
    }
    .qrscan-btn:disabled {
        opacity: 0.6;
        cursor: default;
    }
    .qrscan-note {
        margin: 6px 0 0;
        font-size: 13px;
        color: var(--wc-dim, #6f6b60);
    }
    .qrscan-veil {
        position: fixed;
        inset: 0;
        z-index: 120;
        display: flex;
        align-items: center;
        justify-content: center;
        padding: max(12px, env(safe-area-inset-top, 0px)) 12px max(12px, env(safe-area-inset-bottom, 0px));
        box-sizing: border-box;
        background: rgba(12, 13, 16, 0.78);
    }
    .qrscan-card {
        width: min(440px, 100%);
        max-height: 100%;
        overflow-y: auto;
        box-sizing: border-box;
        padding: 16px;
        border-radius: 14px;
        background: var(--paper, #fbf7ef);
        color: #26282e;
        box-shadow: 0 12px 48px rgba(0, 0, 0, 0.4);
        font-size: 15px;
        line-height: 1.45;
    }
    :global(:root[data-theme='dark']) .qrscan-card {
        background: #202228;
        color: #e8e6e1;
    }
    .qrscan-card h3 {
        margin: 0 0 6px;
        font-size: 18px;
    }
    .qrscan-view {
        position: relative;
        width: 100%;
        aspect-ratio: 1;
        overflow: hidden;
        border-radius: 10px;
        background: #000;
    }
    .qrscan-view video {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }
    .qrscan-aim {
        position: absolute;
        inset: 16%;
        border: 3px solid rgba(255, 255, 255, 0.85);
        border-radius: 12px;
        box-shadow: 0 0 0 999px rgba(0, 0, 0, 0.25);
        pointer-events: none;
    }
    .qrscan-help,
    .qrscan-summary {
        margin: 12px 0 0;
    }
    .qrscan-summary {
        font-size: 17px;
        font-weight: 600;
    }
    .qrscan-row {
        display: flex;
        flex-wrap: wrap;
        gap: 10px;
        justify-content: flex-end;
        margin-top: 14px;
    }
    .qrscan-row button {
        font: inherit;
        min-height: 44px;
        padding: 9px 14px;
        border-radius: 8px;
        border: 1px solid #c8c3b4;
        background: #fffdf8;
        color: #26282e;
        cursor: pointer;
    }
    .qrscan-row button.go {
        background: #2b4f9e;
        border-color: #2b4f9e;
        color: #fff;
        font-weight: 600;
    }
</style>
