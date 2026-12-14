<script lang="ts">
    // PhoneReader — thin Svelte 5 view over `host/web/memex/ui/phonereader.svelte.lina`.
    import UiIcon from './UiIcon.svelte';
    import { desk } from './app/state/desk.svelte';
    import { ui } from './app/state/ui.svelte';
    import { pageTrail } from './app/navigate.svelte';
    import { runCommand } from './app/commands';
    import { cancelPhoneEdit, confirmPhoneEdit, setFlowView } from './app/readmode';
    import { openPageNamed } from './app/pages';
    import { dialogFocus } from './app/dialogfocus';
    import { APP_NAME } from './brand.ts';
    import { androidDownloadPagePath } from './appdownload.ts';
    import { PhoneReaderModel } from './ui/phonereader.gen.svelte';

    const m = new PhoneReaderModel();
    const focusSoon = (el: HTMLElement) => m.focusSoon(el);
</script>

{#if !m.open && !ui.phoneEditGuide}
    <button
        class="phonereaderbtn onaccent"
        aria-label="Open the page menu"
        title="pages, view, share and edit"
        onclick={() => (m.open = true)}
    ><UiIcon name="menu" /></button>
{/if}

{#if m.open}
    <div class="prscrim" role="presentation" onclick={() => m.close()}></div>
    <div class="phonemenu" role="dialog" aria-modal="true" aria-label="Page menu" tabindex="-1" use:dialogFocus onkeydown={(e) => m.menuKey(e)}>
        <header class="prhead">
            <div class="prtitlebox">
                <h1 class="prtitle">{desk.pageLabelCur}</h1>
                {#if m.statusLine}<div class="prstatus" role="status">{#if m.fromPage}<span class="prfrom">page</span> {/if}{m.statusLine}</div>{/if}
            </div>
            <button class="prclose" aria-label="Close the page menu" onclick={() => m.close()} use:focusSoon>×</button>
        </header>

        <div class="prrows">
            {#if pageTrail.length}
                <button class="prrow" onclick={() => { m.close(); runCommand('page.back'); }}>
                    <span class="prglyph">‹</span><span>Back a page</span>
                </button>
            {/if}
            <button class="prrow" onclick={() => m.pages()}>
                <span class="prglyph"><UiIcon name="search" /></span><span>Pages — browse and search</span>
            </button>
            <button class="prrow" onclick={() => { m.close(); void openPageNamed('guide/journeys'); }}>
                <span class="prglyph">→</span><span>Guided paths: pick where to start</span>
            </button>

            <div class="prview" role="radiogroup" aria-label="Page view" tabindex="-1" onkeydown={(e) => m.viewKey(e)}>
                <button
                    class="prseg"
                    role="radio"
                    data-view="column"
                    aria-checked={!m.sheet}
                    tabindex={m.sheet ? -1 : 0}
                    onclick={() => { setFlowView('column'); m.close(); }}
                >Column</button>
                <button
                    class="prseg"
                    role="radio"
                    data-view="sheet"
                    aria-checked={m.sheet}
                    tabindex={m.sheet ? 0 : -1}
                    onclick={() => { setFlowView('sheet'); m.close(); }}
                >Sheet</button>
            </div>

            <button class="prrow" onclick={() => m.share()}>
                <span class="prglyph"><UiIcon name={m.canNativeShare ? 'share' : 'link'} /></span><span>{m.canNativeShare ? 'Share this page' : 'Copy the page link'}</span>
            </button>
            <button class="prrow" onclick={() => void m.versionShare()}>
                <span class="prglyph"><UiIcon name="pin" /></span><span>Copy a link to this version</span>
            </button>
            {#if m.versionLink}
                <label class="prpin">
                    <span>{m.versionLink.copied ? 'Copied. It opens this version, also after the page changes.' : 'Select it and copy. It opens this version, also after the page changes.'}</span>
                    <input class="prpinlink" readonly value={m.versionLink.url} onfocus={(e) => e.currentTarget.select()} />
                </label>
            {/if}
            <button class="prrow" onclick={() => m.profile()}>
                <span class="prglyph"><UiIcon name="plus" /></span><span>Keep on my profile</span>
            </button>
            <button class="prrow" onclick={() => m.commands()}>
                <span class="prglyph">␣</span><span>All commands</span>
            </button>
            {#if m.showAndroidInstall}
                <a class="prrow prlink" href={androidDownloadPagePath()} onclick={() => m.close()}>
                    <span class="prglyph">↓</span><span>Install {APP_NAME} Android app</span>
                </a>
            {/if}
            {#if m.canEdit}
                <button class="prrow premake" onclick={() => m.edit()}>
                    <span class="prglyph"><UiIcon name="edit" /></span><span>Make changes…</span>
                </button>
            {/if}
        </div>
    </div>
{/if}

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
            <li>Use ＋ or a blank double-tap to add a card.</li>
            <li>Open the tools with ⟨. Read returns here.</li>
        </ol>
        <div class="pegactions">
            <button class="peggo" onclick={confirmPhoneEdit} use:focusSoon>Start editing this page</button>
            <button class="pegalt" onclick={() => m.guideFirst()}>Read the field guide first</button>
            <button class="pegalt" onclick={cancelPhoneEdit}>Keep reading</button>
        </div>
    </div>
{/if}

<style>
    .phonereaderbtn {
        position: fixed;
        right: max(14px, env(safe-area-inset-right, 0px));
        bottom: calc(env(safe-area-inset-bottom, 0px) + 16px);
        z-index: 34;
        width: 56px;
        height: 56px;
        border: 1px solid var(--accent-fill);
        border-radius: 999px;
        background: var(--accent-fill);
        color: var(--on-accent);
        box-shadow: 0 6px 22px var(--shadow);
        font: 600 24px/1 system-ui, sans-serif;
        cursor: pointer;
        backdrop-filter: blur(10px);
    }
    .prscrim {
        position: fixed;
        inset: 0;
        z-index: 54;
        background: rgba(0, 0, 0, 0.2);
    }
    .phonemenu,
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
    .prhead {
        display: flex;
        align-items: flex-start;
        gap: 10px;
        padding-bottom: 10px;
        border-bottom: 1px solid var(--border2);
    }
    .prtitlebox {
        flex: 1;
        min-width: 0;
    }
    .prtitle {
        margin: 0;
        font: 650 19px/1.25 system-ui, sans-serif;
        overflow-wrap: anywhere;
    }
    .prstatus {
        margin-top: 3px;
        color: var(--dim);
        font-size: 14px;
    }
    .prfrom {
        display: inline-block;
        padding: 0 4px;
        margin-right: 2px;
        border: 1px solid var(--border2);
        border-radius: 3px;
        font-size: 12px;
    }
    .prclose {
        flex: none;
        width: 52px;
        height: 52px;
        border: 1px solid var(--border2);
        border-radius: 12px;
        background: var(--bg);
        color: var(--text);
        font: 500 25px/1 system-ui, sans-serif;
    }
    .prrows {
        display: flex;
        flex-direction: column;
        gap: 7px;
        padding-top: 10px;
    }
    .prrow {
        display: flex;
        align-items: center;
        gap: 12px;
        width: 100%;
        min-height: 52px;
        box-sizing: border-box;
        padding: 8px 12px;
        border: 1px solid var(--border2);
        border-radius: 13px;
        background: var(--bg);
        color: var(--text);
        font: 16px/1.25 system-ui, sans-serif;
        text-align: left;
    }
    .prglyph {
        flex: none;
        width: 28px;
        text-align: center;
        color: var(--accent);
        font-weight: 700;
    }
    .prlink {
        text-decoration: none;
    }
    .premake {
        border-color: color-mix(in srgb, var(--accent) 60%, var(--border2));
    }
    /* The link to this version, in a field the reader can select. */
    .prpin {
        display: flex;
        flex-direction: column;
        gap: 6px;
        padding: 0 4px;
        color: var(--text);
        font: 15px/1.35 system-ui, sans-serif;
    }
    .prpinlink {
        box-sizing: border-box;
        width: 100%;
        min-height: 44px;
        padding: 6px 10px;
        border: 1px solid var(--border2);
        border-radius: 10px;
        background: var(--bg);
        color: var(--text);
        /* 16px: iOS zooms into a smaller field on focus */
        font: 16px/1.3 ui-monospace, monospace;
    }
    .prview {
        display: grid;
        grid-template-columns: 1fr 1fr;
        gap: 7px;
    }
    .prseg {
        min-height: 52px;
        border: 1px solid var(--border2);
        border-radius: 13px;
        background: var(--bg);
        color: var(--text);
        font: 16px/1.2 system-ui, sans-serif;
    }
    .prseg[aria-checked='true'] {
        border-color: var(--accent);
        background: var(--accent-soft, rgba(60, 110, 220, 0.14));
        font-weight: 700;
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
        .phonemenu,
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
