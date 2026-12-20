<script lang="ts">
    // Lightweight trigger facade for HeraldDock so cold Read boot never pulls
    // `HeraldDock.svelte` / `heraldfeed` / `herald` (`comms-collab` tier 2)
    // into `boot-app`.
    import { APP_NAME } from './brand.ts';
    import { ui } from './app/state/ui.svelte';

    let { onopen }: { onopen: () => void } = $props();
    let loaded = $state(false);
    let DockComp = $state<any>(null);

    async function activate() {
        ui.heraldOpen = true;
        if (!loaded) {
            const { default: Comp } = await import('./HeraldDock.svelte');
            DockComp = Comp;
            loaded = true;
        }
    }

    $effect(() => {
        if (ui.heraldOpen && !loaded) {
            void import('./HeraldDock.svelte').then(({ default: Comp }) => {
                DockComp = Comp;
                loaded = true;
            });
        }
    });
</script>

{#if loaded && DockComp}
    <DockComp {onopen} />
{:else}
    <section class="herald quiet" aria-label="{APP_NAME} presence">
        <button
            class="heraldbubble"
            title="{APP_NAME}: agents post short status notes here; none yet"
            aria-label="{APP_NAME} agent notes, none yet"
            aria-expanded={false}
            onclick={() => void activate()}
        >
            <svg class="face" viewBox="0 0 36 36" aria-hidden="true">
                <path class="trail" d="M8 10 L18 27 L28 10" />
                <circle class="node left" cx="8" cy="10" r="4.2" />
                <circle class="node bottom" cx="18" cy="27" r="4.2" />
                <circle class="node right" cx="28" cy="10" r="4.2" />
                <circle class="eye lefteye" cx="8" cy="9.7" r="1.1" />
                <circle class="eye righteye" cx="28" cy="9.7" r="1.1" />
                <path class="smile" d="M15.5 22.8 Q18 25 20.5 22.8" />
            </svg>
            <span class="line">{APP_NAME}</span>
        </button>
    </section>
{/if}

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
    .herald.quiet .heraldbubble {
        opacity: 0.72;
        padding-right: 6px;
    }
    .herald.quiet .line {
        display: none;
    }
    .face {
        width: 34px;
        height: 34px;
        flex: none;
    }
    .trail {
        fill: none;
        stroke: #9f0f80;
        stroke-width: 2.8;
        stroke-linecap: round;
        stroke-linejoin: round;
    }
    .node {
        fill: #9f0f80;
    }
    .eye {
        fill: #fff;
    }
    .smile {
        fill: none;
        stroke: #fff;
        stroke-width: 1.7;
        stroke-linecap: round;
    }
</style>
