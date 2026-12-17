<script lang="ts">
    // The `flip` kind's registered host face (ICardFace@1
    // `structured`): a Flipnote that is a real Darkly document — each
    // frame is a layer group holding a live layer stack; brushes,
    // selection, transform, undo all work per frame. The bundle
    // persists as a page blob on the `darkly` line; `]` copy-forwards
    // the whole group and the strip, onion ghosts, fps + per-frame sfx
    // + mp4 export ride the same engine.
    import type { PageCard } from './page';
    import UiIcon from './UiIcon.svelte';
    import { app } from './app/state/app.svelte';
    import { crd } from './app/state/crd.svelte';
    import { flipParse, flipEngs, flipIdx, flipActiveLayer, flipSync, FLIP_INKS, flipFrameCount, FLIP_SFX, FLIP_FPS } from './app/flipcard';
    import { flipPlaying, flipWrite, flipInk, flipEraser, flipMoveTool, flipSelTool, flipBump, flipApplyView, flipDirty, flipEngine, flipThumb, flipDown, flipMove, flipUp, flipNext, flipPrev, flipInsertAfter, flipDelFrame, flipAddLayer, flipTogglePlay, flipUndo, flipKey, flipAuto, flipSetSfx, flipExport, flipExportGif, flipStripDown, flipStripMove, flipStripUp } from './app/flipedit';
    import { flipPeerOverlay } from './app/inkpresence';
    import { cardEditing } from './app/editmode';

    let { card }: { card: PageCard } = $props();

    const fp = $derived(flipParse(card.text));
    const fn = $derived(crd.flipV >= 0 ? flipFrameCount(card.id, fp) : 1);
    const fcur = $derived(flipIdx(card.id, fp));
    const fplay = $derived(crd.flipV >= 0 && flipPlaying.has(card.id));
    const fsfx = $derived(fp.sfx.find(([i]) => i === fcur)?.[1]);
    const fsfxName = $derived(FLIP_SFX.find(([, pr]) => pr.join(',') === (fsfx ?? []).join(','))?.[0] ?? '');
    const ffe = $derived(crd.flipV >= 0 ? flipEngs.get(card.id) : undefined);
</script>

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

<style>
    @import './app/styles/cards-flip.css';
</style>
