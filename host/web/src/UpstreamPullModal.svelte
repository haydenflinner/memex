<script lang="ts">
    // UpstreamPullModal — the "↑ N upstream updates" pill and the review
    // sheet of a forked page. A thin view: the state, the merge and the
    // page writes live in `nina/app/upstream.svelte.lina` and
    // `nina/upstreammerge.lina`.
    import { upstream } from './app/upstream.gen.svelte';
    import { dialogFocus } from './app/dialogfocus';

    function onKey(e: KeyboardEvent) {
        if (e.key === 'Escape') {
            e.stopPropagation();
            upstream.close();
        }
    }
    const kindWord = (k: string) => (k === 'code' ? 'Code' : k === 'prose' ? 'Text' : k === 'data' ? 'Table' : k ? k[0].toUpperCase() + k.slice(1) : 'Card');
</script>

{#if upstream.pillShown()}
    <div class="up-pill" role="status" aria-live="polite" data-testid="upstream-pill">
        <span class="up-arrow" aria-hidden="true">↑</span>
        <span class="up-t" data-testid="upstream-pill-text"
            >{upstream.count} upstream update{upstream.count === 1 ? '' : 's'} from <b>{upstream.upName}</b></span
        >
        <button class="up-go" data-testid="upstream-review" onclick={() => void upstream.openReview()}>Review &amp; pull</button>
        <button class="up-x" aria-label="Hide until something new arrives" data-testid="upstream-dismiss" onclick={() => upstream.dismiss()}>
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8" /></svg>
        </button>
    </div>
{/if}

{#if upstream.open}
    <div class="up-scrim" role="presentation" onclick={() => upstream.close()}></div>
    <div
        class="up-modal"
        role="dialog"
        aria-modal="true"
        aria-labelledby="up-title"
        tabindex="-1"
        data-testid="upstream-modal"
        use:dialogFocus
        onkeydown={onKey}
    >
        <header class="up-head">
            <div class="up-headt">
                <h2 id="up-title">Upstream updates</h2>
                <p class="up-sub">
                    From <b>{upstream.upName}</b>. Your edits stay yours unless you choose otherwise.
                </p>
            </div>
            <button class="up-close" aria-label="Close" data-testid="upstream-close" onclick={() => upstream.close()}>
                <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8" /></svg>
            </button>
        </header>

        {#if upstream.busy && upstream.changes.length === 0}
            <p class="up-empty">Checking “{upstream.upName}”…</p>
        {:else if upstream.changes.length === 0}
            <p class="up-empty" data-testid="upstream-empty">{upstream.note || 'Up to date.'}</p>
        {:else}
            <ul class="up-list" data-testid="upstream-list">
                {#each upstream.changes as c, i (c.up + c.change)}
                    <li class="up-row" data-testid="upstream-row" data-change={c.change} data-choice={c.choice} data-up={c.up}>
                        <div class="up-rowhead">
                            <span class="up-badge up-{c.change}">{upstream.badge(c)}</span>
                            <span class="up-kind">{kindWord(c.kind)}</span>
                            <span class="up-title" title={c.title}>{c.title}</span>
                        </div>
                        <div class="up-diff" aria-label="Changes in this card">
                            {#if c.change === 'add'}
                                {#each c.theirs.split('\n').slice(0, 14) as line}
                                    <div class="dl add"><span class="sig">+</span>{line || ' '}</div>
                                {/each}
                            {:else if c.change === 'remove' || c.change === 'remove_edited'}
                                {#each c.mine.split('\n').slice(0, 8) as line}
                                    <div class="dl del"><span class="sig">−</span>{line || ' '}</div>
                                {/each}
                            {:else}
                                {#each upstream.diff(c).slice(0, 24) as d}
                                    <div class="dl {d.tag}">
                                        <span class="sig">{d.tag === 'add' ? '+' : d.tag === 'del' ? '−' : ' '}</span>{d.text || ' '}
                                    </div>
                                {/each}
                            {/if}
                        </div>
                        {#if c.change === 'conflict' || c.change === 'fast_forward'}
                            <p class="up-legend"><span class="del">− yours</span> <span class="add">+ upstream</span></p>
                        {/if}
                        <div class="up-choices" role="radiogroup" aria-label="What to do with this card">
                            {#each upstream.options(c) as ch}
                                <button
                                    role="radio"
                                    aria-checked={c.choice === ch}
                                    class="up-choice"
                                    class:on={c.choice === ch}
                                    data-testid="upstream-choice"
                                    data-value={ch}
                                    onclick={() => upstream.pick(i, ch)}>{upstream.label(c, ch)}</button
                                >
                            {/each}
                        </div>
                    </li>
                {/each}
            </ul>
        {/if}

        {#if upstream.orphans > 0}
            <p class="up-orphans" data-testid="upstream-orphans">
                {upstream.orphans} note{upstream.orphans === 1 ? ' needs' : 's need'} a new home — the card
                {upstream.orphans === 1 ? 'it was' : 'they were'} on is gone. Open the layer list to place or drop
                {upstream.orphans === 1 ? ' it' : ' them'}.
            </p>
        {/if}

        <footer class="up-foot">
            <button class="up-ghost" data-testid="upstream-recheck" disabled={upstream.busy} onclick={() => void upstream.checkNow()}
                >{upstream.busy ? 'Checking…' : 'Check again'}</button
            >
            {#if upstream.changes.length === 0 && !upstream.busy}
                <button class="up-apply" data-testid="upstream-done" onclick={() => upstream.close()}>Done</button>
            {:else}
                <button
                    class="up-apply"
                    data-testid="upstream-apply"
                    disabled={upstream.busy || upstream.selected() === 0}
                    onclick={() => void upstream.apply()}
                    >Apply selected updates{upstream.selected() ? ` (${upstream.selected()})` : ''}</button
                >
            {/if}
        </footer>
    </div>
{/if}

<style>
    .up-pill {
        position: fixed;
        left: 50%;
        top: 64px;
        transform: translateX(-50%);
        z-index: 8640;
        display: flex;
        align-items: center;
        gap: 8px;
        box-sizing: border-box;
        width: max-content;
        max-width: calc(100vw - 24px);
        padding: 6px 6px 6px 14px;
        border-radius: 999px;
        border: 1px solid var(--accent, #9f0f80);
        background: var(--panel2, #fff);
        color: var(--text, #1d1f23);
        font: 500 13.5px/1.3 Inter, system-ui, sans-serif;
        box-shadow: 0 6px 22px rgba(15, 18, 26, 0.16);
    }
    .up-arrow {
        color: var(--accent, #9f0f80);
        font-weight: 700;
    }
    .up-t {
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    .up-go,
    .up-apply {
        flex: none;
        font: 600 13.5px/1 Inter, system-ui, sans-serif;
        border-radius: 999px;
        padding: 8px 14px;
        min-height: 34px;
        color: var(--on-accent, #fff);
        background: var(--accent-fill, #9f0f80);
        border: 1px solid var(--accent, #9f0f80);
        cursor: pointer;
    }
    .up-go:hover,
    .up-apply:hover:not(:disabled) {
        background: var(--accent-hi, #7d0563);
    }
    .up-apply:disabled {
        opacity: 0.45;
        cursor: default;
    }
    .up-x,
    .up-close {
        flex: none;
        width: 32px;
        height: 32px;
        border: 0;
        border-radius: 999px;
        background: transparent;
        color: var(--dim, #545a64);
        display: inline-flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
    }
    .up-x:hover,
    .up-close:hover {
        background: var(--accent-soft, rgba(159, 15, 128, 0.1));
        color: var(--text);
    }
    .up-x svg,
    .up-close svg {
        width: 14px;
        height: 14px;
        fill: none;
        stroke: currentColor;
        stroke-width: 2;
        stroke-linecap: round;
    }
    button:focus-visible {
        outline: 2px solid var(--focus, #2b4f9e);
        outline-offset: 2px;
    }

    .up-scrim {
        position: fixed;
        inset: 0;
        z-index: 8700;
        background: rgba(15, 18, 26, 0.36);
        backdrop-filter: blur(3px);
    }
    .up-modal {
        --up-add: #13703d;
        --up-add-bg: rgba(19, 112, 61, 0.12);
        --up-del: #b42318;
        --up-del-bg: rgba(180, 35, 24, 0.09);
        position: fixed;
        top: 50%;
        left: 50%;
        transform: translate(-50%, -50%);
        z-index: 8702;
        box-sizing: border-box;
        width: min(620px, calc(100vw - 24px));
        max-height: calc(100dvh - 24px);
        display: flex;
        flex-direction: column;
        gap: 12px;
        padding: 18px 18px 16px;
        border-radius: 16px;
        border: 1px solid var(--border2);
        background: var(--panel2, #fff);
        color: var(--text);
        box-shadow: 0 24px 64px rgba(15, 23, 42, 0.26);
        font-family: -apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Inter', system-ui, sans-serif;
    }
    .up-head {
        display: flex;
        align-items: flex-start;
        justify-content: space-between;
        gap: 12px;
    }
    .up-headt {
        min-width: 0;
    }
    .up-head h2 {
        margin: 0;
        font-size: 16px;
        font-weight: 650;
        letter-spacing: -0.015em;
    }
    .up-sub {
        margin: 3px 0 0;
        font-size: 12.5px;
        color: var(--dim);
        overflow-wrap: anywhere;
    }
    .up-empty {
        margin: 8px 0;
        padding: 18px;
        text-align: center;
        border-radius: 12px;
        background: var(--panel);
        color: var(--dim);
        font-size: 13.5px;
    }
    .up-orphans {
        margin: 10px 0 0;
        padding: 10px 14px;
        border-radius: 10px;
        border: 1px solid var(--accent, #9f0f80);
        background: color-mix(in srgb, var(--accent, #9f0f80) 7%, var(--panel, #fff));
        color: var(--text, #1d1f23);
        font-size: 13px;
    }
    :global(:root[data-theme='dark']) .up-modal {
        --up-add: #6fdc9b;
        --up-add-bg: rgba(111, 220, 155, 0.13);
        --up-del: #ff9a8f;
        --up-del-bg: rgba(255, 120, 105, 0.13);
    }
    .up-list {
        list-style: none;
        margin: 0;
        padding: 0 6px 0 0;
        scrollbar-gutter: stable;
        display: flex;
        flex-direction: column;
        gap: 10px;
        overflow-y: auto;
        min-height: 0;
    }
    .up-row {
        border: 1px solid var(--border2);
        border-radius: 12px;
        padding: 10px 12px 12px;
        background: var(--panel2);
        min-width: 0;
    }
    .up-row[data-change='conflict'],
    .up-row[data-change='remove_edited'] {
        border-color: color-mix(in srgb, var(--accent) 45%, var(--border2));
    }
    .up-rowhead {
        display: flex;
        align-items: center;
        gap: 8px;
        flex-wrap: wrap;
        min-width: 0;
    }
    .up-badge {
        font-size: 11.5px;
        font-weight: 650;
        padding: 3px 8px;
        border-radius: 999px;
        white-space: nowrap;
        background: var(--accent-soft);
        color: var(--accent);
    }
    .up-badge.up-add,
    .up-badge.up-fast_forward {
        background: var(--up-add-bg);
        color: var(--up-add);
    }
    .up-badge.up-remove {
        background: var(--panel);
        color: var(--dim);
    }
    .up-kind {
        font-size: 11.5px;
        color: var(--dim);
        text-transform: uppercase;
        letter-spacing: 0.04em;
    }
    .up-title {
        flex: 1 1 140px;
        min-width: 0;
        font-weight: 600;
        font-size: 13.5px;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    .up-diff {
        margin-top: 8px;
        border-radius: 8px;
        background: var(--panel);
        border: 1px solid var(--border);
        padding: 6px 0;
        max-height: 190px;
        overflow: auto;
        font: 12px/1.5 'JetBrains Mono', ui-monospace, SFMono-Regular, Menlo, monospace;
    }
    .dl {
        white-space: pre-wrap;
        overflow-wrap: anywhere;
        padding: 0 10px 0 6px;
    }
    .dl .sig {
        display: inline-block;
        width: 16px;
        color: var(--dim);
        user-select: none;
    }
    .dl.add {
        background: var(--up-add-bg);
    }
    .dl.add .sig {
        color: var(--up-add);
    }
    .dl.del {
        background: var(--up-del-bg);
    }
    .dl.del .sig {
        color: var(--up-del);
    }
    .dl.same {
        color: var(--dim);
    }
    .up-legend {
        margin: 4px 0 0;
        font-size: 11.5px;
        color: var(--dim);
        display: flex;
        gap: 12px;
    }
    .up-legend .add {
        color: var(--up-add);
    }
    .up-legend .del {
        color: var(--up-del);
    }
    .up-choices {
        margin-top: 10px;
        display: flex;
        flex-wrap: wrap;
        gap: 6px;
    }
    .up-choice {
        font: 550 12.5px/1 Inter, system-ui, sans-serif;
        padding: 7px 12px;
        min-height: 32px;
        border-radius: 999px;
        border: 1px solid var(--border2);
        background: transparent;
        color: var(--text);
        cursor: pointer;
    }
    .up-choice:hover {
        border-color: var(--accent);
    }
    .up-choice.on {
        background: var(--accent-soft);
        border-color: var(--accent);
        color: var(--accent);
    }
    .up-foot {
        display: flex;
        justify-content: flex-end;
        align-items: center;
        gap: 8px;
        flex-wrap: wrap;
        padding-top: 4px;
    }
    .up-ghost {
        font: 550 13px/1 Inter, system-ui, sans-serif;
        padding: 8px 14px;
        min-height: 34px;
        border-radius: 999px;
        border: 1px solid var(--border2);
        background: transparent;
        color: var(--text);
        cursor: pointer;
    }
    .up-ghost:disabled {
        opacity: 0.5;
    }
    @media (max-width: 480px) {
        .up-pill {
            top: auto;
            bottom: calc(76px + env(safe-area-inset-bottom, 0px));
            padding-left: 12px;
            font-size: 13px;
        }
        .up-modal {
            top: auto;
            bottom: 0;
            transform: translateX(-50%);
            width: 100vw;
            max-height: 88dvh;
            border-radius: 18px 18px 0 0;
            padding: 16px 14px calc(14px + env(safe-area-inset-bottom, 0px));
        }
        .up-foot {
            justify-content: stretch;
        }
        .up-foot button {
            flex: 1 1 auto;
        }
    }
</style>
