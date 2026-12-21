<script lang="ts">
    // Lightweight trigger facade for QuickdialDock so cold Read boot never
    // pulls `QuickdialDock.gen.svelte` / `quickdial.gen` (`comms-collab` tier 2)
    // into `boot-app` or fetches tier 2 on boot. Zero CLS: exact same markup
    // and dimensions as the closed QuickdialDock.
    import { APP_NAME } from './brand.ts';
    import { net } from './app/state/net.svelte';
    import { activeProfileId, listProfiles, profileColor, profileShortLabel } from './profiles';

    interface Props {
        inline?: boolean;
    }
    let { inline = false }: Props = $props();

    let loaded = $state(false);
    let DockComp = $state<any>(null);

    const currentProfile = $derived.by(() => {
        void net.profileVer;
        const id = activeProfileId();
        return listProfiles().find((p: any) => p.id === id) ?? { id, label: 'Default', handle: '', person: '', createdAt: 0 };
    });
    const profileLabel = $derived(profileShortLabel(currentProfile));
    const profileDot = $derived(profileColor(currentProfile.person ?? currentProfile.id));
    const profileInitial = $derived((profileLabel.trim().slice(0, 1) || 'N').toUpperCase());

    async function openWith(kind: 'waffle' | 'account') {
        const [{ default: Comp }, { quickdial, syncQuickdialFromPage }] = await Promise.all([
            import('./QuickdialDock.gen.svelte'),
            import('./app/quickdial.svelte'),
        ]);
        DockComp = Comp;
        loaded = true;
        if (kind === 'waffle') {
            quickdial.accountOpen = false;
            quickdial.waffleOpen = true;
            void syncQuickdialFromPage();
        } else {
            quickdial.waffleOpen = false;
            quickdial.editMode = false;
            quickdial.accountOpen = true;
        }
    }
</script>

{#if loaded && DockComp}
    <DockComp {inline} />
{:else}
    <div class="qddock" class:inline={inline} data-testid="quickdial-dock">
        <button
            class="qdwaffle"
            type="button"
            title="Your apps &amp; spaces"
            aria-label="Apps and quickdial"
            aria-haspopup="dialog"
            aria-expanded={false}
            data-testid="quickdial-waffle"
            onclick={() => void openWith('waffle')}
        >
            <svg viewBox="0 0 20 20" width="18" height="18" fill="currentColor" aria-hidden="true">
                <circle cx="4" cy="4" r="1.7"></circle>
                <circle cx="10" cy="4" r="1.7"></circle>
                <circle cx="16" cy="4" r="1.7"></circle>
                <circle cx="4" cy="10" r="1.7"></circle>
                <circle cx="10" cy="10" r="1.7"></circle>
                <circle cx="16" cy="10" r="1.7"></circle>
                <circle cx="4" cy="16" r="1.7"></circle>
                <circle cx="10" cy="16" r="1.7"></circle>
                <circle cx="16" cy="16" r="1.7"></circle>
            </svg>
        </button>
        <button
            class="qdaccount"
            type="button"
            title="Account &amp; profiles — {profileLabel}"
            aria-label="Account ({profileLabel})"
            aria-haspopup="dialog"
            aria-expanded={false}
            data-testid="account-pill"
            onclick={() => void openWith('account')}
        >
            <span class="qdbrand">{APP_NAME}</span>
            <span class="qdavatar" style:background={profileDot}>{profileInitial}</span>
        </button>
    </div>
{/if}

<style>
    .qddock {
        position: fixed;
        top: 10px;
        right: 12px;
        z-index: 8660;
        display: inline-flex;
        align-items: center;
        gap: 6px;
        font: 500 13px/1.2 Inter, system-ui, sans-serif;
    }
    .qddock.inline {
        position: relative;
        top: auto;
        right: auto;
        z-index: 40;
        margin-left: 2px;
    }
    .qdwaffle {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 34px;
        height: 34px;
        padding: 0;
        border: 0;
        border-radius: 999px;
        background: transparent;
        color: var(--text, #1c1b18);
        cursor: pointer;
    }
    .qdwaffle:hover {
        background: rgba(128, 128, 128, 0.14);
    }
    .qdwaffle:focus-visible {
        outline: 2px solid var(--focus, #2b4f9e);
        outline-offset: 2px;
    }
    .qdaccount {
        display: inline-flex;
        align-items: center;
        gap: 7px;
        height: 34px;
        padding: 3px 4px 3px 11px;
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 999px;
        background: var(--panel, #fff);
        color: var(--text, #1c1b18);
        font: 600 12.5px/1 Inter, system-ui, sans-serif;
        cursor: pointer;
        box-shadow: 0 1px 3px rgba(0, 0, 0, 0.06);
    }
    .qdaccount:hover {
        border-color: var(--dim, #8f8a7e);
    }
    .qdaccount:focus-visible {
        outline: 2px solid var(--focus, #2b4f9e);
        outline-offset: 2px;
    }
    .qdbrand {
        letter-spacing: -0.01em;
        opacity: 0.82;
    }
    .qdavatar {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 26px;
        height: 26px;
        border-radius: 999px;
        color: #fff;
        font: 700 12px/1 Inter, system-ui, sans-serif;
        flex: none;
    }
    /* The narrow-width rule of QuickdialDock: a phone shows the avatar only. */
    @media (max-width: 640px) {
        .qdbrand {
            display: none;
        }
        .qdaccount {
            padding: 3px;
        }
    }
</style>
