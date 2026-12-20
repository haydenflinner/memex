<script lang="ts">
    import UiIcon from './UiIcon.svelte';
    import { tick } from 'svelte';
    import { streamSrc, streamAsks } from './streamtab.gen';
    import { parseSlide } from './present';
    import { dataName, dataCsv, dataCardUrl, dataPayload, jsonPreview, zarrCardRef, zarrMetaOf, csvPreview } from './datakit';
    import { parseTable, sealedRows } from './tablekit';
    import { tableSep } from './tablestore';
    import { loadSegRows } from './app/sealed';
    import { cardDensity } from './app/density';
    import { safeHref } from './urlsafe';
    import { imageName, imagePayload, genPrompt, frameUrl } from './cardpayload';
    import { samCards, samOverlay } from './app/sam';
    import { portalPaint } from './app/portal';
    import { app } from './app/state/app.svelte';
    import { crd } from './app/state/crd.svelte';
    import { deck } from './app/state/deck.svelte';
    import { game } from './app/state/game.svelte';
    import { ide } from './app/state/ide.svelte';
    import { play } from './app/state/play.svelte';
    import { rt } from './app/state/rt.svelte';
    import { ui } from './app/state/ui.svelte';
    import { vp } from './app/state/vp.svelte';
    import { pageCardH } from './app/paper';
    import { pick } from './app/pick';
    import { resize } from './app/view';
    import { srcView, cardEditing } from './app/editmode';
    import { focusSel } from './app/cmdmenu';
    import { cardDragStart, cardDragMove, cardDragEnd } from './app/carddrag';
    import { cardInside } from './app/containers';
    import MountView from "./MountView.svelte";
    import { renameSpriteCard, renameImageCard, spriteGripDown, spriteGripMove, spriteGripUp } from './app/sprites';
    import { tableAsk, dataCardWrite, compactDataCard, commitDataName, openDataQuery, openTableAdmin, dataLoadClick } from './app/datacards';
    import { setSlideText, toggleCardZoom } from './app/presentmode';
    import { openPageNamed } from './app/pages';
    import { pageUrl, plainClick, pressThrough } from './app/links';
    import { linkPage } from './directives';
    import { followDest } from './app/plan9lazy.gen';
    import { onPointerDown } from './app/pointer';
    import { inPaged } from './app/charts';
    import { depHoverConst, depHoverDataCol } from './app/deplighting';
    import { imageSrc, imageHeldHost, loadHeldImage, ensureImage } from './app/remotemedia';
    import { samToggle, samClick, samBake, samUndo } from './app/samedit.svelte';
    import { refetchData, genPending, kickGen, regenGen, genPromptEdit, dataFetching, cardReceipt, ensureData } from './app/gen.svelte';
    import { cardOpacity } from './app/plates';
    import { schedulePortals, portalPlay, portalLinksOn, portalFit, livePortalCanvas } from './app/portals';
    import type { Snippet } from 'svelte';

    let { card, projection, m, lazyHold, sourceEditor }: { card: any; projection: any; m: any; lazyHold: Snippet<[any]>; sourceEditor: Snippet } = $props();
</script>

{#snippet expandIco()}
    <svg class="expi" viewBox="0 0 16 16" width="13" height="13" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M9.3 2.7 H13.3 V6.7 M13.3 2.7 L8.7 7.3 M6.7 13.3 H2.7 V9.3 M2.7 13.3 L7.3 8.7"/></svg>
{/snippet}
                    {#if card.kind === 'frame'}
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
                                                ? 'loading…'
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
                    {:else if projection}
                        <MountView {projection} owner={card.kind + ":" + card.id}>
                        {#snippet remote()}
                        <!-- A map into another page. The picture's input
                             capabilities are declared in the card text;
                             the target tag is the only walk-through. -->
                        {@const target = projection.target.page}
                        {@const isLive = projection.lens === "live"}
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
                                            data-wiki={l.dest.startsWith("lit-page:") ? l.dest.slice(9) : undefined}
                                            href={l.dest.startsWith('lit-page:') ? pageUrl(linkPage(l.dest.slice(9))) : safeHref(l.dest)}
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
                                value={projection.target.page}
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
                        {/snippet}
                        {#snippet stage()}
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
                        {/snippet}
                        {#snippet region()}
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
                        {/snippet}
                        </MountView>
                    {:else if card.kind === 'data'}
                        <!-- A named table pasted onto the page: first
                             line the name, the rest CSV. Draw mode shows
                             it as an editable grid (DataGrid); `data("name")`
                             hands the frame to code and `from` clauses. -->
                        {#if srcView(card)}
                            {@render sourceEditor()}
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
                                >{#if crd.dataNameEdit && crd.dataNameEdit.id === card.id}<input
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
                                                onclick={() => toggleCardZoom(card.id)}>{vp.cardZoom === card.id ? 'Close' : 'Expand'} {@render expandIco()}</button
                                            >{#if pv && !streamSrc(card.text)}<button
                                                    class="databtn"
                                                    title="query builder — pick columns, filters and a sort; emit a query card"
                                                    onclick={(e) => openDataQuery(e, card)}>ƒ</button
                                                >{/if}<button
                                                class="databtn"
                                                data-testid="data-admin"
                                                title="admin — browse, search and edit this table in a generated form"
                                                onclick={() => openTableAdmin(card.id)}>Admin</button
                                            ></span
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
                                    {#await import('./StreamGrid.svelte')}{@render lazyHold(card)}{:then { default: StreamGrid }}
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
                                    {#await import('./DataGrid.svelte')}{@render lazyHold(card)}{:then { default: DataGrid }}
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
                                            placeholder={tm.asks.length ? 'ask another…' : "Ask or compute, e.g. total = price * qty"}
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
                    {:else if card.kind === 'spawn'}
                        <!-- Where library visitors land: this rect is fitted
                             to their screen on arrival. -->
                        <div class="spawnframe"><span>⌖ spawn — visitors start here</span></div>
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
                    {/if}

<style>
    @import './app/styles/cards-image.css';
    @import './app/styles/cards-data.css';
    @import './app/styles/cards-game3d.css';
    @import './app/styles/cards-plate-portal.css';
    @import './app/styles/cards.css';
    @import './app/styles/cardbar.css';
</style>
