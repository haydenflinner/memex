<script lang="ts">
    import UiIcon from './UiIcon.svelte';
    import { tick } from 'svelte';
    import { dataUrl } from './media';
    import { videoPayload, isVmCard, isMsgCard, isLoopCard, videoCaption, vmSeen, vmMarkSeen } from './video';
    import { msgCapId } from './caps';
    import { lanesSvg, parseLanes } from './simlanes';
    import { spriteCardName, spriteGrid } from './spritekit';
    import { mediaFeed } from './mediafeed.ts';
    import { isSimtapeCard, simtapeLines, audioName, isSpecCard } from './cardpayload';
    import { audioWave } from './app/canvaskit';
    import { simShotSvgs } from './app/simcard';
    import { app } from './app/state/app.svelte';
    import { crd } from './app/state/crd.svelte';
    import { game } from './app/state/game.svelte';
    import { net } from './app/state/net.svelte';
    import { pen } from './app/state/pen.svelte';
    import { play } from './app/state/play.svelte';
    import { rt } from './app/state/rt.svelte';
    import { sim } from './app/state/sim.svelte';
    import { ui } from './app/state/ui.svelte';
    import { vp } from './app/state/vp.svelte';
    import { simtapeScrubTo } from './app/sim';
    import { spriteBakePaint } from './app/spritebake';
    import { srcView, cardEditing } from './app/editmode';
    import { focusNaming } from './app/cmdmenu';
    import { copySpriteCall, spriteInputValue, renameSpriteCard, spriteGripDown, spriteGripMove, spriteGripUp } from './app/sprites';
    import { renameAudioCard, audioCardRecord, playAudioCard, specPaint } from './app/audio';
    import { vmKey, vmIsNew, videoCardRecord, videoStream, videoReply, replyAllowed } from './app/videocards';
    import { cardReceipt } from './app/gen.svelte';

    let { card }: { card: any } = $props();
</script>

{#snippet expandIco()}
    <svg class="expi" viewBox="0 0 16 16" width="13" height="13" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M9.3 2.7 H13.3 V6.7 M13.3 2.7 L8.7 7.3 M6.7 13.3 H2.7 V9.3 M2.7 13.3 L7.3 8.7"/></svg>
{/snippet}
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
                    {/if}

<style>
    @import './app/styles/sprite-caption.css';
    @import './app/styles/cards-sprite-level.css';
    @import './app/styles/cards-audio-hw.css';
    @import './app/styles/cards-file-video.css';
    @import './app/styles/cards-sim.css';
    @import './app/styles/cards.css';
    @import './app/styles/cardbar.css';
</style>
