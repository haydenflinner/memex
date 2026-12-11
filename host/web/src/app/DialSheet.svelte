<script lang="ts">
    // r[impl phone.dial.link]
    import { onDestroy } from 'svelte';
    import { net } from './state/net.svelte';
    import { DialSheetModel, type DialSheetProps } from '../ui/dialsheet.gen.svelte';

    let props: DialSheetProps = $props();
    const m = new DialSheetModel(() => props);
    onDestroy(() => m.destroy());
</script>

<div class="dial-veil" role="dialog" aria-modal="true" aria-label="Nina call">
    <div class="dial-sheet">
        <div class="dial-kicker">☎ Nina call</div>
        <h1>{m.route ? `Call ${m.route.name}` : `Call ${props.number}`}</h1>
        <p class="dial-sub">{props.number} · free, on the Nina network · no phone line, no account</p>
        {#if m.phase === 'idle' || m.phase === 'error' || m.phase === 'ended'}
            {#if !net.session?.hub.person}
                <label class="dial-name">
                    <span>your name (optional)</span>
                    <input bind:value={m.name} maxlength="40" autocomplete="name" placeholder="so they know who's calling" />
                </label>
            {/if}
            <button class="dial-go" onclick={() => void m.call()} disabled={!m.route && m.phase !== 'error'}>
                {m.phase === 'idle' ? 'Call' : 'Call again'}
            </button>
        {:else}
            <button class="dial-end" onclick={() => void m.end()}>Hang up</button>
        {/if}
        <p class="dial-line" aria-live="polite">{m.line || (m.route ? '' : 'looking up the number…')}</p>
        <p class="dial-fine">
            Your browser will ask for the microphone. {m.route?.name ?? 'They'} sees the name you type, marked unverified.
        </p>
        <a class="dial-state" href="#calls">call state</a>
        <button class="dial-close" onclick={() => props.onclose()}>{m.phase === 'live' || m.phase === 'ringing' ? 'keep the call, show Nina' : 'close'}</button>
    </div>
</div>

<style>
    .dial-veil {
        --dial-bg: #ffffff;
        --dial-fg: #1d1320;
        --dial-dim: #6b5a70;
        --dial-brand: #b0167a;
        --dial-end: #c62828;
        position: fixed;
        inset: 0;
        z-index: 10000;
        display: grid;
        place-items: center;
        background: color-mix(in srgb, #000 45%, transparent);
        padding: 16px;
    }
    @media (prefers-color-scheme: dark) {
        .dial-veil {
            --dial-bg: #1c1420;
            --dial-fg: #f6eef8;
            --dial-dim: #b9a6c0;
            --dial-brand: #e04aa8;
        }
    }
    .dial-sheet {
        background: var(--dial-bg);
        color: var(--dial-fg);
        border-radius: 18px;
        padding: 24px 22px 16px;
        width: min(420px, 100%);
        box-shadow: 0 18px 60px rgb(0 0 0 / 35%);
        font: 16px/1.4 system-ui, sans-serif;
        text-align: center;
    }
    .dial-kicker {
        color: var(--dial-brand);
        font-weight: 600;
        letter-spacing: 0.04em;
    }
    h1 {
        margin: 6px 0 2px;
        font-size: 30px;
    }
    .dial-sub,
    .dial-fine {
        color: var(--dial-dim);
        font-size: 13px;
        margin: 0 0 14px;
    }
    .dial-name {
        display: grid;
        gap: 4px;
        text-align: left;
        font-size: 13px;
        color: var(--dial-dim);
        margin-bottom: 12px;
    }
    .dial-name input {
        font: inherit;
        font-size: 17px;
        padding: 10px 12px;
        border-radius: 10px;
        border: 1px solid color-mix(in srgb, var(--dial-fg) 25%, transparent);
        background: transparent;
        color: var(--dial-fg);
    }
    .dial-go,
    .dial-end {
        width: 100%;
        min-height: 64px;
        border: 0;
        border-radius: 999px;
        font-size: 22px;
        font-weight: 700;
        color: #fff;
        background: var(--dial-brand);
        cursor: pointer;
    }
    .dial-end {
        background: var(--dial-end);
    }
    .dial-go:disabled {
        opacity: 0.5;
    }
    .dial-line {
        min-height: 1.4em;
        margin: 12px 0 6px;
        font-weight: 600;
    }
    .dial-state {
        display: inline-block;
        color: var(--dial-dim);
        font-size: 13px;
        margin-right: 12px;
    }
    .dial-close {
        margin-top: 4px;
        background: none;
        border: 0;
        color: var(--dial-dim);
        text-decoration: underline;
        font: inherit;
        font-size: 13px;
        min-height: 44px;
        cursor: pointer;
    }
</style>
