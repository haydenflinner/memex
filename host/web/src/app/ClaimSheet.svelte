<script lang="ts">
    import { net } from './state/net.svelte';
    import { ClaimSheetModel, type ClaimSheetProps } from '../ui/claimsheet.gen.svelte';

    let props: ClaimSheetProps = $props();
    const m = new ClaimSheetModel(() => props);
</script>

<div class="claim-veil" role="dialog" aria-modal="true" aria-label="Claim a handle">
    <div class="claim-sheet">
        <div class="claim-kicker">Nina · your handle</div>
        <h1>Claim @{props.handle}</h1>
        <p class="claim-sub">This device becomes the person holding @{props.handle}. Your keys stay on it.</p>
        {#if m.phase !== 'done'}
            {#if !net.session?.hub.person}
                <label class="claim-name">
                    <span>your name (optional)</span>
                    <input bind:value={m.name} maxlength="40" autocomplete="name" />
                </label>
            {/if}
            <button class="claim-go" onclick={() => void m.claim()} disabled={m.phase === 'working'}>{m.phase === 'error' ? 'Try again' : `Claim @${props.handle}`}</button>
        {/if}
        <p class="claim-line" aria-live="polite">{m.line}</p>
        {#if m.phase === 'done'}
            <p class="claim-sub">Keep Nina open on this device: calls to @{props.handle} ring here.</p>
            <p class="claim-key">your person key<br /><code>{m.person}</code></p>
        {/if}
        <button class="claim-close" onclick={() => props.onclose()}>close</button>
    </div>
</div>

<style>
    .claim-veil {
        --claim-bg: #ffffff;
        --claim-fg: #1d1320;
        --claim-dim: #6b5a70;
        --claim-brand: #b0167a;
        position: fixed;
        inset: 0;
        z-index: 10000;
        display: grid;
        place-items: center;
        background: color-mix(in srgb, #000 45%, transparent);
        padding: 16px;
    }
    @media (prefers-color-scheme: dark) {
        .claim-veil {
            --claim-bg: #1c1420;
            --claim-fg: #f6eef8;
            --claim-dim: #b9a6c0;
            --claim-brand: #e04aa8;
        }
    }
    .claim-sheet {
        background: var(--claim-bg);
        color: var(--claim-fg);
        border-radius: 18px;
        padding: 24px 22px 16px;
        width: min(420px, 100%);
        box-shadow: 0 18px 60px rgb(0 0 0 / 35%);
        font: 16px/1.4 system-ui, sans-serif;
        text-align: center;
    }
    .claim-kicker {
        color: var(--claim-brand);
        font-weight: 600;
    }
    h1 {
        margin: 6px 0 2px;
        font-size: 28px;
    }
    .claim-sub {
        color: var(--claim-dim);
        font-size: 13px;
        margin: 0 0 14px;
    }
    .claim-name {
        display: grid;
        gap: 4px;
        text-align: left;
        font-size: 13px;
        color: var(--claim-dim);
        margin-bottom: 12px;
    }
    .claim-name input {
        font: inherit;
        font-size: 17px;
        padding: 10px 12px;
        border-radius: 10px;
        border: 1px solid color-mix(in srgb, var(--claim-fg) 25%, transparent);
        background: transparent;
        color: var(--claim-fg);
    }
    .claim-go {
        width: 100%;
        min-height: 60px;
        border: 0;
        border-radius: 999px;
        font-size: 20px;
        font-weight: 700;
        color: #fff;
        background: var(--claim-brand);
        cursor: pointer;
    }
    .claim-go:disabled {
        opacity: 0.5;
    }
    .claim-line {
        min-height: 1.4em;
        margin: 12px 0 6px;
        font-weight: 600;
    }
    .claim-key {
        font-size: 12px;
        color: var(--claim-dim);
    }
    .claim-key code {
        overflow-wrap: anywhere;
        user-select: all;
    }
    .claim-close {
        background: none;
        border: 0;
        color: var(--claim-dim);
        text-decoration: underline;
        font: inherit;
        font-size: 13px;
        min-height: 44px;
        cursor: pointer;
    }
</style>
