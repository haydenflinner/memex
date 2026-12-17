<script lang="ts">
    // r[impl herald.surface] r[impl herald.surface.clear]
    import { APP_NAME } from './brand.ts';
    import { herald } from './app/heraldfeed.svelte';
    import { ui } from './app/state/ui.svelte';
    import { HERALD_WORDS, HeraldDockModel, type HeraldDockProps } from './ui/heralddock.gen.svelte';

    let props: HeraldDockProps = $props();
    const m = new HeraldDockModel(() => props);
</script>

<section class="herald" class:open={ui.heraldOpen} class:quiet={m.quiet} class:mood-working={m.mood === 'working'} class:mood-waiting={m.mood === 'waiting'} class:mood-blocked={m.mood === 'blocked'} class:mood-done={m.mood === 'done'} aria-label="{APP_NAME} presence">
    {#if ui.heraldOpen}
        <div class="heraldpanel" role="status" aria-live="polite">
            <header>
                <div>
                    <b>{APP_NAME}</b>
                    <span>{HERALD_WORDS[m.mood]}</span>
                </div>
                <button class="x" title="close the presence panel" onclick={() => (ui.heraldOpen = false)}>✕</button>
            </header>
            <p class="now">{m.line}</p>
            {#if herald.items.length}
                <ol>
                    {#each herald.items.slice(0, 4) as item (item.id)}
                        <li class:warn={item.level === 'warn'} class:error={item.level === 'error'} class:success={item.level === 'success'}>
                            <span class="msg">{item.text}</span>
                            <small>{item.from}{item.lane ? ` · ${item.lane}` : ''}{m.when(item.at) ? ` · ${m.when(item.at)}` : ''}</small>
                        </li>
                    {/each}
                </ol>
            {:else}
                <p class="quiet">No agent has written to the presence document yet.</p>
            {/if}
            <footer>
                <span>document: vannevar-presence</span>
                <button onclick={() => props.onopen()} title="open the document agents write">open page</button>
            </footer>
        </div>
    {/if}
    <button class="heraldbubble" title={m.quiet ? `${APP_NAME}: agents post short status notes here; none yet` : `${APP_NAME} presence: ${m.line}`} aria-label={m.quiet ? `${APP_NAME} agent notes, none yet` : `${APP_NAME} presence: ${m.line}`} aria-expanded={ui.heraldOpen} onclick={() => (ui.heraldOpen = !ui.heraldOpen)}>
        <svg class="face" viewBox="0 0 36 36" aria-hidden="true">
            <path class="trail" d="M8 10 L18 27 L28 10" />
            <circle class="node left" cx="8" cy="10" r="4.2" />
            <circle class="node bottom" cx="18" cy="27" r="4.2" />
            <circle class="node right" cx="28" cy="10" r="4.2" />
            <circle class="eye lefteye" cx="8" cy="9.7" r="1.1" />
            <circle class="eye righteye" cx="28" cy="9.7" r="1.1" />
            <path class="smile" d="M15.5 22.8 Q18 25 20.5 22.8" />
        </svg>
        <span class="line">{m.line}</span>
    </button>
</section>

<style>
    .herald {
        position: fixed;
        right: 12px;
        bottom: 66px;
        z-index: 8650;
        display: flex;
        flex-direction: column;
        align-items: flex-end;
        gap: 8px;
        max-width: min(380px, calc(100vw - 24px));
        font-family: Inter, system-ui, sans-serif;
        color: var(--text);
        /* The box is wider than the bubble. Its empty part must not take
           a tap that belongs to the page under it. */
        pointer-events: none;
    }
    .herald > * {
        pointer-events: auto;
    }
    .heraldbubble {
        display: flex;
        align-items: center;
        gap: 8px;
        max-width: 100%;
        min-height: 46px;
        padding: 5px 12px 5px 6px;
        border: 1px solid color-mix(in srgb, #9f0f80 30%, var(--border));
        border-radius: 999px;
        background: color-mix(in srgb, var(--panel2) 91%, #9f0f80 9%);
        color: var(--text);
        box-shadow: 0 10px 28px rgb(0 0 0 / 22%);
        cursor: pointer;
        font: inherit;
    }
    .face {
        width: 36px;
        height: 36px;
        flex: none;
    }
    .trail,
    .smile {
        fill: none;
        stroke: #9f0f80;
        stroke-width: 2.5;
        stroke-linecap: round;
        stroke-linejoin: round;
    }
    .node {
        fill: #9f0f80;
    }
    .eye {
        fill: white;
    }
    .smile {
        stroke-width: 1.6;
    }
    /* Quiet, or any phone: the face alone. */
    .quiet .line {
        display: none;
    }
    .quiet .heraldbubble {
        padding: 5px;
    }
    .line {
        max-width: 250px;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        font-size: 12px;
    }
    .mood-working .heraldbubble {
        border-color: color-mix(in srgb, #9f0f80 62%, var(--border));
    }
    .mood-working .face {
        animation: herald-bob 1.8s ease-in-out infinite;
    }
    .mood-waiting .node.bottom {
        animation: herald-pulse 1.8s ease-in-out infinite;
    }
    .mood-blocked .heraldbubble {
        border-color: var(--fail);
    }
    .mood-blocked .trail,
    .mood-blocked .smile {
        stroke: var(--fail);
    }
    .mood-blocked .node {
        fill: var(--fail);
    }
    .mood-done .trail,
    .mood-done .smile {
        stroke: var(--ok);
    }
    .mood-done .node {
        fill: var(--ok);
    }
    .heraldpanel {
        width: min(340px, calc(100vw - 24px));
        padding: 12px;
        border: 1px solid color-mix(in srgb, #9f0f80 28%, var(--border));
        border-radius: 16px;
        background: color-mix(in srgb, var(--panel) 95%, #9f0f80 5%);
        box-shadow: 0 18px 44px rgb(0 0 0 / 30%);
    }
    header,
    footer {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 10px;
    }
    header b {
        display: block;
        font-size: 14px;
    }
    header span,
    footer span,
    small {
        color: var(--dim);
        font-size: 11px;
    }
    .x,
    footer button {
        border: 1px solid var(--border3);
        border-radius: 999px;
        background: transparent;
        color: var(--text);
        cursor: pointer;
        font: inherit;
        padding: 4px 9px;
    }
    .x {
        border: 0;
        color: var(--dim);
    }
    .now {
        margin: 9px 0 10px;
        font-size: 14px;
        line-height: 1.35;
    }
    ol {
        display: flex;
        flex-direction: column;
        gap: 7px;
        max-height: 220px;
        overflow: auto;
        margin: 0;
        padding: 0;
        list-style: none;
    }
    li {
        padding: 7px 8px;
        border-left: 3px solid #9f0f80;
        border-radius: 7px;
        background: color-mix(in srgb, var(--panel2) 82%, transparent);
    }
    li.success { border-left-color: var(--ok); }
    li.warn { border-left-color: #9a6a00; }
    li.error { border-left-color: var(--fail); }
    .msg {
        display: block;
        margin-bottom: 2px;
        line-height: 1.3;
    }
    .quiet {
        color: var(--dim);
        font-size: 12px;
    }
    footer {
        margin-top: 10px;
    }
    @keyframes herald-bob {
        0%, 100% { transform: translateY(0); }
        50% { transform: translateY(-2px); }
    }
    @keyframes herald-pulse {
        0%, 100% { opacity: 1; }
        50% { opacity: 0.35; }
    }
    @media (max-width: 700px), (pointer: coarse) and (max-width: 1024px) {
        /* The phone's bottom row holds ▶ play (up to 88 + 68 px from the
           edge), write and Join; the herald waits above it, face only. */
        .herald {
            right: calc(env(safe-area-inset-right, 0px) + 8px);
            bottom: calc(env(safe-area-inset-bottom, 0px) + 168px);
        }
        .herald:not(.open) .line {
            display: none;
        }
        .herald:not(.open) .heraldbubble {
            padding: 5px;
        }
    }
</style>
