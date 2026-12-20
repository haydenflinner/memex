<script lang="ts">
    import UiIcon from './UiIcon.svelte';
    import { tick } from 'svelte';
    import { meaningSpans } from './meaning';
    import { sem } from './sembed.svelte';
    import { type PageCard } from './page';
    import { fx } from './app/state/fx.svelte';
    import { mdInline, bookUrl } from './worddocs';
    import { dataBytes } from './media';
    import { sonifMuteSite, sonifMuteFn, sonifUnmuteAll, sonif, sonifMulti } from './sonif.svelte';
    import { dataName, dataCsv, csvPreview } from './datakit';
    import { inspectHtml } from './inspectkit';
    import { fade } from 'svelte/transition';
    import { blobHashOf } from './blobhash';
    import { upstream } from './app/upstream.gen.svelte';
    import { files } from './app/state/files.svelte';
    import { audit } from './app/state/audit.svelte';
    import { safeHref } from './urlsafe';
    import { authors, peerLabel } from './histkit';
    import { LENSES, TOOL_NAME } from './lenses';
    import { cardViews } from './app/cardreg';
    import { type LiveSpec } from './app/specgeom';
    import { histLabel, histThumb, histRow } from './app/history';
    import { toolBars, saveToolBars, tbReset, tbSetColor, tbRemoveDivider, tbInsert, parkedTools } from './app/toolbars.svelte';
    import { acl } from './app/state/acl.svelte';
    import { app } from './app/state/app.svelte';
    import { av } from './app/state/av.svelte';
    import { crd } from './app/state/crd.svelte';
    import { desk, MENU_ROWS, MENU_ROWS_PHONE } from './app/state/desk.svelte';
    import { game } from './app/state/game.svelte';
    import { hist } from './app/state/hist.svelte';
    import { ide } from './app/state/ide.svelte';
    import { net } from './app/state/net.svelte';
    import { play } from './app/state/play.svelte';
    import { rt } from './app/state/rt.svelte';
    import { ui } from './app/state/ui.svelte';
    import { vp } from './app/state/vp.svelte';
    import { deskmode } from './app/state/deskmode.gen.svelte';
    import { setMobileMode, applyPaperPick, applyPaperCustom, applyPaperSize, pageCardH } from './app/paper';
    import { PICK_SIZES, pickUnits, pickName, pickSizeLabel, dimensionLabel, pickThumb, offSheetCount } from './app/paperpick';
    import { searchSizes, groupByCategory, sizeMarker } from './sizelist';
    import { sizeList } from './app/sizesrc';
    import { parsePaper, paperUnits } from './papersize';
    import { expandedBooks, toggleSem, pageMenuKey, createFromMenu } from './app/pagemenu.svelte';
    import { reorderPage } from './app/pagetitle';
    import { pick, rowIdAt } from './app/pick';
    import { localTile } from './app/peers';
    import { focusEl } from './app/fonts';
    import { toolColor, tbColorHex, openToolPage, tbPark } from './app/lens';
    import { focusNow, runCmd } from './app/cmdmenu';
    import { commitExtract, openRefac, runSimplify, commitSimplify, runLoopToTailRecurse } from './app/refactor';
    import { toggleRun } from './app/runs';
    import { PAGE_GAP, PG_BOT } from './app/containers';
    import { vfsBlobs, snapUrlOf } from './app/snap';
    import { freeShowName, emitDataCard } from './app/datacards';
    import { capsLensClose } from './app/capsui';
    import { hereRun } from './app/heremenu';
    import { textEditCommit, textEditDelete, closeTextEdit } from './app/textedit';
    import { nav } from './app/navigate.svelte';
    import { anchorUnplaced, goWorld, worldModeMount } from './app/world';
    import { gotoPage } from './app/pages';
    import { graphChip, openGraph, graphFit, graphKey, graphBloomItems, graphGoId } from './app/graph';
    import { histMeasure, histDelta, histBranch, histWipe, histRestore, histKey } from './app/histpanel.svelte';
    import { switchPatch, mergePatch, pullUpstream, togglePullAuto, patchMenuKey, patchPick, reviewNextMergeConflict } from './app/patches';
    import { histDiff, patchDiff, deletePatch } from './app/review';
    import { pageUrl, plainClick } from './app/links';
    import { scanBacklinks } from './app/backlinks';
    import { dialogFocus, tabArrows } from './app/dialogfocus';
    import { symReveal, openEnumForm, commitEnum, symLoopToTailRecurse, notePulses, pickNote, popOutTable, symRename } from './app/symmenu.svelte';
    import { jumpToShowOut } from './app/assets';
    import { isVizShown, toggleVizPin } from './app/viz.svelte';
    import { pickGame, playMenuKey } from './app/gamestart';
    import { clipInspect } from './app/debugger';
    import { specsPaint } from './app/specdraw';
    import { consoleToggle, consoleSubmit, consoleHistory, keepBottom } from './app/console';
    import { ckOpLabel, jumpCheck } from './app/checks';
    import { photoChosen } from './app/importexport';
    import { closeCam, snapCam } from './app/webcam';
    import type { Snippet } from 'svelte';

    let { capGrants }: { capGrants: Snippet } = $props();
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
        <div class="scrim" style:z-index={99} onclick={() => (desk.paperPick = null)} role="presentation"></div>
        <div class="paperpick" role="dialog" aria-label="Page setup">
            <div class="pickrow"><strong>Page setup</strong>
                <button class="picktog" style:margin-left="auto" onclick={() => desk.paperPick = null}>Done</button>
            </div>
            <div class="pickrow">On phones
                <button class="picktog" disabled={ui.editLocked} onclick={() => setMobileMode('')}>Automatic</button>
            </div>
            <div class="phone-options">
                {#each [['reflow', 'Reflow', 'Single column'], ['sheet', 'Keep sheet', 'Pan and zoom'], ['play', 'Play', 'Open the stage']] as option}
                    <button class="picktog" class:on={d.mobile === option[0]} data-mobile={option[0]}
                        aria-pressed={d.mobile === option[0]} disabled={ui.editLocked}
                        onclick={() => setMobileMode(option[0])}>{option[1]}<small>{option[2]}</small></button>
                {/each}
            </div>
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
                                <span class="pickmm">{dimensionLabel(r.w, r.h, r.unit, d.orient === 'landscape')}</span>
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
                        class:cur={!vp.infinite && s === (vp.paper.label || vp.paper.size) && (d.orient === 'landscape') === vp.paper.landscape}
                        title="{pickName(s, d.orient === 'landscape')} — {pickSizeLabel(s, d.orient === 'landscape')} — {u[0]}×{u[1]} units{off ? ` — ${off} card${off > 1 ? 's' : ''} off the sheet` : ''}"
                        onclick={() => applyPaperPick(s)}
                    >
                        <span class="pickthumb"><span class="picksheet" style:width="{t[0]}px" style:height="{t[1]}px"></span></span>
                        <span class="pickname">{pickName(s, d.orient === 'landscape')}</span>
                        <span class="pickmm">{pickSizeLabel(s, d.orient === 'landscape')}</span>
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
                placeholder="Custom width × height, e.g. 100x150mm"
                bind:value={d.custom}
                onkeydown={(e) => {
                    if (e.key === 'Enter') applyPaperCustom();
                    if (e.key === 'Escape') desk.paperPick = null;
                }}
            />
            <div class="pickrow">
                <button class="picktog" onclick={() => applyPaperCustom()}>Apply custom size</button>
                <button class="picktog" class:on={vp.infinite} onclick={() => applyPaperPick('infinite')}>Infinite</button>
            </div>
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
    {#if game.playMenu && !deskmode.legacyRail}
        <div class="scrim" onclick={() => (game.playMenu = null)} role="presentation"></div>
        <ul
            class="playmenu"
            style="position:fixed;top:64px;left:50%;transform:translateX(-50%);"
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
                placeholder="Search commands"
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
                    {#if !cmd.id.startsWith('basic.')}<kbd>{cmd.chord || '·'}</kbd>{/if}<span>{cmd.label}</span>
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
                {#if ide.symMenu.sourceReveal}
                    <button onclick={() => navigator.clipboard.writeText(ide.symMenu!.name)}>copy name</button>
                {:else}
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
                {/if}
                {#each ide.symMenu.sites.filter((s) => s.isDeclaration).slice(0, 1) as d}
                    <button onclick={() => { symReveal(d); ide.symMenu = null; }}>go to definition</button>
                {/each}
                {#if !ide.symMenu.sourceReveal}
                    {#if !ide.symMenu.native && !ide.symMenu.foreign}
                        <button onclick={() => ide.symMenu && (ide.symMenu.renaming = !ide.symMenu.renaming)}>rename…</button>
                    {/if}
                    {#if ide.symMenu.ty === 'bool' && ide.symMenu.sites.some((s) => s.isDeclaration)}
                        <button onclick={openEnumForm}>bool → enum…</button>
                    {/if}
                    {#if ide.symMenu.kind === 'function' && !ide.symMenu.native && !ide.symMenu.foreign && ide.symMenu.sites.some((s) => s.isDeclaration)}
                        <button onclick={() => void symLoopToTailRecurse()}>→ tail_recurse</button>
                    {/if}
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
                        onemitChart={(spec) => emitDataCard(dqCard.id, 'prose', spec)}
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

<style>
    @import './app/styles/paperpick.css';
    @import './app/styles/page-menu.css';
    @import './app/styles/page-menu-books.css';
    @import './app/styles/graph-panel.css';
    @import './app/styles/graph-map.css';
    @import './app/styles/history.css';
    @import './app/styles/caps.css';
    @import './app/styles/toolbar.css';
    @import './app/styles/toolbar-editor.css';
    @import './app/styles/command-menus.css';
    @import './app/styles/console.css';
    @import './app/styles/symbol-viz.css';
    @import './app/styles/checks.css';
    @import './app/styles/code-drag.css';
    @import './app/styles/runs-panel.css';
    @import './app/styles/cards-data.css';
    @import './app/styles/rail.css';
    @import './app/styles/rail-controls.css';
    @import './app/styles/call.css';
    @import './app/styles/social-doors.css';
</style>
