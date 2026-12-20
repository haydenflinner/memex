<script lang="ts">
    import UiIcon from './UiIcon.svelte';
    import { tick } from 'svelte';
    import { meaningSpans } from './meaning';
    import { plotDivergence, plotReadout } from './rpplot';
    import { listenToggle, sonif } from './sonif.svelte';
    import { cardFluid, geo as cardGeoUi, AL_TITLES, alignCards, xfScrimRects } from './cardgeo.svelte';
    import { fade } from 'svelte/transition';
    import { safeHref } from './urlsafe';
    import { GAME_FIELD } from './app/gamesess';
    import { tpSetEdge, tpBind, TP_LANE_H, TP_PLOT_H, TP_RULER_H, tpRep, TP_W } from './app/tape';
    import { portalPaint } from './app/portal';
    import { app } from './app/state/app.svelte';
    import { av } from './app/state/av.svelte';
    import { crd } from './app/state/crd.svelte';
    import { desk } from './app/state/desk.svelte';
    import { game } from './app/state/game.svelte';
    import { gest } from './app/state/gest.svelte';
    import { ide } from './app/state/ide.svelte';
    import { lyr } from './app/state/lyr.svelte';
    import { pen } from './app/state/pen.svelte';
    import { play } from './app/state/play.svelte';
    import { rt } from './app/state/rt.svelte';
    import { sim } from './app/state/sim.svelte';
    import { ui } from './app/state/ui.svelte';
    import { vp } from './app/state/vp.svelte';
    import { planeToCss, resize, setViewTurn } from './app/view';
    import { displayColor, to255 } from './app/theme';
    import { peekPanel, peekDrag } from './app/peek';
    import { selEdit } from './app/strokeselect';
    import { XF_HANDLES, xfCropable, xfHandleDown, xfHandleMove, xfHandleUp } from './app/transform';
    import { openPageNamed } from './app/pages';
    import { pageUrl, plainClick } from './app/links';
    import { linkPage } from './directives';
    import { followDest } from './app/plan9lazy.gen';
    import { tpStart, tpFeed, tpClose, tpSetSpec, tpTogglePlay, tpDragStart, tpPointerDown, tpPointerMove, tpPointerUp } from './app/tapepop.svelte';
    import { playTape, rpCmpLive, endReplay, replayToggle, replayStepBy, replayJump, replayLoopCycle, replaySpeedCycle, RP_LEAD_GLYPH, RP_OUT_GLYPH, RP_LEAD_HINT, RP_OUT_HINT, rpLeadToggle, rpOutCycle, rpSetEdge, rpSetPlot, rpSampleAll, rpCmpRep, rpCompare, rpPinDrift } from './app/replay';
    import { toggleTapeMute } from './app/tapecard';
    import { RP_RULER_H, RP_LANE_H, rpPlotH, rpBind, rpPointerDown, rpPointerMove, rpPointerUp } from './app/replayruler';
    import { dbgContinue, dbgStepFrame, dbgStepLine, dbgStepOut, dbgStop, clipInspect } from './app/debugger';
    import { specsPaint } from './app/specdraw';
    import { imageSrc } from './app/remotemedia';
    import { camDown } from './app/cams';

    let { slot }: { slot: 'plane' | 'screen' } = $props();
</script>

{#snippet expandIco()}
    <svg class="exico" viewBox="0 0 12 12" width="11" height="11" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"><path d="M7.5 1.5h3v3M4.5 10.5h-3v-3M10.5 1.5L6.8 5.2M1.5 10.5L5.2 6.8" /></svg>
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
{#if slot === 'plane'}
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
{:else}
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
                >{@render expandIco()}</button>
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
                                data-wiki={l.dest.startsWith("lit-page:") ? l.dest.slice(9) : undefined}
                                href={l.dest.startsWith('lit-page:')
                                    ? pageUrl(linkPage(l.dest.slice(9)))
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
{/if}

<style>
    @import './app/styles/select-transform.css';
    @import './app/styles/debugger.css';
    @import './app/styles/replay.css';
    @import './app/styles/cards-plate-portal.css';
    @import './app/styles/cards-sim.css';
    @import './app/styles/symbol-viz.css';
    @import './app/styles/toolbar.css';
    @import './app/styles/rail.css';
    @import './app/styles/game-chrome.css';
    @import './app/styles/cards.css';
</style>
