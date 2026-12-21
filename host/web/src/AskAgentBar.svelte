<script lang="ts">
    import { onMount } from 'svelte';
    import { focusInput, askKey, bar, closeAsk, sendAsk, watchEvents } from './userevent.gen.svelte';

    onMount(watchEvents);
</script>

<svelte:window onkeydowncapture={askKey} />

{#if bar.open || bar.status}
    <aside aria-label="Ask agent" class:compose={bar.open}>
        {#if bar.open}
            <header>
                <strong>Ask agent</strong>
                <span title="The agent gets this page with your request">about {bar.title}</span>
                {#if bar.ink}<b title="A picture of the drawing on this page goes with your request">Drawing attached</b>{/if}
                <button onclick={closeAsk} aria-label="Dismiss" title="Close without sending (Esc)">Esc</button>
            </header>
            <textarea data-ask aria-label="Request" rows="2" placeholder="Type or dictate a request…"
                bind:value={bar.text} use:focusInput></textarea>
            <footer>
                <button onclick={() => bar.recent = !bar.recent} aria-expanded={bar.recent} title="Each request is logged to /user/event">{bar.recent ? 'Hide recent' : 'Recent requests'}</button>
                <span>Shift ↵ New line</span>
                <button type="button" class="send" disabled={!bar.text.trim()} onclick={sendAsk}>↵ Send</button>
            </footer>
        {:else}
            <button class="receipt" aria-expanded={bar.recent} onclick={() => bar.recent = !bar.recent}>
                <span aria-live="polite">{bar.status}{bar.warning ? ' · ' + bar.warning : ''}</span>
                <small>{bar.recent ? 'Hide' : 'Recent'}</small>
            </button>
        {/if}
        {#if bar.recent}
            <ol>
                {#each bar.events.slice(-8).reverse() as e (e.id)}
                    <li><b>{e.kind}</b> {e.prompt || e.page_title || e.ask_id}</li>
                {:else}
                    <li>No requests yet</li>
                {/each}
            </ol>
        {/if}
    </aside>
{/if}

<style>
    aside {
        position: fixed;
        z-index: 9100;
        top: max(76px, 11vh);
        left: 50%;
        transform: translateX(-50%);
        box-sizing: border-box;
        max-width: calc(100vw - 28px);
        color: var(--text);
        background: var(--panel);
        border: 1px solid color-mix(in srgb, currentColor 18%, transparent);
        border-radius: 21px;
        box-shadow: 0 4px 12px #0001, 0 16px 54px #0003;
        font: 13px/1.45 system-ui, sans-serif;
    }
    .compose { width: 580px; padding: 14px 18px; }
    header, footer, .receipt { display: flex; align-items: center; gap: 12px; }
    header span { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
    header button, footer span { margin-left: auto; }
    span, small, button { opacity: .8; }
    button { background: transparent; color: inherit; font: inherit; cursor: pointer; border: none; padding: 3px; }
    button:hover, .receipt { opacity: 1; }
    b, footer .send, small { color: var(--accent, #b0167a); white-space: nowrap; }
    footer .send { font-weight: 700; opacity: 1; }
    footer .send:disabled { opacity: .45; cursor: not-allowed; }
    .receipt { padding: 10px 18px; border-radius: 21px; }
    textarea {
        display: block;
        width: 100%;
        box-sizing: border-box;
        margin: 14px 0;
        font: 18px/1.45 system-ui, sans-serif;
        color: inherit;
        background: transparent;
        border: none;
        resize: none;
        outline: none;
        user-select: text;
    }
    footer { font-size: 12px; }
    ol { padding: 0 16px; list-style: none; overflow: auto; max-height: 35vh; }
    li { padding: 6px 0; max-width: 480px; overflow-wrap: anywhere; }
</style>
