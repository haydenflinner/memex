<script lang="ts">
    // The guestbook toolbar: a thin Svelte 5 view over `host/web/memex/app/guestbook.svelte.lina`.
    // It shows only when the app opens with `?embed=guestbook` (or `?embed=1`).
    import { tick } from 'svelte';
    import { app } from './app/state/app.svelte';
    import {
        GUESTBOOK_COLORS,
        GUESTBOOK_SIZES,
        guestbook,
        guestbookBeginRename,
        guestbookCancelRename,
        guestbookCloseNote,
        guestbookCommitRename,
        guestbookInputRename,
        guestbookNoteInput,
        guestbookPickColor,
        guestbookPickDraw,
        guestbookPickSize,
        guestbookPickType,
        guestbookPostNote,
        guestbookUndo,
    } from './app/guestbook.gen.svelte';

    let noteInputEl: HTMLInputElement | null = $state(null);
    let nameInputEl: HTMLInputElement | null = $state(null);

    async function onPickType() {
        guestbookPickType();
        await tick();
        noteInputEl?.focus();
    }

    async function onBeginRename() {
        guestbookBeginRename();
        await tick();
        nameInputEl?.focus();
        nameInputEl?.select();
    }

    function onNoteSubmit(e: SubmitEvent) {
        e.preventDefault();
        if (guestbookPostNote()) {
            noteInputEl?.focus();
        }
    }
</script>

<header class="gb-bar" data-testid="guestbook-bar" aria-label="Guestbook toolbar">
    <div class="gb-row">
        <div class="gb-group gb-tools" role="group" aria-label="Guestbook tools">
            <button
                type="button"
                class="gb-btn"
                class:active={guestbook.mode === 'draw'}
                aria-pressed={guestbook.mode === 'draw'}
                data-testid="guestbook-draw-btn"
                title="Draw on the guestbook"
                onclick={guestbookPickDraw}
            >
                <svg viewBox="0 0 16 16" aria-hidden="true">
                    <path d="M11.8 2.2 L13.8 4.2 L5.4 12.6 L2.4 13.6 L3.4 10.6 Z" />
                </svg>
                <span>Draw</span>
            </button>

            <button
                type="button"
                class="gb-btn"
                class:active={guestbook.mode === 'type'}
                aria-pressed={guestbook.mode === 'type'}
                data-testid="guestbook-type-btn"
                title="Type a note"
                onclick={onPickType}
            >
                <svg viewBox="0 0 16 16" aria-hidden="true">
                    <path d="M3 3.5 H13 M8 3.5 V13 M5.5 13 H10.5" />
                </svg>
                <span>Type</span>
            </button>

            <button
                type="button"
                class="gb-btn gb-icon-btn"
                disabled={!app.undoDepth}
                data-testid="guestbook-undo-btn"
                title="Undo your last stroke or note"
                aria-label="Undo"
                onclick={guestbookUndo}
            >
                <svg viewBox="0 0 16 16" aria-hidden="true">
                    <path d="M5.5 4.2 L2.5 7.2 L5.5 10.2" />
                    <path d="M3 7.2 H9.5 C12 7.2 13.5 8.8 13.5 11 C13.5 12.4 12.6 13.4 11 13.4" />
                </svg>
                <span class="gb-btn-lbl">Undo</span>
            </button>
        </div>

        <div class="gb-group gb-ink" role="group" aria-label="Ink color and thickness">
            <div class="gb-swatches" role="group" aria-label="Vannevar ink colors">
                {#each GUESTBOOK_COLORS as c (c.id)}
                    <button
                        type="button"
                        class="gb-swatch"
                        class:obsidian={c.id === 'obsidian'}
                        class:active={guestbook.mode === 'draw' && guestbook.colorId === c.id}
                        style:--sw={c.hex}
                        aria-label="{c.label} ink"
                        aria-pressed={guestbook.mode === 'draw' && guestbook.colorId === c.id}
                        title={c.label}
                        data-testid="guestbook-color-{c.id}"
                        onclick={() => guestbookPickColor(c.id)}
                    ></button>
                {/each}
            </div>
            <span class="gb-sep" aria-hidden="true"></span>
            <div class="gb-sizes" role="group" aria-label="Pen thickness">
                {#each GUESTBOOK_SIZES as s (s.id)}
                    <button
                        type="button"
                        class="gb-size"
                        class:active={guestbook.sizeId === s.id}
                        aria-label="{s.label} pen"
                        aria-pressed={guestbook.sizeId === s.id}
                        title="{s.label} tip"
                        data-testid="guestbook-size-{s.id}"
                        onclick={() => guestbookPickSize(s.id)}
                    >
                        <span class="gb-dot" style:width="{s.dot}px" style:height="{s.dot}px"></span>
                    </button>
                {/each}
            </div>
        </div>

        <div class="gb-group gb-right">
            <div
                class="gb-presence"
                role="status"
                aria-live="polite"
                data-testid="guestbook-presence-pill"
                title={guestbook.peerNames.length
                    ? `Also here: ${guestbook.peerNames.join(', ')}`
                    : 'Live shared sheet — invite a friend to watch cursors appear'}
            >
                <span class="gb-live-dot" aria-hidden="true"></span>
                <span class="gb-live-count">{guestbook.presenceLabel}</span>
            </div>

            {#if guestbook.editingName}
                <form
                    class="gb-name-form"
                    onsubmit={(e) => {
                        e.preventDefault();
                        guestbookCommitRename();
                    }}
                >
                    <input
                        bind:this={nameInputEl}
                        class="gb-name-input"
                        type="text"
                        maxlength="40"
                        aria-label="Your guest name"
                        data-testid="guestbook-name-input"
                        value={guestbook.nameDraft}
                        oninput={(e) => guestbookInputRename((e.currentTarget as HTMLInputElement).value)}
                        onblur={guestbookCommitRename}
                        onkeydown={(e) => {
                            e.stopPropagation();
                            if (e.key === 'Escape') guestbookCancelRename();
                        }}
                    />
                </form>
            {:else}
                <button
                    type="button"
                    class="gb-name-chip"
                    data-testid="guestbook-name-btn"
                    title="Change your name"
                    onclick={onBeginRename}
                >
                    <span class="gb-name-prefix">as</span>
                    <span class="gb-name-val">{guestbook.selfName}</span>
                </button>
            {/if}

            <a
                class="gb-open"
                href={guestbook.fullMemexHref}
                target="_blank"
                rel="noopener"
                data-testid="guestbook-open-full"
            >
                <span>Open in the app</span>
                <span aria-hidden="true">→</span>
            </a>
        </div>
    </div>

    {#if guestbook.noteOpen}
        <form class="gb-note-drawer" onsubmit={onNoteSubmit} data-testid="guestbook-note-drawer">
            <input
                bind:this={noteInputEl}
                class="gb-note-input"
                type="text"
                maxlength="280"
                placeholder="Write a short note…"
                aria-label="Guestbook note text"
                data-testid="guestbook-note-input"
                value={guestbook.noteDraft}
                oninput={(e) => guestbookNoteInput((e.currentTarget as HTMLInputElement).value)}
                onkeydown={(e) => {
                    e.stopPropagation();
                    if (e.key === 'Escape') guestbookCloseNote();
                }}
            />
            <button
                type="submit"
                class="gb-note-submit"
                disabled={!guestbook.noteDraft.trim()}
                data-testid="guestbook-note-submit"
            >
                Post note
            </button>
            <button
                type="button"
                class="gb-note-cancel"
                aria-label="Close note composer"
                onclick={guestbookCloseNote}
            >
                ✕
            </button>
        </form>
    {/if}
</header>

<style>
    .gb-bar {
        position: relative;
        z-index: 40;
        flex: 0 0 auto;
        width: 100%;
        max-width: 100%;
        box-sizing: border-box;
        background: var(--gb-bg, #ffffff);
        color: var(--gb-ink, #141118);
        border-bottom: 1px solid var(--gb-rule, rgba(159, 15, 128, 0.22));
        font-family: Inter, system-ui, -apple-system, 'Segoe UI', sans-serif;
        font-size: 13px;
        line-height: 1.2;
        box-shadow: 0 1px 0 rgba(159, 15, 128, 0.06);
    }

    :global(:root[data-theme='dark']) .gb-bar {
        --gb-bg: #170d18;
        --gb-surface: #231426;
        --gb-surface-hi: #301c34;
        --gb-ink: #f6eff7;
        --gb-muted: #c8b8ce;
        --gb-rule: rgba(243, 133, 209, 0.24);
        --gb-accent: #f385d1;
        --gb-accent-ink: #1a0714;
        --gb-accent-soft: rgba(243, 133, 209, 0.16);
    }

    .gb-row {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        justify-content: space-between;
        gap: 6px 10px;
        padding: 7px 10px;
        max-width: 100%;
        box-sizing: border-box;
    }

    .gb-group {
        display: flex;
        align-items: center;
        gap: 6px;
        min-width: 0;
        flex-wrap: wrap;
    }

    .gb-btn {
        display: inline-flex;
        align-items: center;
        gap: 5px;
        height: 30px;
        padding: 0 10px;
        border-radius: 7px;
        border: 1px solid var(--gb-rule, rgba(20, 17, 24, 0.14));
        background: var(--gb-surface, #f8f7fa);
        color: inherit;
        font-family: inherit;
        font-weight: 600;
        font-size: 12.5px;
        line-height: 1;
        cursor: pointer;
        white-space: nowrap;
        transition: background 120ms ease, border-color 120ms ease, color 120ms ease;
    }

    .gb-btn:hover:not(:disabled) {
        background: var(--gb-surface-hi, #f2e8f0);
        border-color: var(--gb-accent, #9f0f80);
    }

    .gb-btn.active {
        background: var(--gb-accent, #9f0f80);
        border-color: var(--gb-accent, #9f0f80);
        color: var(--gb-accent-ink, #ffffff);
    }

    .gb-btn:disabled {
        opacity: 0.42;
        cursor: not-allowed;
    }

    .gb-btn svg {
        width: 14px;
        height: 14px;
        fill: none;
        stroke: currentColor;
        stroke-width: 1.8;
        stroke-linecap: round;
        stroke-linejoin: round;
        flex: 0 0 auto;
    }

    .gb-swatches {
        display: inline-flex;
        align-items: center;
        gap: 5px;
    }

    .gb-swatch {
        width: 22px;
        height: 22px;
        border-radius: 999px;
        border: 2px solid transparent;
        background: var(--sw);
        box-shadow: inset 0 0 0 1px rgba(0, 0, 0, 0.18);
        cursor: pointer;
        padding: 0;
        transition: transform 100ms ease, box-shadow 120ms ease;
    }

    .gb-swatch:hover {
        transform: scale(1.1);
    }

    :global(:root[data-theme='dark']) .gb-swatch {
        box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.28);
    }

    :global(:root[data-theme='dark']) .gb-swatch.obsidian {
        background: #f4eef6;
    }

    .gb-swatch.active {
        border-color: var(--gb-bg, #ffffff);
        box-shadow: 0 0 0 2px var(--gb-accent, #9f0f80);
    }

    .gb-sep {
        width: 1px;
        height: 18px;
        background: var(--gb-rule, rgba(20, 17, 24, 0.14));
    }

    .gb-sizes {
        display: inline-flex;
        align-items: center;
        gap: 3px;
    }

    .gb-size {
        width: 26px;
        height: 26px;
        display: inline-flex;
        align-items: center;
        justify-content: center;
        border-radius: 6px;
        border: 1px solid transparent;
        background: transparent;
        color: inherit;
        cursor: pointer;
        padding: 0;
    }

    .gb-size:hover {
        background: var(--gb-surface, #f5f2f7);
    }

    .gb-size.active {
        background: var(--gb-accent-soft, rgba(159, 15, 128, 0.12));
        border-color: var(--gb-accent, #9f0f80);
    }

    .gb-dot {
        display: block;
        border-radius: 999px;
        background: currentColor;
    }

    .gb-right {
        margin-left: auto;
    }

    .gb-presence {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        height: 28px;
        padding: 0 10px;
        border-radius: 999px;
        background: rgba(15, 118, 110, 0.11);
        border: 1px solid rgba(15, 118, 110, 0.28);
        color: #0f766e;
        font-size: 12px;
        font-weight: 600;
        white-space: nowrap;
    }

    :global(:root[data-theme='dark']) .gb-presence {
        background: rgba(45, 212, 191, 0.13);
        border-color: rgba(45, 212, 191, 0.34);
        color: #5eead4;
    }

    .gb-live-dot {
        width: 7px;
        height: 7px;
        border-radius: 999px;
        background: #16a34a;
        box-shadow: 0 0 0 2px rgba(22, 163, 74, 0.24);
        flex: 0 0 auto;
    }

    .gb-name-chip {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        height: 28px;
        max-width: 148px;
        padding: 0 9px;
        border-radius: 999px;
        border: 1px dashed var(--gb-rule, rgba(20, 17, 24, 0.22));
        background: transparent;
        color: inherit;
        font-family: inherit;
        font-weight: 500;
        font-size: 12px;
        line-height: 1;
        cursor: pointer;
    }

    .gb-name-chip:hover {
        border-style: solid;
        border-color: var(--gb-accent, #9f0f80);
    }

    .gb-name-prefix {
        opacity: 0.62;
    }

    .gb-name-val {
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        font-weight: 600;
    }

    .gb-name-form {
        display: inline-flex;
        align-items: center;
    }

    .gb-name-input {
        width: 120px;
        height: 28px;
        padding: 0 8px;
        border-radius: 999px;
        border: 1.5px solid var(--gb-accent, #9f0f80);
        background: var(--gb-bg, #ffffff);
        color: inherit;
        font-family: inherit;
        font-weight: 600;
        font-size: 12px;
        line-height: 1;
        outline: none;
    }

    .gb-open {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        height: 28px;
        padding: 0 10px;
        border-radius: 7px;
        border: 1px solid var(--gb-accent, #9f0f80);
        color: var(--gb-accent, #9f0f80);
        background: transparent;
        font-size: 12px;
        font-weight: 700;
        text-decoration: none;
        white-space: nowrap;
        transition: background 120ms ease, color 120ms ease;
    }

    .gb-open:hover {
        background: var(--gb-accent, #9f0f80);
        color: var(--gb-accent-ink, #ffffff);
    }

    .gb-note-drawer {
        display: flex;
        align-items: center;
        gap: 6px;
        padding: 6px 10px 8px;
        border-top: 1px solid var(--gb-rule, rgba(159, 15, 128, 0.14));
        background: var(--gb-surface, #faf7fb);
        box-sizing: border-box;
        width: 100%;
        max-width: 100%;
    }

    .gb-note-input {
        flex: 1 1 auto;
        min-width: 0;
        height: 32px;
        padding: 0 10px;
        border-radius: 7px;
        border: 1px solid var(--gb-rule, rgba(20, 17, 24, 0.2));
        background: var(--gb-bg, #ffffff);
        color: inherit;
        font-family: inherit;
        font-weight: 500;
        font-size: 13px;
        line-height: 1.2;
        outline: none;
    }

    .gb-note-input:focus {
        border-color: var(--gb-accent, #9f0f80);
        box-shadow: 0 0 0 2px var(--gb-accent-soft, rgba(159, 15, 128, 0.14));
    }

    .gb-note-submit {
        flex: 0 0 auto;
        height: 32px;
        padding: 0 12px;
        border-radius: 7px;
        border: 1px solid var(--gb-accent, #9f0f80);
        background: var(--gb-accent, #9f0f80);
        color: var(--gb-accent-ink, #ffffff);
        font-family: inherit;
        font-weight: 700;
        font-size: 12.5px;
        line-height: 1;
        cursor: pointer;
        white-space: nowrap;
    }

    .gb-note-submit:disabled {
        opacity: 0.45;
        cursor: not-allowed;
    }

    .gb-note-cancel {
        flex: 0 0 auto;
        width: 28px;
        height: 28px;
        border-radius: 6px;
        border: 1px solid transparent;
        background: transparent;
        color: inherit;
        cursor: pointer;
    }

    .gb-note-cancel:hover {
        background: var(--gb-surface-hi, rgba(0, 0, 0, 0.06));
    }

    @media (max-width: 560px) {
        .gb-row {
            padding: 5px 8px;
            gap: 5px 6px;
        }
        .gb-right {
            margin-left: 0;
            width: 100%;
            justify-content: space-between;
        }
        .gb-btn {
            height: 27px;
            padding: 0 8px;
            font-size: 12px;
        }
        .gb-btn-lbl {
            display: none;
        }
        .gb-swatch {
            width: 20px;
            height: 20px;
        }
        .gb-size {
            width: 22px;
            height: 22px;
        }
        .gb-open {
            padding: 0 8px;
            font-size: 11.5px;
            height: 26px;
        }
        .gb-presence {
            padding: 0 8px;
            font-size: 11.5px;
            height: 26px;
        }
        .gb-name-chip {
            max-width: 96px;
            padding: 0 7px;
            height: 26px;
            font-size: 11.5px;
        }
    }
</style>
