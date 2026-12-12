<script lang="ts">
    // App — thin Svelte 5 view over `host/web/memex/ui/App.svelte.lina`.
    // r[impl app.a11y.live] r[impl app.phone.flow.face] r[impl app.guide] r[impl app.guide.book] r[impl app.guide.done] r[impl app.edit.focused-card.leave] r[impl app.phone.flow.fold] r[impl app.code-drag] r[impl ink.layer.blend] r[impl ink.layer.mask] r[impl ink.layer.filter] r[impl ink.lasso] r[impl cardgeo] r[impl app.pages.menu-fast.worker] r[impl game.save.edit] r[impl game.io] r[impl scan.card] r[impl atproto.offered] r[impl nav.addr.site-owner] r[impl nav.boot.deep-link] r[impl site.name.migrate] r[impl include.ship.skip] r[impl ink.size-guard]
    import UiIcon from './UiIcon.svelte';
    import { APP_NAME } from './brand.ts';
    import { tick, untrack } from 'svelte';
    import { bootDl, bootItems, warmDl, warm } from './bootload.svelte';
    import { gameLoad, loadStageView, fmtLoadMs, cancelGameLoad, dismissGameLoad } from './app/loadprogress.svelte';
    import CompileFailure from './CompileFailure.svelte';
    import { meaningSpans, isNegative, isPositiveNumber } from './meaning';
    import { codeFontOf } from './cmfont.gen';
    import { streamSrc, streamAsks } from './streamtab.gen';
    import { brushThumb } from './thumbs';
    import { cmapCss } from './gradient';
    import { BRUSH_GROUPS, needsSource } from './brushkit';
    import { kritaBrushes, kritaThumb } from './kritakit.svelte';
    import { brushPages, openBrushPage, forkBrushAsPage } from './brushpages.gen.svelte';
    import { hash } from './search';
    import { sem } from './sembed.svelte';
    import { hwr } from './hwr.svelte';
    import { Doc, type PageCard } from './page';
    import { FILTER_KINDS } from './inklayers';
    import { activeAppPrint, activePagePrint, applyFilter, cardPrint } from './app/filters';
    import { fx } from './app/state/fx.svelte';
    import { apply as affApply, IDENTITY } from './strokesel';
    import { parseSlide, slideSteps } from './present';
    import { slideProgressPct, camModeLabel } from './slides.gen';
    import { spendPillLabel, spendPillTitle } from './spendrate.gen';
    import { gpuView } from './gpurunlazy.gen';
    import { cppUseNames } from './cppwasm';
    import { describeTrigger, triggersOf } from './triggers';
    import DeskBar from './DeskBar.svelte';
    import GuestbookBar from './GuestbookBar.svelte';
    import { requestEdit } from './app/readmode';
    import DiagLine from './DiagLine.svelte';
    import { knownFailure } from './diag';
    import { mdInline, bookUrl } from './worddocs';
    import { plotDivergence, plotReadout } from './rpplot';
    import { SKETCH_SCHEME, codeSketchMarks } from './sketchbox';
    import { dataBytes, dataUrl } from './media';
    import { listenToggle, scopeToggle, habitToggle, habitDown, sonifMuteSite, sonifMuteFn, sonifUnmuteAll, setSonifPanel, sonif, sonifMulti } from './sonif.svelte';
    import { cardFluid, CARD_H_FIXED, cardDispBox, geo as cardGeoUi, AL_TITLES, alignCards, xfScrimRects } from './cardgeo.svelte';
    import { dataName, dataCsv, dataCardUrl, dataPayload, jsonPreview, zarrCardRef, zarrMetaOf, csvPreview } from './datakit';
    import { parseTable, sealedRows } from './tablekit';
    import { tableSep } from './tablestore';
    import { loadSegRows } from './app/sealed';
    import { parseMcq, parseAnswer, graded, writePick, writeResponse, wbFences, type Mcq, type Answer as WbAnswer } from './wbkit';
    import { WBC_SCHEME } from './wbcells';
    import { FIG_SCHEME } from './figbox';
    import { ansiRuns } from './ansikit';
    import { sheetNameOf } from './sheetlazy.gen';
    import { primsToSvg } from './chartsvg';
    import { cardDensity } from './app/density';
    import { inspectHtml } from './inspectkit';
    import 'uplot/dist/uPlot.min.css';
    import { uchart, uchartData } from './uchart';
    import { estCardHeight } from './cardsize';
    import { cancelWarm } from './fullglue';
    import { hasModuleUse, includeSites } from './includes';
    import { useTarget, useNames } from './pins';
    import { videoPayload, isVmCard, isMsgCard, isLoopCard, videoCaption, vmSeen, vmMarkSeen } from './video';
    import { capIcon, msgCapId } from './caps';
    import { VERIFY_CONF, parseSweepConf } from './sweephost';
    import { lanesSvg, parseLanes } from './simlanes';
    import { dalBadges, mcdcTable, pct } from './covmodel';
    import { spriteCardName, spriteGrid } from './spritekit';
    import { levelSpec } from './levelkit';
    import { fade } from 'svelte/transition';
    import { parseTicket } from './session';
    import { swallowLog } from './once.ts';
    import { blobHashOf } from './blobhash';
    import { ASSISTANT_AGENT_PORT } from './assistantkit';
    import { lfmState, webgpuOk } from './lfmkit';
    import { sam } from './samkit.svelte';
    import ArrivalsPill from './ArrivalsPill.svelte';
    import GuestBar from './GuestBar.gen.svelte';
    import CopyBar from './CopyBar.gen.svelte';
    import UpstreamPullModal from './UpstreamPullModal.svelte';
    import { upstream } from './app/upstream.gen.svelte';
    import { parseDialRoute, type ParsedDialRoute } from './operator0.gen';
    import { openOrCreateUserDialRoutePage, syncActiveDocToDialRoute, type OpenDialRouteDetail } from './app/dialroutepage.gen';
    import Toasts from './Toasts.svelte';
    import HeraldDock from './HeraldDock.svelte';
    import OutboxPill from './OutboxPill.gen.svelte';
    import FlightPill from './FlightPill.gen.svelte';
    import QuickdialDock from './QuickdialDock.gen.svelte';
    import { HERALD_PAGE } from './herald';
    import { inbox as inboxFeed, markInboxAllRead, refreshInbox } from './app/inboxfeed.svelte';
    import { CELL_KINDS, MAIN_KINDS, MORE_KINDS } from './cellkinds';
    import { filePayload, fileName } from './filecard';
    import { fileSize, xferLine } from './bigfile';
    import { filesChosen, hostHoldsAll, saveFile, sendAgain, streamFile } from './app/bigfiles';
    import { files } from './app/state/files.svelte';
    import { audit } from './app/state/audit.svelte';
    import { mediaFeed } from './mediafeed.ts';
    import { safeHref } from './urlsafe';
    import { CAP_LABELS } from './capgate';
    import { authors, peerLabel } from './histkit';
    import { PALETTE, LENSES, LENS_SLOTS, TOOL_NAME, LENS_LEAD, LENS_INK, LENS_SWATCHES } from './lenses';
    import { isTapeCard, isSimtapeCard, simtapeLines, audioName, isSpecCard, imageName, imagePayload, genPrompt, modelName, modelPayload, modelCardUrl, modelGen, cadName, cadFile, frameUrl } from './cardpayload';
    import { scanNames, scanUrl, geoLine } from './scankit';
    import { cardViews, cardEls } from './app/cardreg';
    import { audioWave, blit } from './app/canvaskit';
    import { type LiveSpec, specTfCss } from './app/specgeom';
    import { GAME_FIELD } from './app/gamesess';
    import { tourAck, tourChoose, sayParts, veilClip } from './app/tour';
    import { tpSetEdge, tpBind, TP_LANE_H, TP_PLOT_H, TP_RULER_H, tpRep, TP_W } from './app/tape';
    import { flipParse, flipEngs, flipIdx, flipActiveLayer, flipSync, FLIP_INKS, flipFrameCount, FLIP_SFX, FLIP_FPS } from './app/flipcard';
    import { hwParse, hwInkHash, hwCanvasH } from './app/hwcard';
    import { histLabel, histThumb, histRow } from './app/history';
    import { watchCv, fzGlyph, simTileSvg, simTileRank, simShotSvgs } from './app/simcard';
    import { samCards, samOverlay } from './app/sam';
    import { portalTarget, portalPaint } from './app/portal';
    import { toolBars, saveToolBars, tbReset, tbSetColor, tbRemoveDivider, tbInsert, parkedTools } from './app/toolbars.svelte';
    import { acl } from './app/state/acl.svelte';
    import { agent } from './app/state/agent.svelte';
    import { app } from './app/state/app.svelte';
    import { av } from './app/state/av.svelte';
    import { crd } from './app/state/crd.svelte';
    import { deck } from './app/state/deck.svelte';
    import { desk, MENU_ROWS, MENU_ROWS_PHONE } from './app/state/desk.svelte';
    import { game } from './app/state/game.svelte';
    import { insp } from './app/state/insp.svelte';
    import { inspectToggle, inspectJump, nodeFields, inspectTreeKey } from './app/frameinspect';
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
    import { cycleBotEngine, setBotWatch, copyAssistantSummon, copyAssistantMcp, openAssistantTab } from './app/assistant';
    import { GPU_REDUCED_KEY, checkKey, gpuAnyway, gpuReducedGo } from './app/gpugate';
    import { pickBrush, penSettingsFor, setPenSetting, setJitter, setPenCmap, resetPen, toggleStrokeEdit, onKritaFiles, forgetKrita } from './app/pen';
    import { simSelRun, simToggle, verifyFaults, sweepView, playSweepRun, playWitness, playFuzzFind, playVerifyRun, playBot, toggleVerify, pinSweepRun, pinWitness, copySweepTape, shrinkSweepRun, simScrubTo, simtapeScrubTo } from './app/sim';
    import { LETTER_CUT_Y, CELL_W, PHONE_SAFE_TOP, PHONE_SAFE_BOT, toggleShowCode, openPaperPick, applyPaperPick, applyPaperCustom, applyPaperSize, pageCardH } from './app/paper';
    import { PICK_SIZES, pickUnits, pickName, pickSizeLabel, pickThumb, offSheetCount, cardOffSheet } from './app/paperpick';
    import { searchSizes, groupByCategory, sizeMarker } from './sizelist';
    import { sizeList } from './app/sizesrc';
    import { parsePaper, paperUnits } from './papersize';
    import { degPaperCss, degInkKey, degInk, flowInkPaint } from './app/reduced';
    import { spriteBakePaint } from './app/spritebake';
    import { inkCardBox } from './app/flowink';
    import { expandedBooks, toggleSem, pageMenuKey, createFromMenu } from './app/pagemenu.svelte';
    import { pageLabel, reorderPage, titleEdit, titleDone, titleFlush } from './app/pagetitle';
    import { pick, rowIdAt } from './app/pick';
    import { centerPlane, revealPlane, planeToCss, resize, setViewTurn, recenter } from './app/view';
    import { pttLabel, netPtt, callRecordToggle, netVoiceMode, netCall, netHangup, netToggleMic, netToggleDeaf, voiceTalking, netShareScreen, ownDeskHref, yardHref, homeThumbGate, netPositional, netPeerMute, netToggleCam, setVoiceSensitivity, setMicGain, setPeerVolume, voicePanelToggle, voiceMicTest } from './app/callui';
    import CallCaptureButton from './CallCaptureButton.gen.svelte';
    import { chatLogs, openChannel, chatSendHere, chatNameOf } from './app/people.svelte';
    import { helpOff, fbToggle, fbSend } from './app/feedback';
    import { libraryTakeOver, connectJoin, connectToggle, connectBeam, beamNfc, connectBeamStop, connectText } from './app/connect';
    import { libraryKeyOf } from './app/library';
    import { setListed, openShareSheet, EYE_W, EYE_H, deleteHistory, eyeDown, eyeMove, eyeUp } from './app/access';
    import { isAndroidShell, requestPinSetup } from './app/androidpin';
    import { stageSet, stageRewind, personCreate, personClaim, personRemoveDevice, dockShowOffer, appIntent, wizLandChoices, wizRecover, personRelease, personKeycardSaved, personRotateCard, keycardTicket } from './app/person';
    import { openTicket, joinAccept, joinDecline, pageLink, shareRole, libraryCopyPage } from './app/share';
    import { copyAgentInvite, revokeAgentInvite } from './app/inviteagent';
    import { sendTo, takeBack, handOver, sendFaces, sendPlaces, circleMembers, circleNew, circleAdd, circleRemove, RING_ICON } from './app/send';
    import { peerTile, localTile } from './app/peers';
    import { cardMapH, miniGo } from './app/minimap';
    import { nudgeInk, fontScrub, commitFontEdit, focusEl, setFullFonts } from './app/fonts';
    import { toggleCodeStyle } from './app/codestyle';
    import { toggleChrome, ribToggle, ribAutoclose } from './app/chrome';
    import { secColor, btnColor, toolColor, tbColorHex, openToolPage, tbPark, pickDraw } from './app/lens';
    import { ageGradient, ageT, AGE_TICKS } from './agescale';
    import { screenInkMount, screenInkDown, screenInkMove, screenInkUp, screenInkClear } from './app/screenink';
    import { toggleMobileEdit, srcView, cardEditing, arranging } from './app/editmode';
    import { displayColor, themeLabel, to255, fmtSize } from './app/theme';
    import { cmCard, trackCardEl } from './app/cardeditorlazy.gen.svelte';
    import { focusNow, focusSel, focusNaming, openCmdMenu, runCmd } from './app/cmdmenu';
    import { peekPanel, peekDrag } from './app/peek';
    import { pinCardUses } from './app/usepins';
    import { commitExtract, openRefac, runSimplify, commitSimplify, runLoopToTailRecurse } from './app/refactor';
    import { toggleRun } from './app/runs';
    import { mountNode, mountInkDetail } from './app/print';
    import { prosePaint } from './app/prose';
    import { flowZoom, flowTextZoom, flowProseWrap, FLOW_NATIVE, FLOW_SOURCE, flowFold } from './phoneflow';
    import { qiFlowOf, qiA11yOf, qiA11yLabel } from './cardqi.gen';
    import { cardSelToggle, cardDragStart, cardDragMove, cardDragEnd } from './app/carddrag';
    import { PAGE_GAP, PG_BOT, seamClip, cardInside } from './app/containers';
    import { setKind, removeCard, newCardBelow } from './app/cardops';
    import { replMount, pyMount, pyInputKey, replCompletions, replCompAccept, replInputKey } from './app/repl';
    import { shellMount, shellCompletions, shellInputKey } from './app/shell';
    import { vfsBlobs, snapUrlOf } from './app/snap';
    import { atpConnect, atpDisconnect, atpSpaceSet } from './app/atproto';
    import { copySpriteCall, spriteInputValue, renameSpriteCard, renameImageCard, spriteGripDown, spriteGripMove, spriteGripUp } from './app/sprites';
    import { levelHeader, levelBankVortex, levelMap, levelPalette } from './app/level';
    import { roomQrInsert, onDragOver } from './app/imagecards';
    import { tableAsk, dataCardWrite, compactDataCard, commitDataName, openDataQuery, freeShowName, emitDataCard, dataLoadClick, dataFileChosen } from './app/datacards';
    import { widgetWrite, widgetSubmitRow, wbWrite, wbCellWrite, wbMeasure, figMeasure } from './app/widgets';
    import { widgetText } from './app/widgetlink';
    import { presenterOn, setSlideText, toggleCardZoom, setSlideCamMode, openSpeakerNotes, speakerRemoteSend, presentNext, presentPrev } from './app/presentmode';
    import { onCopy, onDrop, onPaste } from './app/dropin';
    import { renameAudioCard, audioCardRecord, playAudioCard, specPaint } from './app/audio';
    import { hwPaint, hwDown, hwMove, hwUp, hwRead, hwClear } from './app/hwink';
    import { flipPlaying, flipWrite, flipInk, flipEraser, flipMoveTool, flipSelTool, flipBump, flipApplyView, flipDirty, flipEngine, flipThumb, flipDown, flipMove, flipUp, flipNext, flipPrev, flipInsertAfter, flipDelFrame, flipAddLayer, flipTogglePlay, flipUndo, flipKey, flipAuto, flipSetSfx, flipExport, flipExportGif, flipStripDown, flipStripMove, flipStripUp } from './app/flipedit';
    import { vmKey, vmIsNew, videoCardRecord, videoStream, videoReply, vmOpen } from './app/videocards';
    import { capsLensClose, capsLensToggle, replyAllowed, capsRevoke, capMintKey, capWipePage } from './app/capsui';
    import { onCardsPointerDown, onCardsClick, onCardsPointerCapture, onCardsContextMenu, onDblClick } from './app/cardpointer';
    import { openHereMenuBelow, newCardPress, hereImageChosen, hereRun, ghostStart } from './app/heremenu';
    import { textEditCommit, textEditDelete, closeTextEdit } from './app/textedit';
    import { loadFxSchemas, reorderLayer, toggleLayerVisible, toggleLayerInternal, addLayer, layerLookSet, layerMaskOp, addFilterLayer, solveCurve, removeLayerRow } from './app/layers';
    import { createGroupFromSelection, selectStackRow, setGroupLook, transformGroup, ungroup } from './app/groupops';
    import { selEdit } from './app/strokeselect';
    import { XF_HANDLES, xfCropable, cardGripDown, xfHandleDown, xfHandleMove, xfHandleUp } from './app/transform';
    import { nav, pageTrail, hashChanged, viewUrl } from './app/navigate.svelte';
    import { anchorUnplaced, goWorld, worldModeMount } from './app/world';
    import { openPageNamed, gotoPage } from './app/pages';
    import { graphChip, openGraph, graphFit, graphKey, graphBloomItems, graphGoId } from './app/graph';
    import { histMeasure, histDelta, histBranch, histWipe, histRestore, histKey } from './app/histpanel.svelte';
    import { forkLibraryPage, switchPatch, mergePatch, pullUpstream, togglePullAuto, patchMenuKey, patchPick, reviewNextMergeConflict } from './app/patches';
    import { histDiff, patchDiff, deletePatch } from './app/review';
    import { mdHtml, mdCardClick } from './app/mdcard';
    import { pageUrl, plainClick, pressThrough, canvasMirror } from './app/links';
    import { textLayer } from './app/textlayer';
    import { isComicKind } from './comic';
    import { scanBacklinks, pageLinks } from './app/backlinks';
    import { followDest, onKeyDown, onKeyUp, releaseGameKeys } from './app/keyboard';
    import { dialogFocus, tabArrows } from './app/dialogfocus';
    import { kindActive, kindKey, kindLabel, kindPress, kindPressable } from './app/kindkeys';
    import { readingOrder, typstBlocks } from './a11y';
    import { setBotEars, setBotEyes, openAgentTalk, closeAgentTalk, sendAgentTalk, escalateAgentTalk, sendClipboardTalk } from './app/talk';
    import { onTouchPointerDown, onTouchPointerUp, onPenPointerMove, onPenPointerOut, onPointerDown, bookTouch, onPresenceMove, onPointerMove, onPointerUp, onWrapWheel } from './app/pointer';
    import { doUndo, doRedo } from './app/undo';
    import { annoCycle } from './app/annos';
    import { flipPeerOverlay } from './app/inkpresence';
    import { codeSketch, codeSketchGripDown, sketchGripDown } from './app/sketch.svelte';
    import { colorDropDown } from './app/painttools';
    import { symCycle, symSetSpokes, symSetMirror, symRecentre } from './app/symmetry';
    import { symAxes, SYM_LABEL } from './symmetry';
    import { STAB_MAX, parseStrength, saveStrength } from './stabilize';
    import { panelClip, borderWeight } from './app/panels';
    import { capturePageBakeJpeg } from './app/capture';
    import { quickCapture } from './app/sharein';
    import { gooseOnReads, gooseOnKernelError } from './app/goose';
    import { symReveal, openEnumForm, commitEnum, symLoopToTailRecurse, notePulses, pickNote, popOutTable, symRename } from './app/symmenu.svelte';
    import { chartSizeOf, chartGripDown, chartGripMove, chartGripUp, OUT_SCALE, inPaged } from './app/charts';
    import { depHoverConst, depHoverDataCol, depHoverChart, depHoverScene, outOver, chartOver } from './app/deplighting';
    import { printMemo } from './app/memo';
    import { editAsset, jumpToShowDef, jumpToShowOut } from './app/assets';
    import { explorer as dxExplorer, openVizExplorer, openFigExplorer, pinGraphCached, pinText, exploreKey, srNodes } from './app/diagramexplorer.gen.svelte';
    import { isVizShown, toggleVizPin, vizZBy, vizExpandToggle, vizStepSet, vizStepDelta, vizHighlightStep, vizRestoreHighlight, vizPoke, vizPokeKey, vizDragStart, vizDragMove, vizDragEnd, pinGpus, pinTables } from './app/viz.svelte';
    import { playClick, mobilePlay, pickGame, playMenuKey, answerLink } from './app/gamestart';
    import { tpStart, tpFeed, tpClose, tpSetSpec, tpTogglePlay, tpDragStart, tpPointerDown, tpPointerMove, tpPointerUp } from './app/tapepop.svelte';
    import { exitStage, stageStack, stageSeek, stageToggle, stageWriteCut, stageEditToggle, stageMicToggle, stageDraftKey, stageRuleDown, stageRule, stageClock } from './app/stageplay.svelte';
    import { stopTour, answerHost } from './app/tourrun';
    import { HOST_CAP_COPY } from './hostcaps';
    import { answerRead, answerCap } from './app/asks';
    import { playTape, rpCmpLive, endReplay, replayToggle, replayStepBy, replayJump, replayLoopCycle, replaySpeedCycle, RP_LEAD_GLYPH, RP_OUT_GLYPH, RP_LEAD_HINT, RP_OUT_HINT, rpLeadToggle, rpOutCycle, rpSetEdge, rpSetPlot, rpSampleAll, rpCmpRep, rpCompare, rpPinDrift } from './app/replay';
    import { toggleTapeMute } from './app/tapecard';
    import { rpWireBind, RP_RULER_H, RP_LANE_H, rpPlotH, rpBind, rpPointerDown, rpPointerMove, rpPointerUp } from './app/replayruler';
    import { dbgContinue, dbgStepFrame, dbgStepLine, dbgStepOut, dbgStop, clipInspect } from './app/debugger';
    import { specsPaint } from './app/specdraw';
    import { retrySave } from './app/bakes';
    import { allowRemoteMedia, imageSrc, imageHeldHost, loadHeldImage, modelHeldHost, loadHeldModel, ensureImage } from './app/remotemedia';
    import { samToggle, samClick, samBake, samUndo } from './app/samedit.svelte';
    import { modelMount, cadDownload } from './app/models';
    import { refetchData, genPending, kickGen, regenGen, genPromptEdit, scanPending, kickScan, rescanScan, dataFetching, cardReceipt, ensureData } from './app/gen.svelte';
    import { cardHidden, toggleCardHidden, cardInternal, toggleCardInternal, INTERNAL_NOTE, cardLabel, pushToLayer, pullFromLayer, cardOpacity, setCardOpacity, isPicture, plateLinkedIds, togglePlateLink } from './app/plates';
    import { schedulePortals, portalLive, portalPlay, portalLinksOn, portalFit, livePortalCanvas } from './app/portals';
    import { bots, botNote } from './app/bots';
    import { worldMount, fightMount, gemMount, voxelMount } from './app/worldcards';
    import { camDown } from './app/cams';
    import { toggleGameFullscreen } from './app/gameconsole';
    import { consoleToggle, consoleSubmit, consoleHistory, keepBottom } from './app/console';
    import * as pageMsgs from './app/messages';
    import * as cmdReg from './app/commands';
    import { cmds } from './app/state/cmds.svelte';
    import { hasDefaultFace } from './kinds.ts';
    import { openCkOps, ckOpLabel, jumpCheck } from './app/checks';
    import { exportPage, photoChosen, importPage } from './app/importexport';
    import { closeCam, openCam, snapCam } from './app/webcam';
    import { AppModel, type AppProps, type CopyNoticeKind } from './ui/App.gen.svelte';

    let props: AppProps = $props();
    const m = new AppModel(() => props);
    m.init();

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
            void openOrCreateUserDialRoutePage(detail);
        };
        window.addEventListener('memex:open-dial-route', onOpenDialRoute);
        return () => {
            window.removeEventListener('memex:open-operator0', onOpen);
            window.removeEventListener('memex:open-dial-route', onOpenDialRoute);
        };
    });

    $effect(() => {
        const d = app.doc;
        const cards = app.cards;
        const _sig = cards.map((c) => `${c.id}:${c.kind}:${c.text}`).join('\u0000');
        void _sig;
        if (d) untrack(() => syncActiveDocToDialRoute(d, cards));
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

<!-- A prose bake's screen-reader twin: headings and paragraphs, the
     words the bake shows (a11y.ts typstBlocks). -->
{#snippet srText(src: string)}<div class="sronly">{#each typstBlocks(src) as b}{#if b.level}<div role="heading" aria-level={b.level}>{b.text}</div>{:else}<p>{b.text}</p>{/if}{/each}</div>{/snippet}
<!-- Shell output: nu's ANSI colors as inert styled spans. -->
{#snippet ansi(s: string)}{#each ansiRuns(s) as r}{#if r.style || r.cls}<span class={r.cls || null} style={r.style || null}>{r.text}</span>{:else}{r.text}{/if}{/each}{/snippet}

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
    >⤢</button>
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

{#snippet alIco(n: string)}
    {#if n === 'l'}<svg class="tbi" viewBox="0 0 16 16"><rect x="2.4" y="2" width="1.6" height="12" fill="currentColor"/><rect x="5.5" y="4.5" width="8" height="7" rx="1" fill="currentColor"/></svg>
    {:else if n === 'cx'}<svg class="tbi" viewBox="0 0 16 16"><rect x="7.2" y="2" width="1.6" height="12" fill="currentColor"/><rect x="4" y="4.5" width="8" height="7" rx="1" fill="currentColor"/></svg>
    {:else if n === 'r'}<svg class="tbi" viewBox="0 0 16 16"><rect x="12" y="2" width="1.6" height="12" fill="currentColor"/><rect x="2.5" y="4.5" width="8" height="7" rx="1" fill="currentColor"/></svg>
    {:else if n === 't'}<svg class="tbi" viewBox="0 0 16 16"><rect x="2" y="2.4" width="12" height="1.6" fill="currentColor"/><rect x="4.5" y="5.5" width="7" height="8" rx="1" fill="currentColor"/></svg>
    {:else if n === 'cy'}<svg class="tbi" viewBox="0 0 16 16"><rect x="2" y="7.2" width="12" height="1.6" fill="currentColor"/><rect x="4.5" y="4" width="7" height="8" rx="1" fill="currentColor"/></svg>
    {:else if n === 'b'}<svg class="tbi" viewBox="0 0 16 16"><rect x="2" y="12" width="12" height="1.6" fill="currentColor"/><rect x="4.5" y="2.5" width="7" height="8" rx="1" fill="currentColor"/></svg>
    {:else if n === 'dh'}<svg class="tbi" viewBox="0 0 16 16"><rect x="1.5" y="4.5" width="3.4" height="7" rx="1" fill="currentColor"/><rect x="6.3" y="4.5" width="3.4" height="7" rx="1" fill="currentColor"/><rect x="11.1" y="4.5" width="3.4" height="7" rx="1" fill="currentColor"/></svg>
    {:else if n === 'dv'}<svg class="tbi" viewBox="0 0 16 16"><rect x="4.5" y="1.5" width="7" height="3.4" rx="1" fill="currentColor"/><rect x="4.5" y="6.3" width="7" height="3.4" rx="1" fill="currentColor"/><rect x="4.5" y="11.1" width="7" height="3.4" rx="1" fill="currentColor"/></svg>
    {/if}
{/snippet}

<div
    class="shell"
    class:has-deskbar={(!game.gameFullscreen && !deck.present && !ui.drawingFocus) || ui.guestbookEmbed}
    class:guestbook-embed={ui.guestbookEmbed}
    class:desk-document={deskmode.desk === 'document'}
    class:desk-studio={deskmode.desk === 'studio'}
    class:studio-dark={deskmode.desk === 'studio' && deskmode.studioIsDark}
    class:desk-ide={deskmode.desk === 'ide'}
    class:ide-outline-open={deskmode.desk === 'ide' && deskmode.ideOutlineOpen}
    class:desk-lounge={deskmode.desk === 'lounge'}
    class:gamefs={game.gameFullscreen}
    class:presenting={!!deck.present}
    class:laser={!!deck.present?.laser}
    class:chrome={deskmode.legacyRail && ui.chromeOn && !ui.readMode}
    class:ribbon={deskmode.legacyRail && ui.topChrome && !ui.readMode}
    class:readmode={ui.readMode}
    class:lens-draw={ui.lens === 'draw'}
    class:drawing-focus={ui.drawingFocus}
    class:lens-code={ui.lens === 'code'}
    class:lens-run={ui.lens === 'run'}
    class:lens-debug={ui.lens === 'debug'}
    class:lens-prose={ui.lens === 'prose'}
    class:helpmode={soc.helpMode}
    use:applyFilter={fx.tick >= 0 ? activeAppPrint() : null}
>
    {#if ui.drawingFocus && app.doc}
        <div class="drawing-tools" role="group" aria-label="Drawing tools">
            <button aria-pressed={app.tool === 'draw' && !pen.erase} onclick={() => { pickDraw(); pen.erase = false; }}>Pen</button>
            <button aria-pressed={app.tool === 'draw' && pen.erase} onclick={() => { pickDraw(); pen.erase = true; }}>Eraser</button>
            {#each PALETTE as color, i}
                <button aria-label={`Ink colour ${i + 1}`} aria-pressed={pen.inkColor === color && !pen.erase}
                    style:--ink={`rgb(${to255(displayColor(color)).slice(0, 3).join(' ')})`}
                    class="focus-swatch" onclick={() => { pen.inkColor = color; pen.erase = false; pickDraw(); }}></button>
            {/each}
            <button disabled={!app.undoDepth} onclick={() => void doUndo()}>Undo</button>
            <button onclick={() => m.leaveDrawingFocus()}>Open {APP_NAME}</button>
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
    {#snippet dockPane()}
        <div class="dockpane">
            {#if !net.libraryConnected}
                <p>Not connected to the host.</p>
            {:else if acl.me}
                {#if acl.dockOffer}
                    <img class="dockqr" src={acl.dockOffer.qr} alt="scan with your other device" />
                    <p>Open this on your other device. One use, 10 min.</p>
                    {#if appIntent(acl.dockOffer.url)}
                        <p><a class="go" href={appIntent(acl.dockOffer.url)}>open in the {APP_NAME} app on this phone</a></p>
                    {/if}
                    <div class="row">
                        <button onclick={() => void navigator.clipboard?.writeText(acl.dockOffer!.url).catch((e) => swallowLog('clipboard', e))}>copy link</button>
                        <button onclick={() => (acl.dockOffer = null)}>cancel</button>
                    </div>
                {:else}
                    <div class="row">
                        <button class="go" onclick={() => void dockShowOffer()}>show code</button>
                    </div>
                {/if}
            {:else}
                <p>Open a dock link from a device that's already you — or start here.</p>
                <div class="row">
                    <button
                        class="go"
                        onclick={() => {
                            net.connectOpen = false;
                            acl.wizOpen = true;
                        }}>join</button
                    >
                </div>
            {/if}
        </div>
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
        <GuestbookBar />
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
            class:inking={app.tool === 'draw'}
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
            {:else if !ui.drawingFocus && !ui.guestbookEmbed && game.blankPage && !ui.readMode && !(app.mode === 'edit' && crd.focusedCardId)}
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
                            use:textLayer={{ svg: rt.liveProseBmp[p.key].svg ?? '', sr: rt.liveProseBmp[p.key].sr ?? '', on: ui.readMode }}
                        >{@html rt.liveProseBmp[p.key].svg}</div>
                        {#each rt.liveProseBmp[p.key].links as l}
                            {#if l.dest.startsWith('lit-page:')}
                                <a
                                    class="proselink"
                                    aria-label={l.label || undefined}
                                    href={pageUrl(l.dest.slice(9))}
                                    title={l.dest.slice(9)}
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
                                        void openPageNamed(l.dest.slice(9));
                                    }}
                                ></a>
                            {:else}
                                <a
                                    class="proselink"
                                    aria-label={l.label || undefined}
                                    href={safeHref(l.dest)}
                                    target="_blank"
                                    rel="noopener noreferrer"
                                    title={l.dest}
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
                            use:textLayer={{ svg: b.svg ?? '', sr: b.sr ?? '', on: ui.readMode }}
                        >{@html b.svg}</div>
                        {#each b.links as l}
                            {#if l.dest.startsWith('lit-page:')}
                                <a
                                    class="proselink"
                                    aria-label={l.label || undefined}
                                    href={pageUrl(l.dest.slice(9))}
                                    title={l.dest.slice(9)}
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
                                        void openPageNamed(l.dest.slice(9));
                                    }}
                                ></a>
                            {:else}
                                <a
                                    class="proselink"
                                    aria-label={l.label || undefined}
                                    href={safeHref(l.dest)}
                                    target="_blank"
                                    rel="noopener noreferrer"
                                    title={l.dest}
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
            <!-- r[impl app.save.fork-editors] Key the card layer by (pageId, cardId)
                 and isolate per-page mounts via {#key app.cardsDoc} so switching pages or
                 forking a template (which preserves card ids) can never reuse another page's
                 mounted CodeMirror view, drawing canvas, data table, or closures. -->
            {#if app.cardsDoc}
            {#key app.cardsDoc}
            {#each app.dispCards as card (`${app.cardsDoc}:${card.id}`)}
                {@const flowW = ui.flowRank && card.kind === 'prose'
                    ? Math.max(flowProseWrap(ui.flowColPx), rt.proseBmp[card.id]?.w ?? 0)
                    : (ui.flowFaces.get(card.id)?.w ?? card.w)}
                {@const qiFlow = qiFlowOf(card.kind, cmds.cardQi)}
                {@const qiNative = qiFlow === 'native' || qiFlow === 'table-window'}
                {@const qiSource = qiFlow === 'source' && (card.props?.flow === 'fold' || card.props?.flow === 'machinery' || (!card.props?.flow && ui.flowAppPage))}
                {@const flowScale = ui.flowRank ? (qiNative ? 1 : flowZoom(flowW, ui.flowColPx, card.kind)) : undefined}
                <div
                    class="card"
                    class:prose={card.kind === 'prose'}
                    class:speech={card.kind === 'speech'}
                    class:thought={card.kind === 'thought'}
                    class:caption={card.kind === 'caption'}
                    class:shout={card.kind === 'shout'}
                    class:sprite={card.kind === 'sprite'}
                    class:spritetop={card.kind === 'sprite' && crd.spriteTopId === card.id}
                    class:audio={card.kind === 'audio'}
                    class:video={card.kind === 'video'}
                    class:frame={card.kind === 'frame'}
                    class:image={card.kind === 'image'}
                    class:plate={card.kind === 'plate'}
                    class:handwriting={card.kind === 'handwriting'}
                    class:flip={card.kind === 'flip'}
                    class:portal={card.kind === 'portal'}
                    class:container={card.kind === 'container'}
                    class:livecards={card.kind === 'livecards'}
                    class:vision={card.kind === 'vision'}
                    class:spawn={card.kind === 'spawn'}
                    class:device={card.kind === 'device'}
                    class:glasses={card.kind === 'glasses'}
                    class:slide={card.kind === 'slide'}
                    class:prebuild={!!deck.present && deck.presentHidden.has(card.id)}
                    class:world={card.kind === 'world'}
                    class:fight={card.kind === 'fight'}
                    class:voxel={card.kind === 'voxel'}
                    class:gem={card.kind === 'gem'}
                    class:model={card.kind === 'model' || card.kind === 'cad'}
                    class:srcview={srcView(card)}
                    class:editchrome={cardEditing(card.id)}
                    class:zoomed={vp.cardZoom === card.id && !!vp.cardZoomBox}
                    class:mergeconflict={hist.mergeConflicts.includes(card.id)}
                    class:offsheet={cardOffSheet(card, pageCardH(card), vp.paperW, vp.paperH, vp.sheetStride, vp.docPaged, vp.pageCount)}
                    class:chartopen={card.kind === 'chart' && rt.chartEditId === card.id}
                    class:sel={crd.cardSel.includes(card.id)}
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
                            {/if}
                            {#if card.kind === 'code' || card.kind === 'cpp'}
                                <!-- `use`/`#include` pin affordance — 📎 toggles live
                                     ↔ pinned without caret-hunting for
                                     `SPC i p` -->
                                {@const uses = card.kind === 'cpp' ? cppUseNames(card.text) : useNames(card.text)}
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
                            {#if card.kind === 'plate'}
                                <button
                                    class="barbtn"
                                    title="pull back up to an image card"
                                    onclick={() => pullFromLayer(card)}
                                >⤒</button>
                            {/if}
                            {#if card.kind === 'portal' && portalTarget(card.text)}
                                <button
                                    class="barbtn"
                                    title="open '{portalTarget(card.text)}'"
                                    onclick={() => void openPageNamed(portalTarget(card.text))}
                                >⤢</button>
                                <button class="barbtn" onclick={() => void m.snapshotPortal(card)}>Snapshot portal</button>
                            {/if}
                            <button
                                class="barbtn"
                                title={vp.cardZoom === card.id
                                    ? 'back to the page — esc also backs out'
                                    : 'fullscreen this card — esc backs out'}
                                onclick={() => toggleCardZoom(card.id)}
                            >⤢</button>
                            <button
                                class="barbtn"
                                title={card.kind === 'container'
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
                    {#if card.kind === 'sprite'}
                        <!-- The frame is a window, not content: it marks the
                             rect `game::sprite(text)` bakes. Ink lands on the
                             canvas beneath — the frame never eats the pen. -->
                        {@const sgrid = spriteGrid(card.text)}
                        <div class="spriteframe lens">
                            {#if ui.phoneFlow}
                                <!-- The column has no sheet canvas under the
                                     lens, so the frame paints the sprite it
                                     names (app/spritebake.ts). -->
                                <canvas class="spritebake" use:spriteBakePaint={{ card, scenes: rt.liveInfo?.scenes, tick: rt.assetTick }}></canvas>
                            {/if}
                            {#if cardEditing(card.id) || crd.spriteNaming === card.id}
                                <input
                                    class="spritename"
                                    value={spriteInputValue(card.text)}
                                    placeholder="name (add ` 4x2` for a sheet)"
                                    spellcheck="false"
                                    use:focusNaming={crd.spriteNaming === card.id}
                                    oninput={(e) => renameSpriteCard(card.id, e.currentTarget.value)}
                                    onkeydown={(e) => {
                                        if (e.key === 'Enter' || e.key === 'Escape') e.currentTarget.blur();
                                        e.stopPropagation();
                                    }}
                                    onblur={() => {
                                        if (crd.spriteNaming === card.id) crd.spriteNaming = null;
                                    }}
                                    onpointerdown={(e) => {
                                        e.stopPropagation();
                                        crd.spriteTopId = card.id;
                                    }}
                                />
                            {/if}
                            {#if cardEditing(card.id)}
                                <!-- svelte-ignore a11y_no_static_element_interactions -->
                                <div
                                    class="spritegrip"
                                    onpointerdown={(e) => spriteGripDown(e, card.id)}
                                    onpointermove={spriteGripMove}
                                    onpointerup={spriteGripUp}
                                    onpointercancel={spriteGripUp}
                                ></div>
                            {:else if crd.spriteNaming !== card.id}
                                <!-- The caption is the frame's handle: the name
                                     renames on click, ⧉ copies the line that
                                     draws it. -->
                                <!-- r[impl app.read.tap] Both act on a tap (click):
                                     a finger that lands here to scroll the
                                     column scrolls. A reader sees the name;
                                     renaming is for the editing chrome. -->
                                <span class="spritecap">
                                    {#if ui.readMode || ui.editLocked}
                                        <span class="spritecapname">◎ {spriteCardName(card.text) || 'unnamed'}</span>
                                    {:else}
                                        <button
                                            class="spritecapname"
                                            title="rename — code draws it as game::sprite(&quot;{spriteCardName(card.text)}&quot;, x, y)"
                                            onpointerdown={(e) => {
                                                e.stopPropagation();
                                                crd.spriteTopId = card.id;
                                            }}
                                            onclick={(e) => {
                                                e.stopPropagation();
                                                crd.spriteTopId = card.id;
                                                crd.spriteNaming = card.id;
                                            }}
                                        >◎ {spriteCardName(card.text) || 'unnamed'}</button>
                                    {/if}{#if sgrid}<span class="spritegridtag">⊞{sgrid.cols}×{sgrid.rows}</span>{/if}
                                    <button
                                        class="spritecopy"
                                        title="copy the line that draws it"
                                        aria-label="copy the line that draws it"
                                        onpointerdown={(e) => {
                                            e.stopPropagation();
                                            crd.spriteTopId = card.id;
                                        }}
                                        onclick={(e) => {
                                            e.stopPropagation();
                                            crd.spriteTopId = card.id;
                                            copySpriteCall(card);
                                        }}
                                    ><UiIcon name="copy" /></button>
                                </span>
                            {/if}
                            {#if sgrid}
                                <!-- The sheet's frame cut, shown on the
                                     capture rect — `game::sprite("name#3")`
                                     takes the row-major frame. -->
                                <svg
                                    class="spritegrid"
                                    viewBox="0 0 {sgrid.cols} {sgrid.rows}"
                                    preserveAspectRatio="none"
                                >
                                    {#each { length: sgrid.cols - 1 } as _, c (c)}
                                        <line x1={c + 1} y1="0" x2={c + 1} y2={sgrid.rows} />
                                    {/each}
                                    {#each { length: sgrid.rows - 1 } as _, r (r)}
                                        <line x1="0" y1={r + 1} x2={sgrid.cols} y2={r + 1} />
                                    {/each}
                                    {#each { length: sgrid.cols * sgrid.rows } as _, i (i)}
                                        <text
                                            x={(i % sgrid.cols) + 0.06}
                                            y={Math.floor(i / sgrid.cols) + 0.22}
                                        >{i}</text>
                                    {/each}
                                </svg>
                            {/if}
                        </div>
                    {:else if card.kind === 'level'}
                        {@const lv = levelSpec(card.text)}
                        <!-- The card IS the map: `level(name)` reads the
                             grid; edit mode grows a tool row under it —
                             palette, brushes, solid ids, the vortex bank. -->
                        <div class="levelframe">
                            <canvas class="levelmap" use:levelMap={card}></canvas>
                            {#if cardEditing(card.id)}
                                <div class="leveltools" onpointerdown={(e) => e.stopPropagation()}>
                                    <input
                                        class="levelname"
                                        value={lv.name}
                                        placeholder="level-name"
                                        spellcheck="false"
                                        title="the level's name — level(&quot;name&quot;) reads this map"
                                        onfocus={() => app.doc?.page.breakGesture()}
                                        oninput={(e) => levelHeader(card.id, { name: e.currentTarget.value })}
                                    />
                                    <input
                                        class="levelsheet"
                                        value={lv.sheet ?? ''}
                                        placeholder="sheet"
                                        spellcheck="false"
                                        title="the `grid` sprite card the tiles come from"
                                        onfocus={() => app.doc?.page.breakGesture()}
                                        onchange={(e) => levelHeader(card.id, { sheet: e.currentTarget.value || null })}
                                    />
                                    <input
                                        class="leveltile"
                                        type="number"
                                        min="4"
                                        max="128"
                                        value={lv.tile}
                                        title="tile px"
                                        onfocus={() => app.doc?.page.breakGesture()}
                                        onchange={(e) => {
                                            const n = parseInt(e.currentTarget.value);
                                            if (n >= 4 && n <= 128) levelHeader(card.id, { tile: n });
                                        }}
                                    />
                                    <input
                                        class="levelsolid"
                                        value={lv.solid.join(',')}
                                        placeholder="solid"
                                        spellcheck="false"
                                        title="frame ids that block — `solid` on the level() frame"
                                        onfocus={() => app.doc?.page.breakGesture()}
                                        onchange={(e) =>
                                            levelHeader(card.id, {
                                                solid: e.currentTarget.value
                                                    .split(/[,\s]+/)
                                                    .map((s) => parseInt(s))
                                                    .filter((n) => Number.isFinite(n) && n >= 0),
                                            })}
                                    />
                                    {#each [['stamp', '◧'], ['erase', '◻'], ['line', '╱'], ['rect', '▭'], ['fill', '▒'], ['pick', '⌖']] as [t, g] (t)}
                                        <button
                                            class="lvlbtn"
                                            class:on={crd.levelTool === t}
                                            title={`${t} brush`}
                                            onclick={() => (crd.levelTool = t as typeof crd.levelTool)}
                                        >{g}</button>
                                    {/each}
                                    <canvas class="levelpal" use:levelPalette={card}></canvas>
                                    <button
                                        class="lvlbtn"
                                        disabled={!app.undoDepth}
                                        title="undo the last edit — `z` · two-finger tap"
                                        onclick={() => void doUndo()}
                                    >↶</button>
                                    <button
                                        class="lvlbtn"
                                        disabled={!app.redoDepth}
                                        title="redo — `y` · three-finger tap"
                                        onclick={() => void doRedo()}
                                    >↷</button>
                                    <button
                                        class="lvlbtn"
                                        title="bank the map as a vortex blob — the tape codec compresses the grid into a `vortex` line under the readable rows"
                                        onclick={() => void levelBankVortex(card.id)}
                                    >⬡</button>
                                </div>
                            {:else}
                                <span class="spritecap levelcap">▦ {lv.name || 'level'}{lv.grid.length ? ` ${Math.max(0, ...lv.grid.map((r) => r.length))}×${lv.grid.length}` : ''} — level("{lv.name}") reads it · dblclick to paint</span>
                            {/if}
                        </div>
                    {:else if card.kind === 'audio'}
                        <!-- A recorder ditty, not a text card: the frame
                             plays the sample, ⏺ in edit mode records
                             mic audio into the card's payload line. -->
                        <div
                            class="audioframe"
                            class:rec={crd.audioRec?.id === card.id}
                            role="button"
                            tabindex="-1"
                            title={isSpecCard(card)
                                ? `spectrogram '${audioName(card.text)}' — drag erases, shift-drag paints a tone`
                                : cardEditing(card.id) ? 'sample card — ⏺ records, ▶ plays' : `play '${audioName(card.text) || 'sample'}'`}
                            onpointerdown={(e) => { if (e.button === 0 && !cardEditing(card.id) && !isSpecCard(card)) playAudioCard(card); }}
                            onkeydown={() => {}}
                        >
                            {#if isSpecCard(card)}
                                <canvas class="audiowave specgram" width="560" height="256" use:specPaint={card}></canvas>
                            {:else}
                                <canvas class="audiowave" width="140" height="56" use:audioWave={card}></canvas>
                            {/if}
                            {#each [cardReceipt(card.text)] as rc}{#if rc}<span class="receipt audioreceipt" title={rc.head}
                                        >{rc.line}</span
                                    >{/if}{/each}
                            {#if cardEditing(card.id)}
                                <input
                                    class="audioname"
                                    value={audioName(card.text)}
                                    placeholder="sample-name-here"
                                    spellcheck="false"
                                    oninput={(e) => renameAudioCard(card.id, e.currentTarget.value)}
                                    onpointerdown={(e) => e.stopPropagation()}
                                />
                                <button
                                    class="audiobtn play"
                                    title="play the sample"
                                    onpointerdown={(e) => { e.stopPropagation(); if (e.button === 0) playAudioCard(card); }}
                                ><UiIcon name="play" /></button>
                                <button
                                    class="audiobtn rec"
                                    class:on={crd.audioRec?.id === card.id}
                                    title="record mic audio into this card — `game::sample(name)` plays it"
                                    onpointerdown={(e) => { e.stopPropagation(); if (e.button === 0) void audioCardRecord(card); }}
                                >{crd.audioRec?.id === card.id ? '⏹' : '⏺'}</button>
                            {:else}
                                <span class="audiocap">{audioName(card.text) || 'sample-name-here'}</span>
                                {#if isSpecCard(card)}
                                    <button
                                        class="audiobtn play specplay"
                                        title="play the resynthesized sample"
                                        onpointerdown={(e) => { e.stopPropagation(); if (e.button === 0) playAudioCard(card); }}
                                    ><UiIcon name="play" /></button>
                                {/if}
                            {/if}
                        </div>
                    {:else if card.kind === 'handwriting'}
                        <!-- A writing surface, not a text card: strokes
                             stay in the `ink` line of the card text and
                             SmolVLM's read caches on the `read` line.
                             Write on it — 800ms after the pen lifts the
                             ink rasterizes → model → `read <hash> text`. -->
                        {@const hw = hwParse(card.text)}
                        <div class="hwframe">
                            <canvas
                                class="hwink"
                                data-card={card.id}
                                width={Math.round(card.w * vp.dpr)}
                                height={Math.round(hwCanvasH(card) * vp.dpr)}
                                style:width="{card.w}px"
                                style:height="{hwCanvasH(card)}px"
                                use:hwPaint={`${card.text}|${card.w}x${card.h ?? 0}`}
                                onpointerdown={(e) => hwDown(e, card)}
                                onpointermove={(e) => hwMove(e, card)}
                                onpointerup={(e) => hwUp(e, card)}
                                onpointercancel={(e) => hwUp(e, card)}
                            ></canvas>
                            <div class="hwfoot">
                                <span class="hwread">
                                    {#if crd.hwReading.has(card.id)}
                                        reading…
                                    {:else if hw.read && hw.readHash !== hwInkHash(hw.strokes)}
                                        {hw.read} <span class="hwstale" title="ink changed since this read">◌</span>
                                    {:else}
                                        {hw.read}
                                    {/if}
                                </span>
                                {#if hwr.phase !== 'ready'}
                                    <span class="muted small">{hwr.phase === 'off' ? 'write to load SmolVLM' : hwr.detail}</span>
                                {/if}
                                {#if cardEditing(card.id)}
                                    <button
                                        class="audiobtn"
                                        title="re-read the ink"
                                        onpointerdown={(e) => { e.stopPropagation(); if (e.button === 0) void hwRead(card.id); }}
                                    >⟲</button>
                                    <button
                                        class="audiobtn"
                                        title="clear the ink"
                                        onpointerdown={(e) => { e.stopPropagation(); if (e.button === 0) hwClear(card); }}
                                    >✕</button>
                                {/if}
                            </div>
                        </div>
                    {:else if card.kind === 'flip'}
                        <!-- A Flipnote that is a real Darkly document:
                             each frame is a layer group holding a live
                             layer stack — brushes, selection, transform,
                             undo all work per frame. The bundle persists
                             as a page blob on the `darkly` line. `]`
                             copy-forwards the whole group; the strip,
                             onion ghosts, fps + per-frame sfx + mp4
                             export ride the same engine. -->
                        {@const fp = flipParse(card.text)}
                        {@const fn = crd.flipV >= 0 ? flipFrameCount(card.id, fp) : 1}
                        {@const fcur = flipIdx(card.id, fp)}
                        {@const fplay = crd.flipV >= 0 && flipPlaying.has(card.id)}
                        {@const fsfx = fp.sfx.find(([i]) => i === fcur)?.[1]}
                        {@const fsfxName = FLIP_SFX.find(([, pr]) => pr.join(',') === (fsfx ?? []).join(','))?.[0] ?? ''}
                        {@const ffe = crd.flipV >= 0 ? flipEngs.get(card.id) : undefined}
                        <div class="flipframe">
                            <canvas
                                class="flipink"
                                class:move={crd.flipV >= 0 && (flipMoveTool.has(card.id) || flipSelTool.has(card.id))}
                                data-card={card.id}
                                use:flipEngine={`${card.id}|${card.text}|${card.w}x${card.h ?? 0}|${cardEditing(card.id) ? 'edit' : 'draw'}`}
                                use:flipAuto={!cardEditing(card.id) && fn > 1 ? card.id : ''}
                                tabindex="0"
                                title={cardEditing(card.id) ? 'draw — [ prev · ] next (copies the layer stack) · space play · o onion · m move · v select · e erase · ⌘z undo' : 'tap to play/pause'}
                                onpointerdown={(e) => flipDown(e, card)}
                                onpointermove={(e) => flipMove(e, card)}
                                onpointerup={(e) => flipUp(e, card)}
                                onpointercancel={(e) => flipUp(e, card)}
                                onkeydown={(e) => flipKey(e, card)}
                            ></canvas>
                            <canvas
                                class="flippeer"
                                data-card={card.id}
                                use:flipPeerOverlay={`${card.id}|${card.w}x${card.h ?? 0}`}
                            ></canvas>
                            {#if cardEditing(card.id)}
                                <div
                                    class="flipstrip"
                                    onpointermove={(e) => flipStripMove(e, card)}
                                    onpointerup={flipStripUp}
                                    onpointercancel={flipStripUp}
                                >
                                    {#each [...Array(fn).keys()] as fi (fi)}
                                        <canvas
                                            class="flipthumb"
                                            class:cur={fi === fcur}
                                            class:drag={crd.flipDrag?.id === card.id && crd.flipDrag.from === fi}
                                            data-card={card.id}
                                            data-fi={fi}
                                            width="88"
                                            height="52"
                                            use:flipThumb={`${card.id}|${fi}|${ffe?.rev ?? 0}`}
                                            title={`frame ${fi + 1} — drag to reorder`}
                                            onpointerdown={(e) => flipStripDown(e, card, fi)}
                                        ></canvas>
                                    {/each}
                                </div>
                                <div class="flipfoot">
                                    <button class="audiobtn" title="previous frame ["
                                        onpointerdown={(e) => { e.stopPropagation(); if (e.button === 0) flipPrev(card); }}>◀</button>
                                    <span class="flipnum">{fcur + 1}/{fn}</span>
                                    <button class="audiobtn" title="next frame — past the end it carries this frame's layers forward ]"
                                        onpointerdown={(e) => { e.stopPropagation(); if (e.button === 0) flipNext(card); }}><UiIcon name="play" />+</button>
                                    <button class="audiobtn" class:on={fplay} title="play the loop (space)"
                                        onpointerdown={(e) => { e.stopPropagation(); if (e.button === 0) flipTogglePlay(card); }}
                                    >{fplay ? '⏹' : '▶'}</button>
                                    <button class="audiobtn" class:on={fp.onion} title="onion skin — ghost prev/next frames (o)"
                                        onpointerdown={(e) => { e.stopPropagation(); if (e.button === 0) { flipWrite(card, (p) => (p.onion = !p.onion)); const e2 = flipEngs.get(card.id); if (e2) flipApplyView(e2, card); } }}>◐</button>
                                    <span class="flipinks">
                                        {#each FLIP_INKS as ink (ink)}
                                            <button
                                                class="flipinksw"
                                                class:on={(flipInk.get(card.id) ?? FLIP_INKS[0]) === ink && !flipEraser.has(card.id) && !flipMoveTool.has(card.id) && !flipSelTool.has(card.id)}
                                                style:background={ink}
                                                title={`ink ${ink}`}
                                                onpointerdown={(e) => { e.stopPropagation(); flipInk.set(card.id, ink); flipEraser.delete(card.id); flipMoveTool.delete(card.id); flipSelTool.delete(card.id); flipBump(); }}
                                            ></button>
                                        {/each}
                                        <button
                                            class="audiobtn"
                                            class:on={flipEraser.has(card.id)}
                                            title="eraser — a real pixel eraser on the layer (e)"
                                            onpointerdown={(e) => { e.stopPropagation(); flipEraser.has(card.id) ? flipEraser.delete(card.id) : flipEraser.add(card.id); flipMoveTool.delete(card.id); flipSelTool.delete(card.id); flipBump(); }}
                                        >⌫</button>
                                        <button
                                            class="audiobtn"
                                            class:on={flipMoveTool.has(card.id)}
                                            title="move — drag the selection (or the layer) to shift it (m)"
                                            onpointerdown={(e) => { e.stopPropagation(); flipMoveTool.has(card.id) ? flipMoveTool.delete(card.id) : flipMoveTool.add(card.id); flipEraser.delete(card.id); flipSelTool.delete(card.id); flipBump(); }}
                                        >✥</button>
                                        <button
                                            class="audiobtn"
                                            class:on={flipSelTool.has(card.id)}
                                            title="select — marquee a region, then move it (v)"
                                            onpointerdown={(e) => { e.stopPropagation(); flipSelTool.has(card.id) ? flipSelTool.delete(card.id) : flipSelTool.add(card.id); flipEraser.delete(card.id); flipMoveTool.delete(card.id); flipBump(); }}
                                        >▭</button>
                                        <button
                                            class="audiobtn"
                                            title="undo — engine undo, one op per step (⌘z or u)"
                                            onpointerdown={(e) => { e.stopPropagation(); if (e.button === 0) flipUndo(card, false); }}
                                        >↩</button>
                                    </span>
                                    <button class="audiobtn" title="insert blank frame after"
                                        onpointerdown={(e) => { e.stopPropagation(); if (e.button === 0) flipInsertAfter(card, false); }}>＋</button>
                                    <button class="audiobtn" title="duplicate frame after"
                                        onpointerdown={(e) => { e.stopPropagation(); if (e.button === 0) flipInsertAfter(card, true); }}><UiIcon name="copy" /></button>
                                    <button class="audiobtn" title="delete this frame" disabled={fn < 2}
                                        onpointerdown={(e) => { e.stopPropagation(); if (e.button === 0) flipDelFrame(card); }}>✕</button>
                                    <select
                                        class="barbtn kindsel flipfps"
                                        title="frames per second"
                                        value={fp.fps}
                                        onpointerdown={(e) => e.stopPropagation()}
                                        onchange={(e) => flipWrite(card, (p) => (p.fps = +e.currentTarget.value || 8))}
                                    >
                                        {#each FLIP_FPS as f (f)}
                                            <option value={f}>{f}fps</option>
                                        {/each}
                                    </select>
                                    <select
                                        class="barbtn kindsel flipsfx"
                                        title={`frame ${fcur + 1} sound — plays when the loop lands here`}
                                        value={fsfxName}
                                        onpointerdown={(e) => e.stopPropagation()}
                                        onchange={(e) => flipSetSfx(card, e.currentTarget.value)}
                                    >
                                        <option value="">♪ —</option>
                                        {#each FLIP_SFX as [n] (n)}
                                            <option value={n}>♪ {n}</option>
                                        {/each}
                                    </select>
                                    <button class="audiobtn" class:on={crd.flipExporting === card.id} title="export mp4 (sfx included)"
                                        onpointerdown={(e) => { e.stopPropagation(); if (e.button === 0) void flipExport(card); }}
                                    >{crd.flipExporting === card.id ? '⏺' : '⤓'}</button>
                                    <button class="audiobtn" class:on={crd.flipExporting === card.id} title="export gif — same frames, loops"
                                        onpointerdown={(e) => { e.stopPropagation(); if (e.button === 0) void flipExportGif(card); }}
                                    >gif</button>
                                </div>
                                <div class="fliplayers" title="the frame's layer stack — Darkly layers inside the frame">
                                    <button class="audiobtn" title="add a layer to this frame"
                                        onpointerdown={(e) => { e.stopPropagation(); if (e.button === 0) void flipAddLayer(card); }}>＋layer</button>
                                    {#each ffe?.kids.get(ffe.frames[fcur]) ?? [] as lay (lay.id)}
                                        <button
                                            class="fliplayer"
                                            class:on={flipActiveLayer.get(card.id) === lay.id}
                                            title={`${lay.name} — click to ink here · alt-click toggles visibility`}
                                            onpointerdown={(e) => {
                                                e.stopPropagation();
                                                if (e.button !== 0) return;
                                                if (e.altKey) {
                                                    ffe?.engine.api.setLayerVisible({ id: lay.id, visible: !lay.visible });
                                                    if (ffe) void flipSync(ffe).then(() => { const c = app.cards.find((x) => x.id === card.id); if (c) flipApplyView(ffe, c); flipDirty(ffe); });
                                                } else flipActiveLayer.set(card.id, lay.id);
                                                flipBump();
                                            }}
                                        >{lay.name}{lay.visible ? '' : ' ·'}</button>
                                    {/each}
                                </div>
                            {/if}
                        </div>
                    {:else if card.kind === 'web'}
                        <!-- A `web` card from before in-place replay was
                             removed (docs/devlog/removed.md): saved pages
                             keep the card, it shows an inert stub. -->
                        <div class="vidempty">web archive replay removed</div>
                    {:else if card.kind === 'frame'}
                        <!-- A live page in a card: `url <src>` frames a
                             same-origin app (the vendored eval-world at
                             /evalgame/…) or any embeddable site. The
                             iframe's own realm keeps its engine state —
                             two LittleJS games can't share a document,
                             so eval-world gets a document of its own.
                             ↗ opens the src full-screen. -->
                        {@const furl2 = frameUrl(card.text)}
                        <div class="frameframe">
                            <div class="filebar">
                                <span class="filename"><UiIcon name="image" /> {card.text.split('\n', 1)[0].trim() || 'frame'}</span>
                                {#if furl2}
                                    <a class="filebtn" href={furl2} target="_blank" rel="noopener">open</a>
                                {/if}
                            </div>
                            {#if furl2}
                                <iframe
                                    class="fileview frameview"
                                    src={furl2}
                                    title={card.text.split('\n', 1)[0].trim() || 'frame'}
                                    allow="microphone; autoplay; clipboard-write"
                                ></iframe>
                            {:else}
                                <div class="vidempty">no url yet — add a `url &lt;src&gt;` line</div>
                            {/if}
                        </div>
                    {:else if card.kind === 'file'}
                        <!-- A file on the page (the file medium's first
                             piece, docs/medium.md): a name line, then
                             `file <mime> <data>`. A PDF shows in the
                             browser's own viewer, with open and
                             download beside it. r[impl medium.file-card] -->
                        {@const fp = filePayload(card.text)}
                        {@const sf = crd.blobTick >= 0 ? streamFile(card.text, app.doc?.id) : null}
                        {@const furl = fp && !sf ? dataUrl(fp.mime, fp.data, 'pdf') : null}
                        {@const fd = cardDensity(card)}
                        {#if fd?.variant === 'token'}
                            {@const fs = fileSize(card.text)}
                            <div class="densitytokenface filetoken" data-density-variant={fd.variant} title={fd.reason}><UiIcon name="file" /> {fileName(card.text)} {#if fs}<span>{Math.round(fs / 1024)}k</span>{/if}</div>
                        {:else if fd?.variant === 'summary'}
                            {@const fs = fileSize(card.text)}
                            <div class="densityfilesum" data-density-variant={fd.variant} title={fd.reason}>
                                <strong><UiIcon name="file" /> {fileName(card.text)}</strong>
                                <span>{sf ? 'streamed file' : fp?.mime || 'file'}{fs ? ` · ${Math.round(fs / 1024)}k` : ''}</span>
                                <em>full viewer opens at a wider allotment</em>
                            </div>
                        {:else}
                        {#if sf}
                        <!-- A streamed file (docs/medium.md "Big files"):
                             any size, any type. The download is the
                             browser's own: the media worker streams the
                             parts to it, so nothing sits whole in memory.
                             r[impl medium.file-stream] -->
                        {@const fsize = fileSize(card.text)}
                        <div class="fileframe filestream" data-phase={sf.xfer?.phase ?? (hostHoldsAll(card.text) ? 'held' : 'named')}>
                            <div class="filebar">
                                <span class="filename"><UiIcon name="file" /> {fileName(card.text)}</span>
                                {#if sf.xfer?.phase === 'here' && sf.xfer.why}
                                    <button class="filebtn" title="send the file to the host again" onclick={() => sendAgain(sf.manifest)}>send again</button>
                                {/if}
                                {#if sf.url}
                                    <a class="filebtn filedl" href={sf.url} onclick={(e) => saveFile(e, sf.url!)}>download</a>
                                {/if}
                            </div>
                            <div class="filestate">
                                {#if sf.xfer}
                                    {xferLine(sf.xfer, fsize)}
                                {:else if hostHoldsAll(card.text)}
                                    {xferLine({ phase: 'held', size: fsize ?? 0, done: fsize ?? 0 }, fsize)}
                                {:else}
                                    {xferLine(undefined, fsize)} — sent from the sender's device while their tab is open
                                {/if}
                            </div>
                            {#if sf.xfer && (sf.xfer.phase === 'reading' || sf.xfer.phase === 'sending')}
                                <progress class="filebarp" max={sf.xfer.size} value={sf.xfer.done}></progress>
                            {/if}
                        </div>
                        {:else}
                        <div class="fileframe">
                            <div class="filebar">
                                <span class="filename"><UiIcon name="file" /> {fileName(card.text)}</span>
                                {#if furl}
                                    <a class="filebtn" href={furl} target="_blank" rel="noopener">open</a>
                                    <a class="filebtn" href={furl} download={fileName(card.text)}>download</a>
                                {/if}
                            </div>
                            {#if furl}
                                <iframe class="fileview" src={furl} title={fileName(card.text)}></iframe>
                            {:else}
                                <div class="vidempty">{fp ? "this file isn't on this server" : 'no file yet'}</div>
                            {/if}
                        </div>
                        {/if}
                        {/if}
                    {:else if card.kind === 'video'}
                        <!-- A clip on the page: `video <mime> <data>`
                             payload, blob bytes ride page sync. `// vm`
                             marks the owner's answering-machine
                             greeting — visitors get it on open — and
                             `// msg` a reply left under it. The reply
                             on a greeting records straight into a new
                             msg card; the bytes come back to the owner
                             through ordinary page sync (a guestbook —
                             everyone in the library sees it). -->
                        {@const vp = videoPayload(card.text)}
                        {@const vurl = vp ? dataUrl(vp.mime, vp.data, 'video') : null}
                        <div
                            class="videoframe"
                            class:vm={isVmCard(card.text)}
                            class:rec={crd.videoRec?.id === card.id}
                        >
                            {#if crd.videoRec?.id === card.id}
                                <video class="vid" autoplay muted playsinline use:videoStream></video>
                            {:else if vurl && isLoopCard(card.text)}
                                <!-- `// loop` — an ambient clip: plays
                                     itself, silently, forever. -->
                                <video class="vid" src={vurl} autoplay muted loop playsinline use:mediaFeed={card.id}></video>
                            {:else if vurl}
                                <!-- user-hosted media — captions can't
                                     be fabricated for an arbitrary clip -->
                                <!-- svelte-ignore a11y_media_has_caption -->
                                <video
                                    class="vid"
                                    src={vurl}
                                    controls
                                    playsinline
                                    use:mediaFeed={card.id}
                                    onplay={() => {
                                        if (vp && !vmSeen(vmKey(vp.data))) {
                                            vmMarkSeen(vmKey(vp.data));
                                            crd.vmTick++;
                                        }
                                    }}
                                ></video>
                            {:else}
                                <div class="vidempty">no clip yet</div>
                            {/if}
                            <div class="vidbar">
                                <span class="vidtag">
                                    {#if isVmCard(card.text)}<UiIcon name="tape" />{:else if isMsgCard(card.text)}<UiIcon name="mail" />{/if}
                                    {videoCaption(card.text) || 'video'}
                                </span>
                                {#if isMsgCard(card.text) && vp && vmIsNew(vp.data)}
                                    <span class="vidnew">new</span>
                                {/if}
                                {#if msgCapId(card.text)}
                                    <span class="capref">{msgCapId(card.text)}</span>
                                {/if}
                                {#if cardEditing(card.id)}
                                    <button
                                        class="audiobtn rec"
                                        class:on={crd.videoRec?.id === card.id}
                                        title="record camera+mic into this card"
                                        onpointerdown={(e) => { e.stopPropagation(); if (e.button === 0) void videoCardRecord(card); }}
                                    >{crd.videoRec?.id === card.id ? '⏹' : '⏺'}</button>
                                {/if}
                                {#if isVmCard(card.text) && !net.libraryReadOnly && !crd.videoRec && replyAllowed(card)}
                                    <button
                                        class="vidreply"
                                        title="record a video message back — lands on this page for the owner"
                                        onpointerdown={(e) => { e.stopPropagation(); if (e.button === 0) void videoReply(card); }}
                                    ><UiIcon name="mail" /> reply</button>
                                {/if}
                            </div>
                        </div>
                    {:else if card.kind === 'image'}
                        <!-- A named raster: the frame shows the image,
                             `game::sprite(name)` draws it. An
                             `image-url` card fetches its bytes once,
                             then carries them inline. -->
                        <div
                            class="imageframe"
                            title={`image '${imageName(card.text) || 'image'}'`}
                            style:opacity={cardOpacity(card) < 1 ? cardOpacity(card) : undefined}
                            use:ensureImage={card}
                        >
                            {#if imageSrc(card.text)}
                                {#if card.crop}
                                    <!-- A crop window: the img stretches
                                         past the frame so only the
                                         window's pixels show. -->
                                    {@const cw = Math.max(card.crop[2] - card.crop[0], 1e-4)}
                                    {@const ch = Math.max(card.crop[3] - card.crop[1], 1e-4)}
                                    <img
                                        class="cardimg crop"
                                        src={imageSrc(card.text)}
                                        alt={imageName(card.text)}
                                        draggable="false"
                                        onpointerdown={(e) => pressThrough(e, ui.phoneFlow, onPointerDown)}
                                        style="width:{100 / cw}%;height:{100 / ch}%;left:{(-card.crop[0] / cw) * 100}%;top:{(-card.crop[1] / ch) * 100}%"
                                    />
                                {:else}
                                    <img class="cardimg" src={imageSrc(card.text)} alt={imageName(card.text)} draggable="false" onpointerdown={(e) => pressThrough(e, ui.phoneFlow, onPointerDown)} />
                                {/if}
                            {:else if imageHeldHost(card.text)}
                                <!-- remote media waits for a click (see
                                     "remote media consent") -->
                                <button
                                    class="imgheld"
                                    title="this image loads from another site — loading it tells that site you're viewing"
                                    onpointerdown={(e) => e.stopPropagation()}
                                    onclick={(e) => {
                                        e.stopPropagation();
                                        loadHeldImage(card);
                                    }}><UiIcon name="image" /> load image from {imageHeldHost(card.text)}</button
                                >
                            {:else if genPrompt(card.text)}
                                <!-- A prompt waiting to bake — the kick
                                     already fired on view for own pages;
                                     this is the retry/manual path and
                                     the visitor's consent gate. -->
                                <button
                                    class="imgheld gencap"
                                    title={app.diffUp
                                        ? `gen: ${genPrompt(card.text)} — runs on this machine's diffuser`
                                        : `gen: ${genPrompt(card.text)} — no diffuser at /__diff (npm run diff)`}
                                    onpointerdown={(e) => e.stopPropagation()}
                                    onclick={(e) => {
                                        e.stopPropagation();
                                        kickGen(card, true);
                                    }}>{genPending.has(card.id) ? '…' : '✨'} {imageName(card.text) || 'generate'}</button
                                >
                            {:else}
                                <span class="imagecap">image-name-here</span>
                            {/if}
                            {#if !cardEditing(card.id)}
                                <span class="imagetag">{imageName(card.text)}</span>
                                {#if genPrompt(card.text) && imagePayload(card.text)}
                                    <button
                                        class="genregen"
                                        title={`↻ re-roll — ${genPrompt(card.text)}`}
                                        onpointerdown={(e) => e.stopPropagation()}
                                        onclick={(e) => {
                                            e.stopPropagation();
                                            regenGen(card);
                                        }}>{genPending.has(card.id) ? '…' : '↻'}</button
                                    >
                                {/if}
                                {#each [cardReceipt(card.text)] as rc}{#if rc}<span class="receipt imgreceipt" title={rc.head}
                                            >{rc.line}</span
                                        >{/if}{/each}
                                {#if samCards.has(card.id)}
                                    <!-- Point-prompt mode: the overlay
                                         shows mask + clicks, the hit
                                         layer turns clicks into image
                                         coords (shift/right = exclude). -->
                                    <canvas class="samoverlay" use:samOverlay={{ card, tick: crd.samTick }}></canvas>
                                    <div
                                        class="samhit"
                                        title="click: segment · shift/right-click: exclude"
                                        onpointerdown={(e) => samClick(card, e)}
                                        oncontextmenu={(e) => e.preventDefault()}
                                    ></div>
                                    <div class="samctl">
                                        {#if samCards.get(card.id)?.mask}
                                            <button
                                                class="sambtn"
                                                title="bake the mask into a transparent '<name>-cut' image card"
                                                onpointerdown={(e) => e.stopPropagation()}
                                                onclick={(e) => {
                                                    e.stopPropagation();
                                                    void samBake(card);
                                                }}><UiIcon name="copy" /> cut</button
                                            >
                                        {/if}
                                        {#if samCards.get(card.id)?.pts.length}
                                            <button
                                                class="sambtn"
                                                title="undo the last prompt point"
                                                onpointerdown={(e) => e.stopPropagation()}
                                                onclick={(e) => {
                                                    e.stopPropagation();
                                                    samUndo(card);
                                                }}>↺</button
                                            >
                                        {/if}
                                        <button
                                            class="sambtn"
                                            title="leave segment mode"
                                            onpointerdown={(e) => e.stopPropagation()}
                                            onclick={(e) => {
                                                e.stopPropagation();
                                                samToggle(card);
                                            }}>×</button
                                        >
                                        <span class="samstat">
                                            {samCards.get(card.id)?.busy
                                                ? sam.phase === 'loading'
                                                    ? sam.detail || 'loading…'
                                                    : '…'
                                                : samCards.get(card.id)?.err ||
                                                  (samCards.get(card.id)?.pts.length ? '' : 'click the image')}
                                        </span>
                                    </div>
                                {:else if imageSrc(card.text)}
                                    <button
                                        class="samtag"
                                        title="✂ segment — click points, bake a cutout sprite"
                                        onpointerdown={(e) => e.stopPropagation()}
                                        onclick={(e) => {
                                            e.stopPropagation();
                                            samToggle(card);
                                        }}>✂</button
                                    >
                                {/if}
                            {/if}
                        </div>
                        {#if cardEditing(card.id)}
                            <!-- outside .imageframe: its overflow:hidden
                                 clips the -24px-overhang name input -->
                            <input
                                class="imagename"
                                value={imageName(card.text)}
                                placeholder="image-name-here"
                                spellcheck="false"
                                oninput={(e) => renameImageCard(card.id, e.currentTarget.value)}
                                onpointerdown={(e) => e.stopPropagation()}
                            />
                            <input
                                class="imagename genprompt"
                                value={genPrompt(card.text) ?? ''}
                                placeholder="gen prompt — empty = plain image card"
                                spellcheck="false"
                                oninput={(e) => genPromptEdit(card, e.currentTarget.value)}
                                onpointerdown={(e) => e.stopPropagation()}
                            />
                            <!-- svelte-ignore a11y_no_static_element_interactions -->
                            <div
                                class="spritegrip imagegrip"
                                title="drag to resize"
                                onpointerdown={(e) => spriteGripDown(e, card.id)}
                                onpointermove={spriteGripMove}
                                onpointerup={spriteGripUp}
                                onpointercancel={spriteGripUp}
                            ></div>
                        {/if}
                    {:else if card.kind === 'plate'}
                        <!-- Pixels are on the canvas — a raster layer
                             under the ink, pasted from the payload. The
                             overlay keeps a frame so edit mode can still
                             move, resize, hide or pull it back up. -->
                        <div class="plateframe">
                            {#if app.gpuReduced && imageSrc(card.text)}
                                <!-- Reduced mode: the pixels never reach
                                     a raster layer, so the payload shows
                                     like an image card would. The inner
                                     frame clips — plateframe itself
                                     can't, its edit-mode name input
                                     overhangs the top. -->
                                <div class="degplate" style:opacity={cardOpacity(card) < 1 ? cardOpacity(card) : undefined}>
                                {#if card.crop}
                                    {@const cw = Math.max(card.crop[2] - card.crop[0], 1e-4)}
                                    {@const ch = Math.max(card.crop[3] - card.crop[1], 1e-4)}
                                    <img
                                        class="cardimg crop"
                                        src={imageSrc(card.text)}
                                        alt={imageName(card.text)}
                                        draggable="false"
                                        onpointerdown={(e) => pressThrough(e, ui.phoneFlow, onPointerDown)}
                                        style="width:{100 / cw}%;height:{100 / ch}%;left:{(-card.crop[0] / cw) * 100}%;top:{(-card.crop[1] / ch) * 100}%"
                                    />
                                {:else}
                                    <img class="cardimg" src={imageSrc(card.text)} alt={imageName(card.text)} draggable="false" onpointerdown={(e) => pressThrough(e, ui.phoneFlow, onPointerDown)} />
                                {/if}
                                </div>
                            {/if}
                            {#if cardEditing(card.id)}
                                <input
                                    class="imagename"
                                    value={imageName(card.text)}
                                    placeholder="image-name-here"
                                    spellcheck="false"
                                    oninput={(e) => renameImageCard(card.id, e.currentTarget.value)}
                                    onpointerdown={(e) => e.stopPropagation()}
                                />
                                <!-- svelte-ignore a11y_no_static_element_interactions -->
                                <div
                                    class="spritegrip imagegrip"
                                    title="drag to resize"
                                    onpointerdown={(e) => spriteGripDown(e, card.id)}
                                    onpointermove={spriteGripMove}
                                    onpointerup={spriteGripUp}
                                    onpointercancel={spriteGripUp}
                                ></div>
                            {:else}
                                <span class="imagetag">▤ {imageName(card.text)}</span>
                            {/if}
                        </div>
                    {:else if card.kind === 'portal'}
                        <!-- A map into another page. The picture's input
                             capabilities are declared in the card text;
                             the target tag is the only walk-through. -->
                        {@const target = portalTarget(card.text)}
                        {@const isLive = portalLive(card.text)}
                        {@const isPlay = isLive && portalPlay(card.text)}
                        {@const hasLinks = !isLive && portalLinksOn(card.text)}
                        <div
                            class="portalframe lens"
                            class:play={isPlay}
                            class:linked={hasLinks}
                            role="group"
                            aria-label={`portal map of ${target || 'an unnamed page'}`}
                            title={`portal map → ${target || 'page-name-here'}`}
                        >
                            {#if isLive}
                                <!-- `live` runs its target. `play` makes
                                     this canvas the declared input lease. -->
                                <canvas class="portalimg" use:livePortalCanvas={card}></canvas>
                            {:else if crd.portalBmp[card.id] instanceof ImageBitmap}
                                <canvas class="portalimg" use:portalPaint={crd.portalBmp[card.id]}></canvas>
                                {#if hasLinks && crd.portalBake[card.id]}
                                    {@const bake = crd.portalBake[card.id]!}
                                    {@const fit = portalFit(card.w, pageCardH(card), bake)}
                                    {#each bake.links as l}
                                        <a
                                            class="portallink"
                                            href={l.dest.startsWith('lit-page:') ? pageUrl(l.dest.slice(9)) : safeHref(l.dest)}
                                            rel="noopener noreferrer"
                                            aria-label={l.label || (l.dest.startsWith('lit-page:') ? l.dest.slice(9) : l.dest)}
                                            title={l.dest.startsWith('lit-page:') ? l.dest.slice(9) : l.dest}
                                            style="left:{fit.dx + (l.x - bake.box.x0) * fit.k}px;top:{fit.dy +
                                                (l.y - bake.box.y0) * fit.k}px;width:{Math.max(6, l.w * fit.k)}px;height:{Math.max(4, l.h * fit.k)}px"
                                            onpointerdown={(e) => e.stopPropagation()}
                                            onclick={(e) => {
                                                if (!plainClick(e)) return;
                                                e.preventDefault();
                                                followDest(l.dest);
                                            }}
                                        ></a>
                                    {/each}
                                {/if}
                            {:else}
                                <span class="imagecap">
                                    {crd.portalBmp[card.id] === 'loading'
                                        ? 'baking…'
                                        : `portal → ${target || 'page-name-here'} · not resolved here`}
                                </span>
                            {/if}
                            {#if !cardEditing(card.id)}
                                <button
                                    class="portaltag"
                                    title={`open '${target}'`}
                                    aria-label={`open portal target ${target}`}
                                    onpointerdown={(e) => e.stopPropagation()}
                                    onclick={(e) => {
                                        e.stopPropagation();
                                        if (target) void openPageNamed(target);
                                    }}
                                ><UiIcon name="copy" /> {target}</button>
                                {#if target}
                                    <button
                                        class="portaltag portal-snapshot-action"
                                        onpointerdown={(e) => e.stopPropagation()}
                                        onclick={(e) => {
                                            e.stopPropagation();
                                            void m.snapshotPortal(card);
                                        }}
                                    >Snapshot portal</button>
                                {/if}
                                <span class="portalhint">
                                    {isPlay ? 'click to play' : isLive ? 'live map' : hasLinks ? 'links on' : 'map · inert'}
                                </span>
                                {#if isPlay}<span class="portalhint playing">playing · esc releases</span>{/if}
                            {/if}
                        </div>
                        {#if cardEditing(card.id)}
                            <!-- outside .portalframe: its overflow:hidden
                                 clips the -24px-overhang name input -->
                            <input
                                class="imagename"
                                value={portalTarget(card.text)}
                                placeholder="page-name-here"
                                spellcheck="false"
                                oninput={(e) => {
                                    renameImageCard(card.id, e.currentTarget.value);
                                    schedulePortals();
                                }}
                                onpointerdown={(e) => e.stopPropagation()}
                            />
                            <!-- svelte-ignore a11y_no_static_element_interactions -->
                            <div
                                class="spritegrip imagegrip"
                                title="drag to resize the portal window (crop is on the target page — ◉ cameras)"
                                onpointerdown={(e) => spriteGripDown(e, card.id)}
                                onpointermove={spriteGripMove}
                                onpointerup={spriteGripUp}
                                onpointercancel={spriteGripUp}
                            ></div>
                        {/if}
                    {:else if card.kind === 'data'}
                        <!-- A named table pasted onto the page: first
                             line the name, the rest CSV. Draw mode shows
                             it as an editable grid (DataGrid); `data("name")`
                             hands the frame to code and `from` clauses. -->
                        {#if srcView(card)}
                            <div class="card-editor" use:cmCard={card.id}></div>
                        {:else}
                            {@const pv = csvPreview(dataCsv(card.text))}
                            {@const remote = dataCardUrl(card.text) ?? zarrCardRef(card.text)}
                            {@const dd = cardDensity(card)}
                            <div
                                class="dataview"
                                class:doc={inPaged(card)}
                                class:dgeall={ide.depDataAll.has(card.id)}
                                class:densitysummary={dd?.variant === 'summary'}
                                class:densitytoken={dd?.variant === 'token'}
                                data-density-variant={dd?.variant}
                                use:ensureData={card}
                            >
                                {#if dd?.variant === 'token'}
                                    {@const dims = m.dataDimsText(card.text)}
                                    <div class="densitytokenface" title="{dd.reason}">▦ {dataName(card.text) || 'table'} <span>{dims.rows}×{dims.cols}</span></div>
                                {/if}
                                <!-- svelte-ignore a11y_no_static_element_interactions -->
                                <div
                                    class="dataname"
                                    title="data card — drag to move, double-click to rename"
                                    onpointerenter={() => void depHoverConst(dataName(card.text))}
                                    onpointerleave={() => void depHoverConst(null)}
                                    onpointerdown={(e) => {
                                        // buttons keep their click
                                        if ((e.target as HTMLElement).closest('button')) return;
                                        // a second press inside ~400ms is a double-click:
                                        // open the rename instead of re-arming the drag
                                        const t = e.timeStamp;
                                        if (crd.dataNameTap && crd.dataNameTap.id === card.id && t - crd.dataNameTap.t < 400) {
                                            crd.dataNameTap = null;
                                            e.preventDefault();
                                            crd.dataNameEdit = { id: card.id, val: dataName(card.text) };
                                            return;
                                        }
                                        crd.dataNameTap = { id: card.id, t };
                                        // flow-owned rows move with their container
                                        if (!app.cards.some((k) => k.kind === 'container' && cardInside(card, k)))
                                            cardDragStart(e, card.id);
                                    }}
                                    onpointermove={cardDragMove}
                                    onpointerup={cardDragEnd}
                                    onpointercancel={cardDragEnd}
                                >{#if crd.dataNameEdit?.id === card.id}<input
                                            class="datanameedit"
                                            bind:value={crd.dataNameEdit.val}
                                            use:focusSel
                                            spellcheck="false"
                                            onpointerdown={(e) => e.stopPropagation()}
                                            onkeydown={(e) => {
                                                e.stopPropagation();
                                                if (e.key === 'Enter') commitDataName(card);
                                                else if (e.key === 'Escape') {
                                                    e.preventDefault();
                                                    crd.dataNameEdit = null;
                                                }
                                            }}
                                            onblur={() => commitDataName(card)}
                                        />{:else}<span class="datanametxt"
                                            >▦ {dataName(card.text) || 'name-this-table'}</span
                                        ><span class="databtns"
                                            >{#if remote}<button
                                                    class="databtn"
                                                    title="refetch {remote.url}"
                                                    onclick={() => void refetchData(card, true)}
                                                    >{dataFetching[card.id] ? '…' : '↻'}</button
                                                >{/if}<button
                                                class="databtn"
                                                title="load a .csv/.tsv file into this table"
                                                onclick={() => dataLoadClick(card.id)}>⤒</button
                                            ><button
                                                class="databtn dataexpand"
                                                title={vp.cardZoom === card.id
                                                    ? 'back to the page — esc also backs out'
                                                    : 'expand — fullscreen the table (esc backs out)'}
                                                onclick={() => toggleCardZoom(card.id)}>{vp.cardZoom === card.id ? 'Close' : 'Expand'} ⤢</button
                                            >{#if pv && !streamSrc(card.text)}<button
                                                    class="databtn"
                                                    title="query builder — pick columns, filters and a sort; emit a query card"
                                                    onclick={(e) => openDataQuery(e, card)}>ƒ</button
                                                >{/if}</span
                                        >{/if}</div>
                                {#if dd?.variant === 'token'}
                                    <span class="densityvoid" aria-hidden="true"></span>
                                {:else if dd?.variant === 'summary'}
                                    {@const sumCap = 2 + Math.round((dd?.value ?? 0) * 5)}
                                    {@const sum = csvPreview(dataCsv(card.text), Math.max(3, Math.min(6, sumCap)))}
                                    <div class="densitysumtable" title={dd.reason}>
                                        <div class="densitysumhead">▦ {dataName(card.text) || 'table'} · {m.dataDimsText(card.text).rows} rows</div>
                                        {#if sum}
                                            <table>
                                                <tbody>
                                                    {#each sum.rows as row, ri (ri)}
                                                        <tr>{#each row as cell, ci (ci)}{#if ri === 0}<th>{cell}</th>{:else}<td>{cell}</td>{/if}{/each}</tr>
                                                    {/each}
                                                </tbody>
                                            </table>
                                        {/if}
                                        {#if sum?.dropped}<div class="densitymore">+{sum.dropped} rows in the table</div>{/if}
                                    </div>
                                {:else if streamSrc(card.text)}
                                    <!-- r[impl data.stream.card] a streaming card: the rows
                                         stay in the Rust table; the grid draws a window -->
                                    {#await import('./StreamGrid.svelte') then { default: StreamGrid }}
                                        <StreamGrid
                                            src={streamSrc(card.text) ?? ''}
                                            name={dataName(card.text)}
                                            asks={streamAsks(card.text)}
                                            doc={inPaged(card)}
                                            onask={(q) => tableAsk(card.id, q)}
                                        />
                                    {/await}
                                {:else if remote}
                                    {@const body = dataPayload(card.text).trim()}
                                    {@const rc = cardReceipt(card.text)}
                                    {@const zmeta = zarrMetaOf(card.text)}
                                    <!-- a remote table shows the
                                         envelope's shape + a head of
                                         the body, not a grid -->
                                    <div class="dataurl" title={remote.url}>⤓ {remote.url}</div>
                                    {#if 'path' in remote}
                                        <!-- a zarr card: array path, slice and the array's shape/dtype -->
                                        <div class="dataurl" title="zarr v3 array">⬡ {remote.path}{remote.slice ? ` ${remote.slice}` : ''}{zmeta ? ` · ${zmeta}` : ''}</div>
                                    {/if}
                                    {#if rc}
                                        <!-- the fetch's WARC receipt (docs/warc.md) — hover for the record -->
                                        <div class="receipt" title={rc.head}>{rc.line}</div>
                                    {/if}
                                    {#if body}
                                        <pre class="datajson">{jsonPreview(body)}</pre>
                                    {:else}
                                        <div class="datahint">{dataFetching[card.id] ? 'fetching…' : 'fetch pending'}</div>
                                    {/if}
                                {:else if pv}
                                    {@const tm = parseTable(card.text)}
                                    {@const storeHdr = tm.segs.length
                                        ? (card.text.replace(/\r\n?/g, '\n').split('\n')[1 + tm.segs.length] ?? '')
                                        : ''}
                                    <!-- long and thin — or short and wide:
                                         lay it on its side, one column per row -->
                                    {#await import('./DataGrid.svelte') then { default: DataGrid }}
                                        <DataGrid
                                            csv={dataCsv(card.text)}
                                            name={card.text.split('\n')[0].trim()}
                                            transposed={inPaged(card) &&
                                                ((pv.rows.length > 7 &&
                                                    pv.rows[0].length <= 4 &&
                                                    !pv.dropped &&
                                                    pv.rows.every((r) => r.every((c) => c.length <= 16))) ||
                                                    (pv.rows[0].length > 6 &&
                                                        pv.rows[0].length > pv.rows.length &&
                                                        pv.rows.every((r) => r.every((c) => c.length <= 16))))}
                                            doc={inPaged(card)}
                                            hi={ide.depDataHi.get(card.id)}
                                            oncolhover={(f) => depHoverDataCol(card.id, f)}
                                            oncommit={(csv) => dataCardWrite(card.id, csv)}
                                            segs={tm.segs.length ? tm.segs : undefined}
                                            segRows={sealedRows}
                                            segSep={tm.segs.length ? tableSep(storeHdr) : ','}
                                            primeSegs={(tokens) =>
                                                Promise.all(
                                                    tokens.map((t) =>
                                                        loadSegRows(t, tableSep(storeHdr), undefined, undefined, 'grid'),
                                                    ),
                                                ).then(() => {})}
                                            oncompact={() => void compactDataCard(card.id)}
                                        />
                                    {/await}
                                    {@const errs = rt.tableErrs[card.id] ?? {}}
                                    {@const answers = rt.tableAnswers[card.id] ?? {}}
                                    <!-- r[impl data.table.asks] the question lines
                                         under the rows, each with its answer -->
                                    <div class="tableasks">
                                        {#each rt.tableNotes.filter((n) => n.cardId === card.id && n.askLine < 0) as n, ni (`${ni}:${n.msg}`)}
                                            <div class="asknote">⚠ {n.msg}</div>
                                        {/each}
                                        {#if errs[-1]}<div class="asknote">⚠ {errs[-1]}</div>{/if}
                                        {#if tm.segs.length}
                                            <!-- 📒/table-store/grid: the grid above pages the
                                                 segments in itself; this just says what they are -->
                                            <div class="asknote">⬡ {tm.segs.length} segment{tm.segs.length === 1 ? '' : 's'} sealed in page blobs — the dimmed rows above, read-only</div>
                                        {/if}
                                        {#each tm.asks as a (a.line)}
                                            {@const note = rt.tableNotes.find((n) => n.cardId === card.id && n.askLine === a.line)}
                                            <div class="ask">
                                                <span class="askq">{a.text}</span>
                                                {#if note || errs[a.line]}
                                                    <span class="aska err">⚠ {note?.msg ?? errs[a.line]}</span>
                                                {:else if rt.tableGroups[card.id]?.[a.line]}
                                                    {@const g = rt.tableGroups[card.id][a.line]}
                                                    <!-- beside its question, like any answer;
                                                         wraps under it in a narrow card -->
                                                    <div class="askgroupwrap">
                                                        <table class="askgroup">
                                                            <tbody>
                                                                {#each g.rows as [k, v] (k)}
                                                                    <tr><td>{k}</td><td class="num">{v}{g.unit ? ` ${g.unit}` : ''}</td></tr>
                                                                {/each}
                                                            </tbody>
                                                        </table>
                                                    </div>
                                                {:else}
                                                    <span class="aska">{answers[a.line] !== undefined ? `= ${answers[a.line]}` : '…'}</span>
                                                {/if}
                                            </div>
                                        {/each}
                                        <input
                                            class="askin"
                                            placeholder={tm.asks.length ? 'ask another…' : `ask: sum(${tm.cols.find((c) => c.unit)?.name ?? tm.cols.at(-1)?.name ?? 'qty'}) · total = a * b · x where y > 3 · sum(y) by x`}
                                            spellcheck="false"
                                            onpointerdown={(e) => e.stopPropagation()}
                                            onkeydown={(e) => {
                                                e.stopPropagation();
                                                const el = e.currentTarget as HTMLInputElement;
                                                if (e.key === 'Enter' && el.value.trim()) {
                                                    tableAsk(card.id, el.value.trim());
                                                    el.value = '';
                                                } else if (e.key === 'Escape') el.blur();
                                            }}
                                        />
                                    </div>
                                {:else}
                                    <div class="datahint">type a header line, then a line per row — spaces, tabs or commas; <code>qty (lb)</code> gives a column its unit. A blank line, then questions: <code>sum(qty)</code>. Or paste a spreadsheet range right on top.</div>
                                {/if}
                            </div>
                        {/if}
                    {:else if card.kind === 'sheet'}
                        <!-- A worksheet: first line names it (other
                             sheets reach it as 'name'!A1, code as
                             data("name")), the rest is a sparse
                             `A1\traw` map. Draw mode is the live grid;
                             edit mode exposes the map as text. -->
                        {#if srcView(card)}
                            <div class="card-editor" use:cmCard={card.id}></div>
                        {:else}
                            <div class="sheetview">
                                <!-- svelte-ignore a11y_no_static_element_interactions -->
                                <div
                                    class="dataname"
                                    title="worksheet — drag to move"
                                    onpointerdown={(e) => {
                                        if ((e.target as HTMLElement).closest('button,input')) return;
                                        if (!app.cards.some((k) => k.kind === 'container' && cardInside(card, k)))
                                            cardDragStart(e, card.id);
                                    }}
                                    onpointermove={cardDragMove}
                                    onpointerup={cardDragEnd}
                                    onpointercancel={cardDragEnd}
                                ><span class="datanametxt">▤ {sheetNameOf(card.text)}</span><span class="datasheettag">'{sheetNameOf(card.text)}'!A1 · data("{sheetNameOf(card.text)}")</span><span
                                        class="databtns"
                                        ><button
                                            class="databtn"
                                            title={vp.cardZoom === card.id
                                                ? 'back to the page — esc also backs out'
                                                : 'expand — fullscreen the sheet (esc backs out)'}
                                            onclick={() => toggleCardZoom(card.id)}>⤢</button
                                        ></span
                                    ></div>
                                {#if crd.sheetEval}
                                    {#await import('./SheetCard.svelte') then { default: SheetCard }}
                                        <SheetCard {card} ev={crd.sheetEval} tabs={crd.sheetTabs} />
                                    {/await}
                                {:else}
                                    <div class="datahint">sheet not evaluated</div>
                                {/if}
                            </div>
                        {/if}
                    {:else if card.kind === 'chart'}
                        <!-- The card IS the chart: the generated fn's
                             prims render as inline SVG (crisp at any
                             DPI, moves with the card). Double-click the
                             chart to reveal the spec; `◧` goes back. -->
                        {#if rt.chartEditId === card.id}
                            <!-- svelte-ignore a11y_no_static_element_interactions -->
                            <div class="chartcap" ondblclick={() => (rt.chartEditId = null)}>
                                ◧ spec — <button class="chartdone" onclick={() => (rt.chartEditId = null)}>done</button>
                            </div>
                            <div class="card-editor" use:cmCard={card.id}></div>
                        {:else}
                            {@const scene = rt.chartScenes.get(card.id)}
                            {@const cd = cardDensity(card)}
                            {#if cd?.variant === 'token'}
                                {@const cm = m.chartMetaText(card.text)}
                                <div class="densitytokenface charttoken" data-density-variant={cd.variant} title={cd.reason}>◧ {cm.title} <span>{cm.mark}</span></div>
                            {:else}
                            <!-- svelte-ignore a11y_no_static_element_interactions, a11y_mouse_events_have_key_events -->
                            <div
                                class="chartview"
                                class:densitysummary={cd?.variant === 'summary'}
                                data-density-variant={cd?.variant}
                                data-card={card.id}
                                onmouseover={(e) => chartOver(card.id, e)}
                                onmouseleave={() => void depHoverChart(null)}
                                title="double-click to edit the spec"
                                ondblclick={() => (rt.chartEditId = card.id)}
                            >
                                {#if scene?.error}
                                    <div class="charterr">◧ {scene.error}</div>
                                {:else if scene?.prims.length}
                                    {@const ud = uchartData(scene.prims)}
                                    {@const nat = ud ? null : primsToSvg(scene.prims, 1000)}
                                    {@const own = rt.chartDraft?.id === card.id ? rt.chartDraft.pct : chartSizeOf(card.text)}
                                    {@const shown = own ?? Math.min(100, Math.round(((ud ? 460 : (nat?.w ?? 0)) * OUT_SCALE * 100) / (card.w - 4)))}
                                    {@const chartW = ui.phoneFlow ? Math.max(220, Math.min(ui.flowColPx - 4, ((card.w - 4) * shown) / 100)) : ((card.w - 4) * shown) / 100}
                                    <div class="chartfig" style:width="{chartW}px">
                                        {#if ud}
                                            <div use:uchart={{ d: ud, w: chartW, theme: ui.theme }}></div>
                                        {:else if nat}
                                            {@html nat.svg.replace(/ width="[^"]*" height="[^"]*"/, '')}
                                        {/if}
                                        {#if cd?.variant !== 'summary'}
                                            <div
                                                class="chartgrip"
                                                role="slider"
                                                tabindex="-1"
                                                aria-label="chart width"
                                                aria-valuenow={shown}
                                                title="drag to resize — {shown}% of the column"
                                                onpointerdown={(e) => chartGripDown(e, card, shown)}
                                                onpointermove={chartGripMove}
                                                onpointerup={chartGripUp}
                                                onpointercancel={chartGripUp}
                                                ondblclick={(e) => e.stopPropagation()}
                                            >◢</div>
                                        {/if}
                                    </div>
                                {:else}
                                    <!-- Skeleton at the stored bounds —
                                         the scene lands into the same
                                         footprint it rendered at, so the
                                         page doesn't jump when it arrives. -->
                                    {@const skw = chartSizeOf(card.text) ?? 100}
                                    <div
                                        class="chartfig chartskel"
                                        style:width="{((card.w - 4) * skw) / 100}px"
                                        style:height="{card.h || 160}px"
                                    >
                                        <span aria-hidden="true">◧</span>
                                    </div>
                                {/if}
                            </div>
                            {/if}
                        {/if}
                    {:else if card.kind === 'widget' && !srcView(card)}
                        <!-- A control bound to a `let`: the face of the
                             spec, which is the card's text. Edits land
                             as `= v` rewrites — synced, undoable. Edit
                             mode falls through to the text editor. -->
                        {#await import('./WidgetCard.svelte') then { default: WidgetCard }}
                            <WidgetCard
                                text={widgetText(card)}
                                onwrite={(f, v) => widgetWrite(card.id, f, v)}
                                onsubmit={(s) => widgetSubmitRow(card.id, s)}
                            />
                        {/await}
                    {:else if card.kind === 'chat'}
                        <!-- Ephemeral chat — lines live in `chatLogs`
                             (library traffic, never the doc): synced to
                             subscribers, forgotten on close. -->
                        {#await import('./ChatCard.svelte') then { default: ChatCard }}
                            <ChatCard
                                lines={soc.chatKey ? (chatLogs[soc.chatKey] ?? []) : []}
                                me={net.session?.person ?? ''}
                                nameOf={chatNameOf}
                                onSend={soc.chatKey && net.libraryConnected ? chatSendHere : undefined}
                                hint={soc.chatKey ? 'connect to the host to chat' : 'chat lives on pages that sync'}
                            />
                        {/await}
                    {:else if card.kind === 'prompt'}
                        <!-- Prompt card — ⌘⏎ / local asks the warm model
                             (__mlx) and the exchange lands under ## reply
                             as a persisted transcript; to BB escalates to
                             the agent thread instead. Robot eyes attach
                             a page bake to local asks. -->
                        {#await import('./PromptCard.svelte') then { default: PromptCard }}
                            <PromptCard
                                text={card.text}
                                page={desk.pageName}
                                pageId={desk.pageId}
                                cardId={card.id}
                                eyes={agent.botEyes}
                                bakePage={capturePageBakeJpeg}
                                onwrite={(next) => {
                                    if (!app.doc) return;
                                    const old = card.text ?? '';
                                    if (next === old) return;
                                    app.doc.spliceCard(card.id, 0, old.length, next);
                                    card.text = next;
                                    app.doc.dirty();
                                }}
                            />
                        {/await}
                    {:else if card.kind === 'sponsor'}
                        <!-- A word from our sponsors: the creative is
                             inline, a #sponsors object, or the market's
                             match for this page+slot; whether it renders
                             is the viewer's call (adsprefs — graffiti
                             opt-out, never a doc write). -->
                        {#await import('./SponsorCard.svelte') then { default: SponsorCard }}
                            <SponsorCard text={card.text} sponsors={net.sponsors} page={desk.pageId} />
                        {/await}
                    {:else if card.kind === 'sale'}
                        <!-- For sale: buy escrows the price on the
                             jacks ledger and posts an `order` — the
                             seller delivers, the hold posts or voids. -->
                        {#await import('./SaleCard.svelte') then { default: SaleCard }}
                            <SaleCard text={card.text} sponsors={net.sponsors} />
                        {/await}
                    {:else if card.kind === 'orders'}
                        <!-- The market console as a page: orders for
                             `to:` (or me) with deliver/pay/refund —
                             the escrow loop driven from a card. -->
                        {#await import('./OrdersCard.svelte') then { default: OrdersCard }}
                            <OrdersCard text={card.text} sponsors={net.sponsors} />
                        {/await}
                    {:else if card.kind === 'webkey'}
                        <!-- WebCrypto identity: public key publication,
                             fingerprints, and small sealed messages. -->
                        {#await import('./WebKeyCard.svelte') then { default: WebKeyCard }}
                            <WebKeyCard text={card.text} channels={soc.channels} hub={net.session?.hub ?? null} />
                        {/await}
                    {:else if card.kind === 'venture'}
                        <!-- A legible business arrangement: prose plus
                             shares, with jacks-ledger tx ids recorded. -->
                        {#await import('./VentureCard.svelte') then { default: VentureCard }}
                            <VentureCard
                                text={card.text}
                                hub={net.session?.hub ?? null}
                                onwrite={(next) => {
                                    if (!app.doc) return;
                                    const old = card.text ?? '';
                                    if (next === old) return;
                                    app.doc.spliceCard(card.id, 0, old.length, next);
                                    card.text = next;
                                    app.doc.dirty();
                                }}
                            />
                        {/await}
                    {:else if card.kind === 'spawn'}
                        <!-- Where library visitors land: this rect is fitted
                             to their screen on arrival. -->
                        <div class="spawnframe"><span>⌖ spawn — visitors start here</span></div>
                    {:else if card.kind === 'slide'}
                        <!-- A slide: the frame is the stage, the cards laid
                             inside it are the slide (present.ts). The header
                             edits in place; the frame never eats the pointer. -->
                        {@const sl = parseSlide(card.text)}
                        {@const sn = deck.slideList.findIndex((f) => f.id === card.id) + 1}
                        <div class="slideframe" class:current={!!deck.present && deck.slideList[deck.present.i]?.id === card.id}>
                            {#if cardEditing(card.id) && !deck.present}
                                <textarea
                                    class="slidetext"
                                    value={card.text}
                                    placeholder={'title\nbuild · cut\nnotes:\nwhat to say'}
                                    spellcheck="false"
                                    oninput={(e) => setSlideText(card.id, e.currentTarget.value)}
                                    onkeydown={(e) => {
                                        if (e.key === 'Escape') e.currentTarget.blur();
                                        e.stopPropagation();
                                    }}
                                    onpointerdown={(e) => e.stopPropagation()}
                                ></textarea>
                            {:else}
                                <span class="slidecap">{sn ? `${sn} · ` : ''}{sl.title || 'slide'}{sl.build ? ' · build' : ''}</span>
                            {/if}
                        </div>
                    {:else if card.kind === 'game'}
                        <!-- The live game's home on the sheet: while a
                             session runs, the LittleJS canvas docks over
                             this rect (the element itself — no bake, no
                             added latency). The frame marks the spot. -->
                        <div class="gameframe" class:live={game.gameOn}>
                            {#if !game.gameOn}
                                <span class="gamecap"><UiIcon name="play" /> game — the display docks into this frame while it runs</span>
                            {/if}
                            {#if cardEditing(card.id)}
                                <!-- svelte-ignore a11y_no_static_element_interactions -->
                                <div
                                    class="spritegrip imagegrip"
                                    title="drag to resize the game's dock"
                                    onpointerdown={(e) => spriteGripDown(e, card.id)}
                                    onpointermove={spriteGripMove}
                                    onpointerup={spriteGripUp}
                                    onpointercancel={spriteGripUp}
                                ></div>
                            {/if}
                        </div>
                    {:else if card.kind === 'sim'}
                        <!-- The fuzz hunt on the sheet: a worker sweeps
                             seeds through seeded random input on the
                             current `use game` source, and every
                             interesting end-state — a fault, an early
                             exit, a screen nothing else drew — lands
                             as a tile. Typing re-hunts; the old tiles
                             stand until fresh evidence replaces them.
                             A tile's ▶ replays its recorded input
                             through the time panel. -->
                        {#if srcView(card)}
                            <!-- The spec is plain lines: `seeds 512`,
                                 `ticks 240`, `keys ←→wasd`. A doc edit
                                 re-parses and re-hunts on the next
                                 refresh — same path as a code card. -->
                            <div class="card-editor" use:cmCard={card.id}></div>
                        {:else}
                            {@const sv = sweepView(card)}
                            {@const sel = simSelRun(card)}
                            <div class="simframe">
                                <div class="simhead">
                                    <span class="simtag">sim</span>
                                    {#if !sim.simRun.has(card.id)}
                                        <!-- Hunts are opt-in — a campaign
                                             holds worker lanes busy for as
                                             long as it runs. -->
                                        <button
                                            class="simbut"
                                            title="run the hunt on dedicated workers"
                                            onpointerdown={(e) => e.stopPropagation()}
                                            onclick={() => simToggle(card)}
                                            ><UiIcon name="play" /> hunt</button
                                        >
                                        <span class="simstat simdim">hunts a `use game` page with seeded input</span>
                                    {:else if sv?.error}
                                        <span class="simfail">{sv.error}</span>
                                    {:else if sv}
                                        <span class="simstat">{sv.done}/{parseSweepConf(card.text).seeds}</span>
                                        {#if sv.fails}<span class="simstat simfail">{sv.fails} fault</span>{/if}
                                        {#if sv.done0}<span class="simstat">{sv.done0} ended</span>{/if}
                                        {#if sv.dups}<span class="simstat simdim">{sv.dups} dup</span>{/if}
                                        <span class="simstat simdim">{sv.exhausted ? 'settled' : 'hunting…'}</span>
                                    {:else}
                                        <span class="simstat simdim">starting…</span>
                                    {/if}
                                    {#if sim.simRun.has(card.id)}
                                        <button
                                            class="simbut"
                                            title="stop the hunt — frees the worker lanes"
                                            onpointerdown={(e) => e.stopPropagation()}
                                            onclick={() => simToggle(card)}
                                            >■</button
                                        >
                                    {/if}
                                </div>
                                {#if sv}
                                    <!-- The coverage strip — one square
                                         per seed, green clean / red
                                         fault / amber early-exit / grey
                                         still pending. Clicking a kept
                                         seed selects its tile. -->
                                    <div class="simstrip">
                                        {#each { length: sv.marks.length } as _, s (s)}
                                            {@const mark = sv.marks[s]}
                                            <button
                                                class="simmark"
                                                class:mok={mark === 1}
                                                class:mfail={mark === 2}
                                                class:mexit={mark === 3}
                                                tabindex="-1"
                                                title={mark === 2
                                                    ? `seed ${s} — faulted`
                                                    : mark === 3
                                                      ? `seed ${s} — ended early`
                                                      : mark === 1
                                                        ? `seed ${s} — clean`
                                                        : `seed ${s} — pending`}
                                                onpointerdown={(e) => e.stopPropagation()}
                                                onclick={() => {
                                                    if (mark)
                                                        sim.simSel =
                                                            sim.simSel === `${sv.key}·${s}`
                                                                ? null
                                                                : `${sv.key}·${s}`;
                                                }}
                                            ></button>
                                        {/each}
                                    </div>
                                {/if}
                                {#if sim.simRun.has(card.id) && parseSweepConf(card.text).explore}
                                    <!-- The directed search: coverage-
                                         instrumented A*/beam over input
                                         tapes. DAL badges summarize the
                                         report (C branch, B + statement
                                         and coupling, A + MC/DC); the
                                         bars are the measures; ▶ replays
                                         a found fault or target. -->
                                    {@const ex = sv?.cov}
                                    <div class="covrow">
                                        <span class="simtag">explore</span>
                                        {#if sv?.covError}
                                            <span class="simfail">{sv.covError}</span>
                                        {:else if ex}
                                            {#each dalBadges(ex.report.summary) as b (b.level)}
                                                <span class="dal" class:ok={b.ok} title={b.tip}>DAL {b.level}</span>
                                            {/each}
                                            {#each [['stmt', ex.report.summary.stmt], ['branch', ex.report.summary.branch], ['MC/DC', ex.report.summary.mcdc], ['coupling', { hit: ex.report.summary.control.hit + ex.report.summary.data.hit, total: ex.report.summary.control.total + ex.report.summary.data.total }]] as const as [name, r] (name)}
                                                <span class="covbar" title={`${name} ${r.hit}/${r.total}`}>
                                                    <span class="covfill" style:width={`${pct(r)}%`}></span>
                                                    <span class="covlabel">{name} {pct(r)}%</span>
                                                </span>
                                            {/each}
                                            <span class="simstat simdim" title={ex.report.decisions.filter((d: { conds: unknown[] }) => d.conds.length > 1).map(mcdcTable).join('\n\n')}>
                                                {ex.states} states · {ex.expanded} segs
                                            </span>
                                            {#each ex.found && !ex.found.error ? [ex.found] : [] as w (w.item)}
                                                <button class="simbut" title={`reached ${w.item} — ${w.tape.length} actions`} onclick={() => void playWitness(w)}><UiIcon name="play" /> target</button>
                                            {/each}
                                            {#each ex.faults.slice(0, 3) as w, i (i)}
                                                <button class="simbut simfail" title={w.error ?? w.item} onclick={() => void playWitness(w)}><UiIcon name="play" /> {w.item}</button>
                                            {/each}
                                        {/if}
                                        {#if sv?.covBusy}<span class="simstat simdim">searching…</span>{/if}
                                    </div>
                                {/if}
                                {#if sim.simRun.has(card.id) && parseSweepConf(card.text).fuzz}
                                    <!-- The AFL++ campaign — chunked on
                                         the sweep worker, resumable across
                                         heap recycles. The bars/badge set
                                         mirror explore's but the numbers
                                         climb continuously; ▶ replays a
                                         find's tape (kind-badged). -->
                                    {@const fz = sv?.fz}
                                    <div class="covrow">
                                        <span class="simtag">fuzz</span>
                                        {#if fz?.error}
                                            <span class="simfail">{fz.error}</span>
                                        {:else if fz}
                                            {#if fz.report}
                                                {#each dalBadges(fz.report.summary) as b (b.level)}
                                                    <span class="dal" class:ok={b.ok} title={b.tip}>DAL {b.level}</span>
                                                {/each}
                                                {#each [['stmt', fz.report.summary.stmt], ['branch', fz.report.summary.branch], ['MC/DC', fz.report.summary.mcdc], ['coupling', { hit: fz.report.summary.control.hit + fz.report.summary.data.hit, total: fz.report.summary.control.total + fz.report.summary.data.total }]] as const as [name, r] (name)}
                                                    <span class="covbar" title={`${name} ${r.hit}/${r.total}`}>
                                                        <span class="covfill" style:width={`${pct(r)}%`}></span>
                                                        <span class="covlabel">{name} {pct(r)}%</span>
                                                    </span>
                                                {/each}
                                            {/if}
                                            <span class="simstat simdim" title="candidate evals · coverage items · state signatures · maxmap slots">
                                                {fz.evals} evals · {fz.items} items · {fz.states} states{#if fz.slots} · {fz.slots} slots{/if}
                                            </span>
                                            {#each fz.faults.slice(0, 3) as w, i (i)}
                                                <button class="simbut simfail" title={w.error ?? w.item} onclick={() => void playFuzzFind(card, w)}><UiIcon name="play" /> {w.item}</button>
                                            {/each}
                                            {#each fz.finds.filter((f: { kind: string }) => f.kind !== 'fault').slice(-4) as w, i (i)}
                                                <button class="simbut" title={`${w.kind}: ${w.item} — ${w.simtape?.length ?? w.tape.length} ${w.simtape ? 'lines' : 'actions'}`} onclick={() => void playFuzzFind(card, w)}><UiIcon name="play" /> {w.item}</button>
                                            {/each}
                                            {#if fz.done}<span class="simstat simdim">budget spent</span>{/if}
                                        {/if}
                                        {#if fz?.busy && !fz?.done}<span class="simstat simdim">fuzzing…</span>{/if}
                                    </div>
                                {/if}
                                {#if sv?.watch.length}
                                    <!-- Every path the search walks,
                                         live — commit trails, archive
                                         dots, find rings. The map is
                                         the solver's own card space:
                                         `card <x> <y>` lines pick the
                                         axes. Shared by `explore` and
                                         the `fuzz` campaign. -->
                                    <canvas class="simwatch" use:watchCv={sv.watch}></canvas>
                                {/if}
                                <div class="simgrid">
                                    {#if sv}
                                        {#each [...sv.runs].sort(simTileRank) as r (r.seed)}
                                            <button
                                                class="simtile"
                                                class:fail={!!r.error}
                                                class:early={!r.error && r.finished}
                                                class:sel={sim.simSel === `${sv.key}·${r.seed}`}
                                                title={r.error
                                                    ? `seed ${r.seed} — fault: ${r.error.split('\n')[0]}`
                                                    : r.finished
                                                      ? `seed ${r.seed} — ended after ${r.ticks}f`
                                                      : `seed ${r.seed} — novel state after ${r.ticks}f`}
                                                onpointerdown={(e) => e.stopPropagation()}
                                                onclick={() =>
                                                    (sim.simSel =
                                                        sim.simSel === `${sv.key}·${r.seed}`
                                                            ? null
                                                            : `${sv.key}·${r.seed}`)}
                                                ondblclick={(e) => {
                                                    e.stopPropagation();
                                                    sim.simSel = `${sv.key}·${r.seed}`;
                                                    void playSweepRun(card, r);
                                                }}
                                            >
                                                {#if r.detail}{@html simTileSvg(r)}{/if}
                                                <span class="simseed">
                                                    {#if r.error}✕{:else if r.finished}◼{/if}
                                                    {r.seed}
                                                </span>
                                            </button>
                                        {/each}
                                    {/if}
                                    {#if sv?.fz}
                                        <!-- The campaign's finds as
                                             tiles — kind glyph + tape
                                             length; ▶ replays like any
                                             witness. The title carries
                                             a ready `seed` line:
                                             paste it to re-fuzz from
                                             this tape. -->
                                        {#each [...sv.fz.faults, ...sv.fz.finds.filter((f: { kind: string }) => f.kind !== 'fault')].slice(-16) as w, i (`fz${i}`)}
                                            <button
                                                class="simtile fz"
                                                class:fail={w.kind === 'fault'}
                                                title={w.simtape?.length
                                                    ? `${w.kind}: ${w.item} — ${w.simtape.length} schedule lines\n▶ pins it as a // simtape card`
                                                    : `${w.kind}: ${w.item} — ${w.tape.length} actions\nseed it again: seed ${w.tape.join(',')}`}
                                                onpointerdown={(e) => e.stopPropagation()}
                                                onclick={() => void playFuzzFind(card, w)}
                                            >
                                                <span class="fzkind">{fzGlyph(w.kind)}</span>
                                                <span class="simseed">{w.kind} · {w.simtape?.length ?? w.tape.length}{w.simtape ? 'l' : 'a'}</span>
                                            </button>
                                        {/each}
                                    {/if}
                                    {#if !sv?.runs.length}
                                        <span class="simempty">
                                            {sv?.error ? 'the source needs to compile first' : 'warming up…'}
                                        </span>
                                    {/if}
                                </div>
                                {#if sel?.detail}
                                    {@const selKey = `${sv!.key}·${sel.seed}`}
                                    {@const shot = sim.simShot?.sel === selKey ? sim.simShot.shot : null}
                                    <div class="simdetail">
                                        <span class="simstat">
                                            seed {sel.seed} · {sel.ticks}f{#if sel.error}
                                                · <span class="simfail">{sel.error.split('\n')[0]}</span>
                                            {:else if sel.finished}· ended early{/if}
                                        </span>
                                        {#if !sel.detail.tape?.length}
                                            <!-- Slim tile — the archive
                                                 is rebuilding on the
                                                 worker right now. -->
                                            <span class="simstat simdim">rebuilding…</span>
                                        {/if}
                                        <span class="sp"></span>
                                        <button
                                            class="simbut"
                                            title="replay this run's recorded input on the time panel — against the current source"
                                            onclick={() => void playSweepRun(card, sel)}
                                        ><UiIcon name="play" /> replay</button>
                                        {#if sel.error || sel.finished}
                                            <button
                                                class="simbut"
                                                title="greedy line-deletion shrink → a minimal sim::replay witness, copied to the clipboard"
                                                onclick={() => void shrinkSweepRun(card, sel)}
                                            >shrink</button>
                                        {/if}
                                        <button
                                            class="simbut"
                                            title="pin this run as a `// tape` card on the page"
                                            onclick={() => void pinSweepRun(card, sel)}
                                        >pin tape</button>
                                        <button
                                            class="simbut"
                                            title="copy the run's schedule as a sim::replay snippet"
                                            onclick={() => void copySweepTape(card, sel)}
                                        >copy tape</button>
                                    </div>
                                    <!-- The schedule as lanes — one row
                                         per node, deliveries crossing as
                                         arrows, partitions/crashes/holds
                                         shaded, the raise pinned red.
                                         The white line is the playhead. -->
                                    {#if sel.detail.tape?.length}
                                        {@const at =
                                            sim.simShot?.sel === selKey ? sim.simShot.pos : sel.ticks}
                                        <div class="simlanes">{@html lanesSvg(sel.detail.tape, card.w - 20, { at, failAt: sel.error ? sel.ticks : undefined })}</div>
                                    {/if}
                                    <!-- The tape scrubber: drag back
                                         through the run's schedule and
                                         the worker replays to that
                                         tick — every node's frame at
                                         that point, off-thread. -->
                                    <div class="simscrub">
                                        <input
                                            type="range"
                                            min={0}
                                            max={sel.ticks}
                                            value={sim.simShot?.sel === selKey ? sim.simShot.pos : sel.ticks}
                                            onpointerdown={(e) => e.stopPropagation()}
                                            oninput={(e) =>
                                                simScrubTo(card, sel, Number(e.currentTarget.value))}
                                        />
                                        <span class="simstat simdim">
                                            {shot ? `${shot.tick}` : sim.simShot?.sel === selKey ? sim.simShot.pos : sel.ticks}t
                                        </span>
                                        {#if shot}
                                            {#each simShotSvgs(shot) as svg, i (i)}
                                                <div class="simnode" title={shot.labels[i] ?? `node ${i}`}>
                                                    {@html svg}
                                                </div>
                                            {/each}
                                            {#if shot.error}
                                                <span class="simfail">{shot.error.split('\n')[0]}</span>
                                            {/if}
                                        {/if}
                                    </div>
                                {/if}
                            </div>
                        {/if}
                    {:else if card.kind === 'container'}
                        <!-- A flowing region: children are ordinary
                             cards stacked by `reflowContainers` — this
                             frame is only the visible group + title. -->
                        <div class="ctframe" class:paged={card.text.startsWith('¶paged')}>
                            {#if card.text.startsWith('¶paged')}
                                <!-- pages are the frame -->
                            {:else if cardEditing(card.id)}
                                <input
                                    class="cttitle"
                                    value={card.text}
                                    placeholder="section"
                                    spellcheck="false"
                                    oninput={(e) => renameSpriteCard(card.id, e.currentTarget.value)}
                                    onpointerdown={(e) => e.stopPropagation()}
                                />
                            {:else if card.text.trim()}
                                <div class="cttitle ctstatic">{card.text}</div>
                            {/if}
                        </div>
                    {:else if isSimtapeCard(card) && !srcView(card)}
                        <!-- A pinned schedule — `sim::tape` lines under
                             a `// simtape` head. Lanes draw the tape
                             verbatim; the scrubber replays it against
                             the current source, so the witness stays
                             honest as the code moves. -->
                        {@const tl = simtapeLines(card.text)}
                        {@const tlLanes = tl.length ? parseLanes(tl) : null}
                        {@const stSel = `st·${card.id}`}
                        {@const stShot = sim.simShot?.sel === stSel ? sim.simShot.shot : null}
                        {@const stAt = sim.simShot?.sel === stSel ? sim.simShot.pos : (tlLanes?.ticks ?? 0)}
                        <div class="simframe">
                            <div class="simhead">
                                <span class="simtag">simtape</span>
                                {#if tlLanes}
                                    <span class="simstat">{tlLanes.ticks}t · {tlLanes.nodes} node{tlLanes.nodes === 1 ? '' : 's'}</span>
                                    <span class="simstat simdim">{card.text.split('\n')[0].replace(/^\/\/ simtape\s*—?\s*/, '')}</span>
                                {:else}
                                    <span class="simstat simdim">no tape lines</span>
                                {/if}
                            </div>
                            {#if tlLanes}
                                <div class="simlanes">{@html lanesSvg(tl, card.w - 20, { at: stAt })}</div>
                                <div class="simscrub">
                                    <input
                                        type="range"
                                        min={0}
                                        max={tlLanes.ticks}
                                        value={stAt}
                                        onpointerdown={(e) => e.stopPropagation()}
                                        oninput={(e) =>
                                            simtapeScrubTo(card, tl, Number(e.currentTarget.value))}
                                    />
                                    <span class="simstat simdim">{stShot ? stShot.tick : stAt}t</span>
                                    {#if stShot}
                                        {#each simShotSvgs(stShot) as svg, i (i)}
                                            <div class="simnode" title={stShot.labels[i] ?? `node ${i}`}>
                                                {@html svg}
                                            </div>
                                        {/each}
                                        {#if stShot.error}
                                            <span class="simfail">{stShot.error.split('\n')[0]}</span>
                                        {/if}
                                    {/if}
                                </div>
                            {/if}
                        </div>
                    {:else if card.kind === 'notary' && !srcView(card)}
                        <!-- Ohio RON session work: the rendered control writes
                             only through the state machine, so refusal and
                             restart are page logic rather than advice. -->
                        {#await import('./NotaryCard.svelte') then { default: NotaryCard }}
                            <NotaryCard card={card} />
                        {/await}
                    {:else if card.kind === 'printproj' && !srcView(card)}
                        <!-- The live print projection: template edits and
                             reading-matter edits invalidate the typeset
                             pages directly. -->
                        {#await import('./PrintProjCard.svelte') then { default: PrintProjCard }}
                            <PrintProjCard card={card} />
                        {/await}
                    {:else if card.kind === 'vision' && !srcView(card)}
                        <!-- General local vision: one image or camera frame
                             becomes rows the rest of the page can compute on.
                             The pixels do not leave the device. -->
                        {#await import('./VisionCard.svelte') then { default: VisionCard }}
                            <VisionCard {card} />
                        {/await}
                    {:else if card.kind === 'livecards' && !srcView(card)}
                        <!-- The printed-card table: fiducials in the camera
                             stream become card pose, flip events and sound. -->
                        {#await import('./CameraMarkersCard.svelte') then { default: CameraMarkersCard }}
                            <CameraMarkersCard page={app.doc?.name() ?? ''} />
                        {/await}
                    {:else if card.kind === 'metrics' && !srcView(card)}
                        <!-- Internal operational truth. The card polls the
                             worker/game registries in memory; it never writes
                             measurements back into the document. -->
                        {#await import('./health/MetricsCard.svelte') then { default: MetricsCard }}
                            <MetricsCard card={card} />
                        {/await}
                    {:else if isComicKind(card.kind)}
                        <!-- Comic lettering: the balloon is a shape, but
                             its words are the same editable typeset bake.
                             Editing keeps the balloon and puts the prose
                             editor, in the balloon's comic skin, inside it. -->
                        {#await import('./ComicCard.svelte') then { default: ComicCard }}
                            {#if srcView(card)}
                                <ComicCard card={card} bmp={rt.proseBmp[card.id]} error={rt.proseErr[card.id]} readMode={ui.readMode}>
                                    <div class="card-editor" use:cmCard={card.id}></div>
                                </ComicCard>
                            {:else}
                                <ComicCard card={card} bmp={rt.proseBmp[card.id]} error={rt.proseErr[card.id]} readMode={ui.readMode} />
                            {/if}
                        {/await}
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
                                    use:textLayer={{ svg: rt.proseBmp[card.id].svg ?? '', sr: rt.proseBmp[card.id].sr ?? '', on: ui.readMode }}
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
                                        href={pageUrl(l.dest.slice(9))}
                                        title={l.dest.slice(9)}
                                        style:left="{l.x}px"
                                        style:top="{l.y}px"
                                        style:width="{l.w}px"
                                        style:height="{l.h}px"
                                        onpointerdown={(e) => e.stopPropagation()}
                                        onclick={(e) => {
                                            if (!plainClick(e)) return;
                                            e.preventDefault();
                                            void openPageNamed(l.dest.slice(9));
                                        }}
                                    ></a>
                                {:else}
                                    <a
                                        class="proselink"
                                        aria-label={l.label || undefined}
                                        href={safeHref(l.dest)}
                                        target="_blank"
                                        rel="noopener noreferrer"
                                        title={l.dest}
                                        style:left="{l.x}px"
                                        style:top="{l.y}px"
                                        style:width="{l.w}px"
                                        style:height="{l.h}px"
                                        onpointerdown={(e) => e.stopPropagation()}
                                    ></a>
                                {/if}
                            {/each}
                        {:else}
                            <!-- A failed (or empty) typeset must still
                                 show the source — an errored prose card
                                 that hid its text could only be fixed
                                 blind. -->
                            <div class="prosefail">
                                {#if rt.proseErr[card.id]}
                                    <!-- miette-style: what happened, help, ▸ details (src/diag.ts) -->
                                    <DiagLine raw={rt.proseErr[card.id]} />
                                {/if}
                                <pre class="proseraw">{card.text}</pre>
                            </div>
                        {/if}
                    {:else if (card.kind === 'markdown' || card.kind === 'md') && !srcView(card)}
                        <!-- Markdown rendered to real DOM — edit mode
                             falls through to the shared editor. `md` is
                             the market's own kind (app.market-md): same
                             renderer, same mention links. -->
                        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions, a11y_no_noninteractive_element_interactions -->
                        <div
                            class="mdcard"
                            role="document"
                            onpointerdown={(e) => {
                                e.stopPropagation();
                                bookTouch(e);
                            }}
                            onclick={mdCardClick}
                        >
                            {@html mdHtml(card.text)}
                        </div>
                    {:else if card.kind === 'repl'}
                        <!-- A scratch Mimas session on the eval worker.
                             `card.text` is the committed inputs, one per
                             line — everything below `>` is replayed
                             output. -->
                        <div class="replframe" use:replMount={card}>
                            <div class="repllog">
                                {#each crd.replLogs.get(card.id) ?? [] as line, li (li)}
                                    {#if line.input}<div class="replin">&gt; {line.input}</div>{/if}
                                    {#if line.out}<pre class="replout">{line.out}</pre>{/if}
                                    {#if line.err}<pre class="replerr">{line.err}</pre>{/if}
                                {/each}
                            </div>
                            <div class="replprompt">
                                <span class="replgt">&gt;</span>
                                <textarea
                                    class="replinput"
                                    rows="1"
                                    placeholder="a scratch session — try some Nina"
                                    spellcheck="false"
                                    onpointerdown={(e) => e.stopPropagation()}
                                    onkeydown={(e) => replInputKey(e, card)}
                                    oninput={(e) => {
                                        const inp = e.currentTarget;
                                        inp.style.height = 'auto';
                                        inp.style.height = `${inp.scrollHeight}px`;
                                        replCompletions(card, inp, true);
                                    }}
                                    onblur={() => {
                                        if (crd.replComp?.id === card.id) crd.replComp = null;
                                    }}
                                ></textarea>
                                {#if crd.replComp?.id === card.id && crd.replComp.opts.length}
                                    <div class="replcomp" role="presentation" onpointerdown={(e) => e.stopPropagation()}>
                                        {#each crd.replComp.opts as o, oi (o.label)}
                                            <!-- svelte-ignore a11y_no_static_element_interactions -->
                                            <div
                                                class="replcompopt"
                                                class:sel={oi === crd.replComp.sel}
                                                onmousedown={(e) => {
                                                    e.preventDefault();
                                                    crd.replComp = { ...crd.replComp!, sel: oi };
                                                    const inp = cardEls
                                                        .get(card.id)
                                                        ?.querySelector<HTMLTextAreaElement>('.replinput');
                                                    if (inp) replCompAccept(inp);
                                                }}
                                            >
                                                {o.label}{#if o.detail}<span class="replcompdet"
                                                        >{o.detail}</span
                                                    >{/if}
                                            </div>
                                        {/each}
                                    </div>
                                {/if}
                            </div>
                        </div>
                    {:else if card.kind === 'tty'}
                        {#await import('./TtyCard.svelte') then { default: TtyCard }}
                            <TtyCard {card} />
                        {/await}
                    {:else if card.kind === 'shell'}
                        <!-- An embedded nushell session on the eval
                             worker: `ls`/`open`/`cards`/`hash`/`go`
                             read the bookshelf; the full filter/format
                             verb set pipes over them. `card.text` is the
                             committed inputs, like `repl`. -->
                        <div class="replframe shellframe" use:shellMount={card}>
                            <div class="repllog">
                                {#each crd.shellLogs.get(card.id) ?? [] as line, li (li)}
                                    {#if line.input}<div class="replin shellin">❯ {line.input}</div>{/if}
                                    {#if line.out}<pre class="replout">{@render ansi(line.out)}</pre>{/if}
                                    {#if line.err}<pre class="replerr">{@render ansi(line.err)}</pre>{/if}
                                    {#if line.fx}<pre class="replout">{@render ansi(line.fx)}</pre>{/if}
                                {/each}
                                {#each crd.shellWatches.get(card.id) ?? [] as w (w.src)}
                                    <!-- `watch` pipelines pinned under the log —
                                         re-evaled on every doc change. -->
                                    <div class="replin shellin shellwatch">⟳ {w.src}</div>
                                    {#if w.out}<pre class="replout">{@render ansi(w.out)}</pre>{/if}
                                    {#if w.err}<pre class="replerr">{@render ansi(w.err)}</pre>{/if}
                                {/each}
                            </div>
                            <div class="replprompt">
                                <span class="replgt shellgt">❯</span>
                                <textarea
                                    class="replinput"
                                    rows="1"
                                    placeholder="nushell over My pages — try ls"
                                    spellcheck="false"
                                    onpointerdown={(e) => e.stopPropagation()}
                                    onkeydown={(e) => shellInputKey(e, card)}
                                    oninput={(e) => {
                                        const inp = e.currentTarget;
                                        inp.style.height = 'auto';
                                        inp.style.height = `${inp.scrollHeight}px`;
                                        void shellCompletions(card, inp, true);
                                    }}
                                    onblur={() => {
                                        if (crd.replComp?.id === card.id) crd.replComp = null;
                                    }}
                                ></textarea>
                                {#if crd.replComp?.id === card.id && crd.replComp.opts.length}
                                    <div class="replcomp" role="presentation" onpointerdown={(e) => e.stopPropagation()}>
                                        {#each crd.replComp.opts as o, oi (o.label)}
                                            <!-- svelte-ignore a11y_no_static_element_interactions -->
                                            <div
                                                class="replcompopt"
                                                class:sel={oi === crd.replComp.sel}
                                                onmousedown={(e) => {
                                                    e.preventDefault();
                                                    crd.replComp = { ...crd.replComp!, sel: oi };
                                                    const inp = cardEls
                                                        .get(card.id)
                                                        ?.querySelector<HTMLTextAreaElement>('.replinput');
                                                    if (inp) replCompAccept(inp);
                                                }}
                                            >
                                                {o.label}{#if o.detail}<span class="replcompdet"
                                                        >{o.detail}</span
                                                    >{/if}
                                            </div>
                                        {/each}
                                    </div>
                                {/if}
                            </div>
                        </div>
                    {:else if card.kind === 'python'}
                        <!-- An embedded RustPython session on the eval
                             worker — plain Python with the frozen
                             stdlib, no bookshelf env or host fx.
                             `card.text` is the committed inputs, like
                             `repl`. -->
                        <div class="replframe shellframe" use:pyMount={card}>
                            <div class="repllog">
                                {#each crd.pyLogs.get(card.id) ?? [] as line, li (li)}
                                    {#if line.input}<div class="replin shellin">&gt;&gt;&gt; {line.input}</div>{/if}
                                    {#if line.out}<pre class="replout">{line.out}</pre>{/if}
                                    {#if line.err}<pre class="replerr">{line.err}</pre>{/if}
                                {/each}
                            </div>
                            <div class="replprompt">
                                <span class="replgt shellgt">&gt;&gt;&gt;</span>
                                <textarea
                                    class="replinput"
                                    rows="1"
                                    placeholder="python — try print('hello')"
                                    spellcheck="false"
                                    onpointerdown={(e) => e.stopPropagation()}
                                    onkeydown={(e) => pyInputKey(e, card)}
                                    oninput={(e) => {
                                        const inp = e.currentTarget;
                                        inp.style.height = 'auto';
                                        inp.style.height = `${inp.scrollHeight}px`;
                                    }}
                                ></textarea>
                            </div>
                        </div>
                    {:else if card.kind === 'model' && !srcView(card)}
                        <!-- A 3D file on the page: the mesh turns slowly
                             on a soft contact shadow — an object sitting
                             on the paper. Drag orbits, the wheel zooms.
                             three.js + the format loader load lazily. -->
                        <div
                            class="modelframe"
                            title={`model '${modelName(card.text) || 'model'}' — drag to orbit`}
                            use:modelMount={{ c: card, tick: crd.modelGenTick }}
                        >
                            {#if !modelPayload(card.text)}
                                {#if modelHeldHost(card.text)}
                                    <!-- remote mesh waits for a click —
                                         same consent gate as images -->
                                    <button
                                        class="imgheld"
                                        title="this model loads from another site — loading it tells that site you're viewing"
                                        onpointerdown={(e) => e.stopPropagation()}
                                        onclick={(e) => {
                                            e.stopPropagation();
                                            loadHeldModel(card);
                                        }}>◆ load model from {modelHeldHost(card.text)}</button
                                    >
                                {:else if scanNames(card.text) !== null}
                                    <!-- A photo set waiting to scan —
                                         the kick already fired on view
                                         for own pages; this is the
                                         retry/manual path and the
                                         visitor's consent gate. -->
                                    <button
                                        class="imgheld gencap"
                                        title={`scan: ${(scanNames(card.text) ?? []).join(' ') || 'every image card'} — runs on a MapAnything companion${scanUrl(card.text) ? ` at ${scanUrl(card.text)}` : ''}`}
                                        onpointerdown={(e) => e.stopPropagation()}
                                        onclick={(e) => {
                                            e.stopPropagation();
                                            kickScan(card, true);
                                        }}>{scanPending.has(card.id) ? crd.scanPhase.get(card.id) || '…' : '◈'} {modelName(card.text) || 'scan'}</button
                                    >
                                {:else}
                                    <span class="modelcap">
                                        {modelCardUrl(card.text)
                                            ? `fetching ${modelName(card.text) || 'model'}…`
                                            : modelGen(card.text)
                                              ? crd.modelGenScenes.get(card.id) instanceof Error
                                                  ? 'gen failed'
                                                  : 'generating…'
                                              : 'model-name-here'}
                                    </span>
                                {/if}
                            {/if}
                            {#if scanNames(card.text) !== null && modelPayload(card.text)}
                                <button
                                    class="genregen scanregen"
                                    title={`↻ re-scan — ${(scanNames(card.text) ?? []).join(' ') || 'every image card'}`}
                                    onpointerdown={(e) => e.stopPropagation()}
                                    onclick={(e) => {
                                        e.stopPropagation();
                                        rescanScan(card);
                                    }}>{scanPending.has(card.id) ? '…' : '↻'}</button
                                >
                            {/if}
                            {#if geoLine(card.text) && modelPayload(card.text)}
                                <!-- It stands in the world at its geo
                                     (spot.world.prop) — take me there. -->
                                <button
                                    class="propgeo"
                                    title="this model stands in the world at its geo — take me there"
                                    onpointerdown={(e) => e.stopPropagation()}
                                    onclick={(e) => {
                                        e.stopPropagation();
                                        const g = geoLine(card.text);
                                        if (g) location.hash = `#/@${g.lat},${g.lon}`;
                                    }}><UiIcon name="globe" /></button
                                >
                            {/if}
                            <span class="modeltag">{modelName(card.text)}</span>
                        </div>
                    {:else if card.kind === 'cad' && !srcView(card)}
                        <!-- A `use cad` part: `cad-gen <expr>` names a
                             Mimas expr evaluating to a `Cad` shape; the
                             turntable mounts its `.mesh()`, `step`
                             downloads `.step()`'s AP214 export. -->
                        <div
                            class="modelframe"
                            title={`cad '${cadName(card.text) || 'part'}' — drag to orbit`}
                            use:modelMount={{ c: card, tick: crd.modelGenTick }}
                        >
                            {#if crd.modelGenScenes.get(card.id) === undefined}
                                <span class="modelcap">generating…</span>
                            {:else if crd.modelGenScenes.get(card.id) instanceof Error}
                                <span class="modelcap">cad failed</span>
                            {/if}
                            <button
                                class="cadstep"
                                title="export STEP AP214"
                                onpointerdown={(e) => e.stopPropagation()}
                                onclick={(e) => {
                                    e.stopPropagation();
                                    void cadDownload(card, 'step');
                                }}>step</button
                            >
                            <button
                                class="cadstep cadstl"
                                title="export ASCII STL"
                                onpointerdown={(e) => e.stopPropagation()}
                                onclick={(e) => {
                                    e.stopPropagation();
                                    void cadDownload(card, 'stl');
                                }}>stl</button
                            >
                            <span class="modeltag">{cadName(card.text) ?? cadFile(card.text) ?? 'cad'}</span>
                        </div>
                    {:else if card.kind === 'geomap' && !srcView(card)}
                        <!-- A geographic document surface: cache-forward
                             raster under honest vector rows, with ink and
                             notes stored in longitude/latitude card props. -->
                        {#await import('./GeoMap.svelte') then { default: GeoMap }}
                            <GeoMap {card} />
                        {/await}
                    {:else if card.kind === 'gem'}
                        <!-- The showcase scene: the old "stack" falls,
                             a jewel of our real technologies turns. -->
                        <div class="gemframe" use:gemMount></div>
                    {:else if card.kind === 'world'}
                        <!-- The page's 3D projection: the sheet hangs as
                             a wall, cards stand as cards, ink bakes into
                             the wall, and strokes drawn in the library land
                             in the doc. three.js renders, rapier sims. -->
                        <div class="worldframe" use:worldMount={card}></div>
                    {:else if card.kind === 'fight'}
                        <!-- The soft-body arena: rapier2d sims two
                             squishy fighters on a canvas; the card text
                             is config (`p1 med`, `p2 large`, `ai off`). -->
                        <div class="fightframe" use:fightMount={card}></div>
                    {:else if card.kind === 'voxel'}
                        <!-- Voxel royale: chunked first-person voxel
                             rendering. Block edits are appended to the
                             card's own text, so page CRDT replication is
                             the multiplayer transport. -->
                        <div class="voxelframe" use:voxelMount={card.id}></div>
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
                    {:else if card.kind === 'glasses' && !srcView(card)}
                        <!-- A sensory peripheral object: the in-Nina
                             mock satisfies the same contract the Android
                             glasses bridge feeds. Live frames are ephemeral;
                             capture stills when they should become document
                             data. -->
                        {#await import('./GlassesCard.svelte') then { default: GlassesCard }}
                            <GlassesCard text={card.text} />
                        {/await}
                    {:else if card.kind === 'js' && !srcView(card)}
                        <!-- A PsychoScript program in a card: `// name` on
                             line 1, sibling `js` cards import by name,
                             `lit` is the host surface. Draw mode shows its
                             `view()` prims; edit mode is the source. -->
                        {#await import('./JsCard.svelte') then { default: JsCard }}
                            <JsCard cardId={card.id} text={card.text} width={card.w} />
                        {/await}
                    {:else if card.kind === 'bot'}
                        <!-- An ambient program: the card is its home and
                             handle — drag it and the bot follows. Its
                             output paints on the shared .botlay overlay
                             (particles, prims), not inside the card. -->
                        {#if srcView(card)}
                            <div class="card-editor" use:cmCard={card.id}></div>
                        {:else}
                            <div
                                class="botchip"
                                class:boterr={botNote(card.id) !== 'bot'}
                                title="ambient bot — a Mimas program always running on this page (edit mode to change it)"
                            >
                                ✳︎ {botNote(card.id)}
                            </div>
                        {/if}
                    {:else if card.kind === 'mcq' && !srcView(card) && parseMcq(card.text)}
                        <!-- A workbook multiple choice: the card's text
                             is the same `question / a) opt / ---- answer`
                             grammar a .memex ```mcq fence holds. A click
                             writes `---- pick` back into the text —
                             synced, undoable — and the card's `check`
                             in the generated tail grades it live. -->
                        {@const m = parseMcq(card.text) as Mcq}
                        <div class="wbmcq">
                            <div class="wbq">{m.question}</div>
                            {#each m.options as o (o.key)}
                                <button
                                    class="wbopt"
                                    class:wbsel={m.pick === o.key}
                                    class:wbright={m.pick === o.key && m.answer.includes(o.key)}
                                    class:wbwrong={m.pick === o.key && !m.answer.includes(o.key)}
                                    onpointerdown={(e) => e.stopPropagation()}
                                    onclick={() => wbWrite(card.id, writePick(card.text, o.key))}
                                    ><span class="wbkey">{o.key}</span>{o.label}</button
                                >
                            {/each}
                            {#if m.pick}
                                <span class="wbgrade" class:wbright={m.answer.includes(m.pick)} class:wbwrong={!m.answer.includes(m.pick)}>
                                    {m.answer.includes(m.pick) ? '✓ right' : '✗ — try again'}
                                </span>
                            {/if}
                        </div>
                    {:else if card.kind === 'answer' && !srcView(card) && parseAnswer(card.text)}
                        <!-- A workbook free-response cell: question, a
                             text box that writes `---- response` into
                             the card, a grade against the `---- answer`
                             key. `---- lines` is the paper's write-in
                             space; the digital box grows with text. -->
                        {@const a = parseAnswer(card.text) as WbAnswer}
                        {@const g = graded(a)}
                        <div class="wbans">
                            {#if a.question}<div class="wbq">{a.question}</div>{/if}
                            <textarea
                                class="wbresp"
                                value={a.response}
                                rows={Math.max(2, a.response.split('\n').length + 1)}
                                placeholder="your answer…"
                                spellcheck="false"
                                oninput={(e) => wbWrite(card.id, writeResponse(card.text, e.currentTarget.value))}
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
                        </div>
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
                        <div class="card-editor" use:cmCard={card.id}></div>
                    {/if}
                    {#if cmds.cardFaults[card.id]}
                        <!-- a handler on this card faulted (HC1 run model) -->
                        <div class="cardfault" title={cmds.cardFaults[card.id]}>⚠ {cmds.cardFaults[card.id]}</div>
                    {/if}
                    {#if card.kind === 'goose'}
                        <!-- What the card compiled to: its kernels as the
                             page's Nina sees them (`Gpu::name(…)`), or
                             how many diagnostics the marks above carry. -->
                        {@const gi = rt.gooseInfo.get(card.id)}
                        <div class="goosebar" class:gooseerr={!!gi?.errors}>
                            {#if !card.text.trim()}
                                goose · write a <code>gpu fn</code>
                            {:else if !gi}
                                goose · compiling…
                            {:else if gi.errors}
                                ⚠ {gi.errors} error{gi.errors === 1 ? '' : 's'} — hover the underlines
                            {:else}
                                {#each gi.kernels as k}
                                    <span class="goosek" title={k.params.map((p) => (p.kind === 'uniform' ? `${p.name}: ${p.type}` : p.kind === 'texture' ? `${p.name}: texture2d @${p.binding}` : `${p.name}: ${p.kind === 'read' ? 'const ' : ''}${p.elem}[:] @${p.binding}`)).join(', ')}
                                        >Gpu::{k.name}({[...(k.dispatch === 'pixels' ? ['width', 'height'] : k.dispatch === 'groups' ? ['groups'] : []), ...k.params.map((p) => p.name)].join(', ')})</span
                                    >
                                {:else}
                                    goose · no <code>gpu fn</code> yet
                                {/each}
                                {#if gi.warnings}<span class="goosew">{gi.warnings} warning{gi.warnings === 1 ? '' : 's'}</span>{/if}
                            {/if}
                        </div>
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
                    {#if card.kind === 'code' && rt.cardPins.get(card.id)?.length}
                        <!-- a document's livelits: the picture a `let` binds,
                             in the flow under its code, still answering to
                             its `Poke` regions -->
                        <div class="cardouts">
                            {#each rt.cardPins.get(card.id) ?? [] as p (p.name)}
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
                    {#if (card.kind === 'code' || card.kind === 'cpp') && rt.cardOuts.get(card.id)?.length}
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
                    {#if (card.kind === 'code' || card.kind === 'cpp') && codeSketchMarks(card.text).length}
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
            <!-- Tape popovers: each dblclicked `// tape` card's own
                 viewer — mini game, timeline + input lanes, its own
                 plot spec — pinned to the page so several sit open and
                 runs can be compared side by side. -->
            {#each play.tapePops as p (p.id)}
                {@const card = app.cards.find((c) => c.id === p.cardId)}
                {@const rep = tpRep(p)}
                <div
                    class="tapepop"
                    style:left="{p.x}px"
                    style:top="{p.y}px"
                    style:width="{TP_W}px"
                >
                    <div
                        class="tphead"
                        role="button"
                        tabindex="-1"
                        onpointerdown={(e) => tpDragStart(e, p)}
                    >
                        <span class="tpname">◉ tape · {p.frames.length}f{card ? '' : ' (card gone)'}</span>
                        <span class="sp"></span>
                        <button class="tpbtn" title="play in the main replay panel" onclick={() => card && void playTape(true, card)}>⟲</button>
                        <button class="tpbtn" title="re-run this tape under the current code" onclick={() => void tpStart(p)}>↻</button>
                        <button class="tpbtn" title="close" onclick={() => tpClose(p)}>✕</button>
                    </div>
                    <canvas
                        class="tpview"
                        width="200"
                        height="150"
                        use:specsPaint={{
                            specs: rep?.prims ?? [],
                            view: [GAME_FIELD.x, GAME_FIELD.y, GAME_FIELD.w, GAME_FIELD.h],
                            tick: rt.specAssetTick,
                        }}
                    ></canvas>
                    <canvas
                        class="tptime"
                        style:height="{TP_RULER_H + 4 + (p.layers.length ? TP_PLOT_H : 0) + p.lanes.length * TP_LANE_H + 4}px"
                        use:tpBind={{ p, v: p.cursor + p.simFed + (p.sel?.[0] ?? 0) + (p.sel?.[1] ?? 0) }}
                        onpointerdown={(e) => tpPointerDown(e, p)}
                        onpointermove={(e) => tpPointerMove(e, p)}
                        onpointerup={() => tpPointerUp(p)}
                        onpointercancel={() => tpPointerUp(p)}
                    ></canvas>
                    <div class="tprow">
                        <button class="tpbtn" title={p.playing ? 'pause' : 'play'} onclick={() => tpTogglePlay(p)}><UiIcon name={p.playing ? 'pause' : 'play'} /></button>
                        <button class="tpbtn" title="playback speed" onclick={() => (p.speed = p.speed >= 4 ? 1 : p.speed * 2)}>×{p.speed}</button>
                        <button class="tpbtn" title="set [ at the playhead" onclick={() => tpSetEdge(p, 'in')}>[</button>
                        <button class="tpbtn" title="set ] at the playhead" onclick={() => tpSetEdge(p, 'out')}>]</button>
                        {#if p.sel}
                            <button class="tpbtn" title={p.hold ? '■ hold at ] — click for ↺ wrap' : '↺ wrap back to [ — click for ■ hold'} onclick={() => (p.hold = !p.hold)}>{p.hold ? '■' : '↺'}</button>
                            <button class="tpbtn" title="clear the bracket" onclick={() => (p.sel = null)}>⊘</button>
                        {/if}
                        <button
                            class="tpbtn"
                            title="feed the whole tape into the cache now"
                            disabled={p.busy || p.done}
                            onclick={() => void tpFeed(p, p.frames.length)}
                        >⤓</button>
                        <span class="tpcur">f{Math.max(0, p.cursor)}{p.simFed < p.frames.length ? ` · ${p.simFed} fed` : ''}</span>
                    </div>
                    <input
                        class="tpplotin"
                        spellcheck="false"
                        placeholder="plot: line(y=w.py) + step(w.score)"
                        title="values over time behind the lanes — saved on this tape card"
                        value={p.spec}
                        onkeydown={(e) => {
                            e.stopPropagation();
                            if (e.key === 'Enter') tpSetSpec(p, e.currentTarget.value);
                        }}
                        onchange={(e) => tpSetSpec(p, e.currentTarget.value)}
                    />
                    {#if p.err}<div class="tperr">{p.err}</div>{/if}
                </div>
            {/each}
            {#if av.camMode}
                <!-- Camera frames: every portal elsewhere pointing into
                     this page. Drag to move, corner grip to crop — the
                     release writes the view line back to the portal. -->
                {#each av.cams as cam, i (`${cam.pageId}:${cam.cardId}`)}
                    <div
                        class="camframe"
                        style:left="{cam.box.x0}px"
                        style:top="{cam.box.y0}px"
                        style:width="{cam.box.x1 - cam.box.x0}px"
                        style:height="{cam.box.y1 - cam.box.y0}px"
                        role="button"
                        tabindex="-1"
                        onpointerdown={(e) => camDown(e, i, false)}
                    >
                        <span class="camtag">◉ {cam.page}</span>
                        <!-- svelte-ignore a11y_no_static_element_interactions -->
                        <div
                            class="camgrip"
                            onpointerdown={(e) => camDown(e, i, true)}
                        ></div>
                    </div>
                {/each}
            {/if}
            {#if ide.peek}
                <!-- Inline callee preview: a draggable panel in plane
                     space; the arrow overlay is drawn in screen space. -->
                <div
                    class="peek"
                    bind:this={ide.peekEl}
                    style:left="{ide.peek.x}px"
                    style:top="{ide.peek.y}px"
                >
                    <div class="peekbar" onpointerdown={peekDrag} role="button" tabindex="-1">
                        <span>fn {ide.peek.name} — peek</span>
                        <button class="barbtn" onclick={() => (ide.peek = null)}>✕</button>
                    </div>
                    <div use:peekPanel={ide.peek}></div>
                </div>
            {/if}
        </div>
        <!-- Ambient bots' shared overlay — `bot` cards' prims and bursts
             paint here in plane coords (botsPaint maps through the view
             affine each tick). Always pointer-transparent. -->
        <canvas class="botlay" bind:this={game.botOverlay}></canvas>
        {#if av.camMode}
            <!-- Screen-space companion to the plane-space frames: every
                 camera + every page that calls or links in. A row opens
                 the owning page. -->
            <div class="inpanel" role="dialog" aria-label="cameras into this page">
                <div class="inhead">
                    <span>◉ into ‘{desk.pageName}’</span>
                    <button class="barbtn" onclick={() => (av.camMode = false)}>✕</button>
                </div>
                {#each av.cams as cam (`${cam.pageId}:${cam.cardId}`)}
                    <button
                        class="inrow"
                        title="a portal on '{cam.page}' frames this page — click to go there"
                        onclick={() => void openPageNamed(cam.page)}
                    >
                        <code>◉ {cam.page}</code>
                        <span class="dim">
                            {Math.round(cam.box.x1 - cam.box.x0)}×{Math.round(cam.box.y1 - cam.box.y0)}
                        </span>
                    </button>
                {/each}
                {#each av.inbound as c, i (`${c.pageId}:${i}`)}
                    <button
                        class="inrow"
                        title="'{c.page}' {c.via === 'link' ? 'links to' : c.via} this page — click to go there"
                        onclick={() => void openPageNamed(c.page)}
                    >
                        <code>{c.via === 'link' ? '↗' : '→'} {c.page}</code>
                        <span class="insnip">{c.line}</span>
                    </button>
                {/each}
                {#if !av.cams.length && !av.inbound.length}
                    <div class="inempty">no portals or callers point here yet</div>
                {/if}
            </div>
        {/if}
        {#if crd.spriteDrag}
            <div
                class="lasso sprite-band"
                style="left:{Math.min(crd.spriteDrag.x0, crd.spriteDrag.x1)}px;top:{Math.min(
                    crd.spriteDrag.y0,
                    crd.spriteDrag.y1,
                )}px;width:{Math.abs(crd.spriteDrag.x1 - crd.spriteDrag.x0)}px;height:{Math.abs(
                    crd.spriteDrag.y1 - crd.spriteDrag.y0,
                )}px"
            ></div>
        {/if}
        {#if gest.paintDrag?.tool === 'gradient'}
            <svg class="gradguide" aria-hidden="true">
                <line x1={gest.paintDrag.ox0} y1={gest.paintDrag.oy0} x2={gest.paintDrag.ox1} y2={gest.paintDrag.oy1} />
                <circle cx={gest.paintDrag.ox0} cy={gest.paintDrag.oy0} r="5" style:fill={pen.inkCss} />
                <circle cx={gest.paintDrag.ox1} cy={gest.paintDrag.oy1} r="5" class:fade={!pen.gradEnd} style:fill={pen.gradEnd ? `rgb(${to255(displayColor(pen.gradEnd)).slice(0, 3).join(' ')})` : 'transparent'} />
            </svg>
        {/if}
        {#if gest.colorDrop}
            <div class="cdropdot" style="left:{gest.colorDrop.x}px;top:{gest.colorDrop.y}px;background:{pen.inkCss}">
                {#if gest.colorDrop.tol !== null}<span>tolerance {gest.colorDrop.tol}</span>{/if}
            </div>
        {/if}
        {#if gest.lasso}
            <div
                class="lasso"
                style="left:{Math.min(gest.lasso.x0, gest.lasso.x1)}px;top:{Math.min(
                    gest.lasso.y0,
                    gest.lasso.y1,
                )}px;width:{Math.abs(gest.lasso.x1 - gest.lasso.x0)}px;height:{Math.abs(
                    gest.lasso.y1 - gest.lasso.y0,
                )}px"
            ></div>
        {/if}
        {#each cardGeoUi.snapGuides.x as gx (gx)}
            <div class="snapline v" style="left:{planeToCss(gx, 0)[0]}px"></div>
        {/each}
        {#each cardGeoUi.snapGuides.y as gy (gy)}
            <div class="snapline h" style="top:{planeToCss(0, gy)[1]}px"></div>
        {/each}
        {#if lyr.xfSel}
            <!-- The transform selection: Canva's frame + eight handles
                 in canvas CSS px. Scale mode resizes the contents with
                 the frame; crop mode slides the window over them —
                 the dimmed bars are what falls outside the window, and
                 a cropped image's ghost shows what could come back. -->
            {@const sel = lyr.xfSel}
            {@const [px0, py0] = planeToCss(Math.min(sel.box[0], sel.box[2]), Math.min(sel.box[1], sel.box[3]))}
            {@const [px1, py1] = planeToCss(Math.max(sel.box[0], sel.box[2]), Math.max(sel.box[1], sel.box[3]))}
            {@const [bx0, by0] = planeToCss(Math.min(sel.base[0], sel.base[2]), Math.min(sel.base[1], sel.base[3]))}
            {@const [bx1, by1] = planeToCss(Math.max(sel.base[0], sel.base[2]), Math.max(sel.base[1], sel.base[3]))}
            {#if sel.mode === 'crop'}
                {@const ghost = sel.kind === 'card' ? app.cards.find((c) => c.id === sel.id) : null}
                {#if ghost && imageSrc(ghost.text) && (bx1 - bx0 > px1 - px0 + 0.5 || by1 - by0 > py1 - py0 + 0.5)}
                    <img
                        class="xfghost"
                        src={imageSrc(ghost.text)}
                        alt=""
                        draggable="false"
                        style="left:{bx0}px;top:{by0}px;width:{bx1 - bx0}px;height:{by1 - by0}px"
                    />
                {/if}
                {#each xfScrimRects(sel) as r}
                    <div class="xfscrim" style="left:{r[0]}px;top:{r[1]}px;width:{r[2]}px;height:{r[3]}px"></div>
                {/each}
            {/if}
            <div
                class="xfbox"
                class:crop={sel.mode === 'crop'}
                style="left:{px0}px;top:{py0}px;width:{Math.max(px1 - px0, 2)}px;height:{Math.max(py1 - py0, 2)}px"
            ></div>
            {@const selCard = sel.kind === 'card' ? app.cards.find((c) => c.id === sel.id) : null}
            {@const selFluid = !!selCard && cardFluid(selCard)}
            {@const selXf = !!selCard && !!(selCard.m || selCard.rot)}
            <!-- Fluid kinds: corners scale the contents (the affine),
                 e/w reflow the width — n/s have no job (the renderer
                 owns the height), and under a transform edges are
                 ambiguous so corners alone remain. -->
            {#each XF_HANDLES.filter(
                (h) =>
                    !(
                        selFluid &&
                        sel.mode === 'scale' &&
                        (h.id === 'n' ||
                            h.id === 's' ||
                            (selXf && (h.id === 'e' || h.id === 'w')))
                    ),
            ) as h (h.id)}
                {@const [hx, hy] = planeToCss(
                    sel.box[0] + (sel.box[2] - sel.box[0]) * h.x,
                    sel.box[1] + (sel.box[3] - sel.box[1]) * h.y,
                )}
                <!-- svelte-ignore a11y_no_static_element_interactions -->
                <div
                    class="xfh"
                    class:crop={sel.mode === 'crop'}
                    data-h={h.id}
                    style="left:{hx}px;top:{hy}px;cursor:{h.cur}"
                    title={sel.mode === 'crop'
                        ? 'drag — move the window'
                        : selFluid && h.x !== 0.5 && h.y !== 0.5
                          ? 'drag — scale the contents'
                          : 'drag — resize (⇧ frees the ratio)'}
                    onpointerdown={(e) => xfHandleDown(e, h.id)}
                    onpointermove={xfHandleMove}
                    onpointerup={(e) => void xfHandleUp(e)}
                    onpointercancel={(e) => void xfHandleUp(e)}
                ></div>
            {/each}
            <!-- Above the box unless that would slide under the chrome —
                 Canva parks the mode chip inside the frame then. -->
            {@const chipTop = py0 - 34 > 4 ? py0 - 34 : py1 + 10}
            {#if sel.mode === 'scale'}
                <!-- The rotation knob — parked above the frame's top
                     edge (above the chip when it's up there too);
                     Canva-style, touch-sized like the handles. -->
                <!-- svelte-ignore a11y_no_static_element_interactions -->
                <div
                    class="xfrot"
                    title="drag — rotate (rests at 45°)"
                    style="left:{(px0 + px1) / 2}px;top:{chipTop === py0 - 34 ? py0 - 62 : py0 - 30}px"
                    onpointerdown={(e) => xfHandleDown(e, 'rot')}
                ></div>
            {/if}
            <div class="xfchip" style="left:{(px0 + px1) / 2}px;top:{chipTop}px">
                <button
                    class:active={sel.mode === 'scale'}
                    title="scale — contents resize with the frame"
                    onclick={() => { if (sel.mode !== 'scale') sel.mode = 'scale'; }}
                >⤢</button>
                {#if xfCropable(sel)}
                    <button
                        class:active={sel.mode === 'crop'}
                        title="crop — the window moves, contents stay (double-click the frame toggles too)"
                        onclick={() => { if (sel.mode !== 'crop') sel.mode = 'crop'; }}
                    >⬚</button>
                {/if}
                <button title="deselect" onclick={() => (lyr.xfSel = null)}>✕</button>
            </div>
        {/if}
        {#if cardGeoUi.xfTip}
            <!-- The drag readout — dims/position/angle at the cursor,
                 not the status line (wrap-local css px). -->
            <div class="xftip" style="left:{cardGeoUi.xfTip!.x}px;top:{cardGeoUi.xfTip!.y}px">{cardGeoUi.xfTip!.text}</div>
        {/if}
        {#if crd.cardSel.length >= 2 && !ui.editLocked}
            <!-- The align bar — ad-hoc group ops parked top-center.
                 Edges/mids pin the collective extreme; distribute evens
                 centers and needs three. -->
            <div class="alignbar">
                <span class="alcount">{crd.cardSel.length}▤</span>
                {#each ['l', 'cx', 'r', 't', 'cy', 'b'] as op (op)}
                    <button
                        class="albtn"
                        title={AL_TITLES[op]}
                        onclick={() => alignCards(op as 'l' | 'cx' | 'r' | 't' | 'cy' | 'b')}
                    >{@render alIco(op)}</button>
                {/each}
                {#if crd.cardSel.length >= 3}
                    {#each ['dh', 'dv'] as op (op)}
                        <button
                            class="albtn"
                            title={AL_TITLES[op]}
                            onclick={() => alignCards(op as 'dh' | 'dv')}
                        >{@render alIco(op)}</button>
                    {/each}
                {/if}
                <button class="albtn" title="clear the selection" onclick={() => (crd.cardSel = [])}>✕</button>
            </div>
        {/if}
        {#if lyr.xfDrag?.page || lyr.moveDrag?.page || lyr.moveDrag?.bmp || lyr.selDrag}
            <!-- Live transform preview: the layer's strokes (or a
                 plate's pixels) repainted under the drag's delta while
                 its raster hides — transform handles and move drags
                 share the one canvas. -->
            <canvas class="xfprev" bind:this={lyr.xfPrevCv}></canvas>
        {/if}
        {#if lyr.strokeSel && !lyr.selDrag && app.tool === 'select'}
            <!-- r[impl ink.lasso] The picked strokes' actions, under
                 their box on screen. -->
            {@const at = planeToCss((lyr.strokeSel.box[0] + lyr.strokeSel.box[2]) / 2, lyr.strokeSel.box[3])}
            <div class="selbar" style:left="{at[0]}px" style:top="{at[1] + 14}px">
                <span class="selcount">{lyr.strokeSel.ids.length}</span>
                <button class="barbtn" data-sel="recolor" title="recolour the picked strokes with the pen's colour" onclick={() => void selEdit('recolor')}><span class="selswatch" style:background={pen.inkCss}></span></button>
                <button class="barbtn" data-sel="duplicate" title="duplicate the picked strokes" onclick={() => void selEdit('duplicate')}><UiIcon name="copy" /></button>
                <button class="barbtn" data-sel="delete" title="delete the picked strokes" onclick={() => void selEdit('delete')}><UiIcon name="trash" size={18} /></button>
                <button class="barbtn" title="drop the selection" onclick={() => (lyr.strokeSel = null)}>✕</button>
            </div>
        {/if}
        {#if vp.viewRot !== 0 || vp.viewMirror}
            <!-- r[impl ink.view.turn] The view is turned or mirrored:
                 say so, and offer the way back. -->
            <div class="viewturn">
                <span>{vp.viewMirror ? '⇋ ' : ''}{vp.viewRot !== 0 ? `${Math.round((-vp.viewRot * 180) / Math.PI)}°` : ''}</span>
                <button class="barbtn" data-view="reset" title="turn the view upright and unmirror it" onclick={() => setViewTurn(0, false)}>reset</button>
            </div>
        {/if}
        {#if play.dbgOn}
            <!-- The step-debugger bar: continue/step controls over the
                 page's concat source, a live frame preview when the
                 program draws, and a status line. Gutter clicks set
                 breakpoints; edits re-run the session to here. -->
            <div class="dbgbar">
                <button class="dbgbtn" title="continue to next breakpoint" onclick={dbgContinue}><UiIcon name="play" /></button>
                <button class="dbgbtn" title="step line" onclick={dbgStepLine}>→</button>
                <button class="dbgbtn" title="step out" onclick={dbgStepOut}>↰</button>
                <button class="dbgbtn" title="step one frame (feeds the tape's input)" onclick={dbgStepFrame}>⇥</button>
                <button
                    class="dbgbtn"
                    class:active={sonif.listening}
                    title="listen — steps and frames sound as the sites they run (fn = voice pitched by call depth, match arm = partial)"
                    onclick={() => void listenToggle()}
                >♪</button>
                <button class="dbgbtn" title="stop debugging" onclick={dbgStop}>⏹</button>
                {#if play.dbgSpecs.length}
                    <canvas
                        class="dbgview"
                        width="240"
                        height="180"
                        use:specsPaint={{
                            specs: play.dbgSpecs,
                            view: [GAME_FIELD.x, GAME_FIELD.y, GAME_FIELD.w, GAME_FIELD.h],
                            tick: rt.specAssetTick,
                        }}
                    ></canvas>
                {/if}
                <span class="dbgstatus">{play.dbgStatus}</span>
            </div>
        {/if}

        {#if play.replay}
            {@const rp = play.replay}
            <!-- The tape's time panel — a read-only port of Rerun's:
                 transport row over a time ruler with per-input density
                 lanes, a draggable playhead, and a ⇧-drag loop range.
                 The session replays the tape deterministically — the VM
                 is forward-only, so a backward scrub restarts and
                 re-feeds the prefix. -->
            <div class="rpbar" class:rpfs={game.gameFullscreen}>
                <div class="rpctl">
                    <button class="dbgbtn" title="to tape start" onclick={() => replayJump(0)}>⏮</button>
                    <button class="dbgbtn" title="one frame back" onclick={() => replayStepBy(-1)}>◂</button>
                    <button
                        class="dbgbtn"
                        title={rp.playing ? 'pause' : 'play'}
                        onclick={replayToggle}
                    ><UiIcon name={rp.playing ? 'pause' : 'play'} /></button>
                    <button class="dbgbtn" title="one frame forward" onclick={() => replayStepBy(1)}>▸</button>
                    <button
                        class="dbgbtn"
                        title="to tape end"
                        onclick={() => replayJump(rp.frames.length - 1)}
                    >⏭</button>
                    <button
                        class="dbgbtn"
                        class:active={rp.loop !== 'off'}
                        title="loop — off → whole tape → ruler selection (⇧-drag the lanes to set it)"
                        onclick={replayLoopCycle}
                    ><UiIcon name={rp.loop === 'off' ? 'minus' : 'repeat'} />{#if rp.loop === 'sel'}·sel{/if}</button>
                    <button
                        class="dbgbtn"
                        title="[ in-point at the playhead — the loop bracket starts here"
                        onclick={() => rpSetEdge('in', rp.back ?? Math.max(0, rp.cursor))}
                    >[</button>
                    <button
                        class="dbgbtn"
                        title="] out-point at the playhead — the loop bracket ends here"
                        onclick={() => rpSetEdge('out', rp.back ?? Math.max(0, rp.cursor))}
                    >]</button>
                    {#if rp.sel}
                        <button
                            class="dbgbtn rplead"
                            class:snap={rp.lead === 'snap'}
                            title="{RP_LEAD_HINT[rp.lead]} · click to switch"
                            onclick={rpLeadToggle}
                        >{RP_LEAD_GLYPH[rp.lead]} {rp.lead === 'snap' ? 'snapshot' : 'replay'}</button>
                        <button
                            class="dbgbtn"
                            title="{RP_OUT_HINT[rp.out]} · click to cycle ↺ wrap → ■ hold → ⇄ bounce"
                            onclick={rpOutCycle}
                        >]{RP_OUT_GLYPH[rp.out]}</button>
                    {/if}
                    <button
                        class="dbgbtn"
                        title="playback speed — the tape's own dt still drives the sim"
                        onclick={replaySpeedCycle}
                    >{rp.speed}×</button>
                    <button
                        class="dbgbtn"
                        class:active={play.tapeMuted}
                        title="mute — game regen + voiceover"
                        onclick={toggleTapeMute}
                    ><UiIcon name={play.tapeMuted ? 'speakerOff' : 'speaker'} /></button>
                    <span class="rpread">
                        f{Math.max(0, rp.cursor)}/{rp.frames.length - 1}
                        · {(Math.max(0, rp.cursor) / 60).toFixed(1)}s
                        {#if rp.seeking}· seeking…{/if}
                        {#if rp.back !== null}· ◂ f{rp.back}{/if}
                    </span>
                    {#if rpPinDrift(rp)}
                        <span
                            class="rpdrift"
                            title="the library at [ was built by older code — a ≫ replay lead-in could never reach it"
                        >⇥ world from {rpPinDrift(rp)}</span>
                    {/if}
                    {#each rp.marks as m, k (k)}
                        <button
                            class="rpmark"
                            class:ok={m.ok}
                            title={m.ok
                                ? `f${m.frame}: ⇥ carried the pinned library into the edit${m.fresh.length ? ` — new from the edit: ${m.fresh.join(', ')}` : ''}`
                                : `f${m.frame}: ⇥ couldn’t carry the pinned library, replayed from frame 0 — ${m.why}`}
                            onclick={() => replayJump(m.frame)}
                        >{m.ok ? '⇥' : '≫'}</button>
                    {/each}
                    <span class="sp"></span>
                    <button
                        class="dbgbtn"
                        title="end replay — live input would also take the session over"
                        onclick={endReplay}
                    >⏏</button>
                </div>
                <canvas
                    class="rptime"
                    style:height="{RP_RULER_H + 4 + rpPlotH(rp) + rp.lanes.length * RP_LANE_H + 6}px"
                    use:rpBind
                    onpointerdown={rpPointerDown}
                    onpointermove={rpPointerMove}
                    onpointerup={rpPointerUp}
                    onpointercancel={rpPointerUp}
                ></canvas>
                <div class="rpplotrow">
                    <input
                        class="rpplotin"
                        spellcheck="false"
                        placeholder="plot: line(y=player.y) + step(score, color=#a3e635) + area(speed, scale=shared)"
                        title="values over time behind the lanes — geom(y=name, color=…, scale=own|shared, label=…) joined by +; geoms line · area · step · point"
                        value={play.plotSpec}
                        onkeydown={(e) => {
                            e.stopPropagation();
                            if (e.key === 'Enter') rpSetPlot(e.currentTarget.value);
                        }}
                        onkeyup={(e) => e.stopPropagation()}
                        onchange={(e) => rpSetPlot(e.currentTarget.value)}
                    />
                    {#each plotReadout(rp.plot, rp.series, rp.back ?? Math.max(0, rp.cursor)) as t, i (i)}
                        <span class="rpleg" style:color={rp.plot[i].color}>{t}</span>
                    {/each}
                    {#if rp.plot.length}
                        <button
                            class="dbgbtn"
                            title="run the whole tape once, muted, so every curve fills in"
                            onclick={() => void rpSampleAll()}
                        >⤓</button>
                    {/if}
                    {#if rp.ghost}
                        <button
                            class="dbgbtn"
                            title="drop the dashed baseline — the next edit captures a new one"
                            onclick={() => (rp.ghost = null)}
                        >⌫ ghost</button>
                    {/if}
                    {#if rp.sel && rp.lead === 'snap'}
                        <button
                            class="dbgbtn"
                            class:active={!!rp.cmp}
                            title="≫|⇥ — run this bracket the ≫ replay way too, beside the ⇥ snapshot library: its curves draw dotted, red bars are how far the two libraries sit apart"
                            disabled={rp.cmp?.busy}
                            onclick={() => void rpCompare()}
                        >≫|⇥</button>
                    {/if}
                    {#each play.plotErrors as er (er)}
                        <span class="rperr">{er}</span>
                    {/each}
                </div>
                {#if rp.cmp}
                    {@const c = rp.cmp}
                    {@const f = rp.back ?? Math.max(0, rp.cursor)}
                    {@const other = rpCmpRep(rp, f)}
                    {@const live = rpCmpLive(rp)}
                    {@const d = live && rp.plot.length ? plotDivergence(rp.plot, rp.series, c.series)[f] : NaN}
                    <div class="rpcmp">
                        <figure>
                            <canvas
                                width="200"
                                height="150"
                                use:specsPaint={{
                                    specs: game.gameSess[0]?.rep?.prims ?? [],
                                    view: [GAME_FIELD.x, GAME_FIELD.y, GAME_FIELD.w, GAME_FIELD.h],
                                    tick: rt.specAssetTick,
                                }}
                            ></canvas>
                            <figcaption>{RP_LEAD_GLYPH[rp.lead]} {rp.lead === 'snap' ? 'snapshot' : 'replay'} — playing</figcaption>
                        </figure>
                        <figure>
                            <canvas
                                width="200"
                                height="150"
                                use:specsPaint={{
                                    specs: other?.prims ?? [],
                                    view: [GAME_FIELD.x, GAME_FIELD.y, GAME_FIELD.w, GAME_FIELD.h],
                                    tick: rt.specAssetTick,
                                }}
                            ></canvas>
                            <figcaption>≫ replay from frame 0{other ? '' : ' — outside the bracket'}</figcaption>
                        </figure>
                        <div class="rpcmpread">
                            {#if c.busy}
                                <span>running ≫… f{c.done}/{c.sel[1]}</span>
                            {:else if !live}
                                <span class="rperr">stale — the code or the bracket moved · ≫|⇥ reruns</span>
                            {:else if Number.isFinite(d)}
                                <span class:rpdrift={d > 0.05}>f{f}: libraries {(d * 100).toFixed(0)}% of a band apart</span>
                            {/if}
                            <button class="dbgbtn" title="close the comparison" onclick={() => (rp.cmp = null)}>✕</button>
                        </div>
                    </div>
                {/if}
            </div>
        {/if}
        {#if play.dbgTip}
            <!-- Hovering a name shows the session's rich value for it —
                 the drawn scene when the value draws itself. -->
            <div class="dbgtip" style:left="{play.dbgTip.x}px" style:top="{play.dbgTip.y}px">
                {#if play.dbgTip.specs?.length}
                    <canvas
                        class="dbgtipview"
                        width="200"
                        height="140"
                        use:specsPaint={{ specs: play.dbgTip.specs, view: null, tick: rt.specAssetTick }}
                    ></canvas>
                    <pre class="dbgtiptext">{play.dbgTip.name}</pre>
                {:else}
                    <pre class="dbgtiptext">{play.dbgTip.name} = {#each meaningSpans(clipInspect(play.dbgTip.inspect)) as sp}{#if sp.cls}<span class={sp.cls}>{sp.text}</span>{:else}{sp.text}{/if}{/each}</pre>
                {/if}
            </div>
        {/if}
        <!-- Driver-placed portals — `host::portal` mounts a bake of the
             named page over the chrome. `screen` anchor is a fixed
             viewport rect in CSS px; `canvas` is a plane rect riding
             pan/zoom. `interactive` keeps the bake's link hit regions
             live and swallows clicks in its rect; `readonly` is an
             inert raster pointer-events pass through. -->
        {#each Object.values(game.driverPortals) as p (p.id)}
            {@const [sx, sy] =
                p.anchor === 'canvas'
                    ? planeToCss(p.x, p.y)
                    : [p.x, p.y]}
            {@const [ex, ey] =
                p.anchor === 'canvas'
                    ? planeToCss(p.x + p.w, p.y + p.h)
                    : [p.x + p.w, p.y + p.h]}
            {@const b = game.driverPortalBmp[p.name]}
            <div
                class="driverportal"
                class:ro={p.mode !== 'interactive'}
                data-driver-portal={p.name}
                data-driver-placement={p.id}
                style="left:{sx}px;top:{sy}px;width:{Math.max(0, ex - sx)}px;height:{Math.max(0, ey - sy)}px"
            >
                {#if b && typeof b === 'object' && b.bmp}
                    {@const bw = Math.max(1, b.box.x1 - b.box.x0)}
                    {@const bh = Math.max(1, b.box.y1 - b.box.y0)}
                    {@const k = Math.min((ex - sx) / bw, (ey - sy) / bh)}
                    {@const dx = (ex - sx - bw * k) / 2}
                    {@const dy = (ey - sy - bh * k) / 2}
                    <canvas
                        class="dportimg"
                        width={b.bmp.width}
                        height={b.bmp.height}
                        style="left:{dx}px;top:{dy}px;width:{bw * k}px;height:{bh * k}px"
                        use:portalPaint={b.bmp}
                    ></canvas>
                    {#if p.mode === 'interactive'}
                        {#each b.links as l}
                            <a
                                class="dportlink"
                                href={l.dest.startsWith('lit-page:')
                                    ? pageUrl(l.dest.slice(9))
                                    : safeHref(l.dest)}
                                rel="noopener noreferrer"
                                title={l.dest.startsWith('lit-page:') ? l.dest.slice(9) : l.dest}
                                style="left:{dx + (l.x - b.box.x0) * k}px;top:{dy +
                                    (l.y - b.box.y0) * k}px;width:{Math.max(6, l.w * k)}px;height:{Math.max(4, l.h * k)}px"
                                onpointerdown={(e) => e.stopPropagation()}
                                onclick={(e) => {
                                    if (l.dest.startsWith('lit-page:') && !plainClick(e)) return;
                                    e.preventDefault();
                                    followDest(l.dest);
                                }}
                            ></a>
                        {/each}
                    {/if}
                {:else if b === 'loading'}
                    <div class="dportwait">…</div>
                {/if}
            </div>
        {/each}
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
    {#if !deskmode.driveOpen && !deskmode.settingsOpen && !deskmode.shareOpen && !(deskmode.desk === 'studio' && deskmode.studioLayersOpen) && deskmode.desk !== 'ide' && !(ui.mobile && (deskmode.desk === 'lounge' || deskmode.desk === 'studio'))}
        <HeraldDock onopen={() => void openPageNamed(HERALD_PAGE)} />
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
{#if deskmode.shareOpen}{#await import('./ShareModal.svelte') then { default: ShareModal }}<ShareModal />{/await}{/if}
{#if deskmode.keycardsOpen}{#await import('./KeycardBench.svelte') then { default: KeycardBench }}<KeycardBench />{/await}{/if}
<OutboxPill />
{#if deskmode.legacyRail && !ui.readMode && !ui.mobile && !game.gameFullscreen && !deck.present && !(ui.chromeOn && ui.topChrome) && !(ui.lens === 'draw' && ui.topChrome)}
    <QuickdialDock />
{/if}
<ArrivalsPill />
<FlightPill />
<GuestBar />
<CopyBar />
<UpstreamPullModal />
{#if acl.joinAsk}
    {#await import('./JoinSheet.svelte') then { default: JoinSheet }}
        <JoinSheet name={acl.joinAsk.name} role={acl.joinAsk.role} terms={acl.joinAsk.terms} byLabel={acl.joinAsk.byLabel} onJoin={joinAccept} onDecline={joinDecline} />
    {/await}
{/if}
{#if files.deviceOpen}{#await import('./DevicePanel.svelte') then { default: DevicePanel }}<DevicePanel />{/await}{/if}
{#if audit.open}{#await import('./AccessAuditPanel.svelte') then { default: AccessAuditPanel }}<AccessAuditPanel />{/await}{/if}
{/if}
{#if ui.shortsPage && ui.shortsClosed !== desk.pageId}
    {#await import('./ShortsFeed.svelte') then { default: ShortsFeed }}
        <ShortsFeed
            items={ui.shortsItems}
            title={desk.pageName}
            urlOf={(it) => dataUrl(it.mime, it.data, 'video')}
            onclose={() => (ui.shortsClosed = desk.pageId)}
        />
    {/await}
{:else if ui.shortsPage}
    <button class="watchchip" title="watch this page as a feed of its videos" onclick={() => (ui.shortsClosed = null)}><UiIcon name="play" /> watch</button>
{/if}
{#if deck.present}
    <!-- Present mode: the veil darkens everything but the current slide's
         frame; the HUD carries the count, the clock, the notes. Both are
         transparent to the pointer — the slide's own cards stay live. -->
    {#if deck.presentHole}
        <div class="presentveil" style:clip-path={veilClip([deck.presentHole])}></div>
    {/if}
    {@const totalSlides = deck.present.litStage ? deck.deckSlides.length : deck.slideList.length}
    <div class="presentprogress" aria-hidden="true">
        <div class="presentprogress-bar" style:width="{slideProgressPct(deck.present.i, totalSlides)}%"></div>
    </div>
    <div class="presenthud" class:withnotes={deck.present.notes}>
        <span class="phcount">{deck.present.overview ? 'overview' : `${deck.present.i + 1} / ${totalSlides}`}{!deck.present.litStage && deck.presentSpec?.build && !deck.present.overview ? ` · ${deck.present.step}/${slideSteps(deck.slideList[deck.present.i], app.dispCards)}` : ''}</span>
        <span class="phtitle">{deck.presentSpec?.title ?? ''}</span>
        <div class="phactions">
            <!-- Prev / Next: the touch path (a phone has no arrow keys). -->
            <button class="phpill phstep" aria-label="Previous slide" title="Previous slide (←)" disabled={!deck.present.overview && deck.present.i <= 0 && deck.present.step <= 0} onclick={() => presentPrev()}>‹</button>
            <button class="phpill phstep" aria-label="Next slide" title="Next slide (→)" onclick={() => presentNext()}>›</button>
            <button class="phpill" class:active={deck.camMode === 'pres'} onclick={() => setSlideCamMode('pres')} title="2D Presentation Stage">Pres</button>
            <button class="phpill" class:active={deck.camMode === 'world3d'} onclick={() => setSlideCamMode('world3d')} title="3D Spatial Stage (W)">World3D</button>
            <button class="phpill" class:active={deck.camMode === 'overview'} onclick={() => setSlideCamMode('overview')} title="Deck Overview (O)">Overview</button>
            <button class="phpill" onclick={() => openSpeakerNotes()} title="Open synced Speaker Notes (?mode=speaker)">Notes</button>
        </div>
        <span class="phclock">{deck.presentClock}</span>
        {#if deck.present.notes}
            <pre class="phnotes">{deck.presentSpec?.notes || '(no notes — add a ```notes block or "notes:" in the slide)'}</pre>
        {/if}
    </div>
{/if}
{#if presenterOn}
    <!-- Speaker Notes / Remote console (`?mode=speaker` or `?presenter`):
         synced across 2nd monitors (BroadcastChannel) and phones/iPads (Loro CRDT). -->
    {@const activeList = deck.deckSlides.length ? deck.deckSlides : deck.slideList.map((f, idx) => { const sp = parseSlide(f.text); return { index: idx, id: f.id, title: sp.title, subtitle: '', body: '', notes: sp.notes }; })}
    {@const pos = deck.presenterPos ?? (activeList.length ? { i: 0, step: 0, overview: false, camMode: deck.camMode, t0: 0 } : null)}
    <div class="presenter">
        {#if pos && activeList.length}
            {@const cur = activeList[pos.i] ?? activeList[0]}
            {@const nx = activeList[pos.i + 1] ?? null}
            <div class="prhead">
                <span class="prcount">{pos.overview ? 'Overview' : `${pos.i + 1} / ${activeList.length}`}</span>
                <span class="prtitle">{cur?.title ?? ''}</span>
                <span class="prcam">{camModeLabel(deck.camMode as 'pres' | 'world3d' | 'overview')}</span>
                <span class="prclock">{deck.presenterClock}</span>
                <button class="prmini" onclick={() => speakerRemoteSend('reset_timer')} title="Reset talk timer">Reset</button>
            </div>
            <div class="prpreviews">
                <div class="prcard prcur">
                    <div class="prcard-lbl">CURRENT SLIDE</div>
                    <div class="prcard-title">{cur?.title ?? ''}</div>
                    {#if cur?.subtitle}<div class="prcard-sub">{cur.subtitle}</div>{/if}
                </div>
                <div class="prcard prnxt">
                    <div class="prcard-lbl">NEXT UP</div>
                    {#if nx}
                        <div class="prcard-title">{nx.title}</div>
                        {#if nx.subtitle}<div class="prcard-sub">{nx.subtitle}</div>{/if}
                    {:else}
                        <div class="prcard-title">End of deck</div>
                    {/if}
                </div>
            </div>
            <pre class="prnotes">{cur?.notes || '(no speaker notes for this slide — add a ```notes block in Editor View)'}</pre>
            <div class="prcontrols">
                <div class="prcams" role="group" aria-label="Camera mode">
                    <button class="prcam-btn" class:active={deck.camMode === 'pres'} onclick={() => speakerRemoteSend('set_cam', undefined, 'pres')}>CamMode::Pres</button>
                    <button class="prcam-btn" class:active={deck.camMode === 'world3d'} onclick={() => speakerRemoteSend('set_cam', undefined, 'world3d')}>CamMode::World3D</button>
                    <button class="prcam-btn" class:active={deck.camMode === 'overview'} onclick={() => speakerRemoteSend('set_cam', undefined, 'overview')}>CamMode::Overview</button>
                </div>
                <div class="prnav">
                    <button class="prnav-btn" disabled={pos.i <= 0} onclick={() => speakerRemoteSend('prev')}>← Prev</button>
                    <button class="prnav-btn prnav-next" disabled={pos.i >= activeList.length - 1} onclick={() => speakerRemoteSend('next')}>Next →</button>
                </div>
            </div>
        {:else}
            <div class="pridle">Waiting for slides on this page — open a deck with == slide sections or press F5 on the Presentation Stage.</div>
        {/if}
    </div>
{/if}
        {#if game.tour}
            <!-- Driver-session narration — `host::say` lands here; the
                 spot ring tracks a card the script ringed. `choices`
                 are the script's own offered options — clicking one
                 presses its number key for it, so keyboard and mouse
                 are the same three choices. The bar is the "next"
                 affordance: a click feeds the driver an "enter", the
                 same ack a real ⏎ gives. -->
            {#if game.tour.choices.length}
                <div class="tourchoices">
                    {#each game.tour.choices as label, i}
                        <button class="tourchoice" onclick={() => tourChoose(i)}>
                            <b>{i + 1}</b><span>{label}</span>
                        </button>
                    {/each}
                </div>
            {/if}
            <div
                class="tourbar"
                role="button"
                tabindex="0"
                title="next — same as pressing ⏎"
                onclick={tourAck}
                onkeydown={(e) => {
                    if (e.key === 'Enter' || e.key === ' ') tourAck();
                }}
            >
                <span class="tourtag">tour</span>
                <!-- `*…*` is the script's emphasis marker — renders as
                     accent, so a beat can color the word for the thing
                     it's ringing. -->
                <span class="toursay"
                    >{#each sayParts(game.tour.say) as p, i (i)}{#if p.em}<em class="sayem">{p.t}</em>{:else}{p.t}{/if}{/each}</span
                >
                <span class="tourhint">⏎ / click ▸</span>
            </div>
            <button
                class="tourend"
                title="quit the tour — same as esc"
                onclick={() => stopTour(true)}
            >End Tour</button>
            <!-- The veil: everything outside the beat's holes dims and
                 blurs so the eye goes to the demonstrated thing —
                 spot card, game display, the card being typed into.
                 Transparent to the pointer: links and games stay live
                 underneath, and portals ride above it at z 50. -->
            <div class="tourveil" style:clip-path={veilClip(game.tour.holes)}></div>
            {#each game.tour.holes as hole}
                {#if hole.w > 0 && hole.h > 0}
                    <div
                        class="tourspot"
                        style="left:{hole.l - 6}px;top:{hole.t - 6}px;width:{hole.w + 12}px;height:{hole.h + 12}px"
                    ></div>
                {/if}
            {/each}
        {/if}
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
        {#if app.status || nav.armed}<div class="status" class:flowchip={ui.phoneFlow} class:presenting={!!deck.present} tabindex={ui.phoneFlow ? 0 : undefined} title={ide.compileErrorFull ?? (knownFailure(app.status) ? `${knownFailure(app.status)?.code}: ${app.status}` : undefined)}>{knownFailure(app.status)?.message ?? (app.status || 'waiting on a link')}{#if nav.armed} <span class="armedlink" title="a link is still waiting for the host to answer">⇢ {nav.armed.h.name}</span>{/if}{#if net.joinLine} — {net.joinLine}<span class="joinpulse" aria-hidden="true"></span>{/if}{#if net.joinInfo?.stage === 'lead'} <button class="tabgrab" title="take the host link from your other tab" onclick={() => void libraryTakeOver()}>take over</button>{/if}{#if net.libraryVisiting && (app.status.startsWith("can't create") || app.status.endsWith('no published pages yet'))} <button class="tabgrab" title="leave this site and open My pages" onclick={() => location.assign(ownDeskHref())}>My pages</button>{/if}{#if app.status} {@render noticeCopy((knownFailure(app.status)?.message ?? app.status) + (net.joinLine ? ` — ${net.joinLine}` : ''), 'status', 'copy this message')}{/if}</div>{/if}
        {#if av.remoteHeld && av.remoteHeld.id === app.doc?.id}
            <!-- Remote media consent: this page (from elsewhere) names
                 URLs on other sites; nothing was fetched yet. -->
            <div class="remotechip" role="status">
                <UiIcon name="globe" /> this page loads media from {av.remoteHeld.hosts.slice(0, 3).join(', ')}{av.remoteHeld.hosts.length > 3 ? ` +${av.remoteHeld.hosts.length - 3}` : ''} — loading tells those sites you're viewing
                <button onclick={() => allowRemoteMedia()}>load</button>
                <button title="keep it blocked" onclick={() => (av.remoteHeld = null)}>✕</button>
            </div>
        {/if}
        {#if play.stage}
            <!-- The warm frame says "you're inside a recording"; the bar
                 is the same transport a game tape carries. Once the tape
                 lands the replica is a live page — `g` plays it, typing
                 forks it, esc steps back out. -->
            <div class="stageframe"></div>
            <div class="stagebar">
                <span class="stagetag"
                    >◉ tape{stageStack.length > 1 ? ` · ${stageStack.length} deep` : ''}</span
                >
                <button class="tpbtn" title="restart" onclick={() => void stageSeek(0)}>⏮</button>
                <button
                    class="tpbtn"
                    title={play.stage.playing ? 'pause (space)' : 'play (space)'}
                    onclick={stageToggle}><UiIcon name={play.stage.playing ? 'pause' : 'play'} /></button
                >
                <button
                    class="tpbtn"
                    title="playback speed"
                    onclick={() => (play.stage!.speed = play.stage!.speed >= 8 ? 1 : play.stage!.speed * 2)}
                    >×{play.stage.speed}</button
                >
                <canvas
                    class="stagerule"
                    width="600"
                    height="32"
                    use:stageRule={{ i: play.stage.i, dirs: play.stage.dirs, markIn: play.stage.markIn, edit: play.stage.edit }}
                    onpointerdown={stageRuleDown}
                ></canvas>
                <span class="stagetime">{stageClock()}</span>
                <button
                    class="tpbtn stagecut"
                    class:act={play.stage.edit}
                    title="cut the tape — [ ] mark a span to skip, n a caption, c a camera, w writes it (e)"
                    onclick={() => stageEditToggle()}>✂</button
                >
                <button
                    class="tpbtn"
                    class:act={!!play.stage.mic}
                    title={play.stage.mic ? 'stop the clip (m)' : 'record a voice clip from here — it plays as this chunk lands (m)'}
                    onclick={() => void stageMicToggle()}><UiIcon name="mic" /></button
                >
                <span class="stagehint"
                    >{play.stage.wait
                        ? `your turn — the tape waits for “${play.stage.wait.name}” · space skips`
                        : play.stage.done
                        ? play.replay
                            ? 'the author’s run — press g to take over'
                            : game.gameOn
                              ? `live — yours to drive · the code re-runs as you edit · esc steps out`
                              : `${play.stage.tape.name || 'page'} — live now · esc steps out`
                        : `building ${play.stage.tape.name || 'page'} · esc steps out`}</span
                >
                <button
                    class="tpbtn stageexit"
                    title="step out of the tape — back to the real page (esc)"
                    onclick={() => void exitStage()}>⏏ out</button
                >
            </div>
            {#if play.stage.edit}
                <!-- The EDL row: every direction in the cut as a chip,
                     a "why?" input while a draft waits, and the write
                     that commits it all back onto the card. -->
                <div class="cutrow">
                    {#each play.stage.dirs as d, di}
                        <span class="cutchip" class:cskip={d.kind === 'skip'} class:cnote={d.kind === 'note'} class:ccam={d.kind === 'cam'} class:cwait={d.kind === 'wait'} class:cvoice={d.kind === 'voice'}
                            >{d.kind === 'skip' ? `skip ${d.at}–${d.hi ?? d.at}` : d.kind === 'note' ? `note @${d.at}` : d.kind === 'cam' ? `cam @${d.at}` : d.kind === 'wait' ? `wait @${d.at}` : `clip @${d.at}`}{d.text
                                ? ` “${d.text}”`
                                : ''}<button
                                class="cutx"
                                title="drop this direction"
                                onclick={() => {
                                    const s = play.stage;
                                    if (s) s.dirs = s.dirs.filter((_, i) => i !== di);
                                }}>✕</button
                            ></span
                        >
                    {/each}
                    {#if play.stage.draft}
                        <span class="cutchip cdraft"
                            >{play.stage.draft.kind === 'skip' ? `skip ${play.stage.draft.a}–${play.stage.draft.b}` : play.stage.draft.kind === 'wait' ? `wait @${play.stage.draft.a}` : `note @${play.stage.draft.a}`} — {play.stage.draft.kind === 'wait' ? 'until which trigger?' : 'why?'}</span
                        >
                        <input
                            class="cutinput"
                            use:focusNow
                            bind:value={play.stageDraftText}
                            placeholder={play.stage.draft.kind === 'skip' ? 'wrong path — name it' : play.stage.draft.kind === 'wait' ? 'the name of a `// trigger` card on the page' : 'what this moment means'}
                            onkeydown={stageDraftKey}
                        />
                    {:else}
                        <span class="cuthint">[ mark · ] close a skip · n caption · c camera · t wait for a trigger · m mic clip · x drop · w write the cut</span>
                    {/if}
                    {#if play.stage.warn}<span class="cutwarn" title={play.stage.warn}>⚠ {play.stage.warn}</span>{/if}
                    <button class="tpbtn cutwrite" title="write the directions back onto the tape card (w)" onclick={() => stageWriteCut()}
                        >⬇ write cut</button
                    >
                </div>
            {/if}
            {#if play.stage.card}<div class="stagecard">{play.stage.card.text}</div>{/if}
            {#if play.stage.note}<div class="stagenote">{play.stage.note.text}</div>{/if}
            {#if play.stage.wait}<div class="stagewait">your turn — {(() => { const t = triggersOf(app.doc?.cards() ?? []).get(play.stage.wait.name); return t ? `the tape goes on when ${describeTrigger(t)}` : `no trigger card named “${play.stage.wait.name}” here`; })()} · space skips</div>{/if}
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
        {#if soc.fbOpen}
            <div class="fbbox" class:cornered={!ui.chromeOn}>
                {#if soc.fbKind === 'question'}
                    <input
                        class="fbmail"
                        type="email"
                        bind:value={soc.fbEmail}
                        placeholder="email — so we can write back (optional)"
                        onkeydown={(e) => {
                            e.stopPropagation();
                            if (e.key === 'Escape') soc.fbOpen = false;
                        }}
                    />
                {/if}
                <textarea
                    bind:value={soc.fbText}
                    use:focusNow
                    placeholder={soc.fbKind === 'question'
                        ? soc.fbEmail.trim() ? 'what do you want to know?' : 'what do you want to know? — no email means no reply'
                        : 'what just happened?'}
                    onkeydown={(e) => {
                        e.stopPropagation();
                        if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') void fbSend();
                        else if (e.key === 'Escape') soc.fbOpen = false;
                    }}
                ></textarea>
                <div class="fbrow">
                    <span class="fbhint">⌘⏎ sends · esc closes</span>
                    <button onclick={() => void fbSend()}>send</button>
                </div>
            </div>
        {/if}
        {#if !ui.chromeOn && !ui.readMode && !(ui.lens === 'draw' && ui.topChrome) && !deck.present}
            <!-- The rail hides — feedback and help drop back to corner chips.
                 Not while presenting: the talk's HUD owns that corner. -->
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
            <button class="vmchip" onclick={vmOpen}>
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
        {#if net.connectOpen}
            {#await import('./ConnectSheet.svelte') then { default: ConnectSheet }}
                <ConnectSheet
                    signal={net.connectSignal}
                    who={acl.pageLive ? 'write' : acl.eyePrivate ? 'private' : 'read'}
                    whoText={acl.audience?.short ?? ''}
                    onWho={app.doc && !net.libraryVisiting ? openShareSheet : null}
                    beam={net.beamLink}
                    peers={net.peers.length}
                    busy={net.beamBusy}
                    onBeam={(ro) => void connectBeam(ro)}
                    onBeamPin={() => void roomQrInsert(net.beamLink?.readOnly ?? false)}
                    onBeamNfc={'NDEFReader' in window ? () => void beamNfc() : null}
                    onBeamStop={net.beamLink ? () => void connectBeamStop() : null}
                    textBlock={net.connectTextBlock}
                    onText={connectText}
                    sendMode={acl.me && app.doc && net.session?.rosterOf(app.doc.id) ? 'post' : 'off'}
                    onSend={() => {
                        net.connectOpen = false;
                        openShareSheet();
                    }}
                    onSaveFile={exportPage}
                    callOn={!!av.mediaLocal}
                    callBlock={net.livePeers.length ? '' : 'no one else is live on this page'}
                    onCall={() => void netCall()}
                    onScreen={() => void netShareScreen()}
                    onHangup={() => void netHangup()}
                    dock={dockPane}
                    onContacts={() => {
                        net.connectOpen = false;
                        soc.socialOpen = {};
                    }}
                    onNames={() => {
                        net.connectOpen = false;
                        net.namesOpen = true;
                    }}
                    onJoin={connectJoin}
                    onClose={() => (net.connectOpen = false)}
                    start={net.connectStart}
                />
            {/await}
        {/if}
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
        {#if soc.communityOpen && soc.communities && soc.social}
            {#await import('./CommunityPanel.svelte') then { default: CommunityPanel }}
                <CommunityPanel
                    communities={soc.communities}
                    social={soc.social}
                    connected={net.libraryConnected}
                    isPerson={!!acl.me}
                    current={soc.chatRoster}
                    group={soc.communityOpen.group ?? null}
                    onOpenChannel={(r, n) => void openChannel(r, n)}
                    onJoinLink={async (link) => {
                        const tk = /[#&]t=([^&#\s]+)/.exec(link)?.[1] ?? link;
                        const t = parseTicket(tk);
                        if (!t || t.k !== 'join') return "that isn't an invite link";
                        await openTicket(t);
                        return null;
                    }}
                    onPerson={(p) => {
                        soc.communityOpen = null;
                        soc.socialOpen = { person: p };
                    }}
                    onClose={() => (soc.communityOpen = null)}
                    micOn={av.micOn}
                    deafOn={av.deafOn}
                    talking={voiceTalking}
                    onMute={netToggleMic}
                    onDeafen={netToggleDeaf}
                />
            {/await}
        {/if}
        {#if soc.chatHere && soc.communities && soc.social}
            {#await import('./ChannelChat.svelte') then { default: ChannelChat }}
                <ChannelChat
                    communities={soc.communities}
                    social={soc.social}
                    roster={soc.chatHere.roster}
                    title={soc.chatHere.title}
                    canPost={soc.chatHere.canPost}
                    canModerate={soc.chatHere.canModerate}
                    onTyping={() => net.session?.hub.presence(soc.chatHere!.roster, { kind: 'typing' })}
                    onPerson={(p) => (soc.socialOpen = { person: p })}
                    onClose={() => (soc.chatRoster = null)}
                />
            {/await}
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
        {#if soc.socialOpen && soc.social}
            {#await import('./SocialPanel.svelte') then { default: SocialPanel }}
                <SocialPanel
                    social={soc.social}
                    trophies={soc.trophies}
                    connected={net.libraryConnected}
                    isPerson={!!acl.me}
                    tab={soc.socialOpen.tab}
                    thread={soc.socialOpen.thread ?? null}
                    person={soc.socialOpen.person ?? null}
                    talking={(dev) => av.mediaPeers.some((p) => p.key === dev && p.talking)}
                    volumeOf={(dev) => av.media?.volumeOf(dev) ?? 1}
                    onVolume={(dev, v) => setPeerVolume(dev, v)}
                    onJoin={() => {
                        soc.socialOpen = null;
                        acl.wizOpen = true;
                    }}
                    onPeople={() => {
                        soc.socialOpen = null;
                        openShareSheet();
                    }}
                    onView={(th) => (soc.socialView = th)}
                    onTyping={(th) => net.session?.hub.presence(th, { kind: 'typing' })}
                    onClose={() => {
                        soc.socialOpen = null;
                        soc.socialView = null;
                    }}
                />
            {/await}
        {/if}
        {#if acl.wizOpen && !ui.guestbookEmbed}
            {#await import('./JoinWizard.svelte') then { default: JoinWizard }}
                <JoinWizard
                    connected={net.libraryConnected}
                    start={acl.me ? (acl.me.keycard ? 'qr' : 'handle') : 'home'}
                    heldKeycard={acl.me?.keycard ? (net.session?.keycardHex() ?? '') : ''}
                    landChoices={wizLandChoices}
                    onCreate={personCreate}
                    keycardUrl={keycardTicket}
                    onKeycardSaved={personKeycardSaved}
                    onClaim={personClaim}
                    onRecover={wizRecover}
                    required={isAndroidShell() && net.sessionReady && !!net.session && !net.session.person}
                    onPin={requestPinSetup}
                    onLand={(name) => {
                        acl.wizOpen = false;
                        void openPageNamed(name);
                    }}
                    onClose={() => (acl.wizOpen = false)}
                />
            {/await}
        {/if}
        {#if net.namesOpen}
            {#await import('./PeoplePanel.svelte') then { default: PeoplePanel }}
                <PeoplePanel
                    connected={net.libraryConnected}
                    me={acl.me}
                    device={net.session?.device ?? ''}
                    pageLine={app.doc && !libraryKeyOf(app.doc.id) ? (acl.audience?.line ?? 'Only this device holds this page.') : ''}
                    onPage={() => {
                        net.namesOpen = false;
                        openShareSheet();
                    }}
                    onJoin={() => {
                        net.namesOpen = false;
                        acl.wizOpen = true;
                    }}
                    onClaim={personClaim}
                    onRelease={(h) => void personRelease(h)}
                    onRemoveDevice={(d) => void personRemoveDevice(d)}
                    onDock={() => {
                        net.namesOpen = false;
                        connectToggle(5);
                    }}
                    onKeycardSaved={() => void personKeycardSaved()}
                    onRotateCard={async () => {
                        const card = await personRotateCard();
                        return card ? keycardTicket(card) : null;
                    }}
                    atp={acl.atp}
                    atpOffered={acl.atpOffered}
                    onAtpConnect={atpConnect}
                    onAtpDisconnect={() => void atpDisconnect()}
                    onClose={() => (net.namesOpen = false)}
                    channels={soc.channels}
                    hub={net.session?.hub ?? null}
                    profileLabel={m.currentProfileLabel}
                    onProfiles={() => {
                        net.namesOpen = false;
                        net.profilesOpen = true;
                    }}
                />
            {/await}
        {/if}
        {#if acl.sendOpen}
            {#await import('./SendSheet.svelte') then { default: SendSheet }}
                <SendSheet
                    connected={net.libraryConnected}
                    joined={!!acl.me}
                    page={acl.peoplePage}
                    audience={acl.audience}
                    faces={sendFaces()}
                    places={sendPlaces()}
                    onJoin={() => {
                        acl.sendOpen = false;
                        acl.wizOpen = true;
                    }}
                    onSend={sendTo}
                    onRole={(p, role) => void shareRole(p, role)}
                    onTakeBack={takeBack}
                    onLink={pageLink}
                    onHandOver={handOver}
                    onListed={(l) => setListed(l)}
                    onCopyPage={() => {
                        acl.sendOpen = false;
                        void libraryCopyPage();
                    }}
                    onAudit={() => (audit.open = true)}
                    onCircleNew={circleNew}
                    onCircleAdd={circleAdd}
                    onCircleRemove={circleRemove}
                    {circleMembers}
                    onInviteAgent={() => copyAgentInvite()}
                    onRevokeAgentInvite={(link) => revokeAgentInvite(link)}
                    onStage={(delay) => void stageSet(delay)}
                    onRewind={() => void stageRewind(10)}
                    atpHere={!!acl.atp?.here}
                    atpSpaceBy={acl.atpSpaceBy ? (acl.atpSpaceBy === acl.me?.person ? 'you' : (acl.shareRows.find((m) => m.principal === `p:${acl.atpSpaceBy}`)?.label ?? 'a manager')) : ''}
                    onAtpSpace={atpSpaceSet}
                    onClose={() => (acl.sendOpen = false)}
                />
            {/await}
        {/if}
        {#if net.profilesOpen}
            {#await import('./ProfileSwitcher.svelte') then { default: ProfileSwitcher }}
                <ProfileSwitcher
                    onClose={() => (net.profilesOpen = false)}
                    onChanged={() => net.profileVer++}
                />
            {/await}
        {/if}
        {#if av.rtc || av.rtcLocal || av.rtcPeers.length}
            <!-- Native WebRTC party strip — browser RTP media, seeded
                 small on purpose. The legacy strip below remains the
                 WebCodecs/datagram call path. -->
            <div class="calltiles rtctiles" class:grid={av.callGrid}>
                {#each av.rtcPeers as p (p.key)}
                    <figure class="calltile rtcpeer">
                        <video autoplay playsinline use:localTile={p.stream}></video>
                        <figcaption>
                            {p.person ? (soc.social?.label(p.person) ?? p.person.slice(0, 8)) : 'peer'} · WebRTC · {p.connection || p.ice}
                        </figcaption>
                    </figure>
                {/each}
                {#if av.rtcLocal}
                    <figure class="calltile me rtcme">
                        <video autoplay playsinline muted use:localTile={av.rtcLocal}></video>
                        <figcaption>
                            you · WebRTC · {av.rtcPhase}
                        </figcaption>
                        <div class="callcontrols">
                            <CallCaptureButton device="mic" live={m.rtcMicLive} onclick={netToggleMic} />
                            <CallCaptureButton device="camera" live={m.rtcCameraLive} onclick={netToggleCam} />
                            <button class="calltgl" title="hang up" onclick={() => void netHangup()}><UiIcon name="hangup" /></button>
                        </div>
                    </figure>
                {/if}
                {#if av.rtcError}<div class="callhint">WebRTC: {av.rtcError}</div>{/if}
            </div>
        {/if}
        {#if av.mediaLocal || av.mediaPeers.length}
            <!-- Call strip — webcam/mic over the iroh conn (call.ts).
                 Peer tiles are canvases fed by WebCodecs decoders; the
                 local tile is the raw getUserMedia stream, mirrored. -->
            <div class="calltiles" class:grid={av.callGrid}>
                <!-- Keyed by `key` (the conn id, unique per Map entry): `id` is
                     the presence id once the hello lands, and a reconnect or
                     second device briefly gives two conns the same `net:<id>`. -->
                {#each av.mediaPeers as p (p.key)}
                    {@const vol = av.media?.volumeOf(p.key) ?? 1}
                    <figure
                        class="calltile"
                        class:screen={p.screen}
                        class:talking={p.talking}
                        style:--peer="hsl({p.hue} 72% 42%)"
                    >
                        <div class="callframe" use:peerTile={p.canvas}></div>
                        {#if p.hasAudio}
                            <!-- r[impl app.voice.peer-volume] Their volume, for us
                                 only (0–200%), always on the tile. -->
                            <div class="callvolrow">
                                <button
                                    class="calltgl"
                                    class:recon={vol === 0}
                                    aria-label={vol === 0 ? `unmute ${p.name}` : `mute ${p.name} (just for you)`}
                                    title={vol === 0 ? `unmute ${p.name}` : `mute ${p.name} (just for you)`}
                                    onclick={() => netPeerMute(p.key)}><UiIcon name={vol === 0 ? 'speakerOff' : 'speaker'} /></button>
                                <input
                                    class="callvol"
                                    type="range"
                                    min="0"
                                    max="200"
                                    step="5"
                                    value={Math.round(vol * 100)}
                                    aria-label="{p.name}'s volume"
                                    aria-valuetext="{Math.round(vol * 100)}%"
                                    title="{p.name}'s volume, {Math.round(vol * 100)}%{p.voice
                                        ? ` · ${Math.round(p.voice.delay)}ms buffer, ${Math.round(p.voice.jitter)}ms jitter, ${(p.voice.loss * 100).toFixed(1)}% lost`
                                        : ''}"
                                    oninput={(e) => setPeerVolume(p.key, +e.currentTarget.value / 100)}
                                />
                                <output class="callvolpct">{Math.round(vol * 100)}%</output>
                            </div>
                        {/if}
                        <figcaption>
                            {p.name}{#if p.screen} · screen{/if}
                            <button
                                class="calltgl"
                                class:recon={av.callRec?.key === p.id}
                                title="record this tile into a video card"
                                onclick={() => void callRecordToggle(p.id)}><UiIcon name="record" filled /></button>
                        </figcaption>
                    </figure>
                {/each}
                {#if av.mediaLocal}
                    <figure class="calltile me" class:screen={av.mediaKind === 'screen'} class:talking={av.meTalking} class:ptt={av.voiceMode === 'ptt'}>
                        <video autoplay playsinline muted use:localTile={av.mediaLocal}></video>
                        <figcaption>
                            {av.mediaKind === 'screen' ? 'your screen' : 'you'}
                        </figcaption>
                        <div class="callcontrols">
                            <CallCaptureButton device="mic" live={m.mediaMicLive} onclick={netToggleMic} />
                            {#if av.mediaKind === 'cam'}
                                <CallCaptureButton device="camera" live={m.mediaVideoLive} onclick={netToggleCam} />
                            {/if}
                            <button
                                class="calltgl voicesetbtn"
                                aria-expanded={av.voicePanel}
                                aria-label="voice settings: {av.voiceMode === 'vad'
                                    ? 'voice activation'
                                    : av.voiceMode === 'ptt'
                                      ? 'push to talk'
                                      : 'open mic'}"
                                title={av.voiceMode === 'vad'
                                    ? 'voice activation: sends when you speak. Sensitivity, mic volume, modes'
                                    : av.voiceMode === 'ptt'
                                      ? 'push to talk. Sensitivity, mic volume, modes'
                                      : 'open mic: always sending. Sensitivity, mic volume, modes'}
                                onclick={() => voicePanelToggle()}
                                ><UiIcon name="settings" /></button
                            >
                            {#if av.voiceMode === 'ptt'}
                                <button
                                    class="calltgl pttbtn"
                                    class:recon={av.pttHeld}
                                    title="hold to talk"
                                    onpointerdown={(e) => {
                                        e.currentTarget.setPointerCapture(e.pointerId);
                                        netPtt(true);
                                    }}
                                    onpointerup={() => netPtt(false)}
                                    onpointercancel={() => netPtt(false)}><UiIcon name="mic" /></button>
                                <button
                                    class="calltgl"
                                    title={av.pttBinding ? 'press a key…' : `push-to-talk key: ${pttLabel(av.pttKey)} — click, then press the key to use`}
                                    aria-pressed={av.pttBinding}
                                    onclick={() => (av.pttBinding = !av.pttBinding)}
                                    ><UiIcon name="keyboard" /></button>
                            {/if}
                            <button
                                class="calltgl"
                                title={av.mediaKind === 'screen' ? 'back to camera' : 'share your screen'}
                                onclick={() => void netShareScreen()}><UiIcon name={av.mediaKind === 'screen' ? 'video' : 'screen'} /></button>
                            <button
                                class="calltgl"
                                class:recon={av.callRec?.key === 'local'}
                                title="record into a video card"
                                onclick={() => void callRecordToggle('local')}><UiIcon name="record" filled /></button>
                            <button class="calltgl" title="hang up" onclick={() => void netHangup()}
                                ><UiIcon name="hangup" /></button>
                        </div>
                    </figure>
                {/if}
                <div class="callside">
                    <button
                        class="calltgl gridtgl"
                        title={av.callGrid ? 'strip layout' : 'grid layout'}
                        onclick={() => (av.callGrid = !av.callGrid)}><UiIcon name={av.callGrid ? 'strip' : 'grid'} /></button>
                    <button
                        class="calltgl gridtgl"
                        class:poson={av.voicePositional}
                        title={av.voicePositional
                            ? 'positional voice on — people pan and fade with their cursor (click: off)'
                            : 'positional voice off (click: hear people from where their cursor is)'}
                        onclick={netPositional}><UiIcon name="compass" /></button>
                    {#if av.voiceBlocked && av.mediaPeers.some((p) => p.hasAudio)}
                        <span class="callhint"><UiIcon name="speaker" /> click to hear</span>
                    {/if}
                </div>
            </div>
        {/if}
        {#if av.voicePanel}
            {#await import('./VoiceSettings.svelte') then { default: VoiceSettings }}
                <VoiceSettings
                    mode={av.voiceMode}
                    auto={av.voiceAuto}
                    threshold={av.voiceThreshold}
                    gain={av.micGain}
                    level={av.micLevel}
                    calling={!!av.mediaLocal}
                    testing={av.micTesting}
                    pttKey={pttLabel(av.pttKey)}
                    peers={av.mediaPeers
                        .filter((p) => p.hasAudio)
                        .map((p) => ({ key: p.key, name: p.name, volume: av.media?.volumeOf(p.key) ?? 1 }))}
                    onMode={(m) => netVoiceMode(m)}
                    onSensitivity={setVoiceSensitivity}
                    onGain={setMicGain}
                    onPeerVolume={setPeerVolume}
                    onTest={() => void voiceMicTest()}
                    onClose={() => {
                        voicePanelToggle(false);
                        document.querySelector<HTMLElement>('.voicesetbtn')?.focus();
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
        {#if play.replay?.card && !game.gameFullscreen}
            {@const c = app.cards.find((x) => x.id === play.replay?.card?.id) ?? play.replay.card}
            {@const p0 = planeToCss(c.x, c.y)}
            {@const p1 = planeToCss(c.x + c.w, c.y + c.h)}
            {@const tx = Math.max(p0[0], p1[0])}
            {@const ty = (p0[1] + p1[1]) / 2}
            <!-- The tape the panel is playing, wired to it. -->
            <svg class="rpwire" aria-hidden="true" use:rpWireBind>
                <rect
                    x={Math.min(p0[0], p1[0])}
                    y={Math.min(p0[1], p1[1])}
                    width={Math.abs(p1[0] - p0[0])}
                    height={Math.abs(p1[1] - p0[1])}
                    rx="4"
                />
                {#if play.rpWireAt}
                    <path
                        d="M {tx} {ty} C {tx + 90} {ty}, {play.rpWireAt.x} {play.rpWireAt.y - 90}, {play.rpWireAt.x} {play.rpWireAt.y}"
                    />
                    <circle cx={tx} cy={ty} r="3" />
                    <circle cx={play.rpWireAt.x} cy={play.rpWireAt.y} r="3" />
                {/if}
            </svg>
        {/if}
        {#each net.peerCursors as p (p.id)}
            <!-- A peer tab's live cursor — presence.ts broadcasts plane
                 coords, `peerCursors` maps them to canvas CSS px. -->
            <div
                class="peer"
                class:talking={av.talkingIds.has(p.id)}
                style:transform="translate({p.sx}px, {p.sy}px)"
                style:--peer="hsl({p.hue} 72% 42%)"
            >
                {#if p.glyph}
                    <!-- Their `cursor` page, stroked live — the page
                         itself is the pointer. -->
                    <svg
                        class="peerglyph"
                        viewBox="0 0 {p.glyph.w} {p.glyph.h}"
                        style:width="{p.glyph.w * p.gs}px"
                        style:height="{p.glyph.h * p.gs}px"
                    >
                        {#each p.glyph.paths as s}
                            <path
                                d={s.d}
                                stroke={s.c}
                                stroke-width={s.w}
                                fill="none"
                                stroke-linecap="round"
                                stroke-linejoin="round"
                            />
                        {/each}
                    </svg>
                {:else if p.act === 'typing'}
                    <!-- Typing variant: the caret they're driving is
                         the cursor. Their authored glyph still wins
                         when they have one — the ✎ chip carries it. -->
                    <svg class="peerarrow peeribeam" viewBox="0 0 10 16"><path d="M5 1.5 V14.5 M1.5 1.5 H8.5 M1.5 14.5 H8.5"/></svg>
                {:else}
                    <svg class="peerarrow" viewBox="0 0 16 16"><path d="M1.5 1 L15 6.8 L8.6 8.2 L6.8 15 Z"/></svg>
                {/if}
                <span class="peername">{#if p.bot}<UiIcon name="robot" /> {/if}{p.name}{#if p.act === 'typing'} ✎{/if}</span>
            </div>
        {/each}
        {#if app.status === 'loading…' || (desk.bootDeepLink && !desk.handleDir) || net.libraryArriving}
            <!-- Boot veil: wasm/GPU/doc aren't up, so the sheet would
                 paint as a bare starter square or a half-seeded page.
                 Cover the plane (not the chrome) until mount finishes.
                 bootDl tracks the module downloads streaming through
                 wasmInput — aggregate wire bytes across all of them. -->
            <div class="bootveil" aria-busy="true">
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
                {#if net.joinLine}
                    <!-- The join's live stage — a stall names what it's
                         waiting on, and a compositor pulse shows it is
                         working, not wedged (a seconds counter froze
                         while the main thread was busy). -->
                    <div class="bootmeta bootstage">
                        {net.joinLine}<span class="joinpulse" aria-hidden="true"></span>{#if net.joinInfo?.stage === 'lead'} <button class="tabgrab" onclick={() => void libraryTakeOver()}>take over</button>{/if}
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
        {#if agent.talkOpen}
            <!-- Hold-`v` / paste → local Bonsai2; escalate wakes BB. -->
            <div class="agenttalk" role="dialog" aria-label="talk to the local model about this page">
                <div class="agenttalkh">
                    <span class="agenttalktag">{agent.talkBusy ? 'thinking' : 'local'}</span>
                    <span class="agenttalkpage">{desk.pageName}</span>
                    <button class="agenttalkx" title="esc" onclick={closeAgentTalk}>✕</button>
                </div>
                <textarea
                    rows="3"
                    placeholder="Clipboard lands here — edit, or type… (⌘⏎ local · esc cancel)"
                    bind:value={agent.talkDraft}
                    onkeydown={(e) => {
                        if (e.key === 'Escape') {
                            e.preventDefault();
                            closeAgentTalk();
                        } else if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') {
                            e.preventDefault();
                            void sendAgentTalk();
                        }
                        e.stopPropagation();
                    }}
                ></textarea>
                {#if agent.talkReply}
                    <div class="agenttalkreply">{agent.talkReply}</div>
                {/if}
                {#if agent.botEyes}
                    <div class="agenttalkink" title="bot eyes on — each ask attaches a full page bake">
                        eyes on · page bake
                    </div>
                {:else}
                    <label class="agenttalkink" title="attach a snapshot of page ink when it changed since last ask">
                        <input type="checkbox" bind:checked={agent.talkIncludeInk} />
                        see drawing{agent.talkInkEpoch !== agent.talkInkSeen ? ' · new' : ''}
                    </label>
                {/if}
                {#if agent.talkErr}
                    <div class="agenttalkerr" role="alert">{agent.talkErr}</div>
                {/if}
                <div class="agenttalkf">
                    <button
                        class="agenttalksend"
                        title="read the system clipboard and ask the local model (latest wins)"
                        onclick={() => void sendClipboardTalk()}
                        >{agent.talkBusy ? '…' : 'paste'}</button
                    >
                    <button
                        class="agenttalksend"
                        disabled={!agent.talkDraft.trim() && !agent.botEyes && agent.talkInkEpoch === agent.talkInkSeen}
                        title="ask local Bonsai2 (MLX) — page bake if eyes on, else ink if ‘see drawing’; rapid asks keep the latest"
                        onclick={() => void sendAgentTalk()}
                        >{agent.talkBusy ? 'thinking…' : 'ask local'}</button
                    >
                    <button
                        class="agenttalksend agenttalkesc"
                        disabled={agent.talkBusy || !agent.talkDraft.trim()}
                        title="wake the BB thread with this draft (and local reply if any)"
                        onclick={() => void escalateAgentTalk()}
                        >to BB</button
                    >
                    <span class="agenttalkhint">robot ears · hold v / paste</span>
                </div>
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
        {#if acl.linkAsk || acl.readAsk || acl.capAsk}
            <!-- The asks stack top-down — no per-dialog offsets to collide. -->
            <div class="askstack">
                {#if acl.linkAsk}
                    <div class="enginecrash readask" role="alertdialog" aria-label="open outside link">
                        <span>“{acl.linkAsk.from}” wants to open <b class="linkask-url">{acl.linkAsk.url}</b></span>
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
            <div class="loadpanel" class:loadfailed={gameLoad.compileDiagnostic !== null}>
                <div role="status">
                    <div class="loadhead">
                        <div class="loadtitle">Opening {gameLoad.page}</div>
                        <div class="loadelapsed">{fmtLoadMs(gameLoad.elapsed)}</div>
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
        {#if ui.lens === 'debug'}
            <!-- Debug lens markup plane: strokes live in screenspace above
                 the page/game; they never enter the document. -->
            <canvas
                class="screenink"
                class:armed={app.tool === 'draw'}
                bind:this={ui.screenCanvas}
                use:screenInkMount
                onpointerdown={screenInkDown}
                onpointermove={screenInkMove}
                onpointerup={screenInkUp}
                onpointercancel={screenInkUp}
            ></canvas>
        {/if}
        {#if insp.open}
            <!-- The frame inspector: the running game's current frame as
                 a tree (app/frameinspect.ts). Hover or pick a row to
                 outline it on the canvas; a click on the canvas picks
                 the topmost node there. -->
            <div class="lensright framepanel" role="complementary" aria-label="frame inspector">
                <div class="fih">
                    <span title="the current frame's nodes in draw order — parents are transforms, layers and regions">frame</span>
                    <span class="fin">{insp.rows.length} nodes</span>
                    <span class="sp"></span>
                    <button class="tb" title="close the inspector · SPC g i" onclick={() => inspectToggle(false)}>×</button>
                </div>
                <div class="fitree" role="tree" aria-label="frame nodes" tabindex="-1" onpointerleave={() => (insp.hover = -1)} onkeydown={inspectTreeKey}>
                    {#each insp.rows as row, ri (row.i)}
                        <button
                            class="firow"
                            role="treeitem"
                            tabindex={insp.sel === row.i || (insp.sel < 0 && ri === 0) ? 0 : -1}
                            aria-selected={insp.sel === row.i}
                            class:sel={insp.sel === row.i}
                            data-i={row.i}
                            style:padding-left="{4 + row.depth * 12}px"
                            onpointerenter={() => (insp.hover = row.i)}
                            onclick={() => (insp.sel = row.i)}
                            ondblclick={() => inspectJump(row.i)}
                        ><span class="fik">{row.kind}</span>{#if row.key}<span class="fikey">{row.key}</span>{/if}{#if row.label}<span class="fil">{row.label}</span>{/if}</button>
                    {/each}
                </div>
                {#if insp.sel >= 0}
                    {@const fields = (insp.frames, nodeFields(insp.sel))}
                    <table class="fifields">
                        <tbody>
                            {#each fields as [k, v] (k)}
                                <tr><td>{k}</td><td>{v}</td></tr>
                            {/each}
                        </tbody>
                    </table>
                    <button
                        class="tb fijump"
                        title="open the code card at the call that drew this node"
                        onclick={() => inspectJump()}
                    >source</button>
                {/if}
            </div>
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
                disabled={!agent.ocrUp || agent.ocrBusy}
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
            <label class="tb tcol file" style:--toolc={btnColor('importbtn')} title="import: merge a page (.loro), or place a picture (.darkly)"><svg class="tbi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M8 14.2 L8 2.6"/><path d="M3.4 7.2 L8 2.6 L12.6 7.2"/></svg><input type="file" bind:this={desk.importInput} onchange={importPage} /></label>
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
                                title="copy the agent-tab URL (?agent={ASSISTANT_AGENT_PORT}) — open it in another Chrome profile, then nina_self become"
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
            <div class="ribbon-dock"><QuickdialDock inline={true} /></div>
        {/if}
    </aside>
    {/if}
    {#if scan.open}
        {#await import('./ScanSheet.svelte') then { default: ScanSheet }}
            <ScanSheet />
        {/await}
    {/if}
    {#if av.camOpen}
        <!-- Webcam card: live preview, snap places the frame mid-view.
             `file…` is the picker fallback for a picture on disk. -->
        <div class="scrim" onclick={closeCam} role="presentation"></div>
        <div class="campanel">
            {#if av.camStream}
                <!-- svelte-ignore a11y_media_has_caption -->
                <video class="camview" autoplay playsinline muted bind:this={av.camVideo} use:localTile={av.camStream}></video>
            {:else}
                <div class="camwait">{av.camErr || 'starting camera…'}</div>
            {/if}
            <div class="camrow">
                {#if av.camStream}
                    <button class="tb camsnap" title="snap — place this frame on the page" onclick={snapCam}>⏺ snap</button>
                {/if}
                <label class="tb" title="pick picture or clip files — images land as cards, clips as video cards">file…<input type="file" accept="image/*,video/*" multiple bind:this={desk.photoInput} onchange={photoChosen} hidden /></label>
                <button class="tb" title="close" onclick={closeCam}>✕</button>
            </div>
        </div>
    {/if}
    {#if desk.paperPick}
        <!-- Paper picker: the common formats at true aspect, the turns
             as toggles, and a custom row for anything the grammar knows.
             A size that strands cards says so before it's picked; picked
             or not, off-sheet cards shade on the canvas until they're
             back on paper. -->
        {@const d = desk.paperPick}
        {@const found = d.q.trim() === '' ? [] : searchSizes(d.sizes, d.q, d.recent)}
        <div class="scrim" onclick={() => (desk.paperPick = null)} role="presentation"></div>
        <div class="paperpick" style:left="{d.x}px" style:top="{d.y}px">
            <!-- the community list's search: every word hits name,
                 aliases, category or size text; empty shows the
                 format grid. The cached copy keeps it offline, and a
                 stale copy refetches in the back. -->
            <input
                class="pickcustom"
                placeholder="search sizes — business · insta · 3.5x2"
                bind:value={d.q}
                oninput={() => {
                    // a stale cached copy refetches; fresh is a no-op
                    void sizeList().then((rs) => {
                        if (desk.paperPick) desk.paperPick.sizes = rs;
                    });
                }}
                onkeydown={(e) => {
                    if (e.key === 'Escape') d.q === '' ? (desk.paperPick = null) : (d.q = '');
                    if (e.key === 'Enter' && found.length) applyPaperSize(found[0]);
                }}
            />
            {#if d.q.trim() !== ''}
                <div class="pickresults">
                    {#each groupByCategory(found) as [cat, rows] (cat)}
                        <div class="pickcat">{cat}</div>
                        {#each rows as r (`${r.w}x${r.h}${r.unit}:${r.name}`)}
                            {@const u = paperUnits(parsePaper(sizeMarker(r) + (d.orient === 'landscape' ? ' landscape' : '')))}
                            {@const t = pickThumb(u)}
                            {@const off = offSheetCount(app.cards, u[0], u[1], vp.docPaged, PAGE_GAP, PG_BOT, (c) => pageCardH(c as PageCard))}
                            <button
                                class="picksize"
                                title="{r.name}{r.aliases.length ? ` (${r.aliases.join(', ')})` : ''} — {r.region} — {r.source}{off ? ` — ${off} card${off > 1 ? 's' : ''} off the sheet` : ''}"
                                onclick={() => applyPaperSize(r)}
                            >
                                <span class="pickthumb"><span class="picksheet" style:width="{t[0]}px" style:height="{t[1]}px"></span></span>
                                <span class="pickname">{r.name}</span>
                                <span class="pickmm">{r.unit === 'px' ? `${r.w}×${r.h}px` : `${r.w}×${r.h}${r.unit}`}</span>
                                {#if off}<span class="pickoff">{off} off</span>{/if}
                            </button>
                        {/each}
                    {:else}
                        <div class="pickcat">no size matches</div>
                    {/each}
                </div>
            {:else}
            <div class="pickgrid">
                {#each PICK_SIZES as s (s)}
                    {@const u = pickUnits(s, d.orient === 'landscape')}
                    {@const t = pickThumb(u)}
                    {@const off = offSheetCount(app.cards, u[0], u[1], vp.docPaged, PAGE_GAP, PG_BOT, (c) => pageCardH(c as PageCard))}
                    <button
                        class="pick"
                        class:cur={s === vp.paper.size && (d.orient === 'landscape') === vp.paper.landscape}
                        title="{pickName(s, d.orient === 'landscape')} — {pickSizeLabel(s)} — {u[0]}×{u[1]} units{off ? ` — ${off} card${off > 1 ? 's' : ''} off the sheet` : ''}"
                        onclick={() => applyPaperPick(s)}
                    >
                        <span class="pickthumb"><span class="picksheet" style:width="{t[0]}px" style:height="{t[1]}px"></span></span>
                        <span class="pickname">{pickName(s, d.orient === 'landscape')}</span>
                        <span class="pickmm">{pickSizeLabel(s)}</span>
                        {#if off}<span class="pickoff">{off} off</span>{/if}
                    </button>
                {/each}
            </div>
            {/if}
            <div class="pickrow">
                <button
                    class="picktog"
                    class:on={d.orient === 'portrait'}
                    onclick={() => (d.orient = 'portrait')}>portrait</button>
                <button
                    class="picktog"
                    class:on={d.orient === 'landscape'}
                    onclick={() => (d.orient = 'landscape')}>landscape</button>
                <span class="picksep"></span>
                <button
                    class="picktog"
                    class:on={d.flip}
                    title="the whole sheet prints upside-down"
                    onclick={() => {
                        d.flip = !d.flip;
                        if (d.flip) d.fliptop = false;
                    }}>upside-down</button>
                <button
                    class="picktog"
                    class:on={d.fliptop}
                    title="the sheet's top half prints turned — the zine fold"
                    onclick={() => {
                        d.fliptop = !d.fliptop;
                        if (d.fliptop) d.flip = false;
                    }}>fold top</button>
            </div>
            <input
                class="pickcustom"
                placeholder="custom — 100x150mm · a5 fliptop · letter"
                bind:value={d.custom}
                onkeydown={(e) => {
                    if (e.key === 'Enter') applyPaperCustom();
                    if (e.key === 'Escape') desk.paperPick = null;
                }}
            />
            {#if d.err}<div class="pickerr">{d.err}</div>{/if}
        </div>
    {/if}
    {#if desk.pageMenu}
        <!-- Page switcher: type to filter, ⏎ opens the match (or creates
             the page), ↑↓ selects, `=name` renames the current page. -->
        <div class="scrim" onclick={() => (desk.pageMenu = false)} role="presentation"></div>
        <div
            class="pagemenu"
            role="dialog"
            aria-label="pages"
            use:dialogFocus
            style:left={desk.pageMenuXY ? `${desk.pageMenuXY.x}px` : undefined}
            style:top={desk.pageMenuXY ? `${desk.pageMenuXY.y}px` : undefined}
            style:right={desk.pageMenuXY ? 'auto' : undefined}
        >
            <input
                use:focusNow
                class="pgq"
                placeholder={ui.readMode ? 'search pages — ⏎ opens · esc closes' : 'page — ⏎ open/create · terms filter, -x hides · =slug renames · esc'}
                aria-label={ui.readMode ? 'search pages' : 'find or create a page'}
                bind:value={desk.pageQuery}
                onkeydown={pageMenuKey}
            />
            <!-- Drag reorder listens on the list, not on each row: a row
                 a keystroke creates then costs no listeners. -->
            <ul
                bind:this={desk.pageMenuListEl}
                ondragstart={(e) => {
                    const id = rowIdAt(e);
                    if (!id) return;
                    desk.pageDragId = id;
                    e.dataTransfer?.setData('text/plain', id);
                }}
                ondragover={(e) => {
                    if (desk.pageDragId) e.preventDefault();
                }}
                ondrop={(e) => {
                    e.preventDefault();
                    const id = rowIdAt(e);
                    if (desk.pageDragId && id) reorderPage(desk.pageDragId, id);
                    desk.pageDragId = null;
                }}
                ondragend={() => (desk.pageDragId = null)}
            >
                <!-- ＋ new sits first: it is the row ⏎ picks for a name no
                     page has, so it shows under the field, not below
                     sixty matches. Its index stays `rows.length`, and
                     ↑↓ wrap, so the keys still walk the rows in order. -->
                {#if desk.pageNewOk}
                    <li>
                        <button
                            class="pgrow new"
                            class:sel={desk.pageSel === desk.filteredPages.length}
                            onclick={() => createFromMenu(desk.pageQuery)}
                        >
                            ＋ {desk.pageQuery.trim()}
                        </button>
                    </li>
                {/if}
                {#each desk.pageGroups as g}
                    {#if g.label}
                        <li class="pghead">{g.label}</li>
                    {/if}
                    {#each g.rows as p (p.id)}
                        {@const snap = snapUrlOf(p.id)}
                        <li data-id={p.id} draggable={!desk.pageQueryOn} class:dragging={desk.pageDragId === p.id}>
                            <!-- A real link: a long press or ⌘-click opens
                                 the page in a new tab (app/links.ts). -->
                            <a
                                class="pgrow"
                                href={pageUrl(p.name)}
                                draggable="false"
                                class:member={p.member}
                                class:deep={p.depth === 2}
                                class:sel={p.id === desk.pageSelId}
                                class:cur={p.id === desk.pageId}
                                onclick={(e) => {
                                    if (!plainClick(e)) return;
                                    e.preventDefault();
                                    void gotoPage(p.id);
                                }}
                            >
                                <!-- The page's published snapshot, same
                                     blob the paint path uses — text
                                     renders first, the picture fades in
                                     when its bytes land. -->
                                {#if snap}
                                    <img class="pgthumb" src={snap} alt="" loading="lazy" in:fade={{ duration: 200 }} />
                                {/if}
                                <!-- The label with its matched letters marked: one
                                     text run and a few spans, escaped (pickrank.ts
                                     hitHtml). -->
                                {#if p.icon}<UiIcon name={p.icon} />{/if}{@html p.html}
                                {#if desk.pageQueryOn && p.label.includes('-')}
                                    <span class="pgtag">{p.stem}</span>
                                {/if}
                                {#if p.content}
                                    <span class="pgtag" title="matched in the page's source, not its name">≡</span>
                                {/if}
                                {#if p.sem}
                                    <span class="pgtag" title="semantic match — EmbeddingGemma 2 cosine {p.cos?.toFixed(2)}">∿</span>
                                {/if}
                            </a>
                            {#if p.members && !desk.pageQueryOn}
                                <button
                                    class="booktag"
                                    title="expand/collapse this book's pages — → on the row works too"
                                    onclick={(e) => {
                                        e.stopPropagation();
                                        expandedBooks[p.id] = !expandedBooks[p.id];
                                    }}
                                >▤ {p.members} {expandedBooks[p.id] ? '▾' : '▸'}</button>
                            {/if}
                        </li>
                    {/each}
                {/each}
                {#if desk.pageQueryOn && desk.filteredPages.length >= (ui.mobile ? MENU_ROWS_PHONE : MENU_ROWS)}
                    <li class="pgmore">the best {ui.mobile ? MENU_ROWS_PHONE : MENU_ROWS} matches; type more to narrow</li>
                {/if}
            </ul>
            <button
                class="pgmap"
                title="the link graph — every page you can read, laid out as a map · m"
                onclick={() => { desk.pageMenu = false; void openGraph(); }}
            >◈ map — explore every page as a graph · m</button>
            {#if !ui.readMode}
            <!-- The reading view keeps the switcher to finding pages:
                 the tool pages and the world placing live in the editing
                 chrome. -->
            <button
                class="pgmap"
                title="toolbar — a meta page: rearrange, recolor, or park each lens's tools · [[toolbar]] opens it too"
                onclick={() => { desk.pageMenu = false; openToolPage(); }}
            ><UiIcon name="settings" /> toolbar — arrange and color the rail</button>
            <button
                class="pgmap"
                title="diff — a meta page: run the same wasm kernel built by llvm and by pliron side by side, stop at the first divergence · [[diff]] opens it too"
                onclick={() => { desk.pageMenu = false; ui.diffPage = true; }}
            >⋔ diff — wasm differential executor</button>
            <button
                class="pgmap"
                title="the world — a 3D copy of the real world where pages stand at their spots · #/@lat,lon opens it · esc comes back"
                onclick={() => goWorld()}
            ><UiIcon name="globe" /> world — walk to your pages</button>
            <button
                class="pgmap"
                title="give this page a spot: the world opens with it in hand — aim to set it down, enter keeps"
                onclick={() => goWorld(desk.shelf.names[desk.pageTarget] ?? undefined)}
            ><UiIcon name="mapPin" /> place this page in the world</button>
            {#if desk.shelf.spot?.[desk.pageTarget]}
                <button
                    class="pgmap"
                    title="the world opens in front of this page's poster"
                    onclick={() => goWorld(undefined, desk.shelf.names[desk.pageTarget] ?? undefined)}
                ><UiIcon name="compass" /> take me to its spot</button>
            {/if}
            <button
                class="pgmap"
                title="every page of yours without a spot gets one on the walls of Marietta College — the shipped pages each on their own slot"
                onclick={() => void anchorUnplaced().then((n) => (app.status = n ? `📍 ${n} pages anchored at Marietta College` : 'every page already has a spot'))}
            >⚓ anchor unplaced pages on the campus</button>
            <button
                class="pgmap"
                title="semantic search — EmbeddingGemma 2 runs locally (WebGPU); first load downloads ~470MB. ∿ rows rank by meaning, not spelling."
                onclick={toggleSem}
            >∿ semantic — {sem.phase === 'off'
                    ? 'off'
                    : sem.phase === 'downloading'
                      ? `downloading — ${sem.detail || '…'}`
                      : sem.phase === 'indexing'
                        ? `indexing — ${sem.indexed} pages${sem.total ? `, ${sem.total} to go` : ''}`
                        : sem.phase === 'error'
                          ? `error — ${sem.detail}`
                          : `on — ${sem.indexed} pages`}</button>
            {/if}
        </div>
    {/if}
    {#if desk.graphOpen}
        <!-- Page graph: every readable page as a node, `[[links]]` as
             edges, books as ELK regions. `hide leaves` folds book
             members + single-link strays into the book root's ×N chip;
             a folded node that matches the query surfaces anyway.
             Simple mode is the switcher's fuzzy multi-term; `adv`
             unlocks field predicates — `book:lphw`, `to:tour`,
             `deg>2`, `leaf`, `orphan`, `-x` excludes. ⏎ opens the
             first match, a node click opens that page, esc. -->
        <div class="scrim" onclick={() => (desk.graphOpen = false)} role="presentation"></div>
        <div
            class="graphpanel"
            role="dialog"
            aria-label="page graph"
            use:dialogFocus
            tabindex={-1}
            onkeydown={graphKey}
        >
            <div class="ckhead">
                <input
                    use:focusNow
                    class="pgq"
                    aria-label="filter the page graph"
                    placeholder={desk.graphAdv
                        ? 'page graph — book:x · to:x · deg>2 · leaf · orphan · -x hides · ⏎ opens'
                        : 'page graph — terms filter, -x hides · adv for book:/to:/deg> · ⏎ opens · esc'}
                    bind:value={desk.graphQuery}
                />
                <label class="gtog" title="fold book members + single-link pages into their root's ×N chip">
                    <input type="checkbox" bind:checked={desk.graphLeaves} onchange={graphFit} /> hide leaves
                </label>
                <label class="gtog" title="predicate terms — book:x · to:x · from:x · link:x · deg>2 · in:<1 · out:0 · root · leaf · member · orphan · cur">
                    <input type="checkbox" bind:checked={desk.graphAdv} /> adv
                </label>
            </div>
            <div class="gwrap">
            {#await import('./MapIdiom.svelte') then { default: MapIdiom }}
                <MapIdiom
                    nodes={desk.graphDraw.nodes}
                    edges={desk.graphDraw.edges}
                    currentId={desk.pageId}
                    cam={desk.graphCam}
                    setCam={(c) => (desk.graphCam = c)}
                    bloomFor={graphBloomItems}
                    open={(id) => void graphGoId(id)}
                    fit={graphFit}
                    chip={graphChip}
                    isRoot={(id) => desk.graphStats.roots.has(id)}
                />
            {/await}
            <!-- Backlinks rail: every page that points at this one —
                 [[links]] and plain-name mentions, scanned over the same
                 shelf the map draws. A row opens that page (map closes
                 like any node click); ↻ rescans. -->
            <div class="blinks" role="list" aria-label="pages linking here">
                <div class="blinkhead">
                    <span>{desk.backBusy ? 'scanning…' : `${desk.backlinks.length} page${desk.backlinks.length === 1 ? '' : 's'} point here`}</span>
                    <button class="mmflip blinkre" title="rescan the shelf" onclick={() => void scanBacklinks()}>↻</button>
                </div>
                <div class="blinklist">
                    {#each desk.backlinks as b (b.id)}
                        <button
                            class="blinkpage"
                            title={`open ${b.name}`}
                            onclick={() => {
                                desk.graphOpen = false;
                                void gotoPage(b.id);
                            }}>{b.name}</button>
                        {#each b.hits as h}
                            <button
                                class="blinkhit"
                                class:mention={h.kind === 'mention'}
                                title={h.kind === 'mention' ? `plain mention in ${b.name} — not a [[link]]` : `open ${b.name}`}
                                onclick={() => {
                                    desk.graphOpen = false;
                                    void gotoPage(b.id);
                                }}
                            >{h.snip}</button>
                        {/each}
                    {:else}
                        <div class="tocempty">{desk.backBusy ? 'scanning the shelf…' : 'no [[links]] or plain mentions point at this page yet'}</div>
                    {/each}
                </div>
            </div>
            </div>
            {#if desk.graphBusy}
                <div class="gbusy">laying out…</div>
            {/if}
            <div class="gfoot">
                {desk.graphDraw.nodes.filter((n) => n.match).length} of {desk.graphNodes.length} pages ·
                {desk.graphDraw.edges.length} links · quick drag pans · hold then drag travels · hover-hold blooms · scroll zooms
            </div>
        </div>
    {/if}
    {#if hist.histOpen}
        <!-- History explorer: every stored state of the page — live
             tip, minute-ring checkpoints, named patches — as a
             thumbnail row in a heritage graph. Edges are version-vector
             ancestry (a merge shows two parents); each row's "+N who"
             is the op delta since its parents. Author and time filters
             collapse rows without cutting the graph — edges re-route
             through hidden ancestors. ⏎ restores (undoable), esc. -->
        <div class="scrim" onclick={() => (hist.histOpen = false)} role="presentation"></div>
        <div
            class="histpanel"
            role="dialog"
            aria-label="page history"
            use:dialogFocus
            tabindex={-1}
            onkeydown={histKey}
        >
            <div class="ckhead histhead">
                <span>history — ⏎ restore · ⎇ branch · switch/merge on ⎇ rows · esc</span>
                <select bind:value={hist.histAuthor} onchange={() => { hist.histSel = 0; histMeasure(); }} aria-label="filter by author">
                    <option value={null}>everyone</option>
                    {#each [...authors(hist.histRows.map((r) => r.node))] as [peer, n] (peer)}
                        <option value={peer}>{peerLabel(peer, hist.histSelf)} · {n} ops</option>
                    {/each}
                </select>
                <select
                    value={hist.histSince}
                    onchange={(e) => { hist.histSince = Number(e.currentTarget.value); hist.histSel = 0; histMeasure(); }}
                    aria-label="filter by time"
                >
                    <option value={0}>all time</option>
                    <option value={Date.now() - 3600_000}>last hour</option>
                    <option value={Date.now() - 86400_000}>last day</option>
                    <option value={Date.now() - 7 * 86400_000}>last week</option>
                </select>
            </div>
            <div class="histlist" bind:this={hist.histListEl}>
                <svg class="histedges">
                    {#each hist.histEdges as ed}
                        <path
                            d="M {ed.x2} {ed.y2} C {ed.x2} {ed.y2 - 14}, {ed.x1} {ed.y1 + 14}, {ed.x1} {ed.y1}"
                            class="histedg {ed.cls}"
                        />
                    {/each}
                </svg>
                {#each hist.histShown as _n, i (_n.key)}
                    {@const r = hist.histRows.find((x) => x.node.key === _n.key)!}
                    <div
                        class="histrow"
                        class:sel={i === hist.histSel}
                        class:patch={r.node.kind === 'patch'}
                        use:histRow={r.node.key}
                        onclick={() => { hist.histSel = i; histMeasure(); }}
                        onkeydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { hist.histSel = i; histMeasure(); } }}
                        role="button"
                        tabindex="-1"
                    >
                            <span
                                class="histdot"
                                class:patch={r.node.kind === 'patch'}
                                class:live={r.node.kind === 'live'}
                            ></span>
                            <canvas class="histthumb" use:histThumb={r.thumb}></canvas>
                            <span class="histmeta">
                                <span class="histlabel">{histLabel(r.node)}</span>
                                <span class="histdelta">{histDelta(r)}</span>
                            </span>
                        {#if i === hist.histSel && r.node.kind !== 'live'}
                            <button
                                class="histrestore"
                                title="diff this stored state against the live page — read-only"
                                onclick={(e) => { e.stopPropagation(); void histDiff(r); }}
                            >Δ</button>
                            <button class="histrestore" onclick={(e) => { e.stopPropagation(); void histRestore(r); }}>restore</button>
                            {#if r.node.kind === 'patch'}
                                <button
                                    class="histrestore"
                                    title="check this patchset out — '{hist.patchBranch}' stashes under its name"
                                    onclick={(e) => { e.stopPropagation(); hist.histOpen = false; void switchPatch(r.node.name!); }}
                                >switch</button>
                                <button
                                    class="histrestore"
                                    title="merge '{r.node.name}' into {hist.patchBranch} — undoable"
                                    onclick={(e) => { e.stopPropagation(); hist.histOpen = false; void mergePatch(r.node.name!, r.node.key); }}
                                >⇤</button>
                            {/if}
                            <button
                                class="histrestore"
                                title="⎇ fork a patchset starting at this state — '{hist.patchBranch}' stashes under its name"
                                onclick={(e) => { e.stopPropagation(); void histBranch(r); }}
                            >⎇</button>
                            {#if net.session?.connected && app.doc && net.session.rosterOf(app.doc.id) && net.session.hub.role(net.session.rosterOf(app.doc.id)!) === 'admin'}
                                <button
                                    class="histrestore"
                                    title="Compact History — the host keeps one copy of this page instead of its edit log; members keep merged copies"
                                    onclick={(e) => { e.stopPropagation(); void histWipe(r); }}
                                ><UiIcon name="broom" /></button>
                            {/if}
                        {/if}
                    </div>
                {/each}
            </div>
        </div>
    {/if}
    {#if acl.capsLens}
        <!-- The capabilities lens — the grant box's `⚡` chip opens it:
             one icon per attributed effect strokes a path from the box
             to each line that needs it (own statements' first lines,
             `use "…"` lines for includes), then stays as a mark. The
             panel lists the needs and edits the same grants the box
             carries. -->
        <div class="scrim" onclick={capsLensClose} role="presentation"></div>
        <svg class="capslens" aria-hidden="true">
            {#each acl.capFlights as f (f.key)}
                <path
                    class="caparc"
                    pathLength="1"
                    d={f.d}
                    style:--capc={f.color}
                    style:animation-delay="{f.delay}ms"
                />
            {/each}
        </svg>
        {#each acl.capFlights as f (f.key)}
            <span
                class="capfly"
                style:offset-path="path('{f.d}')"
                style:--capc={f.color}
                style:animation-delay="{f.delay}ms"
            ><svg class="capg" viewBox="0 0 16 16"><path d={f.g} /></svg></span>
        {/each}
        {#each acl.capMarkXY as m (m.key)}
            <span
                class="capsmark"
                title="needs {m.fx}"
                style:left="{m.x}px"
                style:top="{m.y}px"
                style:--capc={m.color}
                style:animation-delay="{m.delay}ms"><svg class="capg" viewBox="0 0 16 16"><path d={m.g} /></svg></span>
        {/each}
        <div class="capspanel" role="dialog" aria-label="capabilities" use:dialogFocus>
            <div class="ckhead">
                <span class="tbtitle">⚡ capabilities</span>
                <button class="tbx" title="close — esc" onclick={capsLensClose}>✕</button>
            </div>
            {#if acl.capLegend.length}
                <div class="capfx">
                    {#each acl.capLegend as l (l.fx)}
                        <div class="capfxrow" title="{l.fx} — {l.hint}">
                            <span class="capfxico" style:--capc={l.color}><svg class="capg" viewBox="0 0 16 16"><path d={l.g} /></svg></span>
                            <span class="capfxname">{l.fx}</span>
                            <span class="dim">×{l.n} line{l.n === 1 ? '' : 's'}</span>
                        </div>
                    {/each}
                </div>
            {:else}
                <div class="capfx capfxnone dim">{acl.capAuditErr ? `audit failed — ${acl.capAuditErr}` : 'no attributed effects — the page\u2019s code needs no capabilities'}</div>
            {/if}
            <div class="capgrants">
                <h3>grants <span class="dim">— what this page extends</span></h3>
                <div class="capgrow">{@render capGrants()}</div>
            </div>
        </div>
    {/if}
    {#if ui.toolPage}
        <!-- The toolbar meta page — found like a page ([[toolbar]], the
             page menu, the command palette) but edits the rail itself:
             reorder tools, recolor them, park them in the side space.
             Changes write `literate:toolbar` and take effect live. -->
        <div class="scrim" onclick={() => (ui.toolPage = false)} role="presentation"></div>
        <div class="tbpanel" role="dialog" aria-label="toolbar editor" use:dialogFocus>
            <div class="ckhead">
                <span class="tbtitle"><UiIcon name="settings" /> toolbar</span>
                <div class="tbtabs" role="tablist" aria-label="which lens's toolbar" tabindex="-1" onkeydown={tabArrows}>
                    {#each LENSES as l (l.id)}
                        <button
                            class="tb lensbtn"
                            class:active={ui.toolPageLens === l.id}
                            role="tab"
                            aria-selected={ui.toolPageLens === l.id}
                            title={l.hint}
                            onclick={() => (ui.toolPageLens = l.id)}
                        >{l.glyph}<span class="lensname">{l.name}</span></button>
                    {/each}
                </div>
                <button
                    class="tbreset"
                    title="restore this lens's default order and colors"
                    onclick={() => tbReset(ui.toolPageLens)}
                >reset</button>
            </div>
            <div class="tbcols">
                <section
                    class="tbzone"
                    role="list"
                    aria-label="on the rail"
                    ondragover={(e) => ui.tbDrag && e.preventDefault()}
                    ondrop={(e) => {
                        e.preventDefault();
                        if (ui.tbDrag) tbInsert(ui.toolPageLens, ui.tbDrag.ent, toolBars[ui.toolPageLens].order.length, ui.tbDrag.from === 'rail' ? ui.tbDrag.idx : -1);
                        ui.tbDrag = null;
                    }}
                >
                    <h3>the rail <span class="dim">— drag to reorder · drop below to park</span></h3>
                    <ul>
                        {#each toolBars[ui.toolPageLens].order as ent, i (i)}
                            {#if ent === '|'}
                                <li
                                    class="tbrow tbrowdiv"
                                    class:dragging={ui.tbDrag?.from === 'rail' && ui.tbDrag?.idx === i}
                                    draggable="true"
                                    ondragstart={(e) => {
                                        ui.tbDrag = { ent, from: 'rail', idx: i };
                                        e.dataTransfer?.setData('text/plain', ent);
                                    }}
                                    ondragover={(e) => ui.tbDrag && e.preventDefault()}
                                    ondrop={(e) => {
                                        e.preventDefault();
                                        e.stopPropagation();
                                        if (ui.tbDrag) tbInsert(ui.toolPageLens, ui.tbDrag.ent, i, ui.tbDrag.from === 'rail' ? ui.tbDrag.idx : -1);
                                        ui.tbDrag = null;
                                    }}
                                    ondragend={() => (ui.tbDrag = null)}
                                >
                                    <span class="tbbar" aria-hidden="true"></span>
                                    <span class="tbname dim">divider</span>
                                    <button
                                        class="tbx"
                                        title="remove this divider"
                                        onclick={() => tbRemoveDivider(ui.toolPageLens, i)}
                                    >✕</button>
                                </li>
                            {:else}
                                <li
                                    class="tbrow"
                                    class:dragging={ui.tbDrag?.ent === ent && ui.tbDrag?.from === 'rail'}
                                    draggable="true"
                                    ondragstart={(e) => {
                                        ui.tbDrag = { ent, from: 'rail', idx: i };
                                        e.dataTransfer?.setData('text/plain', ent);
                                    }}
                                    ondragover={(e) => ui.tbDrag && e.preventDefault()}
                                    ondrop={(e) => {
                                        e.preventDefault();
                                        e.stopPropagation();
                                        if (ui.tbDrag) tbInsert(ui.toolPageLens, ui.tbDrag.ent, i, ui.tbDrag.from === 'rail' ? ui.tbDrag.idx : -1);
                                        ui.tbDrag = null;
                                    }}
                                    ondragend={() => (ui.tbDrag = null)}
                                >
                                    <span class="tbicon" style:--toolc={toolColor(ui.toolPageLens, ent)}>{@render toolIco(ent)}</span>
                                    <span class="tbname">{TOOL_NAME[ent] ?? ent}</span>
                                    <input
                                        class="tbc"
                                        type="color"
                                        title="{TOOL_NAME[ent] ?? ent}'s color — the icon's quiet hue"
                                        value={tbColorHex(ui.toolPageLens, ent)}
                                        oninput={(e) => tbSetColor(ui.toolPageLens, ent, e.currentTarget.value)}
                                    />
                                    <button
                                        class="tbx"
                                        title="park {TOOL_NAME[ent] ?? ent} — pull it off the rail"
                                        onclick={() => tbPark(ui.toolPageLens, ent)}
                                    >⇣</button>
                                </li>
                            {/if}
                        {:else}
                            <li class="tbempty">empty — drag tools back from the side space</li>
                        {/each}
                    </ul>
                    <button
                        class="tbadddiv"
                        title="add a seam between tool groups"
                        onclick={() => {
                            const o = toolBars[ui.toolPageLens].order;
                            if (o.length && o[o.length - 1] !== '|') o.push('|');
                            saveToolBars();
                        }}
                    >＋ divider</button>
                </section>
                <section
                    class="tbzone tbside"
                    role="list"
                    aria-label="side space — parked tools"
                    ondragover={(e) => ui.tbDrag && e.preventDefault()}
                    ondrop={(e) => {
                        e.preventDefault();
                        if (ui.tbDrag?.from === 'rail')
                            ui.tbDrag.ent === '|' ? tbRemoveDivider(ui.toolPageLens, ui.tbDrag.idx) : tbPark(ui.toolPageLens, ui.tbDrag.ent);
                        ui.tbDrag = null;
                    }}
                >
                    <h3>side space <span class="dim">— parked, off the rail · drag back to return</span></h3>
                    <ul>
                        {#each parkedTools(ui.toolPageLens) as id (id)}
                            <li
                                class="tbrow"
                                class:dragging={ui.tbDrag?.ent === id && ui.tbDrag?.from === 'park'}
                                draggable="true"
                                ondragstart={(e) => {
                                    ui.tbDrag = { ent: id, from: 'park', idx: -1 };
                                    e.dataTransfer?.setData('text/plain', id);
                                }}
                                ondragover={(e) => ui.tbDrag && e.preventDefault()}
                                ondrop={(e) => {
                                    e.preventDefault();
                                    e.stopPropagation();
                                    ui.tbDrag = null;
                                }}
                                ondragend={() => (ui.tbDrag = null)}
                            >
                                <span class="tbicon" style:--toolc={toolColor(ui.toolPageLens, id)}>{@render toolIco(id)}</span>
                                <span class="tbname">{TOOL_NAME[id] ?? id}</span>
                                <input
                                    class="tbc"
                                    type="color"
                                    title="{TOOL_NAME[id] ?? id}'s color"
                                    value={tbColorHex(ui.toolPageLens, id)}
                                    oninput={(e) => tbSetColor(ui.toolPageLens, id, e.currentTarget.value)}
                                />
                            </li>
                        {:else}
                            <li class="tbempty">nothing parked — every tool is on the rail</li>
                        {/each}
                    </ul>
                </section>
            </div>
            <div class="tbfoot dim">saves as you go · esc or click outside to close</div>
        </div>
    {/if}
    {#if ui.worldMode}
        <!-- The world (docs/world.md): fullscreen over everything; the
             module mounts its own canvas + HUD, the host above owns spots. -->
        <div class="worldmode-root" use:worldModeMount={ui.worldMode}></div>
    {/if}
    {#if ui.diffPage}
        <!-- The diff meta page — found like a page ([[diff]], the page
             menu, the command palette): drop the same kernel compiled
             by llvm and by pliron, sweep every shared k_* export, and
             report the first divergence. Blob refs pull .wasm bytes
             from the local vfs store. -->
        <div class="scrim" onclick={() => (ui.diffPage = false)} role="presentation"></div>
        {#await import('./DiffPage.svelte') then { default: DiffPage }}
            <DiffPage
                onclose={() => (ui.diffPage = false)}
                getBlob={async (h) => dataBytes(`blob:${h}`) ?? vfsBlobs.get(h)}
                putBlob={async (b) => {
                    const h = blobHashOf(b);
                    await vfsBlobs.put(h, b);
                    return h;
                }}
            />
        {/await}
    {/if}
    {#if hist.diffView}
        <!-- The shared diff panel (@pierre/diffs, lazy-loaded): merge
             review for interleaved cards, pin-update review for ●
             badges, old-vs-now for history rows. scrim/esc close it;
             the apply row appears only where the spec allows a write. -->
        {#await import('./DiffView.svelte') then { default: DiffView }}
            <DiffView
                title={hist.diffView.title}
                note={hist.diffView.note}
                spec={hist.diffView.spec}
                applyLabel={hist.diffView.applyLabel}
                onApply={hist.diffView.onApply}
                nav={hist.diffView.nav}
                onclose={() => (hist.diffView = null)}
            />
        {/await}
    {/if}
    {#if hist.patchMenu}
        <!-- Patchset picker: named per-page branches, jj-style — leaving
             a patchset stashes its state under its name, so switching is
             always safe. ⏎ switches (or forks the query), `=name`
             renames the selected row, per-row buttons merge/delete. -->
        <div class="scrim" onclick={() => (hist.patchMenu = null)} role="presentation"></div>
        <div class="pagemenu patchmenu" role="dialog" aria-label="patchsets" use:dialogFocus>
            <input
                bind:this={hist.patchInputEl}
                class="pgq"
                aria-label="patchset name"
                placeholder="⎇ patchset — ⏎ switch · new name + ⏎ forks · =name renames"
                bind:value={hist.patchDraft}
                oninput={() => {
                    // an `=name` query renames the selected row rather
                    // than filtering, keep the selection so the rename
                    // lands on the row the user arrowed to.
                    if (!hist.patchDraft.trimStart().startsWith('=')) hist.patchSel = 0;
                }}
                onkeydown={patchMenuKey}
                use:focusNow
            />
            <ul>
                {#each hist.patchRows as r, i}
                    <li>
                        <button
                            class="pgrow"
                            class:sel={i === hist.patchSel}
                            class:cur={r.kind === 'cur'}
                            class:new={r.kind === 'new'}
                            onclick={() => patchPick(r)}
                        >
                            {#if r.kind === 'new'}
                                ＋ {r.name}
                            {:else}
                                ⎇ {r.name}
                                {#if r.kind === 'cur'}
                                    <span class="pgtag">checked out</span>
                                {:else}
                                    <span class="pgtag">{Math.max(1, Math.round(r.bytes / 1024))}KB</span>
                                {/if}
                            {/if}
                        </button>
                        {#if r.kind === 'patch'}
                            <button
                                class="booktag"
                                title="diff '{r.name}' against the live page — read-only"
                                onclick={(e) => {
                                    e.stopPropagation();
                                    void patchDiff(r);
                                }}
                            >Δ</button>
                            <button
                                class="booktag"
                                title="merge '{r.name}' into {hist.patchBranch} — undoable"
                                onclick={(e) => {
                                    e.stopPropagation();
                                    void mergePatch(r.name, r.key);
                                }}
                            >⇤</button>
                            <button
                                class="booktag"
                                title="delete patchset '{r.name}'"
                                onclick={(e) => {
                                    e.stopPropagation();
                                    void deletePatch(r.name, r.key);
                                }}
                            >✕</button>
                        {/if}
                    </li>
                {/each}
            </ul>
        </div>
    {/if}
    {#if hist.pullMenu && hist.docParent}
        <!-- ⎇ upstream menu — the chip's tap target for touch, where
             glyphs need words. Pull-on-demand, follow-toggle, and
             conflict review all live here; SPC f u/f a remain the
             keyboard chords. -->
        <div class="scrim" onclick={() => (hist.pullMenu = false)} role="presentation"></div>
        <div class="pagemenu pullmenu" role="dialog" aria-label="pull upstream" use:dialogFocus>
            <div class="pullhdr">
                ⎇ {hist.docParent.name}
                <span class="pullsub"
                    >{upstream.tracking
                        ? upstream.count
                            ? `${upstream.count} upstream update${upstream.count === 1 ? '' : 's'} to review`
                            : 'up to date'
                        : hist.upstreamStale
                          ? 'upstream is ahead — changes waiting'
                          : 'up to date'}</span
                >
            </div>
            <ul>
                {#if upstream.tracking}
                    <li>
                        <button
                            class="pgrow"
                            data-testid="upstream-menu-review"
                            onclick={() => {
                                hist.pullMenu = false;
                                void upstream.openReview();
                            }}
                        >↑ review &amp; pull upstream updates{upstream.count ? ` (${upstream.count})` : ''}</button>
                    </li>
                    <li>
                        <button
                            class="pgrow"
                            data-testid="upstream-menu-check"
                            onclick={() => {
                                hist.pullMenu = false;
                                void upstream.checkNow();
                            }}
                        >↻ check upstream updates</button>
                    </li>
                {:else if hist.pullPending !== null}
                    <li>
                        <button
                            class="pgrow pullwarn"
                            onclick={() => {
                                hist.pullMenu = false;
                                void pullUpstream();
                            }}
                        >⎇ apply held update — {hist.pullPending} code card{hist.pullPending === 1 ? '' : 's'} would interleave</button>
                    </li>
                {:else}
                    <li>
                        <button
                            class="pgrow"
                            disabled={!hist.upstreamStale}
                            onclick={() => {
                                hist.pullMenu = false;
                                void pullUpstream();
                            }}
                        >↓ pull now — merge their changes{hist.upstreamStale ? '' : ' (nothing new)'}</button>
                    </li>
                {/if}
                {#if !upstream.tracking}
                <li>
                    <button class="pgrow" onclick={() => togglePullAuto()}
                        >{hist.pullMode === 'auto' ? '☑' : '☐'} follow updates — merge as they land{hist.pullMode === 'auto' ? ' · on' : ''}</button
                    >
                </li>
                {/if}
                {#if hist.mergeConflicts.length && hist.mergeConflictPage === app.doc?.id}
                    <li>
                        <button
                            class="pgrow"
                            onclick={() => {
                                hist.pullMenu = false;
                                void reviewNextMergeConflict();
                            }}
                        >⇄ review {hist.mergeConflicts.length} interleaved card{hist.mergeConflicts.length === 1 ? '' : 's'}</button>
                    </li>
                {/if}
            </ul>
        </div>
    {/if}
    {#if ui.cmdMenu}
        <!-- SPC cmd-menu: every command fuzzy-filterable, mnemonic
             chords shown as hints. Typing a chord exactly pins its
             command to the top so Enter is the mnemonic. -->
        <div class="scrim" onclick={() => (ui.cmdMenu = null)} role="presentation"></div>
        <div class="spcmenu cmdmenu" role="dialog" aria-label="commands" use:dialogFocus>
            <input
                class="cmdq"
                role="combobox"
                aria-label="command"
                aria-expanded="true"
                aria-controls="cmdlist"
                aria-autocomplete="list"
                aria-activedescendant={ui.cmdShown.length ? `cmdrow-${ui.cmdSel}` : undefined}
                bind:value={ui.cmdMenu.query}
                oninput={() => (ui.cmdMenu!.sel = 0)}
                placeholder="␣ command — type to filter, ⏎ runs, esc closes"
                use:focusNow
                onkeydown={(e) => {
                    if (e.key === 'Enter') runCmd(ui.cmdSel, e.isTrusted);
                    else if (e.key === 'Escape') ui.cmdMenu = null;
                    else if (e.key === 'ArrowDown') { if (ui.cmdShown.length) ui.cmdMenu!.sel = (ui.cmdSel + 1) % ui.cmdShown.length; e.preventDefault(); }
                    else if (e.key === 'ArrowUp') { if (ui.cmdShown.length) ui.cmdMenu!.sel = (ui.cmdSel - 1 + ui.cmdShown.length) % ui.cmdShown.length; e.preventDefault(); }
                    e.stopPropagation();
                }}
            />
            <!-- display: contents, the rows lay out as the menu's own children -->
            <div id="cmdlist" class="cmdlist" role="listbox" aria-label="commands">
            {#each ui.cmdShown as { cmd }, i}
                <div
                    class="spcrow cmdrow"
                    id="cmdrow-{i}"
                    class:sel={i === ui.cmdSel}
                    class:off={cmd.needsCard && !ui.cmdCardOk}
                    role="option"
                    aria-selected={i === ui.cmdSel}
                    aria-disabled={cmd.needsCard && !ui.cmdCardOk ? 'true' : undefined}
                    tabindex="-1"
                    onpointerdown={(e) => runCmd(i, e.isTrusted)}
                    onpointerenter={() => (ui.cmdMenu!.sel = i)}
                >
                    <kbd>{cmd.chord || '·'}</kbd><span>{cmd.label}</span>
                </div>
            {:else}
                <div class="spcrow dim" role="status"><kbd>—</kbd><span>no match</span></div>
            {/each}
            </div>
        </div>
    {/if}
    {#if ui.consoleOpen}
        <!-- the app console: ` drops a Quake sheet over the top edge.
             A line of Mimas evals on this tab's own session — ws::call
             inside it answers through the body's own ops. ↑/↓ walk
             history, esc or ` closes. r[impl app.console] -->
        <div class="appcon">
            <div class="appconlog" use:keepBottom>
                {#each ui.consoleLog as l}
                    <div class={l.c}>{l.t}</div>
                {/each}
            </div>
            <input
                class="appconin"
                placeholder="mimas — a lone expr echoes its value, ws::call(op, &#123;…&#125;) reaches this body's ops"
                spellcheck="false"
                use:focusNow
                onkeydown={(e) => {
                    e.stopPropagation();
                    if (e.key === 'Escape' || e.key === '`') {
                        e.preventDefault();
                        consoleToggle(false);
                    } else if (e.key === 'Enter' && e.currentTarget.value.trim()) {
                        const v = e.currentTarget.value;
                        e.currentTarget.value = '';
                        void consoleSubmit(v);
                    } else if (e.key === 'ArrowUp') {
                        const v = consoleHistory(-1, e.currentTarget.value);
                        if (v != null) {
                            e.preventDefault();
                            e.currentTarget.value = v;
                        }
                    } else if (e.key === 'ArrowDown') {
                        const v = consoleHistory(1, e.currentTarget.value);
                        if (v != null) {
                            e.preventDefault();
                            e.currentTarget.value = v;
                        }
                    }
                }}
            />
        </div>
    {/if}
    {#if ui.cardPull}
        <!-- The `+` button's pull-out ghost: a card outline riding the
             pointer until the drop plants the kind menu there. -->
        <div class="cardghost" style:left="{ui.cardPull.x}px" style:top="{ui.cardPull.y}px" role="presentation"></div>
    {/if}
    {#if ui.hereMenu}
        <!-- the double-click menu: what to put at the point. Type to
             filter, a row's key letter pins it, ⏎ picks, esc closes. -->
        <div class="scrim clear" onpointerdown={() => (ui.hereMenu = null)} role="presentation"></div>
        <div class="spcmenu cmdmenu heremenu" style:left="{ui.hereMenu.x}px" style:top="{ui.hereMenu.y}px" role="dialog" aria-label="put here" use:dialogFocus>
            <input
                class="cmdq"
                bind:value={ui.hereMenu.query}
                oninput={() => (ui.hereMenu!.sel = 0)}
                placeholder={ui.hereMenu.pick === 'page' ? 'link to a page — type to filter or name a new one' : 'new here — type to filter, ⏎ picks'}
                use:focusNow
                onkeydown={(e) => {
                    if (e.key === 'Enter') hereRun(ui.hereSel);
                    else if (e.key === 'Escape') ui.hereMenu = null;
                    else if (e.key === 'ArrowDown') { if (ui.hereShown.length) ui.hereMenu!.sel = (ui.hereSel + 1) % ui.hereShown.length; e.preventDefault(); }
                    else if (e.key === 'ArrowUp') { if (ui.hereShown.length) ui.hereMenu!.sel = (ui.hereSel - 1 + ui.hereShown.length) % ui.hereShown.length; e.preventDefault(); }
                    e.stopPropagation();
                }}
            />
            <div class="herelist">
                {#each ui.hereShown as it, i (it.label)}
                    <div
                        class="spcrow cmdrow"
                        class:sel={i === ui.hereSel}
                        role="menuitem"
                        tabindex="-1"
                        data-kind={it.label}
                        onpointerdown={(e) => { e.preventDefault(); hereRun(i); }}
                        onpointerenter={() => (ui.hereMenu!.sel = i)}
                    >
                        <kbd>{it.key || '·'}</kbd><span>{it.label}</span><span class="herehint">{it.hint}</span>
                    </div>
                {:else}
                    <div class="spcrow dim"><kbd>—</kbd><span>no match</span></div>
                {/each}
            </div>
        </div>
    {/if}
    {#if ui.textEdit}
        <!-- the canvas-text editor: dblclick a placed text opens it,
             "letter" in the here-menu starts a new one. Fields commit
             on change — one undo step each — esc/scrim closes.
             r[impl draw.text.style] -->
        <div class="scrim clear" onpointerdown={closeTextEdit} role="presentation"></div>
        <div class="spcmenu cmdmenu heremenu textmenu" style:left="{ui.textEdit.x}px" style:top="{ui.textEdit.y}px">
            <input
                class="cmdq"
                placeholder="lettering — what the sheet says"
                bind:value={ui.textEdit.draft.content}
                use:focusNow
                onchange={textEditCommit}
                onkeydown={(e) => {
                    if (e.key === 'Enter') textEditCommit();
                    else if (e.key === 'Escape') closeTextEdit();
                    e.stopPropagation();
                }}
            />
            <div class="textrow">
                <label>size <input type="number" min="6" step="1" bind:value={ui.textEdit.draft.size} onchange={textEditCommit} /></label>
                <label>° <input type="number" step="5" bind:value={ui.textEdit.draft.rot} onchange={textEditCommit} /></label>
                <label><input type="checkbox" bind:checked={ui.textEdit.draft.vertical} onchange={textEditCommit} /> vertical</label>
                <button class="textdel" onclick={textEditDelete}>delete</button>
            </div>
        </div>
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
    {#if ide.notePick}
        <div class="scrim clear" onpointerdown={() => (ide.notePick = null)} role="presentation"></div>
        <div style:position="fixed" style:left="{ide.notePick.x}px" style:top="{ide.notePick.y}px" style:z-index="60">
            {#await import('./NotePicker.svelte') then { default: NotePicker }}
                <NotePicker midi={ide.notePick.midi} pulses={notePulses} onpick={pickNote} onclose={() => (ide.notePick = null)} />
            {/await}
        </div>
    {/if}
    {#if ide.symMenu}
        <!-- click menu: what you can do with this name. No scrim — the
             next click dismisses it *and* does its job (caret, another
             name) instead of being swallowed; the window listener below
             closes it. -->
        <div
            class="symmenu"
            style:left="{ide.symMenu.x}px"
            style:top="{ide.symMenu.y}px"
            role="menu"
            tabindex="-1"
            onkeydown={(e) => {
                if (e.key === 'Escape') ide.symMenu = null;
                e.stopPropagation();
            }}
        >
            <div class="symhead">
                <span class="symkind">{ide.symMenu.kind}</span>
                <b>{ide.symMenu.name}</b>
            </div>
            {#if ide.symMenu.ty}<code class="symty">{ide.symMenu.ty}</code>{/if}
            {#if ide.symMenu.value}
                <!-- the name's current value — drawn when it has a .draw,
                     else its inspect text; a `const` shows its literal -->
                <div class="symval">
                    {#if ide.symMenu.value.specs?.length}
                        <canvas
                            class="symvalview"
                            width="200"
                            height="120"
                            use:specsPaint={{ specs: ide.symMenu.value.specs, view: null, tick: rt.specAssetTick }}
                        ></canvas>
                    {:else}
                        <pre class="symvaltext">{#each meaningSpans(clipInspect(ide.symMenu.value.inspect)) as sp}{#if sp.cls}<span class={sp.cls}>{sp.text}</span>{:else}{sp.text}{/if}{/each}</pre>
                    {/if}
                </div>
            {:else if ide.symMenu.kind === 'local'}
                <div class="symdim">no live value — run (g) or debug (d) first</div>
            {/if}
            {#if ide.symMenu.doc}
                <div class="symdoc">
                    <p>{#each mdInline(ide.symMenu.doc.body) as seg}{#if seg.code}<code>{seg.s}</code>{:else}{seg.s}{/if}{/each}</p>
                    {#if ide.symMenu.doc.example}<pre>{ide.symMenu.doc.example}</pre>{/if}
                    {#if ide.symMenu.doc.book}
                        {@const href = bookUrl(ide.symMenu.doc.book)}
                        <div class="symdim">
                            {#if href}
                                <a class="symsrc" {href} target="_blank" rel="noopener noreferrer">book: {ide.symMenu.doc.book} ↗</a>
                            {:else}
                                book: {ide.symMenu.doc.book}
                            {/if}
                        </div>
                    {/if}
                    {#if ide.symMenu.native && ide.symMenu.src}
                        <div class="symdim"><a class="symsrc" href={safeHref(ide.symMenu.src.url)} target="_blank" rel="noopener noreferrer">{ide.symMenu.src.file}:{ide.symMenu.src.line} ↗</a></div>
                    {/if}
                </div>
            {:else if ide.symMenu.native}
                <div class="symdim">built in — {#if ide.symMenu.src}<a class="symsrc" href={safeHref(ide.symMenu.src.url)} target="_blank" rel="noopener noreferrer">{ide.symMenu.src.file}:{ide.symMenu.src.line} ↗</a>{:else}no source here{/if}, uses below</div>
            {/if}
            <div class="symactions">
                {#if ide.symMenu.popOut}
                    <button onclick={popOutTable}>⇱ pop out as an editable table card</button>
                {/if}
                {#if ide.symMenu.name.startsWith('show_')}
                    <button onclick={() => jumpToShowOut(ide.symMenu!.name)}>→ go to output</button>
                {/if}
                {#if rt.liveDraws[ide.symMenu.name]?.length}
                    <button onclick={() => { toggleVizPin(ide.symMenu!.name); ide.symMenu = null; }}>
                        {isVizShown(ide.symMenu.name) ? 'hide picture' : '⊞ show picture beside the code'}
                    </button>
                {/if}
                {#each ide.symMenu.sites.filter((s) => s.isDeclaration).slice(0, 1) as d}
                    <button onclick={() => { symReveal(d); ide.symMenu = null; }}>go to definition</button>
                {/each}
                {#if !ide.symMenu.native && !ide.symMenu.foreign}
                    <button onclick={() => ide.symMenu && (ide.symMenu.renaming = !ide.symMenu.renaming)}>rename…</button>
                {/if}
                {#if ide.symMenu.ty === 'bool' && ide.symMenu.sites.some((s) => s.isDeclaration)}
                    <button onclick={openEnumForm}>bool → enum…</button>
                {/if}
                {#if ide.symMenu.kind === 'function' && !ide.symMenu.native && !ide.symMenu.foreign && ide.symMenu.sites.some((s) => s.isDeclaration)}
                    <button onclick={() => void symLoopToTailRecurse()}>→ tail_recurse</button>
                {/if}
            </div>
            {#if ide.symMenu.enumForm}
                <div class="symenum">
                    <label>enum <input bind:value={ide.symMenu.enumForm.ename} use:focusNow /></label>
                    <label>true <input bind:value={ide.symMenu.enumForm.vt} /></label>
                    <label>false <input bind:value={ide.symMenu.enumForm.vf} /></label>
                    <label>param <input bind:value={ide.symMenu.enumForm.pname} /></label>
                    <button onclick={() => void commitEnum()}>apply</button>
                </div>
            {/if}
            {#if ide.symMenu.renaming}
                <div class="symrename">
                    <input
                        bind:value={ide.symMenu.draft}
                        use:focusNow
                        onkeydown={(e) => {
                            if (e.key === 'Enter') symRename();
                        }}
                    />
                    <button onclick={symRename}>apply to {ide.symMenu.sites.length}</button>
                </div>
            {/if}
            {#if ide.symMenu.sites.length || ide.symMenu.foreign}
            <div class="symuses">
                <div class="symdim">
                    {ide.symMenu.sites.length} use{ide.symMenu.sites.length === 1 ? '' : 's'}{ide.symMenu.foreign
                        ? ` (+${ide.symMenu.foreign} in included pages)`
                        : ''}
                </div>
                {#each ide.symMenu.sites as s}
                    <button class="symuse" class:decl={s.isDeclaration} onclick={() => symReveal(s)}>
                        <span class="symline">{s.cardLine}</span><span class="symtext">{s.text}</span>
                    </button>
                {/each}
            </div>
            {/if}
        </div>
    {/if}
    {#if ide.ckOps}
        <!-- A failing check's operands, the values themselves: each
             operand's Inspect tree beside the picture its own `draw`
             pact made — the example a check keeps, not just
             "assertion failed". Same popover family as .symmenu. -->
        <div
            class="ckops"
            style:left="{ide.ckOps.x}px"
            style:top="{ide.ckOps.y}px"
            role="dialog"
            tabindex="-1"
            onkeydown={(e) => {
                if (e.key === 'Escape') ide.ckOps = null;
                e.stopPropagation();
            }}
        >
            <div class="symhead">
                <span class="mark fail">✕</span>
                <b>{ide.ckOps.r.name}</b>
                <button
                    class="ckops-line"
                    title="go to the check line"
                    onclick={() => {
                        const r = ide.ckOps!.r;
                        ide.ckOps = null;
                        jumpCheck(r);
                    }}
                >{ide.ckOps.r.page ? `${ide.ckOps.r.page}:` : ''}line {ide.ckOps.r.line} →</button>
            </div>
            {#if ide.ckOps.r.message}<div class="ckops-msg">{ide.ckOps.r.message}</div>{/if}
            {#each ide.ckOps.r.operands ?? [] as op, i}
                {@const drawn = (ide.ckOps.r.draws?.[i] ?? null) as unknown as LiveSpec[] | null}
                <div class="ckop">
                    {#if drawn?.length}
                        <canvas
                            class="ckopview"
                            width="180"
                            height="120"
                            use:specsPaint={{ specs: drawn, view: null, tick: rt.specAssetTick }}
                        ></canvas>
                    {/if}
                    <div class="ckopval">
                        <span class="ckoplab">{ckOpLabel(ide.ckOps.r, i)}</span>
                        {@html inspectHtml(op)}
                    </div>
                </div>
            {/each}
        </div>
    {/if}
    {#if ide.peekArrow}
        <svg class="peekarrow">
            <line x1={ide.peekArrow.x1} y1={ide.peekArrow.y1} x2={ide.peekArrow.x2} y2={ide.peekArrow.y2} />
            <circle cx={ide.peekArrow.x2} cy={ide.peekArrow.y2} r="4" />
        </svg>
    {/if}
    {#if ide.extractName}
        <!-- extract-function name prompt, floating at the selection -->
        <div class="extractpop" style:left="{ide.extractName.x}px" style:top="{ide.extractName.y}px">
            <span>extract fn</span>
            <!-- svelte-ignore a11y_autofocus -->
            <input
                bind:value={ide.extractDraft}
                autofocus
                onkeydown={(e) => {
                    if (e.key === 'Enter') commitExtract();
                    else if (e.key === 'Escape') {
                        const cid = ide.extractName?.cardId;
                        ide.extractName = null;
                        if (cid) cardViews.get(cid)?.focus();
                    }
                    e.stopPropagation();
                }}
            />
        </div>
    {/if}
    {#if ide.codeDrag}
        <!-- a code drag: the grabbed text rides the pointer, each refactoring
             it could land in marks where the text would go; the nearest within
             reach is lit and named -->
        {#each ide.codeDrag.zones as z (z.idx)}
            <div
                class="cdrag-zone"
                class:active={ide.codeDrag.active === z.idx}
                class:caret={z.w <= 3}
                style:left="{z.x}px"
                style:top="{z.y}px"
                style:width="{z.w}px"
                style:height="{z.h}px"
                title={ide.codeDrag.cands[z.idx].label}
            ></div>
        {/each}
        <div class="cdrag-ghost" style:left="{ide.codeDrag.x + 10}px" style:top="{ide.codeDrag.y + 10}px">
            <span class="cdrag-what">{ide.codeDrag.what}</span>
            {#if ide.codeDrag.active !== null}
                <span class="cdrag-label">{ide.codeDrag.cands[ide.codeDrag.active].label}</span>
            {:else}
                <span class="cdrag-label dim">{ide.codeDrag.zones.length} place{ide.codeDrag.zones.length === 1 ? '' : 's'} it can go</span>
            {/if}
        </div>
    {/if}
    {#if ide.selBtn}
        <!-- refactor affordance at the selection's cursor-side corner;
             pointerdown keeps the editor selection alive -->
        <button
            class="selbtn"
            style:left="{ide.selBtn.x}px"
            style:top="{ide.selBtn.y}px"
            onpointerdown={(e) => {
                e.preventDefault(); // keep the editor selection + focus
                openRefac();
            }}
            title="refactor selection"
        >✂</button>
    {/if}
    {#if ide.refac}
        <div class="scrim clear" onpointerdown={() => (ide.refac = null)} role="presentation"></div>
        <div
            class="symmenu refacmenu"
            style:left="{ide.refac.x}px"
            style:top="{ide.refac.y}px"
            role="menu"
            tabindex="-1"
            onkeydown={(e) => {
                if (e.key === 'Escape') ide.refac = null;
                e.stopPropagation();
            }}
        >
            <div class="symhead">
                <span class="symkind">selection</span>
                <b>{ide.refac.to - ide.refac.from} chars</b>
            </div>
            {#if !ide.refac.plan}
                <div class="symactions">
                    <button onclick={() => void runSimplify()}>simplify — fold the repetition into a fn</button>
                    <button onclick={() => void runLoopToTailRecurse()}>→ tail_recurse — rewrite loop / recursion as Recur</button>
                </div>
            {:else}
                <div class="symdim">{ide.refac.plan.summary}</div>
                <div class="symrename">
                    <input
                        bind:value={ide.refac.draft}
                        use:focusNow
                        onkeydown={(e) => {
                            if (e.key === 'Enter') void commitSimplify();
                        }}
                    />
                    <button onclick={() => void commitSimplify()}>apply</button>
                </div>
                <div class="symuses">
                    {#each ide.refac.plan.params as p}
                        <div class="symdim refacparam">
                            <code>{p.name}{p.ty ? `: ${p.ty}` : ''}</code> — {p.args.join(' | ')}
                        </div>
                    {/each}
                </div>
            {/if}
            {#if ide.refac.err}<div class="symdim">{ide.refac.err}</div>{/if}
        </div>
    {/if}
    {#if crd.dataQuery}
        {@const dqCard = app.cards.find((c) => c.id === crd.dataQuery?.cardId)}
        {@const dqPrev = dqCard ? csvPreview(dataCsv(dqCard.text)) : null}
        {#if dqCard && dqPrev}
            <div class="scrim clear" onpointerdown={() => (crd.dataQuery = null)} role="presentation"></div>
            <div
                class="symmenu dqmenu"
                style:left="{crd.dataQuery.x}px"
                style:top="{crd.dataQuery.y}px"
                role="dialog"
                tabindex="-1"
                onkeydown={(e) => {
                    if (e.key === 'Escape') crd.dataQuery = null;
                    e.stopPropagation();
                }}
            >
                {#await import('./DataQuery.svelte') then { default: DataQuery }}
                    <DataQuery
                        name={dataName(dqCard.text)}
                        fname={freeShowName(dataName(dqCard.text))}
                        header={dqPrev.rows[0] ?? []}
                        rows={dqPrev.rows.slice(1)}
                        onemit={(src) => emitDataCard(dqCard.id, 'code', src)}
                        onemitChart={(spec) => emitDataCard(dqCard.id, 'chart', spec)}
                        onclose={() => (crd.dataQuery = null)}
                    />
                {/await}
            </div>
        {/if}
    {/if}
    {#if ui.bookmarkMenu}
        <div class="scrim" onclick={() => (ui.bookmarkMenu = false)} role="presentation"></div>
        <div class="spcmenu bookmarkmenu">
            <div class="spchead">marks — <code>m&lt;a-z&gt;</code> sets, <code>`x</code>/<code>'x</code> jumps</div>
            {#if ui.bookmarkRows && ui.bookmarkRows.length}
                {#each ui.bookmarkRows as r}
                    <div class="spcrow">
                        <kbd>`{r.m}</kbd>
                        <span>line {r.line}</span>
                    </div>
                {/each}
            {:else if ui.bookmarkRows}
                <div class="spcrow dim"><kbd>—</kbd><span>no marks in this card — press m then a letter</span></div>
            {:else}
                <div class="spcrow dim"><kbd>—</kbd><span>focus a code card first</span></div>
            {/if}
        </div>
    {/if}
    {#if ui.runsPanel}
        <div class="scrim" onclick={() => (ui.runsPanel = false)} role="presentation"></div>
        <div class="runspanel">
            <div class="spchead">run targets — uncheck to mute a session's input</div>
            {#each game.gameSess as s}
                <label class="runrow">
                    <input type="checkbox" checked={!ui.runMuted.has(s.slot)} onchange={() => toggleRun(s.slot)} />
                    <span>{s.name}</span>
                    <span class="dim">slot {s.slot} · {s.frames}f</span>
                </label>
            {:else}
                <div class="spcrow dim"><span>no sessions running — g starts</span></div>
            {/each}
            <div class="runq">
                <select bind:value={ui.runQueryKind}>
                    <option value="uses">uses</option>
                    <option value="reads">reads</option>
                    <option value="writes">writes</option>
                </select>
                <input bind:value={ui.runQuery} placeholder="symbol — e.g. score" />
            </div>
            {#each ui.runHits as r}
                <div class="rungrp">
                    <div class="rungrpname">{r.sess.name}</div>
                    {#each r.hits.slice(0, 12) as h}
                        <div class="spcrow runhit">
                            <kbd class:write={h.write}>{h.write ? 'w' : 'r'}</kbd>
                            <span>{h.line}: {h.text}</span>
                        </div>
                    {/each}
                    {#if r.hits.length > 12}<div class="spcrow dim"><span>+{r.hits.length - 12} more</span></div>{/if}
                </div>
            {/each}
        </div>
    {/if}
    {#if sonif.panel}
        <!-- The firing-lines mixer — no scrim: a monitor stays open
             and usable while the page runs. Rows are sites (a fn's
             distinct source spans); click a line to mute the site,
             a name to mute the voice. Dim rows fired but were filtered
             by the ear scope. -->
        <div class="sonifpanel">
            <div class="spchead">
                firing lines — click a line to mute it, a name to mute its voice
                {#if sonif.muteCount}
                    <button
                        class="sonifclear"
                        title="clear every mute"
                        onclick={sonifUnmuteAll}
                    >unmute {sonif.muteCount}</button>
                {/if}
            </div>
            {#each sonif.rows as r (r.key)}
                <div
                    class="sonifrow"
                    class:mut={r.mut || r.fnMut}
                    class:off={!r.on && !r.mut && !r.fnMut}
                >
                    <i
                        class="pulse"
                        style:opacity={0.12 + 0.88 * r.hot}
                        style:transform="scale({0.7 + 0.5 * r.hot})"
                    ></i>
                    <button
                        class="soniffn"
                        class:mut={r.fnMut}
                        title="{r.name} — {r.fnMut ? 'unmute' : 'mute'} this voice"
                        onclick={() => sonifMuteFn(r.name)}
                    >{#if sonifMulti()}{r.who}·{/if}{r.name.split('::').pop()}</button>
                    <button
                        class="sonifline"
                        title={r.mut ? 'unmute this site' : 'mute this site'}
                        onclick={() => sonifMuteSite(r)}
                    >{r.line ? `:${r.line}` : r.file > 0 && r.file < 0xffff ? `f${r.file}` : '·'}{r.text ? ` ${r.text}` : ''}</button>
                </div>
            {:else}
                <div class="spcrow dim">
                    <span>{game.gameOn || play.dbgOn ? 'silent — nothing in scope is firing' : 'run `g` or debug `d` — firing lines land here'}</span>
                </div>
            {/each}
        </div>
    {/if}
    {#if fx.panel}
        {#await import('./FilterPanel.svelte') then { default: FilterPanel }}
            <FilterPanel />
        {/await}
    {/if}
</div>

<!-- r[impl app.nav.recenter] The way back: a compass pinned to the corner,
     always available. Pan or zoom into the empty space past every sheet
     and card and it lights up, its arrow turning toward wherever the
     content box's middle lies; one click zooms out until the content
     fits (never in — a close read keeps its scale) and centers on it. -->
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

{#if ui.memo}
    <!-- The memo prints instead of the sheet. A paged document keeps its
         digital page cuts (`break` blocks) so page N prints as page N. -->
    <div id="print-memo" class:paged={ui.memo.paged} class:a7={ui.memo.paged && ui.memo.fmt === 'a7'}>
        {#if !ui.memo.paged}
            <div class="memo-head"><span>{ui.memo.title}</span><span>{ui.memo.date}</span></div>
        {/if}
        {#each ui.memo.blocks as b}
            {#if b.kind === 'break'}
                <div class="memo-break"></div>
            {:else if b.kind === 'head'}
                <h2 class="memo-h">{b.text}</h2>
            {:else if b.kind === 'code'}
                <pre class="memo-code">{b.text}</pre>
            {:else if b.kind === 'mcq'}
                <!-- a multiple-choice cell: the question, each option
                     behind a circle the reader fills on paper -->
                <div class="memo-mcq">
                    <div class="memo-wbq">{b.m.question}</div>
                    {#each b.m.options as o}
                        <div class="memo-opt"><span class="memo-bub">{b.m.pick === o.key ? '●' : '○'}</span><span class="memo-okey">{o.key})</span> {o.label}</div>
                    {/each}
                    {#if b.m.lines > 0}
                        <div class="memo-lines">{#each { length: b.m.lines } as _}<div class="memo-line"></div>{/each}</div>
                    {/if}
                </div>
            {:else if b.kind === 'answer'}
                <!-- a free-response cell: the question, what the reader
                     typed if anything, then its ruled write-in space -->
                <div class="memo-ans">
                    {#if b.a.question}<div class="memo-wbq">{b.a.question}</div>{/if}
                    {#if b.a.response}<pre class="memo-resp">{b.a.response}</pre>{/if}
                    <div class="memo-lines">{#each { length: Math.max(b.a.lines, b.a.response.split('\n').length) } as _}<div class="memo-line"></div>{/each}</div>
                </div>
            {:else if b.kind === 'lines'}
                <div class="memo-lines">{#each { length: b.n } as _}<div class="memo-line"></div>{/each}</div>
            {:else if b.kind === 'img'}
                <canvas class="memo-img" use:blit={b.canvas} style:width="{(b.w * ui.memo.mm).toFixed(1)}mm"></canvas>
            {:else if b.kind === 'svg'}
                <div class="memo-svg" style:width="{(b.w * ui.memo.mm).toFixed(1)}mm">{@html b.svg}</div>
            {:else if b.kind === 'table'}
                <table class="memo-table" style:font-size="{(ui.memo.paged ? 16 * ui.memo.mm : 8 * 0.3528).toFixed(2)}mm">
                    <caption>{b.name}</caption>
                    <tbody>
                        {#if ui.memo.paged && !b.plain && b.rows.length > 7 && b.rows[0].length <= 4}
                            {#each b.rows[0] as h, ci}
                                <tr><th>{h}</th>{#each b.rows.slice(1) as row}<td>{row[ci]}</td>{/each}</tr>
                            {/each}
                        {:else}
                            {#each b.rows as row, ri}
                                <tr>{#each row as v}{#if ri === 0}<th>{v}</th>{:else}<td>{v}</td>{/if}{/each}</tr>
                            {/each}
                        {/if}
                    </tbody>
                </table>
            {/if}
        {/each}
    </div>
{/if}

{#if ui.printSpec}
    <div id="print-sheet" class:fit={ui.printFit && !ui.printSpec.page} class:truesize={!!ui.printSpec.page}>
        {#each ui.printSpec.sheets as sheet}
            <div class="cropbox" style:height={ui.printSpec.page ? `${ui.printSpec.page[1]}mm` : null}>
                <div class="psheet" style:width="{sheet.w}px" style:height="{sheet.h}px">
                    <canvas use:blit={sheet.ink}></canvas>
                    <div class="psheetdom" use:mountNode={sheet.dom}></div>
                </div>
            </div>
        {/each}
    </div>
{/if}

<div class="sronly" role="status" aria-atomic="true">
    {#if m.callMicLive && m.callCameraLive}Mic and camera live{:else if m.callMicLive}Mic live{:else if m.callCameraLive}Camera live{/if}
</div>
{#if m.callMicLive || m.callCameraLive}
    <div class="call-capture-border" aria-hidden="true"></div>
{/if}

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
        right: 12px;
        bottom: max(12px, env(safe-area-inset-bottom));
        width: 34px;
        height: 34px;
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
        gap: 4px;
        padding: 5px;
        border-radius: 14px;
        background: var(--bg);
        border: 1px solid var(--text);
    }
    .drawing-tools button {
        min-height: 44px;
        padding: 0 9px;
        border-radius: 8px;
        background: transparent;
        color: var(--text);
    }
    .drawing-tools button[aria-pressed='true'] { outline: 2px solid currentColor; outline-offset: -3px; }
    .drawing-tools .focus-swatch { width: 44px; background: var(--ink); }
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
       cascade order: later files win ties. */
    @import './app/styles/fonts.css';
    @import './app/styles/theme.css';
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
    @import './app/styles/cards-repl.css';
    @import './app/styles/cards-chart.css';
    @import './app/styles/cards-container.css';
    @import './app/styles/cardbar.css';
    @import './app/styles/cards-sprite-level.css';
    @import './app/styles/cards-audio-hw.css';
    @import './app/styles/cards-flip.css';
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

</style>
