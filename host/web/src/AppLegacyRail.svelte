<script lang="ts">
    import UiIcon from './UiIcon.svelte';
    import { APP_NAME } from './brand.ts';
    import { warm } from './bootload.svelte';
    import { codeFontOf } from './cmfont.gen';
    import { brushThumb } from './thumbs';
    import { cmapCss } from './gradient';
    import { BRUSH_GROUPS, needsSource } from './brushkit';
    import { kritaBrushes, kritaThumb } from './kritakit.svelte';
    import { brushPages, openBrushPage, forkBrushAsPage } from './brushpages.gen.svelte';
    import { fx } from './app/state/fx.svelte';
    import { scopeToggle, habitToggle, habitDown, setSonifPanel, sonif } from './sonif.svelte';
    import { VERIFY_CONF } from './sweephost';
    import { dalBadges, pct } from './covmodel';
    import { fade } from 'svelte/transition';
    import { ASSISTANT_AGENT_PORT } from './assistantkit';
    import { lfmState, webgpuOk } from './lfmkit';
    import { upstream } from './app/upstream.gen.svelte';
    import { files } from './app/state/files.svelte';
    import { authors } from './histkit';
    import { PALETTE, LENSES, LENS_SLOTS, LENS_LEAD, LENS_INK, LENS_SWATCHES } from './lenses';
    import { isTapeCard } from './cardpayload';
    import { fzGlyph } from './app/simcard';
    import { toolBars } from './app/toolbars.svelte';
    import { acl } from './app/state/acl.svelte';
    import { agent } from './app/state/agent.svelte';
    import { app } from './app/state/app.svelte';
    import { av } from './app/state/av.svelte';
    import { deck } from './app/state/deck.svelte';
    import { desk } from './app/state/desk.svelte';
    import { game } from './app/state/game.svelte';
    import { insp } from './app/state/insp.svelte';
    import { hist } from './app/state/hist.svelte';
    import { net } from './app/state/net.svelte';
    import { pen } from './app/state/pen.svelte';
    import { play } from './app/state/play.svelte';
    import { sim } from './app/state/sim.svelte';
    import { soc } from './app/state/soc.svelte';
    import { ui } from './app/state/ui.svelte';
    import { vp } from './app/state/vp.svelte';
    import { deskmode } from './app/state/deskmode.gen.svelte';
    import { cycleBotEngine, setBotWatch, copyAssistantSummon, copyAssistantMcp, openAssistantTab } from './app/assistant';
    import { checkKey } from './app/gpugate';
    import { pickBrush, penSettingsFor, setPenSetting, setJitter, setPenCmap, resetPen, toggleStrokeEdit, onKritaFiles, forgetKrita } from './app/pen';
    import { verifyFaults, playWitness, playVerifyRun, playBot, toggleVerify, pinWitness } from './app/sim';
    import { pick } from './app/pick';
    import { centerPlane, resize } from './app/view';
    import { ownDeskHref, yardHref } from './app/callui';
    import { helpOff, fbToggle } from './app/feedback';
    import { connectToggle } from './app/connect';
    import { libraryKeyOf } from './app/library';
    import { cardMapH, miniGo } from './app/minimap';
    import { nudgeInk, fontScrub, commitFontEdit, focusEl, setFullFonts } from './app/fonts';
    import { toggleChrome, ribToggle, ribAutoclose } from './app/chrome';
    import { secColor, btnColor, toolColor, pickDraw } from './app/lens';
    import { screenInkClear } from './app/screenink';
    import { toggleMobileEdit, arranging } from './app/editmode';
    import { displayColor, themeLabel, to255 } from './app/theme';
    import { openCmdMenu } from './app/cmdmenu';
    import { openHereMenuBelow, newCardPress } from './app/heremenu';
    import { pageTrail } from './app/navigate.svelte';
    import { forkLibraryPage, reviewNextMergeConflict } from './app/patches';
    import { tabArrows } from './app/dialogfocus';
    import { setBotEars, setBotEyes, openAgentTalk, sendClipboardTalk } from './app/talk';
    import { annoCycle } from './app/annos';
    import { colorDropDown } from './app/painttools';
    import { symCycle, symSetSpokes, symSetMirror, symRecentre } from './app/symmetry';
    import { SYM_LABEL } from './symmetry';
    import { STAB_MAX, parseStrength, saveStrength } from './stabilize';
    import { printMemo } from './app/memo';
    import { pickGame, playMenuKey } from './app/gamestart';
    import { playTape } from './app/replay';
    import * as cmdReg from './app/commands';
    import { openCkOps, jumpCheck } from './app/checks';
    import { openCam } from './app/webcam';
    import QuickdialTrigger from './QuickdialTrigger.svelte';

    let { mode, m }: { mode: 'draw' | 'rail'; m: any } = $props();
</script>

{#snippet toolIco(n: string)}
    {#if n === 'cursor'}<svg class="tbi" viewBox="0 0 16 16"><path d="M4.5 2.2 L13.2 9.2 L8.8 9.5 L10.8 13.9 L8.9 14.6 L6.9 10.1 L4.5 12.7 Z" fill="currentColor"/></svg>
    {:else if n === 'draw'}<svg class="tbi" viewBox="0 0 16 16"><path d="M10.6 1.9 L14.1 5.4 L6.2 13.3 L2.2 14.8 L3.7 10.8 Z" fill="currentColor"/></svg>
    {:else if n === 'move'}<svg class="tbi" viewBox="0 0 16 16"><path d="M8 1.2 L10.8 4 L9.3 4 L9.3 6.7 L12 6.7 L12 5.2 L14.8 8 L12 10.8 L12 9.3 L9.3 9.3 L9.3 12 L10.8 12 L8 14.8 L5.2 12 L6.7 12 L6.7 9.3 L4 9.3 L4 10.8 L1.2 8 L4 5.2 L4 6.7 L6.7 6.7 L6.7 4 L5.2 4 Z" fill="currentColor"/></svg>
    {:else if n === 'select'}<svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="M8 2.2 C12.5 2.2 14.4 4.6 13.6 7.2 C12.8 9.8 9.6 10.6 7 10.4 C4 10.2 1.8 8.6 2.4 6 C3 3.4 5.6 2.2 8 2.2 Z" stroke-dasharray="2.4 1.8"/><path d="M5.2 10.2 C4.4 11.6 4.6 13 5.6 14"/></svg>
    {:else if n === 'transform'}<svg class="tbi" viewBox="0 0 16 16"><rect x="3" y="3" width="10" height="10" rx="1.2" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="M3 1.2 h2.6 M13 1.2 v2.6 M13 14.8 h-2.6 M3 14.8 v-2.6" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" fill="none"/><rect x="6.1" y="6.1" width="3.8" height="3.8" fill="currentColor"/></svg>
    {:else if n === 'sprite'}<svg class="tbi" viewBox="0 0 16 16"><rect x="2.2" y="2.2" width="11.6" height="11.6" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.7" stroke-dasharray="2.6 2"/><path d="M5.2 8 L10.8 8 M8 5.2 L8 10.8" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/></svg>
    {:else if n === 'audio'}<svg class="tbi" viewBox="0 0 16 16"><rect x="6.4" y="1.6" width="3.2" height="7" rx="1.6" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="M4.4 7.6 C4.4 10.2 5.9 11.6 8 11.6 C10.1 11.6 11.6 10.2 11.6 7.6 M8 11.6 L8 14.2 M5.6 14.2 L10.4 14.2" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/></svg>
    {:else if n === 'level'}<svg class="tbi" viewBox="0 0 16 16"><rect x="1.8" y="1.8" width="12.4" height="12.4" rx="1.2" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="M6 1.8 V14.2 M10.2 1.8 V14.2 M1.8 6 H14.2 M1.8 10.2 H14.2" stroke="currentColor" stroke-width="1.3"/><rect x="6.1" y="6.1" width="4" height="4" fill="currentColor"/></svg>
    {:else if n === 'portal'}<svg class="tbi" viewBox="0 0 16 16"><rect x="1.8" y="1.8" width="12.4" height="12.4" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.7"/><rect x="5.4" y="5.4" width="7.2" height="7.2" rx="1" fill="none" stroke="currentColor" stroke-width="1.4" stroke-dasharray="2 1.6"/></svg>
    {:else if n === 'cam'}<svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="1.3" y="4.2" width="13.4" height="9.4" rx="1.6"/><circle cx="8" cy="8.9" r="2.6"/><path d="M5.4 4.2 L6.3 2.5 H9.7 L10.6 4.2"/></svg>
    {:else if n === 'edit'}<svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M5 2.2 V13.8"/><path d="M3.2 2.2 H6.8"/><path d="M3.2 13.8 H6.8"/><path d="M8.4 4.5 H12.2"/><path d="M8.4 8 H11.4"/><path d="M8.4 11.5 H12.2"/></svg>
    {/if}
{/snippet}
    {#snippet fbIco()}
        <!-- The feedback glyph — a speech bubble so it stops reading as
             the ✐ draw lens's pencil. -->
        <svg class="fbico" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M3.6 2.4 h8.8 a2 2 0 0 1 2 2 v4.2 a2 2 0 0 1 -2 2 h-8.8 a2 2 0 0 1 -2 -2 v-4.2 a2 2 0 0 1 2 -2 Z" />
            <path d="M4.9 10.5 L4.5 13.9 L7.3 10.5" />
            <path d="M5.2 5.5 h5.6 M5.2 7.7 h3.6" />
        </svg>
    {/snippet}
    {#snippet signalBars()}
        <svg class="sigbars" viewBox="0 0 14 12" aria-hidden="true">
            {#each [1, 2, 3] as b (b)}
                <rect x={(b - 1) * 5} y={12 - b * 4} width="3.6" height={b * 4} rx="0.8" fill="currentColor" opacity={net.connectSignal >= b ? 1 : 0.28} />
            {/each}
        </svg>
    {/snippet}
    {#snippet layerStack()}
        <!-- Studio-crafted layer stack shared by Studio Desk's right drawer
             and the legacy layers dock. -->
        {#await import('./LayersPanel.svelte') then { default: LayersPanel }}
            <LayersPanel studio={deskmode.desk === 'studio'} dark={deskmode.studioIsDark} />
        {/await}
    {/snippet}
    {#snippet toolBtn(id: string)}
        <!-- One rail button per tool id — the rail's `order` array calls
             this once per entry. `tcol` + `--toolc` carry the tool's
             quiet hue: icon tint normally, the underline when active. -->
        {@const tint = toolColor(ui.lens, id)}
        {#if id === 'cursor'}
            <button class="tb tcol" style:--toolc={tint} class:active={app.tool === 'cursor'} title="cursor — click [[links]], drag to pan · tap `v` · hold `v` to talk to the agent" onclick={() => (app.tool = 'cursor')}>
                {@render toolIco('cursor')}
            </button>
        {:else if id === 'draw'}
            <button
                class="tb tcol"
                style:--toolc={tint}
                class:active={app.tool === 'draw'}
                title={ui.lens === 'code'
                    ? 'comment ink — strokes land on your last ink layer, or a `comment` layer when only the code pen is there · `b`'
                    : ui.lens === 'debug'
                      ? 'markup pen — draws on the screen above everything; page ink untouched · `b`'
                      : 'draw ink — `b`'}
                onclick={() => pickDraw()}
            >
                {@render toolIco('draw')}
            </button>
        {:else if id === 'move'}
            <button class="tb tcol" style:--toolc={tint} class:active={app.tool === 'move'} disabled={app.gpuReduced} title={app.gpuReduced ? 'move needs the GPU canvas — reduced mode' : 'move a layer — `w`'} onclick={() => (app.tool = 'move')}>
                {@render toolIco('move')}
            </button>
        {:else if id === 'select'}
            <!-- r[impl ink.lasso] -->
            <button class="tb tcol" style:--toolc={tint} class:active={app.tool === 'select'} disabled={app.gpuReduced} title={app.gpuReduced ? 'the stroke lasso needs the GPU canvas — reduced mode' : 'stroke lasso — loop strokes on the active layer, then drag to move, a corner to scale, the knob to turn · `l`'} onclick={() => (app.tool = 'select')}>
                {@render toolIco('select')}
            </button>
        {:else if id === 'transform'}
            <button class="tb tcol" style:--toolc={tint} class:active={app.tool === 'transform'} disabled={app.gpuReduced} title={app.gpuReduced ? 'transform needs the GPU canvas — reduced mode' : 'transform — click a layer or an image, then drag a corner to resize its contents · double-click (or the ⬚ chip) to crop instead · `x`'} onclick={() => (app.tool = 'transform')}>
                {@render toolIco('transform')}
            </button>
        {:else if id === 'sprite'}
            <button class="tb tcol" style:--toolc={tint} class:active={app.tool === 'sprite'} title="sprite frame — drag a named rect; whatever's inside becomes the texture for game::sprite(name) · `s`" onclick={() => (app.tool = 'sprite')}>
                {@render toolIco('sprite')}
            </button>
        {:else if id === 'level'}
            <button class="tb tcol" style:--toolc={tint} class:active={app.tool === 'level'} title="level — drag a rect for a tilemap card; paint it in edit mode with the brush/palette; level(name) reads the grid as a dataframe" onclick={() => (app.tool = app.tool === 'level' ? 'cursor' : 'level')}>
                {@render toolIco('level')}
            </button>
        {:else if id === 'audio'}
            <button class="tb tcol" style:--toolc={tint} class:active={app.tool === 'audio'} title="sample card — drag a rect; edit mode ⏺ records mic audio in, game::sample(name) plays it · `a`" onclick={() => (app.tool = 'audio')}>
                {@render toolIco('audio')}
            </button>
        {:else if id === 'cam'}
            <button
                class="tb tcol"
                style:--toolc={tint}
                class:active={av.camOpen}
                title="photo — webcam preview + snap, or pick a picture file"
                onclick={() => void openCam()}
            >{@render toolIco('cam')}</button>
        {:else if id === 'portal'}
            <button class="tb tcol" style:--toolc={tint} class:active={app.tool === 'portal'} title="portal — drag a rect; the card bakes a view of the page it names and refreshes when that page changes · `o`" onclick={() => (app.tool = app.tool === 'portal' ? 'cursor' : 'portal')}>
                {@render toolIco('portal')}
            </button>
        {/if}
    {/snippet}
    {#snippet railTools()}
        <!-- The tool row — shared by the tools ribbon pop and the
             draw lens's left rail. Renders the lens's saved `order`
             (`literate:toolbar`); the toolbar meta page edits it. -->
        <div class="grp">
            {#each toolBars[ui.lens].order as ent}
                {#if ent === '|'}
                    <i class="tbdiv" aria-hidden="true"></i>
                {:else}
                    {@render toolBtn(ent)}
                {/if}
            {/each}
            {#if ui.mobile && LENS_LEAD[ui.lens].has('edit')}
                <!-- The phone's deliberate way out of read-only. -->
                <button
                    class="tb"
                    class:active={ui.mobileEdit}
                    title="allow editing on this device — a phone is a reader/player by default"
                    onclick={toggleMobileEdit}
                ><svg class="tbi" viewBox="0 0 16 16"><path d="M10.6 1.9 L14.1 5.4 L6.2 13.3 L2.2 14.8 L3.7 10.8 Z" fill="currentColor"/></svg></button>
            {/if}
        </div>
    {/snippet}
    {#snippet railInk()}
        <!-- Palette, nib size, pen picker, eraser — shared by the ink
             ribbon pop and the draw lens's left rail. Size sits above
             the brush list so a long pen menu (draw lens inline, or the
             flyout) never buries the thickness control. -->
        <div class="grp sw">
            {#each PALETTE as c}
                <button
                    class="swatch"
                    class:active={pen.inkColor === c}
                    style="background: rgb({to255(displayColor(c)).slice(0, 3).join(' ')})"
                    onclick={() => { pen.inkColor = c; pen.erase = false; }}
                    aria-label="swatch"
                    title="ink color"
                ></button>
            {/each}
            <!-- r[impl ink.colour-picker] -->
            <button
                class="swatch pickbtn"
                class:active={pen.colorPickOpen}
                style="background: conic-gradient(#f00, #ff0, #0f0, #0ff, #00f, #f0f, #f00)"
                onclick={() => (pen.colorPickOpen = !pen.colorPickOpen)}
                aria-label="colour picker"
                title="colour picker — arbitrary hue, saturation and value, or a hex colour"
            ></button>
        </div>
        {#if pen.colorPickOpen}
            <div class="grp brushsetgrp">
                {#await import('./ColorPick.svelte') then { default: ColorPick }}
                    <ColorPick color={pen.inkColor} onChange={(c) => { pen.inkColor = c; pen.erase = false; }} />
                {/await}
            </div>
        {/if}
        <!-- Paint tools beside the palette: colour drop, eyedropper,
             fill, gradient. Each one tap, then back to the pen with the
             draw tool's button. They sit above the pen list for the
             reason the size does: under it, the draw lens's inline list
             of forty brushes put the eyedropper a full rail-scroll away. -->
        <div class="grp painttools">
            <button
                class="cdrop"
                style:background={pen.inkCss}
                title="colour drop: drag onto the sheet and let go to fill there · hold still on the sheet, then slide left or right for the tolerance"
                aria-label="colour drop"
                onpointerdown={colorDropDown}
            ></button>
            <button class="tb" class:active={app.tool === 'draw' && pen.paintTool === 'pick'} title="eyedropper: tap the sheet to take its colour (cards aren't paint) · or rest a finger on the sheet" aria-label="eyedropper" onclick={() => { const on = pen.paintTool !== 'pick'; pickDraw(); if (on) pen.paintTool = 'pick'; }}><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M10.4 2.4 L13.6 5.6 L11.9 7.3 L8.7 4.1 Z"/><path d="M9.6 5 L3.6 11 L3 13 L5 12.4 L11 6.4"/></svg></button>
            {#if pen.paintTool === 'pick'}
                <!-- r[impl ink.pick.reference] -->
                <button class="tb pickmode" class:active={pen.pickPlate} title="pick from: the merged sheet, or the top plate's own unfaded colour (ink over it does not hide it)" aria-label="pick from plate" onclick={() => (pen.pickPlate = !pen.pickPlate)}>plate</button>
            {/if}
            <button class="tb" class:active={app.tool === 'draw' && pen.paintTool === 'fill'} title="fill: tap a region of the active layer to fill it with the ink colour" aria-label="fill" onclick={() => { const on = pen.paintTool !== 'fill'; pickDraw(); if (on) pen.paintTool = 'fill'; }}><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M2.6 7.6 L7.6 2.6 L12.6 7.6 L7.6 12.6 Z"/><path d="M2.6 7.6 L12.6 7.6"/><path d="M13.6 9.6 Q14.8 11.8 13.6 13 Q12.4 11.8 13.6 9.6 Z" fill="currentColor"/></svg></button>
            <button class="tb" class:active={app.tool === 'draw' && pen.paintTool === 'gradient'} title="gradient: drag across the active layer, ink colour to the end colour" aria-label="gradient" onclick={() => { const on = pen.paintTool !== 'gradient'; pickDraw(); if (on) pen.paintTool = 'gradient'; }}><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><rect x="2.4" y="3.4" width="11.2" height="9.2" rx="1.4"/><path d="M5 3.6 V12.4" stroke-width="2.4"/><path d="M8 3.6 V12.4" stroke-width="1.4"/><path d="M11 3.6 V12.4" stroke-width="0.6"/></svg></button>
            {#if pen.paintTool === 'fill'}
                <input type="range" class="inksize" min="0" max="255" step="1" bind:value={pen.fillTol} aria-label="fill tolerance" title="fill tolerance: how far a colour may stray and still fill" />
                <span class="num" title="fill tolerance">{pen.fillTol}</span>
            {:else if pen.paintTool === 'gradient'}
                <button
                    class="cdrop gend"
                    class:fade={!pen.gradEnd}
                    style:background={pen.gradEnd ? `rgb(${to255(displayColor(pen.gradEnd)).slice(0, 3).join(' ')})` : null}
                    title="gradient end colour: click to swap it with the ink colour · right-click to fade out instead"
                    aria-label="gradient end colour"
                    onclick={() => { const was = pen.gradEnd; pen.gradEnd = pen.inkColor; if (was) pen.inkColor = was; }}
                    oncontextmenu={(ev) => { ev.preventDefault(); pen.gradEnd = null; }}
                ></button>
            {/if}
        </div>
        <div class="grp inksize-row" title="ink size — − / + or drag the slider; the dot is the nib's true size">
            <button
                class="tb inkstep"
                aria-label="ink smaller"
                title="ink size — smaller"
                onclick={() => nudgeInk(-1)}
            >−</button>
            <input
                type="range"
                class="inksize"
                min="0.005"
                max="0.7"
                step="0.001"
                bind:value={pen.brushSize}
                aria-label="ink size"
            />
            <span class="inkdot">
                <i
                    class:erase={pen.erase}
                    style="width:{Math.max(1.5, pen.brushSize * 512 * vp.zoom)}px;height:{Math.max(
                        1.5,
                        pen.brushSize * 512 * vp.zoom,
                    )}px;background:{pen.erase ? 'transparent' : pen.inkCss}"
                ></i>
            </span>
            <button
                class="tb inkstep"
                aria-label="ink larger"
                title="ink size — larger"
                onclick={() => nudgeInk(1)}
            >+</button>
            <span class="num" title="line width in page units">{(pen.brushSize * 512).toFixed(pen.brushSize < 0.02 ? 1 : 0)}</span>
        </div>
        <!-- r[impl comic.panels.tool] The panel cutter: armed, a straight
             drag cuts the panel under it in two. -->
        <div class="grp cuttools">
            <button
                class="tb"
                class:active={pen.cutTool}
                aria-label="cut panels"
                title="cut comic panels: drag a straight line across a panel to split it, leaving a gutter · ink and cards inside a panel stay inside it"
                onclick={() => (pen.cutTool = !pen.cutTool)}
            ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6"><rect x="1.5" y="1.5" width="5.5" height="13" /><rect x="9" y="1.5" width="5.5" height="5.5" /><rect x="9" y="9" width="5.5" height="5.5" /></svg></button>
            {#if pen.cutTool}<span class="num">cut</span>{/if}
        </div>
        <!-- r[impl ink.stabilizer.slider] The stabilizer: how long the
             string between the pen and the line is, off to strong, the
             reader's own setting. -->
        <div class="grp stabtools">
            <span class="num" title="stabilizer">steady</span>
            <input
                type="range"
                class="inksize"
                min="0"
                max={STAB_MAX}
                step="1"
                value={pen.stabStrength}
                oninput={(ev) => { pen.stabStrength = parseStrength(ev.currentTarget.value); saveStrength(pen.stabStrength); }}
                aria-label="stabilizer"
                title="stabilizer: the line trails the pen on a string, so a shaky hand draws a smooth line · left is off, right is strong"
            />
            <span class="num" data-stab={pen.stabStrength}>{pen.stabStrength === 0 ? 'off' : pen.stabStrength}</span>
        </div>
        <!-- r[impl ink.symmetry.toolbar] Symmetry (above the pen list,
             which in the draw lens runs long and covers what follows): one button cycles off,
             mirror left-right, mirror top-bottom, both and radial; radial
             adds its spoke count and the per-spoke mirror; ⊙ brings the
             centre back to the middle of the view. -->
        <div class="grp symtools">
            <button
                class="tb"
                class:active={pen.sym.mode !== 'off'}
                title="symmetry: {SYM_LABEL[pen.sym.mode]} · click for the next (off, mirror ↔, mirror ↕, both, radial) · drag the ringed centre on the sheet to move it"
                aria-label="symmetry"
                data-sym={pen.sym.mode}
                onclick={symCycle}
            ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M8 1.6 V14.4" stroke-dasharray="2 2"/><path d="M6 4 Q2.4 8 6 12"/><path d="M10 4 Q13.6 8 10 12"/></svg></button>
            {#if pen.sym.mode !== 'off'}
                <span class="num" title="symmetry mode">{pen.sym.mode === 'radial' ? `✱${pen.sym.n}` : SYM_LABEL[pen.sym.mode]}</span>
            {/if}
            {#if pen.sym.mode === 'radial'}
                <button class="tb" title="fewer spokes" aria-label="fewer spokes" onclick={() => symSetSpokes(pen.sym.n - 1)}>−</button>
                <button class="tb" title="more spokes" aria-label="more spokes" onclick={() => symSetSpokes(pen.sym.n + 1)}>+</button>
                <button class="tb" class:active={pen.sym.mirror} title="mirror each spoke: on, a kaleidoscope; off, a pinwheel" aria-label="mirror each spoke" onclick={() => symSetMirror(!pen.sym.mirror)}>⇋</button>
            {/if}
            {#if pen.sym.mode !== 'off'}
                <button class="tb" title="put the symmetry centre in the middle of the view" aria-label="centre symmetry" onclick={symRecentre}>⊙</button>
            {/if}
        </div>
        <div class="grp">
            <div class="brushpick">
                <button
                    class="tb brushbtn"
                    class:active={pen.brushMenu}
                    title="pen — {pen.brush}"
                    onclick={() => (pen.brushMenu = !pen.brushMenu)}
                >
                    <canvas class="bthumb" width="96" height="36" use:brushThumb={{ name: pen.brush, ink: pen.inkCss }}></canvas>
                    <span class="dim">▾</span>
                </button>
                <input bind:this={pen.kritaInput} type="file" accept=".kpp,.zip,.bundle" multiple hidden onchange={onKritaFiles} />
                {#if pen.brushMenu || ui.lens === 'draw'}
                    {#if ui.lens !== 'draw'}<div class="scrim" onclick={() => (pen.brushMenu = false)} role="presentation"></div>{/if}
                    <!-- r[impl ink.brush-catalog] -->
                    <ul class="brushlist" class:inline={ui.lens === 'draw'}>
                        {#each BRUSH_GROUPS as grp (grp.name)}
                            <li class="brushgroup">{grp.name}</li>
                            {#each grp.brushes as b}
                                <li>
                                    <button
                                        class="brushrow"
                                        class:active={b === pen.brush}
                                        title={b}
                                        onclick={() => { pickBrush(b); if (ui.lens !== 'draw') pen.brushMenu = false; if (needsSource(b) && !pen.cloneSrc) app.status = 'Clone: Alt-click (or ⚙ → source) where it copies from'; }}
                                    >
                                        <canvas class="bthumb" width="96" height="36" use:brushThumb={{ name: b, ink: pen.inkCss }}></canvas>
                                        <span>{b}</span>
                                    </button>
                                </li>
                            {/each}
                        {/each}
                        {#if brushPages.customBrushes.length}
                            <li class="brushgroup">Custom Brushes</li>
                            {#each brushPages.customBrushes as cb (cb.pageName)}
                                <li>
                                    <button
                                        class="brushrow"
                                        class:active={cb.name === pen.brush}
                                        title="{cb.name} ({cb.pageName})"
                                        data-custom-brush={cb.name}
                                        onclick={() => { pickBrush(cb.name); if (ui.lens !== 'draw') pen.brushMenu = false; }}
                                    >
                                        <canvas class="bthumb" width="96" height="36" use:brushThumb={{ name: cb.name, ink: pen.inkCss }}></canvas>
                                        <span>{cb.name}</span>
                                    </button>
                                </li>
                            {/each}
                        {/if}
                        <!-- imported Krita presets (kritakit.svelte.ts): .kpp files
                             the painter loaded, kept per browser -->
                        {#if kritaBrushes.length}
                            <li class="brushgroup">Imported</li>
                            {#each kritaBrushes as b (b.id)}
                                <li class="kritarow">
                                    <button
                                        class="brushrow"
                                        class:active={b.name === pen.brush}
                                        title={b.name}
                                        data-krita={b.id}
                                        onclick={() => { pickBrush(b.name); if (ui.lens !== 'draw') pen.brushMenu = false; }}
                                    >
                                        {#if kritaThumb(b)}
                                            <img class="bthumb" src={kritaThumb(b)} alt="" />
                                        {:else}
                                            <canvas class="bthumb" width="96" height="36" use:brushThumb={{ name: b.name, ink: pen.inkCss }}></canvas>
                                        {/if}
                                        <span>{b.name}</span>
                                    </button>
                                    <button
                                        class="kx"
                                        title="forget {b.name}"
                                        aria-label="forget {b.name}"
                                        onclick={() => forgetKrita(b.id)}
                                    >×</button>
                                </li>
                            {/each}
                        {/if}
                        <li>
                            <button
                                class="brushrow importrow"
                                title="inspect or edit {pen.brush}'s live Brush Page"
                                onclick={() => { pen.brushMenu = false; void openBrushPage(pen.brush); }}
                            >
                                <span class="importplus">✎</span>
                                <span class="dim">Edit Brush Page…</span>
                            </button>
                        </li>
                        <li>
                            <button
                                class="brushrow importrow"
                                title="fork {pen.brush} as a custom Brush Page"
                                onclick={() => { pen.brushMenu = false; void forkBrushAsPage(pen.brush, ''); }}
                            >
                                <span class="importplus">⑂</span>
                                <span class="dim">Fork as Custom Brush…</span>
                            </button>
                        </li>
                        <li>
                            <button
                                class="brushrow importrow"
                                title="import Krita brushes — a .kpp preset, or a zip of them"
                                onclick={() => pen.kritaInput?.click()}
                            >
                                <span class="importplus">＋</span>
                                <span class="dim">import Krita .kpp…</span>
                            </button>
                        </li>
                    </ul>
                {/if}
            </div>
            <button class="tb" class:active={pen.brushSetOpen} title="brush settings: {pen.brush}'s own controls and colour jitter, kept with each stroke" aria-label="brush settings" onclick={() => (pen.brushSetOpen = !pen.brushSetOpen)}><UiIcon name="settings" /></button>
            <!-- r[impl ink.gradient-stroke.editor] -->
            <button class="tb" class:active={pen.gradOpen || pen.penCmap.on} title="gradient stroke: each stroke runs through a series of colours, kept with the stroke{pen.penCmap.on ? ' (on)' : ''}" aria-label="gradient stroke" data-gradient-toggle onclick={() => (pen.gradOpen = !pen.gradOpen)}><span class="gradchip" class:off={!pen.penCmap.on} style:background={cmapCss(pen.penCmap.cmap, displayColor)}></span></button>
            <!-- r[impl ink.stroke-edit] -->
            <button class="tb" class:active={pen.strokeEdit} title="edit last stroke: while on, the brush, colour, size and settings you pick redraw your last stroke" aria-label="edit last stroke" onclick={toggleStrokeEdit}>↺</button>
            <button class="tb tcol" style:--toolc={btnColor('eraser')} class:active={pen.erase} title="erase ink" aria-label="erase" onclick={() => (pen.erase = !pen.erase)}><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="4.6" y="3.6" width="7.4" height="7.4" rx="1.3" transform="rotate(45 8.3 7.3)"/><path d="M2.5 13.8 L13.5 13.8"/></svg></button>
        </div>
        {#if pen.brushSetOpen}
            <div class="grp brushsetgrp">
                {#await import('./BrushPanel.svelte') then { default: BrushPanel }}
                    <BrushPanel
                        brush={pen.brush}
                        ports={pen.brushPorts}
                        settings={penSettingsFor(pen.brush)}
                        jitter={pen.jitter}
                        source={needsSource(pen.brush)}
                        hasSource={!!pen.cloneSrc}
                        picking={pen.pickingSource}
                        onSet={setPenSetting}
                        onJitter={setJitter}
                        onReset={resetPen}
                        onPickSource={() => (pen.pickingSource = !pen.pickingSource)}
                    />
                {/await}
            </div>
        {/if}
        {#if pen.gradOpen}
            <div class="grp brushsetgrp">
                {#await import('./GradientPen.svelte') then { default: GradientPen }}
                    <GradientPen pen={pen.penCmap} palette={PALETTE} ink={pen.inkColor} show={displayColor} onChange={setPenCmap} />
                {/await}
            </div>
        {/if}
        <div class="grp" title="annotate — markup that's yours, never written into the page: off · private fork · announced to friends · public">
            <button
                class="tb tcol"
                style:--toolc={btnColor('annotate')}
                class:active={net.annoMode !== 'off'}
                aria-label="annotate"
                onclick={annoCycle}
            >✎#<span class="dim small">{#if net.annoMode === 'private'}<UiIcon name="lock" size={14} />{:else}{net.annoMode === 'off' ? 'off' : net.annoMode === 'friends' ? '☺' : '#'}{/if}</span></button>
        </div>
    {/snippet}
{#if mode === 'draw'}
        {#if deskmode.legacyRail && ui.lens === 'draw' && !ui.drawingFocus && !ui.guestbookEmbed}
            <!-- Draw lens docks, Krita/Photoshop-style: a tool rail on
                 the left, the layer stack on the right. The rail only
                 exists in ribbon mode — without the ribbon the aside is
                 already that rail. -->
            {#if ui.topChrome}
                <div class="lensleft" style:--toolc={pen.inkCss} role="complementary" aria-label="draw tools">
                    {@render railTools()}
                    {@render railInk()}
                </div>
            {/if}
            <div class="lensright" style:--toolc={secColor('layers')} role="complementary" aria-label="layers">
                {@render layerStack()}
            </div>
        {/if}
{:else}
    {#if deskmode.legacyRail && ui.chromeOn && !ui.readMode && !ui.guestbookEmbed}
    <aside class:ribbon={ui.topChrome} aria-label="tools">
        <!-- Minimal expert chrome: glyphs only, `title` carries the
             explanation. Prose hints were removed — hover a control.
             In ribbon mode (landscape, `literate:ribbon`) each `.rslot`
             shows only its `.rprim` chip; the `.rpop` pops the section. -->
        <div class="lensbar" role="tablist" aria-label="lens" tabindex="-1" onkeydown={tabArrows}>
            {#each LENSES as l (l.id)}
                <button
                    class="tb lensbtn"
                    class:lensact={l.act}
                    class:active={ui.lens === l.id}
                    role="tab"
                    aria-selected={ui.lens === l.id}
                    aria-label={l.name}
                    title={l.hint}
                    onclick={(e) => cmdReg.runCommand(`lens.${l.id}`, e.isTrusted)}
                >{l.glyph}<span class="lensname">{l.name}</span></button>
            {/each}
        </div>
        {#if net.libraryVisiting}
            <!-- Where-you-are chrome: the mode named, always, with the
                 one-click way home. -->
            <button
                class="tb homechip"
                title="you're on {net.hostWho?.name || 'a'}'s site — click for My pages"
                onclick={() => location.assign(ownDeskHref())}
            ><UiIcon name="home" /> {net.hostWho?.name ? `${net.hostWho.name}'s` : 'their'} site <b>→ My pages</b></button>
        {:else if net.libraryTarget}
            <button
                class="tb homechip"
                title="My pages — this site also has public pages, one click over"
                onclick={() => location.assign(yardHref())}
            ><UiIcon name="home" /> My pages <b>→ site</b></button>
        {/if}
        {#if LENS_LEAD[ui.lens].has('chrome')}
        <button
            class="tb chrometoggle"
            title="hide the tools panel — a ⟨ tab stays on the canvas edge to bring it back"
            onclick={() => toggleChrome(false)}
        ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M9.8 3 L14.2 8 L9.8 13"/></svg></button>
        {/if}
        {#if LENS_LEAD[ui.lens].has('edit')}
        <!-- Docs-style Edit mode — always visible, never buried in the
             tools pop. Active whenever cards are typeable. -->
        <button
            class="tb editmode tcol"
            style:--toolc={toolColor(ui.lens, 'edit')}
            class:active={arranging()}
            disabled={ui.editLocked}
            title={ui.editLocked
                ? 'read-only — a phone views and plays; unlock editing on this device first'
                : arranging()
                  ? 'editing the page — move, resize, add and delete cards · click to read · Tab'
                  : 'edit the page — a bar and a grip on every card · Tab · click a card to type in it'}
            onclick={(e) => cmdReg.runCommand('mode.toggle', e.isTrusted)}
        >{@render toolIco('edit')}<span class="editlabel">{arranging() ? 'Editing' : 'Edit'}</span></button>
        {/if}
        {#if LENS_LEAD[ui.lens].has('newcard')}
        <!-- New card, the discoverable path: drag the ghost onto the
             page and the kind menu opens at the drop; a plain click
             opens it at the view's center. -->
        <button
            class="tb tcol newcard"
            style:--toolc={secColor('layers')}
            disabled={ui.editLocked}
            title={ui.editLocked
                ? 'read-only — a phone views and plays; unlock editing on this device first'
                : 'new card — drag onto the page, the kind menu opens at the drop · a click adds it under the last card · dblclick blank paper does the same'}
            onpointerdown={newCardPress}
            onclick={() => openHereMenuBelow()}
        ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="2.4" y="2.4" width="11.2" height="11.2" rx="1.6"/><path d="M8 5.4 V10.6 M5.4 8 H10.6"/></svg></button>
        {/if}
        {#if LENS_LEAD[ui.lens].has('back')}
        <button
            class="tb"
            class:dim={pageTrail.length === 0}
            title="back a page — every swap pushes the trail; game::back() pops it too"
            onclick={(e) => cmdReg.runCommand('page.back', e.isTrusted)}
        ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M6.5 3.5 L2.5 7.5 L6.5 11.5"/><path d="M2.5 7.5 L10.5 7.5 C13.6 7.6 13.8 9.6 13.8 12 L13.8 13.8"/></svg></button>
        {/if}
        {#if LENS_LEAD[ui.lens].has('pages')}
        <button
            class="pgbtn"
            title="pages — click to switch/create · `[` `]` cycle · click a [[link]] (⌘-click while editing)"
            onclick={(e) => cmdReg.runCommand('page.switcher', e.isTrusted)}
        >
            <span class="pgname" class:tape={!!play.stage}
                >{#if play.stage}◉ “{play.stage.tape.name || 'page'}”{:else}{desk.pageLabelCur}{/if}</span
            ><span class="dim">▾</span>
        </button>
        {/if}
        {#if LENS_LEAD[ui.lens].has('graph')}
        <button
            class="tb tcol"
            style:--toolc={secColor('map')}
            title="map — the link graph of every page you can read · m · SPC f m"
            onclick={(e) => cmdReg.runCommand('page.graph', e.isTrusted)}
        ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="4" cy="4" r="1.8"/><circle cx="12" cy="3.4" r="1.8"/><circle cx="8" cy="9" r="1.8"/><circle cx="3.4" cy="12.6" r="1.8"/><circle cx="12.6" cy="12" r="1.8"/><path d="M5.5 5 L6.6 7.7 M10.5 4.4 L9.2 7.6 M6.5 10.2 L4.8 11.4 M9.7 9.6 L11.2 10.9"/></svg></button>
        {/if}
        {#if LENS_LEAD[ui.lens].has('copy')}
        <button
            class="tb"
            title="copy this page — a new '<name>-copy' page opens with these bytes; the original stays untouched · SPC f c"
            onclick={(e) => cmdReg.runCommand('page.copy', e.isTrusted)}
        ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="5" width="8.6" height="9" rx="1.4"/><path d="M5.2 5 L5.2 3.4 Q5.2 2 6.6 2 L13 2 Q14.4 2 14.4 3.4 L14.4 11 Q14.4 12.4 13 12.4 L11 12.4"/></svg></button>
        {/if}
        {#if LENS_LEAD[ui.lens].has('delete')}
        <button
            class="tb"
            title="delete this page — leaves the page list (asks first)"
            onclick={(e) => cmdReg.runCommand('page.delete', e.isTrusted)}
        ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M2.6 4.6 L13.4 4.6"/><path d="M6 4.6 L6 3 Q6 1.9 7 1.9 L9 1.9 Q10 1.9 10 3 L10 4.6"/><path d="M4.2 4.6 L4.9 13.2 Q5 14.2 6 14.2 L10 14.2 Q11 14.2 11.1 13.2 L11.8 4.6"/><path d="M6.8 7.2 L7 11.4 M9.2 7.2 L9 11.4"/></svg></button>
        {/if}
        {#if LENS_LEAD[ui.lens].has('patch') && (hist.patchBranch !== 'main' || hist.patchCount > 0)}
        <button
            class="patchchip"
            title="patchset — this page's named branch · switching stashes your work under its name first, so nothing is lost · SPC f b"
            onclick={(e) => cmdReg.runCommand('page.patchsets', e.isTrusted)}
        ><svg class="tbi pci" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><circle cx="4.2" cy="4" r="1.9"/><circle cx="4.2" cy="12" r="1.9"/><circle cx="11.8" cy="6" r="1.9"/><path d="M4.2 5.9 L4.2 10.1 M11.8 7.9 C11.8 10.6 9.2 10.6 6.4 10.4"/></svg>{hist.patchBranch}</button>
        {/if}
        {#if hist.docParent && LENS_LEAD[ui.lens].has('patch')}
        <button
            class="patchchip"
            class:warn={hist.upstreamStale}
            title="branch of '{hist.docParent.name}' — {hist.pullMode === 'auto' ? 'follows upstream: its edits merge in as they land' : 'manual pulls'} · {hist.pullPending !== null ? `${hist.pullPending} code card${hist.pullPending === 1 ? '' : 's'} would interleave — held for your call` : hist.upstreamStale ? 'upstream is ahead' : 'up to date'} · {hist.docParent.ref} · opens the pull menu (SPC f u pulls directly)"
            onclick={() => (hist.pullMenu = !hist.pullMenu)}
        ><svg class="tbi pci" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M4.2 12.4 C4.2 9.5 6.8 8.9 11.8 8.6 M11.8 8.6 L9.2 6.2 M11.8 8.6 L9.2 11"/><circle cx="4.2" cy="13.2" r="1.7"/><circle cx="12.6" cy="3.4" r="1.7"/></svg>⎇ {hist.docParent.name}{(upstream.tracking ? upstream.count > 0 : hist.upstreamStale) ? ' ↑' : ''}{hist.pullPending !== null ? ' ·held' : ''}{hist.pullMode === 'auto' ? '·auto' : ''}</button>
        {/if}
        {#if app.doc && libraryKeyOf(app.doc.id)}
        <!-- Fork is the visit's main verb — never lens-gated: anyone
             reading someone's page should see "make my own". -->
        <button
            class="patchchip"
            title="Make a copy that is yours: it goes in your pages and follows this page, so the owner's changes reach your copy"
            data-testid="make-my-copy-chip"
            onclick={() => app.doc && void forkLibraryPage(app.doc)}
        ><svg class="tbi pci" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M4.2 12.4 C4.2 9.5 6.8 8.9 11.8 8.6 M11.8 8.6 L9.2 6.2 M11.8 8.6 L9.2 11"/><circle cx="4.2" cy="13.2" r="1.7"/><circle cx="12.6" cy="3.4" r="1.7"/></svg>my copy</button>
        {/if}
        {#if ui.editLocked}
        <span class="ro-anno-note" data-testid="anno-stay-note">Your marks stay on this device</span>
        {/if}
        {#if LENS_LEAD[ui.lens].has('hist')}
        <button
            class="tb tcol"
            style:--toolc={secColor('undo')}
            title="history — states graph, authors, restore · SPC f h"
            onclick={(e) => cmdReg.runCommand('page.history', e.isTrusted)}
        ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><circle cx="8" cy="8" r="6.3"/><path d="M8 4.4 L8 8 L10.9 9.9"/></svg></button>
        {/if}
        {#if ui.lens === 'debug' && game.gameOn}
            <button
                class="tb"
                class:active={insp.open}
                title="frame inspector — the game's current frame as a tree · SPC g i"
                onclick={(e) => cmdReg.runCommand('game.inspect', e.isTrusted)}
            >⌖</button>
        {/if}
        {#if ui.lens === 'debug'}
            <!-- The screenspace lock: debug marks hover over read-only
                 code; one deliberate click opens the page back up. -->
            <button
                class="tb"
                class:active={!ui.debugUnlock}
                title={ui.debugUnlock
                    ? 'page edits unlocked — click to lock again'
                    : 'page locked — the pen marks the screen, code stays read-only · click to allow edits'}
                onclick={() => (ui.debugUnlock = !ui.debugUnlock)}
            ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="3.6" y="7" width="8.8" height="6.4" rx="1.4"/><path d="M5.6 7 L5.6 4.8 C5.6 3.2 6.7 2.1 8 2.1 C9.3 2.1 10.4 3.2 10.4 4.8 L10.4 7"/></svg></button>
        {/if}
        {#if hist.mergeConflicts.length}
            <button
                class="patchchip warn"
                title="merge note — the last patchset merge interleaved these cards (both branches edited them); click to review one in a diff panel"
                onclick={() => void reviewNextMergeConflict()}
            >⇄ {hist.mergeConflicts.length} interleaved</button>
        {/if}
        {#if ui.minimap && !game.gameOn && LENS_SLOTS[ui.lens].has('map')}
            <!-- The map: dim cards on the sheet(s), bright viewport
                 box — click or drag to center the camera there. Near
                 the top so it's on screen when you're lost. -->
            <div class="rslot" style:--toolc={secColor('map')} class:open={ui.ribbonGroup === 'map'}>
            {#if ui.topChrome}
                <button
                    class="tb rprim tcol"
                    title="page map — spatial overview or the ≡ outline"
                    onclick={() => ribToggle('map')}
                ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6"><rect x="1.8" y="2.6" width="12.4" height="10.8" rx="1.4"/><rect x="4.6" y="5.4" width="3.2" height="2.4"/><rect x="9.2" y="7" width="3" height="4"/><rect x="4.6" y="9.6" width="3.2" height="1.6" fill="currentColor" stroke="none"/></svg></button>
            {/if}
            <div class="rpop">
            <div class="grp mmgrp">
                <button
                    class="mmflip"
                    style:color={ui.mmToc ? '' : btnColor('mmflip')}
                    class:active={ui.mmToc}
                    title={ui.mmToc
                        ? 'back to the spatial map'
                        : 'page outline — prose headings, § code sections, canvas titles'}
                    onclick={() => (ui.mmToc = !ui.mmToc)}
                >≡</button>
                {#if ui.mmToc}
                    <div class="mmtoc" role="list" aria-label="page outline">
                        {#each ui.tocEntries as e (e.key)}
                            <button
                                class="tocitem"
                                class:l1={e.level === 1}
                                style:padding-left="{6 + Math.min(e.level - 1, 3) * 12}px"
                                title={e.label}
                                onclick={() => centerPlane(e.x, e.y)}
                            >{e.label}</button>
                        {:else}
                            <div class="tocempty">no headings yet — `= title` in a prose card, `// § name` in code, or a big canvas text</div>
                        {/each}
                    </div>
                {:else}
                    <svg
                        class="minimap"
                        viewBox="{ui.minimap.x} {ui.minimap.y} {ui.minimap.w} {ui.minimap.h}"
                        role="img"
                        aria-label="the page, miniaturized — the bright box is your view · click or drag to go there"
                        onpointerdown={(e) => {
                            e.currentTarget.setPointerCapture(e.pointerId);
                            miniGo(e);
                        }}
                        onpointermove={(e) => {
                            if (e.buttons === 1) miniGo(e);
                        }}
                    >
                        {#each Array(vp.pageCount) as _, k}
                            <rect class="mmsheet" x="0" y={k * vp.sheetStride} width={vp.paperW} height={vp.paperH} />
                        {/each}
                        {#each app.dispCards as c (`${app.cardsDoc ?? ''}:${c.id}`)}
                            <rect class="mmcard" x={c.x} y={c.y} width={c.w} height={cardMapH(c)} />
                        {/each}
                        <rect class="mmview" x={ui.minimap.vp.x} y={ui.minimap.vp.y} width={ui.minimap.vp.w} height={ui.minimap.vp.h} />
                    </svg>
                {/if}
            </div>
            </div>
            </div>
        {/if}
        {#if LENS_SLOTS[ui.lens].has('tools') && !(ui.topChrome && ui.lens === 'draw')}
        <div class="rslot" style:--toolc={toolColor(ui.lens, app.tool)} class:open={ui.ribbonGroup === 'tools'}>
        {#if ui.topChrome}
            <button
                class="tb rprim tcol"
                class:active={app.tool !== 'cursor'}
                title="tools — the active tool shows here; click for the rest (draw `b` · move `w` · text `t` · sprite `s` · sample `a` · portal `o`)"
                onclick={() => ribToggle('tools')}
            >{@render toolIco(app.tool)}</button>
        {/if}
        <div class="rpop" use:ribAutoclose={'tools'}>
        {@render railTools()}
        </div>
        </div>
        {/if}
        {#if LENS_SLOTS[ui.lens].has('undo')}
        <div class="rslot" style:--toolc={secColor('undo')} class:open={ui.ribbonGroup === 'undo'}>
        {#if ui.topChrome}
            <button
                class="tb rprim tcol"
                disabled={!app.undoDepth && !app.redoDepth}
                title="undo/redo — `z` / `y` · `f h` opens the full page history"
                onclick={() => ribToggle('undo')}
            ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M6.2 3 L3.2 6 L6.2 9"/><path d="M3.2 6 L9.8 6 C12.2 6 13.8 7.7 13.8 10 C13.8 12.3 12.2 14 9.8 14 L5.8 14"/></svg></button>
        {/if}
        <div class="rpop">
        <div class="grp">
            <button
                class="tb tcol"
                style:--toolc={btnColor('undo')}
                disabled={!app.undoDepth}
                title="undo — `z` · two-finger tap"
                onclick={(e) => cmdReg.runCommand('edit.undo', e.isTrusted)}
            >
                <svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M6.2 3 L3.2 6 L6.2 9"/><path d="M3.2 6 L9.8 6 C12.2 6 13.8 7.7 13.8 10 C13.8 12.3 12.2 14 9.8 14 L5.8 14"/></svg>
            </button>
            <button
                class="tb tcol"
                style:--toolc={btnColor('redo')}
                disabled={!app.redoDepth}
                title="redo — `y` · three-finger tap"
                onclick={(e) => cmdReg.runCommand('edit.redo', e.isTrusted)}
            >
                <svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M9.8 3 L12.8 6 L9.8 9"/><path d="M12.8 6 L6.2 6 C3.8 6 2.2 7.7 2.2 10 C2.2 12.3 3.8 14 6.2 14 L10.2 14"/></svg>
            </button>
        </div>
        </div>
        </div>
        {/if}
        {#if LENS_SLOTS[ui.lens].has('ink') && !(ui.topChrome && ui.lens === 'draw')}
        <div class="rslot" style:--toolc={pen.inkCss} class:open={ui.ribbonGroup === 'ink'}>
        {#if ui.topChrome}
            <button
                class="tb rprim"
                class:active={pen.erase || pen.brush !== 'Ink Pen'}
                title="ink — color, brush, nib size, eraser"
                onclick={() => ribToggle('ink')}
            ><i class="rdot" style:background={pen.inkCss}></i></button>
        {/if}
        <div class="rpop">
        {#if LENS_INK.has(ui.lens)}
            <!-- Annotation ink: four colors, one nib — the full palette
                 and brush box stay in the draw lens. -->
            <div class="grp sw">
                {#each LENS_SWATCHES as c}
                    <button
                        class="swatch"
                        class:active={pen.inkColor === c}
                        style="background: rgb({to255(displayColor(c)).slice(0, 3).join(' ')})"
                        onclick={() => { pen.inkColor = c; pen.erase = false; }}
                        aria-label="swatch"
                        title="ink color"
                    ></button>
                {/each}
                <button
                    class="tb tcol"
                    style:--toolc={btnColor('annotate')}
                    class:active={net.annoMode !== 'off'}
                    title="annotate — markup that's yours, never written into the page: off · private fork · announced to friends · public"
                    aria-label="annotate"
                    onclick={annoCycle}
                >✎#</button>
                {#if ui.lens === 'debug'}
                    <button
                        class="tb tcol"
                        style:--toolc={btnColor('screenclear')}
                        title="clear the screen markup — page ink is untouched"
                        onclick={screenInkClear}
                    ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M2.6 4.6 L13.4 4.6"/><path d="M6 4.6 L6 3 Q6 1.9 7 1.9 L9 1.9 Q10 1.9 10 3 L10 4.6"/><path d="M4.2 4.6 L4.9 13.2 Q5 14.2 6 14.2 L10 14.2 Q11 14.2 11.1 13.2 L11.8 4.6"/></svg></button>
                {/if}
            </div>
        {:else}
        {@render railInk()}
        {/if}
        </div>
        </div>
        {/if}
        <!-- Draw owns the stack as a right-edge dock on wide screens —
             on touch widths it joins the rail like every other lens. -->
        {#if LENS_SLOTS[ui.lens].has('layers') || (ui.lens === 'draw' && ui.mobile)}
        <div class="rslot" style:--toolc={secColor('layers')} class:open={ui.ribbonGroup === 'layers'}>
        {#if ui.topChrome}
            <button
                class="tb rprim tcol"
                title="layers — ink planes you can move, hide, reorder"
                onclick={() => ribToggle('layers')}
            ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M8 1.8 L14 5.2 L8 8.6 L2 5.2 Z"/><path d="M2 8.6 L8 12 L14 8.6"/></svg></button>
        {/if}
        <div class="rpop">
        {@render layerStack()}
        </div>
        </div>
        {/if}
        {#if LENS_SLOTS[ui.lens].has('format')}
        <div class="rslot" style:--toolc={secColor('format')} class:open={ui.ribbonGroup === 'format'}>
        {#if ui.topChrome}
            <button
                class="tb rprim tcol"
                title="format — code font, print scale/memo, camera views"
                onclick={() => ribToggle('format')}
            >aA</button>
        {/if}
        <div class="rpop">
        <div class="grp">
            <span class="gh" title="code font (cards)">aA</span>
            <button class="tb tcol" style:--toolc={btnColor('fontminus')} aria-label="code font smaller" title="smaller code font" onclick={(e) => cmdReg.runCommand('font.smaller', e.isTrusted)}><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 8 L12.5 8"/></svg></button>
            {#if ui.fontEditing}
                <input
                    class="num fontin"
                    bind:value={ui.fontDraft}
                    use:focusEl
                    onkeydown={(e) => {
                        if (e.key === 'Enter') commitFontEdit();
                        else if (e.key === 'Escape') ui.fontEditing = false;
                        e.stopPropagation();
                    }}
                    onblur={commitFontEdit}
                />
            {:else}
                <!-- svelte-ignore a11y_no_static_element_interactions -->
                <span
                    class="num scrub"
                    title="code font — drag to resize, double-click to type"
                    onpointerdown={fontScrub}
                    ondblclick={() => {
                        ui.fontDraft = ui.cardFontDisp;
                        ui.fontEditing = true;
                    }}
                >{ui.cardFontDisp}</span>
            {/if}
            <button
                class="tb tcol"
                style:--toolc={btnColor('fontunit')}
                aria-label="font size unit"
                title="font size unit — click to toggle px/pt"
                onclick={(e) => cmdReg.runCommand('font.unit', e.isTrusted)}
            >{ui.cardFontUnit}</button>
            <button class="tb tcol" style:--toolc={btnColor('fontplus')} aria-label="code font larger" title="larger code font" onclick={(e) => cmdReg.runCommand('font.larger', e.isTrusted)}><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M8 3 L8 13 M3 8 L13 8"/></svg></button>
            <!-- the typeface cycler lives with the size controls — one
                 code-font group, not a second `Aa` three columns over -->
            <button
                class="tb tcol"
                style:--toolc={btnColor('codeface')}
                title="code typeface — cycles Atkinson Hyperlegible Next → Iosevka → monospace"
                style="font-family: {codeFontOf(ui.codeFace)}"
                onclick={(e) => cmdReg.runCommand('pref.code-font', e.isTrusted)}
            >{ui.codeFace === 'mono' ? 'mono' : 'Aa'}</button>
            <button
                class="tb tcol"
                style:--toolc={btnColor('printfit')}
                aria-label="print mode"
                title="print scale — 1:1 true size (letter crops the bottom) / fit whole A4"
                onclick={(e) => cmdReg.runCommand('print.scale', e.isTrusted)}
            >{ui.printFit ? 'fit' : '1:1'}</button>
            <button
                class="tb tcol"
                style:--toolc={btnColor('printmemo')}
                aria-label="print memo"
                title="print as a memo — prose, charts and tables, no code · shift-click adds a code appendix (save as PDF)"
                onclick={(e) => void printMemo(e.shiftKey)}
            ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M9 13.5 L9 2.5 L13.5 2.5 M12 2.5 L12 13.5"/><path d="M9 2.5 L6.5 2.5 C3.8 2.5 3.8 7.8 6.5 7.8 L9 7.8"/></svg></button>
            <button
                class="tb tcol"
                style:--toolc={btnColor('printpage')}
                aria-label="print page"
                title="print this page (A4 sheet on US letter)"
                onclick={(e) => cmdReg.runCommand('export.print', e.isTrusted)}
            ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="2.2" y="5.8" width="11.6" height="5.4" rx="1.1"/><path d="M5 5.8 L5 2.2 L11 2.2 L11 5.8"/><path d="M5 11.2 L5 14 L11 14 L11 11.2"/></svg></button>
            <button
                class="tb tcol"
                style:--toolc={btnColor('camsbtn')}
                class:active={av.camMode}
                aria-label="cameras"
                title="cameras — every portal elsewhere framing this page (drag a frame to move it, corner to crop — it writes back) + pages whose code calls in · SPC f i"
                onclick={(e) => cmdReg.runCommand('view.cameras', e.isTrusted)}
            ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><circle cx="8" cy="8" r="5.2"/><path d="M8 1.2 L8 3.4 M8 12.6 L8 14.8 M1.2 8 L3.4 8 M12.6 8 L14.8 8"/><circle cx="8" cy="8" r="1.6" fill="currentColor" stroke="none"/></svg></button>
        </div>
        </div>
        </div>
        {/if}
        {#if LENS_SLOTS[ui.lens].has('run')}
        <div class="rslot rend" style:--toolc="var(--accent)" class:open={ui.ribbonGroup === 'run'}>
        {#if ui.topChrome}
            <button
                class="tb rprim tcol"
                class:active={game.gameOn || !!play.replay || !!app.report}
                title="run — checks, game `g`, tape replay `r`, input targets, OCR"
                onclick={() => ribToggle('run')}
            ><svg class="tbi" viewBox="0 0 16 16"><path d="M5.3 2.6 L13.4 8 L5.3 13.4 Z" fill="currentColor"/></svg></button>
        {/if}
        <div class="rpop" use:ribAutoclose={'run'}>
        <div class="grp">
            <button class="tb tcol" style:--toolc={btnColor('checks')} aria-label="run checks" title={'run checks'} onclick={(e) => cmdReg.runCommand('code.checks', e.isTrusted)}><svg class="tbi" viewBox="0 0 16 16"><path d="M4.5 2.4 L13.6 8 L4.5 13.6 Z" fill="currentColor"/></svg></button>
            <span class="playwrap">
                <button
                    class="tb tcol"
                    style:--toolc={btnColor('play')}
                    class:active={game.gameOn || !!game.playMenu}
                    title="run this page as a game — `g` · `f` fullscreen · esc stops · on a link hub, pops the game picker"
                    onclick={(e) => cmdReg.runCommand('game.run', e.isTrusted)}
                ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">{#if game.gameOn}<rect x="4.4" y="4.4" width="7.2" height="7.2" rx="1" fill="currentColor" stroke="none"/>{:else}<path d="M5.3 2.6 L13.4 8 L5.3 13.4 Z"/>{/if}</svg></button>
                {#if game.playMenu}
                    <div class="scrim" onclick={() => (game.playMenu = null)} role="presentation"></div>
                    <ul
                        class="playmenu"
                        role="menu"
                        tabindex="-1"
                        use:focusEl
                        onkeydown={playMenuKey}
                    >
                        {#each game.playMenu as g, i}
                            <li>
                                <button
                                    class="pgrow"
                                    class:sel={i === game.playSel}
                                    onclick={(e) => void pickGame(g, e.isTrusted)}
                                >{g}</button>
                            </li>
                        {/each}
                    </ul>
                {/if}
            </span>
            <button
                class="tb tcol"
                style:--toolc={btnColor('listen')}
                class:active={sonif.listening}
                class:mute={sonif.listening && !sonif.hot}
                title="listen — the running vm as a soundscape: fn = voice pitched by call depth, match arm = partial, firing rate = grain density · steady voices habituate, changes pop · gutter pins (breakpoints) scope the ear to their call subtrees"
                onclick={(e) => cmdReg.runCommand('vm.listen', e.isTrusted)}
            ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M9.5 2.5 L9.5 10.8"/><circle cx="7.2" cy="12" r="2.4"/><path d="M9.5 2.5 C11 2.5 12.5 3.4 13.3 5"/></svg></button>
            <button
                class="tb tcol habs"
                style:--toolc={btnColor('habit')}
                class:active={sonif.habitOn}
                title="habituate — steady voices fade toward {Math.round(sonif.habitLevel * 100)}% of their volume, novel changes pop (the ear's adaptation) · click toggles, drag sideways sets the floor · off = the raw mix"
                onpointerdown={habitDown}
                onkeydown={(e) => {
                    if (e.key === 'Enter' || e.key === ' ') {
                        e.preventDefault();
                        habitToggle();
                    }
                }}
            ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 3.5 V11 M6 5 V11 M9.5 6.5 V11 M13 8 V11"/></svg><i class="hlev" style="width:{Math.round(sonif.habitLevel * 100)}%"></i></button>
            <button
                class="tb tcol"
                style:--toolc={btnColor('scope')}
                class:active={sonif.scopeOn && sonif.pinCount > 0}
                class:mute={!sonif.scopeOn && sonif.pinCount > 0}
                title="stethoscope — gutter pins (breakpoints) also scope the ear: only the call subtrees they reach sound · click to hear everything with pins still set"
                onclick={scopeToggle}
            ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 2.8 H13.5 L9.3 7.6 V12.2 L6.7 13.4 V7.6 Z"/></svg></button>
            <button
                class="tb tcol"
                style:--toolc={btnColor('firing')}
                class:active={sonif.panel}
                title="firing lines — which lines are executing, as they fire · click a line to mute it, a name to mute its voice"
                onclick={() => setSonifPanel(!sonif.panel)}
            ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M1.6 9 H4.4 L6 3.2 L9.6 12.8 L11.2 9 H14.4"/></svg></button>
            {#if game.gameOn}
                <button class="tb tcol" style:--toolc={btnColor('gamefs')} title="fullscreen the game — `f`" onclick={(e) => cmdReg.runCommand('game.fullscreen', e.isTrusted)}><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 6.2 L2.5 2.5 L6.2 2.5 M9.8 2.5 L13.5 2.5 L13.5 6.2 M13.5 9.8 L13.5 13.5 L9.8 13.5 M6.2 13.5 L2.5 13.5 L2.5 9.8"/></svg></button>
                <button
                    class="tb tcol"
                    style:--toolc={btnColor('autoreplay')}
                    class:active={play.autoReplay}
                    title="auto-replay on edit — a source change recompiles and replays the input tape mid-game (off = old session runs until `g` restarts)"
                    onclick={() => (play.autoReplay = !play.autoReplay)}
                ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M15.3 2.7 L15.3 6.7 L11.3 6.7"/><path d="M13.7 10 A6 6 0 1 1 12.2 3.8 L15.3 6.7"/></svg></button>
            {/if}
            {#if game.gameOn && !play.replay}
                <button
                    class="tb tcol"
                    style:--toolc={btnColor('tapemic')}
                    class:active={!!play.tapeMic}
                    title="{play.tapeMic ? 'stop the voiceover take' : 'record a mic voiceover alongside this session'} — ⏺ embeds it in the tape"
                    onclick={(e) => cmdReg.runCommand('tape.voiceover', e.isTrusted)}
                ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">{#if play.tapeMic}<rect x="4.5" y="4.5" width="7" height="7" rx="1" fill="currentColor" stroke="none"/>{:else}<rect x="6.4" y="1.6" width="3.2" height="7" rx="1.6"/><path d="M4.4 7.6 C4.4 10.2 5.9 11.6 8 11.6 C10.1 11.6 11.6 10.2 11.6 7.6 M8 11.6 L8 14.2 M5.6 14.2 L10.4 14.2"/>{/if}</svg></button>
            {/if}
            <button
                class="tb tcol"
                style:--toolc={btnColor('savetape')}
                title="save the game's input tape to a `// tape` card on this page"
                disabled={!game.gameTape.length}
                onclick={(e) => cmdReg.runCommand('tape.save', e.isTrusted)}
            ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><circle cx="8" cy="8" r="6"/><circle cx="8" cy="8" r="2.5" fill="currentColor" stroke="none"/></svg></button>
            <button
                class="tb tcol"
                style:--toolc={btnColor('replay')}
                title="replay the page's `// tape` card on the time panel — `r` · drag the ruler to scrub, live input takes over"
                disabled={game.gameOn || !app.cards.some(isTapeCard)}
                onpointerdown={(e) => { if (e.button === 0) void playTape(e.isTrusted); }}
            ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M0.9 2.7 L0.9 6.7 L4.9 6.7"/><path d="M2.5 10 A6 6 0 1 0 3.9 3.8 L0.9 6.7"/></svg></button>
            {#if play.replay}
                <button
                    class="tb tcol"
                    style:--toolc={btnColor('tapemute')}
                    class:active={play.tapeMuted}
                    title="mute tape playback — game regen + voiceover"
                    onclick={(e) => cmdReg.runCommand('tape.mute', e.isTrusted)}
                ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M2.4 6 L5.4 6 L9.8 2.2 L9.8 13.8 L5.4 10 L2.4 10 Z" fill="currentColor" stroke="none"/>{#if play.tapeMuted}<path d="M11.3 6 L14.6 10 M14.6 6 L11.3 10"/>{:else}<path d="M11.4 6.2 C12.4 7.1 12.4 8.9 11.4 9.8 M13.2 4.4 C14.8 6 14.8 10 13.2 11.6"/>{/if}</svg></button>
            {/if}
            <button
                class="tb tcol"
                style:--toolc={btnColor('runs')}
                class:active={ui.runsPanel}
                title="run targets — mute a session's input · SPC r"
                onclick={() => (ui.runsPanel = !ui.runsPanel)}
            ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M4.2 14.8 L4.2 1.6"/><path d="M4.2 2.4 L12.6 2.4 L10 5.6 L12.6 8.8 L4.2 8.8"/></svg></button>
            <button
                class="tb tcol"
                style:--toolc={btnColor('verify')}
                class:active={sim.verifyOn}
                class:vfail={verifyFaults() > 0}
                title={verifyFaults()
                    ? `verify — ${verifyFaults()} fault${verifyFaults() > 1 ? 's' : ''} found by the background hunt (off = bench it)`
                    : 'verify — coverage + fuzz hunt beside every compile (check-coverage on any page runs regardless; the hunt+campaign on `use game` pages is opt-in — it holds a worker lane busy while the page is open)'}
                onclick={toggleVerify}
            ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M8 1.6 L14.2 4 V8.2 C14.2 12 11.6 14.6 8 15.6 C4.4 14.6 1.8 12 1.8 8.2 V4 Z"/>{#if verifyFaults()}<path d="M8 5 L8 9 M8 11.4 L8 11.6" stroke-width="2"/>{:else}<path d="M5.2 8.2 L7.2 10.2 L10.8 6.2"/>{/if}</svg></button>
            {#if app.report}
                <span
                    class="num"
                    class:stale={app.reportStale}
                    title={app.reportStale ? `${app.report.summary} — source changed; ▶ re-runs` : app.report.summary}
                >{app.report.summary}{app.reportStale ? ' ·stale' : ''}</span>
            {/if}
            {#if app.pageFx.length}
                <span
                    class="fxchip"
                    title="effect footprint — what this page's program can do: doc = canvas/host writes, net = chan links, rng = randomness, yield = frames, io = say/sfx, time = clock, … = unaudited calls"
                >fx {app.pageFx.join(' ')}</span>
            {/if}
            <span class="sp"></span>
            <button
                class="tb tcol"
                style:--toolc={btnColor('ocr')}
                title="read code ink → card — needs `literate --serve` on :7347"
                disabled={agent.ocrBusy}
                onclick={(e) => cmdReg.runCommand('ink.read', e.isTrusted)}
            ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M3 5.6 L3 3 L5.6 3 M10.4 3 L13 3 L13 5.6 M13 10.4 L13 13 L10.4 13 M5.6 13 L3 13 L3 10.4"/><path d="M1.8 8 L14.2 8"/></svg></button>
        </div>
        {#if app.report}
            <ul class="ck" class:stale={app.reportStale}>
                {#each app.report.results as r}
                    <li class:ok={r.ok} class:fail={!r.ok && !r.todo} class:todo={!!r.todo} class:pulse={app.pulseKeys.has(checkKey(r))}>
                        <button
                            class="jump"
                            title="{r.page ? `${r.page}:` : ''}line {r.line} — click to jump"
                            onclick={() => jumpCheck(r)}
                        >
                            <span class="mark">{r.ok ? '✓' : r.todo ? '○' : '✕'}</span>
                            <code>{r.page ? `${r.page}:` : ''}{r.left}{r.right ? ` == ${r.right}` : ''}</code>
                            {#if r.sandbox}
                                <span
                                    class="ckfx sb"
                                    title="sandbox — this check is provably subset-of rng: deterministic, safe to run headless and in parallel"
                                >sandbox</span>
                            {:else if r.fx?.length}
                                <span
                                    class="ckfx"
                                    title="this check's own effect footprint — doc = canvas/host writes, net = chan links, rng = randomness, yield = frames, io = say/sfx, time = clock"
                                >fx {r.fx.join(' ')}</span>
                            {/if}
                        </button>
                        {#if !r.ok}<span class="msg">{r.message}</span>{/if}
                        {#if !r.ok && !r.todo && r.operands?.length}
                            <button
                                class="ckops-open"
                                title="the values this check compared — each operand's Inspect tree, drawn the way its type draws"
                                onclick={(e) => openCkOps(r, e.clientX, e.clientY)}
                            ><UiIcon name="copy" /></button>
                        {/if}
                    </li>
                {/each}
            </ul>
        {/if}
        {#if sim.vv || sim.pageCov}
            <!-- The always-on verify pass: `check`-coverage on every
                 page, a background hunt + AFL campaign beside every
                 `use game` compile. Faults read like check failures —
                 red, with ▶ replaying the witness on the time panel. -->
            <ul class="ck verify">
                <li class="vhead">
                    <span class="simtag">verify</span>
                    {#if sim.vrep}
                        {#each dalBadges(sim.vrep.summary) as b (b.level)}
                            <span class="dal" class:ok={b.ok} title={b.tip}>DAL {b.level}</span>
                        {/each}
                        {#each [['stmt', sim.vrep.summary.stmt], ['branch', sim.vrep.summary.branch], ['MC/DC', sim.vrep.summary.mcdc], ['coupling', { hit: sim.vrep.summary.control.hit + sim.vrep.summary.data.hit, total: sim.vrep.summary.control.total + sim.vrep.summary.data.total }]] as const as [name, r] (name)}
                            <span class="covbar" title={`${name} ${r.hit}/${r.total}`}>
                                <span class="covfill" style:width={`${pct(r)}%`}></span>
                                <span class="covlabel">{name} {pct(r)}%</span>
                            </span>
                        {/each}
                    {/if}
                    {#if sim.pageCov?.busy}<span class="simstat simdim">measuring…</span>{/if}
                    {#if sim.pageCov?.error}<span class="msg fail">{sim.pageCov.error}</span>{/if}
                </li>
                {#if sim.vv}
                    <li>
                        <span class="simstat">{sim.vv.done}/{VERIFY_CONF.seeds} seeds</span>
                        {#if sim.vv.done0}<span class="simstat">{sim.vv.done0} ended</span>{/if}
                        {#if sim.vv.dups}<span class="simstat simdim">{sim.vv.dups} dup</span>{/if}
                        {#if sim.vv.cov}
                            <span class="simstat simdim" title="directed search — states archived · segments expanded">{sim.vv.cov.states} states · {sim.vv.cov.expanded} segs</span>
                        {/if}
                        {#if sim.vv.covBusy}<span class="simstat simdim">searching…</span>{/if}
                        {#if sim.vv.fz}
                            <span class="simstat simdim" title="AFL campaign — candidate evals · coverage items · state signatures · maxmap slots">{sim.vv.fz.evals} evals · {sim.vv.fz.items} items · {sim.vv.fz.states} sigs{#if sim.vv.fz.slots} · {sim.vv.fz.slots} slots{/if}</span>
                            {#if sim.vv.fz.busy && !sim.vv.fz.done}<span class="simstat simdim">fuzzing…</span>{/if}
                            {#if sim.vv.fz.done}<span class="simstat simdim">budget spent</span>{/if}
                        {/if}
                        {#if sim.vv.error}<span class="msg fail">{sim.vv.error}</span>{/if}
                        <button
                            class="simbut"
                            disabled={play.botBusy}
                            title="mctsPlay — a Gumbel-MCTS bot commits a full tape on the sweep worker, replayed here"
                            onclick={() => void playBot()}
                        >{play.botBusy ? 'thinking…' : '▶ bot'}</button>
                    </li>
                    {#each sim.vv.runs.filter((r) => r.error).slice(0, 3) as r (r.seed)}
                        <li class="fail">
                            <button class="jump" title="replay this run's input on the time panel" onclick={() => void playVerifyRun(r)}>
                                <span class="mark">✕</span>
                                <code>seed {r.seed} · {r.ticks}f</code>
                            </button>
                            <span class="msg">{r.error?.split('\n')[0]}</span>
                        </li>
                    {/each}
                    {#each (sim.vv.fz?.faults ?? []).slice(0, 4) as w, i (`vf${i}`)}
                        <li class="fail">
                            <button class="jump" title={`${w.kind} — replay the witness on the time panel`} onclick={() => void playWitness(w)}>
                                <span class="mark">✕</span>
                                <code>{w.item}</code>
                            </button>
                            <span class="msg">{w.error?.split('\n')[0]}</span>
                            <button class="simbut" title="pin the witness as a `// tape` card" onclick={() => void pinWitness(w)}>pin</button>
                        </li>
                    {/each}
                    {#each (sim.vv.fz?.finds.filter((f) => f.kind !== 'fault') ?? []).slice(-3) as w, i (`vff${i}`)}
                        <li>
                            <button class="jump" title={`${w.kind}: ${w.item} — replay on the time panel`} onclick={() => void playWitness(w)}>
                                <span class="mark">{fzGlyph(w.kind)}</span>
                                <code>{w.item} · {w.tape.length}a</code>
                            </button>
                            <button class="simbut" title="pin the find as a `// tape` card" onclick={() => void pinWitness(w)}>pin</button>
                        </li>
                    {/each}
                {/if}
            </ul>
        {/if}
        </div>
        </div>
        {/if}
        {#if LENS_SLOTS[ui.lens].has('export')}
        <div class="rslot rend" style:--toolc={secColor('export')} class:open={ui.ribbonGroup === 'export'}>
        {#if ui.topChrome}
            <button
                class="tb rprim tcol"
                title="share — export .loro/.darkly/everything, import, theme, fonts"
                onclick={() => ribToggle('export')}
            ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M8 1.8 L8 10.4"/><path d="M3.4 4.6 L8 1.8 L12.6 4.6"/><path d="M2.4 8.8 L2.4 14.2 L13.6 14.2 L13.6 8.8"/></svg></button>
        {/if}
        <div class="rpop" use:ribAutoclose={'export'}>
        <div class="grp">
            <button class="tb tcol" style:--toolc={btnColor('exloro')} title="export page (.loro)" onclick={(e) => cmdReg.runCommand('export.page', e.isTrusted)}><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M8 1.8 L8 13.4"/><path d="M3.4 8.8 L8 13.4 L12.6 8.8"/></svg></button>
            <button class="tb tcol" style:--toolc={btnColor('exall')} title="export everything — every page, its files and your settings, as one zip" onclick={(e) => cmdReg.runCommand('export.everything', e.isTrusted)}><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M8 1.8 L8 9.8"/><path d="M4.6 6.6 L8 9.8 L11.4 6.6"/><path d="M2.4 9.8 L2.4 14.2 L13.6 14.2 L13.6 9.8"/></svg></button>
            <button class="tb tcol" style:--toolc={btnColor('exdarkly')} title="export the picture as .darkly — open it in darkly.art" onclick={(e) => cmdReg.runCommand('export.darkly', e.isTrusted)}><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><circle cx="8" cy="8" r="6.2"/><path d="M8 1.8 A6.2 6.2 0 0 0 8 14.2 Z" fill="currentColor" stroke="none"/></svg></button>
            <button class="tb tcol file" style:--toolc={btnColor('importbtn')} title="import: merge a page (.loro), or place a picture (.darkly)" onclick={() => desk.importInput?.click()}><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M8 14.2 L8 2.6"/><path d="M3.4 7.2 L8 2.6 L12.6 7.2"/></svg></button>
            <button
                class="tb tcol"
                style:--toolc={btnColor('themebtn')}
                title="theme: {themeLabel()} — click for {ui.theme === 'dark' ? 'light' : 'dark'}; the menu has System, which follows this device. The page keeps one set of colors; dark inverts lightness for display"
                onclick={(e) => cmdReg.runCommand('pref.theme', e.isTrusted)}
            ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">{#if ui.theme === 'dark'}<circle cx="8" cy="8" r="3.2"/><path d="M8 1.4 L8 2.8 M8 13.2 L8 14.6 M1.4 8 L2.8 8 M13.2 8 L14.6 8 M3.3 3.3 L4.3 4.3 M11.7 11.7 L12.7 12.7 M12.7 3.3 L11.7 4.3 M4.3 11.7 L3.3 12.7"/>{:else}<path d="M13.9 9.9 A6.2 6.2 0 1 1 6.1 2.1 A4.9 4.9 0 0 0 13.9 9.9 Z"/>{/if}</svg></button>
            <button
                class="tb tcol"
                style:--toolc={btnColor('fullfonts')}
                class:active={ui.fullFonts}
                disabled={ui.fontsBusy}
                title={ui.fullFonts
                    ? 'prose fonts: full typst set — the other ~4.4MB fetched and injected'
                    : 'prose fonts: subset — click to fetch+inject the rest of the typst set (~4.4MB)'}
                onclick={() => void setFullFonts(!ui.fullFonts)}
            >{ui.fontsBusy ? '…' : '𝒇'}</button>
            {#await import('./FontCatalogPicker.svelte') then { default: FontCatalogPicker }}
                <FontCatalogPicker />
            {/await}
        </div>
        </div>
        </div>
        {/if}
        {#if !game.gameFullscreen}
        <!-- The tray — app-level affordances that used to float in the
             bottom-right corner: a note for the dev loop, a question that
             wants an emailed reply, the multiplayer door, and the same
             palette Space opens. Hidden in fullscreen; when the whole
             rail hides they fall back to the corner `.doors`. -->
        <div class="ctray">
            <button
                class="tb"
                class:saved={soc.fbFlash && soc.fbKind === 'note'}
                title="feedback — tell the dev loop what just happened"
                onclick={() => fbToggle('note')}
            >{#if soc.fbFlash && soc.fbKind === 'note'}✓{:else}{@render fbIco()}{/if}</button>
            <button
                class="tb"
                class:saved={soc.fbFlash && soc.fbKind === 'question'}
                title="ask a question — leave an email and we'll write back"
                onclick={() => fbToggle('question')}
            ><UiIcon name={soc.fbFlash && soc.fbKind === 'question' ? 'check' : 'mail'} /></button>
            <button
                class="tb profbtn"
                class:active={net.profilesOpen}
                title="switch profile — {m.currentProfileLabel}"
                aria-label="Switch profile ({m.currentProfileLabel})"
                data-testid="profile-button"
                onclick={() => (net.profilesOpen = !net.profilesOpen)}
            ><i class="profdot" style:background={m.currentProfileDot}></i><span>{m.currentProfileLabel}</span>▾</button>
            <button
                class="tb"
                class:active={net.connectOpen}
                title="connect — beam, text, send a copy, call, dock your other screen"
                onclick={() => connectToggle()}
            >{@render signalBars()}</button>
            {#if soc.social && acl.me}
                <button
                    class="tb socialkey"
                    class:active={!!soc.socialOpen}
                    title="friends, party and chats"
                    onclick={() => (soc.socialOpen = soc.socialOpen ? null : {})}
                ><UiIcon name="friends" />{#if soc.social.party}<i class="partylive"></i>{/if}{#if soc.socialBadge}<em>{soc.socialBadge}</em>{/if}</button>
                <button
                    class="tb socialkey"
                    class:active={!!soc.communityOpen}
                    title="communities"
                    onclick={() => (soc.communityOpen = soc.communityOpen ? null : {})}
                ><UiIcon name="community" />{#if soc.inVoice}<i class="partylive"></i>{/if}{#if soc.communityBadge}<em>{soc.communityBadge}</em>{/if}</button>
            {/if}
            <button
                class="tb"
                class:active={fx.panel}
                title="print filter — halftone or comic, on a card, the page, or this session"
                onclick={() => (fx.panel = !fx.panel)}
            >◒</button>
            <button
                class="tb"
                class:active={!!ui.cmdMenu}
                title="the menu — every command lives here · or press Space"
                onclick={() => (ui.cmdMenu ? (ui.cmdMenu = null) : openCmdMenu(null))}
            ><UiIcon name="menu" /></button>
            <button
                class="tb helpbtn"
                class:active={soc.helpMode}
                title="what's this? — hover or click anything for help"
                onclick={() => (soc.helpMode ? helpOff() : (soc.helpMode = true))}
            >?</button>
            {#if ui.mobile && !acl.wizOpen && (!acl.me || acl.me.keycard) && !game.tour && net.libraryConnected}
                <!-- The join door's phone home — the corner .doors
                     hide on mobile, so the CTA rides the tray. -->
                <button class="famjoin" onclick={() => (acl.wizOpen = true)}>{acl.me ? 'Save your keycard' : `Join ${APP_NAME}`}</button>
            {/if}
            <!-- Chrome robot — ears (wake-gated hear) / eyes (page bake) /
                 body pop-up. Paste + hold-v still work as explicit asks. -->
            <div
                class="botchrome"
                class:ears={agent.botEars}
                class:eyes={agent.botEyes}
                class:busy={agent.talkBusy}
                class:listening={agent.botListening}
                class:peer={net.pageBots.length > 0}
            >
                {#if agent.botPop}
                    <div class="botpop" role="dialog" aria-label="chrome bot">
                        <div class="botpoph">
                            <span class="botpoptag">{agent.talkBusy ? 'thinking' : agent.botEars ? 'listening' : 'bot'}</span>
                            <button
                                class="botpopx"
                                title="close"
                                onclick={(e) => {
                                    e.stopPropagation();
                                    agent.botPop = false;
                                }}>✕</button
                            >
                        </div>
                        <p class="botpopstatus">
                            {#if net.pageBots.length}
                                assistant on page: {net.pageBots.map((p) => p.name).join(', ')}
                            {:else}
                                no bot peer yet — summon opens an agent tab (`?agent={ASSISTANT_AGENT_PORT}`)
                            {/if}
                            <br />
                            {#if agent.botEars}
                                ears on — say “bot” or “clanker”{#if agent.botListening} · mic{:else} · clipboard{/if}
                            {:else}
                                ears off — click the ears to hear
                            {/if}
                            <br />
                            {#if agent.botEyes}
                                eyes on — page bake with each ask
                            {:else}
                                eyes off — click the eyes to see the page
                            {/if}
                            <br />
                            {#if agent.lfmProg}
                                {agent.lfmProg}
                            {:else if agent.botEng === 'device'}
                                model: on-device{lfmState().state === 'ready' ? ' ✓' : lfmState().state === 'loading' ? ' …' : ''}
                            {:else if agent.mlxUpNow === false}
                                model: {agent.botEng} — no /__mlx on this site; pick "device" to run in-browser
                            {:else if !webgpuOk && agent.botEng !== 'server'}
                                no WebGPU here — asks go to the server
                            {:else if agent.botEng === 'auto'}
                                model: auto{lfmState().state === 'ready' ? ' (on-device)' : ' (server)'}
                            {:else}
                                model: server
                            {/if}
                            {#if agent.summonHint}
                                <br />{agent.summonHint}
                            {/if}
                        </p>
                        {#if agent.botHeard}
                            <div class="botpopheard" title="last wake-gated ask">{agent.botHeard}</div>
                        {/if}
                        {#if agent.talkReply}
                            <div class="botpopreply">{agent.talkReply}</div>
                        {/if}
                        {#if agent.talkErr}
                            <div class="botpoperr" role="alert">{agent.talkErr}</div>
                        {/if}
                        <div class="botpopf">
                            <button
                                class="botpopbtn"
                                disabled={agent.talkBusy}
                                title="paste clipboard → local (no wake word needed)"
                                onclick={() => void sendClipboardTalk()}>{agent.talkBusy ? '…' : 'paste'}</button
                            >
                            <button
                                class="botpopbtn"
                                class:on={agent.botEars}
                                title="ears — hear me; wake words bot or clanker"
                                onclick={() => setBotEars(!agent.botEars)}>ears{agent.botEars ? ' ✓' : ''}</button
                            >
                            <button
                                class="botpopbtn"
                                class:on={agent.botEyes}
                                title="eyes — page bake with each ask"
                                onclick={() => setBotEyes(!agent.botEyes)}>eyes{agent.botEyes ? ' ✓' : ''}</button
                            >
                            <button
                                class="botpopbtn"
                                title="open the talk panel"
                                onclick={() => {
                                    agent.botPop = false;
                                    openAgentTalk('ready');
                                }}>talk</button
                            >
                            <button
                                class="botpopbtn"
                                title="where asks run — click to cycle: auto (device once warm) → device (~350 MB download, fully local) → server (/__mlx — skipped when unreachable)"
                                onclick={cycleBotEngine}>{agent.botEng}</button
                            >
                            <button
                                class="botpopbtn"
                                class:on={agent.botWatching}
                                title="page watch — the bot answers prose/markdown edits inline (`bb:` escalates); device-local per page"
                                onclick={() => setBotWatch(!agent.botWatching)}>watch{agent.botWatching ? ' ✓' : ''}</button
                            >
                            <button
                                class="botpopbtn"
                                class:on={net.pageBots.length > 0}
                                title="copy the agent-tab URL (?agent={ASSISTANT_AGENT_PORT}) — open it in another Chrome profile, then memex_self become"
                                onclick={() => void copyAssistantSummon()}>summon</button
                            >
                            <button
                                class="botpopbtn"
                                title="open agent tab in a new window (become needs another browser profile)"
                                onclick={openAssistantTab}>open</button
                            >
                            <button
                                class="botpopbtn"
                                title="copy MCP config JSON for port {ASSISTANT_AGENT_PORT} — add it to your agent's MCP servers"
                                onclick={() => void copyAssistantMcp()}>mcp</button
                            >
                        </div>
                    </div>
                {/if}
                <svg
                    class="botface"
                    class:mobileface={ui.mobile}
                    viewBox="0 0 64 64"
                    width="44"
                    height="44"
                    role="group"
                    aria-label="chrome bot — ears to hear, eyes to see, body for the menu"
                >
                    <g
                        class="botearhit"
                        role="button"
                        aria-hidden={ui.mobile ? 'true' : undefined}
                        aria-label={ui.mobile ? undefined : 'ears — hear me; wake words bot or clanker'}
                        tabindex={ui.mobile ? -1 : 0}
                        onclick={(e) => {
                            e.stopPropagation();
                            setBotEars(!agent.botEars);
                        }}
                        onkeydown={(e) => {
                            if (e.key === 'Enter' || e.key === ' ') {
                                e.preventDefault();
                                setBotEars(!agent.botEars);
                            }
                        }}
                    >
                        <title>ears — say bot or clanker</title>
                        <path class="botear" class:on={agent.botEars} d="M8 22c-4 2-6 8-4 14 2 4 6 6 10 4" />
                        <path class="botear" class:on={agent.botEars} d="M56 22c4 2 6 8 4 14-2 4-6 6-10 4" />
                    </g>
                    <rect
                        class="botskull"
                        x="14"
                        y="12"
                        width="36"
                        height="40"
                        rx="10"
                        role="button"
                        aria-label="bot menu"
                        tabindex="0"
                        onclick={(e) => {
                            e.stopPropagation();
                            agent.botPop = !agent.botPop;
                        }}
                        onkeydown={(e) => {
                            if (e.key === 'Enter' || e.key === ' ') {
                                e.preventDefault();
                                agent.botPop = !agent.botPop;
                            }
                        }}
                    />
                    <g
                        class="boteyehit"
                        role="button"
                        aria-hidden={ui.mobile ? 'true' : undefined}
                        aria-label={ui.mobile ? undefined : 'eyes — see the page'}
                        tabindex={ui.mobile ? -1 : 0}
                        onclick={(e) => {
                            e.stopPropagation();
                            setBotEyes(!agent.botEyes);
                        }}
                        onkeydown={(e) => {
                            if (e.key === 'Enter' || e.key === ' ') {
                                e.preventDefault();
                                setBotEyes(!agent.botEyes);
                            }
                        }}
                    >
                        <title>eyes — page bake</title>
                        <circle class="boteye" class:on={agent.botEyes} cx="26" cy="28" r="5" />
                        <circle class="botpupil" class:on={agent.botEyes} cx="26" cy="28" r="2" />
                        <circle class="boteye" class:on={agent.botEyes} cx="38" cy="28" r="5" />
                        <circle class="botpupil" class:on={agent.botEyes} cx="38" cy="28" r="2" />
                    </g>
                    <rect class="botmouth" x="24" y="40" width="16" height="4" rx="2" />
                    <circle class="botant" class:on={agent.botListening || agent.talkBusy} cx="32" cy="8" r="3" />
                    <line class="botantstem" x1="32" y1="11" x2="32" y2="14" />
                </svg>
                <button
                    class="agentmail"
                    class:busy={agent.talkBusy}
                    title="paste clipboard → local Bonsai2 (or hold v); latest ask wins"
                    onclick={() => void sendClipboardTalk()}
                    >{agent.talkBusy ? '…' : 'paste'}</button
                >
            </div>
        </div>
        {/if}
        {#if game.pageGame && game.gameIdle && (LENS_SLOTS[ui.lens].has('run') || ui.lens === 'run')}
            <!-- A `use game` page's way in: a rail-wide green square
                 pinned to the foot. The toolbar ▷ keeps stop/picker
                 duty once something runs. -->
            <button
                class="bigplay"
                title="run this page as a game — `f` fullscreen · esc stops"
                onclick={(e) => cmdReg.runCommand('game.run', e.isTrusted)}
            ><UiIcon name="play" /></button>
        {/if}
        {#if ui.topChrome && !ui.mobile && !game.gameFullscreen && !deck.present}
            <div class="ribbon-dock"><QuickdialTrigger inline={true} /></div>
        {/if}
    </aside>
    {/if}
{/if}

<style>
    @import './app/styles/rail.css';
    @import './app/styles/ribbon.css';
    @import './app/styles/lenses.css';
    @import './app/styles/minimap.css';
    @import './app/styles/toolbar.css';
    @import './app/styles/rail-controls.css';
    @import './app/styles/bots.css';
    @import './app/styles/feedback.css';
    @import './app/styles/social-doors.css';
    @import './app/styles/call.css';
    @import './app/styles/phone.css';
    .profbtn {
        display: inline-flex;
        align-items: center;
        gap: 5px;
        width: auto !important;
        padding: 0 8px !important;
        font-size: 12px;
        max-width: 136px;
    }
    .profbtn span {
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    .profdot {
        display: inline-block;
        width: 8px;
        height: 8px;
        border-radius: 50%;
        flex-shrink: 0;
    }
</style>
