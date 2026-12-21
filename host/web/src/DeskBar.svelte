<script lang="ts">
    // DeskBar — unified calm top header bar over `host/web/memex/ui/deskbar.svelte.lina`.
    // Replaces duplicate Read/Edit headers with a single persistent bar:
    // Top-left: Vannevar Home mark + Inline editable Page Title + Shelf pill + Saved status.
    // Top-right: Desk switcher + Read | Annotate | Edit segmented pill + Share/QR + Settings.
    // Chips that do not apply to the open page stay away (sprite lens, sharing layers).
    // r[impl app.mode.three] r[impl app.chrome.contextual] r[impl app.chrome.breadcrumbs]
    // r[impl app.read.bar] r[impl app.read.status] r[impl app.read.status-page]
    // r[impl app.chrome.mark] r[impl app.share.button]
    import { APP_NAME } from './brand.ts';
    import { app } from './app/state/app.svelte';
    import { ui } from './app/state/ui.svelte';
    import { play } from './app/state/play.svelte';
    import { deskmode, DESKS } from './app/state/deskmode.gen.svelte';
    import { pageTrail } from './app/navigate.svelte';
    import { openPaperPick } from './app/paper';
    import { game } from './app/state/game.svelte';
    import { mobilePlay } from './app/gamestart';
    import { toggleGameFullscreen } from './app/gameconsole';
    import { runCommand } from './app/commands';
    import { openShareSheet } from './app/access';
    import { enterAnnotate, enterEdit, enterRead } from './app/readmode';
    import { enterPresent } from './app/presentmode';
    import { doUndo, doRedo } from './app/undo';
    import QuickdialTrigger from './QuickdialTrigger.svelte';
    import Breadcrumbs from './Breadcrumbs.svelte';
    import AnnoLayers from './AnnoLayers.svelte';
    import Plan9Trigger from './Plan9Trigger.svelte';
    import { DeskBarModel } from './ui/deskbar.gen.svelte';

    const m = new DeskBarModel();
</script>

<header
    class="deskbar"
    class:studio-dark={deskmode.desk === 'studio' && deskmode.studioIsDark}
    class:lounge={deskmode.desk === 'lounge'}
    class:compact={m.compactBar}
    aria-label="Workspace header"
    bind:clientWidth={m.barW}
>
    <div class="db-left">
        <!-- Vannevar trail mark: opens the Drive-style Page & Shelf Picker -->
        <button
            class="db-home"
            data-testid="home-picker-btn"
            title="{APP_NAME} pages and shelves"
            aria-label="{APP_NAME} pages and shelves"
            onclick={() => deskmode.openDrive('recent')}
        >
            <svg viewBox="0 0 32 32" aria-hidden="true">
                <path d="M6.5 8.5 L16 24 L25.5 8.5" />
                <circle cx="6.5" cy="8.5" r="3.5" />
                <circle cx="16" cy="24" r="3.5" />
                <circle cx="25.5" cy="8.5" r="3.5" />
            </svg>
        </button>

        <button class="db-pill setup" title="Page setup" aria-label="Page setup" onclick={() => openPaperPick(12, 54)}>
            <span aria-hidden="true">▤</span><span class="setup-name">Page setup</span>
        </button>
        {#if game.pageGame}
            <button class="db-pill" onclick={() => game.gameOn ? toggleGameFullscreen() : void mobilePlay(true)}>Play</button>
        {/if}
        {#if pageTrail.length}
            <button
                class="db-icon"
                title="Back to previous page"
                aria-label="Back"
                onclick={() => runCommand('page.back')}
            >
                <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M9.8 3.2 L5 8 L9.8 12.8" /></svg>
            </button>
        {/if}

        <div class="db-identity">
            {#if ui.readMode}
                <Breadcrumbs current={m.titleValue} narrow={m.compactBar} />
            {:else if m.canEdit && !ui.editLocked}
                <input
                    class="db-title"
                    type="text"
                    data-glyph-ctx="title"
                    aria-label="Page title"
                    value={m.titleValue}
                    title="Click to rename page"
                    onfocus={() => m.beginTitle()}
                    oninput={(e) => m.inputTitle((e.currentTarget as HTMLInputElement).value)}
                    onblur={() => m.commitTitle()}
                    onkeydown={(e) => { e.stopPropagation(); m.titleKey(e); }}
                />
            {:else}
                <span class="db-title-static" title={m.titleValue}>{m.titleValue}</span>
            {/if}

            <button
                class="pgbtn db-shelf"
                data-testid="shelf-picker-btn"
                title="Browse shelves and pages"
                aria-label="Shelf: {m.shelfLabel}"
                onclick={() => deskmode.openDrive('shelves', m.shelfKey)}
            >
                <svg viewBox="0 0 16 16" aria-hidden="true">
                    <path d="M2 4.5 A1.3 1.3 0 0 1 3.3 3.2 H6.2 L7.6 4.8 H12.7 A1.3 1.3 0 0 1 14 6.1 V11.7 A1.3 1.3 0 0 1 12.7 13 H3.3 A1.3 1.3 0 0 1 2 11.7 Z" />
                </svg>
                <span class="db-shelf-name">{m.shelfLabel}</span>
                <svg class="db-chev" viewBox="0 0 16 16" aria-hidden="true"><path d="M4.5 6.3 L8 9.8 L11.5 6.3" /></svg>
            </button>

            <span
                class="db-status"
                role="status"
                title={m.statusLine || m.syncText}
            >
                <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3.2 8.4 L6.4 11.6 L12.8 4.8" /></svg>
                <span class="db-status-text">{m.syncText}</span>
            </span>

            <button
                class="db-privacy pagewho"
                class:synced={m.syncEncrypted}
                class:public={m.privacyRing === 'public'}
                data-testid="privacy-status-pill"
                data-ring={m.privacyRing}
                data-copy-first={m.copyFirst ? '1' : undefined}
                title={m.copyFirst ? 'This page belongs to someone else. Click to make a copy that is yours.' : m.privacyTitle}
                aria-label={m.copyFirst ? 'Make a copy that is yours' : `Privacy and sharing: ${m.privacyLabel}`}
                onclick={() => m.openPrivacy()}
            >
                <svg viewBox="0 0 16 16" aria-hidden="true">
                    {#if m.privacyRing === 'public'}
                        <circle cx="8" cy="8" r="5.6" />
                        <path d="M2.6 8 H13.4 M8 2.4 C9.9 4.2 9.9 11.8 8 13.6 M8 2.4 C6.1 4.2 6.1 11.8 8 13.6" />
                    {:else}
                        <rect x="3.5" y="7.2" width="9" height="6.4" rx="1.5" />
                        <path d="M5.5 7.2 V5.1 A2.5 2.5 0 0 1 10.5 5.1 V7.2" />
                    {/if}
                </svg>
                <span>{m.copyFirst ? 'Make a copy that is yours' : m.privacyLabel}</span>
            </button>
            {#if m.guestRole}
                <!-- r[impl app.share.role-badge] -->
                <span
                    class="db-role"
                    data-testid="page-role"
                    data-role={m.guestRole}
                    title={m.guestRole === 'view'
                        ? 'You can view this page and add your own notes with Annotate. You cannot change it. Make a copy to edit.'
                        : 'You can edit this page. People on it see your changes at once.'}
                >{m.guestRole === 'view' ? 'View only' : 'Can edit'}</span>
            {/if}
            {#if ui.editLocked}
                <span class="db-anno-note" data-testid="anno-stay-note">Your marks stay on this device</span>
            {/if}

            {#if deskmode.desk === 'studio' && !ui.readMode}
                <div class="db-undo" role="group" aria-label="History">
                    <button
                        class="db-icon"
                        disabled={!app.undoDepth}
                        title="Undo (Z)"
                        aria-label="Undo"
                        onclick={() => void doUndo()}
                    >
                        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M5.5 4.2 L2.5 7.2 L5.5 10.2" /><path d="M3 7.2 H9.5 C12 7.2 13.5 8.8 13.5 11 C13.5 12.4 12.6 13.4 11 13.4" /></svg>
                    </button>
                    <button
                        class="db-icon"
                        disabled={!app.redoDepth}
                        title="Redo (Y)"
                        aria-label="Redo"
                        onclick={() => void doRedo()}
                    >
                        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M10.5 4.2 L13.5 7.2 L10.5 10.2" /><path d="M13 7.2 H6.5 C4 7.2 2.5 8.8 2.5 11 C2.5 12.4 3.4 13.4 5 13.4" /></svg>
                    </button>
                </div>
            {/if}
        </div>
    </div>

    <div class="db-right">
        {#if m.viewSwitch && ui.readMode}
            <div class="db-seg db-flowseg" role="radiogroup" aria-label="Page layout">
                <button
                    class="db-seg-btn"
                    role="radio"
                    data-view="column"
                    aria-checked={!m.sheet}
                    onclick={() => m.setFlow('column')}
                >Column</button>
                <button
                    class="db-seg-btn"
                    role="radio"
                    data-view="sheet"
                    aria-checked={m.sheet}
                    onclick={() => m.setFlow('sheet')}
                >Sheet</button>
            </div>
        {/if}

        {#if play.replay}
            <button
                class="db-icon"
                aria-pressed={play.tapeMuted}
                aria-label="Mute"
                title={play.tapeMuted ? 'Unmute audio' : 'Mute audio'}
                onclick={() => runCommand('tape.mute')}
            >
                <svg viewBox="0 0 16 16" aria-hidden="true">
                    <path d="M2.5 6 H5.4 L9.4 2.6 V13.4 L5.4 10 H2.5 Z" />
                    {#if play.tapeMuted}
                        <path d="M11.4 6.2 L14.4 9.8 M14.4 6.2 L11.4 9.8" />
                    {:else}
                        <path d="M11.6 6 C12.6 7 12.6 9 11.6 10 M13.2 4.4 C14.8 6 14.8 10 13.2 11.6" />
                    {/if}
                </svg>
            </button>
        {/if}

        {#if m.hasSlides}
            <button
                class="db-pill"
                title="Present deck fullscreen (F5)"
                aria-label="Present"
                onclick={() => void enterPresent(0)}
            >
                <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4.5 3.4 L12.6 8 L4.5 12.6 Z" /></svg>
                <span class="db-btn-label">Present</span>
            </button>
        {/if}

        <!-- Runtime Desk switcher: 4 clean Desks on desktop, compact menu on narrow/mobile -->
        <div class="db-desk-wrap">
            <div
                class="db-seg db-desk-seg"
                role="radiogroup"
                aria-label="Desk"
                tabindex="-1"
                onkeydown={(e) => m.deskKey(e)}
            >
                {#each DESKS as d (d.id)}
                    <button
                        class="db-seg-btn"
                        role="radio"
                        data-desk-tab={d.id}
                        aria-checked={deskmode.desk === d.id}
                        tabindex={deskmode.desk === d.id ? 0 : -1}
                        title={d.hint}
                        onclick={() => deskmode.setDesk(d.id)}
                    >{d.label}<small>{d.hint}</small></button>
                {/each}
            </div>

            <div class="db-desk-mobile">
                <button
                    class="db-pill"
                    data-testid="mobile-desk-trigger"
                    aria-haspopup="menu"
                    aria-expanded={deskmode.deskMenuOpen}
                    title="Switch desk"
                    onclick={() => (deskmode.deskMenuOpen = !deskmode.deskMenuOpen)}
                >
                    <span>{m.activeDeskLabel}</span>
                    <svg class="db-chev" viewBox="0 0 16 16" aria-hidden="true"><path d="M4.5 6.3 L8 9.8 L11.5 6.3" /></svg>
                </button>
                {#if deskmode.deskMenuOpen}
                    <div class="db-scrim" role="presentation" onclick={() => (deskmode.deskMenuOpen = false)}></div>
                    <div class="db-desk-pop" role="menu" aria-label="Choose desk">
                        {#each DESKS as d (d.id)}
                            <button
                                class="db-pop-item"
                                class:active={deskmode.desk === d.id}
                                role="menuitemradio"
                                aria-checked={deskmode.desk === d.id}
                                onclick={() => deskmode.setDesk(d.id)}
                            >
                                <span class="db-pop-title">{d.label}</span>
                                <span class="db-pop-desc">{d.hint}</span>
                            </button>
                        {/each}
                    </div>
                {/if}
            </div>
        </div>

        <span class="db-div" aria-hidden="true"></span>

        <!-- ONE mode control: Read | Annotate | Edit. Annotate draws on the reader's own
             notes layer, so it is there on every page; Edit only where this device can write. -->
        <div
            class="db-seg db-mode-seg"
            role="radiogroup"
            aria-label="Mode"
            tabindex="-1"
            onkeydown={(e) => m.modeKey(e)}
        >
            <button
                class="db-seg-btn readbtn"
                role="radio"
                data-mode="read"
                aria-checked={ui.readMode && !ui.annotate}
                tabindex={ui.readMode && !ui.annotate ? 0 : -1}
                title="Read: look at the page. Nothing changes."
                onclick={() => enterRead()}
            >Read</button>
            <button
                class="db-seg-btn annobtn"
                role="radio"
                data-mode="annotate"
                data-testid="mode-annotate"
                aria-checked={ui.annotate}
                tabindex={ui.annotate ? 0 : -1}
                title="Annotate: draw your own notes on top. The page itself does not change."
                onclick={() => enterAnnotate()}
            >Annotate</button>
            {#if m.canEdit}
                <button
                    class="db-seg-btn rb edit"
                    role="radio"
                    data-mode="edit"
                    aria-checked={!ui.readMode}
                    tabindex={!ui.readMode ? 0 : -1}
                    aria-label="Edit"
                    title="Edit: change the page itself."
                    onclick={() => enterEdit()}
                >Edit</button>
            {/if}
        </div>

        {#if game.pageGame || app.doc?.page?.metaGet('spritelens')}
            {#await import('./SpriteLensOverlay.gen.svelte') then { default: SpriteLensOverlay }}
                <SpriteLensOverlay mode="chip" from="desk" />
            {/await}
        {/if}
        <AnnoLayers from="desk" />
        <Plan9Trigger from="desk" />

        <!-- Clean Share button (box with upward share arrow; QR lives inside the Share sheet) -->
        <button
            class="db-pill db-share-btn"
            data-testid="share-qr-btn"
            title="Share — people, link access and your agent"
            aria-label="Share"
            onclick={() => openShareSheet()}
        >
            <svg viewBox="0 0 16 16" aria-hidden="true" data-icon="share-arrow">
                <path d="M8 10.5 V2.2 M4.8 5.2 L8 2 L11.2 5.2" />
                <path d="M3.2 7.8 V13.2 A1 1 0 0 0 4.2 14.2 H11.8 A1 1 0 0 0 12.8 13.2 V7.8" />
            </svg>
            <span class="db-btn-label">Share</span>
        </button>

        <!-- Settings drawer trigger -->
        <button
            class="db-icon db-settings-btn"
            class:active={deskmode.settingsOpen}
            data-testid="settings-btn"
            title="Settings and preferences"
            aria-label="Settings"
            aria-expanded={deskmode.settingsOpen}
            onclick={() => (deskmode.settingsOpen ? deskmode.closeSettings() : deskmode.openSettings())}
        >
            <svg viewBox="0 0 16 16" aria-hidden="true">
                <circle cx="8" cy="8" r="2.1" />
                <path d="M6.88 3.33 L7.16 1.76 L8.84 1.76 L9.12 3.33 L10.51 3.91 L11.82 2.99 L13.01 4.18 L12.09 5.49 L12.67 6.88 L14.24 7.16 L14.24 8.84 L12.67 9.12 L12.09 10.51 L13.01 11.82 L11.82 13.01 L10.51 12.09 L9.12 12.67 L8.84 14.24 L7.16 14.24 L6.88 12.67 L5.49 12.09 L4.18 13.01 L2.99 11.82 L3.91 10.51 L3.33 9.12 L1.76 8.84 L1.76 7.16 L3.33 6.88 L3.91 5.49 L2.99 4.18 L4.18 2.99 L5.49 3.91 Z" />
            </svg>
        </button>

        <div class="db-qd">
            <QuickdialTrigger inline={true} />
        </div>
    </div>
</header>

<style>
    .deskbar {
        order: -1;
        flex: none;
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 10px;
        height: 52px;
        min-height: 52px;
        padding: env(safe-area-inset-top, 0px) 12px 0;
        background: var(--panel2, #ffffff);
        border-bottom: 1px solid var(--border2);
        box-shadow: inset 0 2.5px 0 var(--band);
        color: var(--text);
        font-family: -apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Inter', system-ui, sans-serif;
        font-size: 13.5px;
        line-height: 1.25;
        font-variant-numeric: tabular-nums;
        z-index: 32;
        box-sizing: border-box;
    }

    :global(:root[data-memex-mac-window]) .deskbar {
        padding-left: var(--memex-mac-titlebar-left, 78px);
    }

    .deskbar.studio-dark {
        --text: #eef1f6;
        --dim: #9da6b8;
        --panel: rgba(255, 255, 255, 0.08);
        --panel2: #222630;
        --border: rgba(255, 255, 255, 0.16);
        --border2: rgba(255, 255, 255, 0.12);
        background: #1a1d24;
        border-bottom-color: rgba(255, 255, 255, 0.09);
        box-shadow: inset 0 2.5px 0 var(--bloom, #f385d1);
        color: #eef1f6;
    }

    .deskbar.lounge {
        background: color-mix(in srgb, var(--panel2, #ffffff) 82%, transparent);
        backdrop-filter: blur(12px);
        border-bottom-color: color-mix(in srgb, var(--border2) 55%, transparent);
        box-shadow: none;
    }

    .db-left,
    .db-right {
        display: flex;
        align-items: center;
        gap: 6px;
        min-width: 0;
    }

    .db-left {
        flex: 1 1 0;
        overflow: hidden;
    }

    .db-right {
        flex: 0 0 auto;
    }

    .db-identity {
        display: flex;
        align-items: center;
        gap: 8px;
        min-width: 0;
        flex: 1 1 auto;
    }

    .db-home {
        width: 34px;
        height: 34px;
        border: 0;
        border-radius: 9px;
        background: transparent;
        display: inline-flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
        flex: none;
        transition: background-color 150ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .db-home:hover {
        background: var(--accent-soft);
    }

    .deskbar.studio-dark .db-home:hover {
        background: rgba(255, 255, 255, 0.1);
    }

    .db-home svg {
        width: 23px;
        height: 23px;
    }

    .db-home svg path {
        fill: none;
        stroke: var(--accent);
        stroke-width: 3;
        stroke-linecap: round;
        stroke-linejoin: round;
    }

    .db-home svg circle {
        fill: var(--accent);
        stroke: none;
    }

    .deskbar.studio-dark .db-home svg path {
        stroke: var(--bloom, #f385d1);
    }

    .deskbar.studio-dark .db-home svg circle {
        fill: var(--bloom, #f385d1);
    }

    .db-title,
    .db-title-static {
        font-family: inherit;
        font-size: 14.5px;
        font-weight: 600;
        letter-spacing: -0.015em;
        color: inherit;
        min-width: 72px;
        max-width: 240px;
        text-overflow: ellipsis;
        overflow: hidden;
        white-space: nowrap;
    }

    .db-title {
        width: clamp(110px, 18vw, 220px);
        height: 30px;
        padding: 0 8px;
        border: 1px solid transparent;
        border-radius: 7px;
        background: transparent;
        box-sizing: border-box;
        transition: background-color 150ms cubic-bezier(0.22, 1, 0.36, 1), border-color 150ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .db-title:hover {
        background: var(--input);
    }

    .db-title:focus {
        outline: none;
        background: var(--panel2);
        border-color: var(--accent);
    }

    .deskbar.studio-dark .db-title:hover {
        background: rgba(255, 255, 255, 0.08);
    }

    .deskbar.studio-dark .db-title:focus {
        background: #242834;
        border-color: var(--bloom, #f385d1);
    }

    .db-shelf {
        display: inline-flex;
        align-items: center;
        gap: 5px;
        height: 28px;
        padding: 0 9px;
        border: 1px solid var(--border2);
        border-radius: 999px;
        background: var(--panel);
        color: var(--dim);
        font-family: inherit;
        font-size: 12.5px;
        font-weight: 500;
        white-space: nowrap;
        cursor: pointer;
        flex: none;
        transition: background-color 150ms cubic-bezier(0.22, 1, 0.36, 1), border-color 150ms cubic-bezier(0.22, 1, 0.36, 1), color 150ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .db-shelf:hover {
        background: var(--input);
        border-color: var(--border);
        color: var(--text);
    }

    .deskbar.studio-dark .db-shelf {
        background: rgba(255, 255, 255, 0.08);
        border-color: rgba(255, 255, 255, 0.14);
        color: #d0d6e2;
    }

    .deskbar.studio-dark .db-shelf:hover {
        background: rgba(255, 255, 255, 0.14);
        color: #ffffff;
    }

    .db-shelf svg {
        width: 13px;
        height: 13px;
        fill: none;
        stroke: currentColor;
        stroke-width: 1.7;
        stroke-linecap: round;
        stroke-linejoin: round;
        flex: none;
    }

    .db-chev {
        width: 12px;
        height: 12px;
        opacity: 0.72;
    }

    .db-status {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        font-size: 12.5px;
        color: var(--dim);
        white-space: nowrap;
        flex: none;
        padding: 0 4px;
    }

    .db-status svg {
        width: 13px;
        height: 13px;
        fill: none;
        stroke: var(--ok);
        stroke-width: 2.2;
        stroke-linecap: round;
        stroke-linejoin: round;
    }

    .deskbar.studio-dark .db-status {
        color: #9da6b8;
    }

    .deskbar.studio-dark .db-status svg {
        stroke: #6ee7b7;
    }

    .db-anno-note {
        font-size: 11.5px;
        color: var(--dim);
        white-space: nowrap;
        flex: none;
        padding: 0 4px;
    }

    .db-role {
        display: inline-flex;
        align-items: center;
        height: 22px;
        padding: 0 8px;
        border-radius: 999px;
        font-size: 11.5px;
        font-weight: 600;
        white-space: nowrap;
        flex: none;
        color: var(--dim);
        background: var(--input);
        border: 1px solid var(--border2);
    }

    .db-role[data-role='edit'] {
        color: var(--ok);
        border-color: color-mix(in srgb, var(--ok) 32%, var(--border2));
        background: color-mix(in srgb, var(--ok) 8%, var(--panel));
    }

    .deskbar.studio-dark .db-role {
        color: #c6cedd;
        background: #232833;
        border-color: #3a4152;
    }

    .deskbar.studio-dark .db-anno-note {
        color: #9da6b8;
    }

    /* With the role badge and the copy pill in the row, the note has no
       room below this width and the row cut it to "Your marks s". The
       notes bar and the Private chip say the same thing, so the note
       goes and the badge stays. */
    @media (max-width: 1440px) {
        .db-role + .db-anno-note {
            display: none;
        }
    }

    .db-privacy {
        display: inline-flex;
        align-items: center;
        gap: 5px;
        height: 26px;
        padding: 0 9px;
        border: 1px solid var(--border2);
        border-radius: 999px;
        background: var(--panel);
        color: var(--dim);
        font-family: inherit;
        font-size: 12px;
        font-weight: 500;
        white-space: nowrap;
        cursor: pointer;
        flex: none;
        transition: background-color 150ms cubic-bezier(0.22, 1, 0.36, 1), border-color 150ms cubic-bezier(0.22, 1, 0.36, 1), color 150ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .db-privacy:hover {
        background: var(--input);
        border-color: var(--border);
        color: var(--text);
    }

    .db-privacy.synced {
        color: var(--ok);
        border-color: color-mix(in srgb, var(--ok) 32%, var(--border2));
    }

    .db-privacy.public {
        color: var(--accent);
        border-color: color-mix(in srgb, var(--accent) 32%, var(--border2));
    }

    .db-privacy svg {
        width: 12.5px;
        height: 12.5px;
        fill: none;
        stroke: currentColor;
        stroke-width: 1.75;
        stroke-linecap: round;
        stroke-linejoin: round;
        flex: none;
    }

    .deskbar.studio-dark .db-privacy {
        background: rgba(255, 255, 255, 0.07);
        border-color: rgba(255, 255, 255, 0.13);
        color: #c5ccd9;
    }

    .deskbar.studio-dark .db-privacy:hover {
        background: rgba(255, 255, 255, 0.13);
        color: #ffffff;
    }

    .deskbar.studio-dark .db-privacy.synced {
        color: #6ee7b7;
        border-color: rgba(110, 231, 183, 0.3);
    }

    .db-undo {
        display: inline-flex;
        align-items: center;
        gap: 2px;
        padding-left: 8px;
        margin-left: 2px;
        border-left: 1px solid var(--border2);
    }

    .deskbar.studio-dark .db-undo {
        border-left-color: rgba(255, 255, 255, 0.12);
    }

    .db-seg {
        display: inline-flex;
        align-items: center;
        padding: 2px;
        gap: 2px;
        border-radius: 9px;
        background: var(--panel);
        border: 1px solid var(--border2);
    }

    .deskbar.studio-dark .db-seg {
        background: rgba(255, 255, 255, 0.07);
        border-color: rgba(255, 255, 255, 0.12);
    }

    .db-seg-btn {
        height: 28px;
        padding: 0 10px;
        border: 0;
        border-radius: 7px;
        background: transparent;
        color: var(--dim);
        font-family: inherit;
        font-size: 13px;
        font-weight: 500;
        cursor: pointer;
        white-space: nowrap;
        transition: background-color 150ms cubic-bezier(0.22, 1, 0.36, 1), color 150ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .db-desk-seg .db-seg-btn { height: 36px; line-height: 15px; }
    .db-desk-seg small { display: block; font-size: 10px; }
    @media (max-width: 1360px) {
        .setup-name { display: none; }
    }
    .db-seg-btn:hover {
        color: var(--text);
    }

    .db-seg-btn[aria-checked='true'] {
        background: var(--panel2);
        color: var(--text);
        font-weight: 600;
        box-shadow: 0 1px 2px rgba(15, 23, 42, 0.1);
    }

    .db-mode-seg .db-seg-btn.edit[aria-checked='true'] {
        background: var(--accent-fill, var(--accent));
        color: var(--on-accent, #ffffff);
        box-shadow: none;
    }

    /* Annotate reads as a lighter act than Edit: a tint, not a fill. */
    .db-mode-seg .db-seg-btn.annobtn[aria-checked='true'] {
        background: color-mix(in srgb, var(--accent) 14%, var(--panel2));
        color: var(--accent);
        box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 34%, transparent);
    }

    .deskbar.studio-dark .db-seg-btn {
        color: #a9b2c3;
    }

    .deskbar.studio-dark .db-seg-btn:hover {
        color: #ffffff;
    }

    .deskbar.studio-dark .db-seg-btn[aria-checked='true'] {
        background: rgba(255, 255, 255, 0.16);
        color: #ffffff;
        box-shadow: none;
    }

    .deskbar.studio-dark .db-mode-seg .db-seg-btn.edit[aria-checked='true'] {
        background: var(--bloom, #f385d1);
        color: #170712;
    }

    .deskbar.studio-dark .db-mode-seg .db-seg-btn.annobtn[aria-checked='true'] {
        background: rgba(243, 133, 209, 0.18);
        color: var(--bloom, #f385d1);
        box-shadow: inset 0 0 0 1px rgba(243, 133, 209, 0.42);
    }

    .db-div {
        width: 1px;
        height: 20px;
        background: var(--border2);
        flex: none;
    }

    .deskbar.studio-dark .db-div {
        background: rgba(255, 255, 255, 0.12);
    }

    .db-pill {
        height: 32px;
        padding: 0 11px;
        border: 1px solid var(--border2);
        border-radius: 8px;
        background: var(--panel2);
        color: var(--text);
        font-family: inherit;
        font-size: 13px;
        font-weight: 500;
        display: inline-flex;
        align-items: center;
        gap: 6px;
        cursor: pointer;
        white-space: nowrap;
        transition: background-color 150ms cubic-bezier(0.22, 1, 0.36, 1), border-color 150ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .db-pill:hover {
        background: var(--panel);
        border-color: var(--border);
    }

    .deskbar.studio-dark .db-pill {
        background: rgba(255, 255, 255, 0.08);
        border-color: rgba(255, 255, 255, 0.14);
        color: #eef1f6;
    }

    .deskbar.studio-dark .db-pill:hover {
        background: rgba(255, 255, 255, 0.14);
    }

    .db-pill svg,
    .db-icon svg {
        width: 16px;
        height: 16px;
        fill: none;
        stroke: currentColor;
        stroke-width: 1.75;
        stroke-linecap: round;
        stroke-linejoin: round;
        flex: none;
    }

    .db-icon {
        width: 32px;
        height: 32px;
        border: 1px solid transparent;
        border-radius: 8px;
        background: transparent;
        color: var(--dim);
        display: inline-flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
        flex: none;
        transition: background-color 150ms cubic-bezier(0.22, 1, 0.36, 1), color 150ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .db-icon:hover {
        background: var(--panel);
        color: var(--text);
    }

    .db-icon.active {
        background: var(--accent-soft);
        color: var(--accent);
    }

    .db-icon:disabled {
        opacity: 0.35;
        cursor: default;
    }

    .deskbar.studio-dark .db-icon {
        color: #b7c0d0;
    }

    .deskbar.studio-dark .db-icon:hover {
        background: rgba(255, 255, 255, 0.1);
        color: #ffffff;
    }

    .deskbar.studio-dark .db-icon.active {
        background: rgba(243, 133, 209, 0.18);
        color: var(--bloom, #f385d1);
    }

    .db-desk-wrap {
        position: relative;
        display: inline-flex;
        align-items: center;
    }

    .db-desk-mobile {
        display: none;
        position: relative;
    }

    .db-scrim {
        position: fixed;
        inset: 0;
        z-index: 48;
    }

    .db-desk-pop {
        position: absolute;
        right: 0;
        top: calc(100% + 6px);
        z-index: 50;
        width: 248px;
        padding: 6px;
        border-radius: 12px;
        border: 1px solid var(--border2);
        background: var(--panel2);
        color: var(--text);
        box-shadow: 0 14px 36px rgba(15, 23, 42, 0.2);
        display: flex;
        flex-direction: column;
        gap: 2px;
    }

    .deskbar.studio-dark .db-desk-pop {
        background: #222630;
        border-color: rgba(255, 255, 255, 0.14);
        color: #eef1f6;
    }

    .db-pop-item {
        width: 100%;
        text-align: left;
        border: 0;
        border-radius: 8px;
        background: transparent;
        color: inherit;
        padding: 8px 10px;
        display: flex;
        flex-direction: column;
        gap: 2px;
        cursor: pointer;
        transition: background-color 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .db-pop-item:hover {
        background: var(--panel);
    }

    .deskbar.studio-dark .db-pop-item:hover {
        background: rgba(255, 255, 255, 0.08);
    }

    .db-pop-item.active {
        background: var(--accent-soft);
    }

    .deskbar.studio-dark .db-pop-item.active {
        background: rgba(243, 133, 209, 0.16);
    }

    .db-pop-title {
        font-size: 13px;
        font-weight: 600;
    }

    .db-pop-desc {
        font-size: 11.5px;
        color: var(--dim);
    }

    .deskbar.studio-dark .db-pop-desc {
        color: #9da6b8;
    }

    /* Responsive compaction */
    .deskbar.compact .db-desk-seg,
    .deskbar.compact .db-status,
    .deskbar.compact .db-privacy,
    .deskbar.compact .db-div {
        display: none;
    }

    .deskbar.compact .db-desk-mobile {
        display: inline-flex;
    }

    @media (max-width: 1600px) {
        .db-status {
            display: none;
        }
    }

    @media (max-width: 1520px) {
        .db-shelf { display: none; }
        .db-desk-seg, .db-div { display: none; }
        .db-desk-mobile { display: inline-flex; }
    }
    @media (max-width: 1250px) {
        .db-privacy span, .db-btn-label, .db-qd { display: none; }
    }
    @media (max-width: 980px) {
        .db-privacy {
            display: none;
        }
    }

    @media (max-width: 880px) {
        .db-share-btn {
            padding: 0 8px;
        }
    }

    @media (max-width: 640px) {
        .db-desk-pop {
            position: fixed;
            top: calc(env(safe-area-inset-top, 0px) + 56px);
            left: 10px;
            right: 10px;
            width: auto;
            max-width: 370px;
            margin: 0 auto;
        }
    }

    @media (max-width: 600px) {
        .deskbar {
            flex-wrap: wrap;
            height: auto;
            padding: calc(env(safe-area-inset-top, 0px) + 5px) 6px 5px;
            gap: 4px 2px;
        }
        .db-left, .db-right {
            flex: 0 0 100%;
            gap: 2px;
        }
        .db-right {
            flex-wrap: wrap;
            justify-content: space-between;
        }
        .db-right :global(.anno-mode) { display: none; }
        /* r[impl app.chrome.contextual] Three mode words, the desk, a
           lens chip, History, Share and Settings must fit one 390 px row
           on a game page. The words stay; the padding goes. */
        .db-right { gap: 1px; }
        .db-mode-seg { gap: 0; }
        .db-mode-seg .db-seg-btn { padding: 0 4px; font-size: 12px; }
        .db-right > .db-pill { padding: 0 5px; }
        .db-right > .db-icon { width: 28px; }
        .db-desk-mobile .db-pill { gap: 1px; }
        .db-left .db-pill { padding: 0 5px; }
        .db-desk-mobile .db-pill { padding: 0 4px; }
        .db-title, .db-title-static {
            width: 100%;
        }
        .db-anno-note { display: none; }
        .db-flowseg {
            display: none;
        }
        .db-seg-btn {
            padding: 0 8px;
            font-size: 12.5px;
        }
        .db-pill {
            padding: 0 6px;
            font-size: 12.5px;
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .db-home,
        .db-title,
        .db-shelf,
        .db-seg-btn,
        .db-pill,
        .db-icon,
        .db-pop-item {
            transition: none;
        }
    }
</style>
