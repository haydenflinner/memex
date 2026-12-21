<script lang="ts">
    // Lightweight History chip trigger for Plan9Desk so cold Read boot never
    // pulls `Plan9Desk.gen.svelte` / `plan9state` / `tree9` / `ns9` / `plumber`
    // (`media-3d-geo` tier 2) into `boot-app`. Zero CLS: exact chip geometry.
    import { ui } from './app/state/ui.svelte';

    interface Props {
        from?: string;
    }
    let { from = 'desk' }: Props = $props();

    let loaded = $state(false);
    let Plan9Comp = $state<any>(null);

    async function loadAndOpen() {
        const [{ default: Comp }, { plan9Desk }] = await Promise.all([
            import('./Plan9Desk.gen.svelte'),
            import('./plan9state.gen.svelte'),
        ]);
        Plan9Comp = Comp;
        loaded = true;
        plan9Desk.toggle(from);
    }

    // For `from="bar"`, only load once the reader enters Annotate mode.
    $effect(() => {
        if (from === 'bar' && ui.annotate && !loaded) {
            void import('./Plan9Desk.gen.svelte').then(({ default: Comp }) => {
                Plan9Comp = Comp;
                loaded = true;
            });
        }
    });
</script>

{#if loaded && Plan9Comp}
    <Plan9Comp {from} />
{:else if from !== 'bar'}
    <span class="p9wrap">
        <button
            type="button"
            class="p9chip"
            data-testid="plan9-desk-chip"
            aria-haspopup="dialog"
            aria-expanded={false}
            aria-label="Version history, drafts and access"
            title="History: save a snapshot, compare versions, restore."
            onclick={() => void loadAndOpen()}
        >
            <svg viewBox="0 0 16 16" aria-hidden="true">
                <path d="M2.6 8 A5.4 5.4 0 1 0 4.2 4.2 M2.4 2.6 V4.6 H4.4 M8 5 V8.2 L10.2 9.6"></path>
            </svg>
            <span class="p9chip-lbl">History</span>
        </button>
    </span>
{/if}

<style>
    .p9wrap {
        position: relative;
        display: inline-flex;
    }
    .p9chip {
        display: inline-flex;
        align-items: center;
        gap: 5px;
        height: 30px;
        padding: 0 9px;
        border: 1px solid transparent;
        border-radius: 999px;
        background: transparent;
        color: var(--dim, #6b7280);
        font: 500 12.5px/1 Inter, system-ui, sans-serif;
        cursor: pointer;
        white-space: nowrap;
        transition: background-color 150ms cubic-bezier(0.22, 1, 0.36, 1), color 150ms cubic-bezier(0.22, 1, 0.36, 1);
    }
    .p9chip:hover {
        background: var(--panel, rgba(0, 0, 0, 0.05));
        color: var(--text, #1d1f23);
    }
    .p9chip svg {
        width: 14px;
        height: 14px;
        fill: none;
        stroke: currentColor;
        stroke-width: 1.5;
        stroke-linecap: round;
        stroke-linejoin: round;
    }
    .p9chip:focus-visible {
        outline: 2px solid var(--focus, #9f0f80);
        outline-offset: 2px;
    }
    /* The narrow-width rules of Plan9Desk's chip. Without them the facade
       is wider than the chip it stands in for, and the phone bar wraps. */
    @media (max-width: 1100px) {
        .p9chip-lbl {
            display: none;
        }
    }
    @media (prefers-reduced-motion: reduce) {
        .p9chip {
            transition: none;
        }
    }
    /* A phone bar has one row: the chip keeps its icon and gives up padding. */
    @media (max-width: 600px) {
        .p9chip {
            padding: 0 5px;
        }
    }
</style>
