<script lang="ts">
    // PhoneReader — thin Svelte 5 view over `host/web/memex/ui/phonereader.svelte.lina`.
    // Renders the mobile edit confirmation guide when `ui.phoneEditGuide` is open.
    import { ui } from './app/state/ui.svelte';
    import { cancelPhoneEdit, confirmPhoneEdit } from './app/readmode';
    import { dialogFocus } from './app/dialogfocus';
    import { PhoneReaderModel } from './ui/phonereader.gen.svelte';

    const m = new PhoneReaderModel();
    const focusSoon = (el: HTMLElement) => m.focusSoon(el);
</script>

{#if ui.phoneEditGuide}
    <div class="prscrim" role="presentation" onpointerdown={() => m.scrimDown()} onclick={() => m.scrimClick()}></div>
    <div class="phoneeditguide" role="dialog" aria-modal="true" aria-labelledby="pegtitle" tabindex="-1" use:dialogFocus onkeydown={(e) => e.key === 'Escape' && cancelPhoneEdit()}>
        <h2 id="pegtitle">Leave reading and edit?</h2>
        <p>
            Editing changes the page, not only your view. The phone opens the author's sheet with the editing tools;
            the reader column comes back with <strong>Read</strong>.
        </p>
        <ol>
            <li>Tap a card to work with it. Drag blank paper to move around.</li>
            <li>Double-tap blank paper to add a card, or use the top bar to switch desks.</li>
            <li>Tap <strong>Read</strong> in the top bar whenever you want the reader column back.</li>
        </ol>
        <div class="pegactions">
            <button class="peggo" onclick={confirmPhoneEdit} use:focusSoon>Start editing this page</button>
            <button class="pegalt" onclick={() => m.guideFirst()}>Read the field guide first</button>
            <button class="pegalt" onclick={cancelPhoneEdit}>Keep reading</button>
        </div>
    </div>
{/if}

<style>
    .prscrim {
        position: fixed;
        inset: 0;
        z-index: 54;
        background: rgba(0, 0, 0, 0.2);
    }
    .phoneeditguide {
        position: fixed;
        left: 10px;
        right: 10px;
        bottom: calc(env(safe-area-inset-bottom, 0px) + 10px);
        z-index: 55;
        box-sizing: border-box;
        max-height: min(78vh, 660px);
        overflow-y: auto;
        padding: 12px;
        border: 1px solid var(--border2);
        border-radius: 18px;
        background: var(--panel);
        color: var(--text);
        box-shadow: 0 12px 38px var(--shadow);
        font: 16px/1.35 system-ui, sans-serif;
    }
    .phoneeditguide h2 {
        margin: 2px 0 8px;
        font: 700 22px/1.2 system-ui, sans-serif;
    }
    .phoneeditguide p,
    .phoneeditguide ol {
        margin: 8px 0;
        font-size: 16px;
    }
    .phoneeditguide ol {
        padding-left: 24px;
    }
    .phoneeditguide li + li {
        margin-top: 5px;
    }
    .pegactions {
        display: flex;
        flex-direction: column;
        gap: 8px;
        margin-top: 12px;
    }
    .peggo,
    .pegalt {
        min-height: 52px;
        border-radius: 13px;
        font: 16px/1.2 system-ui, sans-serif;
    }
    .peggo {
        border: 1px solid color-mix(in srgb, var(--accent) 72%, black);
        background: var(--accent);
        color: var(--panel);
        font-weight: 700;
    }
    .pegalt {
        border: 1px solid var(--border2);
        background: var(--bg);
        color: var(--text);
    }
    @media (prefers-reduced-motion: no-preference) {
        .phoneeditguide {
            animation: prrise 160ms ease-out;
        }
        @keyframes prrise {
            from {
                transform: translateY(12px);
                opacity: 0.4;
            }
        }
    }
</style>
