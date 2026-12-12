<script lang="ts">
    // ReadBar — thin Svelte 5 view over `host/web/memex/ui/readbar.svelte.lina`.
    // r[impl app.read.bar] r[impl app.read.status] r[impl app.read.status-page]
    import { APP_NAME } from './brand.ts';
    import { desk } from './app/state/desk.svelte';
    import { ui } from './app/state/ui.svelte';
    import { net } from './app/state/net.svelte';
    import { play } from './app/state/play.svelte';
    import { pageTrail } from './app/navigate.svelte';
    import { runCommand } from './app/commands';
    import { openCmdMenu } from './app/cmdmenu';
    import { enterEdit, setFlowView } from './app/readmode';
    import { enterPresent, openSpeakerNotes } from './app/presentmode';
    import { sharePage, addToProfile, copyVersionLink, copyAssignLink } from './app/sharepage';
    import Breadcrumbs from './Breadcrumbs.svelte';
    import QuickdialDock from './QuickdialDock.gen.svelte';
    import { openPageNamed } from './app/pages';
    import { ReadBarModel } from './ui/readbar.gen.svelte';
    import AnnoLayers from './AnnoLayers.svelte';

    const m = new ReadBarModel();
    const selectAll = (el: HTMLInputElement) => m.selectAll(el);
</script>

<nav class="readbar" aria-label="reading bar" class:phone={ui.mobile} bind:clientWidth={m.barW}>
    <!-- r[impl app.chrome.mark] The trail mark: two records tied through
         a third, the V of the name (vannevar/public/favicon.svg). It
         opens the front page. -->
    <button class="rb icon rbmark" title="{APP_NAME} — the front page" aria-label="{APP_NAME} front page" onclick={() => void openPageNamed('welcome')}>
        <svg viewBox="0 0 32 32" aria-hidden="true"
            ><path d="M6.5 8.5 L16 24 L25.5 8.5" /><circle cx="6.5" cy="8.5" r="3.6" /><circle cx="16" cy="24" r="3.6" /><circle cx="25.5" cy="8.5" r="3.6" /></svg
        >
    </button>
    {#if pageTrail.length}
        <button class="rb icon" title="back a page" aria-label="Back" onclick={() => runCommand('page.back')}>
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M9.8 3 L4.8 8 L9.8 13" /></svg>
        </button>
    {/if}
    <div class="rbhead">
        <Breadcrumbs current={desk.pageLabelCur} narrow={m.narrowBar} />
        {#if m.statusLine}<div class="rbstatus" role="status" title={m.statusLine}>{#if net.joinLine}<span class="joinpulse" aria-hidden="true"></span>{/if}{#if m.fromPage}<span class="rbfrom" title="this text comes from the page, not from {APP_NAME}">page</span> {/if}{m.statusLine}</div>{/if}
    </div>
    {#if m.viewSwitch}
        <div class="rbview" role="radiogroup" aria-label="Page view" tabindex="-1" onkeydown={(e) => m.viewKey(e)}>
            <button
                class="rb seg"
                role="radio"
                data-view="column"
                aria-checked={!m.sheet}
                tabindex={m.sheet ? -1 : 0}
                aria-label="Column view"
                title="Column view — the page as one column, in reading order"
                onclick={() => setFlowView('column')}
            >
                <svg viewBox="0 0 16 16" aria-hidden="true"
                    ><rect x="3.5" y="2" width="9" height="3" rx="0.8" /><rect x="3.5" y="6.5" width="9" height="3" rx="0.8" /><rect x="3.5" y="11" width="9" height="3" rx="0.8" /></svg
                ><span class="rblabel">Column</span>
            </button>
            <button
                class="rb seg"
                role="radio"
                data-view="sheet"
                aria-checked={m.sheet}
                tabindex={m.sheet ? 0 : -1}
                aria-label="Sheet view"
                title="Sheet view — the page as its author laid it out"
                onclick={() => setFlowView('sheet')}
            >
                <svg viewBox="0 0 16 16" aria-hidden="true"
                    ><rect class="page" x="1.8" y="1.8" width="12.4" height="12.4" rx="1.2" /><rect x="3.6" y="3.6" width="4.6" height="3.4" rx="0.5" /><rect x="9.4" y="5.2" width="3" height="5" rx="0.5" /><rect x="4.4" y="9" width="4" height="3.2" rx="0.5" /></svg
                ><span class="rblabel">Sheet</span>
            </button>
        </div>
    {/if}
    {#if play.replay}
        <button
            class="rb icon"
            aria-pressed={play.tapeMuted}
            aria-label="Mute"
            title={play.tapeMuted ? 'unmute the page' : 'mute the page'}
            onclick={() => runCommand('tape.mute')}
        >
            <svg viewBox="0 0 16 16" aria-hidden="true"
                ><path class="fill" d="M2.4 6 L5.4 6 L9.8 2.2 L9.8 13.8 L5.4 10 L2.4 10 Z" />{#if play.tapeMuted}<path d="M11.3 6 L14.6 10 M14.6 6 L11.3 10" />{:else}<path d="M11.4 6.2 C12.4 7.1 12.4 8.9 11.4 9.8 M13.2 4.4 C14.8 6 14.8 10 13.2 11.6" />{/if}</svg
            >
        </button>
    {/if}
    <AnnoLayers from="read" />

    <!-- r[impl app.share.button] -->
    <div class="rbshare">
        <button
            class="rb icon"
            title="share this page — send the link, a link to this version, or add it to your profile"
            aria-label="Share"
            aria-haspopup="menu"
            aria-expanded={m.shareOpen}
            onclick={() => {
                m.versionLink = null;
                m.shareOpen = !m.shareOpen;
            }}
        >
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 10.5 V2 M4.8 5 L8 1.8 L11.2 5" /><path d="M3.5 7.5 V13.5 H12.5 V7.5" /></svg>
        </button>
        {#if m.shareOpen}
            <div class="rbscrim" role="presentation" onclick={() => (m.shareOpen = false)}></div>
            <div class="rbmenu" role="menu" aria-label="Share" tabindex="-1" onkeydown={(e) => e.key === 'Escape' && (m.shareOpen = false)}>
                <button
                    class="rbitem"
                    role="menuitem"
                    onclick={() => {
                        m.shareOpen = false;
                        void sharePage();
                    }}>{m.canNativeShare ? 'Share link…' : 'Copy link'}</button
                >
                <!-- r[impl app.share.version] -->
                <button
                    class="rbitem"
                    role="menuitem"
                    onclick={async () => {
                        m.shareOpen = false;
                        m.versionLink = await copyVersionLink();
                    }}>Copy link to this version</button
                >
                <!-- r[impl app.share.assign] -->
                <button
                    class="rbitem"
                    role="menuitem"
                    onclick={async () => {
                        m.shareOpen = false;
                        const l = await copyAssignLink();
                        m.versionLink = l && { ...l, assign: true };
                    }}>Assign as homework</button
                >
                <button
                    class="rbitem"
                    role="menuitem"
                    onclick={() => {
                        m.shareOpen = false;
                        void addToProfile();
                    }}>Add to my profile</button
                >
            </div>
        {/if}
        {#if m.versionLink}
            <div class="rbscrim" role="presentation" onclick={() => (m.versionLink = null)}></div>
            <div class="rbmenu rbpin" role="dialog" aria-label={m.versionLink.assign ? 'Homework link' : 'Link to this version'} tabindex="-1" onkeydown={(e) => e.key === 'Escape' && (m.versionLink = null)}>
                <label class="rbpinhead">
                    <span>{m.versionLink.assign ? 'Homework link' : 'Link to this version'}{m.versionLink.copied ? ' — copied' : ' — select it and copy'}</span>
                    <input class="rbpinlink" readonly value={m.versionLink.url} use:selectAll onfocus={(e) => e.currentTarget.select()} />
                </label>
                {#if m.versionLink.assign}
                    <p class="rbpinnote">Send it to your students. It asks each one once, then makes their own copy of this page. The copy takes your later edits, a changed test too, and you can open it live.</p>
                {:else}
                    <p class="rbpinnote">It opens this version of the page, also after the page changes. It opens only while the page keeps its history.</p>
                {/if}
                <button class="rbitem rbpindone" onclick={() => (m.versionLink = null)}>Done</button>
            </div>
        {/if}
    </div>
    <!-- On a narrow phone Pages and ☰ fold into this one button, so the
         title stays readable (readbar CSS below swaps them). -->
    <div class="rbmore">
        <button
            class="rb icon"
            title="pages and the menu"
            aria-label="Pages and menu"
            aria-haspopup="menu"
            aria-expanded={m.moreOpen}
            onclick={() => (m.moreOpen = !m.moreOpen)}
        >
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2.5 4 H13.5 M2.5 8 H13.5 M2.5 12 H13.5" /></svg>
        </button>
        {#if m.moreOpen}
            <div class="rbscrim" role="presentation" onclick={() => (m.moreOpen = false)}></div>
            <div class="rbmenu" role="menu" aria-label="Pages and menu" tabindex="-1" onkeydown={(e) => e.key === 'Escape' && (m.moreOpen = false)}>
                <button
                    class="rbitem"
                    role="menuitem"
                    onclick={() => {
                        m.moreOpen = false;
                        runCommand('page.switcher');
                    }}>Pages — browse and search</button
                >
                <button
                    class="rbitem"
                    role="menuitem"
                    onclick={() => {
                        m.moreOpen = false;
                        openCmdMenu(null);
                    }}>All commands</button
                >
            </div>
        {/if}
    </div>
    <button class="rb pgbtn rbwide" title="pages — browse and search every page" aria-label="Pages" onclick={() => runCommand('page.switcher')}>
        <svg viewBox="0 0 16 16" aria-hidden="true"><circle cx="6.8" cy="6.8" r="4.3" /><path d="M10 10 L14 14" /></svg>
        <span class="rblabel">Pages</span>
    </button>
    <button
        class="rb icon rbwide"
        title="the menu — every command · or press Space"
        aria-label="Menu"
        onclick={() => (ui.cmdMenu ? (ui.cmdMenu = null) : openCmdMenu(null))}
    >
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2.5 4 H13.5 M2.5 8 H13.5 M2.5 12 H13.5" /></svg>
    </button>
    {#if m.hasSlides}
        <button class="rb pgbtn" title="present this deck fullscreen (F5)" aria-label="Present" onclick={() => void enterPresent(0)}>
            <svg viewBox="0 0 16 16" aria-hidden="true"><path class="fill" d="M4.2 3.2 L12.8 8 L4.2 12.8 Z" /></svg>
            <span class="rblabel">Present</span>
        </button>
        <button class="rb pgbtn rbwide" title="open synced speaker notes for phone or 2nd screen (?mode=speaker)" aria-label="Speaker Notes" onclick={() => openSpeakerNotes()}>
            <svg viewBox="0 0 16 16" aria-hidden="true"><rect x="2.5" y="2.5" width="11" height="11" rx="1.5" /><path d="M5 6 H11 M5 9 H11 M5 11.5 H8.5" /></svg>
            <span class="rblabel">Speaker Notes</span>
        </button>
    {/if}
    {#if m.canEdit}
        <button class="rb edit onaccent" title="edit this page — the tools come back" aria-label="Edit" onclick={() => enterEdit()}>
            <svg viewBox="0 0 16 16" aria-hidden="true"><path class="fill" d="M10.6 1.9 L14.1 5.4 L6.2 13.3 L2.2 14.8 L3.7 10.8 Z" /></svg>
            <span class="edlabel">Edit</span>
        </button>
    {/if}
    <QuickdialDock inline={true} />
</nav>

<style>
    .readbar {
        order: -1;
        flex: none;
        display: flex;
        align-items: center;
        gap: 4px;
        min-height: 48px;
        box-sizing: border-box;
        padding: calc(env(safe-area-inset-top, 0px) + 2px) 8px 2px;
        background: var(--chrome-bg, var(--panel));
        border-bottom: 1px solid var(--border2);
        /* the brand's band along the top edge */
        box-shadow: inset 0 3px 0 var(--band);
        color: var(--text);
        font: 14px/1.2 system-ui, sans-serif;
        z-index: 12;
    }
    .rbhead {
        flex: 1 1 auto;
        min-width: 0;
        margin: 0 4px;
    }
    /* A link still coming up: a pulse the compositor animates, so it
       keeps moving even while the page's main thread is busy. */
    .joinpulse {
        display: inline-block;
        width: 7px;
        height: 7px;
        margin-right: 5px;
        border-radius: 50%;
        background: var(--accent);
        vertical-align: 1px;
        animation: joinpulse 1.2s ease-in-out infinite;
    }
    @keyframes joinpulse {
        50% {
            opacity: 0.25;
            transform: scale(0.7);
        }
    }
    @media (prefers-reduced-motion: reduce) {
        .joinpulse {
            animation: none;
        }
    }
    .rbfrom {
        display: inline-block;
        padding: 0 4px;
        margin-right: 2px;
        border: 1px solid var(--border2);
        border-radius: 3px;
        font-size: 11px;
        font-style: normal;
        color: var(--fg, inherit);
    }
    .rbstatus {
        font: 12px/1.3 system-ui, sans-serif;
        color: var(--dim);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }
    .rb {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 6px;
        min-width: 40px;
        min-height: 40px;
        padding: 0 10px;
        border: 1px solid transparent;
        border-radius: 8px;
        background: none;
        color: inherit;
        font: inherit;
        cursor: pointer;
    }
    .phone .rb {
        min-width: 44px;
        min-height: 44px;
    }
    .rb.icon {
        padding: 0;
    }
    .rb:hover {
        background: var(--panel2, rgba(0, 0, 0, 0.05));
    }
    .rb svg {
        width: 18px;
        height: 18px;
        flex: none;
        fill: none;
        stroke: currentColor;
        stroke-width: 1.6;
        stroke-linecap: round;
        stroke-linejoin: round;
    }
    .rb svg .fill {
        fill: currentColor;
        stroke: none;
    }
    .rbview {
        display: inline-flex;
        border: 1px solid var(--border2);
        border-radius: 10px;
        padding: 1px;
        gap: 1px;
    }
    .rb.seg {
        border-radius: 8px;
        padding: 0 8px;
    }
    .rb.seg svg rect {
        fill: currentColor;
        stroke: none;
        opacity: 0.85;
    }
    .rb.seg svg rect.page {
        fill: none;
        stroke: currentColor;
        stroke-width: 1.2;
        opacity: 1;
    }
    .rb.seg[aria-checked='true'] {
        background: var(--accent-soft, rgba(60, 110, 220, 0.14));
        border-color: var(--accent);
        /* the label in --text: --accent on the tint read 4.2:1 (WCAG AA
           wants 4.5); the accent border and tint carry the choice */
        color: var(--text);
        font-weight: 600;
    }
    /* The bar's one main action, in the brand fill. */
    .rb.edit {
        border-color: var(--accent-fill);
        background: var(--accent-fill);
        color: var(--on-accent);
        font-weight: 600;
        transition: background-color 160ms cubic-bezier(0.22, 1, 0.36, 1);
    }
    .rb.edit:hover {
        background: var(--accent-hi);
        border-color: var(--accent-hi);
    }
    .rbmark svg {
        width: 24px;
        height: 24px;
    }
    .rbmark svg path {
        fill: none;
        stroke: var(--accent);
        stroke-width: 3;
    }
    .rbmark svg circle {
        fill: var(--accent);
        stroke: none;
    }
    @media (prefers-reduced-motion: reduce) {
        .rb.edit {
            transition: none;
        }
    }
    /* Labels where the width allows; a narrow phone keeps the icons,
       each with its accessible name and a tooltip. */
    @media (max-width: 479px) {
        .rblabel {
            display: none;
        }
        .rb.seg {
            padding: 0;
        }
    }
    @media (max-width: 400px) {
        .edlabel {
            display: none;
        }
    }
    .rbshare,
    .rbmore {
        position: relative;
    }
    .rbmore {
        display: none;
    }
    @media (max-width: 420px) {
        .rbmore {
            display: block;
        }
        .rb.rbwide {
            display: none;
        }
    }
    .rbscrim {
        position: fixed;
        inset: 0;
        z-index: 40;
    }
    .rbmenu {
        position: absolute;
        right: 0;
        top: calc(100% + 4px);
        z-index: 41;
        display: flex;
        flex-direction: column;
        min-width: 190px;
        padding: 4px;
        border: 1px solid var(--border2);
        border-radius: 10px;
        background: var(--bg, #fff);
        box-shadow: 0 6px 20px var(--shadow, rgba(0, 0, 0, 0.18));
    }
    .rbitem {
        min-height: 44px;
        padding: 0 12px;
        border: none;
        border-radius: 8px;
        background: none;
        color: var(--text);
        font: 15px/1.2 system-ui, sans-serif;
        text-align: left;
        cursor: pointer;
    }
    .rbitem:hover,
    .rbitem:focus-visible {
        background: var(--panel2, rgba(0, 0, 0, 0.05));
        outline: none;
    }
    /* The link to this version: a field the reader can select, since a
       browser may refuse the clipboard. */
    .rbpin {
        width: min(380px, calc(100vw - 32px));
        box-sizing: border-box;
        gap: 6px;
        padding: 10px;
    }
    .rbpinhead {
        display: flex;
        flex-direction: column;
        gap: 6px;
        color: var(--text);
        font: 600 13px/1.3 system-ui, sans-serif;
    }
    .rbpinlink {
        box-sizing: border-box;
        width: 100%;
        min-height: 36px;
        padding: 4px 8px;
        border: 1px solid var(--border2);
        border-radius: 6px;
        background: var(--panel2, rgba(0, 0, 0, 0.04));
        color: var(--text);
        font: 12px/1.3 ui-monospace, monospace;
    }
    .rbpinnote {
        margin: 0;
        color: var(--text);
        opacity: 0.72;
        font: 13px/1.35 system-ui, sans-serif;
    }
    .rbpindone {
        align-self: flex-end;
    }
    @media (max-width: 479px) {
        .rbpin {
            position: fixed;
            left: 16px;
            right: 16px;
            top: calc(env(safe-area-inset-top, 0px) + 54px);
            width: auto;
        }
        /* iOS zooms into a field under 16px on focus */
        .rbpinlink {
            font-size: 16px;
        }
    }
</style>
