<script lang="ts">
    // DrivePicker — Google Docs / Drive-style Page & Shelf Picker over `drivepicker.svelte.lina`.
    import { fade } from 'svelte/transition';
    import { APP_NAME } from './brand.ts';
    import { desk } from './app/state/desk.svelte';
    import { ui } from './app/state/ui.svelte';
    import { deskmode } from './app/state/deskmode.gen.svelte';
    import { focusNow } from './app/cmdmenu';
    import { dialogFocus } from './app/dialogfocus';
    import { openGraph } from './app/graph';
    import { openToolPage } from './app/lens';
    import { goWorld } from './app/world';
    import { snapUrlOf } from './app/snap';
    import { pageUrl, plainClick } from './app/links';
    import { DrivePickerModel, TEMPLATES } from './ui/drivepicker.gen.svelte';

    const m = new DrivePickerModel();
</script>

{#if deskmode.driveOpen}
    <div class="dp-scrim" role="presentation" onclick={() => deskmode.closeDrive()}></div>
    <div
        class="dp-modal"
        role="dialog"
        aria-modal="true"
        aria-label="{APP_NAME} pages and shelves"
        tabindex="-1"
        data-testid="drive-picker"
        use:dialogFocus
        onkeydown={(e) => m.onKey(e)}
    >
        <div class="dp-top">
            <div class="dp-brand">
                <svg viewBox="0 0 32 32" aria-hidden="true">
                    <path d="M6.5 8.5 L16 24 L25.5 8.5" />
                    <circle cx="6.5" cy="8.5" r="3.5" />
                    <circle cx="16" cy="24" r="3.5" />
                    <circle cx="25.5" cy="8.5" r="3.5" />
                </svg>
                <span>{APP_NAME} Pages</span>
            </div>
            <div class="dp-search-wrap">
                <svg class="dp-search-ico" viewBox="0 0 16 16" aria-hidden="true">
                    <circle cx="6.8" cy="6.8" r="4.4" />
                    <path d="M10.2 10.2 L14 14" />
                </svg>
                <input
                    use:focusNow
                    class="dp-search pgq"
                    type="search"
                    placeholder="Search pages, shelves, or type a new page name"
                    aria-label="Search pages and shelves"
                    bind:value={desk.pageQuery}
                    oninput={() => { desk.pageSel = 0; }}
                />
            </div>
            <button class="dp-new-btn onaccent" onclick={() => void m.createBlank()}>
                <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3 V13 M3 8 H13" /></svg>
                <span>New page</span>
            </button>
            <button class="dp-close" aria-label="Close pages" onclick={() => deskmode.closeDrive()}>
                <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 4 L12 12 M12 4 L4 12" /></svg>
            </button>
        </div>

        <div class="dp-body">
            <nav class="dp-rail" aria-label="Page collections">
                <button
                    class="dp-nav"
                    class:active={!m.isSearching && deskmode.driveSection === 'recent'}
                    onclick={() => m.pickSection('recent')}
                >
                    <svg viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="5.8" /><path d="M8 4.6 V8 L10.4 9.6" /></svg>
                    <span>Recent</span>
                </button>
                <button
                    class="dp-nav"
                    class:active={!m.isSearching && deskmode.driveSection === 'all'}
                    onclick={() => m.pickSection('all')}
                >
                    <svg viewBox="0 0 16 16" aria-hidden="true"><rect x="2.6" y="2.4" width="10.8" height="11.2" rx="1.6" /><path d="M5.2 6 H10.8 M5.2 8.6 H10.8 M5.2 11.2 H8.6" /></svg>
                    <span>All pages</span>
                    <span class="dp-count">{desk.pageList.length}</span>
                </button>
                <button
                    class="dp-nav"
                    class:active={!m.isSearching && deskmode.driveSection === 'templates'}
                    onclick={() => m.pickSection('templates')}
                >
                    <svg viewBox="0 0 16 16" aria-hidden="true"><rect x="2.4" y="2.4" width="5" height="5" rx="1" /><rect x="8.6" y="2.4" width="5" height="5" rx="1" /><rect x="2.4" y="8.6" width="5" height="5" rx="1" /><rect x="8.6" y="8.6" width="5" height="5" rx="1" /></svg>
                    <span>Templates</span>
                </button>

                <div class="dp-rail-head">Shelves</div>
                <div class="dp-shelves">
                    {#each m.shelves as s (s.key)}
                        <button
                            class="dp-nav"
                            class:active={!m.isSearching && deskmode.driveSection === 'shelves' && deskmode.driveShelf === s.key}
                            onclick={() => m.pickSection('shelves', s.key)}
                        >
                            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2 4.5 A1.3 1.3 0 0 1 3.3 3.2 H6.2 L7.6 4.8 H12.7 A1.3 1.3 0 0 1 14 6.1 V11.7 A1.3 1.3 0 0 1 12.7 13 H3.3 A1.3 1.3 0 0 1 2 11.7 Z" /></svg>
                            <span class="dp-nav-label">{s.label}</span>
                            <span class="dp-count">{s.count}</span>
                        </button>
                    {/each}
                </div>

                <div class="dp-rail-foot">
                    <button
                        class="dp-nav dp-util"
                        onclick={() => {
                            deskmode.closeDrive();
                            void openGraph();
                        }}
                    >
                        <svg viewBox="0 0 16 16" aria-hidden="true"><circle cx="4" cy="4.2" r="1.7" /><circle cx="12" cy="3.6" r="1.7" /><circle cx="8" cy="11.6" r="1.7" /><path d="M5.4 5.2 L7.2 10 M10.8 4.8 L8.8 10" /></svg>
                        <span>Link graph</span>
                    </button>
                    {#if !ui.readMode}
                        <button
                            class="dp-nav dp-util"
                            onclick={() => {
                                deskmode.closeDrive();
                                openToolPage();
                            }}
                        >
                            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 4.5 H13 M3 8 H13 M3 11.5 H13" /></svg>
                            <span>Toolbar layout</span>
                        </button>
                        <button
                            class="dp-nav dp-util"
                            onclick={() => {
                                deskmode.closeDrive();
                                goWorld();
                            }}
                        >
                            <svg viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="5.8" /><path d="M2.4 8 H13.6 M8 2.2 C6 4.4 6 11.6 8 13.8 C10 11.6 10 4.4 8 2.2 Z" /></svg>
                            <span>World map</span>
                        </button>
                    {/if}
                </div>
            </nav>

            <section class="dp-main" aria-label={m.heading}>
                <div class="dp-main-head">
                    <h2>{m.heading}</h2>
                    {#if desk.pageNewOk}
                        <button class="dp-create-q" onclick={() => m.createQuery()}>
                            Create "{desk.pageQuery.trim()}"
                        </button>
                    {/if}
                </div>

                {#if !m.isSearching && deskmode.driveSection === 'templates'}
                    <div class="dp-templates">
                        {#each TEMPLATES as t (t.id)}
                            <button class="dp-tpl-card" onclick={() => void m.createTemplate(t)}>
                                <span class="dp-tpl-desk">{t.desk === 'ide' ? 'IDE' : t.desk}</span>
                                <span class="dp-tpl-name">{t.name}</span>
                                <span class="dp-tpl-desc">{t.desc}</span>
                            </button>
                        {/each}
                    </div>
                {:else}
                    <ul class="dp-list">
                        {#each m.rows as p (p.id)}
                            {@const snap = snapUrlOf(p.id)}
                            <li>
                                <a
                                    class="dp-row pgrow"
                                    href={pageUrl(p.name)}
                                    class:cur={p.id === desk.pageId}
                                    class:sel={p.id === desk.pageSelId}
                                    onclick={(e) => {
                                        if (!plainClick(e)) return;
                                        e.preventDefault();
                                        void m.openPage(p.id);
                                    }}
                                >
                                    <span class="dp-thumb">
                                        {#if snap}
                                            <img src={snap} alt="" loading="lazy" in:fade={{ duration: 160 }} />
                                        {:else}
                                            <svg viewBox="0 0 24 24" aria-hidden="true">
                                                <rect x="4" y="3" width="16" height="18" rx="2.5" />
                                                <path d="M8 8.5 H16 M8 12 H16 M8 15.5 H13" />
                                            </svg>
                                        {/if}
                                    </span>
                                    <span class="dp-meta">
                                        <span class="dp-name">{@html p.html}</span>
                                        <span class="dp-sub">{m.shelfLabelFor(p.name)} · {m.displaySlug(p.name)}</span>
                                    </span>
                                    {#if p.id === desk.pageId}
                                        <span class="dp-cur-mark">Open</span>
                                    {/if}
                                </a>
                            </li>
                        {:else}
                            <li class="dp-empty">No matching pages found.</li>
                        {/each}
                    </ul>
                {/if}
            </section>
        </div>
    </div>
{/if}

<style>
    .dp-scrim {
        position: fixed;
        inset: 0;
        z-index: 60;
        background: rgba(15, 18, 26, 0.36);
        backdrop-filter: blur(3px);
    }

    .dp-modal {
        position: fixed;
        top: 50%;
        left: 50%;
        transform: translate(-50%, -50%);
        z-index: 62;
        width: min(860px, calc(100vw - 28px));
        height: min(600px, calc(100dvh - 48px));
        background: var(--panel2, #ffffff);
        color: var(--text);
        border: 1px solid var(--border2);
        border-radius: 16px;
        box-shadow: 0 24px 64px rgba(15, 23, 42, 0.24);
        display: flex;
        flex-direction: column;
        overflow: hidden;
        font-family: -apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Inter', system-ui, sans-serif;
    }

    .dp-top {
        display: flex;
        align-items: center;
        gap: 10px;
        padding: 12px 16px;
        border-bottom: 1px solid var(--border2);
        background: var(--panel2);
    }

    .dp-brand {
        display: inline-flex;
        align-items: center;
        gap: 8px;
        font-size: 14.5px;
        font-weight: 600;
        letter-spacing: -0.015em;
        white-space: nowrap;
    }

    .dp-brand svg {
        width: 22px;
        height: 22px;
    }

    .dp-brand svg path {
        fill: none;
        stroke: var(--accent);
        stroke-width: 3;
        stroke-linecap: round;
        stroke-linejoin: round;
    }

    .dp-brand svg circle {
        fill: var(--accent);
        stroke: none;
    }

    .dp-search-wrap {
        flex: 1 1 auto;
        position: relative;
        display: flex;
        align-items: center;
    }

    .dp-search-ico {
        position: absolute;
        left: 11px;
        width: 15px;
        height: 15px;
        fill: none;
        stroke: var(--dim);
        stroke-width: 1.8;
        stroke-linecap: round;
        pointer-events: none;
    }

    .dp-search {
        width: 100%;
        height: 36px;
        padding: 0 12px 0 34px;
        border: 1px solid var(--border2);
        border-radius: 9px;
        background: var(--panel);
        color: var(--text);
        font-family: inherit;
        font-size: 13.5px;
        box-sizing: border-box;
        transition: border-color 150ms cubic-bezier(0.22, 1, 0.36, 1), background-color 150ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .dp-search:focus {
        outline: none;
        background: var(--panel2);
        border-color: var(--accent);
    }

    .dp-new-btn {
        height: 36px;
        padding: 0 14px;
        border: 0;
        border-radius: 9px;
        background: var(--accent-fill, var(--accent));
        color: var(--on-accent, #ffffff);
        font-family: inherit;
        font-size: 13px;
        font-weight: 600;
        display: inline-flex;
        align-items: center;
        gap: 6px;
        cursor: pointer;
        white-space: nowrap;
        transition: background-color 150ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .dp-new-btn:hover {
        background: var(--accent-hi);
    }

    .dp-new-btn svg,
    .dp-close svg {
        width: 15px;
        height: 15px;
        fill: none;
        stroke: currentColor;
        stroke-width: 2;
        stroke-linecap: round;
    }

    .dp-close {
        width: 34px;
        height: 34px;
        border: 0;
        border-radius: 8px;
        background: transparent;
        color: var(--dim);
        display: inline-flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
        transition: background-color 140ms cubic-bezier(0.22, 1, 0.36, 1), color 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .dp-close:hover {
        background: var(--panel);
        color: var(--text);
    }

    .dp-body {
        flex: 1 1 auto;
        min-height: 0;
        display: grid;
        grid-template-columns: 212px minmax(0, 1fr);
    }

    .dp-rail {
        border-right: 1px solid var(--border2);
        background: var(--panel);
        padding: 12px 10px;
        display: flex;
        flex-direction: column;
        gap: 3px;
        overflow-y: auto;
    }

    .dp-rail-head {
        margin: 12px 10px 4px;
        font-size: 12px;
        font-weight: 600;
        color: var(--dim);
    }

    .dp-shelves {
        display: flex;
        flex-direction: column;
        gap: 2px;
    }

    .dp-rail-foot {
        margin-top: auto;
        padding-top: 10px;
        border-top: 1px solid var(--border2);
        display: flex;
        flex-direction: column;
        gap: 2px;
    }

    .dp-nav {
        width: 100%;
        height: 34px;
        padding: 0 10px;
        border: 0;
        border-radius: 8px;
        background: transparent;
        color: var(--text);
        font-family: inherit;
        font-size: 13px;
        font-weight: 500;
        display: flex;
        align-items: center;
        gap: 8px;
        cursor: pointer;
        text-align: left;
        transition: background-color 140ms cubic-bezier(0.22, 1, 0.36, 1), color 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .dp-nav:hover {
        background: var(--input);
    }

    .dp-nav.active {
        background: var(--accent-soft);
        color: var(--accent);
        font-weight: 600;
    }

    .dp-nav svg {
        width: 15px;
        height: 15px;
        fill: none;
        stroke: currentColor;
        stroke-width: 1.7;
        stroke-linecap: round;
        stroke-linejoin: round;
        flex: none;
    }

    .dp-nav-label {
        flex: 1 1 auto;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .dp-count {
        margin-left: auto;
        font-size: 12px;
        color: var(--dim);
        font-variant-numeric: tabular-nums;
    }

    .dp-util {
        color: var(--dim);
        font-size: 12.5px;
    }

    .dp-main {
        display: flex;
        flex-direction: column;
        min-height: 0;
        padding: 14px 18px;
        overflow-y: auto;
    }

    .dp-main-head {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 10px;
        margin-bottom: 12px;
    }

    .dp-main-head h2 {
        margin: 0;
        font-size: 15px;
        font-weight: 600;
        letter-spacing: -0.015em;
    }

    .dp-create-q {
        height: 30px;
        padding: 0 11px;
        border: 1px solid var(--accent);
        border-radius: 8px;
        background: var(--accent-soft);
        color: var(--accent);
        font-family: inherit;
        font-size: 12.5px;
        font-weight: 600;
        cursor: pointer;
    }

    .dp-list {
        list-style: none;
        margin: 0;
        padding: 0;
        display: flex;
        flex-direction: column;
        gap: 4px;
    }

    .dp-row {
        display: flex;
        align-items: center;
        gap: 12px;
        padding: 8px 10px;
        border-radius: 10px;
        border: 1px solid transparent;
        text-decoration: none;
        color: var(--text);
        transition: background-color 140ms cubic-bezier(0.22, 1, 0.36, 1), border-color 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .dp-row:hover {
        background: var(--panel);
    }

    /* The row Enter opens wears the strong highlight. The page already
       open gets only a thin bar: when it wore the accent fill, it looked
       selected while Enter opened the top search match (classroom dogfood
       2026-12-10, the TA's picker). */
    .dp-row.cur {
        box-shadow: inset 3px 0 0 var(--accent);
    }

    .dp-row.sel {
        background: var(--accent-soft);
        border-color: color-mix(in srgb, var(--accent) 28%, transparent);
    }

    .dp-thumb {
        width: 44px;
        height: 32px;
        border-radius: 6px;
        border: 1px solid var(--border2);
        background: var(--panel);
        display: inline-flex;
        align-items: center;
        justify-content: center;
        overflow: hidden;
        flex: none;
        color: var(--dim);
    }

    .dp-thumb img {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }

    .dp-thumb svg {
        width: 18px;
        height: 18px;
        fill: none;
        stroke: currentColor;
        stroke-width: 1.6;
        stroke-linecap: round;
    }

    .dp-meta {
        flex: 1 1 auto;
        min-width: 0;
        display: flex;
        flex-direction: column;
        gap: 2px;
    }

    .dp-name {
        font-size: 13.5px;
        font-weight: 600;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .dp-sub {
        font-size: 12px;
        color: var(--dim);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .dp-cur-mark {
        font-size: 12px;
        font-weight: 600;
        color: var(--accent);
        flex: none;
    }

    .dp-empty {
        padding: 36px 12px;
        text-align: center;
        color: var(--dim);
        font-size: 13.5px;
    }

    .dp-templates {
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 12px;
    }

    .dp-tpl-card {
        text-align: left;
        padding: 16px;
        border: 1px solid var(--border2);
        border-radius: 12px;
        background: var(--panel);
        color: var(--text);
        display: flex;
        flex-direction: column;
        gap: 6px;
        cursor: pointer;
        transition: border-color 150ms cubic-bezier(0.22, 1, 0.36, 1), background-color 150ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .dp-tpl-card:hover {
        border-color: var(--accent);
        background: var(--panel2);
    }

    .dp-tpl-desk {
        font-size: 12px;
        font-weight: 600;
        color: var(--accent);
        text-transform: capitalize;
    }

    .dp-tpl-name {
        font-size: 14.5px;
        font-weight: 600;
    }

    .dp-tpl-desc {
        font-size: 12.5px;
        color: var(--dim);
        line-height: 1.4;
    }

    @media (max-width: 660px) {
        .dp-modal {
            width: calc(100vw - 16px);
            height: calc(100dvh - 24px);
            border-radius: 14px;
        }
        .dp-brand span {
            display: none;
        }
        .dp-new-btn span {
            display: none;
        }
        .dp-body {
            grid-template-columns: 1fr;
            grid-template-rows: auto minmax(0, 1fr);
        }
        .dp-rail {
            border-right: 0;
            border-bottom: 1px solid var(--border2);
            flex-direction: row;
            overflow-x: auto;
            padding: 8px;
            gap: 4px;
        }
        .dp-rail-head,
        .dp-rail-foot,
        .dp-shelves {
            display: none;
        }
        .dp-nav {
            width: auto;
            white-space: nowrap;
        }
        .dp-templates {
            grid-template-columns: 1fr;
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .dp-search,
        .dp-new-btn,
        .dp-close,
        .dp-nav,
        .dp-row,
        .dp-tpl-card {
            transition: none;
        }
    }
</style>
