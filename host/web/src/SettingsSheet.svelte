<script lang="ts">
    // SettingsSheet — categorized right-hand settings drawer over `settingssheet.svelte.lina`.
    // Keeps secondary preferences (theme, paper grid, density, typography, keybindings,
    // sync, signature suite, diagnostics) organized out of the primary top bar.
    import { ui } from './app/state/ui.svelte';
    import { acl } from './app/state/acl.svelte';
    import { vp } from './app/state/vp.svelte';
    import { deskmode } from './app/state/deskmode.gen.svelte';
    import { dialogFocus } from './app/dialogfocus';
    import FontCatalogPicker from './FontCatalogPicker.svelte';
    import { SettingsSheetModel } from './ui/settingssheet.gen.svelte';
    import { flight, flightToggle } from './app/flightrecorder.gen.svelte';

    const m = new SettingsSheetModel();
</script>

{#if deskmode.settingsOpen}
    <div class="ss-scrim" role="presentation" onclick={() => deskmode.closeSettings()}></div>
    <div
        class="ss-drawer"
        role="dialog"
        aria-modal="true"
        aria-label="Settings"
        tabindex="-1"
        data-testid="settings-drawer"
        use:dialogFocus
        onkeydown={(e) => m.onKey(e)}
    >
        <header class="ss-head">
            <h2>Settings</h2>
            <button class="ss-close" aria-label="Close settings" onclick={() => deskmode.closeSettings()}>
                <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 4 L12 12 M12 4 L4 12" /></svg>
            </button>
        </header>


        <div class="ss-tabs" role="tablist" aria-label="Settings sections">
            <button class="ss-tab" role="tab" aria-selected={deskmode.settingsTab === 'appearance'} onclick={() => (deskmode.settingsTab = 'appearance')}>Appearance</button>
            <button class="ss-tab" role="tab" aria-selected={deskmode.settingsTab === 'editor'} onclick={() => (deskmode.settingsTab = 'editor')}>Editor</button>
            <button class="ss-tab" role="tab" aria-selected={deskmode.settingsTab === 'sync'} onclick={() => (deskmode.settingsTab = 'sync')}>Sync</button>
            <button class="ss-tab" role="tab" aria-selected={deskmode.settingsTab === 'tools'} onclick={() => (deskmode.settingsTab = 'tools')}>Tools</button>
        </div>

        <div class="ss-body">
            {#if deskmode.settingsTab === 'appearance'}
                <div class="ss-group">
                    <div class="ss-label">Theme</div>
                    <p class="ss-hint">Crisp white and purple light palette, dark plum, or match your OS.</p>
                    <div class="ss-seg" role="radiogroup" aria-label="Theme">
                        <button role="radio" aria-checked={ui.themePref === 'light'} onclick={() => m.setTheme('light')}>Light</button>
                        <button role="radio" aria-checked={ui.themePref === 'dark'} onclick={() => m.setTheme('dark')}>Dark</button>
                        <button role="radio" aria-checked={ui.themePref === 'system'} onclick={() => m.setTheme('system')}>System</button>
                    </div>
                </div>

                <div class="ss-row">
                    <div>
                        <div class="ss-label">Subtle paper grid</div>
                        <p class="ss-hint">Show a quiet architectural dot grid across the sheet surface.</p>
                    </div>
                    <button
                        class="ss-switch"
                        role="switch"
                        aria-checked={deskmode.paperGrid}
                        aria-label="Subtle paper grid"
                        onclick={() => deskmode.setPaperGrid(!deskmode.paperGrid)}
                    >
                        <span class="ss-knob"></span>
                    </button>
                </div>

                <div class="ss-row">
                    <div>
                        <div class="ss-label">Dark Studio surround</div>
                        <p class="ss-hint">Use a dark neutral backdrop and panels in Studio Desk even in Light Mode.</p>
                    </div>
                    <button
                        class="ss-switch"
                        role="switch"
                        aria-checked={deskmode.studioDark}
                        aria-label="Dark Studio surround"
                        data-testid="studio-dark-toggle"
                        onclick={() => deskmode.setStudioDark(!deskmode.studioDark)}
                    >
                        <span class="ss-knob"></span>
                    </button>
                </div>

                <div class="ss-row">
                    <div>
                        <div class="ss-label">Page setup</div>
                        <p class="ss-hint">Sheet size and orientation for this page.</p>
                    </div>
                    <button
                        class="ss-chip-btn"
                        onclick={(e) => {
                            const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
                            m.openPaperFormat(Math.max(16, r.left - 180), Math.min(window.innerHeight - 360, r.bottom + 8));
                        }}
                    >{m.paperFormatLabel()} ▾</button>
                </div>

                <div class="ss-row">
                    <div>
                        <div class="ss-label">Show code cards</div>
                        <p class="ss-hint">Display live code blocks alongside prose on this page.</p>
                    </div>
                    <button
                        class="ss-switch"
                        role="switch"
                        aria-checked={vp.showCode}
                        aria-label="Show code cards"
                        onclick={() => m.toggleCodeCards()}
                    >
                        <span class="ss-knob"></span>
                    </button>
                </div>

                <div class="ss-group">
                    <div class="ss-label">Interface density</div>
                    <div class="ss-seg" role="radiogroup" aria-label="Density">
                        <button role="radio" aria-checked={deskmode.density === 'comfortable'} onclick={() => deskmode.setDensity('comfortable')}>Comfortable</button>
                        <button role="radio" aria-checked={deskmode.density === 'compact'} onclick={() => deskmode.setDensity('compact')}>Compact</button>
                    </div>
                </div>

                <div class="ss-group">
                    <div class="ss-label">Code font family</div>
                    <div class="ss-seg" role="radiogroup" aria-label="Code font">
                        <button role="radio" aria-checked={ui.codeFace === 'ah'} onclick={() => m.setCodeFace('ah')}>Atkinson</button>
                        <button role="radio" aria-checked={ui.codeFace === 'io'} onclick={() => m.setCodeFace('io')}>Iosevka</button>
                        <button role="radio" aria-checked={ui.codeFace === 'mono'} onclick={() => m.setCodeFace('mono')}>Mono</button>
                    </div>
                </div>

                <div class="ss-row">
                    <div>
                        <div class="ss-label">Code font size</div>
                        <p class="ss-hint">Plane scale for code cards and editors.</p>
                    </div>
                    <div class="ss-stepper">
                        <button aria-label="Decrease font size" onclick={() => m.stepFont(-2)}>−</button>
                        <span>{ui.cardFontPx}px</span>
                        <button aria-label="Increase font size" onclick={() => m.stepFont(2)}>+</button>
                    </div>
                </div>

                <div class="ss-row">
                    <div>
                        <div class="ss-label">Curated prose font</div>
                        <p class="ss-hint">Verified serif or sans face for prose cards.</p>
                    </div>
                    <FontCatalogPicker />
                </div>

                <div class="ss-row">
                    <div>
                        <div class="ss-label">Full Typst font set</div>
                        <p class="ss-hint">Load extended math and script glyphs (~4.4 MB).</p>
                    </div>
                    <button
                        class="ss-switch"
                        role="switch"
                        aria-checked={ui.fullFonts}
                        disabled={ui.fontsBusy}
                        aria-label="Full Typst font set"
                        onclick={() => m.toggleFullFonts()}
                    >
                        <span class="ss-knob"></span>
                    </button>
                </div>

                <div class="ss-group">
                    <div class="ss-label">Meaning palette</div>
                    <div class="ss-seg" role="radiogroup" aria-label="Meaning palette">
                        <button role="radio" aria-checked={ui.meaning === 'quiet'} onclick={() => m.setMeaning('quiet')}>Quiet</button>
                        <button role="radio" aria-checked={ui.meaning === 'four'} onclick={() => m.setMeaning('four')}>Four-color</button>
                    </div>
                </div>
            {:else if deskmode.settingsTab === 'editor'}
                <div class="ss-row">
                    <div>
                        <div class="ss-label">Vim keybindings</div>
                        <p class="ss-hint">Modal navigation inside code cards.</p>
                    </div>
                    <button
                        class="ss-switch"
                        role="switch"
                        aria-checked={!!ui.vimKeys}
                        aria-label="Vim keybindings"
                        onclick={() => m.toggleVim()}
                    >
                        <span class="ss-knob"></span>
                    </button>
                </div>

                <div class="ss-row">
                    <div>
                        <div class="ss-label">Wrap code lines on page</div>
                        <p class="ss-hint">Code cards grow to fit long lines. Off: long lines scroll sideways in the card.</p>
                    </div>
                    <button
                        class="ss-switch"
                        role="switch"
                        aria-checked={ui.wrapCode}
                        aria-label="Wrap code lines on page"
                        data-testid="wrap-code"
                        onclick={() => m.toggleWrapCode()}
                    >
                        <span class="ss-knob"></span>
                    </button>
                </div>

                <div class="ss-row">
                    <div>
                        <div class="ss-label">Indentation view</div>
                        <p class="ss-hint">Hide braces visually while keeping braced source.</p>
                    </div>
                    <button
                        class="ss-switch"
                        role="switch"
                        aria-checked={ui.codeStyle === 'indent'}
                        aria-label="Indentation view"
                        onclick={() => m.toggleCodeIndent()}
                    >
                        <span class="ss-knob"></span>
                    </button>
                </div>

                <div class="ss-row">
                    <div>
                        <div class="ss-label">Word logical operators</div>
                        <p class="ss-hint">Display and / or / not instead of && / || / !.</p>
                    </div>
                    <button
                        class="ss-switch"
                        role="switch"
                        aria-checked={ui.opsWords}
                        aria-label="Word logical operators"
                        onclick={() => m.toggleOpsWords()}
                    >
                        <span class="ss-knob"></span>
                    </button>
                </div>

                <div class="ss-row">
                    <div>
                        <div class="ss-label">Deep subscripts</div>
                        <p class="ss-hint">Fold nested const patterns into typographic subscripts.</p>
                    </div>
                    <button
                        class="ss-switch"
                        role="switch"
                        aria-checked={ui.subDeep}
                        aria-label="Deep subscripts"
                        onclick={() => m.toggleSubDeep()}
                    >
                        <span class="ss-knob"></span>
                    </button>
                </div>

                <div class="ss-group">
                    <div class="ss-label">Code glyph display</div>
                    <p class="ss-hint">Show Lina identifiers as words or paired glyphs. Your saved source text stays unchanged.</p>
                    <div class="ss-seg" role="radiogroup" aria-label="Code glyph display">
                        <button
                            role="radio"
                            aria-checked={ui.glyphView !== 'glyphs'}
                            data-testid="glyph-view-words"
                            onclick={() => m.setGlyphView('words')}
                        >Words</button>
                        <button
                            role="radio"
                            aria-checked={ui.glyphView === 'glyphs'}
                            data-testid="glyph-view-glyphs"
                            onclick={() => m.setGlyphView('glyphs')}
                        >Glyphs</button>
                    </div>
                </div>

                <div class="ss-group">
                    <div class="ss-label">Quick shortcuts</div>
                    <dl class="ss-keys">
                        <div><dt>Command palette</dt><dd>⌘K or Space</dd></div>
                        <div><dt>Undo / Redo</dt><dd>Z / Y</dd></div>
                        <div><dt>Switch pages</dt><dd>[ / ]</dd></div>
                        <div><dt>Link graph</dt><dd>M</dd></div>
                    </dl>
                </div>
            {:else if deskmode.settingsTab === 'sync'}
                <div class="ss-group">
                    <div class="ss-label">Write signature suite</div>
                    <p class="ss-hint">Post-quantum ML-DSA-44 batching or classical Ed25519.</p>
                    <div class="ss-seg" role="radiogroup" aria-label="Signature suite">
                        <button role="radio" aria-checked={m.sigSuite === 'pq'} onclick={() => m.setSigSuite('pq')}>ML-DSA-44</button>
                        <button role="radio" aria-checked={m.sigSuite === 'classical'} onclick={() => m.setSigSuite('classical')}>Ed25519</button>
                    </div>
                </div>

                <div class="ss-links">
                    <button class="ss-action" onclick={() => m.openProfiles()}>
                        <span>Switch browser profile</span>
                        <span class="ss-arrow">›</span>
                    </button>
                    <button class="ss-action" onclick={() => m.openConnect()}>
                        <span>Beam, call, and linked devices</span>
                        <span class="ss-arrow">›</span>
                    </button>
                </div>

                <div class="ss-group">
                    <div class="ss-label">Export and backup</div>
                    <div class="ss-links">
                        <button class="ss-action" onclick={() => m.runExport('export.page')}>
                            <span>Export current page (.loro)</span>
                            <span class="ss-arrow">↓</span>
                        </button>
                        <button class="ss-action" onclick={() => m.runExport('export.darkly')}>
                            <span>Export artwork (.darkly)</span>
                            <span class="ss-arrow">↓</span>
                        </button>
                        <button class="ss-action" onclick={() => m.runExport('export.everything')}>
                            <span>Export entire workspace (.zip)</span>
                            <span class="ss-arrow">↓</span>
                        </button>
                    </div>
                </div>
            {:else}
                <button class="ss-agent" data-testid="settings-connect-agent" onclick={() => deskmode.openKeycards()}>
                    <span class="ss-agent-key" aria-hidden="true">⚿</span>
                    <span><strong>Connect an agent</strong><br /><small>Create or revoke an agent key.</small></span>
                </button>
                <div class="ss-row">
                    <div>
                        <div class="ss-label">Show classic tool rail</div>
                        <p class="ss-hint">Reveal the legacy multi-lens ribbon alongside the Desk chrome.</p>
                    </div>
                    <button
                        class="ss-switch"
                        role="switch"
                        aria-checked={deskmode.legacyRail}
                        aria-label="Show classic tool rail"
                        onclick={() => deskmode.setLegacyRail(!deskmode.legacyRail)}
                    >
                        <span class="ss-knob"></span>
                    </button>
                </div>

                <div class="ss-row">
                    <div>
                        <div class="ss-label">Fit A4 to letter on print</div>
                        <p class="ss-hint">Scale sheets to fit US Letter paper instead of 1:1.</p>
                    </div>
                    <button
                        class="ss-switch"
                        role="switch"
                        aria-checked={ui.printFit}
                        aria-label="Fit A4 to letter"
                        onclick={() => m.togglePrintFit()}
                    >
                        <span class="ss-knob"></span>
                    </button>
                </div>

                <div class="ss-row">
                    <div>
                        <div class="ss-label">Flight recorder</div>
                        <p class="ss-hint">Keep the last 30 seconds of input, sync and errors on this device, secrets redacted, to export as a replay fixture.</p>
                    </div>
                    <button
                        class="ss-switch"
                        role="switch"
                        aria-checked={flight.on}
                        aria-label="Flight recorder"
                        data-testid="flight-recorder-toggle"
                        onclick={() => flightToggle(!flight.on)}
                    >
                        <span class="ss-knob"></span>
                    </button>
                </div>

                <div class="ss-group">
                    <div class="ss-label">Print raster resolution</div>
                    <div class="ss-seg" role="radiogroup" aria-label="Print DPI">
                        <button role="radio" aria-checked={ui.printDpi === 300} onclick={() => m.setPrintDpi(300)}>300 DPI</button>
                        <button role="radio" aria-checked={ui.printDpi === 600} onclick={() => m.setPrintDpi(600)}>600 DPI</button>
                    </div>
                </div>

                <div class="ss-links">
                    <button class="ss-action" onclick={() => m.openToolbar()}>
                        <span>Customize toolbar layout</span>
                        <span class="ss-arrow">›</span>
                    </button>
                    <button class="ss-action" onclick={() => m.openConsole()}>
                        <span>Open diagnostic console</span>
                        <span class="ss-arrow">›</span>
                    </button>
                    <button class="ss-action" onclick={() => m.openDiff()}>
                        <span>WASM differential executor</span>
                        <span class="ss-arrow">›</span>
                    </button>
                    <button class="ss-action" data-testid="settings-clear-history" onclick={() => m.clearHistory()}>
                        <span>{acl.historyArmed ? 'Confirm: clear this page’s history' : 'Clear this page’s history'}</span>
                        <span class="ss-arrow">🧹</span>
                    </button>
                </div>
            {/if}
        </div>
    </div>
{/if}

<style>
    .ss-scrim {
        position: fixed;
        inset: 0;
        z-index: 60;
        background: rgba(15, 18, 26, 0.3);
        backdrop-filter: blur(2px);
    }

    .ss-drawer {
        position: fixed;
        top: 0;
        right: 0;
        bottom: 0;
        z-index: 62;
        width: min(392px, 100vw);
        background: var(--panel2, #ffffff);
        color: var(--text);
        border-left: 1px solid var(--border2);
        box-shadow: -16px 0 48px rgba(15, 23, 42, 0.18);
        display: flex;
        flex-direction: column;
        font-family: -apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Inter', system-ui, sans-serif;
    }

    .ss-head {
        display: flex;
        align-items: center;
        justify-content: space-between;
        padding: 16px 18px 12px;
        border-bottom: 1px solid var(--border2);
    }

    .ss-head h2 {
        margin: 0;
        font-size: 16px;
        font-weight: 600;
        letter-spacing: -0.015em;
    }

    .ss-close {
        width: 32px;
        height: 32px;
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

    .ss-close:hover {
        background: var(--panel);
        color: var(--text);
    }

    .ss-close svg {
        width: 15px;
        height: 15px;
        fill: none;
        stroke: currentColor;
        stroke-width: 2;
        stroke-linecap: round;
    }

    .ss-agent {
        display: flex;
        gap: 10px;
        align-items: center;
        margin: 10px 14px 0;
        padding: 10px 12px;
        text-align: left;
        font: inherit;
        color: var(--text);
        background: var(--accent-soft);
        border: 1px solid var(--accent);
        border-radius: 10px;
        cursor: pointer;
    }
    .ss-agent small {
        color: var(--dim);
    }
    .ss-agent-key {
        font-size: 20px;
        color: var(--accent);
    }

    .ss-tabs {
        display: flex;
        gap: 4px;
        padding: 10px 14px;
        border-bottom: 1px solid var(--border2);
        background: var(--panel);
    }

    .ss-tab {
        flex: 1 1 0;
        height: 30px;
        border: 0;
        border-radius: 7px;
        background: transparent;
        color: var(--dim);
        font-family: inherit;
        font-size: 12.5px;
        font-weight: 500;
        cursor: pointer;
        transition: background-color 140ms cubic-bezier(0.22, 1, 0.36, 1), color 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .ss-tab:hover {
        color: var(--text);
    }

    .ss-tab[aria-selected='true'] {
        background: var(--panel2);
        color: var(--accent);
        font-weight: 600;
        box-shadow: 0 1px 2px rgba(15, 23, 42, 0.08);
    }

    .ss-body {
        flex: 1 1 auto;
        overflow-y: auto;
        padding: 16px 18px 28px;
        display: flex;
        flex-direction: column;
        gap: 18px;
    }

    .ss-group {
        display: flex;
        flex-direction: column;
        gap: 8px;
    }

    .ss-row {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 14px;
        padding-bottom: 14px;
        border-bottom: 1px solid var(--border3);
    }

    .ss-label {
        font-size: 13.5px;
        font-weight: 600;
        color: var(--text);
    }

    .ss-hint {
        margin: 2px 0 0;
        font-size: 12px;
        color: var(--dim);
        line-height: 1.4;
    }

    .ss-seg {
        display: grid;
        grid-auto-flow: column;
        grid-auto-columns: 1fr;
        gap: 2px;
        padding: 3px;
        border-radius: 9px;
        background: var(--panel);
        border: 1px solid var(--border2);
    }

    .ss-seg button {
        height: 30px;
        border: 0;
        border-radius: 7px;
        background: transparent;
        color: var(--dim);
        font-family: inherit;
        font-size: 12.5px;
        font-weight: 500;
        cursor: pointer;
        transition: background-color 140ms cubic-bezier(0.22, 1, 0.36, 1), color 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .ss-seg button[aria-checked='true'] {
        background: var(--panel2);
        color: var(--accent);
        font-weight: 600;
        box-shadow: 0 1px 2px rgba(15, 23, 42, 0.08);
    }

    .ss-switch {
        width: 42px;
        height: 24px;
        padding: 2px;
        border: 0;
        border-radius: 999px;
        background: var(--border);
        display: inline-flex;
        align-items: center;
        cursor: pointer;
        flex: none;
        transition: background-color 160ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .ss-switch[aria-checked='true'] {
        background: var(--accent-fill, var(--accent));
    }

    .ss-knob {
        width: 20px;
        height: 20px;
        border-radius: 50%;
        background: #ffffff;
        box-shadow: 0 1px 3px rgba(0, 0, 0, 0.2);
        transform: translateX(0);
        transition: transform 160ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .ss-switch[aria-checked='true'] .ss-knob {
        transform: translateX(18px);
    }

    .ss-stepper {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding: 2px 4px;
        border: 1px solid var(--border2);
        border-radius: 8px;
        background: var(--panel);
        font-variant-numeric: tabular-nums;
    }

    .ss-stepper button {
        width: 26px;
        height: 26px;
        border: 0;
        border-radius: 6px;
        background: var(--panel2);
        color: var(--text);
        font-size: 14px;
        cursor: pointer;
    }

    .ss-stepper span {
        min-width: 38px;
        text-align: center;
        font-size: 12.5px;
        font-weight: 600;
    }

    .ss-chip-btn {
        height: 32px;
        padding: 0 11px;
        border: 1px solid var(--border2);
        border-radius: 8px;
        background: var(--panel);
        color: var(--text);
        font-family: inherit;
        font-size: 12.5px;
        font-weight: 500;
        cursor: pointer;
        white-space: nowrap;
        flex: none;
        transition: background-color 140ms cubic-bezier(0.22, 1, 0.36, 1), border-color 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .ss-chip-btn:hover {
        background: var(--input);
        border-color: var(--border);
    }

    .ss-links {
        display: flex;
        flex-direction: column;
        gap: 6px;
    }

    .ss-action {
        width: 100%;
        height: 40px;
        padding: 0 12px;
        border: 1px solid var(--border2);
        border-radius: 10px;
        background: var(--panel);
        color: var(--text);
        font-family: inherit;
        font-size: 13px;
        font-weight: 500;
        display: flex;
        align-items: center;
        justify-content: space-between;
        cursor: pointer;
        transition: background-color 140ms cubic-bezier(0.22, 1, 0.36, 1), border-color 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .ss-action:hover {
        background: var(--input);
        border-color: var(--border);
    }

    .ss-arrow {
        color: var(--dim);
        font-size: 15px;
    }

    .ss-keys {
        margin: 0;
        display: flex;
        flex-direction: column;
        gap: 8px;
        padding: 12px;
        border-radius: 10px;
        background: var(--panel);
        border: 1px solid var(--border2);
    }

    .ss-keys > div {
        display: flex;
        justify-content: space-between;
        align-items: center;
        font-size: 12.5px;
    }

    .ss-keys dt {
        color: var(--dim);
    }

    .ss-keys dd {
        margin: 0;
        font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
        font-size: 12px;
        font-weight: 600;
        color: var(--text);
    }

    .ss-row :global(.fontpick) {
        min-width: 168px;
        width: 176px;
        flex: none;
        height: 32px;
        padding: 0 8px;
        border-radius: 8px;
        font-size: 12.5px;
    }

    @media (prefers-reduced-motion: reduce) {
        .ss-close,
        .ss-tab,
        .ss-seg button,
        .ss-switch,
        .ss-knob,
        .ss-action {
            transition: none;
        }
    }
</style>
