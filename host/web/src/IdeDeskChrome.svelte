<script lang="ts">
    // IdeDeskChrome — monochrome IDE Desk chrome over `idedesk.svelte.lina`:
    // Collapsible left card/section outline + collapsible bottom checks/diagnostics strip.
    import { ui } from './app/state/ui.svelte';
    import { ide } from './app/state/ide.svelte';
    import { app } from './app/state/app.svelte';
    import { deskmode } from './app/state/deskmode.gen.svelte';
    import { IdeDeskModel } from './ui/idedesk.gen.svelte';

    const m = new IdeDeskModel();
    // The strip's height, so a phone's outline drawer can stop above it.
    let stripH = $state(37);
</script>

<!-- Collapsible left Card & Symbol Outline -->
{#if deskmode.ideOutlineOpen}
    <aside class="ide-outline" aria-label="Card and symbol outline" data-testid="ide-outline" style:--ide-strip-h="{stripH}px">
        <header class="ide-head">
            <span>Outline</span>
            <span class="ide-badge">{m.cards.length}</span>
            <button class="ide-min" title="Collapse outline" aria-label="Collapse outline" onclick={() => m.toggleOutline()}>
                <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M10 3.5 L5.5 8 L10 12.5" /></svg>
            </button>
        </header>

        <div class="ide-scroll">
            <div class="ide-sec-label">Cards</div>
            <ul class="ide-list">
                {#each m.cards as c (c.id)}
                    <li>
                        <button
                            class="ide-item"
                            class:active={c.active}
                            title={c.title}
                            onclick={() => m.jumpCard(c.id)}
                        >
                            <span class="ide-kind">{c.kind}</span>
                            <span class="ide-name">{c.title}</span>
                            <span class="ide-lines">{c.lines}L</span>
                        </button>
                    </li>
                {:else}
                    <li class="ide-empty">No cards on this page yet.</li>
                {/each}
            </ul>

            {#if ui.tocEntries.length}
                <div class="ide-sec-label">Sections</div>
                <ul class="ide-list">
                    {#each ui.tocEntries as t (t.key)}
                        <li>
                            <button class="ide-item ide-toc" onclick={() => m.jumpToc(t)}>
                                <span class="ide-name">{t.label}</span>
                            </button>
                        </li>
                    {/each}
                </ul>
            {/if}
        </div>

        <footer class="ide-foot">
            {#if !ui.readMode && !ui.editLocked}
                <button class="ide-foot-btn" onclick={() => m.addCodeCard()}>+ Code card</button>
            {/if}
            <button class="ide-foot-btn ide-cmd" onclick={() => m.openPalette()}>⌘K</button>
        </footer>
    </aside>
{:else}
    <button
        class="ide-outline-tab"
        title="Expand outline"
        aria-label="Expand outline"
        onclick={() => m.toggleOutline()}
    >
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M6 3.5 L10.5 8 L6 12.5" /></svg>
        <span>Outline</span>
    </button>
{/if}

<!-- Collapsible bottom Checks & Diagnostics strip -->
<section
    class="ide-bottom"
    class:expanded={deskmode.ideChecksOpen}
    class:shifted={deskmode.ideOutlineOpen}
    aria-label="Checks and diagnostics"
    data-testid="ide-checks-strip"
    bind:offsetHeight={stripH}
>
    <div class="ide-bar">
        <button class="ide-toggle-btn" aria-expanded={deskmode.ideChecksOpen} onclick={() => m.toggleChecks()}>
            <span class="ide-dot" class:err={m.hasError || m.failed > 0} class:ok={!m.hasError && m.failed === 0}></span>
            <span class="ide-bar-title">
                {#if m.hasError}
                    Diagnostic: {m.errorFirstLine}
                {:else if m.checks.length}
                    Checks: {m.passed}/{m.checks.length} passed{m.failed > 0 ? ` (${m.failed} failed)` : ''}
                {:else}
                    Checks & Diagnostics · Ready
                {/if}
            </span>
        </button>

        <div class="ide-bar-actions">
            <button class="ide-act" title="Run checks on this page" onclick={() => m.runChecks()}>Run checks</button>
            <button class="ide-act" title="Toggle console (`)" onclick={() => m.openConsole()}>Console</button>
            <button class="ide-act ide-cmd" title="Command palette (⌘K)" onclick={() => m.openPalette()}>⌘K</button>
            <button class="ide-min" aria-label={deskmode.ideChecksOpen ? 'Collapse diagnostics' : 'Expand diagnostics'} onclick={() => m.toggleChecks()}>
                <svg viewBox="0 0 16 16" aria-hidden="true">
                    {#if deskmode.ideChecksOpen}
                        <path d="M4 6 L8 10 L12 6" />
                    {:else}
                        <path d="M4 10 L8 6 L12 10" />
                    {/if}
                </svg>
            </button>
        </div>
    </div>

    {#if deskmode.ideChecksOpen}
        <div class="ide-diag-body">
            {#if m.hasError}
                <pre class="ide-err-pre">{ide.compileErrorFull || app.error}</pre>
            {/if}
            {#if m.checks.length}
                <ul class="ide-check-list">
                    {#each m.checks as ck, i (i)}
                        <li>
                            <button class="ide-ck" class:fail={!ck.ok} onclick={() => m.openCheck(ck)}>
                                <span class="ide-ck-mark">{ck.ok ? '✓' : '✕'}</span>
                                <code>{ck.name || `check #${i + 1}`}</code>
                                {#if ck.message}
                                    <span class="ide-ck-detail">{ck.message}</span>
                                {/if}
                            </button>
                        </li>
                    {/each}
                </ul>
            {:else if !m.hasError}
                <p class="ide-diag-empty">No compile errors. Click "Run checks" to evaluate page assertions or press ⌘K for commands.</p>
            {/if}
        </div>
    {/if}
</section>

<style>
    .ide-outline {
        position: fixed;
        left: 0;
        top: 52px;
        bottom: 0;
        width: 240px;
        z-index: 29;
        background: var(--panel2, #ffffff);
        border-right: 1px solid var(--border2);
        display: flex;
        flex-direction: column;
        color: var(--text);
        font-family: -apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Inter', system-ui, sans-serif;
    }

    .ide-head {
        height: 38px;
        padding: 0 10px 0 14px;
        border-bottom: 1px solid var(--border2);
        display: flex;
        align-items: center;
        gap: 6px;
        font-size: 13px;
        font-weight: 600;
    }

    .ide-badge {
        font-size: 11.5px;
        color: var(--dim);
        font-variant-numeric: tabular-nums;
    }

    .ide-min {
        margin-left: auto;
        width: 26px;
        height: 26px;
        border: 0;
        border-radius: 6px;
        background: transparent;
        color: var(--dim);
        display: inline-flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
    }

    .ide-min:hover {
        background: var(--panel);
        color: var(--text);
    }

    .ide-min svg,
    .ide-outline-tab svg {
        width: 14px;
        height: 14px;
        fill: none;
        stroke: currentColor;
        stroke-width: 1.8;
        stroke-linecap: round;
        stroke-linejoin: round;
    }

    .ide-scroll {
        flex: 1 1 auto;
        overflow-y: auto;
        padding: 8px 8px 16px;
    }

    .ide-sec-label {
        padding: 8px 8px 4px;
        font-size: 11.5px;
        font-weight: 600;
        color: var(--dim);
    }

    .ide-list {
        list-style: none;
        margin: 0;
        padding: 0;
        display: flex;
        flex-direction: column;
        gap: 2px;
    }

    .ide-item {
        width: 100%;
        padding: 6px 8px;
        border: 0;
        border-radius: 7px;
        background: transparent;
        color: var(--text);
        font-family: inherit;
        font-size: 12.5px;
        display: flex;
        align-items: center;
        gap: 7px;
        text-align: left;
        cursor: pointer;
        transition: background-color 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .ide-item:hover {
        background: var(--panel);
    }

    .ide-item.active {
        background: var(--accent-soft);
        color: var(--accent);
        font-weight: 600;
    }

    .ide-kind {
        font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
        font-size: 10.5px;
        color: var(--dim);
        background: var(--panel);
        border: 1px solid var(--border2);
        border-radius: 4px;
        padding: 1px 4px;
        flex: none;
    }

    .ide-name {
        flex: 1 1 auto;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .ide-lines {
        font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
        font-size: 11px;
        color: var(--dim);
        flex: none;
    }

    .ide-empty {
        padding: 10px 8px;
        font-size: 12px;
        color: var(--dim);
    }

    .ide-foot {
        padding: 8px 10px;
        border-top: 1px solid var(--border2);
        display: flex;
        gap: 6px;
    }

    .ide-foot-btn {
        flex: 1 1 auto;
        height: 30px;
        border: 1px solid var(--border2);
        border-radius: 7px;
        background: var(--panel);
        color: var(--text);
        font-family: inherit;
        font-size: 12px;
        font-weight: 500;
        cursor: pointer;
    }

    .ide-foot-btn:hover {
        background: var(--input);
    }

    .ide-foot-btn.ide-cmd {
        flex: 0 0 auto;
        padding: 0 10px;
        color: var(--accent);
        font-weight: 600;
    }

    /* Inside the canvas, under the desk bar: on a phone the bar wraps to
       two rows, and a fixed offset put the tab under it. */
    .ide-outline-tab {
        position: absolute;
        left: 12px;
        top: 12px;
        z-index: 29;
        height: 32px;
        padding: 0 10px;
        border: 1px solid var(--border2);
        border-radius: 8px;
        background: var(--panel2);
        color: var(--text);
        font-family: -apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Inter', system-ui, sans-serif;
        font-size: 12.5px;
        font-weight: 500;
        display: inline-flex;
        align-items: center;
        gap: 5px;
        cursor: pointer;
        box-shadow: 0 4px 14px rgba(15, 23, 42, 0.08);
    }

    .ide-bottom {
        position: fixed;
        left: 0;
        right: 0;
        bottom: 0;
        z-index: 31;
        background: var(--panel2, #ffffff);
        border-top: 1px solid var(--border2);
        color: var(--text);
        font-family: -apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Inter', system-ui, sans-serif;
        display: flex;
        flex-direction: column;
    }

    .ide-bottom.shifted {
        left: 240px;
    }

    .ide-bar {
        height: 36px;
        padding: 0 10px 0 14px;
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 10px;
        background: var(--panel);
    }

    .ide-toggle-btn {
        border: 0;
        background: transparent;
        color: inherit;
        font-family: inherit;
        font-size: 12.5px;
        font-weight: 500;
        display: inline-flex;
        align-items: center;
        gap: 8px;
        min-width: 0;
        cursor: pointer;
        padding: 0;
    }

    .ide-bar-title {
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .ide-dot {
        width: 8px;
        height: 8px;
        border-radius: 50%;
        background: var(--dim);
        flex: none;
    }

    .ide-dot.ok {
        background: var(--ok);
    }

    .ide-dot.err {
        background: var(--fail);
    }

    .ide-bar-actions {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        flex: none;
    }

    .ide-act {
        height: 26px;
        padding: 0 9px;
        border: 1px solid var(--border2);
        border-radius: 6px;
        background: var(--panel2);
        color: var(--text);
        font-family: inherit;
        font-size: 12px;
        font-weight: 500;
        cursor: pointer;
    }

    .ide-act:hover {
        background: var(--input);
    }

    .ide-act.ide-cmd {
        color: var(--accent);
        font-weight: 600;
    }

    .ide-diag-body {
        max-height: 150px;
        overflow-y: auto;
        padding: 10px 14px 12px;
        border-top: 1px solid var(--border2);
        font-size: 12.5px;
    }

    .ide-err-pre {
        margin: 0 0 8px;
        padding: 8px 10px;
        border-radius: 8px;
        background: color-mix(in srgb, var(--fail) 9%, var(--panel));
        color: var(--fail-text, var(--fail));
        font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
        font-size: 12px;
        white-space: pre-wrap;
        overflow-x: auto;
    }

    .ide-check-list {
        list-style: none;
        margin: 0;
        padding: 0;
        display: flex;
        flex-direction: column;
        gap: 3px;
    }

    .ide-ck {
        width: 100%;
        padding: 5px 8px;
        border: 0;
        border-radius: 6px;
        background: transparent;
        color: var(--text);
        display: flex;
        align-items: center;
        gap: 8px;
        text-align: left;
        cursor: pointer;
    }

    .ide-ck:hover {
        background: var(--panel);
    }

    .ide-ck-mark {
        color: var(--ok);
        font-weight: 700;
    }

    .ide-ck.fail .ide-ck-mark {
        color: var(--fail);
    }

    .ide-ck code {
        font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
        font-size: 12px;
    }

    .ide-ck-detail {
        margin-left: auto;
        color: var(--dim);
        font-size: 11.5px;
    }

    .ide-diag-empty {
        margin: 0;
        color: var(--dim);
        font-size: 12.5px;
    }

    @media (max-width: 720px) {
        .ide-outline {
            width: 210px;
            box-shadow: 12px 0 36px rgba(15, 23, 42, 0.16);
        }
        .ide-bottom.shifted {
            left: 0;
        }
        /* The strip spans the width here, so the drawer ends on top of it
           instead of under it: its footer buttons stay pressable. The
           drawer starts at the top of the canvas: on a phone the desk bar
           wraps to two rows, and a fixed 52 px put the drawer under it. */
        .ide-outline {
            position: absolute;
            top: 0;
            bottom: var(--ide-strip-h, 37px);
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .ide-item {
            transition: none;
        }
    }
</style>
