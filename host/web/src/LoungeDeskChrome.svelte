<script lang="ts">
    // LoungeDeskChrome — near-zero chrome floating hangout pill over `loungedesk.svelte.lina`.
    // Leaves the entire shared sheet open for reading, audio, co-drawing, and games.
    import { LoungeDeskModel } from './ui/loungedesk.gen.svelte';

    const m = new LoungeDeskModel();
</script>

<div class="lounge-pill" role="toolbar" aria-label="Lounge hangout controls" data-testid="lounge-pill">
    <button class="lg-btn" title="Connect, beam, or join voice" onclick={() => m.toggleConnect()}>
        <svg viewBox="0 0 16 16" aria-hidden="true">
            <circle cx="5.5" cy="6" r="2.2" />
            <path d="M2 13 C2 10.6 3.6 9.5 5.5 9.5 C7.4 9.5 9 10.6 9 13" />
            <circle cx="11.2" cy="6.4" r="1.8" />
            <path d="M9.6 12.8 C9.8 11 10.8 10 12.2 10 C13.4 10 14.2 10.8 14.4 12.4" />
        </svg>
        <span>{m.peerCount > 0 ? `${m.peerCount} online` : 'Hangout'}</span>
    </button>

    {#if m.canSocial}
        <button class="lg-btn" title="Friends and chats" onclick={() => m.toggleFriends()}>
            <span>Friends</span>
        </button>
    {/if}

    <button
        class="lg-btn"
        class:active={m.drawing}
        aria-pressed={m.drawing}
        title="Quick co-draw pen"
        onclick={() => m.toggleCoDraw()}
    >
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M11.4 2.4 L13.6 4.6 L6.2 12 L3 13 L4 9.8 Z" /></svg>
        <span>Draw</span>
    </button>

    {#if m.hasGame}
        <button class="lg-btn lg-play onaccent" title="Play this sheet" onclick={() => m.playGame()}>
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4.6 3.2 L12.8 8 L4.6 12.8 Z" /></svg>
            <span>Play</span>
        </button>
    {/if}
</div>

<style>
    .lounge-pill {
        position: absolute;
        left: 50%;
        bottom: calc(env(safe-area-inset-bottom, 0px) + 18px);
        transform: translateX(-50%);
        z-index: 34;
        display: inline-flex;
        align-items: center;
        gap: 4px;
        padding: 5px 7px;
        border-radius: 999px;
        border: 1px solid var(--border2);
        background: color-mix(in srgb, var(--panel2, #ffffff) 90%, transparent);
        backdrop-filter: blur(14px);
        box-shadow: 0 10px 30px rgba(15, 23, 42, 0.12);
        font-family: -apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Inter', system-ui, sans-serif;
    }

    .lg-btn {
        height: 32px;
        padding: 0 11px;
        border: 0;
        border-radius: 999px;
        background: transparent;
        color: var(--text);
        font-family: inherit;
        font-size: 13px;
        font-weight: 500;
        display: inline-flex;
        align-items: center;
        gap: 6px;
        cursor: pointer;
        white-space: nowrap;
        transition: background-color 140ms cubic-bezier(0.22, 1, 0.36, 1), color 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .lg-btn:hover {
        background: var(--panel);
    }

    .lg-btn.active {
        background: var(--accent-soft);
        color: var(--accent);
        font-weight: 600;
    }

    .lg-play {
        background: var(--accent-fill, var(--accent));
        color: var(--on-accent, #ffffff);
        font-weight: 600;
    }

    .lg-play:hover {
        background: var(--accent-hi);
    }

    .lg-btn svg {
        width: 15px;
        height: 15px;
        fill: none;
        stroke: currentColor;
        stroke-width: 1.75;
        stroke-linecap: round;
        stroke-linejoin: round;
        flex: none;
    }

    @media (prefers-reduced-motion: reduce) {
        .lg-btn {
            transition: none;
        }
    }
</style>
