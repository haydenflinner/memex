<script lang="ts">
    import UiIcon from './UiIcon.svelte';
    import { APP_NAME } from './brand.ts';
    import { warm } from './bootload.svelte';
    import { parseSlide, slideSteps } from './present';
    import { slideProgressPct, camModeLabel } from './slides.gen';
    import { describeTrigger, triggersOf } from './triggers';
    import { fade } from 'svelte/transition';
    import { parseTicket } from './session';
    import { swallowLog } from './once.ts';
    import { audit } from './app/state/audit.svelte';
    import { tourAck, tourChoose, sayParts, veilClip } from './app/tour';
    import { acl } from './app/state/acl.svelte';
    import { agent } from './app/state/agent.svelte';
    import { app } from './app/state/app.svelte';
    import { av } from './app/state/av.svelte';
    import { deck } from './app/state/deck.svelte';
    import { desk } from './app/state/desk.svelte';
    import { game } from './app/state/game.svelte';
    import { insp } from './app/state/insp.svelte';
    import { inspectToggle, inspectJump, nodeFields, inspectTreeKey } from './app/frameinspect';
    import { net } from './app/state/net.svelte';
    import { play } from './app/state/play.svelte';
    import { scan } from './app/state/scan.svelte';
    import { soc } from './app/state/soc.svelte';
    import { ui } from './app/state/ui.svelte';
    import { deskmode } from './app/state/deskmode.gen.svelte';
    import { pick } from './app/pick';
    import { planeToCss } from './app/view';
    import { pttLabel, netPtt, callRecordToggle, netVoiceMode, netCall, netHangup, netToggleMic, netToggleDeaf, voiceTalking, netShareScreen, netPositional, netPeerMute, netToggleCam, setVoiceSensitivity, setMicGain, setPeerVolume, voicePanelToggle, voiceMicTest } from './app/callui';
    import { openChannel } from './app/people.svelte';
    import { fbSend } from './app/feedback';
    import { connectJoin, connectToggle, connectBeam, beamNfc, connectBeamStop, connectText } from './app/connect';
    import { libraryKeyOf } from './app/library';
    import { setListed, openShareSheet, pagePublished, publishCopy, unpublishCopy } from './app/access';
    import { isAndroidShell, requestPinSetup } from './app/androidpin';
    import { stageSet, stageRewind, personCreate, personClaim, personRemoveDevice, dockShowOffer, appIntent, wizLandChoices, wizRecover, personRelease, personKeycardSaved, personRotateCard, keycardTicket } from './app/person';
    import { openTicket, shareRole, libraryCopyPage } from './app/share';
    import { shareUrl } from './app/sharepage';
    import { pageIsGuest, makeMyCopy } from './app/assign';
    import { copyAgentInvite, revokeAgentInvite } from './app/inviteagent';
    import { sendTo, takeBack, handOver, sendFaces, sendPlaces, circleMembers, circleNew, circleAdd, circleRemove, pageGeneral, setLinkAccess, generalLinkUrl, setPublicFloor } from './app/send';
    import { peerTile, localTile } from './app/peers';
    import { screenInkMount, screenInkDown, screenInkMove, screenInkUp } from './app/screenink';
    import { focusNow } from './app/cmdmenu';
    import { atpConnect, atpDisconnect, atpSpaceSet } from './app/atproto';
    import { roomQrInsert } from './app/imagecards';
    import { presenterOn, setSlideCamMode, openSpeakerNotes, speakerRemoteSend, presentNext, presentPrev } from './app/presentmode';
    import { openPageNamed } from './app/pages';
    import { closeAgentTalk, sendAgentTalk, escalateAgentTalk, sendClipboardTalk } from './app/talk';
    import { exitStage, stageStack, stageSeek, stageToggle, stageWriteCut, stageEditToggle, stageMicToggle, stageDraftKey, stageRuleDown, stageRule, stageClock } from './app/stageplay.svelte';
    import { stopTour } from './app/tourrun';
    import { rpWireBind } from './app/replayruler';
    import { exportPage } from './app/importexport';

    let { slot, m }: { slot: 'top' | 'canvas'; m: any } = $props();
</script>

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
{#if slot === 'top'}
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
{:else}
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
                        net.namesOpen = true;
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
                        acl.wizGoal = '';
                        void openPageNamed(name);
                    }}
                    onClose={() => ((acl.wizOpen = false), (acl.wizGoal = ''))}
                    goal={acl.wizGoal ? 'back to sharing' : ''}
                    onGoal={() => {
                        // r[impl app.share.join-returns]
                        const goal = acl.wizGoal;
                        acl.wizOpen = false;
                        acl.wizGoal = '';
                        if (goal) openShareSheet();
                    }}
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
                    preparing={acl.sendPreparing}
                    address={shareUrl() ?? ''}
                    page={acl.peoplePage}
                    audience={acl.audience}
                    general={pageGeneral()}
                    faces={sendFaces()}
                    places={sendPlaces()}
                    onJoin={() => {
                        acl.sendOpen = false;
                        acl.wizGoal = 'send';
                        acl.wizOpen = true;
                    }}
                    onSend={sendTo}
                    onRole={(p, role) => void shareRole(p, role)}
                    onTakeBack={takeBack}
                    onLinkAccess={setLinkAccess}
                    onLinkUrl={generalLinkUrl}
                    onPublic={setPublicFloor}
                    onHandOver={handOver}
                    onListed={(l) => setListed(l)}
                    published={pagePublished()}
                    onPublish={publishCopy}
                    onUnpublish={unpublishCopy}
                    onCopyPage={() => {
                        acl.sendOpen = false;
                        if (pageIsGuest() || net.libraryVisiting) void makeMyCopy();
                        else void libraryCopyPage();
                    }}
                    onKeycards={() => {
                        acl.sendOpen = false;
                        deskmode.openKeycards();
                    }}
                    onAudit={() => (audit.open = true)}
                    onCircleNew={circleNew}
                    onCircleAdd={circleAdd}
                    onCircleRemove={circleRemove}
                    {circleMembers}
                    onInviteAgent={(role) => copyAgentInvite(role)}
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
                            {#await import('./CallCaptureButton.gen.svelte') then { default: CallCaptureButton }}
                                <CallCaptureButton device="mic" live={m.rtcMicLive} onclick={netToggleMic} />
                                <CallCaptureButton device="camera" live={m.rtcCameraLive} onclick={netToggleCam} />
                            {/await}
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
                            {#await import('./CallCaptureButton.gen.svelte') then { default: CallCaptureButton }}
                                <CallCaptureButton device="mic" live={m.mediaMicLive} onclick={netToggleMic} />
                                {#if av.mediaKind === 'cam'}
                                    <CallCaptureButton device="camera" live={m.mediaVideoLive} onclick={netToggleCam} />
                                {/if}
                            {/await}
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
{/if}

<style>
    @import './app/styles/present.css';
    @import './app/styles/tour.css';
    @import './app/styles/tour-veil.css';
    @import './app/styles/stage.css';
    @import './app/styles/feedback.css';
    @import './app/styles/social-doors.css';
    /* The peer cursors render here, so their rules must be scoped here. */
    @import './app/styles/peer-cursors.css';
    @import './app/styles/call.css';
    @import './app/styles/replay.css';
    @import './app/styles/agent-talk.css';
    @import './app/styles/debugger.css';
    @import './app/styles/frameinspect.css';
    @import './app/styles/rail.css';
    @import './app/styles/toolbar.css';
    @import './app/styles/caps.css';
    @import './app/styles/bots.css';
    @import './app/styles/phone.css';
</style>
