<script lang="ts">
    // DocumentDeskChrome — slim, calm Google-Docs-style single-row WYSIWYG formatting bar
    // docked directly underneath DeskBar ONLY in Document Desk + Edit mode.
    // Automatically hidden in Read mode, Studio, IDE, and Lounge.
    import { app } from './app/state/app.svelte';
    import { ui } from './app/state/ui.svelte';
    import { DocumentDeskModel } from './ui/documentdesk.gen.svelte';
    import AnnoLayers from './AnnoLayers.svelte';
    import SpriteLensOverlay from './SpriteLensOverlay.gen.svelte';

    const m = new DocumentDeskModel();
</script>

{#if !ui.readMode && !ui.editLocked}
    <div
        class="doc-fmtbar"
        role="toolbar"
        aria-label="Document formatting and insert"
        data-testid="document-format-bar"
    >
        <div class="df-inner">
            <!-- History -->
            <div class="df-group" role="group" aria-label="History">
                <button
                    type="button"
                    class="df-ico"
                    disabled={!app.undoDepth}
                    title="Undo (⌘Z)"
                    aria-label="Undo"
                    onpointerdown={(e) => e.preventDefault()}
                    onclick={() => m.undo()}
                >
                    <svg viewBox="0 0 16 16" aria-hidden="true">
                        <path d="M5.5 4.2 L2.5 7.2 L5.5 10.2" />
                        <path d="M3 7.2 H9.5 C12 7.2 13.5 8.8 13.5 11 C13.5 12.4 12.6 13.4 11 13.4" />
                    </svg>
                </button>
                <button
                    type="button"
                    class="df-ico"
                    disabled={!app.redoDepth}
                    title="Redo (⌘⇧Z)"
                    aria-label="Redo"
                    onpointerdown={(e) => e.preventDefault()}
                    onclick={() => m.redo()}
                >
                    <svg viewBox="0 0 16 16" aria-hidden="true">
                        <path d="M10.5 4.2 L13.5 7.2 L10.5 10.2" />
                        <path d="M13 7.2 H6.5 C4 7.2 2.5 8.8 2.5 11 C2.5 12.4 3.4 13.4 5 13.4" />
                    </svg>
                </button>
            </div>

            <span class="df-sep" aria-hidden="true"></span>

            <!-- Style / Size: Caption (10pt light) · Small (12pt) · Body (14pt) · Subhead (18pt) · Title (24pt) -->
            <div class="df-group" role="group" aria-label="Text style and size">
                <select
                    class="df-style"
                    data-testid="doc-style-select"
                    aria-label="Text style and size"
                    title="Text style and size (1:1 screen and print)"
                    value={m.activeStyle}
                    onchange={(e) => m.applyStyle((e.currentTarget as HTMLSelectElement).value)}
                >
                    <option value="caption">Caption (10pt light)</option>
                    <option value="small">Small (12pt)</option>
                    <option value="body">Body (14pt)</option>
                    <option value="subhead">Subhead (18pt)</option>
                    <option value="title">Title (24pt)</option>
                    <optgroup label="Headings">
                        <option value="h1">Heading 1</option>
                        <option value="h2">Heading 2</option>
                        <option value="h3">Heading 3</option>
                    </optgroup>
                </select>
            </div>

            <span class="df-sep" aria-hidden="true"></span>

            <!-- Inline styles: B I U Code -->
            <div class="df-group" role="group" aria-label="Inline formatting">
                <button
                    type="button"
                    class="df-btn df-mark"
                    title="Bold (⌘B)"
                    aria-label="Bold"
                    onpointerdown={(e) => e.preventDefault()}
                    onclick={() => m.bold()}
                ><strong>B</strong></button>
                <button
                    type="button"
                    class="df-btn df-mark"
                    title="Italic (⌘I)"
                    aria-label="Italic"
                    onpointerdown={(e) => e.preventDefault()}
                    onclick={() => m.italic()}
                ><em>I</em></button>
                <button
                    type="button"
                    class="df-btn df-mark"
                    title="Underline"
                    aria-label="Underline"
                    onpointerdown={(e) => e.preventDefault()}
                    onclick={() => m.underline()}
                ><span class="df-u">U</span></button>
                <button
                    type="button"
                    class="df-btn df-code"
                    title="Inline code (⌘E)"
                    aria-label="Inline code"
                    onpointerdown={(e) => e.preventDefault()}
                    onclick={() => m.inlineCode()}
                >
                    <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M5.6 4.4 L2.2 8 L5.6 11.6 M10.4 4.4 L13.8 8 L10.4 11.6" /></svg>
                    <span class="df-lbl">Code</span>
                </button>
            </div>

            <span class="df-sep" aria-hidden="true"></span>

            <!-- Lists & Quote: Bullet List · Numbered · Quote -->
            <div class="df-group" role="group" aria-label="Lists and quotes">
                <button
                    type="button"
                    class="df-ico"
                    title="Bullet list"
                    aria-label="Bullet list"
                    onpointerdown={(e) => e.preventDefault()}
                    onclick={() => m.bullets()}
                >
                    <svg viewBox="0 0 16 16" aria-hidden="true">
                        <circle cx="3" cy="4.3" r="1.1" fill="currentColor" stroke="none" />
                        <circle cx="3" cy="8" r="1.1" fill="currentColor" stroke="none" />
                        <circle cx="3" cy="11.7" r="1.1" fill="currentColor" stroke="none" />
                        <path d="M6.2 4.3 H13.6 M6.2 8 H13.6 M6.2 11.7 H13.6" />
                    </svg>
                </button>
                <button
                    type="button"
                    class="df-ico"
                    title="Numbered list"
                    aria-label="Numbered list"
                    onpointerdown={(e) => e.preventDefault()}
                    onclick={() => m.numbered()}
                >
                    <svg viewBox="0 0 16 16" aria-hidden="true">
                        <path d="M2.6 3.5 H3.6 V6 M2.6 6 H4.4 M2.5 9.2 H4.3 L2.5 11.4 H4.4 M6.4 4.3 H13.6 M6.4 8 H13.6 M6.4 11.7 H13.6" />
                    </svg>
                </button>
                <button
                    type="button"
                    class="df-ico"
                    title="Block quote"
                    aria-label="Quote"
                    onpointerdown={(e) => e.preventDefault()}
                    onclick={() => m.quote()}
                >
                    <svg viewBox="0 0 16 16" aria-hidden="true">
                        <path d="M3.2 4.2 V11.8 M6.4 5.4 H13.2 M6.4 8.2 H12.4 M6.4 11 H10.4" />
                    </svg>
                </button>
            </div>

            <span class="df-sep" aria-hidden="true"></span>

            <!-- Alignment: Left · Center · Right (Typst #align) -->
            <div class="df-group" role="group" aria-label="Alignment">
                <button
                    type="button"
                    class="df-ico"
                    title="Align left"
                    aria-label="Align left"
                    onpointerdown={(e) => e.preventDefault()}
                    onclick={() => m.align('left')}
                >
                    <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2.5 4 H13.5 M2.5 7 H9.5 M2.5 10 H13.5 M2.5 13 H9.5" /></svg>
                </button>
                <button
                    type="button"
                    class="df-ico"
                    title="Align center"
                    aria-label="Align center"
                    onpointerdown={(e) => e.preventDefault()}
                    onclick={() => m.align('center')}
                >
                    <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2.5 4 H13.5 M4.5 7 H11.5 M2.5 10 H13.5 M4.5 13 H11.5" /></svg>
                </button>
                <button
                    type="button"
                    class="df-ico"
                    title="Align right"
                    aria-label="Align right"
                    onpointerdown={(e) => e.preventDefault()}
                    onclick={() => m.align('right')}
                >
                    <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2.5 4 H13.5 M6.5 7 H13.5 M2.5 10 H13.5 M6.5 13 H13.5" /></svg>
                </button>
            </div>

            <span class="df-sep" aria-hidden="true"></span>

            <!-- Link -->
            <div class="df-group" role="group" aria-label="Links">
                <button
                    type="button"
                    class="df-btn"
                    title="Insert page or web link (⌘K)"
                    aria-label="Link"
                    onpointerdown={(e) => e.preventDefault()}
                    onclick={() => m.link()}
                >
                    <svg viewBox="0 0 16 16" aria-hidden="true">
                        <path d="M6.6 9.4 L9.4 6.6" />
                        <path d="M5.6 10.4 L4.3 11.7 A2.2 2.2 0 1 1 1.2 8.6 L2.5 7.3 A2.2 2.2 0 0 1 5.6 7.3" />
                        <path d="M10.4 5.6 L11.7 4.3 A2.2 2.2 0 1 1 14.8 7.4 L13.5 8.7 A2.2 2.2 0 0 1 10.4 8.7" />
                    </svg>
                    <span class="df-lbl">Link</span>
                </button>
            </div>

            <span class="df-sep" aria-hidden="true"></span>

            <!-- Insert: Table · Drawing · Formula · Math -->
            <div class="df-group df-insert" role="group" aria-label="Insert blocks">
                <span class="df-kicker">Insert</span>
                <button
                    type="button"
                    class="df-btn"
                    title="Insert a reactive data table"
                    aria-label="Insert Table"
                    onpointerdown={(e) => e.preventDefault()}
                    onclick={() => m.insertTable()}
                >
                    <svg viewBox="0 0 16 16" aria-hidden="true">
                        <rect x="2.2" y="2.8" width="11.6" height="10.4" rx="1.4" />
                        <path d="M2.2 6.4 H13.8 M6.4 6.4 V13.2 M10.2 6.4 V13.2" />
                    </svg>
                    <span>Table</span>
                </button>
                <button
                    type="button"
                    class="df-btn"
                    title="Draw on the page"
                    aria-label="Insert Drawing"
                    onpointerdown={(e) => e.preventDefault()}
                    onclick={() => m.insertDrawing()}
                >
                    <svg viewBox="0 0 16 16" aria-hidden="true">
                        <path d="M11.4 2.4 L13.6 4.6 L6.2 12 L3 13 L4 9.8 Z" />
                    </svg>
                    <span>Drawing</span>
                </button>
                <button class="df-btn" type="button" aria-label="Insert Image" onclick={() => m.insertImage()}>Image</button>
                <button
                    type="button"
                    class="df-btn df-lina"
                    title="Insert a formula"
                    aria-label="Insert Formula"
                    onpointerdown={(e) => e.preventDefault()}
                    onclick={() => m.insertLinaCell()}
                >
                    <svg viewBox="0 0 16 16" aria-hidden="true">
                        <rect x="2.2" y="2.6" width="11.6" height="10.8" rx="1.6" />
                        <path d="M5.4 6.2 L7.4 8 L5.4 9.8 M8.6 9.8 H11" />
                    </svg>
                    <span>Formula</span>
                </button>
                <button
                    type="button"
                    class="df-btn"
                    title="Insert Typst math expression ($…$)"
                    aria-label="Insert Math"
                    onpointerdown={(e) => e.preventDefault()}
                    onclick={() => m.insertMath()}
                >
                    <svg viewBox="0 0 16 16" aria-hidden="true">
                        <path d="M12.2 3.2 H4.2 L8.6 8 L4.2 12.8 H12.2" />
                    </svg>
                    <span>Math</span>
                </button>
            </div>

            {#if m.math !== null}
                <form class="math-entry" onsubmit={(e) => { e.preventDefault(); m.commitMath(); }}>
                    <input aria-label="Equation" placeholder="x^2 + y^2" bind:value={m.math}
                        onkeydown={(e) => { if (e.key === 'Escape') m.math = null; }}
                        oninput={(e) => m.previewMath(e.currentTarget.nextElementSibling as HTMLCanvasElement, e.currentTarget.value)} />
                    <canvas width="0" height="0" aria-label="Equation preview"></canvas>
                    <button disabled={!m.math.trim()}>Insert</button>
                    <button type="button" onclick={() => m.math = null}>Cancel</button>
                </form>
            {/if}
            <!-- Right-aligned quiet helpers -->
            <div class="df-right">
                <SpriteLensOverlay mode="chip" from="doc" />
                <AnnoLayers from="doc" />
                <button
                    type="button"
                    class="df-ico"
                    title="Fit sheet in view"
                    aria-label="Fit view"
                    onpointerdown={(e) => e.preventDefault()}
                    onclick={() => m.fitView()}
                >
                    <svg viewBox="0 0 16 16" aria-hidden="true">
                        <path d="M2.5 6 V2.5 H6 M10 2.5 H13.5 V6 M13.5 10 V13.5 H10 M6 13.5 H2.5 V10" />
                    </svg>
                </button>
                <button
                    type="button"
                    class="df-cmd"
                    title="Command palette (⌘K)"
                    onpointerdown={(e) => e.preventDefault()}
                    onclick={() => m.palette()}
                >⌘K</button>
            </div>
        </div>
    </div>
{/if}

<style>
    .math-entry {
        position: fixed; top: 100px; left: 50%; transform: translateX(-50%);
        background: var(--panel); color: var(--text); padding: 16px;
        border: 1px solid var(--border); border-radius: 12px; z-index: 25;
        display: grid; gap: 10px; grid-template-columns: 1fr 1fr;
    }
    .math-entry input, .math-entry canvas { grid-column: span 2; max-width: 75vw; padding: 8px; }
    .math-entry canvas { background: white; }
    .doc-fmtbar {
        flex: none;
        display: flex;
        align-items: center;
        height: 40px;
        min-height: 40px;
        padding: 0 12px;
        background: var(--panel2, #ffffff);
        border-bottom: 1px solid var(--border2);
        color: var(--text);
        font-family: -apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Inter', system-ui, sans-serif;
        font-size: 13px;
        z-index: 30;
        box-sizing: border-box;
        overflow-x: auto;
        overflow-y: hidden;
        scrollbar-width: none;
    }

    .doc-fmtbar::-webkit-scrollbar {
        display: none;
    }

    .df-inner {
        display: flex;
        align-items: center;
        gap: 6px;
        width: 100%;
        min-width: max-content;
    }

    .df-group {
        display: inline-flex;
        align-items: center;
        gap: 2px;
        flex: none;
    }

    .df-right {
        margin-left: auto;
        display: inline-flex;
        align-items: center;
        gap: 4px;
        padding-left: 10px;
        flex: none;
    }

    .df-sep {
        width: 1px;
        height: 18px;
        background: var(--border2);
        margin: 0 3px;
        flex: none;
    }

    .df-kicker {
        font-size: 11.5px;
        font-weight: 500;
        color: var(--dim);
        margin: 0 4px 0 2px;
        user-select: none;
    }

    .df-style {
        height: 28px;
        padding: 0 24px 0 9px;
        border: 1px solid var(--border2);
        border-radius: 7px;
        background: var(--panel);
        color: var(--text);
        font-family: inherit;
        font-size: 12.5px;
        font-weight: 500;
        cursor: pointer;
        appearance: auto;
        transition: background-color 140ms cubic-bezier(0.22, 1, 0.36, 1), border-color 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .df-style:hover {
        background: var(--input);
        border-color: var(--border);
    }

    .df-btn,
    .df-ico,
    .df-cmd {
        height: 28px;
        border: 0;
        border-radius: 7px;
        background: transparent;
        color: var(--text);
        font-family: inherit;
        font-size: 12.5px;
        font-weight: 500;
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 5px;
        padding: 0 8px;
        cursor: pointer;
        white-space: nowrap;
        flex: none;
        transition: background-color 140ms cubic-bezier(0.22, 1, 0.36, 1), color 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .df-mark {
        min-width: 28px;
        padding: 0 6px;
        font-size: 13.5px;
        font-family: Georgia, 'Times New Roman', serif;
    }

    .df-u {
        text-decoration: underline;
        text-underline-offset: 2px;
    }

    .df-ico {
        width: 28px;
        padding: 0;
        color: var(--dim);
    }

    .df-lina {
        color: var(--accent);
    }

    .df-cmd {
        padding: 0 8px;
        color: var(--dim);
        font-size: 12px;
        font-weight: 600;
        border: 1px solid var(--border2);
        background: var(--panel);
    }

    .df-btn:hover,
    .df-ico:hover,
    .df-cmd:hover {
        background: var(--accent-soft);
        color: var(--accent);
    }

    .df-cmd:hover {
        border-color: color-mix(in srgb, var(--accent) 35%, var(--border2));
    }

    .df-ico:disabled {
        opacity: 0.35;
        cursor: default;
        pointer-events: none;
    }

    .df-btn svg,
    .df-ico svg {
        width: 14.5px;
        height: 14.5px;
        fill: none;
        stroke: currentColor;
        stroke-width: 1.75;
        stroke-linecap: round;
        stroke-linejoin: round;
        flex: none;
    }

    @media (max-width: 960px) {
        .df-kicker,
        .df-right {
            display: none;
        }
    }

    @media (max-width: 640px) {
        .doc-fmtbar {
            padding: 0 8px;
            height: 38px;
            min-height: 38px;
        }
        .df-lbl {
            display: none;
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .df-style,
        .df-btn,
        .df-ico,
        .df-cmd {
            transition: none;
        }
    }
</style>
