<script lang="ts">
    // App — lean Read/Boot Svelte 5 shell over `host/web/memex/ui/App.svelte.lina`.
    // r[impl app.load.chunks.shell-split] r[impl app.a11y.live] r[impl app.phone.flow.face] r[impl app.guide] r[impl app.guide.book] r[impl app.guide.done] r[impl app.edit.focused-card.leave] r[impl app.phone.flow.fold] r[impl app.code-drag] r[impl ink.layer.blend] r[impl ink.layer.mask] r[impl ink.layer.filter] r[impl ink.lasso] r[impl cardgeo] r[impl app.pages.menu-fast.worker] r[impl game.save.edit] r[impl game.io] r[impl scan.card] r[impl atproto.offered] r[impl nav.addr.site-owner] r[impl nav.boot.deep-link] r[impl site.name.migrate] r[impl include.ship.skip] r[impl ink.size-guard]
    import AskAgentBar from "./AskAgentBar.svelte";
    import UiIcon from './UiIcon.svelte';
    import { APP_NAME } from './brand.ts';
    import { tick, untrack } from 'svelte';
    import { bootDl, bootItems, warmDl, warm, bootWait } from './bootload.svelte';
    import { gameLoad, loadStageView, fmtLoadMs, cancelGameLoad, dismissGameLoad } from './app/loadprogress.svelte';
    import CompileFailure from './CompileFailure.svelte';
    import { isNegative, isPositiveNumber } from './meaning';
    import { brushPages } from './brushpages.gen.svelte';
    import { hash } from './search';
    import { Doc } from './page';
    import { activeAppPrint, activePagePrint, applyFilter, cardPrint } from './app/filters';
    import { fx } from './app/state/fx.svelte';
    import { apply as affApply, IDENTITY } from './strokesel';
    import { spendPillLabel, spendPillTitle } from './spendrate.gen';
    import { gpuView } from './gpurunlazy.gen';
    import { cppUseNames } from './cppwasm';
    import DeskBar from './DeskBar.svelte';
    import { requestEdit } from './app/readmode';
    import DiagLine from './DiagLine.svelte';
    import { knownFailure } from './diag';
    import { SKETCH_SCHEME, codeSketchMarks } from './sketchbox';
    import { dataUrl } from './media';
    import { sonif } from './sonif.svelte';
    import { CARD_H_FIXED, geo as cardGeoUi } from './cardgeo.svelte';
    import { parseMcq, parseAnswer, graded, wbFences, type Mcq, type Answer as WbAnswer } from './wbkit';
    import { WBC_SCHEME } from './wbcells';
    import { FIG_SCHEME } from './figbox';
    import { estCardHeight } from './cardsize';
    import { lazyHoldPx } from './chunkplan.gen.ts';
    import { cancelWarm } from './fullglue';
    import { hasModuleUse, includeSites } from './includes';
    import { useTarget, useNames } from './pins';
    import { capIcon } from './caps';
    import { fade } from 'svelte/transition';
    import { swallowLog } from './once.ts';
    import { upstream } from './app/upstream.gen.svelte';
    import { parseDialRoute, type ParsedDialRoute } from './operator0.gen';
    import type { OpenDialRouteDetail } from './app/dialroutepage.gen';
    import { isDialRouteRelatedPageName } from './dialroute.gen';
    import Toasts from './Toasts.svelte';
    import GlyphPicker from './GlyphPicker.svelte';
    import OutboxPill from './OutboxPill.gen.svelte';
    import { inbox as inboxFeed, markInboxAllRead, refreshInbox } from './app/inboxfeed.svelte';
    import { CELL_KINDS, MAIN_KINDS, MORE_KINDS } from './cellkinds';
    import { filesChosen } from './app/bigfiles';
    import { files } from './app/state/files.svelte';
    import { audit } from './app/state/audit.svelte';
    import { safeHref } from './urlsafe';
    import { CAP_LABELS } from './capgate';
    import { PALETTE } from './lenses';
    import { isSimtapeCard } from './cardpayload';
    import { blit } from './app/canvaskit';
    import { specTfCss } from './app/specgeom';
    import { acl } from './app/state/acl.svelte';
    import { agent } from './app/state/agent.svelte';
    import { app } from './app/state/app.svelte';
    import { av } from './app/state/av.svelte';
    import { crd } from './app/state/crd.svelte';
    import { deck } from './app/state/deck.svelte';
    import { desk } from './app/state/desk.svelte';
    import { game } from './app/state/game.svelte';
    import { insp } from './app/state/insp.svelte';
    import { gest } from './app/state/gest.svelte';
    import { hist } from './app/state/hist.svelte';
    import { ide } from './app/state/ide.svelte';
    import { lyr } from './app/state/lyr.svelte';
    import { net } from './app/state/net.svelte';
    import { pen } from './app/state/pen.svelte';
    import { play } from './app/state/play.svelte';
    import { proof } from './app/state/proof.svelte';
    import { rt } from './app/state/rt.svelte';
    import { scan } from './app/state/scan.svelte';
    import { sim } from './app/state/sim.svelte';
    import { soc } from './app/state/soc.svelte';
    import { ui } from './app/state/ui.svelte';
    import { vp } from './app/state/vp.svelte';
    import { deskmode } from './app/state/deskmode.gen.svelte';
    import { boot } from './app/engine';
    import { GPU_REDUCED_KEY, gpuAnyway, gpuReducedGo } from './app/gpugate';
    import { LETTER_CUT_Y, CELL_W, PHONE_SAFE_TOP, PHONE_SAFE_BOT, toggleShowCode, openPaperPick, pageCardH } from './app/paper';
    import { cardOffSheet } from './app/paperpick';
    import { degPaperCss, degInkKey, degInk, flowInkPaint } from './app/reduced';
    import { inkCardBox } from './app/flowink';
    import { pageLabel, titleEdit, titleDone, titleFlush } from './app/pagetitle';
    import { pick } from './app/pick';
    import { resize, recenter } from './app/view';
    import { ownDeskHref, homeThumbGate } from './app/callbase.gen';
    import { chatLogs, chatSendHere, chatNameOf } from './app/people.svelte';
    import { helpOff, fbToggle } from './app/feedback';
    import { connectToggle } from './app/connect';
    import { libraryKeyOf } from './app/library';
    import { openShareSheet, EYE_W, EYE_H, deleteHistory, eyeDown, eyeMove, eyeUp } from './app/access';
    import { joinAccept, joinDecline, ticketAccept, ticketDecline } from './app/share';
    import { RING_ICON } from './app/send';
    import { toggleCodeStyle, toggleGlyphView } from './app/codestyle';
    import { toggleChrome } from './app/chrome';
    import { pickDraw } from './app/lens';
    import { ageGradient, ageT, AGE_TICKS } from './agescale';
    import { srcView, cardEditing } from './app/editmode';
    import { displayColor, displayTextColor, rgbaHex, to255, fmtSize } from './app/theme';
    import { cmCard, trackCardEl } from './app/cardeditorlazy.gen.svelte';
    import { focusNow, focusSel, openCmdMenu } from './app/cmdmenu';
    import { pinCardUses } from './app/usepins';
    import { mountInkDetail } from './app/print';
    import { prosePaint } from './app/prose';
    import { flowZoom, flowTextZoom, flowProseWrap, FLOW_NATIVE, FLOW_SOURCE, flowFold } from './phoneflow';
    import { qiEvalSession, qiFaceMode, qiFlowOf, qiA11yOf, qiA11yLabel } from './cardqi.gen';
    import { cardDragStart, cardDragMove, cardDragEnd } from './app/carddrag';
    import { PAGE_GAP, seamClip } from './app/containers';
    import { setKind, removeCard, newCardBelow } from './app/cardops';
    import "./app/repl";
    import "./app/bots";
    import { mountFace } from "./mount.gen";
    import { onDragOver } from './app/imagecards';
    import { dataFileChosen } from './app/datacards';
    import { wbCellWrite, wbMeasure, figMeasure } from './app/widgets';
    import { structuredFace } from './app/structuredfaces';
    import { renderTreeFor, renderTreeBuild } from './app/rendertree';
    import RenderTree from './RenderTree.svelte';
    import { presenterOn, toggleCardZoom } from './app/presentmode';
    import { onCopy, onDrop, onPaste } from './app/dropin';
    import { capsLensToggle, capsRevoke, capMintKey, capWipePage } from './app/capsui';
    import { onCardsPointerDown, onCardsClick, onCardsPointerCapture, onCardsContextMenu, onDblClick } from './app/cardpointer';
    import { openHereMenuBelow, hereImageChosen, ghostStart } from './app/heremenu';
    import { cardGripDown } from './app/transform';
    import { nav, hashChanged, viewUrl } from './app/navigate.svelte';
    import { openPageNamed } from './app/pages';
    import { pageUrl, plainClick, pressThrough, canvasMirror } from './app/links';
    import HoverEditor from './HoverEditor.svelte';
    import LinkedProse from './LinkedProse.svelte';
    import { hasInline, linkPage } from './directives';
    import { rootPath } from './ui/linked.gen.svelte';
    import { textLayer } from './app/textlayer';
    import { isComicKind } from './comic';
    import { pageLinks } from './app/backlinks';
    import { onKeyDown, onKeyUp, releaseGameKeys } from './app/keyboard';
    import { followDest } from './app/plan9lazy.gen';
    import { kindActive, kindKey, kindLabel, kindPress, kindPressable } from './app/kindkeys';
    import { readingOrder, typstBlocks } from './a11y';
    import { onTouchPointerDown, onTouchPointerUp, onPenPointerMove, onPenPointerOut, onPointerDown, bookTouch, onPresenceMove, onPointerMove, onPointerUp, onWrapWheel } from './app/pointer';
    import { doUndo, doRedo } from './app/undo';
    import { codeSketch, codeSketchGripDown, sketchGripDown } from './app/sketch.svelte';
    import { symAxes } from './symmetry';
    import { panelClip, borderWeight } from './app/panels';
    import { quickCapture } from './app/sharein';
    import { gooseOnReads, gooseOnKernelError } from './app/goose';
    import { depHoverScene, outOver } from './app/deplighting';
    import { editAsset, jumpToShowDef } from './app/assets';
    import { explorer as dxExplorer, openVizExplorer, openFigExplorer, pinGraphCached, pinText, exploreKey, srNodes } from './app/diagramexplorer.gen.svelte';
    import { toggleVizPin, vizZBy, vizExpandToggle, vizStepSet, vizStepDelta, vizHighlightStep, vizRestoreHighlight, vizPoke, vizPokeKey, vizDragStart, vizDragMove, vizDragEnd, pinGpus, pinTables } from './app/viz.svelte';
    import { playClick, mobilePlay, answerLink } from './app/gamestart';
    import { answerHost } from './app/tourrun';
    import { HOST_CAP_COPY } from './hostcaps';
    import { answerRead, answerCap } from './app/asks';
    import { specsPaint } from './app/specdraw';
    import { retrySave } from './app/bakes';
    import { allowRemoteMedia } from './app/remotemedia';
    import { INTERNAL_NOTE, pushToLayer, pullFromLayer } from './app/plates';
    import { toggleGameFullscreen } from './app/gameconsole';
    import * as pageMsgs from './app/messages';
    import { cmds } from './app/state/cmds.svelte';
    import { hasDefaultFace } from './kinds.ts';
    import { AppModel, type AppProps, type CopyNoticeKind } from './ui/App.gen.svelte';
    import HeraldTrigger from './HeraldTrigger.svelte';
    import QuickdialTrigger from './QuickdialTrigger.svelte';
    import Plan9Trigger from './Plan9Trigger.svelte';
    let props: AppProps = $props();
    const m = new AppModel(() => props);
    m.init();
    const _loadedCardFaces = new Set<string>();
    $effect(() => {
        const kinds = app.cards.map((c) => c.kind);
        const need = (key: string, load: () => Promise<unknown>) => {
            if (_loadedCardFaces.has(key)) return;
            _loadedCardFaces.add(key);
            void load()
                .then(() => import('./app/kindfaces'))
                .then((kf) => kf.redrawKindFaces())
                .catch((err) => swallowLog(`face:${key}`, err));
        };
        if (kinds.some((k) => k === 'sponsor' || k === 'sale' || k === 'orders')) need('money', () => import('./moneyfaces'));
        if (kinds.includes('venture')) need('venture', () => import('./ventureface'));
        if (kinds.includes('notary')) need('notary', () => import('./notaryface'));
        if (kinds.includes('metrics')) need('metrics', () => import('./metricsface'));
    });


    $effect(() => {
        // Keep data-desk, data-density, data-paper-grid, and data-studio-dark synced on <html>.
        void deskmode.desk;
        void deskmode.density;
        void deskmode.paperGrid;
        void deskmode.studioDark;
        void ui.theme;
        deskmode.syncDom();
    });

    function readOperatorDialRoute(): ParsedDialRoute | null {
        const parsed = parseDialRoute(typeof location !== 'undefined' ? location.href : '');
        return parsed.matched ? parsed : null;
    }

    let operatorDialRoute = $state<ParsedDialRoute | null>(readOperatorDialRoute());

    function syncOperatorDialRoute() {
        operatorDialRoute = readOperatorDialRoute();
    }

    function closeOperatorDialer() {
        operatorDialRoute = null;
        if (typeof location !== 'undefined' && parseDialRoute(location.href).matched) {
            // The address held the dial route while the dialer was open;
            // closing it hands the address back to the page underneath.
            history.replaceState(history.state, '', viewUrl() || location.pathname + location.search);
        }
    }

    function onPageContextMenu(e: MouseEvent) {
        if (e.defaultPrevented || m.snapshotCapture || game.gameOn || ui.worldMode || deck.present) {
            return;
        }
        const t = e.target as HTMLElement | null;
        // Strictly pass through native browser right-click inside editable inputs,
        // CodeMirror editors, and SheetGrid so Copy/Paste/Spellcheck and grid menus stay intact.
        if (t && (t.isContentEditable || t.closest('input, textarea, [contenteditable], .cm-editor, .sheetgrid'))) {
            ui.pageCtxMenu = null;
            return;
        }
        e.preventDefault();
        const menuW = 248;
        const menuH = 176;
        const x = Math.max(8, Math.min(e.clientX, window.innerWidth - menuW - 8));
        const y = Math.max(8, Math.min(e.clientY, window.innerHeight - menuH - 8));
        ui.pageCtxMenu = { x, y };
    }

    function copyCurrentPageLink() {
        ui.pageCtxMenu = null;
        const rel = viewUrl();
        const full = typeof location !== 'undefined' ? (rel ? new URL(rel, location.href).href : location.href) : rel;
        if (full) {
            void navigator.clipboard?.writeText(full).catch((err) => swallowLog('clipboard', err));
            app.status = 'Copied page link';
        }
    }

    function openPageInNewWindow() {
        ui.pageCtxMenu = null;
        if (typeof location !== 'undefined') {
            window.open(location.href, '_blank', 'noopener');
        }
    }

    $effect(() => {
        const onOpen = (ev: Event) => {
            const detail = (ev as CustomEvent<{ number?: string; ownerPreview?: boolean; modeOverride?: ParsedDialRoute['modeOverride'] }>).detail;
            const num = (detail?.number ?? '0').trim() || '0';
            operatorDialRoute = {
                matched: true,
                number: num,
                isOperatorZero: num === '0',
                isNativeDeepLink: false,
                ownerPreview: detail?.ownerPreview ?? true,
                ...(detail?.modeOverride ? { modeOverride: detail.modeOverride } : {}),
            };
        };
        window.addEventListener('memex:open-operator0', onOpen);
        const onOpenDialRoute = (ev: Event) => {
            const detail = (ev as CustomEvent<OpenDialRouteDetail>).detail;
            closeOperatorDialer();
            void import('./app/dialroutepage.gen').then((mod) => mod.openOrCreateUserDialRoutePage(detail)).catch((err) => swallowLog('dialroute:open', err));
        };
        window.addEventListener('memex:open-dial-route', onOpenDialRoute);
        return () => {
            window.removeEventListener('memex:open-operator0', onOpen);
            window.removeEventListener('memex:open-dial-route', onOpenDialRoute);
        };
    });

    // r[impl perf.interactive.skip-unchanged-effects]
    $effect(() => {
        const d = app.doc;
        if (!d || !isDialRouteRelatedPageName(desk.pageName)) return;
        const cards = app.cards;
        const _sig = cards.map((c) => `${c.id}:${c.kind}:${c.text}`).join('\u0000');
        void _sig;
        untrack(() => {
            void import('./app/dialroutepage.gen').then((mod) => mod.syncActiveDocToDialRoute(d, cards)).catch((err) => swallowLog('dialroute:sync', err));
        });
    });
</script>

<svelte:window
    onkeydown={(event) => { if (!m.snapshotCapture) onKeyDown(event); }}
    onkeyup={(event) => { if (!m.snapshotCapture) onKeyUp(event); }}
    onblur={releaseGameKeys}
    onpointerdown={onTouchPointerDown}
    onpointerup={onTouchPointerUp}
    onpointercancel={onTouchPointerUp}
    onpointermove={onPenPointerMove}
    onpointerout={onPenPointerOut}
    onpagehide={() => { titleFlush(); app.doc?.flushNow(); }}
    onhashchange={() => { syncOperatorDialRoute(); hashChanged(); }}
    onpopstate={() => { syncOperatorDialRoute(); hashChanged(); }}
    onpaste={(event) => { if (!m.snapshotCapture) onPaste(event); }}
    oncopy={(event) => { if (!m.snapshotCapture) onCopy(event); }}
/>
<svelte:document
    onvisibilitychange={() => {
        // Edits younger than the 400ms debounce otherwise die with the
        // tab, flush while we still can. `flushNow` opens the write
        // transaction synchronously (a queued 25 ms batch never fires).
        if (document.visibilityState === 'hidden') {
            releaseGameKeys();
            // A title still being typed in the header is part of the
            // page too: commit it before the flush (pagetitle.lina).
            titleFlush();
            return app.doc?.flushNow();
        }
        // A link that went silent while we were hidden reads as up until
        // the clamped watchdog notices, check it once the wake has
        // drained whatever datagrams queued while frozen.
        // A dropped link reconnects on its own (the hub's backoff loop).
        window.setTimeout(() => net.session?.hub.checkLinks(), 2000);
    }}
/>

{#snippet popoverClose(dismiss: (event: MouseEvent) => void)}
    <button class="popoverclose" type="button" aria-label="Close" title="Dismiss" onclick={dismiss}>×</button>
{/snippet}

<!-- A prose bake's screen-reader twin: headings and paragraphs, the
     words the bake shows (a11y.ts typstBlocks). -->
<!-- r[impl app.load.lazy-card-hold] A specialist card's component loads on
     demand. Until it lands, this box holds the height the document stores for
     the card, so the cards below it do not move. -->
{#snippet lazyHold(card: { h?: number; kind: string; text: string })}<div class="lazyhold" aria-busy="true" style:height="{lazyHoldPx(card.h ?? 0, estCardHeight(card.kind, card.text))}px"></div>{/snippet}
{#snippet srText(src: string)}<div class="sronly">{#each typstBlocks(src) as b}{#if b.level}<div role="heading" aria-level={b.level}>{b.text}</div>{:else}<p>{b.text}</p>{/if}{/each}</div>{/snippet}
<!-- Shell output: nu's ANSI colors as inert styled spans. -->

{#snippet noticeCopy(text: string, kind: CopyNoticeKind, label: string)}
    <button class:copynote={kind === 'status'} title={label} aria-label={label} onclick={(e) => m.copyNotice(text, e, kind)}>
        {#if m.copiedNotice === kind}Copied{:else}<UiIcon name="copy" size={14} />{/if}
    </button>
{/snippet}

<!-- A card's table (a `show_*` frame, or a document's `let` of a frame).
     A row of negative `w` is a removal and takes the meaning palette's
     sign color (app/styles/meaning.css); its `-1` still says it. -->
<!-- r[impl app.a11y.diagram-graph] A picture's parts, said in words for
     a screen reader without opening the explorer: the same graph the
     explorer walks, built from the value or the Draw primitives. -->
{#snippet diagramSr(name: string, specs: any[], text: string | null)}
    {@const dg = pinGraphCached(name, specs, text)}
    <ul class="dx-sr" role="list" aria-label="{dg.summary}. {dg.nodes.length} parts" data-dx-graph={name}>
        {#each srNodes(dg) as n (n.id)}<li role="listitem" aria-label={n.label} data-dx-node={n.id}>{n.label}</li>{/each}
    </ul>
{/snippet}
{#snippet diagramOpenBtn(name: string, open: (el: HTMLElement) => void)}
    <button
        class="dx-open"
        type="button"
        title="Explore diagram (F)"
        aria-label="Blow up diagram {name}"
        aria-haspopup="dialog"
        onpointerdown={(e) => e.stopPropagation()}
        onclick={(e) => open(e.currentTarget)}
        onkeydown={(e) => exploreKey(e, () => open(e.currentTarget as HTMLElement))}
    >{@render expandIco()}</button>
{/snippet}
{#snippet outTable(name: string, t: { cols: string[]; rows: string[][]; dropped: number })}
    {@const wi = t.cols.indexOf('w')}
    <div class="outtablewrap">
        <button
            class="outdl"
            title="download this table as an Excel workbook"
            onpointerdown={(e) => e.stopPropagation()}
            onclick={(e) => { e.stopPropagation(); void import('./xlsx').then((m) => m.downloadXlsx(name, t.cols, t.rows)); }}
        >⤓ xlsx</button>
        <table class="outtable">
            <thead><tr>{#each t.cols as h}<th>{h}</th>{/each}</tr></thead>
            <tbody>
                {#each t.rows as row}
                    <tr class:mp-neg={wi >= 0 && isNegative(row[wi] ?? '')}>{#each row as v, ci}<td class:num={/^-?[\d.,]+[%kMB]?$/.test(v)} class:wcell={ci === wi} class:mp-pos={ci === wi && isPositiveNumber(v)}>{v}</td>{/each}</tr>
                {/each}
                {#if t.dropped}<tr><td class="more" colspan={t.cols.length}>… {t.dropped} more rows</td></tr>{/if}
            </tbody>
        </table>
    </div>
{/snippet}

{#snippet expandIco()}
    <svg class="expi" viewBox="0 0 16 16" width="13" height="13" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M9.3 2.7 H13.3 V6.7 M13.3 2.7 L8.7 7.3 M6.7 13.3 H2.7 V9.3 M2.7 13.3 L7.3 8.7"/></svg>
{/snippet}



<div
    class="shell"
    data-os-show-code={ui.osShowCode ? 'on' : undefined}
    data-os-inspector={ui.osShowDev ? 'on' : undefined}
    data-os-app-mode={ui.osAppChromeOpen ? 'chrome' : (ui.readMode && !ui.osShowCode ? 'full' : undefined)}
    class:has-deskbar={(!game.gameFullscreen && !deck.present && !ui.drawingFocus) || ui.guestbookEmbed}
    class:guestbook-embed={ui.guestbookEmbed}
    class:desk-document={deskmode.desk === 'document'}
    class:desk-studio={deskmode.desk === 'studio'}
    class:studio-dark={deskmode.desk === 'studio' && deskmode.studioIsDark}
    class:desk-ide={deskmode.desk === 'ide'}
    class:ide-outline-open={deskmode.desk === 'ide' && deskmode.ideOutlineOpen}
    class:desk-lounge={deskmode.desk === 'lounge'}
    class:gamefs={game.gameFullscreen}
    class:stage-active={game.gameFullscreen || !game.gameIdle}
    class:presenting={!!deck.present}
    class:laser={!!deck.present?.laser}
    class:chrome={deskmode.legacyRail && ui.chromeOn && !ui.readMode}
    class:ribbon={deskmode.legacyRail && ui.topChrome && !ui.readMode}
    class:readmode={ui.readMode} class:infinite={vp.infinite}
    class:lens-draw={ui.lens === 'draw'}
    class:drawing-focus={ui.drawingFocus}
    class:lens-code={ui.lens === 'code'}
    class:lens-run={ui.lens === 'run'}
    class:lens-debug={ui.lens === 'debug'}
    class:lens-prose={ui.lens === 'prose'}
    class:helpmode={soc.helpMode}
    use:applyFilter={fx.tick >= 0 ? activeAppPrint() : null}
>
    <AskAgentBar />
    {#if ui.drawingFocus && app.doc}
        <div class="drawing-tools" role="group" aria-label="Drawing tools">
            <button aria-label="Pen" title="Pen" aria-pressed={app.tool === 'draw' && !pen.erase} onclick={() => { pickDraw(); pen.erase = false; }}>
                <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M3 17l1-5L14 2l4 4L8 16zM11 5l4 4M4 12l4 4"/></svg>
            </button>
            <button aria-label="Eraser" title="Eraser" aria-pressed={app.tool === 'draw' && pen.erase} onclick={() => { pickDraw(); pen.erase = true; }}>
                <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M7 17l-5-5L12 2l6 6-9 9H7Zm-1-9 6 6m-3 3h9"/></svg>
            </button>
            <div class="focus-inks">
                {#each PALETTE as color, i}
                    <button aria-label={`Ink colour ${i + 1}`} title={`Ink colour ${i + 1}`} aria-pressed={!pen.erase && color.every((v, j) => v === pen.inkColor[j])}
                        style:--ink={`rgb(${to255(displayColor(color)).slice(0, 3).join(' ')})`}
                        class="focus-swatch" onclick={() => { pen.inkColor = color; pen.erase = false; pickDraw(); }}></button>
                {/each}
            </div>
            <button aria-label="Undo" title="Undo (Z)" disabled={!app.undoDepth} onclick={() => void doUndo()}>
                <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M7 4 2 9l5 5M3 9h9q5 0 5 6"/></svg>
            </button>
            <button aria-label="Redo" title="Redo (Y)" disabled={!app.redoDepth} onclick={() => void doRedo()}>
                <svg viewBox="0 0 20 20" aria-hidden="true"><path d="m13 4 5 5-5 5m4-5H8q-5 0-5 6"/></svg>
            </button>
            <button aria-label="Open {APP_NAME}" title="Open {APP_NAME}" onclick={() => m.leaveDrawingFocus()}>
                <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M8 3H3v14h14v-5M11 3h6v6m0-6-9 9"/></svg>
            </button>
        </div>
    {/if}
    <!-- Grant chips, shared by the caps box and the capability
         lens's grants section — same rows, same handlers. -->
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
    {#snippet capGrants()}
        {#each acl.capsRows as r (r.id)}
            {@const keyCap = r.holder.startsWith('key:')}
            {@const dead = r.state !== 'open' || r.lapsed || r.uses === 0}
            <span
                class="capchip"
                class:dead
                class:keycap={keyCap}
                role={keyCap && !dead ? 'button' : undefined}
                title="{r.id} {r.right} {r.target} → {r.holder} · {r.state}{r.lapsed ? ' (lapsed)' : ''}{r.until != null && !r.lapsed ? ` · until ${new Date(r.until).toLocaleTimeString()}` : ''}{r.uses != null ? ` · ${r.uses} use${r.uses === 1 ? '' : 's'} left` : ''}{r.used ? ` · used ×${r.used}` : ''}{keyCap && !dead ? ' · click to copy the token' : ''}"
                onclick={keyCap && !dead
                    ? () => void navigator.clipboard?.writeText(r.holder.slice(4)).catch((e) => swallowLog('clipboard', e))
                    : undefined}
                ><UiIcon name={keyCap ? 'key' : capIcon(r.right, r.state)} size={14} />{#if r.until != null}<sup><UiIcon name="hourglass" size={10} /></sup>{/if}{#if r.uses != null}<sup>×{r.uses}</sup>{/if}{#if r.used > 0}<sup>{r.used}</sup>{/if}{#if app.mode === 'edit' && !dead && (r.right !== 'publish' || r.holder !== 'public')}<button
                        class="capx"
                        title="revoke this grant"
                        onpointerdown={(e) => { e.stopPropagation(); if (e.button === 0) capsRevoke(r); }}
                    >✕</button
                    >{/if}</span
            >
        {:else}
            <span class="capchip capnone" title="no grants — this page extends no capabilities">⬡</span>
        {/each}
        {#if app.mode === 'edit'}
            <button
                class="capchip capmint"
                title="copy a read link for this page — anyone who opens it can read the page"
                onpointerdown={(e) => e.stopPropagation()}
                onclick={(e) => {
                    e.stopPropagation();
                    void capMintKey('publish');
                }}><UiIcon name="key" />+</button
            ><button
                class="capchip capmint"
                title="copy a write link for this page — anyone who opens it can write on the page"
                onpointerdown={(e) => e.stopPropagation()}
                onclick={(e) => {
                    e.stopPropagation();
                    void capMintKey('write');
                }}>✎+</button
            >{#if net.session?.connected && app.doc && net.session.rosterOf(app.doc.id) && net.session.hub.role(net.session.rosterOf(app.doc.id)!) === 'admin'}<button
                    class="capchip capmint"
                    title="Compact History — the host keeps one copy of this page instead of every edit ever made. Nothing on the page changes; new readers load faster."
                    onpointerdown={(e) => e.stopPropagation()}
                    onclick={(e) => {
                        e.stopPropagation();
                        void capWipePage();
                    }}><UiIcon name="broom" /></button
                >{/if}
        {/if}
    {/snippet}
    <!-- Unified calm top bar for both Read and Edit modes across all 4 Desks. -->
    {#if ui.guestbookEmbed}
        {#await import('./GuestbookBar.svelte') then { default: GuestbookBar }}<GuestbookBar />{/await}
    {:else if !game.gameFullscreen && !deck.present && !ui.drawingFocus}
        <DeskBar />
        {#if deskmode.desk === 'document' && !ui.readMode && !ui.editLocked}
            {#await import('./DocumentDeskChrome.svelte') then { default: DocumentDeskChrome }}<DocumentDeskChrome />{/await}
        {/if}
    {/if}
    <div class="sronly" role="status" aria-live="polite" aria-atomic="true">{ui.srSay}</div>
    {#if pageLinks().length}
        <!-- Canvas ink is invisible to assistive tech: the page's
             [[links]] get a real focusable nav so keyboard/SR users can
             follow them. Visually hidden. -->
        <nav class="sronly" aria-label="page links">
            {#each pageLinks() as l}
                <button onclick={() => void openPageNamed(l.name)}>
                    {l.label || l.name}
                </button>
            {/each}
        </nav>
    {/if}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
        class="canvas-wrap"
        role="main"
        aria-label="page"
        bind:this={app.wrap}
        use:applyFilter={fx.tick >= 0 ? activePagePrint() : null}
        ondragover={onDragOver}
        ondrop={onDrop}
        onpointermovecapture={onPresenceMove}
        onwheel={onWrapWheel}
        oncontextmenu={onPageContextMenu}
    >
        <!-- The page's ink and paper: the cards' DOM twins and the
             page-links nav carry what a screen reader reads. -->
        <canvas
            bind:this={app.canvas}
            aria-hidden="true"
            style:cursor={app.tool === 'cursor' || !vp.showCode
                ? gest.cursorDrag
                    ? 'grabbing'
                    : 'default'
                : app.tool === 'sprite' || app.tool === 'audio' || app.tool === 'portal' || app.tool === 'level' ? 'crosshair' : undefined}
            onpointerdown={onPointerDown}
            onpointermove={onPointerMove}
            onpointerup={onPointerUp}
            onpointercancel={onPointerUp}
            ondblclick={onDblClick}
        ></canvas>
        {#if crd.snapPaint && crd.snapCover}
            <!-- The target page's cached picture, where its canvas is
                 warming: the sheet rect on the same affine as the
                 compositor, above the stale DOM so a turn reads as one
                 image. `snapCover` releases it once the mount lands and
                 the live page fades over it. -->
            <img
                class="pagesnap"
                src={crd.snapPaint.url}
                alt=""
                style:width="{crd.snapPaint.w}px"
                style:height="{crd.snapPaint.h}px"
                style:transform={vp.cardTransform}
                out:fade={{ duration: 240 }}
            />
        {/if}
        {#if deskmode.legacyRail && (ui.mobile || ui.pagedNarrow) && !ui.mobileEditOn && !ui.readMode && app.doc && !game.gameFullscreen && !deck.present}
            <!-- Phone flow's switch: the column (default on a phone, and on
                 a document page in a too-narrow desktop window) or
                 the sheet as authored. Styles: app/styles/cards.css. -->
            <button
                class="flowtoggle"
                title={ui.phoneFlow ? 'show the page as its sheet' : 'show the page as one column'}
                onclick={() => (ui.phoneSheet = !ui.phoneSheet)}
            >{ui.phoneFlow ? '▭ sheet' : '☰ column'}</button>
        {/if}
        {#if deskmode.legacyRail && ui.mobile && !ui.readMode && app.doc && !game.gameFullscreen && !deck.present}
            <!-- A touch device has no double-click: the add-cell path is
                 this on-screen button. Reader mode keeps it visible but
                 disabled, pointing at the mobile editing unlock. -->
            <button
                class="addcellbtn"
                disabled={ui.editLocked}
                title={ui.editLocked
                    ? 'read-only — unlock editing on this device to add a card'
                    : 'tap to add a card under the last one in view'}
                onclick={() => openHereMenuBelow()}
            ><UiIcon name="plus" /> tap to add a card</button>
        {/if}
        <!-- Cards ride the same affine as the compositor. The container is
             always pointer-transparent; individual cards only catch the
             pointer in edit mode, so draw-mode ink can cross them. The
             column's tap (onCardsClick) has its keyboard path in
             kindkeys.ts and the cards' own controls. -->
        <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
        <div
            class="cards"
            class:editing={ui.showCardChrome && app.tool === 'cursor'}
            class:readcode={!ui.showCardChrome && app.tool === "cursor" && vp.showCode && !ui.phoneFlow}
            class:inking={app.tool === 'draw'}
            class:notes={ui.annotate}
            class:codelens={(ui.lens === 'code' || deskmode.desk === 'ide') && app.tool === 'cursor'}
            class:proselens={(ui.lens === 'prose' || deskmode.desk === 'document') && app.tool === 'cursor'}
            class:agelens={ui.lens === 'age'}
            class:phoneflow={ui.phoneFlow}
            style:transform={ui.phoneFlow ? 'none' : vp.cardTransform}
            onpointerdowncapture={onCardsPointerCapture}
            onpointerdown={onCardsPointerDown}
            onclick={onCardsClick}
            oncontextmenu={onCardsContextMenu}
        >
            {#if !app.gpuReduced}<div class="inkdetailmount" use:mountInkDetail></div>{/if}
            {#if app.gpuReduced}
                <!-- Reduced mode's sheet: the wgpu canvas under this
                     overlay stays blank, so the paper rect and the doc's
                     strokes/texts render here, riding the same affine.
                     Both are pointer-transparent — the real canvas still
                     owns gestures. -->
                <div
                    class="degpaper"
                    style:width="{vp.paperW}px"
                    style:height="{vp.paperH}px"
                    style:background={degPaperCss()}
                ></div>
                <canvas
                    class="degink"
                    width={vp.paperW}
                    height={vp.paperH}
                    style:width="{vp.paperW}px"
                    style:height="{vp.paperH}px"
                    use:degInk={degInkKey()}
                ></canvas>
            {/if}
            <!-- US-letter cut line: everything above prints at true size.
                 Portrait sheets with code shown only — landscape's
                 letter cut is a width thing, and code hidden is for reading. -->
            {#if vp.showCode && vp.paperFmt === 'portrait'}
                <div class="letterline" style:top="{LETTER_CUT_Y}px" style:width="{vp.paperW}px">
                    <span>letter</span>
                </div>
            {/if}
            <!-- Phone safe area: the sheet models a whole phone screen,
                 but the notch and the home indicator eat the ends — the
                 dashed inset is where content is guaranteed visible.
                 Each continuation sheet gets its own. Code shown only. -->
            {#if vp.showCode && vp.paperFmt === 'phone'}
                {#each Array(vp.pageCount) as _, k}
                    <div
                        class="safeline"
                        style:top="{k * vp.sheetStride + PHONE_SAFE_TOP}px"
                        style:height="{vp.paperH - PHONE_SAFE_TOP - PHONE_SAFE_BOT}px"
                        style:width="{vp.paperW}px"
                    >
                        {#if k === 0}<span>safe</span>{/if}
                    </div>
                {/each}
            {/if}
            {#if rt.vizPinned.some((p) => p.leader?.show)}
                <svg class="vizleaders" width="1" height="1" aria-hidden="true">
                    {#each rt.vizPinned as p (p.name)}
                        {#if p.leader?.show}
                            <path
                                class="vizleader-path"
                                class:overlap={p.overlapping}
                                d={p.leader.path}
                            />
                            <circle
                                class="vizleader-dot"
                                class:overlap={p.overlapping}
                                cx={p.leader.x0}
                                cy={p.leader.y0}
                                r="2.5"
                            />
                            <circle
                                class="vizleader-end"
                                class:overlap={p.overlapping}
                                cx={p.leader.x1}
                                cy={p.leader.y1}
                                r="2"
                            />
                        {/if}
                    {/each}
                </svg>
            {/if}
            {#each rt.vizPinned as p (p.name)}
                <div
                    class="vizpin"
                    class:vizpin-overlap={p.overlapping}
                    data-viz-name={p.name}
                    data-overlapping={p.overlapping ? 'true' : 'false'}
                    data-step-idx={p.stepIdx ?? 0}
                    data-step-count={p.stepCount ?? 1}
                    data-step-line={p.stepLine ?? ''}
                    style:left="{p.x}px"
                    style:top="{p.y}px"
                    style:z-index={p.z || 1}
                    onpointerdown={() => {
                        p.z = ++rt.vizZTop;
                        vizZBy.set(p.name, p.z);
                    }}
                    onkeydown={(e) => exploreKey(e, () => openVizExplorer(p, e.currentTarget.querySelector('.dx-open')))}
                >
                    <div
                        class="vizpinhead"
                        onpointerdown={(e) => vizDragStart(e, p)}
                        onpointermove={vizDragMove}
                        onpointerup={vizDragEnd}
                        onpointercancel={vizDragEnd}
                    >
                        <span class="vizpin-name">{p.name}</span>
                        {#if (p.stepCount ?? 1) > 1}
                            <div
                                class="vizstep"
                                role="group"
                                aria-label="Value evolution for {p.name}"
                                onpointerdown={(e) => e.stopPropagation()}
                            >
                                <button
                                    class="vizstep-btn"
                                    type="button"
                                    disabled={(p.stepIdx ?? 0) <= 0}
                                    title="Previous snapshot"
                                    aria-label="Previous snapshot"
                                    onclick={() => vizStepDelta(p.name, -1)}
                                >◀</button>
                                <span class="vizstep-pill" title={p.stepLabel || `Line ${p.stepLine ?? ''}`}>
                                    L{p.stepLine} · {(p.stepIdx ?? 0) + 1}/{p.stepCount}
                                </span>
                                <button
                                    class="vizstep-btn"
                                    type="button"
                                    disabled={(p.stepIdx ?? 0) >= (p.stepCount ?? 1) - 1}
                                    title="Next snapshot"
                                    aria-label="Next snapshot"
                                    onclick={() => vizStepDelta(p.name, 1)}
                                >▶</button>
                                {#if p.stepLines && p.stepLines.length <= 8}
                                    <span class="vizstep-dots">
                                        {#each p.stepLines as sl, si}
                                            <button
                                                class="vizstep-dot"
                                                class:active={si === (p.stepIdx ?? 0)}
                                                type="button"
                                                title="L{sl}{p.stepLabels?.[si] ? `: ${p.stepLabels[si]}` : ''}"
                                                aria-label="Jump to line {sl}"
                                                aria-pressed={si === (p.stepIdx ?? 0)}
                                                onpointerenter={() => vizHighlightStep(p.name, si)}
                                                onpointerleave={() => vizRestoreHighlight(p.name)}
                                                onclick={() => vizStepSet(p.name, si)}
                                            ></button>
                                        {/each}
                                    </span>
                                {/if}
                            </div>
                        {/if}
                        {@render diagramOpenBtn(p.name, (el) => openVizExplorer(p, el))}
                        <button class="vizpin-close" title="hide this picture (bring it back from the name's menu)" onclick={() => toggleVizPin(p.name)}>✕</button>
                    </div>
                    <div class="vizbody" role="group" aria-label="{p.name}, a picture" style:width="{p.w}px" style:height="{p.h}px">
                        <canvas
                            width={Math.ceil(p.w * 2)}
                            height={Math.ceil(p.h * 2)}
                            style:width="{p.w}px"
                            style:height="{p.h}px"
                            use:specsPaint={{ specs: p.specs, view: p.view ?? null, tick: rt.specAssetTick }}
                            aria-hidden="true"
                        ></canvas>
                        {@render diagramSr(p.name, p.specs, pinText(p))}
                        {#each p.specs as s}
                            {#if s.kind === 'expand' && s.key}
                                <button
                                    class="vizxp"
                                    class:vizxopen={s.open}
                                    style:left="{(s.x ?? 0) - p.vx}px"
                                    style:top="{(s.y ?? 0) - p.vy}px"
                                    title={s.open ? 'collapse' : 'expand'}
                                    onclick={() => vizExpandToggle(p.name, s.key!, !!s.open)}
                                ></button>
                            {:else if s.kind === 'poke' && s.on}
                                <!-- an `Img::Poke` region: transparent, drawn
                                     order decides hits — nested regions emit
                                     later, so the deepest covers its parent. -->
                                <div
                                    class="vizpoke"
                                    role="button"
                                    tabindex="0"
                                    aria-label={s.on}
                                    onkeydown={vizPokeKey}
                                    style:left="{s.transform ? 0 : (s.x ?? 0) - p.vx}px"
                                    style:top="{s.transform ? 0 : (s.y ?? 0) - p.vy}px"
                                    style:width="{s.w}px"
                                    style:height="{s.h}px"
                                    style:transform={specTfCss(s, p)}
                                    title={s.on}
                                    onpointerdown={(e) => vizPoke(e, p, s)}
                                ></div>
                            {/if}
                        {/each}
                    </div>
                    <!-- r[impl program.picture.gpu] -->
                    {#each pinGpus(p.specs) as text, gi (gi)}<div use:gpuView={{ text, onReads: gooseOnReads, onKernelError: gooseOnKernelError }}></div>{/each}
                </div>
            {/each}
            {#if vp.pageCount > 1}
                <!-- Continuation sheets: the paged flow's pages 2…N (page
                     1 is the paper itself), a number on every one, and a
                     dashed cut line at each seam — centered in the gap on
                     paged pages, on the seam itself where sheets abut. -->
                {#each Array(vp.pageCount) as _, k}
                    {#if k > 0}
                        <div class="pagesheet" class:cont={!vp.docPaged} style:top="{k * vp.sheetStride}px" style:height="{vp.paperH}px"></div>
                        <div class="pagecut" style:top="{vp.docPaged ? k * vp.sheetStride - PAGE_GAP / 2 : k * vp.sheetStride}px"></div>
                    {/if}
                    <div class="pagefoot" style:top="{k * vp.sheetStride + vp.paperH - 84}px">{k + 1} / {vp.pageCount}</div>
                {/each}
            {/if}
            {#if game.blankPage && ui.readMode && !ui.phoneFlow && app.doc && !app.doc.readOnly && !net.libraryReadOnly}
                <!-- r[impl app.read.blank] A blank page in the reading
                     view says so, and offers the one way to write on it. -->
                <button
                    class="blankhint"
                    style:left="48px"
                    style:top="72px"
                    style:width="{CELL_W}px"
                    onpointerdown={(e) => e.stopPropagation()}
                    onclick={(e) => {
                        e.stopPropagation();
                        requestEdit();
                        if (!ui.readMode) ghostStart();
                    }}
                >This page is empty.<br /><span class="bhsub">✎ Edit to write on it</span></button>
            {:else if !ui.drawingFocus && !ui.guestbookEmbed && game.blankPage && !ui.readMode && deskmode.desk !== 'studio' && !(app.mode === 'edit' && crd.focusedCardId)}
                <!-- The "just start typing" affordance: a blank page
                     wears a ghost card where its first card will go —
                     click (or double-click anywhere on the sheet)
                     lands the caret. -->
                <button
                    class="blankhint"
                    style:left="48px"
                    style:top="72px"
                    style:width="{CELL_W}px"
                    onpointerdown={(e) => e.stopPropagation()}
                    onclick={(e) => {
                        e.stopPropagation();
                        ghostStart();
                    }}
                >＋ start typing — a card holds words and code<br /><span class="bhsub">click here, or double-click anywhere on the sheet</span></button>
            {/if}
            {#if rt.assetChips.length}
                <!-- Shown while a game runs on purpose: the chip is how
                     you get at the sprite's art without stopping play. -->
                {#each rt.assetChips as chip (chip.name)}
                    <button
                        class="assetchip"
                        style:left="{chip.x}px"
                        style:top="{chip.y - 30}px"
                        title="draw on the {chip.what} — ink over it is baked into game::sprite(&quot;{chip.name}&quot;) · or ⌘-click the name in the code"
                        onpointerdown={(e) => e.stopPropagation()}
                        onclick={() => editAsset(chip.name)}
                    >✎ edit “{chip.name}”</button>
                {/each}
            {/if}
            {#if lyr.selLoop || (lyr.strokeSel && app.tool === 'select')}
                <!-- r[impl ink.lasso] The loop being drawn, then the picked
                     strokes' box with its scale corners and turn handle,
                     in page units; sizes hold steady on screen. -->
                {@const u = vp.dpr / vp.zoom}
                <svg class="strokesel" width="1" height="1">
                    {#if lyr.selLoop}
                        <polyline points={lyr.selLoop.map((p) => p.join(',')).join(' ')} fill="rgba(57,112,233,0.08)" stroke="#3970e9" stroke-width={1.5 * u} stroke-dasharray="{6 * u} {4 * u}" />
                    {:else if lyr.strokeSel}
                        {@const [x0, y0, x1, y1] = lyr.strokeSel.box}
                        {@const t = lyr.selDrag?.mat ?? IDENTITY}
                        {@const q = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(([x, y]) => affApply(t, x, y))}
                        {@const top = affApply(t, (x0 + x1) / 2, y0)}
                        {@const knob = affApply(t, (x0 + x1) / 2, y0 - 28 * u)}
                        <polygon points={q.map((p) => p.join(',')).join(' ')} fill="none" stroke="#3970e9" stroke-width={1.5 * u} stroke-dasharray="{6 * u} {4 * u}" />
                        <line x1={top[0]} y1={top[1]} x2={knob[0]} y2={knob[1]} stroke="#3970e9" stroke-width={1.5 * u} />
                        {#each q as p, i (i)}
                            <rect x={p[0] - 5 * u} y={p[1] - 5 * u} width={10 * u} height={10 * u} fill="#fff" stroke="#3970e9" stroke-width={1.5 * u} />
                        {/each}
                        <circle cx={knob[0]} cy={knob[1]} r={6 * u} fill="#fff" stroke="#3970e9" stroke-width={1.5 * u} />
                    {/if}
                </svg>
            {/if}
            {#if rt.panels.length || pen.cutPreview}
                <!-- r[impl comic.panels.borders] The comic panels' borders in
                     page units at the page's weight, and the cut being
                     dragged as a dashed line. -->
                {@const u = vp.dpr / vp.zoom}
                <svg class="symguide panelguide" width="1" height="1">
                    {#each rt.panels as p (p.id)}
                        <polygon points={p.pts.map((q) => q.join(',')).join(' ')} fill="none" stroke="#1b1b1b" stroke-width={borderWeight()} stroke-linejoin="miter" data-panel={p.id} />
                    {/each}
                    {#if pen.cutPreview}
                        {@const [a, b] = pen.cutPreview}
                        <line x1={a[0]} y1={a[1]} x2={b[0]} y2={b[1]} stroke="#e85d75" stroke-width={2 * u} stroke-dasharray="{8 * u} {6 * u}" />
                    {/if}
                </svg>
            {/if}
            {#if pen.sym.mode !== 'off' && app.tool === 'draw' && app.mode === 'draw' && pen.symCenter}
                <!-- r[impl ink.symmetry.guide] The symmetry guide in page
                     units: the mirror axes or the spokes through the
                     centre, the live copies' outlines while a stroke
                     draws, and the centre's handle. Sizes hold steady on
                     screen. -->
                {@const u = vp.dpr / vp.zoom}
                {@const c = pen.symCenter}
                {@const reach = 3 * Math.max(vp.paperW, vp.paperH, 2000)}
                <svg class="symguide" width="1" height="1">
                    {#each symAxes(pen.sym) as a, i (i)}
                        {@const back = pen.sym.mode === 'radial' ? 0 : reach}
                        <line x1={c[0] - Math.cos(a) * back} y1={c[1] - Math.sin(a) * back} x2={c[0] + Math.cos(a) * reach} y2={c[1] + Math.sin(a) * reach} stroke="#e85d75" stroke-width={1.5 * u} stroke-dasharray="{8 * u} {6 * u}" opacity="0.75" />
                    {/each}
                    {#each pen.symPreview as pts, i (i)}
                        <polyline points={pts.map((p) => p.join(',')).join(' ')} fill="none" stroke={pen.erase ? '#999' : pen.inkCss} stroke-width={Math.max(1.5 * u, pen.brushSize * 64)} stroke-linecap="round" stroke-linejoin="round" opacity="0.85" />
                    {/each}
                    <circle cx={c[0]} cy={c[1]} r={9 * u} fill="#fff" stroke="#e85d75" stroke-width={2 * u} />
                    <circle cx={c[0]} cy={c[1]} r={2.5 * u} fill="#e85d75" />
                </svg>
            {/if}
            {#if rt.assetFlash}
                <div
                    class="assetflash"
                    style:left="{rt.assetFlash.x0 - 10}px"
                    style:top="{rt.assetFlash.y0 - 10}px"
                    style:width="{rt.assetFlash.x1 - rt.assetFlash.x0 + 20}px"
                    style:height="{rt.assetFlash.y1 - rt.assetFlash.y0 + 20}px"
                ></div>
            {/if}
            <!-- Live-scene `Img::Prose` bakes, carved off the vector
                 layer — the typeset rides the overlay affine as SVG, so
                 story text stays crisp where the layer's fixed ~1
                 texel/unit raster blurred. -->
            <!-- Live-scene `gpu` prims: a goose page's `GpuView`s, each its
                 own WebGPU canvas run by gpurun.ts. -->
            {#each rt.liveGpu as g (g.key)}
                <div
                    class="livegpu"
                    style:left="{g.x}px"
                    style:top="{g.y}px"
                    use:gpuView={{ text: g.text, onReads: gooseOnReads, onKernelError: gooseOnKernelError }}
                ></div>
            {/each}
            {#each rt.liveProse as p (p.key)}
                <div class="liveprose" style:left="{p.x}px" style:top="{p.y}px">
                    {#if rt.liveProseBmp[p.key]}
                        {@render srText(rt.liveProseBmp[p.key].sr)}
                        <div
                            class="proseimg"
                            aria-hidden="true"
                            style:width="{rt.liveProseBmp[p.key].w}px"
                            style:height="{rt.liveProseBmp[p.key].h}px"
                            use:textLayer={{ svg: rt.liveProseBmp[p.key].svg ?? '', sr: rt.liveProseBmp[p.key].sr ?? '', on: ui.readMode && !(ui.annotate && app.tool === 'draw') }}
                        >{@html rt.liveProseBmp[p.key].svg}</div>
                        {#each rt.liveProseBmp[p.key].links as l}
                            {#if l.dest.startsWith('lit-page:')}
                                <a
                                    class="proselink"
                                    aria-label={l.label || undefined}
                                    data-wiki={l.dest.slice(9)}
                                    href={pageUrl(linkPage(l.dest.slice(9)))}
                                    title={l.label || l.dest.slice(9)}
                                    style:left="{l.x}px"
                                    style:top="{l.y}px"
                                    style:width="{l.w}px"
                                    style:height="{l.h}px"
                                    onpointerdown={(e) => {
                                        e.stopPropagation();
                                        bookTouch(e);
                                    }}
                                    onclick={(e) => {
                                        if (!plainClick(e)) return;
                                        e.preventDefault();
                                        if (performance.now() - gest.pinchStamp < 500) return;
                                        followDest(l.dest);
                                    }}
                                ></a>
                            {:else}
                                <a
                                    class="proselink"
                                    aria-label={l.label || undefined}
                                    href={safeHref(l.dest)}
                                    target="_blank"
                                    rel="noopener noreferrer"
                                    title={l.label || l.dest}
                                    style:left="{l.x}px"
                                    style:top="{l.y}px"
                                    style:width="{l.w}px"
                                    style:height="{l.h}px"
                                    onpointerdown={(e) => {
                                        e.stopPropagation();
                                        bookTouch(e);
                                    }}
                                ></a>
                            {/if}
                        {/each}
                    {/if}
                </div>
            {/each}
            <!-- Canvas texts, Typst-baked like prose (the vector text
                 layer is gone — it rasterized at ~1 texel/unit). `y` is
                 the baseline origin: `b.baseline` is the bake's first-line
                 baseline measured off the Typst frame. The `h - 0.25em`
                 fallback (bake height minus a descent) only matters if a
                 stale worker returns no baseline. -->
            {#each readingOrder(rt.pageTexts) as t (t.id)}
                {@const b = rt.pageTextBmp[t.id]}
                {@const oy = b ? (b.baseline ?? b.h - t.size * 0.25) : 0}
                <div
                    class="liveprose pagetext"
                    style:color={rgbaHex(displayTextColor(t.color))}
                    data-tid={t.id}
                    style:order={ui.flowRank?.get(`text:${t.id}`)}
                    style:zoom={ui.flowRank ? flowTextZoom(b?.w ?? 200, ui.flowColPx) : undefined}
                    style:left="{t.x}px"
                    style:top="{b ? t.y - oy : t.y}px"
                    style:transform={t.rot ? `rotate(${t.rot}deg)` : undefined}
                    style:transform-origin={t.rot ? `0 ${oy}px` : undefined}
                >
                    {#if b}
                        {@render srText(b.sr)}
                        <div
                            class="proseimg"
                            aria-hidden="true"
                            style:width="{b.w}px"
                            style:height="{b.h}px"
                            use:textLayer={{ svg: b.svg ?? '', sr: b.sr ?? '', on: ui.readMode && !(ui.annotate && app.tool === 'draw') }}
                        >{@html b.svg}</div>
                        {#each b.links as l}
                            {#if l.dest.startsWith('lit-page:')}
                                <a
                                    class="proselink"
                                    aria-label={l.label || undefined}
                                    data-wiki={l.dest.slice(9)}
                                    href={pageUrl(linkPage(l.dest.slice(9)))}
                                    title={l.label || l.dest.slice(9)}
                                    style:left="{l.x}px"
                                    style:top="{l.y}px"
                                    style:width="{l.w}px"
                                    style:height="{l.h}px"
                                    onpointerdown={(e) => {
                                        e.stopPropagation();
                                        bookTouch(e);
                                    }}
                                    onclick={(e) => {
                                        if (!plainClick(e)) return;
                                        e.preventDefault();
                                        if (performance.now() - gest.pinchStamp < 500) return;
                                        followDest(l.dest);
                                    }}
                                ></a>
                            {:else}
                                <a
                                    class="proselink"
                                    aria-label={l.label || undefined}
                                    href={safeHref(l.dest)}
                                    target="_blank"
                                    rel="noopener noreferrer"
                                    title={l.label || l.dest}
                                    style:left="{l.x}px"
                                    style:top="{l.y}px"
                                    style:width="{l.w}px"
                                    style:height="{l.h}px"
                                    onpointerdown={(e) => {
                                        e.stopPropagation();
                                        bookTouch(e);
                                    }}
                                ></a>
                            {/if}
                        {/each}
                    {/if}
                </div>
            {/each}
            {#if desk.pageId && deskmode.legacyRail}
                <!-- Show-code chip: one face, and the reader's own
                     choice whether its code cards show. Off is the page
                     as a reader gets it; nothing moves either way. -->
                <!-- r[impl app.face.one] -->
                <button
                    class="pageface"
                    style:left="{acl.eyePos[0] + EYE_W / 2 - 20}px"
                    style:top="{acl.eyePos[1] - 44}px"
                    title={vp.showCode
                        ? 'code shown. Hide it to see the page as a reader does; nothing moves'
                        : 'code hidden: the page as a reader sees it. Show code to edit the source'}
                    aria-pressed={vp.showCode}
                    onpointerdown={(e) => e.stopPropagation()}
                    onclick={(e) => {
                        e.stopPropagation();
                        toggleShowCode();
                    }}>{vp.showCode ? 'code ☑' : 'code ☐'}</button
                >
                {#if vp.showCode}
                    <!-- Paper chip: the sheet's format, as doc content —
                         opens the size picker (🎨/page-sizes/picker). -->
                    <button
                        class="pageface paperchip"
                        style:left="{acl.eyePos[0] + EYE_W / 2 - 20}px"
                        style:top="{acl.eyePos[1] - 74}px"
                        title="paper format — click for the size picker"
                        onpointerdown={(e) => e.stopPropagation()}
                        onclick={(e) => {
                            e.stopPropagation();
                            const r = e.currentTarget.getBoundingClientRect();
                            openPaperPick(r.left, r.bottom + 8);
                        }}>{vp.paperCard?.text.trim() || 'portrait'}</button
                    >
                {/if}
            {/if}
            {#if desk.pageId && deskmode.legacyRail && !libraryKeyOf(desk.pageId)}
                <!-- The page's eye: open = public (libraries, snapshots),
                     incognito = private. Double-click flips it; drag
                     moves it. -->
                <button
                    class="pageeye"
                    class:priv={acl.eyePrivate}
                    class:dragging={acl.eyeDrag?.moved}
                    style:left="{acl.eyePos[0]}px"
                    style:top="{acl.eyePos[1]}px"
                    style:width="{EYE_W}px"
                    style:height="{EYE_H}px"
                    title={`${acl.audience?.line ?? 'Only this device holds this page.'} Double-click to send it or take it back.`}
                    aria-label={acl.eyePrivate ? 'page is not public' : 'page is public'}
                    aria-pressed={acl.eyePrivate}
                    onpointerdown={eyeDown}
                    onpointermove={eyeMove}
                    onpointerup={eyeUp}
                    onpointercancel={eyeUp}
                    ondblclick={(e) => {
                        e.stopPropagation();
                        openShareSheet();
                    }}
                >
                    {#if acl.eyePrivate}
                        <svg viewBox="0 0 48 32" aria-hidden="true">
                            <path d="M6 12h36M12 12l4-9h16l4 9" fill="none" stroke="currentColor" stroke-width="3" stroke-linejoin="round" />
                            <circle cx="15" cy="22" r="6" fill="none" stroke="currentColor" stroke-width="3" />
                            <circle cx="33" cy="22" r="6" fill="none" stroke="currentColor" stroke-width="3" />
                            <path d="M21 22h6" stroke="currentColor" stroke-width="3" />
                        </svg>
                    {:else}
                        <svg viewBox="0 0 48 32" aria-hidden="true">
                            <path d="M3 16C10 5 38 5 45 16C38 27 10 27 3 16Z" fill="none" stroke="currentColor" stroke-width="3" stroke-linejoin="round" />
                            <circle cx="24" cy="16" r="6.5" fill="currentColor" />
                        </svg>
                    {/if}
                </button>
                <button
                    class="pagehist"
                    class:armed={acl.historyArmed}
                    style:left="{acl.eyePos[0] + EYE_W / 2 - 16}px"
                    style:top="{acl.eyePos[1] + EYE_H + 6}px"
                    title={acl.historyArmed
                        ? "click again to delete this page's history"
                        : "delete this page's history — keeps what's on the page now; forgets deleted text, old edits and removed images/media"}
                    aria-label="delete page history"
                    onpointerdown={(e) => e.stopPropagation()}
                    onclick={(e) => {
                        e.stopPropagation();
                        void deleteHistory();
                    }}><UiIcon name="broom" /></button
                >
            {/if}
            {#if desk.pageId && deskmode.legacyRail && acl.capsVisible && !game.gameFullscreen}
                <!-- The grant box: this page's capabilities as dense
                     icons, one chip per grant — `publish` is the
                     eyeball's own grant, `sync` a live join link,
                     `deposit` a voicemail invite. It rides the `caps`
                     page layer: hide it with the same eyeball every
                     layer gets in the chrome panel. Hover a chip for
                     the full grant; edit-mode ✕ revokes (publish is
                     toggled by the eye itself). Anchored just left of
                     the eye — it rides along if the eye is dragged. -->
                <div
                    class="capsbox"
                    style:left="{acl.eyePos[0] - 10}px"
                    style:top="{acl.eyePos[1] + 6}px"
                >
                    <!-- Who-can, in words: the page's general access
                         spelled out, since "public" vs "open" is opaque.
                         Click opens the share sheet. -->
                    <button
                        class="pagewho"
                        class:live={acl.pageLive}
                        class:priv={acl.eyePrivate}
                        data-ring={acl.audience?.ring ?? 'me'}
                        disabled={!app.doc || !!libraryKeyOf(app.doc.id)}
                        title={app.doc && libraryKeyOf(app.doc.id)
                            ? 'who has this page (its owner sends it)'
                            : `${acl.audience?.line ?? 'Only this device holds this page.'} Click to send it or take it back.`}
                        onpointerdown={(e) => e.stopPropagation()}
                        onclick={(e) => {
                            e.stopPropagation();
                            openShareSheet();
                        }}><UiIcon name={RING_ICON[acl.audience?.ring ?? 'me']} /> {acl.audience?.short ?? 'On this device'}</button
                    ><button
                        class="capchip capzap"
                        title="capabilities lens — fly each needed capability's icon to the lines that use it; edit grants inside"
                        onpointerdown={(e) => e.stopPropagation()}
                        onclick={(e) => {
                            e.stopPropagation();
                            capsLensToggle();
                        }}>⚡</button
                    >{@render capGrants()}
                </div>
            {/if}
            {#if app.doc && deskmode.legacyRail && !game.gameFullscreen && app.doc.page.metaGet('notitle') !== '1'}
                <!-- The page title — document metadata rendered over the
                     sheet's top edge, Google Docs-style. Plane coords, so
                     it rides the same affine as cards; a flipped paper
                     anchors it to the far edge rotated back upright. The
                     slug stays the wire name — the caption under a title
                     keeps that distinction visible. -->
                <div
                    class="pagetitle"
                    class:flip={vp.paperFlip}
                    style:top="{vp.paperFlip ? vp.paperH + 20 : -64}px"
                    onpointerdown={(e) => e.stopPropagation()}
                >
                    {#if desk.titleDraft !== null}
                        <input
                            class="pti"
                            use:focusSel
                            bind:value={desk.titleDraft}
                            maxlength="140"
                            placeholder="untitled"
                            aria-label="page title"
                            onkeydown={(e) => {
                                if (e.key === 'Enter') titleDone();
                                else if (e.key === 'Escape') titleDone(false);
                                e.stopPropagation();
                            }}
                            onblur={() => titleDone()}
                        />
                    {:else}
                        <button
                            class="pt"
                            title={ui.editLocked || ui.guestbookEmbed
                                ? 'the page title'
                                : 'the page title — click to rename · the slug stays the link name'}
                            onclick={titleEdit}
                            disabled={ui.editLocked || ui.guestbookEmbed}
                        >{desk.pageTitleShow || pageLabel(desk.pageName)}</button>
                        {#if desk.pageTitleShow && desk.pageTitleShow !== pageLabel(desk.pageName)}
                            <div class="pslug">{pageLabel(desk.pageName)}</div>
                        {/if}
                    {/if}
                </div>
            {/if}
            {#if game.pageGame || app.doc?.page?.metaGet('spritelens')}{#await import('./SpriteLensOverlay.gen.svelte') then { default: SpriteLensOverlay }}<SpriteLensOverlay mode="plane" />{/await}{/if}
            <!-- r[impl app.save.fork-editors] Key the card layer by (pageId, cardId)
                 and isolate per-page mounts via {#key app.cardsDoc} so switching pages or
                 forking a template (which preserves card ids) can never reuse another page's
                 mounted CodeMirror view, drawing canvas, data table, or closures. -->
            {#if app.cardsDoc}
            {#key app.cardsDoc}
            {#each app.dispCards as card (`${app.cardsDoc}:${card.id}`)}
                {#snippet sourceEditor()}
                    <!-- cmCard selects the language and extensions at mount. Keep
                         the card and its toolbar when the editor changes kind. -->
                    {#key card.kind}
                        <div class="card-editor" class:formula={card.kind === "code"} class:emptyformula={card.kind === "code" && !card.text} use:cmCard={card.id}></div>
                    {/key}
                {/snippet}
                {@const flowW = ui.flowRank && card.kind === 'prose'
                    ? Math.max(flowProseWrap(ui.flowColPx), rt.proseBmp[card.id]?.w ?? 0)
                    : (ui.flowFaces.get(card.id)?.w ?? card.w)}
                {@const qiFlow = qiFlowOf(card.kind, cmds.cardQi)}
                {@const sface = structuredFace(card.kind, cmds.cardQi)}
                {@const rtree = renderTreeFor(card, cmds.cardQi, cmds.kindTrees)}
                {@const visiblePins = rt.cardPins.get(card.id)?.filter(p => !cmds.kindTrees[card.id]?.models?.includes(p.name))}
                {@const session = qiEvalSession(card.kind, cmds.cardQi)}
                {@const faceMode = qiFaceMode(card.kind, cmds.cardQi)}
                {@const projection = faceMode === "mount" ? mountFace(card, desk.pageId ?? "") : null}
                {@const qiNative = qiFlow === 'native' || qiFlow === 'table-window'}
                {@const qiSource = qiFlow === 'source' && (card.props?.flow === 'fold' || card.props?.flow === 'machinery' || (!card.props?.flow && ui.flowAppPage))}
                {@const flowScale = ui.flowRank ? (qiNative ? 1 : flowZoom(flowW, ui.flowColPx, card.kind)) : undefined}
                <div
                    class={faceMode === "skin" ? "card comic " + card.kind : "card"}
                    class:prose={card.kind === 'prose'}
                    class:sprite={card.kind === 'sprite'}
                    class:spritetop={card.kind === 'sprite' && crd.spriteTopId === card.id}
                    class:audio={card.kind === 'audio'}
                    class:video={card.kind === 'video'}
                    class:frame={card.kind === 'frame'}
                    class:image={card.kind === 'image'}
                    class:plate={sface?.layerMarker}
                    class:handwriting={card.kind === 'handwriting'}
                    class:flip={card.kind === 'flip'}
                    class:portal={projection?.scope === "isolated"}
                    class:container={projection?.lens === "cards"}
                    class:livecards={card.kind === 'livecards'}
                    class:vision={card.kind === 'vision'}
                    class:spawn={card.kind === 'spawn'}
                    class:device={card.kind === 'device'}
                    class:glasses={card.kind === 'glasses'}
                    class:slide={projection?.lens === "slide"}
                    class:prebuild={!!deck.present && deck.presentHidden.has(card.id)}
                    class:world={card.kind === 'world'}
                    class:gem={card.kind === 'gem'}
                    class:model={card.kind === 'model' || card.kind === 'cad'}
                    class:srcview={srcView(card)}
                    class:editchrome={cardEditing(card.id)}
                    class:zoomed={vp.cardZoom === card.id && !!vp.cardZoomBox}
                    class:mergeconflict={hist.mergeConflicts.includes(card.id)}
                    class:offsheet={!vp.infinite && cardOffSheet(card, pageCardH(card), vp.paperW, vp.paperH, vp.sheetStride, vp.docPaged, vp.pageCount)}
                    class:sel={crd.cardSel.includes(card.id)}
                    class:focused={crd.focusCardId === card.id || crd.focusedCardId === card.id || crd.editCardId === card.id}
                    class:scriptopen={cmds.scriptCard === card.id}
                    class:flowhide={!!ui.flowRank && !ui.flowRank.has(card.id)}
                    class:flowface={!!ui.flowRank && ui.flowFaces.has(card.id)}
                    style:order={ui.flowRank?.get(card.id)}
                    class:flownative={!!ui.flowRank && (FLOW_NATIVE.has(card.kind) || qiNative)}
                    class:flowsource={!!ui.flowRank && (FLOW_SOURCE.has(card.kind) || qiSource)}
                    class:flowfolded={!!ui.flowRank && (flowFold(card.kind, card.props, ui.flowAppPage) || qiSource) && !ui.flowOpen[card.id]}
                    style:zoom={flowScale}
                    style:--fz={flowScale}
                    style:left="{(vp.cardZoom === card.id && vp.cardZoomBox ? vp.cardZoomBox.x : card.x)}px"
                    style:top="{(vp.cardZoom === card.id && vp.cardZoomBox ? vp.cardZoomBox.y : card.y)}px"
                    style:width="{ui.flowRank && card.kind === 'prose' ? flowW : (vp.cardZoom === card.id && vp.cardZoomBox ? vp.cardZoomBox.w : (ui.flowRank && ui.flowFaces.get(card.id)?.w) || card.w)}px"
                    style:clip-path={vp.cardZoom === card.id ? undefined : vp.docPaged ? seamClip(card) : panelClip(card, rt.panels)}
                    style:transform={vp.cardZoom === card.id && vp.cardZoomBox ? vp.cardZoomXf : card.m ? `matrix(${card.m.join(',')},0,0)` : card.rot ? `rotate(${card.rot}deg)` : undefined}
                    style:min-height="{vp.cardZoom === card.id ? 0 : (card.kind === 'prose' || isComicKind(card.kind)) && !srcView(card) ? (rt.proseH[card.id] ?? 30) : 0}px"
                    style:height={vp.cardZoom === card.id && vp.cardZoomBox ? `${vp.cardZoomBox.h}px` : CARD_H_FIXED.has(card.kind) ? `${Math.max(48, card.h || estCardHeight(card.kind, card.text))}px` : undefined}
                    style:pointer-events={card.kind === 'frame' || card.kind === 'js' ? 'auto' : undefined}
                    class:agetint={!!ui.ages[card.id]}
                    style:--age-bg={ui.ages[card.id]?.bg}
                    data-card-id={card.id}
                    use:applyFilter={fx.tick >= 0 ? cardPrint(card) : null}
                    use:trackCardEl={card.id}
                >
                    {#if ui.flowRank && (flowFold(card.kind, card.props, ui.flowAppPage) || qiSource)}
                        <!-- r[impl app.phone.flow.fold] An app page's source
                             folds to one row in the column; a tap opens it
                             in place (a click: a swipe that starts here
                             scrolls instead). -->
                        {@const n = card.text.split('\n').filter((l) => l.trim()).length}
                        <button
                            class="flowfold"
                            aria-expanded={!!ui.flowOpen[card.id]}
                            onclick={() => (ui.flowOpen[card.id] = !ui.flowOpen[card.id])}
                        >{ui.flowOpen[card.id] ? '▾' : '▸'} {card.kind === 'code' ? 'code' : card.kind} · {n} {n === 1 ? 'line' : 'lines'}</button>
                    {/if}
                    {#if card.internal}
                        <!-- r[impl app.internal.badge] -->
                        <span class="internalbadge" title={INTERNAL_NOTE}>internal</span>
                    {/if}
                    {#if ui.ages[card.id]}
                        <span class="agechip" title={ui.ages[card.id].tip}>{ui.ages[card.id].label}</span>
                    {/if}
                    {#each ui.flowInk.on.get(card.id) ?? [] as b (b)}
                        <!-- r[impl app.phone.flow.ink] Ink that sat on
                             this card rides it into the column, placed
                             where it sat on the card's sheet rect. -->
                        {@const bx = inkCardBox(b, card)}
                        <canvas
                            class="cardink"
                            style:left="{bx.l}%"
                            style:top="{bx.t}%"
                            style:width="{bx.w}%"
                            style:height="{bx.h}%"
                            use:flowInkPaint={{ b: bx.blob }}
                        ></canvas>
                    {/each}
                    {#if cardEditing(card.id)}
                        <div
                            class="cardbar"
                            onpointerdown={(e) => cardDragStart(e, card.id)}
                            onpointermove={cardDragMove}
                            onpointerup={cardDragEnd}
                            onpointercancel={cardDragEnd}
                            role="toolbar"
                            aria-label="{card.kind} card"
                            tabindex="-1"
                        >
                            <span class="grip" aria-hidden="true">⠿</span>
                            <select
                                class="barbtn kindsel"
                                title="card type"
                                value={card.kind}
                                onpointerdown={(e) => e.stopPropagation()}
                                onchange={(e) => setKind(card, e.currentTarget.value)}
                            >
                                {#each MAIN_KINDS as k (k)}
                                    <option value={k}>{k}</option>
                                {/each}
                                {#each MORE_KINDS as g (g.label)}
                                    <optgroup label={g.label}>
                                        {#each g.kinds as k (k)}
                                            <option value={k}>{k}</option>
                                        {/each}
                                    </optgroup>
                                {/each}
                                {#if !CELL_KINDS.includes(card.kind)}
                                    <option value={card.kind}>{card.kind}</option>
                                {/if}
                            </select>
                            <!-- HC2: the card's own script, #[on] handlers that
                                 answer its messages before the page's -->
                            <button
                                class="barbtn scriptbtn"
                                class:pinned={!!card.script?.trim()}
                                title="this card's own script: #[on] handlers that answer its messages first"
                                aria-label="card script"
                                aria-expanded={cmds.scriptCard === card.id}
                                onpointerdown={(e) => e.stopPropagation()}
                                onclick={() => (cmds.scriptCard = cmds.scriptCard === card.id ? null : card.id)}
                            ><UiIcon name="settings" />{card.script?.trim() ? ' script' : ''}</button>
                            {#if cmds.scriptCard === card.id}
                                <textarea
                                    class="scriptpop"
                                    aria-label="this card's script: #[on] handlers"
                                    spellcheck="false"
                                    placeholder={'#[on]\nfn click(me: page::Card) {\n    page::write(me.id, "clicked");\n}'}
                                    value={card.script ?? ''}
                                    onpointerdown={(e) => e.stopPropagation()}
                                    onkeydown={(e) => e.stopPropagation()}
                                    onchange={(e) => pageMsgs.setCardScript(card.id, e.currentTarget.value)}
                                ></textarea>
                            {/if}
                            {#if card.kind === 'code'}
                                <!-- braces ↔ Python-style view: yours alone; the page stores braces -->
                                <button
                                    class="barbtn"
                                    title={ui.codeStyle === 'indent'
                                        ? 'showing Python-style indentation — click for braces (only your view changes)'
                                        : 'showing braces — click for Python-style indentation (only your view changes)'}
                                    onclick={() => toggleCodeStyle()}
                                >{ui.codeStyle === 'indent' ? 'def :' : '{ }'}</button>
                                <!-- Words ↔ Glyphs display toggle: yours alone; source text & def_hash never change -->
                                <button
                                    class="barbtn glyph-toggle"
                                    data-testid="glyph-view-toggle"
                                    aria-pressed={ui.glyphView === 'glyphs'}
                                    title={ui.glyphView === 'glyphs'
                                        ? 'showing Glyphs — click for Words (display only, source stays words)'
                                        : 'showing Words — click for Glyphs (display only, source stays words)'}
                                    onclick={() => toggleGlyphView()}
                                >{ui.glyphView === 'glyphs' ? 'Glyphs' : 'Words'}</button>
                            {/if}
                            {#if card.kind === 'code' || session?.includes}
                                <!-- `use`/`#include` pin affordance — 📎 toggles live
                                     ↔ pinned without caret-hunting for
                                     `SPC i p` -->
                                {@const uses = session?.includes ? cppUseNames(card.text) : useNames(card.text)}
                                {#if uses.length}
                                    {@const pinnedN = uses.filter((u) => useTarget(u.name).kind === 'pin').length}
                                    <button
                                        class="barbtn"
                                        class:pinned={pinnedN === uses.length}
                                        title={pinnedN === uses.length
                                            ? `${uses.length} dep${uses.length === 1 ? '' : 's'} pinned — click to track latest`
                                            : pinnedN
                                              ? `${pinnedN}/${uses.length} deps pinned — click to pin the rest`
                                              : `pin ${uses.length} dep${uses.length === 1 ? '' : 's'} to current content`}
                                        onclick={() => void pinCardUses(card)}
                                    ><UiIcon name="clip" /></button>
                                {/if}
                            {/if}
                            {#if card.kind === 'image'}
                                <button
                                    class="barbtn"
                                    title="push down into a canvas layer — the pixels join the page, under the ink"
                                    onclick={() => pushToLayer(card)}
                                >⤓</button>
                            {/if}
                            {#if sface?.layerMarker}
                                <button
                                    class="barbtn"
                                    title="pull back up to an image card"
                                    onclick={() => pullFromLayer(card)}
                                >⤒</button>
                            {/if}
                            {#if projection?.scope === "isolated" && projection.target.page}
                                <button
                                    class="barbtn"
                                    title="open '{projection.target.page}'"
                                    onclick={() => void openPageNamed(projection.target.page)}
                                >{@render expandIco()}</button>
                                <button class="barbtn" onclick={() => void m.snapshotPortal(card)}>Snapshot portal</button>
                            {/if}
                            <button
                                class="barbtn"
                                title={vp.cardZoom === card.id
                                    ? 'back to the page — esc also backs out'
                                    : 'fullscreen this card — esc backs out'}
                                onclick={() => toggleCardZoom(card.id)}
                            >{@render expandIco()}</button>
                            <button
                                class="barbtn"
                                title={projection?.lens === "cards"
                                    ? 'new card inside this flow'
                                    : 'new card just below this one'}
                                onclick={() => newCardBelow(card)}
                            >+</button>
                            {#if !ui.guestbookEmbed}
                                <button class="barbtn" title="delete this card" onclick={() => removeCard(card.id)}>✕</button>
                            {/if}
                            {#if ui.vimKeys && card.id === crd.focusedCardId && crd.cardModes[card.id] && crd.cardModes[card.id] !== 'insert'}
                                <!-- in the bar it flows past ✕ instead
                                     of floating over it -->
                                <div class="modechip inline">{crd.cardModes[card.id]}</div>
                            {/if}
                        </div>
                    {/if}
                    {#if card.kind === 'sprite' || card.kind === 'audio' || card.kind === 'video'}
                        {#await import('./AppMediaCards.svelte')}{@render lazyHold(card)}{:then { default: AppMediaCards }}
                            <AppMediaCards {card} />
                        {/await}
                    {:else if card.kind === 'frame' || card.kind === 'image' || projection || card.kind === 'data'}
                        {#await import('./AppDataImageCards.svelte')}{@render lazyHold(card)}{:then { default: AppDataImageCards }}
                            <AppDataImageCards {card} {projection} {m} {lazyHold} {sourceEditor} />
                        {/await}
                    {:else if card.kind === 'chat'}
                        <!-- Ephemeral chat — lines live in `chatLogs`
                             (library traffic, never the doc): synced to
                             subscribers, forgotten on close. -->
                        {#await import('./ChatCard.svelte')}{@render lazyHold(card)}{:then { default: ChatCard }}
                            <ChatCard
                                lines={soc.chatKey ? (chatLogs[soc.chatKey] ?? []) : []}
                                me={net.session?.person ?? ''}
                                nameOf={chatNameOf}
                                onSend={soc.chatKey && net.libraryConnected ? chatSendHere : undefined}
                                hint={soc.chatKey ? 'connect to the host to chat' : 'chat lives on pages that sync'}
                            />
                        {/await}
                    {:else if card.kind === 'spawn' || card.kind === 'game'}
                        {#await import('./AppDataImageCards.svelte')}{@render lazyHold(card)}{:then { default: AppDataImageCards }}
                            <AppDataImageCards {card} {projection} {m} {lazyHold} {sourceEditor} />
                        {/await}
                    {:else if isSimtapeCard(card) && !srcView(card)}
                        {#await import('./AppMediaCards.svelte')}{@render lazyHold(card)}{:then { default: AppMediaCards }}
                            <AppMediaCards {card} />
                        {/await}
                    {:else if faceMode === "skin"}
                        <!-- Comic lettering: the balloon is a shape, but
                             its words are the same editable typeset bake.
                             Editing keeps the balloon and puts the prose
                             editor, in the balloon's comic skin, inside it. -->
                        {#await import('./ComicCard.svelte')}{@render lazyHold(card)}{:then { default: ComicCard }}
                            {#if srcView(card)}
                                <ComicCard card={card} bmp={rt.proseBmp[card.id]} error={rt.proseErr[card.id]} readMode={ui.readMode}>
                                    {@render sourceEditor()}
                                </ComicCard>
                            {:else}
                                <ComicCard card={card} bmp={rt.proseBmp[card.id]} error={rt.proseErr[card.id]} readMode={ui.readMode} />
                            {/if}
                        {/await}
                    {:else if card.kind === 'prose' && !srcView(card) && hasInline(card.text)}
                        <LinkedProse text={card.text} trail={rootPath()} cardId={card.id} />
                    {:else if card.kind === 'prose' && !srcView(card)}
                        <!-- The typeset bake, in the overlay so it scales
                             with the view — SVG markup rides the affine
                             at every zoom with no rebake. The focused
                             card falls through to the editor; every
                             other prose card keeps its bake. -->
                        {#if rt.proseBmp[card.id] && !rt.proseErr[card.id]}
                            <!-- The bake is markup — the sronly twin is
                                 what a screen reader (or find-in-page)
                                 actually gets. -->
                            {@render srText(rt.proseBmp[card.id].sr)}
                            {#if rt.proseBmp[card.id].svg}
                                <div
                                    class="proseimg"
                                    aria-hidden="true"
                                    style:width="{rt.proseBmp[card.id].w}px"
                                    style:height="{rt.proseBmp[card.id].h}px"
                                    use:textLayer={{ svg: rt.proseBmp[card.id].svg ?? '', sr: rt.proseBmp[card.id].sr ?? '', on: ui.readMode && !(ui.annotate && app.tool === 'draw') }}
                                >{@html rt.proseBmp[card.id].svg}</div>
                            {:else}
                                <!-- Tape ditties bake to a canvas. -->
                                <canvas
                                    class="proseimg"
                                    aria-hidden="true"
                                    width={rt.proseBmp[card.id].px_w ?? 1}
                                    height={rt.proseBmp[card.id].px_h ?? 1}
                                    style:width="{rt.proseBmp[card.id].w}px"
                                    style:height="{rt.proseBmp[card.id].h}px"
                                    use:prosePaint={rt.proseBmp[card.id]}
                                ></canvas>
                            {/if}
                            <!-- Real anchors over the bake's #link()
                                 regions — `lit-page:` walks a page,
                                 URLs get the native link affordances. -->
                            {#each rt.proseBmp[card.id].links as l}
                                {#if l.dest.startsWith(SKETCH_SCHEME)}
                                    <!-- a sketch box: ink lands on its layer
                                         (startStroke), the corner resizes it -->
                                    {#if crd.sketchGrip?.card === card.id && crd.sketchGrip.name === l.dest.slice(SKETCH_SCHEME.length)}
                                        <div
                                            class="sketchghost"
                                            style:left="{l.x}px"
                                            style:top="{l.y}px"
                                            style:width="{l.w}px"
                                            style:height="{crd.sketchGrip.h}px"
                                        ></div>
                                    {/if}
                                    <div
                                        class="sketchgrip"
                                        title="drag to resize the sketch box"
                                        style:left="{l.x + l.w - 10}px"
                                        style:top="{l.y + l.h - 10}px"
                                        onpointerdowncapture={(e) => sketchGripDown(e, card, l)}
                                    ></div>
                                {:else if l.dest.startsWith(WBC_SCHEME)}
                                    <!-- a workbook cell embedded in the
                                         prose (```mcq / ```answer fence):
                                         its hole is this link rect, the
                                         cell's DOM fills it and measures
                                         back through wbMeasure -->
                                    {@const wf = wbFences(card.text)[Number(l.dest.slice(WBC_SCHEME.length))]}
                                    {#if wf}
                                        {@const wbody = card.text.slice(wf.bodyFrom, wf.bodyTo)}
                                        <div
                                            class="wbcell"
                                            style:left="{l.x}px"
                                            style:top="{l.y}px"
                                            style:width="{l.w}px"
                                            style:min-height="{l.h}px"
                                            use:wbMeasure={{ card, f: wf, boxH: l.h }}
                                        >
                                            {#if wf.lang === 'mcq' && parseMcq(wbody)}
                                                {@const m = parseMcq(wbody) as Mcq}
                                                <div class="wbq">{m.question}</div>
                                                {#each m.options as o (o.key)}
                                                    <button
                                                        class="wbopt"
                                                        class:wbsel={m.pick === o.key}
                                                        class:wbright={m.pick === o.key && m.answer.includes(o.key)}
                                                        class:wbwrong={m.pick === o.key && !m.answer.includes(o.key)}
                                                        onpointerdown={(e) => e.stopPropagation()}
                                                        onclick={() => wbCellWrite(card, wf, 'pick', o.key)}
                                                        ><span class="wbkey">{o.key}</span>{o.label}</button
                                                    >
                                                {/each}
                                                {#if m.pick}
                                                    <span class="wbgrade" class:wbright={m.answer.includes(m.pick)} class:wbwrong={!m.answer.includes(m.pick)}>
                                                        {m.answer.includes(m.pick) ? '✓ right' : '✗ — try again'}
                                                    </span>
                                                {/if}
                                            {:else if wf.lang === 'answer' && parseAnswer(wbody)}
                                                {@const a = parseAnswer(wbody) as WbAnswer}
                                                {@const g = graded(a)}
                                                {#if a.question}<div class="wbq">{a.question}</div>{/if}
                                                <textarea
                                                    class="wbresp"
                                                    value={a.response}
                                                    rows={Math.max(2, a.response.split('\n').length + 1)}
                                                    placeholder="your answer…"
                                                    spellcheck="false"
                                                    oninput={(e) => wbCellWrite(card, wf, 'response', e.currentTarget.value)}
                                                    onkeydown={(e) => {
                                                        if (e.key === 'Escape') e.currentTarget.blur();
                                                        e.stopPropagation();
                                                    }}
                                                    onpointerdown={(e) => e.stopPropagation()}
                                                ></textarea>
                                                {#if g !== 'empty'}
                                                    <span class="wbgrade" class:wbright={g === 'right'} class:wbwrong={g === 'wrong'}>
                                                        {g === 'right' ? '✓' : '✗ — that\'s not it'}
                                                    </span>
                                                {/if}
                                            {:else}
                                                <!-- unparsed fence: the
                                                     hole still holds, the
                                                     grammar shows raw -->
                                                <pre class="wbraw">{wbody}</pre>
                                            {/if}
                                        </div>
                                    {/if}
                                {:else if l.dest.startsWith(FIG_SCHEME)}
                                    <!-- a figure: the `let`'s picture mounts
                                         over the `lit-fig:` hole, live — pokes
                                         answer, re-runs repaint (figbox.ts) -->
                                    {@const figName = l.dest.slice(FIG_SCHEME.length)}
                                    {@const fp = rt.figPins.get(`${card.id}:${figName}`)}
                                    <!-- svelte-ignore a11y_no_noninteractive_element_interactions (keys bubble up from the ⤢ button and the pokes: ⌘⇧E opens the explorer) -->
                                    <div
                                        class="figpin"
                                        data-scene={figName}
                                        style:left="{l.x}px"
                                        style:top="{l.y}px"
                                        style:width="{l.w}px"
                                        style:height="{l.h}px"
                                        role="group"
                                        aria-label="figure {figName}"
                                        use:figMeasure={{ card, name: figName, boxW: l.w, boxH: l.h, pinW: fp?.w ?? 0, pinH: fp?.h ?? 0 }}
                                        onpointerdown={(e) => e.stopPropagation()}
                                        onkeydown={(e) => { if (fp) exploreKey(e, () => openFigExplorer(fp.name, fp.specs, e.currentTarget.querySelector('.dx-open'))); }}
                                    >
                                        {#if fp}
                                            {@render diagramOpenBtn(fp.name, (el) => openFigExplorer(fp.name, fp.specs, el))}
                                            {@render diagramSr(fp.name, fp.specs, null)}
                                            <canvas
                                                width={Math.ceil(l.w * 2)}
                                                height={Math.ceil(l.h * 2)}
                                                style:width="{l.w}px"
                                                style:height="{l.h}px"
                                                use:specsPaint={{ specs: fp.specs, view: fp.view ?? null, tick: rt.specAssetTick, size: [l.w, l.h] }}
                                                aria-hidden="true"
                                            ></canvas>
                                            <!-- poke regions live in spec units inside a box the
                                                 view's own size, scaled to the hole — the same
                                                 math a cardpin uses, one transform up top -->
                                            <div class="vizbody figbody" style:width="{fp.w}px" style:height="{fp.h}px" style:transform="scale({l.w / fp.w})">
                                                {#each fp.specs as s}
                                                    {#if s.kind === 'poke' && s.on}
                                                        <div
                                                            class="vizpoke"
                                                            role="button"
                                                            tabindex="0"
                                                            aria-label={s.on}
                                                            onkeydown={vizPokeKey}
                                                            style:left="{s.transform ? 0 : (s.x ?? 0) - fp.vx}px"
                                                            style:top="{s.transform ? 0 : (s.y ?? 0) - fp.vy}px"
                                                            style:width="{s.w}px"
                                                            style:height="{s.h}px"
                                                            style:transform={specTfCss(s, fp)}
                                                            title={s.on}
                                                            onpointerdown={(e) => vizPoke(e, fp, s)}
                                                        ></div>
                                                    {/if}
                                                {/each}
                                                {#each pinGpus(fp.specs) as text, gi (gi)}<div use:gpuView={{ text, onReads: gooseOnReads, onKernelError: gooseOnKernelError }}></div>{/each}
                                            </div>
                                            {#each pinTables(fp.specs) as t}{@render outTable(fp.name, t)}{/each}
                                        {:else}
                                            <div class="figmiss">no picture <code>{figName}</code></div>
                                        {/if}
                                    </div>
                                {:else if l.dest.startsWith('lit-card:')}
                                    <!-- a ref to a label on another card -->
                                    <a
                                        class="proselink"
                                        aria-label={l.label || undefined}
                                        href="#"
                                        title="go to the card"
                                        style:left="{l.x}px"
                                        style:top="{l.y}px"
                                        style:width="{l.w}px"
                                        style:height="{l.h}px"
                                        onpointerdown={(e) => e.stopPropagation()}
                                        onclick={(e) => {
                                            e.preventDefault();
                                            followDest(l.dest);
                                        }}
                                    ></a>
                                {:else if l.dest.startsWith('lit-page:')}
                                    <a
                                        class="proselink"
                                        aria-label={l.label || undefined}
                                        data-wiki={l.dest.slice(9)}
                                        href={pageUrl(linkPage(l.dest.slice(9)))}
                                        title={l.label || l.dest.slice(9)}
                                        style:left="{l.x}px"
                                        style:top="{l.y}px"
                                        style:width="{l.w}px"
                                        style:height="{l.h}px"
                                        onpointerdown={(e) => e.stopPropagation()}
                                        onclick={(e) => {
                                            if (!plainClick(e)) return;
                                            e.preventDefault();
                                            followDest(l.dest);
                                        }}
                                    ></a>
                                {:else}
                                    <a
                                        class="proselink"
                                        aria-label={l.label || undefined}
                                        href={safeHref(l.dest)}
                                        target="_blank"
                                        rel="noopener noreferrer"
                                        title={l.label || l.dest}
                                        style:left="{l.x}px"
                                        style:top="{l.y}px"
                                        style:width="{l.w}px"
                                        style:height="{l.h}px"
                                        onpointerdown={(e) => e.stopPropagation()}
                                    ></a>
                                {/if}
                            {/each}
                        {:else}
                            <div class="prosefail">
                                {#if rt.proseErr[card.id]}
                                    <!-- miette-style: what happened, help, ▸ details (src/diag.ts) -->
                                    <DiagLine raw={rt.proseErr[card.id]} />
                                {:else if card.text.trim()}
                                    <div class="prose-wait" role="status" aria-label="Typesetting"></div>
                                {/if}
                            </div>
                        {/if}
                    {:else if card.kind === 'tty'}
                        {#await import('./TtyCard.svelte') then { default: TtyCard }}
                            <TtyCard {card} />
                        {/await}
                    {:else if card.kind === 'device' && !srcView(card)}
                        <!-- A permissioned browser/local device object. The
                             card text names the port; grant and health
                             are local to this reader/device. -->
                        {#if card.text.trim().startsWith('paperbot')}
                            {#await import('./PaperbotDeviceCard.svelte') then { default: PaperbotDeviceCard }}
                                <PaperbotDeviceCard text={card.text} />
                            {/await}
                        {:else}
                            {#await import('./MidiDeviceCard.svelte') then { default: MidiDeviceCard }}
                                <MidiDeviceCard text={card.text} />
                            {/await}
                        {/if}
                    {:else if card.kind === 'js' && !srcView(card)}
                        <!-- A PsychoScript program in a card: `// name` on
                             line 1, sibling `js` cards import by name,
                             `lit` is the host surface. Draw mode shows its
                             `view()` prims; edit mode is the source. -->
                        {#await import('./JsCard.svelte') then { default: JsCard }}
                            <JsCard cardId={card.id} text={card.text} width={card.w} />
                        {/await}
                    {:else if rtree && (!srcView(card) || !rtree.srcview)}
                        <!-- An IRenderTree@1 face: an adapter impl's
                             build(card) or a page-declared `face:tree`
                             kind's cmds.kindTrees node — the one
                             RenderTree.svelte branch interprets both;
                             page trees forward dispatch to `#[on]`
                             messages. -->
                        {@const tree = renderTreeBuild(card, rtree)}
                        <RenderTree {tree} {card} face={rtree} />
                    {:else if sface && (!srcView(card) || !sface.srcview)}
                        <!-- A demoted kind's registered host face
                             (ICardFace@1 `structured`): the mount table
                             in app/structuredfaces.lina holds the lazy
                             component or the use: action — one dispatch
                             instead of a per-kind branch. -->
                        {#if sface.action}
                            {@const act = sface.action}
                            <div class={sface.cls ?? 'structuredface'} role={sface.role ?? null} use:act={card}></div>
                        {:else}
                            {#await sface.load() then { default: C }}
                                <C {...sface.props(card)} />
                            {/await}
                        {/if}
                    {:else if hasDefaultFace(card.kind) && !cardEditing(card.id)}
                        <!-- The default face (kind table, H9): a kind with
                             no face of its own shows its text, styled by
                             kind (`button`, `field`, a page-defined kind). -->
                        <!-- r[impl app.a11y.kind-face] a pressable face is a
                             named button: Enter/SPC send the pointer's click -->
                        <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
                        <div
                            class="kindface kind-{card.kind}"
                            class:kindpress={!!cmds.kindFaces[card.id] && kindPressable(card)}
                            data-kind={card.kind}
                            role={kindActive(card) ? 'button' : 'img'}
                            tabindex={kindActive(card) ? 0 : undefined}
                            aria-label={qiA11yLabel(card, cmds.cardQi) ?? kindLabel(card)}
                            onkeydown={(e) => kindKey(e, card)}
                            onpointerdown={(e) => kindPress(e, card)}
                        >
                            {#if cmds.kindFaces[card.id]}
                                <!-- a page-defined kind's face (H10): the page's own picture -->
                                <div class="kindsvg" aria-hidden="true">{@html cmds.kindFaces[card.id]}</div>
                                {#if qiA11yOf(card.kind, cmds.cardQi)?.mode === 'figure' && cmds.kindFaceSpecs[card.id]}
                                    <!-- r[impl page.kind.qi] ICardA11y@1 `figure`: the face's own prims are
                                         the semantic tree — keyboard walking and blow-up come free -->
                                    {@const qiname = (card.props?.name || card.text.split('\n')[0].trim().slice(0, 60) || card.kind)}
                                    {@render diagramOpenBtn(qiname, (el) => openFigExplorer(qiname, cmds.kindFaceSpecs[card.id], el))}
                                    {@render diagramSr(qiname, cmds.kindFaceSpecs[card.id], null)}
                                {/if}
                            {:else}
                                <span class="kindtext">{card.text}</span>
                            {/if}
                        </div>
                    {:else}
                        {@render sourceEditor()}
                    {/if}
                    {#if cmds.cardFaults[card.id]}
                        <!-- a handler on this card faulted (HC1 run model) -->
                        <div class="cardfault" title={cmds.cardFaults[card.id]}>⚠ {cmds.cardFaults[card.id]}</div>
                    {/if}
                    {#if session?.footer}
                        {#await session.footer() then { default: Footer }}
                            <Footer {card} />
                        {/await}
                    {/if}
                    {#if card.kind === 'bento'}
                        {@const bi = rt.bentoInfo.get(card.id)}
                        <div class="goosebar" class:gooseerr={!!bi?.errors}>
                            {#if !card.text.trim()}
                                bento · Shokado shader (<code>[[stage(.Fragment)]]</code> + pure fns for checked VM)
                            {:else if !bi}
                                bento · compiling via Shokado…
                            {:else if bi.errors}
                                ⚠ {bi.errors} error{bi.errors === 1 ? '' : 's'} — hover the underlines
                            {:else}
                                {#each bi.entries as e}
                                    <span class="goosek" title={`Shokado SPIR-V (${e.spirv_bytes}B) -> Naga WGSL (${e.wgsl.length}B)${e.glsl ? ` + GLSL ES 3.00 (${e.glsl.length}B)` : ''}`}
                                        >{e.stage}:{e.name}</span
                                    >
                                {/each}
                                {#if bi.functions.length}
                                    <span class="goosek" title={`Checked CPU VM functions: ${bi.functions.map((f) => `${f.name}(${f.params.map((p) => p.type).join(', ')}) -> ${f.ret}`).join('; ')}`}
                                        >VM: {bi.functions.map((f) => f.name).join(', ')}</span
                                    >
                                {/if}
                                {#if bi.warnings}<span class="goosew">{bi.warnings} warning{bi.warnings === 1 ? '' : 's'}</span>{/if}
                            {/if}
                        </div>
                    {/if}
                    {#if card.kind === 'code' && visiblePins?.length}
                        <!-- a document's livelits: the picture a `let` binds,
                             in the flow under its code, still answering to
                             its `Poke` regions -->
                        <div class="cardouts">
                            {#each visiblePins as p (p.name)}
                                <!-- svelte-ignore a11y_no_noninteractive_element_interactions (keys bubble up from the ⤢ button and the pokes: ⌘⇧E opens the explorer) -->
                                <div class="cardout cardpin" data-scene={p.name} role="group" aria-label="{p.name}, a picture" onkeydown={(e) => exploreKey(e, () => openVizExplorer(p, e.currentTarget.querySelector('.dx-open')))}>
                                    <div class="vizpinhead cardpinhead">
                                        <span class="vizpin-name">{p.name}</span>
                                        {#if !pinTables(p.specs).length}{@render diagramOpenBtn(p.name, (el) => openVizExplorer(p, el))}{/if}
                                        {#if (p.stepCount ?? 1) > 1}
                                            <div class="vizstep" role="group" aria-label="Value evolution for {p.name}">
                                                <button class="vizstep-btn" type="button" disabled={(p.stepIdx ?? 0) <= 0} aria-label="Previous snapshot" onclick={() => vizStepDelta(p.name, -1)}>◀</button>
                                                <span class="vizstep-pill" title={p.stepLabel || `Line ${p.stepLine ?? ''}`}>L{p.stepLine} · {(p.stepIdx ?? 0) + 1}/{p.stepCount}</span>
                                                <button class="vizstep-btn" type="button" disabled={(p.stepIdx ?? 0) >= (p.stepCount ?? 1) - 1} aria-label="Next snapshot" onclick={() => vizStepDelta(p.name, 1)}>▶</button>
                                            </div>
                                        {/if}
                                    </div>
                                    <!-- A document's frame arrives as rows (`kind: 'table'`), which
                                         the canvas painter has no case for: draw it as a table. -->
                                    {#each pinTables(p.specs) as t}{@render outTable(p.name, t)}{/each}
                                    {#if !pinTables(p.specs).length}
                                    <div class="vizbody" role="group" aria-label="{p.name}, a picture" style:width="{p.w}px" style:height="{p.h}px">
                                        <canvas
                                            width={Math.ceil(p.w * 2)}
                                            height={Math.ceil(p.h * 2)}
                                            style:width="{p.w}px"
                                            style:height="{p.h}px"
                                            use:specsPaint={{ specs: p.specs, view: p.view ?? null, tick: rt.specAssetTick }}
                                            use:canvasMirror={{ label: p.name, press: (e) => pressThrough(e, ui.phoneFlow, onPointerDown) }}
                                            aria-hidden="true"
                                        ></canvas>
                                        {@render diagramSr(p.name, p.specs, pinText(p))}
                                        {#each p.specs as s}
                                            {#if s.kind === 'poke' && s.on}
                                                <div
                                                    class="vizpoke"
                                                    role="button"
                                                    tabindex="0"
                                                    aria-label={s.on}
                                                    onkeydown={vizPokeKey}
                                                    style:left="{s.transform ? 0 : (s.x ?? 0) - p.vx}px"
                                                    style:top="{s.transform ? 0 : (s.y ?? 0) - p.vy}px"
                                                    style:width="{s.w}px"
                                                    style:height="{s.h}px"
                                                    style:transform={specTfCss(s, p)}
                                                    title={s.on}
                                                    onpointerdown={(e) => vizPoke(e, p, s)}
                                                ></div>
                                            {/if}
                                        {/each}
                                    </div>
                                    {/if}
                                    {#each pinGpus(p.specs) as text, gi (gi)}<div use:gpuView={{ text, onReads: gooseOnReads, onKernelError: gooseOnKernelError }}></div>{/each}
                                </div>
                            {/each}
                        </div>
                    {/if}
                    {#if card.kind === "code" && cmds.kindTrees[card.id]?.widget}
                        <RenderTree tree={cmds.kindTrees[card.id]} {card} face={{mode: "page"}} />
                    {/if}
                    {#if (card.kind === 'code' || session?.includes) && rt.cardOuts.get(card.id)?.length}
                        <div class="cardouts">
                            {#each rt.cardOuts.get(card.id) ?? [] as o (o.name)}
                                <!-- svelte-ignore a11y_no_static_element_interactions, a11y_mouse_events_have_key_events -->
                                <div
                                    class="cardout"
                                    data-scene={o.name}
                                    onmouseover={(e) => outOver(o.name, e)}
                                    onmouseleave={() => void depHoverScene(null)}
                                    ondblclick={() => jumpToShowDef(o.name)}
                                >
                                    {#if o.error}<div class="charterr">◧ {o.name}: {o.error}</div>{/if}
                                    {#if o.svg}<div class="outsvg" class:ownpaper={o.ownPaper} style:width="{o.w}px">{@html o.svg}</div>{/if}
                                    {#each o.imgs as im}<canvas class="outimg" use:blit={im.canvas} style:width="{im.w}px" aria-label={o.name}></canvas>{/each}
                                    {#each o.gpus as text, gi (gi)}<div use:gpuView={{ text, onReads: gooseOnReads, onKernelError: gooseOnKernelError }}></div>{/each}
                                    {#each o.tables as t}{@render outTable(o.name, t)}{/each}
                                </div>
                            {/each}
                        </div>
                    {/if}
                    {#if (card.kind === 'code' || session?.includes) && codeSketchMarks(card.text).length}
                        <!-- `/// sketch "name"` markers: the same ink
                             box as prose's #sketch, mounted as a DOM
                             slot under the code — codeSketch measures
                             it card-locally for allSketchBoxes -->
                        <div class="cardouts">
                            {#each codeSketchMarks(card.text) as s (s.name)}
                                <div
                                    class="codesketch"
                                    use:codeSketch={{ card, name: s.name }}
                                    style:height="{crd.sketchGrip?.card === card.id && crd.sketchGrip.name === s.name ? crd.sketchGrip.h : s.height}px"
                                >
                                    <div
                                        class="sketchgrip"
                                        title="drag to resize the sketch box"
                                        style:right="0"
                                        style:bottom="0"
                                        onpointerdowncapture={(e) => codeSketchGripDown(e, card, s)}
                                    ></div>
                                </div>
                            {/each}
                        </div>
                    {/if}
                    {#if card.kind === 'code' && !cardEditing(card.id) && game.gameIdle && hasModuleUse(card.text, 'game')}
                        <!-- A `use game` page's on-sheet way in: a green
                             ▶ on the carrying card's corner — the rail's
                             .bigplay can sit below the fold. Same click
                             as `g` / the rail button; gone while a game
                             runs (gameIdle). -->
                        <button
                            class="cardplay"
                            title="run this page as a game — `g` · esc stops"
                            onpointerdown={(e) => e.stopPropagation()}
                            onclick={(e) => {
                                e.stopPropagation();
                                void playClick(e.isTrusted);
                            }}
                        ><UiIcon name="play" /> run</button>
                    {/if}
                    {#if !cardEditing(card.id) && ui.vimKeys && card.id === crd.focusedCardId && crd.cardModes[card.id] && crd.cardModes[card.id] !== 'insert'}
                        <div class="modechip">{crd.cardModes[card.id]}</div>
                    {/if}
                    {#if card.kind === 'code' && card.text.includes('embed') && app.wasmReady && includeSites(card.text).some((s) => s.embed)}
                        {#await import('./EmbedCards.svelte') then { default: EmbedCards }}
                            <EmbedCards cardId={card.id} />
                        {/await}
                    {/if}
                    {#if cardEditing(card.id) && vp.cardZoom !== card.id}
                        <!-- The mouse affordance for resize: a corner
                             grip revealed on hover — grabbing it selects
                             the card and drags the frame's SE handle. -->
                        <div
                            class="cardgrip"
                            title="drag — resize"
                            role="button"
                            tabindex="-1"
                            onpointerdown={(e) => cardGripDown(e, card.id)}
                        ></div>
                    {/if}
                </div>
            {/each}
            {/key}
            {/if}
            <!-- Saved ink the column carries itself, the sibling of the
                 .cardink overlay on the cards above (r[impl
                 app.phone.flow.ink]): a doodle on the bare paper takes a
                 column slot at its sheet order, scaled to the column
                 like a drawn card; `inknote` counts the strokes no
                 element could carry (a fill, an empty stroke). -->
            {#each ui.flowInk.free as b, i (b)}
                {@const z = flowZoom(b.w, ui.flowColPx)}
                <canvas
                    class="inkblob"
                    style:order={ui.flowRank?.get(`ink:${i}`)}
                    style:zoom={z}
                    style:width="{b.w}px"
                    style:height="{b.h}px"
                    use:flowInkPaint={{ b, s: z * 2 }}
                ></canvas>
            {/each}
            {#if ui.flowInk.dropped}
                <div class="inknote" style:order={ui.flowRank?.get('inknote')}>
                    {ui.flowInk.dropped} ink {ui.flowInk.dropped === 1 ? 'stroke' : 'strokes'} stayed on the sheet
                </div>
            {/if}
            {#if vp.cardZoom && vp.cardZoomBox}
                <!-- the zoomed card's own chrome: a chip pinned to the
                     viewport's top-right inside the same counter-scaled
                     box, so it stays put while the card scrolls -->
                <div
                    class="zoomhud"
                    style:left="{vp.cardZoomBox.x}px"
                    style:top="{vp.cardZoomBox.y}px"
                    style:width="{vp.cardZoomBox.w}px"
                    style:transform={vp.cardZoomXf}
                >
                    <button
                        class="zoomx"
                        title="back to the page — esc"
                        onclick={() => (vp.cardZoom = null)}
                    >⤡</button>
                </div>
            {/if}
            {#if play.tapePops.length || av.camMode || ide.peek}
                {#await import('./AppCanvasOverlays.svelte') then { default: AppCanvasOverlays }}
                    <AppCanvasOverlays slot="plane" />
                {/await}
            {/if}
        </div>
        <!-- Ambient bots' shared overlay — `bot` cards' prims and bursts
             paint here in plane coords (botsPaint maps through the view
             affine each tick). Always pointer-transparent. -->
        <canvas class="botlay" bind:this={game.botOverlay}></canvas>
        {#if av.camMode || crd.spriteDrag || gest.paintDrag?.tool === 'gradient' || gest.colorDrop || gest.lasso || cardGeoUi.snapGuides.x.length || cardGeoUi.snapGuides.y.length || lyr.xfSel || cardGeoUi.xfTip || (crd.cardSel.length >= 2 && !ui.editLocked) || lyr.xfDrag?.page || lyr.moveDrag?.page || lyr.moveDrag?.bmp || lyr.selDrag || (lyr.strokeSel && !lyr.selDrag && app.tool === 'select') || vp.viewRot !== 0 || vp.viewMirror || play.dbgOn || play.replay || play.dbgTip || Object.keys(game.driverPortals).length > 0}
            {#await import('./AppCanvasOverlays.svelte') then { default: AppCanvasOverlays }}
                <AppCanvasOverlays slot="screen" />
            {/await}
        {/if}
{#if m.inboxMediumOpen()}
    {#await import('./InboxView.svelte') then { default: InboxView }}
        <InboxView
            items={m.inboxSurfaceItems()}
            onopen={(item) => m.inboxOpenItem(item)}
            onreadall={() => void markInboxAllRead().then(() => refreshInbox())}
            onclose={() => (ui.inboxClosed = desk.pageId)}
        />
    {/await}
{/if}
{#if m.inboxEntryVisible()}
    <div class="inboxstrip" role="region" aria-label="unread inbox materials">
        <button class="inboxtitle" onclick={() => m.inboxOpenPage()}>inbox · {inboxFeed.unread.length} new</button>
        {#each inboxFeed.unread.slice(0, 3) as item (item.id)}
            <button class="inboxmaterial" onclick={() => m.inboxOpenItem(item)} title={item.whatFor}>
                <b>{item.title}</b><span>{item.from}</span>
            </button>
        {/each}
        {#if inboxFeed.unread.length > 3}<button class="inboxmore" onclick={() => m.inboxOpenPage()}>+{inboxFeed.unread.length - 3}</button>{/if}
    </div>
{/if}
{#if !ui.guestbookEmbed && ui.phoneHub}
    {#await import('./PhoneHub.svelte') then { default: PhoneHub }}
        <PhoneHub surface={ui.phoneHub} />
    {/await}
{/if}
{#if !ui.guestbookEmbed}
<div class="phone-actions" class:actionrow={ui.mobile && ui.phoneFlow}>
    {#if !game.gameFullscreen && !deck.present && !desk.paperPick && !ui.cmdMenu && !deskmode.driveOpen && !deskmode.settingsOpen && !acl.sendOpen && !(deskmode.desk === 'studio' && deskmode.studioLayersOpen) && deskmode.desk !== 'ide' && !(ui.mobile && (deskmode.desk === 'lounge' || deskmode.desk === 'studio'))}
        <HeraldTrigger onopen={() => void openPageNamed('vannevar-presence')} />
    {/if}
    {#if deskmode.legacyRail && ui.mobile && !game.gameFullscreen && !acl.wizOpen && (!acl.me || acl.me.keycard) && !game.tour}
        <button class="famjoin joincap" onclick={() => (acl.wizOpen = true)}>{acl.me ? 'Save your keycard' : `Join ${APP_NAME}`}</button>
    {/if}
    {#if deskmode.legacyRail && ui.mobile && !game.gameFullscreen}
        <button
            class="quickcap"
            title="write now — quick-notes opens with the caret ready"
            aria-label="Write now"
            onclick={() => void quickCapture()}
        >✎<span> write</span></button>
    {/if}
    {#if deskmode.legacyRail && ui.mobile && game.pageGame && (game.gameIdle || (ui.phoneFlow && !game.gameCard)) && !game.gameFullscreen}
        <button
            class="mobplay"
            title="run this page as a game — fullscreen follows"
            aria-label="Play"
            onclick={(e) => (game.gameOn ? toggleGameFullscreen() : void mobilePlay(e.isTrusted))}
        ><UiIcon name="play" /><span> play</span></button>
    {/if}
    {#if ui.mobile && ui.phoneEditGuide && !game.gameFullscreen && !deck.present}
        {#await import('./PhoneReader.svelte') then { default: PhoneReader }}
            <PhoneReader />
        {/await}
    {/if}
</div>
{#if deskmode.driveOpen}{#await import('./DrivePicker.svelte') then { default: DrivePicker }}<DrivePicker />{/await}{/if}
{#if deskmode.settingsOpen}{#await import('./SettingsSheet.svelte') then { default: SettingsSheet }}<SettingsSheet />{/await}{/if}
{#if dxExplorer.open}{#await import('./app/DiagramExplorer.svelte') then { default: DiagramExplorer }}<DiagramExplorer />{/await}{/if}
{#if deskmode.keycardsOpen}{#await import('./KeycardBench.svelte') then { default: KeycardBench }}<KeycardBench />{/await}{/if}
<OutboxPill />
{#if deskmode.legacyRail && !ui.readMode && !ui.mobile && !game.gameFullscreen && !deck.present && !(ui.chromeOn && ui.topChrome) && !(ui.lens === 'draw' && ui.topChrome)}
    <QuickdialTrigger />
{/if}
<!-- r[impl app.load.chunks.comms-async] These three draw nothing until their
     state is set, so the gate lives here and the component loads with it. -->
{#if soc.arrivals.length}{#await import('./ArrivalsPill.svelte') then { default: ArrivalsPill }}<ArrivalsPill />{/await}{/if}
{#if ui.flightOn}{#await import('./FlightPill.gen.svelte') then { default: FlightPill }}<FlightPill />{/await}{/if}
{#if ui.addonBarOn}{#await import('./AddonBar.gen.svelte') then { default: AddonBar }}<AddonBar />{/await}{/if}
<Plan9Trigger from="bar" />
{#if upstream.pillShown() || upstream.open}{#await import('./UpstreamPullModal.svelte') then { default: UpstreamPullModal }}<UpstreamPullModal />{/await}{/if}
{#if acl.joinAsk}
    {#await import('./JoinSheet.svelte') then { default: JoinSheet }}
        <JoinSheet name={acl.joinAsk.name} role={acl.joinAsk.role} byLabel={acl.joinAsk.byLabel} onJoin={joinAccept} onDecline={joinDecline} />
    {/await}
{/if}
{#if files.deviceOpen}{#await import('./DevicePanel.svelte') then { default: DevicePanel }}<DevicePanel />{/await}{/if}
{#if audit.open}{#await import('./AccessAuditPanel.svelte') then { default: AccessAuditPanel }}<AccessAuditPanel />{/await}{/if}
{/if}
{#if ui.shortsPage && ui.shortsClosed !== desk.pageId}
    {#await Promise.all([import('./ShortsFeed.svelte'), import('./shorts')]) then [{ default: ShortsFeed }, sh]}
        <ShortsFeed
            items={sh.interleaveAds(sh.feedItems(app.cards), ui.shortsSponsored)}
            title={desk.pageName}
            urlOf={(it) => dataUrl(it.mime, it.data, 'video')}
            onclose={() => (ui.shortsClosed = desk.pageId)}
        />
    {/await}
{:else if ui.shortsPage}
    <button class="watchchip" title="watch this page as a feed of its videos" onclick={() => (ui.shortsClosed = null)}><UiIcon name="play" /> watch</button>
{/if}
{#if deck.present || presenterOn}{#await import('./AppSessionOverlays.svelte') then { default: AppSessionOverlays }}<AppSessionOverlays slot="top" {m} />{/await}{/if}
        <!-- A word from our sponsors: `game::sponsor()` breaks land on
             net.sponsorBreak; the market picked the creative, the
             viewer's adsprefs decide whether it stands at all. -->
        {#if net.sponsorBreak}
            {#await import('./SponsorBreak.svelte') then { default: SponsorBreak }}
                <SponsorBreak />
            {/await}
        {/if}
        <!-- The age view's scale: warm is now, cool is a year back (log time). -->
        {#if ui.lens === 'age'}
            <div class="agelegend" role="img" aria-label="age scale: warm is recent, cool is old">
                <div class="agebar" style:background={ageGradient(ui.theme)}></div>
                <div class="ageticks">
                    {#each AGE_TICKS as t (t.label)}
                        <span style:left="{ageT(t.ms) * 100}%">{t.label}</span>
                    {/each}
                </div>
            </div>
        {/if}
        {#if net.netDown}<div class="netdown" title="offline — edits stay on this device and send when the link returns"></div>{/if}
        {#if proof.status !== 'none' && proof.pageId === app.doc?.id}
            <div
                class="proofbadge"
                class:ok={proof.status === 'verified'}
                class:bad={proof.status === 'failed'}
                class:busy={proof.status === 'checking'}
                role="status"
                title={proof.claims.map((c) => `${c.claim}: ${c.detail}`).join('\n')}
            >{proof.status === 'verified' ? '✓' : proof.status === 'failed' ? '✗' : '…'} {proof.summary}</div>
        {/if}
        <!-- r[impl app.phone.status-chip] In the phone column the chip is one
             line in the chrome strip beside the sheet toggle (status.css);
             a tap focuses it and shows the whole text. -->
        <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
        {#if app.status || nav.armed}<div class="status" class:flowchip={ui.phoneFlow} class:presenting={!!deck.present} tabindex={ui.phoneFlow ? 0 : undefined} title={ide.compileErrorFull ?? (knownFailure(app.status) ? `${knownFailure(app.status)?.code}: ${app.status}` : undefined)}>{knownFailure(app.status)?.message ?? (app.status || 'waiting on a link')}{#if nav.armed} <span class="armedlink" title="a link is still waiting for the host to answer">⇢ {nav.armed.h.name}</span>{/if}{#if net.joinLine && (net.joinInfo?.stage !== "lead" || nav.armed || net.libraryVisiting || desk.bootDeepLink)} — <span role="status">{net.joinLine}</span><span class="joinpulse" aria-hidden="true"></span>{/if}{#if net.libraryVisiting && (app.status.startsWith("can't create") || app.status.endsWith('no published pages yet'))} <button class="tabgrab" title="leave this site and open My pages" onclick={() => location.assign(ownDeskHref())}>My pages</button>{/if}{#if app.status} {@render noticeCopy((knownFailure(app.status)?.message ?? app.status) + (net.joinLine ? ` — ${net.joinLine}` : ''), 'status', 'copy this message')}{/if}</div>{/if}
        {#if av.remoteHeld && av.remoteHeld.id === app.doc?.id}
            <!-- Remote media consent: this page (from elsewhere) names
                 URLs on other sites; nothing was fetched yet. -->
            <div class="remotechip" role="status">
                <UiIcon name="globe" /> this page loads media from {av.remoteHeld.hosts.slice(0, 3).join(', ')}{av.remoteHeld.hosts.length > 3 ? ` +${av.remoteHeld.hosts.length - 3}` : ''} — loading tells those sites you're viewing
                <button onclick={() => allowRemoteMedia()}>load</button>
                <button title="keep it blocked" onclick={() => (av.remoteHeld = null)}>✕</button>
            </div>
        {/if}
        {#if app.error}
            <!-- Boot-level failure (today: only the renderer-start catch
                 sets this). Doc state is persisted — a reload replays it. -->
            <div class="status error booterr">
                <DiagLine raw={app.error} />
                <button class="bootreload" onclick={() => location.reload()}>reload</button>
            </div>
        {/if}
        <!-- Feedback chip — a note-for-the-dev scratch pad. Posts to
             /__feedback when a dev server answers; stashes to
             localStorage otherwise. -->
        {#if (!deskmode.legacyRail || !ui.chromeOn) && !ui.mobile && !ui.readMode && !(deskmode.legacyRail && ui.lens === 'draw' && ui.topChrome) && !deck.present && !ui.guestbookEmbed}
            <!-- When the legacy rail is off or hidden, feedback and help stay
                 reachable as corner chips. Hidden on phone, while reading, and
                 while presenting. -->
            <button
                class="fbchip"
                class:saved={soc.fbFlash}
                title="leave a note for the dev loop"
                onclick={() => fbToggle('note')}
            >{#if soc.fbFlash}✓ saved{:else}{@render fbIco()} feedback{/if}</button>
            <button
                class="fbchip helpbtn helpchip"
                title="what's this? — hover or click anything for help"
                onclick={() => (soc.helpMode ? helpOff() : (soc.helpMode = true))}
            >?</button>
        {/if}
        {#if soc.helpMode}
            <!-- What's-this mode: a live card reads the hovered control's
                 title; a click answers instead of acting. -->
            {#if soc.helpCard}
                <div class="helpcard" style:left="{soc.helpCard.x}px" style:top="{soc.helpCard.y}px">{soc.helpCard.text}</div>
            {:else}
                <div class="helphint">what's this? — hover or click anything · esc exits</div>
            {/if}
        {/if}
        {#if crd.vmPrompt}
            <!-- An unseen `// vm` greeting on this page — the owner's
                 answering machine. Click is the media gesture: scrolls
                 to the card and plays it with sound. -->
            <button class="vmchip" onclick={() => void import('./app/videocards').then((mod) => mod.vmOpen())}>
                ▶ voicemail{crd.vmPrompt.caption ? ` — ${crd.vmPrompt.caption}` : ''}
            </button>
        {/if}
        {#if deskmode.legacyRail && !ui.chromeOn && !ui.readMode && !game.gameFullscreen}
            <!-- The rail's way back: a thin tab on the canvas edge. -->
            <button
                class="tb chromeedge"
                title="show the tools panel"
                onclick={() => toggleChrome(true)}
            ><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M10.2 3 L5.8 8 L10.2 13"/></svg></button>
        {/if}
        {#if !game.gameFullscreen && !ui.readMode}
            <!-- The doors — the mouse/touch way in where keys used to be
                 the only path: ☰ is the same palette Space opens, the
                 bars the Connect sheet. Bottom-right, where the commons
                 door already lived. -->
            <div class="doors">
                {#if rt.spendCentsPerSec > 0}
                    <div
                        class="spendpill"
                        data-testid="spend-ticker"
                        title={spendPillTitle(rt.spendCentsPerSec, rt.spendBreakdown)}
                    ><span class="spenddot" aria-hidden="true"></span><span>{spendPillLabel(rt.spendCentsPerSec)}</span></div>
                {/if}
                {#if !acl.wizOpen && (!acl.me || acl.me.keycard) && !game.tour && net.libraryConnected}
                    <!-- The join door: become a person, save the card, take the
                         tour. A device that became a person on its first share
                         sees "save your keycard" until it's saved. Hidden while a
                         tour runs — the red `.tourend` pill shares this corner
                         and would peek out from behind. -->
                    <button class="famjoin" onclick={() => (acl.wizOpen = true)}>{acl.me ? 'Save your keycard' : `Join ${APP_NAME}`}</button>
                {/if}
                {#if deskmode.legacyRail && !ui.chromeOn && !(ui.lens === 'draw' && ui.topChrome)}
                    <!-- With the rail hidden these are the only way in —
                         with it up, they live in the chrome's tray. -->
                    <button
                        class="door profbtn"
                        class:active={net.profilesOpen}
                        title="switch profile — {m.currentProfileLabel}"
                        aria-label="Switch profile ({m.currentProfileLabel})"
                        data-testid="profile-button"
                        onclick={() => (net.profilesOpen = !net.profilesOpen)}
                    ><i class="profdot" style:background={m.currentProfileDot}></i><span>{m.currentProfileLabel}</span>▾</button>
                    <button
                        class="door"
                        title="connect — beam, text, send a copy, call, dock your other screen"
                        onclick={() => connectToggle()}
                    >{@render signalBars()} connect</button>
                    {#if soc.social && acl.me}
                        <button
                            class="door socialkey"
                            title="friends, party and chats"
                            onclick={() => (soc.socialOpen = soc.socialOpen ? null : {})}
                        ><UiIcon name="friends" />{#if soc.social.party}<i class="partylive"></i>{/if}{#if soc.socialBadge}<em>{soc.socialBadge}</em>{/if}</button>
                        <button class="door socialkey" title="communities" onclick={() => (soc.communityOpen = soc.communityOpen ? null : {})}
                            ><UiIcon name="community" />{#if soc.inVoice}<i class="partylive"></i>{/if}{#if soc.communityBadge}<em>{soc.communityBadge}</em>{/if}</button
                        >
                    {/if}
                    <button
                        class="door"
                        title="the menu — every command lives here · or press Space"
                        onclick={() => (ui.cmdMenu ? (ui.cmdMenu = null) : openCmdMenu(null))}
                    ><UiIcon name="menu" /></button>
                {/if}
            </div>
        {/if}
        <GlyphPicker />
        {#if soc.social}
            <Toasts
                toasts={soc.socialToasts}
                label={(p) => soc.social?.label(p) ?? p.slice(0, 8)}
                onAct={(id, i) => soc.social?.act(id, i) ?? Promise.resolve(null)}
                onDismiss={(id) => soc.social?.dismiss(id)}
                onOpen={(t) => {
                    soc.social?.dismiss(t.id);
                    if (t.kind === 'msg') {
                        const run = t.actions[0]?.run;
                        if (run) void run();
                    } else if (t.person) soc.socialOpen = { person: t.person };
                }}
            />
        {/if}
        {#if m.snapshotCapture}
            {#await import('./components/PortalSnapshotModal.svelte') then { default: PortalSnapshotModal }}
                <PortalSnapshotModal
                    capture={m.snapshotCapture.capture}
                    destinations={m.snapshotDestinations}
                    releasedBy={soc.social?.me ? soc.social.nameOf(soc.social.me) : undefined}
                    onSend={(d, t, a) => m.sendPortalSnapshot(d, t, a)}
                    onClose={(message) => {
                        m.snapshotCapture = null;
                        if (message) app.status = message;
                    }}
                />
            {/await}
        {/if}
        {#if operatorDialRoute}
            {#await import('./OperatorDialer.svelte') then { default: OperatorDialer }}
                <OperatorDialer
                    initialNumber={operatorDialRoute.number}
                    ownerPreview={operatorDialRoute.ownerPreview}
                    modeOverride={operatorDialRoute.modeOverride}
                    onclose={closeOperatorDialer}
                />
            {/await}
        {/if}
        {#if app.status === 'loading…' || (desk.bootDeepLink && !desk.handleDir) || net.libraryArriving}
            <!-- Boot veil: wasm/GPU/doc aren't up, so the sheet would
                 paint as a bare starter square or a half-seeded page.
                 Cover the plane (not the chrome) until mount finishes.
                 bootDl tracks the module downloads streaming through
                 wasmInput — aggregate stream bytes across all of them. -->
            <div class="bootveil">
                {#if net.libraryArriving && crd.snapPaint}
                    <!-- The arriving page's own snapshot fills the wait —
                         contained so the whole sheet reads, where the
                         home thumb fills. It lives only under the veil;
                         the in-canvas copy takes over on lift. -->
                    <img class="bootthumb bootsnap" src={crd.snapPaint.url} alt="" />
                    <div class="bootscrim"></div>
                {:else if homeThumbGate && net.homeThumbOk}
                    <!-- The front door's own picture fills the wait —
                         the scrim keeps the status legible over it. -->
                    <img
                        class="bootthumb"
                        src={net.libraryHomeThumb || '/home-thumb.webp'}
                        alt=""
                        onerror={() => (net.homeThumbOk = false)}
                    />
                    <div class="bootscrim"></div>
                {/if}
                <div class="boottitle">
                    {desk.bootDeepLink ? `Opening “${desk.bootDeepLink.name}”…` : app.status === 'loading…' ? 'Loading…' : 'Finding the library…'}
                </div>
                <div class="bootbar" class:unknown={!bootDl.total}>
                    <div
                        style:width="{bootDl.total
                            ? Math.min(100, (bootDl.loaded / bootDl.total) * 100)
                            : 30}%"
                    ></div>
                </div>
                <!-- What's in, what's still coming: each boot download by
                     name, then the library link and the page itself —
                     a slow leg names itself instead of hiding in a
                     byte total. -->
                <ul class="bootitems">
                    {#each Object.entries(bootItems) as [label, it] (label)}
                        {@const done = !it.pending && it.loaded > 0}
                        <li class:done>
                            <span class="bootmark">{done ? '✓' : '…'}</span>{label}
                            <span class="bootsize">{fmtSize(it.loaded)}{!done && it.total ? ` / ${fmtSize(it.total)}` : ''}{!done && it.rate ? ` · ${fmtSize(it.rate)}/s` : ''}</span>
                        </li>
                    {/each}
                    {#if net.libraryArriving}
                        <li class:done={net.libraryConnected}>
                            <span class="bootmark">{net.libraryConnected ? '✓' : '…'}</span>library link
                        </li>
                    {/if}
                    {#if net.libraryArriving || desk.bootDeepLink}
                        <li>
                            <span class="bootmark">…</span>{nav.armed?.h.name ?? desk.bootDeepLink?.name ?? 'the landing page'}
                        </li>
                    {/if}
                </ul>
                {#if bootWait.phase === 'unavailable'}
                    <div class="boothelp" role="alert">
                        The library did not respond. Check your connection.
                        <button class="tabgrab" onclick={() => location.reload()}>Try again</button>
                    </div>
                {:else if bootWait.slow && bootWait.phase}
                    <div class="boothelp" role="status">
                        {#if bootWait.phase === 'library'}
                            Contacting the library…
                        {:else if bootDl.pending}
                            Preparing the page tools…
                        {:else}
                            {bootWait.phase === 'shelf' ? 'Opening saved pages…' : 'Opening the document…'}
                            {#if bootWait.peer}
                                Another tab responded. It may be using storage.
                                Save your work there and close it if this wait continues.
                                This tab will continue automatically.
                            {/if}
                        {/if}
                    </div>
                {/if}
                {#if net.joinLine}
                    <!-- The join's live stage — a stall names what it's
                         waiting on, and a compositor pulse shows it is
                         working, not wedged (a seconds counter froze
                         while the main thread was busy). -->
                    <div class="boothelp" role="status">
                        {net.joinLine}<span class="joinpulse" aria-hidden="true"></span>
                        {#if net.joinInfo?.stage === 'lead'}
                            Save your work in the other tab and close it to let this tab connect automatically.
                        {/if}
                    </div>
                {/if}
            </div>
        {/if}
        {#if net.libraryArrive === 'offline' && net.libraryVisiting && (!app.doc || libraryKeyOf(app.doc.id) !== null)}
            <!-- The host never answered — a real offline card, not a blank
                 sheet. A late link re-arms the arrival (offline → pending),
                 so this self-heals. -->
            <div class="bootveil" role="alert">
                <div class="boottitle">
                    {net.hostWho?.name ? `${net.hostWho.name}` : 'This host'} is offline
                </div>
                <div class="gpuwhy">
                    The host isn't reachable. The visit resumes on its own
                    when it comes back.
                </div>
                <div class="gpuwhy">
                    <button
                        class="gpubtn"
                        onclick={() => location.assign(ownDeskHref())}
                        >My pages</button
                    >
                </div>
            </div>
        {/if}
        {#if net.libraryDoor}
            <!-- A late-resolving arrival — the link the visitor opened
                 finally names a page, but a page is already showing so
                 we offer it instead of jumping (prompt, never yank). -->
            <div class="joinask" role="dialog" aria-label="your link is ready">
                <b>{net.libraryDoor.name || 'that page'} is ready.</b>
                <p>The link you opened just resolved — open it now?</p>
                <div class="row">
                    <button
                        class="go"
                        onclick={() => {
                            const door = net.libraryDoor;
                            net.libraryDoor = null;
                            if (door) location.hash = door.hash;
                        }}>open it →</button
                    >
                    <button onclick={() => (net.libraryDoor = null)}>later</button>
                </div>
            </div>
        {/if}
        {#if desk.navRefusal}
            <!-- r[impl nav.refusal] A dead link's named refusal: the
                 arrival may have landed on the front door by now, but
                 the reader opened something and the answer is "can't
                 open" — said in place, with a way back, never a silent
                 welcome. The link stays armed underneath: a late
                 publish still becomes the door prompt. -->
            <div class="joinask" role="alertdialog" aria-label="this link can't open" data-navrefusal>
                <b>can't open «{desk.navRefusal.name}»</b>
                <p>{desk.navRefusal.msg}</p>
                <div class="row">
                    <button
                        class="go"
                        onclick={() => {
                            desk.navRefusal = null;
                            if (history.length > 1) history.back();
                        }}>‹ back</button
                    >
                    <button onclick={() => (desk.navRefusal = null)}>stay</button>
                    {@render noticeCopy(`can't open «${desk.navRefusal?.name}» — ${desk.navRefusal?.msg}`, 'refusal', 'copy this notice')}
                </div>
            </div>
        {/if}
        {#if desk.handleDir}
            {@const dir = desk.handleDir}
            <div class="joinask" role="dialog" aria-label="@{dir.handle} published pages" data-handledir>
                <b>@{dir.handle}</b>
                {#if dir.pages.length}
                    <ul style="margin: 0.4rem 0; padding-left: 1.2rem; max-height: 50vh; overflow: auto;">
                        {#each dir.pages as p (p.key + ':' + p.name)}
                            <li>
                                <a
                                    href={pageUrl(`${dir.handle}/${p.name}`)}
                                    onclick={(e) => {
                                        if (!plainClick(e)) return;
                                        e.preventDefault();
                                        desk.handleDir = null;
                                        void openPageNamed(`${dir.handle}/${p.name}`);
                                    }}>{p.name}</a
                                >
                            </li>
                        {/each}
                    </ul>
                {:else}
                    <p>@{dir.handle} has no published pages yet.</p>
                {/if}
                <div class="row">
                    <button onclick={() => { desk.handleDir = null; desk.bootDeepLink = null; }}>close</button>
                </div>
            </div>
        {/if}
        {#if app.gpuFail}
            <!-- WebGPU preflight verdict — the sheet's canvas is a wgpu
                 surface, so this ran before the seed/wasm spend. Full
                 text, not a chip: this screen *is* the app for these
                 browsers. -->
            <div class="bootveil gpuveil" role="alert">
                <div class="boottitle">{APP_NAME} needs WebGPU</div>
                <div class="gpuwhy">
                    {#if app.gpuFail === 'no-webgpu'}
                        This browser doesn't expose WebGPU — the page's
                        canvas can't start without it.<br /><br />
                        Firefox: set <code>dom.webgpu.enabled</code> in
                        <code>about:config</code>, then reload. Chrome,
                        Edge and Safari&nbsp;26+ already have it on.
                    {:else if app.gpuSlow}
                        The GPU didn't answer in time. That usually means
                        the browser's GPU process was restarting.
                        Reload to try again.
                    {:else}
                        Your browser offers WebGPU but no GPU adapter
                        answered. After a GPU crash, Chrome blocks the GPU
                        for the site until you reload. Otherwise it's a
                        blocklisted driver, a disabled GPU, or a browser
                        that hides it (LibreWolf, Brave).
                    {/if}
                </div>
                <div class="gpuwhy">
                    You can still open pages in a reduced mode — cards,
                    prose and saved ink render in the DOM, and drawing
                    still records (it shows on other devices and on a
                    WebGPU browser). Live scenes, flipbooks, printing and
                    canvas plates need the GPU and stay off.
                </div>
                <div class="gpurow">
                    {#if app.gpuFail === 'no-adapter'}
                        <button class="gpubtn" onclick={gpuAnyway}>try anyway</button>
                    {/if}
                    <button class="gpubtn" onclick={gpuReducedGo}>continue without GPU</button>
                    <button class="gpubtn" onclick={() => location.reload()}>reload</button>
                </div>
            </div>
        {/if}
        {#if app.gpuReduced && !app.gpuDefer && !app.gpuFail && !app.gpuAccel}
            <!-- Degraded-graphics notice: only shown when neither WebGPU
                 nor WebGL2 (GLSL ES 3.00) is available in this browser. -->
            <div class="reducedchip" role="status">
                Degraded graphics — no WebGPU or WebGL2 detected
                <button
                    title="Re-probe graphics acceleration — reloads the page"
                    onclick={() => {
                        localStorage.removeItem(GPU_REDUCED_KEY);
                        location.reload();
                    }}
                >Retry</button>
            </div>
        {/if}
        {#if app.engineCrashed}
            <div class="enginecrash" role="alert">
                The canvas stopped after a graphics error — your pages are saved.
                <button onclick={() => location.reload()}>Reload</button>
            </div>
        {/if}
        {#if app.doc?.readOnly}
            <!-- page.ts opened this page read-only: its stored bytes
                 couldn't be read or parsed. Nothing is written over
                 them; editing is locked (see editLocked). -->
            <div class="enginecrash savefail" role="alert" title={app.doc.readOnly.why}>
                ⚠ Couldn't read this page — read-only, nothing is saved. The stored copy is untouched.
                <button onclick={() => location.reload()}>Reload</button>
            </div>
        {/if}
        {#if app.saveFail}
            <!-- There is no save button, so a failed write must never be
                 silent: this stays up until a write lands. -->
            <div class="enginecrash savefail" role="alert">
                ⚠ Not saved: {app.saveFail}. Your latest edits exist only in this tab — keep it open.
                <button onclick={retrySave}>Retry</button>
            </div>
        {/if}
        {#if acl.hostAsk}
            <!-- `use host` consent is the one prompt that hands a page
                 the keyboard and chrome. It is a real modal, not a status
                 strip: the reader must see the bargain before consenting. -->
            <div class="hostveil">
                <div class="hostask" role="alertdialog" aria-modal="true" aria-labelledby="hostask-title">
                    {#if acl.hostAsk.blessed}
                        <h2 id="hostask-title">Run the built-in tour?</h2>
                        <p>
                            This is the exact tour program {APP_NAME} ships. It drives the app like a person at the keyboard so it can
                            show you pages, code, drawing, games and music.
                        </p>
                    {:else}
                        <h2 id="hostask-title">Let “{acl.hostAsk.name}” control {APP_NAME}?</h2>
                        <p>
                            While it runs, this page can use the host powers below. They are narrower than full control of {APP_NAME}.
                        </p>
                    {/if}
                    {#if acl.hostAsk.blessed}
                        <ul>
                            {#each acl.hostAsk.caps as cap}
                                <li>{HOST_CAP_COPY[cap]}</li>
                            {/each}
                        </ul>
                    {:else}
                        <ul>
                            {#each acl.hostAsk.caps as cap}
                                <li>{HOST_CAP_COPY[cap]}</li>
                            {/each}
                        </ul>
                    {/if}
                    {#if acl.hostAsk.foreign && !acl.hostAsk.blessed}
                        <p class="hostaskfine">You are visiting this page. Run it only if you trust its author.</p>
                    {:else if acl.hostAsk.blessed}
                        <p class="hostaskfine">Esc stops the tour while it runs.</p>
                    {:else}
                        <p class="hostaskfine">The answer is remembered only for this exact copy of the page's code.</p>
                    {/if}
                    <div class="hostaskbtns">
                        <button class="hostaskgo" onclick={(e) => answerHost(e, true)}>
                            {acl.hostAsk.blessed ? 'Run the tour' : 'Allow and run'}
                        </button>
                        <!-- Focus lands on the safe answer: the ask can
                             pop while the reader is mid-keystroke, and an
                             autofocused Allow would read a stray ⏎ as
                             consent to hand over the keyboard. -->
                        <button class="hostaskno" use:focusNow onclick={(e) => answerHost(e, false)}>Not now</button>
                    </div>
                </div>
            </div>
        {/if}
        {#if acl.ticketAsk || acl.linkAsk || acl.readAsk || acl.capAsk}
            <!-- The asks stack top-down — no per-dialog offsets to collide. -->
            <div class="askstack">
                {#if acl.ticketAsk}
                    <!-- A sign-in or pairing link (app/ticketguard). It asks
                         here, not in a confirm() box: a modal box stops the
                         page and hangs an automated session. -->
                    <div class="enginecrash readask ticketask" role="alertdialog" aria-label="link asks first">
                        <span>{acl.ticketAsk.question}</span>
                        {@render popoverClose(() => ticketDecline())}
                        <button class="ticketask-go" onclick={(e) => ticketAccept(e)}>Go on</button>
                        <button onclick={() => ticketDecline()}>Don't use it</button>
                    </div>
                {/if}
                {#if acl.linkAsk}
                    <div class="enginecrash readask linkask" role="alertdialog" aria-label="open outside link">
                        <span>“{acl.linkAsk.from}” wants to open <b class="linkask-url">{acl.linkAsk.url}</b></span>
                        {@render popoverClose((e) => answerLink(e, false))}
                        <button onclick={(e) => answerLink(e, true)}>Open</button>
                        <button onclick={(e) => answerLink(e, false)}>Dismiss</button>
                    </div>
                {/if}
                {#if acl.readAsk}
                    <!-- host::read permission (readgrant.ts) — sticky per page. -->
                    <div class="enginecrash readask" role="alertdialog" aria-label="page read permission">
                        <span>
                            “{acl.readAsk.pageName}” wants to read
                            {acl.readAsk.items.length === 1 && !acl.readAsk.items[0].includes('*') ? 'your page' : 'your pages'}
                            <b>{acl.readAsk.items.join(', ')}</b>. Its code could send what it reads to another site.
                        </span>
                        <button onclick={(e) => answerRead(e, true)}>Allow</button>
                        <button onclick={(e) => answerRead(e, false)}>Deny</button>
                    </div>
                {/if}
                {#if acl.capAsk}
                    <!-- visiting-posture asks (capgate.ts) — sticky per page,
                         trusted clicks only, like the read grant above. -->
                    <div class="enginecrash readask" role="alertdialog" aria-label="page capability permission">
                        <span>
                            “{acl.capAsk.pageName}” wants
                            {acl.capAsk.caps.length === 1 ? '' : 'several abilities: '}
                            <b>{acl.capAsk.caps.map((c) => CAP_LABELS[c]).join('; ')}</b>
                        </span>
                        <button onclick={(e) => answerCap(e, true)}>Allow</button>
                        <button onclick={(e) => answerCap(e, false)}>Deny</button>
                    </div>
                {/if}
            </div>
        {/if}
        {#if gameLoad.active && !gameLoad.minimized}
            <div class="loadpanel" class:loadfailed={!!gameLoad.error}>
                <div role="status">
                    <div class="loadhead">
                        <div class="loadtitle">Opening {gameLoad.page}</div>
                        <div class="loadelapsed">{fmtLoadMs(gameLoad.elapsed)}</div>
                        {#if gameLoad.error}
                            {@render popoverClose(dismissGameLoad)}
                        {/if}
                    </div>
                    <ol class="loadstages">
                        {#each gameLoad.stages as st (st.id)}
                            {@const v = loadStageView(st)}
                            <li class:active={v.state === 'active'} class:done={v.state === 'done'} class:error={v.state === 'error'}>
                                <span class="loadmark">{v.state === 'done' ? '✓' : v.state === 'error' ? '!' : v.state === 'active' ? '•' : '·'}</span>
                                <span class="loadlabel"
                                    >{st.label}{#if v.state === 'active' && v.progress === null}<span class="loadspin"></span>{/if}</span
                                >
                                <span class="loaddetail"
                                    >{v.liveDetail || (v.ms !== undefined ? fmtLoadMs(v.ms) : '')}</span
                                >
                                {#if v.progress !== null}
                                    <span class="loadbar"><span style:width="{Math.round(v.progress * 100)}%"></span></span>
                                {/if}
                            </li>
                        {/each}
                    </ol>
                </div>
                {#if gameLoad.compileDiagnostic !== null}
                    {#key gameLoad.seq}
                        <CompileFailure
                            page={gameLoad.page}
                            pageId={gameLoad.pageId}
                            diagnostic={gameLoad.compileDiagnostic}
                            dismiss={dismissGameLoad}
                        />
                    {/key}
                {:else}
                    <div class="loadfoot">
                        {#if gameLoad.error}
                            <span role="status">{gameLoad.error}</span>
                            <button onclick={dismissGameLoad}>dismiss</button>
                        {:else}
                            <span role="status">{gameLoad.cancelRequested ? 'stopping after the current step…' : 'the page stays readable while this finishes'}</span>
                            <span>
                                <button onclick={() => (gameLoad.minimized = true)}>hide</button>
                                <button onclick={cancelGameLoad}>cancel</button>
                            </span>
                        {/if}
                    </div>
                {/if}
            </div>
        {/if}
        {#if gameLoad.active && gameLoad.minimized}
            <button class="loadchip" onclick={() => (gameLoad.minimized = false)}>
                {gameLoad.compileDiagnostic !== null ? 'compilation failed' : 'opening'} {gameLoad.page} · {fmtLoadMs(gameLoad.elapsed)}
            </button>
        {/if}
        {#if !warm.done && (warmDl.pending > 0 || warm.want)}
            <!-- The background warm of the full wasm module — quiet by
                 default, bigger on mobile (card data), and escalates to
                 `need` when a caller is actually blocked on it. × aborts;
                 the next tape/game/dataframe call re-fetches on demand. -->
            <div class="warmchip" class:need={warm.want} class:big={ui.mobile}>
                <span
                    >{warm.want ? 'needed for this page' : 'extras'}{warmDl.total
                        ? ` ${fmtSize(warmDl.loaded)} / ${fmtSize(warmDl.total)}`
                        : warmDl.loaded
                          ? ` ${fmtSize(warmDl.loaded)}`
                          : ''}{warmDl.pending && warmDl.rate
                        ? ` · ${fmtSize(warmDl.rate)}/s`
                        : ''}</span
                >
                {#if warmDl.total}
                    <span class="warmbar"
                        ><span
                            style:width="{Math.min(
                                100,
                                (warmDl.loaded / warmDl.total) * 100,
                            )}%"></span></span
                    >
                {/if}
                <button
                    class="warmx"
                    title="stop downloading the optional module — pages that need it fetch it on demand"
                    onclick={cancelWarm}>×</button
                >
            </div>
        {/if}
        {#if !game.gameFullscreen && !deck.present && !ui.drawingFocus && !ui.guestbookEmbed}
            {#if deskmode.desk === 'studio'}
                {#await import('./StudioDeskChrome.svelte') then { default: StudioDeskChrome }}<StudioDeskChrome layers={layerStack} />{/await}
            {:else if deskmode.desk === 'ide'}
                {#await import('./IdeDeskChrome.svelte') then { default: IdeDeskChrome }}<IdeDeskChrome />{/await}
            {:else if deskmode.desk === 'lounge'}
                {#await import('./LoungeDeskChrome.svelte') then { default: LoungeDeskChrome }}<LoungeDeskChrome />{/await}
            {/if}
        {/if}
        {#if game.tour || play.stage || soc.fbOpen || net.connectOpen || (soc.communityOpen && soc.communities && soc.social) || (soc.chatHere && soc.communities && soc.social) || (soc.socialOpen && soc.social) || (acl.wizOpen && !ui.guestbookEmbed) || net.namesOpen || acl.sendOpen || net.profilesOpen || av.rtc || av.rtcLocal || av.rtcPeers.length || av.mediaLocal || av.mediaPeers.length || av.voicePanel || (play.replay?.card && !game.gameFullscreen) || net.peerCursors.length || agent.talkOpen || ui.lens === 'debug' || insp.open}
            {#await import('./AppSessionOverlays.svelte') then { default: AppSessionOverlays }}
                <AppSessionOverlays slot="canvas" {m} />
            {/await}
        {/if}
        {#if deskmode.legacyRail && ui.lens === 'draw' && !ui.drawingFocus && !ui.guestbookEmbed}
            {#await import('./AppLegacyRail.svelte') then { default: AppLegacyRail }}
                <AppLegacyRail mode="draw" {m} />
            {/await}
        {/if}
        {#if brushPages.activePageBrush || brushPages.activePageDiag}
            <div
                style="position: absolute; bottom: 14px; left: 50%; transform: translateX(-50%); z-index: 25; width: min(920px, calc(100% - 32px)); pointer-events: auto;"
                onpointerdown={(e) => e.stopPropagation()}
            >
                {#await import('./BrushWorkbench.svelte') then { default: BrushWorkbench }}
                    <BrushWorkbench />
                {/await}
            </div>
        {/if}
    </div>
    {#if deskmode.legacyRail && ui.chromeOn && !ui.readMode && !ui.guestbookEmbed}
        {#await import('./AppLegacyRail.svelte') then { default: AppLegacyRail }}
            <AppLegacyRail mode="rail" {m} />
        {/await}
    {/if}
    {#if scan.open}
        {#await import('./ScanSheet.svelte') then { default: ScanSheet }}
            <ScanSheet />
        {/await}
    {/if}
    <!-- "image here"'s picker: camera on a phone, files anywhere -->
    <input
        class="datafile hereimage"
        type="file"
        accept="image/*"
        bind:this={ui.hereImageInput}
        onchange={hereImageChosen}
    />
    <!-- "put a file on the page"'s picker: any file, any size
         (app/bigfiles.ts). r[impl medium.file-stream] -->
    <input class="datafile anyfile" type="file" multiple bind:this={files.fileInput} onchange={filesChosen} />
    <!-- the data-card load button's picker — one shared input;
         `dataFileFor` remembers which card asked for a file -->
    <input
        class="datafile"
        type="file"
        accept=".csv,.tsv,text/csv,text/tab-separated-values"
        bind:this={crd.dataFileInput}
        onchange={dataFileChosen}
    />
    <input type="file" bind:this={desk.importInput} onchange={(e) => void import('./app/importexport').then((mod) => mod.importPage(e))} hidden />
    {#if av.camOpen || desk.paperPick || desk.pageMenu || desk.graphOpen || hist.histOpen || acl.capsLens || ui.toolPage || ui.worldMode || ui.diffPage || hist.diffView || hist.patchMenu || (hist.pullMenu && hist.docParent) || (game.playMenu && !deskmode.legacyRail) || ui.cmdMenu || ui.consoleOpen || ui.cardPull || ui.hereMenu || ui.textEdit || ide.notePick || ide.symMenu || ide.ckOps || ide.peekArrow || ide.extractName || ide.codeDrag || ide.selBtn || ide.refac || crd.dataQuery || ui.bookmarkMenu || ui.runsPanel || sonif.panel || fx.panel}
        {#await import('./AppModals.svelte') then { default: AppModals }}
            <AppModals {capGrants} />
        {/await}
    {/if}
</div>

<!-- r[impl app.nav.recenter] The way back: a compass pinned to the corner,
     always available. Pan or zoom into the empty space past every sheet
     and card and it lights up, its arrow turning toward wherever the
     content box's middle lies. Document returns to the top of the page. -->
{#if m.camLost || deskmode.legacyRail}
<button
    class="recenterbtn"
    class:lost={m.camLost}
    title={m.camLost
        ? 'you are off the page — the arrow points back to your content; click to return'
        : 'recenter — fit the page and its cards back into view'}
    onclick={recenter}
>{#if m.camLost}<span class="rcarrow" style:transform="rotate({m.camAngle}deg)">➤</span>{:else}◎{/if}</button>
{/if}

{#snippet layerStack()}
    {#await import('./LayersPanel.svelte') then { default: LayersPanel }}
        <LayersPanel studio={deskmode.desk === 'studio'} dark={deskmode.studioIsDark} />
    {/await}
{/snippet}

{#if ui.memo || ui.printSpec}
    {#await import('./AppPrintViews.svelte') then { default: AppPrintViews }}
        <AppPrintViews />
    {/await}
{/if}
<div class="sronly" role="status" aria-atomic="true">
    {#if m.callMicLive && m.callCameraLive}Mic and camera live{:else if m.callMicLive}Mic live{:else if m.callCameraLive}Camera live{/if}
</div>
{#if m.callMicLive || m.callCameraLive}
    <div class="call-capture-border" aria-hidden="true"></div>
{/if}

{#if ui.pageCtxMenu}
    <div
        class="pagectx-scrim"
        role="presentation"
        onclick={() => (ui.pageCtxMenu = null)}
        oncontextmenu={(e) => { e.preventDefault(); ui.pageCtxMenu = null; }}
    ></div>
    <div
        class="pagectx-menu"
        data-testid="page-context-menu"
        role="menu"
        aria-label="Page actions"
        style:left="{ui.pageCtxMenu.x}px"
        style:top="{ui.pageCtxMenu.y}px"
    >
        <button
            type="button"
            class="pagectx-item"
            role="menuitem"
            data-testid="ctx-share"
            onclick={() => { ui.pageCtxMenu = null; openShareSheet(); }}
        ><span>Share…</span></button>
        <button
            type="button"
            class="pagectx-item"
            role="menuitem"
            data-testid="ctx-copy-link"
            onclick={copyCurrentPageLink}
        ><span>Copy Page Link</span></button>
        <div class="pagectx-sep" role="separator"></div>
        <button
            type="button"
            class="pagectx-item"
            role="menuitem"
            data-testid="ctx-toggle-inspector"
            onclick={() => { ui.pageCtxMenu = null; ui.toggleOsInspector(); }}
        ><span>Toggle Inspector</span><kbd>⌘⇧I</kbd></button>
        <button
            type="button"
            class="pagectx-item"
            role="menuitem"
            data-testid="ctx-open-new-window"
            onclick={openPageInNewWindow}
        ><span>Open in New Window</span></button>
    </div>
{/if}

{#if ui.osInspectorOpen}
    <aside
        class="os-inspector-drawer os-global-inspector"
        data-testid="os-inspector-drawer"
        role="region"
        aria-label="Read-mode Inspector"
    >
        <div class="os-insp-head">
            <span class="os-insp-title">Inspector <kbd>⌘⇧I</kbd></span>
            <span class="os-insp-page">{desk.pageName || desk.pageLabelCur || 'Untitled'}</span>
            <button
                type="button"
                class="os-insp-close"
                aria-label="Close Inspector"
                title="Close Inspector (Cmd+Shift+I)"
                onclick={() => (ui.osInspectorOpen = false)}
            >×</button>
        </div>
        <div class="os-insp-meta">
            {app.cards.length} {app.cards.length === 1 ? 'card' : 'cards'} · {ui.readMode ? 'Read' : 'Edit'} mode
        </div>
        <div class="os-insp-toggles">
            <label class="os-insp-opt">
                <input
                    type="checkbox"
                    data-testid="os-opt-in-code"
                    checked={ui.osFileShowCode()}
                    onchange={(e) => ui.setOsFileShowCode(e.currentTarget.checked)}
                />
                <span>Always show folded Lina source on this File in Read mode</span>
            </label>
            <label class="os-insp-opt">
                <input
                    type="checkbox"
                    data-testid="os-opt-in-dev"
                    checked={ui.osFileShowDev()}
                    onchange={(e) => ui.setOsFileShowDev(e.currentTarget.checked)}
                />
                <span>Always show dev telemetry on this File in Read mode</span>
            </label>
        </div>
    </aside>
{/if}

<HoverEditor />

<style>
    .ro-anno-note {
        align-self: center;
        font-size: 12px;
        color: var(--dim, #6b7280);
        white-space: nowrap;
    }
    .recenterbtn {
        position: fixed;
        z-index: 42;
        left: max(12px, env(safe-area-inset-left));
        bottom: max(12px, env(safe-area-inset-bottom));
        width: 44px;
        height: 44px;
        border-radius: 50%;
        border: 1px solid color-mix(in srgb, var(--text) 35%, transparent);
        background: color-mix(in srgb, var(--bg) 82%, transparent);
        color: color-mix(in srgb, var(--text) 55%, transparent);
        font-size: 15px;
        line-height: 1;
        display: flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
        opacity: 0.75;
        transition: opacity 0.15s, color 0.15s, border-color 0.15s;
    }
    .recenterbtn:hover { opacity: 1; color: var(--text); }
    .recenterbtn.lost {
        opacity: 1;
        color: var(--bg);
        background: var(--text);
        border-color: var(--text);
        animation: rcpulse 1.6s ease-in-out infinite;
    }
    .rcarrow { display: inline-block; font-size: 13px; }
    @keyframes rcpulse {
        0%, 100% { transform: scale(1); }
        50% { transform: scale(1.12); }
    }
    .call-capture-border {
        position: fixed;
        inset: 0;
        z-index: 8700;
        pointer-events: none;
        border: 5px solid #ff283c;
        box-shadow: inset 0 0 20px #ff283cb3;
        animation: call-capture-pulse 1.6s ease-in-out infinite alternate;
    }
    @keyframes call-capture-pulse {
        from { opacity: 0.65; }
        to { opacity: 1; }
    }
    @media (prefers-reduced-motion: reduce) {
        .call-capture-border {
            animation: none;
        }
    }
    .drawing-tools {
        position: fixed;
        z-index: 40;
        inset: auto 12px max(12px, env(safe-area-inset-bottom)) 12px;
        width: fit-content;
        max-width: calc(100% - 24px);
        margin: auto;
        display: flex;
        flex-wrap: wrap;
        justify-content: center;
        align-items: center;
        padding: 6px;
        border-radius: 24px;
        background: color-mix(in srgb, var(--panel2) 94%, transparent);
        backdrop-filter: blur(14px);
        border: 1px solid var(--border);
        box-shadow: 0 2px 4px #1707120c, 0 10px 32px #17071220;
    }
    .drawing-tools button {
        display: grid;
        place-items: center;
        width: 44px;
        height: 44px;
        padding: 0;
        border: none;
        border-radius: 50%;
        background: transparent;
        color: var(--text);
        cursor: pointer;
    }
    .drawing-tools svg {
        width: 20px;
        fill: none;
        stroke: currentColor;
        stroke-width: 1.6;
        stroke-linecap: round;
        stroke-linejoin: round;
    }
    .drawing-tools button:disabled { opacity: .35; cursor: default; }
    .drawing-tools button:enabled:hover { background: var(--input); }
    .drawing-tools > button[aria-pressed='true'] { background: var(--accent-fill); color: var(--on-accent); }
    .focus-inks {
        display: flex;
        width: min(304px, 100%);
        padding: 0 6px;
        border-inline: 1px solid var(--border);
        box-sizing: border-box;
    }
    .focus-swatch::before {
        content: '';
        width: 22px;
        height: 22px;
        border-radius: 50%;
        background: var(--ink);
        box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--text) 22%, transparent);
    }
    .focus-swatch[aria-pressed='true']::before { outline: 2px solid var(--text); outline-offset: 2px; }
    @media (max-width: 576px) {
        .drawing-tools { width: 304px; box-sizing: border-box; }
        .focus-inks { order: -1; border: none; padding: 0; }
    }
    .drawing-focus :global(.status),
    .drawing-focus :global(.fbchip),
    .drawing-focus :global(.doors),
    .drawing-focus :global(.handle),
    .guestbook-embed :global(.status),
    .guestbook-embed :global(.fbchip),
    .guestbook-embed :global(.doors),
    .guestbook-embed :global(.handle),
    .guestbook-embed :global(.reducedchip),
    .guestbook-embed :global(.warmchip) { visibility: hidden; pointer-events: none; }
    .guestbook-embed :global(.canvas-wrap) {
        flex: 1 1 auto;
        min-height: 0;
        width: 100%;
    }
    /* The component's styles live in ./app/styles, one file per
       concern. `inlineStyleImports` (svelte.config.js) splices each
       file in here before Svelte compiles, so every rule is scoped
       as if it were written in this block. The order below is the
       cascade order: later files win ties. A card face that is its
       own component (ModelFaceCard, FileFaceCard, SheetFaceCard,
       PlateFaceCard) is outside this scope: its rules here are
       :global. The flip face imports its file in its own <style>. */
    @import './app/styles/fonts.css';
    @import './app/styles/theme.css';
    @import './app/styles/project.css';
    @import './app/styles/boot-veil.css';
    @import './app/styles/agent-talk.css';
    @import './app/styles/boot-gates.css';
    @import './app/styles/bots.css';
    @import './app/styles/warm-chip.css';
    @import './app/styles/load-progress.css';
    @import './app/styles/game-chrome.css';
    @import './app/styles/console.css';
    @import './app/styles/select-transform.css';
    @import './app/styles/peer-cursors.css';
    @import './app/styles/social-doors.css';
    @import './app/styles/cards-game3d.css';
    @import './app/styles/cards-sim.css';
    @import './app/styles/feedback.css';
    @import './app/styles/call.css';
    @import './app/styles/cards.css';
    @import './app/styles/cards-prose.css';
    @import './app/styles/cards-comic.css';
    @import './app/styles/cards-markdown.css';
    @import './app/styles/cards-data.css';
    @import './app/styles/cards-container.css';
    @import './app/styles/cardbar.css';
    @import "./app/styles/sprite-caption.css";
    @import './app/styles/cards-sprite-level.css';
    @import './app/styles/cards-audio-hw.css';
    @import './app/styles/cards-file-video.css';
    @import './app/styles/caps.css';
    @import './app/styles/cards-image.css';
    @import './app/styles/cards-plate-portal.css';
    @import './app/styles/cards-default.css';
    @import './app/styles/cards-density.css';
    @import './app/styles/status.css';
    @import './app/styles/proof.css';
    @import './app/styles/stage.css';
    @import './app/styles/tour.css';
    @import './app/styles/present.css';
    @import './app/styles/tour-veil.css';
    @import './app/styles/rail.css';
    @import './app/styles/ribbon.css';
    @import './app/styles/lenses.css';
    @import './app/styles/minimap.css';
    @import './app/styles/toolbar.css';
    @import './app/styles/page-menu.css';
    @import './app/styles/command-menus.css';
    @import './app/styles/symbol-viz.css';
    @import './app/styles/card-outputs.css';
    @import './app/styles/code-drag.css';
    @import './app/styles/runs-panel.css';
    @import './app/styles/page-menu-books.css';
    @import './app/styles/history.css';
    @import './app/styles/graph-panel.css';
    @import './app/styles/toolbar-editor.css';
    @import './app/styles/graph-map.css';
    @import './app/styles/rail-controls.css';
    @import './app/styles/editor-marks.css';
    @import './app/styles/glyphs.css';
    @import './app/styles/meaning.css';
    @import './app/styles/debugger.css';
    @import './app/styles/replay.css';
    @import './app/styles/checks.css';
    @import './app/styles/print.css';
    @import './app/styles/paper-guides.css';
    @import './app/styles/paperpick.css';
    @import './app/styles/phone.css';
    @import './app/styles/readmode.css';
    @import './app/styles/age-view.css';
    @import './app/styles/frameinspect.css';

    /* The project panel mounts directly on the body, outside the shell. */
    :global(body:has(.shell.stage-active) #memex-project),
    :global(body:has(.shell.stage-active) .phone-actions .herald) {
        display: none;
    }

    .inboxstrip {
        position: fixed;
        z-index: 8600;
        top: 18px;
        left: 50%;
        transform: translateX(-50%);
        display: flex;
        align-items: center;
        gap: 8px;
        max-width: min(860px, calc(100vw - 40px));
        padding: 8px;
        border: 1px solid color-mix(in srgb, var(--ink, #222) 18%, transparent);
        border-radius: 999px;
        background: color-mix(in srgb, var(--paper, #fffdf7) 92%, white);
        box-shadow: 0 8px 28px #0002;
        font-family: Inter, system-ui, sans-serif;
    }
    .inboxstrip button {
        border: 0;
        border-radius: 999px;
        padding: 7px 11px;
        font: inherit;
        cursor: pointer;
        background: transparent;
        color: var(--ink, #222);
        white-space: nowrap;
    }
    .inboxstrip .inboxtitle {
        color: white;
        background: #315efb;
        font-weight: 650;
    }
    .inboxstrip .inboxmaterial {
        display: flex;
        gap: 7px;
        align-items: baseline;
        max-width: 240px;
        overflow: hidden;
    }
    .inboxstrip .inboxmaterial b,
    .inboxstrip .inboxmaterial span {
        overflow: hidden;
        text-overflow: ellipsis;
    }
    .inboxstrip .inboxmaterial span {
        color: #716854;
        font-size: 12px;
    }
    .inboxstrip .inboxmore { color: #315efb; font-weight: 650; }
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

    .pagectx-scrim {
        position: fixed;
        inset: 0;
        z-index: 4690;
    }
    .pagectx-menu {
        position: fixed;
        z-index: 4700;
        min-width: 224px;
        padding: 5px;
        border: 1px solid var(--border);
        border-radius: 10px;
        background: color-mix(in srgb, var(--panel2, var(--bg)) 94%, transparent);
        backdrop-filter: blur(12px);
        -webkit-backdrop-filter: blur(12px);
        box-shadow: 0 10px 30px color-mix(in srgb, var(--text) 16%, transparent);
        color: var(--text);
        font: 13px/1.3 -apple-system, BlinkMacSystemFont, 'SF Pro Text', system-ui, sans-serif;
        display: flex;
        flex-direction: column;
        gap: 2px;
    }
    .pagectx-item {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 12px;
        width: 100%;
        padding: 7px 10px;
        border: 0;
        border-radius: 7px;
        background: transparent;
        color: inherit;
        font: inherit;
        text-align: left;
        cursor: pointer;
    }
    .pagectx-item:hover,
    .pagectx-item:focus-visible {
        background: var(--accent-soft, color-mix(in srgb, var(--text) 8%, transparent));
        outline: none;
    }
    .pagectx-item kbd {
        font: 11px/1.2 ui-monospace, SFMono-Regular, Menlo, monospace;
        color: var(--dim);
    }
    .pagectx-sep {
        height: 1px;
        margin: 3px 6px;
        background: var(--border2);
    }
    .os-global-inspector {
        position: fixed;
        right: 16px;
        bottom: 16px;
        z-index: 4600;
        width: min(360px, calc(100vw - 32px));
        padding: 12px 14px;
        border: 1px solid var(--border);
        border-radius: 10px;
        background: color-mix(in srgb, var(--panel2, var(--bg)) 94%, transparent);
        backdrop-filter: blur(12px);
        -webkit-backdrop-filter: blur(12px);
        box-shadow: 0 10px 28px color-mix(in srgb, var(--text) 14%, transparent);
        color: var(--text);
        font: 12.5px/1.4 -apple-system, BlinkMacSystemFont, 'SF Pro Text', system-ui, sans-serif;
    }
    .os-insp-head {
        display: flex;
        align-items: center;
        gap: 8px;
        margin-bottom: 6px;
    }
    .os-insp-title {
        font-weight: 600;
        display: inline-flex;
        align-items: center;
        gap: 5px;
    }
    .os-insp-title kbd {
        font: 10.5px/1.2 ui-monospace, SFMono-Regular, Menlo, monospace;
        padding: 1px 5px;
        border: 1px solid var(--border2);
        border-radius: 4px;
        background: var(--panel);
        color: var(--dim);
    }
    .os-insp-page {
        flex: 1 1 auto;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        color: var(--dim);
        font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
        font-size: 11px;
    }
    .os-insp-close {
        border: 0;
        background: transparent;
        color: var(--dim);
        font-size: 16px;
        line-height: 1;
        padding: 2px 6px;
        border-radius: 5px;
        cursor: pointer;
    }
    .os-insp-close:hover {
        background: var(--panel);
        color: var(--text);
    }
    .os-insp-meta {
        font-size: 11.5px;
        color: var(--dim);
        margin-bottom: 8px;
    }
    .os-insp-toggles {
        display: flex;
        flex-direction: column;
        gap: 6px;
    }
    .os-insp-opt {
        display: flex;
        align-items: center;
        gap: 7px;
        cursor: pointer;
        color: var(--text);
        font-size: 12px;
    }

</style>
