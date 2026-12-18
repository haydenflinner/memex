<script lang="ts">
    import { onDestroy } from 'svelte';
    import {
        operator0,
        OperatorDialerModel,
        type OperatorDialerProps,
    } from './operator0.gen.svelte';
    import { callBadge, type OperatorMode } from './operator0.gen';
    import { browserPushSupported, ringWhenClosedOn } from './pushwake.gen';

    let props: OperatorDialerProps = $props();
    const m = new OperatorDialerModel(() => props);
    onDestroy(() => m.destroy());

    // The owner's closed-tab ring: a Web Push subscription the keeper rings.
    const canRingClosed = browserPushSupported();
    let ringClosedOn = $state(false);
    let ringClosedBusy = $state(false);
    let ringClosedNote = $state('');
    $effect(() => {
        if (canRingClosed && operator0.isOwnerOf('0')) void ringWhenClosedOn().then((on) => (ringClosedOn = on));
    });
    async function toggleRingClosed() {
        ringClosedBusy = true;
        try {
            ringClosedNote = await operator0.ringWhenClosed(!ringClosedOn);
        } catch (e) {
            ringClosedNote = 'Could not change it: ' + ((e as Error)?.message ?? String(e));
        }
        ringClosedOn = await ringWhenClosedOn();
        ringClosedBusy = false;
    }

    let lastAppliedMode: OperatorMode | undefined = undefined;
    let lastAppliedOwner = false;
    let lastInitialNumber: string | undefined = props.initialNumber;

    $effect(() => {
        const nextNum = props.initialNumber;
        if (nextNum != null && nextNum !== lastInitialNumber) {
            lastInitialNumber = nextNum;
            m.digits = nextNum;
            m.scheduleExtLookup(nextNum);
        }
        const nextMode = props.modeOverride;
        if (nextMode && nextMode !== lastAppliedMode) {
            lastAppliedMode = nextMode;
            operator0.setMode(nextMode);
            if (nextMode === 'live_direct' || nextMode === 'live_group') {
                if (m.phase === 'voicemail' || m.phase === 'voicemail_sent') {
                    m.phase = 'idle';
                    m.statusLine = '';
                }
            }
        }
        const nextOwner = !!props.ownerPreview;
        if (nextOwner && !lastAppliedOwner) {
            lastAppliedOwner = true;
            m.ownerDrawerOpen = true;
            m.syncDraftsFromStore();
        } else if (!nextOwner) {
            lastAppliedOwner = false;
        }
    });

    // Keep dialer call phase synchronized with live WS call state (accept, group join, hangup, voicemail)
    $effect(() => {
        const lp = operator0.liveCallPhase;
        // An answered call shows the call, not the owner's controls over it.
        // On a phone the call card comes first and scrolls into view.
        if ((lp === 'connecting' || lp === 'live_direct') && operator0.liveCallRole === 'answerer') {
            m.ownerDrawerOpen = false;
            if (matchMedia('(max-width: 860px)').matches) {
                requestAnimationFrame(() =>
                    document.querySelector('[data-testid="operator0-active-call"]')?.scrollIntoView({ block: 'start' })
                );
            }
        }
        if (lp === 'live_direct' && m.phase !== 'live_direct') {
            m.phase = 'live_direct';
            m.statusLine = operator0.liveCallStatus || `Connected live on #${operator0.liveCallExt || m.activeExt}`;
            m.startCallClock();
        } else if (lp === 'live_group' && m.phase !== 'live_group') {
            m.phase = 'live_group';
            m.statusLine = operator0.liveCallStatus || `In Group Call on #${operator0.liveCallExt || m.activeExt}`;
            m.startCallClock();
        } else if (lp === 'ringing' && (m.phase === 'idle' || m.phase === 'calling')) {
            // A device of the callee acknowledged the ring.
            m.phase = 'ringing';
            m.statusLine = operator0.liveCallStatus;
        } else if (lp === 'idle' && (m.phase === 'calling' || m.phase === 'ringing' || m.phase === 'live_direct' || m.phase === 'live_group')) {
            if (operator0.lastDeclineToVoicemail) {
                operator0.lastDeclineToVoicemail = false;
                m.openVoicemailComposer();
            } else if (operator0.backendOnline) {
                m.stopCallClock();
                m.phase = 'idle';
                m.statusLine = operator0.liveCallStatus || 'Call ended.';
            }
        }
    });

    const KEYS: { k: string; sub: string; op?: boolean }[] = [
        { k: '1', sub: '' },
        { k: '2', sub: 'ABC' },
        { k: '3', sub: 'DEF' },
        { k: '4', sub: 'GHI' },
        { k: '5', sub: 'JKL' },
        { k: '6', sub: 'MNO' },
        { k: '7', sub: 'PQRS' },
        { k: '8', sub: 'TUV' },
        { k: '9', sub: 'WXYZ' },
        { k: '*', sub: '' },
        { k: '0', sub: 'OPERATOR 0', op: true },
        { k: '#', sub: '' },
    ];

    const OWNER_MODES: { id: OperatorMode; label: string; short: string; desc: string }[] = [
        { id: 'live_direct', label: 'Live Direct', short: 'Direct', desc: 'Rings your browser & app directly' },
        { id: 'live_group', label: 'Live Group Call', short: 'Group Call', desc: 'Drops callers into your open voice room' },
        { id: 'muted', label: 'Mute Rings', short: 'Muted', desc: 'Suppresses rings & routes to voicemail' },
        { id: 'offline', label: 'Offline · Voicemail', short: 'Offline', desc: 'Plays greeting & records Memex voicemails' },
    ];

    const isOpZero = $derived(m.activeExt === '0');
    const ownerDisplay = $derived(
        isOpZero
            ? 'the Operator'
            : m.activeDir
              ? m.activeDir.display_name
              : `Extension #${m.activeExt}`
    );
    const headerTitle = $derived(
        isOpZero
            ? 'the Operator'
            : m.activeDir
              ? `${m.activeDir.display_name} · #${m.activeDir.ext}`
              : `Extension #${m.activeExt}`
    );
    const avatarGlyph = $derived(
        isOpZero
            ? '0'
            : m.activeExt.length <= 3
              ? m.activeExt
              : (m.activeDir?.display_name ?? '#').slice(0, 1).toUpperCase()
    );
    const activeGreetingText = $derived(
        m.activeDir ? m.activeDir.greeting_text : operator0.config.greetingText
    );
    const liveGroupCount = $derived(
        operator0.liveGroupExt === m.activeExt && operator0.liveGroupPeers.length > 0
            ? operator0.liveGroupPeers.length
            : (m.activeDir?.group_participants ?? m.activeRoom?.participants ?? 0)
    );
    const canManageActiveExt = $derived(
        operator0.backendOnline ? operator0.isOwnerOf(m.activeExt) : m.ownerUnlocked
    );
    const totalInboxCount = $derived(
        operator0.backendOnline ? m.activeInbox.length : operator0.state.voicemails.length
    );
    const unreadBadgeCount = $derived(
        operator0.backendOnline ? operator0.unreadInboxCountOf(m.activeExt) : operator0.unreadCount
    );

    function fmtWhen(ts: number): string {
        if (!ts) return 'just now';
        const diffSec = Math.max(0, Math.floor((Date.now() - ts) / 1000));
        if (diffSec < 60) return `${diffSec}s ago`;
        if (diffSec < 3600) return `${Math.floor(diffSec / 60)}m ago`;
        return new Date(ts).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
    }
</script>

<div
    class="op0-shell"
    role="dialog"
    aria-modal="true"
    aria-label="Operator 0 Direct Dialer"
    data-testid="operator0-dialer"
    data-mode={m.activeMode}
    data-ext={m.activeExt}
    data-webrtc-state={operator0.webrtcState}
>
    <div class="op0-frame" class:has-drawer={m.ownerUnlocked && m.ownerDrawerOpen}>
        <!-- Top Header -->
        <header class="op0-top">
            <div class="op0-brand">
                <span class="op0-mark" aria-hidden="true">{isOpZero ? '0' : `#${m.activeExt}`}</span>
                <div class="op0-brand-copy">
                    <span class="op0-kicker">{m.brandName()} · Direct Line · ext. {m.activeExt}</span>
                    <h1>{headerTitle}</h1>
                </div>
            </div>

            <div class="op0-top-actions">
                {#if m.activeUnclaimed && operator0.backendOnline}
                    <span class="op0-pill tone-offline" data-testid="operator0-presence-pill">
                        <span class="op0-dot" aria-hidden="true"></span>
                        <span>Available to Claim</span>
                    </span>
                {:else}
                    <span
                        class="op0-pill"
                        class:tone-live={m.presence.tone === 'live'}
                        class:tone-group={m.presence.tone === 'group'}
                        class:tone-muted={m.presence.tone === 'muted'}
                        class:tone-offline={m.presence.tone === 'offline'}
                        data-testid="operator0-presence-pill"
                    >
                        <span class="op0-dot" class:pulse={m.presence.dotLive} aria-hidden="true"></span>
                        <span>{m.presence.pillLabel.replace(/^[●◐○]\s*/, '')}</span>
                    </span>
                {/if}

                {#if operator0.myNumbers.length > 0}
                    {#each operator0.myNumbers as owned (owned.ext)}
                        <button
                            type="button"
                            class="op0-ghost op0-my-ext"
                            class:active={m.activeExt === owned.ext}
                            data-testid={`operator0-my-ext-${owned.ext}`}
                            onclick={() => { m.selectExtension(owned.ext); m.ownerDrawerOpen = true; }}
                        >
                            My #{owned.ext}
                        </button>
                    {/each}
                {/if}

                <button
                    type="button"
                    class="op0-claim-btn"
                    data-testid="operator0-open-claim"
                    onclick={() => m.openClaimPanel()}
                >
                    {operator0.myNumbers.length > 0 ? 'Claim / Check #' : 'Claim a Number'}
                </button>

                <button
                    type="button"
                    class="op0-ghost"
                    data-testid="operator0-open-app"
                    onclick={() => m.openInNativeApp()}
                    title={`Open ${m.deepLink.nativeUri} in the native app (or stay in browser)`}
                >
                    Open in App ↗
                </button>

                {#if m.ownerUnlocked}
                    <button
                        type="button"
                        class="op0-owner-btn"
                        class:active={m.ownerDrawerOpen}
                        data-testid="operator0-owner-toggle"
                        onclick={() => m.toggleOwnerDrawer()}
                    >
                        <span>Owner Controls</span>
                        {#if unreadBadgeCount > 0}
                            <span class="op0-badge">{unreadBadgeCount}</span>
                        {/if}
                    </button>
                {/if}

                <button
                    type="button"
                    class="op0-close"
                    data-testid="operator0-close"
                    onclick={() => props.onclose()}
                >
                    Open Memex
                </button>
            </div>
        </header>

        <!-- Live Incoming Ring Toast / Banner -->
        {#if operator0.incomingRing}
            <div class="op0-ring-banner" role="alert" data-testid="operator0-incoming-ring">
                <div class="op0-ring-info">
                    <span class="op0-ring-dot" aria-hidden="true"></span>
                    <div>
                        <strong>Incoming live call on #{operator0.incomingRing.ext}</strong>
                        <span>From {operator0.incomingRing.caller_name} · Encrypted WebRTC</span>
                    </div>
                </div>
                <div class="op0-ring-actions">
                    <button
                        type="button"
                        class="op0-accept-btn"
                        data-testid="operator0-ring-accept"
                        onclick={() => void operator0.acceptIncomingRing()}
                    >
                        Accept Call
                    </button>
                    <button
                        type="button"
                        class="op0-secondary sm"
                        data-testid="operator0-ring-voicemail"
                        onclick={() => operator0.declineIncomingRing(true)}
                    >
                        Send to Voicemail
                    </button>
                    <button
                        type="button"
                        class="op0-secondary sm"
                        data-testid="operator0-ring-decline"
                        onclick={() => operator0.declineIncomingRing(false)}
                    >
                        Decline
                    </button>
                </div>
            </div>
        {/if}

        {#if m.deepLinkHint}
            <div class="op0-deeplink-bar" role="status">
                <span>{m.deepLinkHint}</span>
                <span class="op0-mono">{m.deepLink.nativeUri}</span>
            </div>
        {/if}

        {#if m.copyHint}
            <div class="op0-deeplink-bar" role="status" data-testid="operator0-copy-hint">
                <span>✓ {m.copyHint}</span>
            </div>
        {/if}

        <!-- Claim Your Own Short Extension Number Card -->
        {#if m.claimOpen}
            <section class="op0-claim-card" data-testid="operator0-claim-panel" aria-label="Claim a personal extension number">
                <div class="op0-claim-head">
                    <div>
                        <span class="op0-owner-kicker">Personal Memex Number · Share #/dial/&lt;num&gt;</span>
                        <h2>Claim your short extension</h2>
                    </div>
                    <button type="button" class="op0-secondary sm" onclick={() => m.closeClaimPanel()}>Close</button>
                </div>

                <div class="op0-claim-form">
                    <label class="op0-field">
                        <span>Pick 1–6 digits (e.g. 7, 42, 101, 777, 1337)</span>
                        <div class="op0-claim-input-wrap">
                            <span class="op0-hash-prefix">#</span>
                            <input
                                type="text"
                                inputmode="numeric"
                                maxlength="6"
                                data-testid="operator0-claim-digits"
                                value={m.claimDigits}
                                oninput={(e) => void m.checkClaimDigits(e.currentTarget.value)}
                                placeholder="42"
                            />
                        </div>
                    </label>

                    <label class="op0-field">
                        <span>Display name for callers</span>
                        <input
                            type="text"
                            maxlength="48"
                            data-testid="operator0-claim-name"
                            bind:value={m.claimDisplayName}
                            placeholder="Your name or @handle"
                        />
                    </label>

                    <button
                        type="button"
                        class="op0-primary op0-claim-go"
                        data-testid="operator0-claim-submit"
                        disabled={m.claimBusy || !m.claimDigits}
                        onclick={() => void m.submitClaim()}
                    >
                        {m.claimBusy ? 'Claiming…' : `Claim #${m.claimDigits || '…'}`}
                    </button>
                </div>

                {#if m.claimCheck && m.claimDigits}
                    <div
                        class="op0-avail-row"
                        class:is-ok={m.claimCheck.available}
                        class:is-taken={!m.claimCheck.available}
                        data-testid="operator0-claim-availability"
                    >
                        {#if m.claimCheck.available}
                            <span>✓ #{m.claimCheck.canonical ?? m.claimDigits} is available!</span>
                        {:else if m.claimCheck.reserved}
                            <span>Reserved · {m.claimCheck.reason ?? 'System extension cannot be claimed'}</span>
                        {:else}
                            <span>Taken · {m.claimCheck.reason ?? `#${m.claimCheck.canonical ?? m.claimDigits} is already claimed`}</span>
                        {/if}
                    </div>
                {/if}

                {#if m.claimError}
                    <p class="op0-err" role="alert" data-testid="operator0-claim-error">{m.claimError}</p>
                {/if}

                {#if m.claimSuggestions.length > 0}
                    <div class="op0-suggestions" data-testid="operator0-claim-suggestions">
                        <span>Try available:</span>
                        {#each m.claimSuggestions as sug (sug)}
                            <button
                                type="button"
                                class="op0-sug-chip"
                                data-testid={`operator0-sug-${sug}`}
                                onclick={() => m.pickClaimSuggestion(sug)}
                            >
                                #{sug}
                            </button>
                        {/each}
                    </div>
                {/if}
            </section>
        {/if}

        <div class="op0-body">
            <!-- Primary Caller Stage -->
            <main class="op0-stage">
                <!-- Context Card: Live Direct / Group Call / Offline Greeting / Unclaimed -->
                <section class="op0-status-card" data-testid="operator0-context-card">
                    <div class="op0-card-row">
                        <div class="op0-avatar" class:live={m.presence.dotLive && !m.activeUnclaimed}>
                            <span>{avatarGlyph}</span>
                        </div>
                        <div class="op0-card-meta">
                            <div class="op0-name-line">
                                <strong>{isOpZero ? 'the Operator' : ownerDisplay}</strong>
                                {#if isOpZero}
                                    <span class="op0-handle">@operator</span>
                                {:else if m.activeDir?.handle}
                                    <span class="op0-handle">@{m.activeDir.handle}</span>
                                {/if}
                                <span class="op0-ext">ext. {m.activeExt}</span>
                            </div>
                            <p class="op0-sub">
                                {#if m.activeUnclaimed && operator0.backendOnline}
                                    Unclaimed personal extension — claim #{m.activeExt} now and share #/dial/{m.activeExt}.
                                {:else}
                                    {m.presence.subLabel}
                                {/if}
                            </p>
                        </div>
                    </div>

                    {#if m.activeUnclaimed && operator0.backendOnline}
                        <div class="op0-unclaimed-banner" data-testid="operator0-unclaimed-banner">
                            <div>
                                <strong>Extension #{m.activeExt} is available to claim!</strong>
                                <p>Make #{m.activeExt} your own live WebRTC &amp; voicemail line.</p>
                            </div>
                            <button
                                type="button"
                                class="op0-primary"
                                data-testid="operator0-claim-this-ext"
                                onclick={() => m.openClaimPanel(m.activeExt)}
                            >
                                Claim #{m.activeExt}
                            </button>
                        </div>
                    {:else if m.activeMode === 'live_group' && m.activeRoom}
                        <div class="op0-room-banner" data-testid="operator0-group-banner">
                            <div class="op0-room-head">
                                <span class="op0-live-tag">LIVE VOICE ROOM</span>
                                <span class="op0-room-count" data-testid="operator0-group-count">{liveGroupCount} online</span>
                            </div>
                            <div class="op0-room-name">{m.activeRoom.name}</div>
                            {#if m.activeRoom.topic}
                                <p class="op0-room-topic">{m.activeRoom.topic}</p>
                            {/if}
                            <div class="op0-room-avatars" aria-hidden="true">
                                {#if operator0.liveGroupExt === m.activeExt && operator0.liveGroupPeers.length > 0}
                                    {#each operator0.liveGroupPeers as gp (gp.peer_id)}
                                        <span class="op0-mini host" title={gp.display_name}>{gp.display_name.slice(0, 1).toUpperCase()}</span>
                                    {/each}
                                {:else}
                                    <span class="op0-mini host">{isOpZero ? '0' : '#'}</span>
                                    {#each Array(Math.min(4, Math.max(0, liveGroupCount - 1))) as _, idx (idx)}
                                        <span class="op0-mini">{String.fromCharCode(65 + idx)}</span>
                                    {/each}
                                    <span class="op0-mini join">+ You</span>
                                {/if}
                            </div>
                        </div>
                    {:else if m.activeMode === 'offline' || m.activeMode === 'muted'}
                        <div class="op0-greeting-box" data-testid="operator0-greeting-box">
                            <div class="op0-greeting-label">
                                {m.activeMode === 'muted' ? 'Quiet hours · Voicemail greeting' : 'Offline · Voicemail greeting'}
                            </div>
                            <blockquote>“{activeGreetingText}”</blockquote>
                            {#if isOpZero && operator0.config.greetingAudio}
                                <button
                                    type="button"
                                    class="op0-play-chip"
                                    onclick={() => m.togglePlayAudio('greeting', operator0.config.greetingAudio ?? null)}
                                >
                                    {m.playingAudioId === 'greeting' ? '■ Stop greeting audio' : '▶ Play the Operator’s greeting'}
                                </button>
                            {/if}
                        </div>
                    {:else}
                        <div class="op0-direct-banner">
                            <span>End-to-end encrypted WebRTC · No account required</span>
                            {#if m.activeDir?.owner_online}
                                <span class="op0-tag">Owner online now</span>
                            {:else if operator0.config.pushNotifyPhone}
                                <span class="op0-tag">Phone ring active</span>
                            {/if}
                        </div>
                    {/if}

                    <!-- Live Call Routing Page Trace & One-Click Customize -->
                    <div
                        class="op0-route-bar"
                        data-testid="operator0-route-trace"
                        data-handled-by={m.activeRouteDecision.handledBy}
                        data-route-action={m.activeRouteDecision.action}
                        data-delegated-to-root={m.activeRouteDecision.delegatedToRoot ? 'true' : 'false'}
                        data-fallback-error={m.activeRouteDecision.fallbackFromError ? 'true' : 'false'}
                    >
                        <div class="op0-route-info">
                            <span class="op0-route-kicker">Call Routing Page</span>
                            <span class="op0-route-trace">{m.activeRouteDecision.traceLine}</span>
                        </div>
                        <div class="op0-route-actions">
                            {#if canManageActiveExt}
                                <button
                                    type="button"
                                    class="op0-route-btn"
                                    data-testid="operator0-customize-dial-route"
                                    onclick={() => m.openCustomizeDialRoute(false)}
                                >
                                    Customize call routing Page
                                </button>
                            {/if}
                            <button
                                type="button"
                                class="op0-link-chip"
                                data-testid="operator0-open-root-dial-route"
                                onclick={() => m.openCustomizeDialRoute(true)}
                            >
                                ~vannevar/dial-route
                            </button>
                        </div>
                    </div>

                    {#if m.activeRouteDiagnostics.length > 0 || m.activeRouteDecision.fallbackFromError}
                        <div class="op0-route-diag" role="alert" data-testid="operator0-route-diagnostic">
                            <strong>Call routing Page diagnostic — safely falling back to ~vannevar/dial-route (root)</strong>
                            {#each (m.activeRouteDecision.diagnostics.length > 0 ? m.activeRouteDecision.diagnostics : m.activeRouteDiagnostics) as diag, idx (idx)}
                                <span>{diag.page} (line {diag.line}): {diag.message}</span>
                            {/each}
                        </div>
                    {/if}

                    <!-- Shareable personal link strip -->
                    {#if !m.activeUnclaimed}
                        <div class="op0-share-strip" data-testid="operator0-share-strip">
                            <span class="op0-mono">{m.deepLink.hashRoute}</span>
                            <div class="op0-share-btns">
                                <button type="button" class="op0-link-chip" onclick={() => m.copyShareLink('web')}>
                                    Copy Link
                                </button>
                                <button type="button" class="op0-link-chip" onclick={() => m.copyShareLink('native')}>
                                    {m.deepLink.nativeUri}
                                </button>
                            </div>
                        </div>
                    {/if}
                </section>

                <!-- Active Call / Voicemail / Keypad Panel -->
                {#if m.phase === 'calling' || m.phase === 'ringing' || m.phase === 'live_direct' || m.phase === 'live_group' || m.phase === 'connecting'}
                    <section class="op0-incall" data-testid="operator0-active-call" data-phase={m.phase}>
                        <div class="op0-incall-badge" data-testid="operator0-incall-badge">
                            {#if m.phase === 'live_group'}
                                Group Voice Room · {liveGroupCount} online
                            {:else if m.phase === 'live_direct'}
                                Connected · Encrypted WebRTC Audio
                            {:else}
                                {callBadge(m.phase, m.activeExt)}
                            {/if}
                        </div>
                        <div class="op0-incall-clock">{m.formatClock(m.callElapsedSec)}</div>
                        <p class="op0-incall-line" aria-live="polite">{m.statusLine}</p>

                        {#if operator0.backendOnline}
                            <div class="op0-rtc-meta" data-testid="operator0-webrtc-status">
                                <span>WebRTC: <strong>{operator0.webrtcState}</strong></span>
                                <span>Signals: {operator0.webrtcSignalsSent}↑ / {operator0.webrtcSignalsReceived}↓</span>
                                {#if m.phase === 'live_group'}
                                    <span data-testid="operator0-live-group-count">{liveGroupCount} online</span>
                                {/if}
                            </div>
                        {/if}

                        <div class="op0-wave live" aria-hidden="true">
                            {#each m.recWaveform as bar, idx (idx)}
                                <span style={`height:${Math.round(18 + bar * 74)}%`}></span>
                            {/each}
                        </div>

                        <div class="op0-incall-controls">
                            <button
                                type="button"
                                class="op0-ctrl"
                                class:muted={m.callerMicMuted}
                                onclick={() => m.toggleCallerMic()}
                            >
                                {m.callerMicMuted ? 'Mic Muted' : 'Mute Mic'}
                            </button>
                            <button
                                type="button"
                                class="op0-ctrl"
                                onclick={() => m.openVoicemailComposer()}
                            >
                                Leave Note
                            </button>
                            <button
                                type="button"
                                class="op0-hangup"
                                data-testid="operator0-hangup"
                                onclick={() => void m.endCall()}
                            >
                                Hang Up
                            </button>
                        </div>
                    </section>
                {:else if m.phase === 'voicemail' || m.phase === 'voicemail_sent'}
                    <section class="op0-vm" data-testid="operator0-voicemail-panel">
                        {#if m.phase === 'voicemail_sent' && m.lastDeliveredVm}
                            <div class="op0-vm-sent" data-testid="operator0-voicemail-sent">
                                <div class="op0-sent-check" aria-hidden="true">✓</div>
                                <h2>Sent to {ownerDisplay}’s Memex Inbox</h2>
                                <p>{m.statusLine}</p>
                                <div class="op0-sent-meta">
                                    <span>From: {m.lastDeliveredVm.callerName}</span>
                                    {#if m.lastDeliveredVm.audioDataUrl}
                                        <span>Voice note · {m.formatClock(m.lastDeliveredVm.durationSec)}</span>
                                    {/if}
                                    <span>Encrypted inbox delivery</span>
                                </div>
                                <div class="op0-vm-actions">
                                    <button type="button" class="op0-secondary" onclick={() => { m.phase = 'idle'; m.statusLine = ''; }}>
                                        Back to Keypad
                                    </button>
                                    <button type="button" class="op0-primary" onclick={() => m.openVoicemailComposer()}>
                                        Leave Another Note
                                    </button>
                                </div>
                            </div>
                        {:else}
                            <div class="op0-vm-head">
                                <h2>Leave a Voicemail</h2>
                                <span class="op0-vm-limit">Max {m.formatClock(operator0.config.maxVoicemailSec)}</span>
                            </div>
                            {#if m.statusLine}
                                <p class="op0-footnote" role="status" data-testid="operator0-vm-status">{m.statusLine}</p>
                            {/if}

                            <label class="op0-field">
                                <span>Who's calling? <em class="op0-opt">(optional)</em></span>
                                <input
                                    type="text"
                                    maxlength="48"
                                    data-testid="operator0-vm-caller"
                                    bind:value={m.callerName}
                                    placeholder="Name or @handle"
                                />
                            </label>

                            <div class="op0-recorder">
                                <div class="op0-wave" class:recording={m.recActive} aria-hidden="true">
                                    {#each m.recWaveform as bar, idx (idx)}
                                        <span style={`height:${Math.round(14 + bar * 82)}%`}></span>
                                    {/each}
                                </div>

                                <div class="op0-rec-row">
                                    <span class="op0-rec-timer" class:live={m.recActive} data-testid="operator0-rec-timer">
                                        {#if m.recActive}
                                            ● {m.formatClock(m.recElapsedSec)}
                                        {:else if m.recAudioUrl}
                                            Recorded · {m.formatClock(m.recElapsedSec)}
                                        {:else}
                                            0:00 · WebM / Opus voice note
                                        {/if}
                                    </span>

                                    <div class="op0-rec-btns">
                                        {#if !m.recActive}
                                            <button
                                                type="button"
                                                class="op0-rec-btn"
                                                data-testid="operator0-rec-start"
                                                onclick={() => void m.startRecordingVoicemail()}
                                            >
                                                {m.recAudioUrl ? '● Re-record' : '● Record Voice Note'}
                                            </button>
                                        {:else}
                                            <button
                                                type="button"
                                                class="op0-rec-btn stop"
                                                data-testid="operator0-rec-stop"
                                                onclick={() => m.stopRecordingVoicemail()}
                                            >
                                                ■ Stop Recording
                                            </button>
                                        {/if}

                                        {#if m.recAudioUrl && !m.recActive}
                                            <button
                                                type="button"
                                                class="op0-secondary sm"
                                                onclick={() => m.togglePlayAudio('draft', m.recAudioUrl)}
                                            >
                                                {m.playingAudioId === 'draft' ? '■ Stop' : '▶ Preview'}
                                            </button>
                                            <button
                                                type="button"
                                                class="op0-secondary sm"
                                                onclick={() => m.discardRecording()}
                                            >
                                                Clear
                                            </button>
                                        {/if}
                                    </div>
                                </div>

                                {#if m.recError}
                                    <p class="op0-err" role="alert">{m.recError}</p>
                                {/if}
                            </div>

                            <label class="op0-field">
                                <span>Quick text note (works with or without a mic)</span>
                                <textarea
                                    rows="3"
                                    maxlength="1000"
                                    data-testid="operator0-vm-text"
                                    bind:value={m.voicemailText}
                                    placeholder={`Drop a question, callback handle, or quick note for ${ownerDisplay}…`}
                                ></textarea>
                            </label>

                            <div class="op0-vm-actions">
                                <button
                                    type="button"
                                    class="op0-secondary"
                                    onclick={() => { m.phase = 'idle'; m.statusLine = ''; }}
                                >
                                    Back to Keypad
                                </button>
                                <button
                                    type="button"
                                    class="op0-primary"
                                    data-testid="operator0-vm-send"
                                    onclick={() => void m.sendVoicemail()}
                                >
                                    Send to Memex Inbox
                                </button>
                            </div>
                        {/if}
                    </section>
                {:else}
                    <!-- Tactile Keypad View -->
                    <section class="op0-dialpad-card" data-testid="operator0-keypad">
                        <div class="op0-display">
                            <div class="op0-digits-row">
                                <span class="op0-digits" data-testid="operator0-digits">{m.digits}</span>
                                {#if m.digits && m.digits !== '0'}
                                    <button type="button" class="op0-bksp" aria-label="Backspace" onclick={() => m.backspace()}>⌫</button>
                                {/if}
                            </div>
                            <span class="op0-display-hint">
                                {#if !m.digits}
                                    Enter an extension using the keypad.
                                {:else if isOpZero}
                                    the Operator · @operator · ext. 0
                                {:else if m.activeUnclaimed && operator0.backendOnline}
                                    Unclaimed extension · click Claim #{m.activeExt}
                                {:else if m.activeDir}
                                    {m.activeDir.display_name} · ext. {m.activeDir.ext}
                                {:else}
                                    Memex direct extension
                                {/if}
                            </span>
                        </div>

                        <label class="op0-field compact">
                            <span>Who's calling? <em class="op0-opt">(optional)</em></span>
                            <input
                                type="text"
                                maxlength="48"
                                data-testid="operator0-caller-input"
                                bind:value={m.callerName}
                                placeholder="Name or @handle"
                            />
                        </label>

                        <div class="op0-keys" role="group" aria-label="Telephone keypad">
                            {#each KEYS as item (item.k)}
                                <button
                                    type="button"
                                    class="op0-key"
                                    class:op-zero={item.op}
                                    data-key={item.k}
                                    onclick={() => item.op ? m.selectOperatorZero() : m.pressKey(item.k)}
                                >
                                    <span class="op0-key-num">{item.k}</span>
                                    {#if item.sub}
                                        <span class="op0-key-sub">{item.sub}</span>
                                    {/if}
                                </button>
                            {/each}
                        </div>

                        <div class="op0-cta-row">
                            <button
                                type="button"
                                class="op0-call-btn"
                                class:mode-group={!m.activeUnclaimed && m.activeMode === 'live_group'}
                                class:mode-offline={!m.activeUnclaimed && (m.activeMode === 'offline' || m.activeMode === 'muted')}
                                data-testid="operator0-primary-cta"
                                disabled={!m.digits}
                                onclick={() => void m.placeCall()}
                            >
                                {#if m.activeUnclaimed && operator0.backendOnline}
                                    Claim Extension #{m.activeExt}
                                {:else if m.activeMode === 'live_group'}
                                    Join Group Call · {liveGroupCount} online
                                {:else if m.activeMode === 'offline'}
                                    Leave a Voicemail for {ownerDisplay}
                                {:else if m.activeMode === 'muted'}
                                    Leave a Quiet Voicemail
                                {:else if isOpZero}
                                    Call the Operator (ext. 0)
                                {:else}
                                    Call #{m.activeExt} · {ownerDisplay}
                                {/if}
                            </button>

                            {#if !m.activeUnclaimed && (m.activeMode === 'live_direct' || m.activeMode === 'live_group')}
                                <button
                                    type="button"
                                    class="op0-secondary"
                                    data-testid="operator0-leave-note-alt"
                                    onclick={() => m.openVoicemailComposer()}
                                >
                                    Send Voicemail Instead
                                </button>
                            {/if}
                        </div>

                        {#if m.statusLine}
                            <p class="op0-footnote" aria-live="polite">{m.statusLine}</p>
                        {/if}
                    </section>
                {/if}
            </main>

            <!-- Owner Controls Drawer -->
            {#if m.ownerUnlocked && m.ownerDrawerOpen}
                <aside class="op0-owner" aria-label="Owner Line Controls" data-testid="operator0-owner-drawer">
                    <div class="op0-owner-head">
                        <div>
                            <span class="op0-owner-kicker">Owner Desk · Live on your Memex keeper</span>
                            <h2>{isOpZero ? 'Operator 0 Controls' : `My Line #${m.activeExt}`}</h2>
                        </div>
                        {#if canManageActiveExt}
                            <button
                                type="button"
                                class="op0-mute-pill"
                                class:is-muted={m.activeMode === 'muted'}
                                data-testid="operator0-quick-mute"
                                onclick={() => m.ownerToggleMute()}
                            >
                                {m.activeMode === 'muted' ? 'Rings Muted · Unmute' : 'Mute Rings'}
                            </button>
                        {/if}
                    </div>

                    {#if isOpZero && operator0.backendOnline}
                        {@const holder = m.activeDir?.owner_person}
                        <div class="op0-section" data-testid="operator0-holder">
                            <h3>Who answers 0?</h3>
                            <p style="overflow-wrap:anywhere">
                                {#if holder}
                                    {operator0.operatorLabel} · {holder}
                                {:else}
                                    The keeper account
                                {/if}
                            </p>
                            {#if operator0.operatorUntil}
                                <p>Returns to the keeper on {new Date(operator0.operatorUntil).toLocaleString()}.</p>
                            {/if}
                            {#if operator0.isAdmin}
                                <label class="op0-field">
                                    <span>Who should get calls and new voicemail?</span>
                                    <input bind:value={m.operatorTarget} data-testid="operator0-recipient" placeholder="@name or account ID" />
                                </label>
                                <label class="op0-field">
                                    <span>How long?</span>
                                    <select bind:value={m.operatorHours}>
                                        <option value={0}>Until I take it back</option>
                                        <option value={1}>One hour</option>
                                        <option value={24}>24 hours</option>
                                    </select>
                                </label>
                                <div class="op0-btn-row">
                                    <button type="button" class="op0-primary" data-testid="operator0-hand-over"
                                        disabled={m.operatorBusy || !m.operatorTarget.trim()}
                                        onclick={() => void m.ownerPublishOperatorLine(m.operatorTarget.trim(), m.operatorHours)}>
                                        Hand over the line
                                    </button>
                                    {#if holder && holder !== operator0.identityId}
                                        <button type="button" class="op0-secondary" data-testid="operator0-reclaim"
                                            disabled={m.operatorBusy} onclick={() => void m.ownerPublishOperatorLine()}>
                                            Take back the line
                                        </button>
                                    {/if}
                                </div>
                                {#if m.ownerStatus}
                                    <p class="op0-owner-status" role="status">{m.ownerStatus}</p>
                                {/if}
                            {/if}
                        </div>
                    {/if}
                    {#if isOpZero && operator0.isAdmin && !m.activeDir}
                        <div class="op0-section" data-testid="operator0-publish-line">
                            <p class="op0-empty">To answer here, list the keeper account in the directory.</p>
                            <div class="op0-btn-row">
                                <button type="button" class="op0-primary" data-testid="operator0-publish-line-btn" onclick={() => void m.ownerPublishOperatorLine()}>
                                    Publish the Operator line
                                </button>
                            </div>
                        </div>
                    {/if}

                    {#if !canManageActiveExt && operator0.myNumbers.length > 0}
                        <div class="op0-switch-owned">
                            <p class="op0-empty">You are viewing #{m.activeExt}. Switch to your owned line to manage presence &amp; inbox:</p>
                            <div class="op0-btn-row">
                                {#each operator0.myNumbers as mine (mine.ext)}
                                    <button type="button" class="op0-primary" onclick={() => m.selectExtension(mine.ext)}>
                                        Manage #{mine.ext}
                                    </button>
                                {/each}
                            </div>
                        </div>
                    {:else if canManageActiveExt}
                        <div class="op0-tabs" role="tablist">
                            <button
                                type="button"
                                role="tab"
                                aria-selected={m.ownerTab === 'controls'}
                                class:active={m.ownerTab === 'controls'}
                                onclick={() => (m.ownerTab = 'controls')}
                            >
                                Presence &amp; Greeting
                            </button>
                            <button
                                type="button"
                                role="tab"
                                aria-selected={m.ownerTab === 'inbox'}
                                class:active={m.ownerTab === 'inbox'}
                                data-testid="operator0-inbox-tab"
                                onclick={() => {
                                    m.ownerTab = 'inbox';
                                    if (operator0.backendOnline && canManageActiveExt) {
                                        void operator0.loadInbox(m.activeExt);
                                    }
                                }}
                            >
                                Voicemails ({totalInboxCount})
                            </button>
                        </div>

                        {#if m.ownerTab === 'controls'}
                            <div class="op0-section">
                                <h3>Live Presence Switch</h3>
                                <div class="op0-mode-grid" data-testid="operator0-mode-switcher">
                                    {#each OWNER_MODES as opt (opt.id)}
                                        <button
                                            type="button"
                                            class="op0-mode-btn"
                                            class:selected={m.activeMode === opt.id}
                                            data-mode-opt={opt.id}
                                            onclick={() => void m.ownerSetMode(opt.id)}
                                        >
                                            <strong>{opt.label}</strong>
                                            <span>{opt.desc}</span>
                                        </button>
                                    {/each}
                                </div>
                            </div>

                            {#if isOpZero && operator0.isOwnerOf('0') && canRingClosed}
                                <div class="op0-section" data-testid="operator0-ring-closed">
                                    <h3>Ring when this tab is closed</h3>
                                    <p class="op0-empty">
                                        {ringClosedOn
                                            ? 'On. A call to the Operator shows a notification on this computer, even with every tab closed.'
                                            : 'Off. A call rings here only while this tab is open.'}
                                    </p>
                                    <div class="op0-btn-row">
                                        <button
                                            type="button"
                                            class={ringClosedOn ? 'op0-secondary sm' : 'op0-primary'}
                                            data-testid="operator0-ring-closed-btn"
                                            disabled={ringClosedBusy}
                                            onclick={() => void toggleRingClosed()}
                                        >
                                            {ringClosedOn ? 'Turn off' : 'Turn on'}
                                        </button>
                                    </div>
                                    {#if ringClosedNote}
                                        <p class="op0-owner-status" role="status">{ringClosedNote}</p>
                                    {/if}
                                </div>
                            {/if}

                            {#if m.activeMode === 'live_group'}
                                <div class="op0-section">
                                    <h3>Live Group Voice Room ({liveGroupCount} online)</h3>
                                    <div class="op0-inline-form">
                                        <input
                                            type="text"
                                            aria-label="Group room topic"
                                            bind:value={m.draftRoomTopic}
                                            placeholder="Room topic shown to callers"
                                        />
                                        <button type="button" class="op0-secondary sm" onclick={() => void m.ownerSaveRoomMeta()}>
                                            Save Topic
                                        </button>
                                    </div>
                                    <div class="op0-btn-row">
                                        {#if operator0.liveGroupExt === m.activeExt}
                                            <button type="button" class="op0-secondary sm" onclick={() => operator0.leaveLiveGroup()}>
                                                Leave Room
                                            </button>
                                        {:else}
                                            <button
                                                type="button"
                                                class="op0-primary"
                                                data-testid="operator0-owner-join-group"
                                                onclick={() => void m.placeCall()}
                                            >
                                                Join Room Now
                                            </button>
                                        {/if}
                                    </div>
                                </div>
                            {/if}

                            <div class="op0-section">
                                <h3>Voicemail Greeting</h3>
                                <textarea
                                    rows="3"
                                    maxlength="320"
                                    data-testid="operator0-greeting-input"
                                    bind:value={m.draftGreeting}
                                    placeholder="Custom greeting shown & played when offline or muted"
                                ></textarea>
                                <div class="op0-btn-row">
                                    <button
                                        type="button"
                                        class="op0-secondary sm"
                                        data-testid="operator0-save-greeting"
                                        onclick={() => void m.ownerSaveGreeting()}
                                    >
                                        Save Greeting
                                    </button>
                                    {#if isOpZero}
                                        <button
                                            type="button"
                                            class="op0-secondary sm"
                                            onclick={() => void m.ownerToggleRecordGreeting()}
                                        >
                                            {m.greetingRecording ? '■ Stop & Save Voice' : '● Record Voice Greeting'}
                                        </button>
                                        {#if operator0.config.greetingAudio}
                                            <button
                                                type="button"
                                                class="op0-secondary sm"
                                                onclick={() => m.ownerClearGreetingAudio()}
                                            >
                                                Clear Audio
                                            </button>
                                        {/if}
                                    {/if}
                                </div>
                            </div>

                            <div class="op0-section" data-testid="operator0-owner-dial-route">
                                <h3>Call Routing Page</h3>
                                <p class="op0-route-desc">
                                    Active Page: <span class="op0-mono">{m.activeRoutingPageRef}</span>
                                    {#if m.hasCustomDialRoute}
                                        · Custom rules live (unhandled cases defer to <span class="op0-mono">~vannevar/dial-route</span>)
                                    {:else}
                                        · Using root defaults on <span class="op0-mono">~vannevar/dial-route</span>
                                    {/if}
                                </p>
                                <div class="op0-btn-row">
                                    <button
                                        type="button"
                                        class="op0-route-btn"
                                        data-testid="operator0-owner-customize-dial-route"
                                        onclick={() => m.openCustomizeDialRoute(false)}
                                    >
                                        Customize call routing Page
                                    </button>
                                    <button
                                        type="button"
                                        class="op0-secondary sm"
                                        onclick={() => m.openCustomizeDialRoute(true)}
                                    >
                                        Open Root Page
                                    </button>
                                </div>
                            </div>

                            {#if !isOpZero && operator0.backendOnline && canManageActiveExt}
                                <div class="op0-section">
                                    <h3>Share &amp; Manage #{m.activeExt}</h3>
                                    <div class="op0-btn-row">
                                        <button type="button" class="op0-secondary sm" onclick={() => m.copyShareLink('web')}>
                                            Copy #/dial/{m.activeExt}
                                        </button>
                                        <button
                                            type="button"
                                            class="op0-danger-btn sm"
                                            data-testid="operator0-release-ext"
                                            onclick={() => void m.ownerReleaseNumber(m.activeExt)}
                                        >
                                            Release #{m.activeExt}
                                        </button>
                                    </div>
                                </div>
                            {/if}

                            {#if m.ownerStatus && !(isOpZero && operator0.isAdmin)}
                                <p class="op0-owner-status" role="status">{m.ownerStatus}</p>
                            {/if}
                        {:else}
                            <div class="op0-inbox" data-testid="operator0-inbox-list">
                                {#if operator0.backendOnline}
                                    {#if m.activeInbox.length === 0}
                                        <p class="op0-empty">No voicemails yet on #{m.activeExt}. When callers leave a voice note or text message, it lands here sealed to you. Only your devices can open or delete it.</p>
                                    {:else}
                                        {#each m.activeInbox as vm (vm.id)}
                                            <article class="op0-vm-item" class:unread={!vm.listened} data-testid="operator0-inbox-item">
                                                <div class="op0-vm-item-head">
                                                    <strong>{vm.caller_name}</strong>
                                                    <span>{fmtWhen(vm.created_at)} · {vm.has_audio ? m.formatClock(vm.duration_sec) : 'text'}</span>
                                                </div>
                                                {#if vm.has_audio && vm.audio_url}
                                                    <div class="op0-mini-wave" aria-hidden="true">
                                                        {#each vm.waveform as bar, idx (idx)}
                                                            <span style={`height:${Math.round(20 + bar * 76)}%`}></span>
                                                        {/each}
                                                    </div>
                                                    <audio
                                                        class="op0-audio-player"
                                                        controls
                                                        preload="metadata"
                                                        src={vm.audio_url}
                                                        data-testid="operator0-inbox-audio"
                                                        onplay={() => void operator0.markRemoteVoicemailListened(vm.ext, vm.id, true)}
                                                    ></audio>
                                                {/if}
                                                {#if vm.text_note}
                                                    <p class="op0-vm-note">{vm.text_note}</p>
                                                {/if}
                                                <div class="op0-btn-row">
                                                    <button
                                                        type="button"
                                                        class="op0-secondary sm"
                                                        onclick={() => void operator0.markRemoteVoicemailListened(vm.ext, vm.id, !vm.listened)}
                                                    >
                                                        {vm.listened ? 'Mark Unread' : 'Mark Read'}
                                                    </button>
                                                    <button
                                                        type="button"
                                                        class="op0-secondary sm"
                                                        data-testid="operator0-inbox-delete"
                                                        onclick={() => void operator0.deleteRemoteVoicemail(vm.ext, vm.id)}
                                                    >
                                                        Delete
                                                    </button>
                                                </div>
                                            </article>
                                        {/each}
                                    {/if}
                                {:else}
                                    {#if operator0.state.voicemails.length === 0}
                                        <p class="op0-empty">No voicemails yet. When you are Offline or Muted, voice notes and text messages appear here and in your encrypted Memex inbox.</p>
                                    {:else}
                                        {#each operator0.state.voicemails as vm (vm.id)}
                                            <article class="op0-vm-item" class:unread={!vm.listened}>
                                                <div class="op0-vm-item-head">
                                                    <strong>{vm.callerName}</strong>
                                                    <span>{fmtWhen(vm.createdAt)} · {vm.audioDataUrl ? m.formatClock(vm.durationSec) : 'text'}</span>
                                                </div>
                                                {#if vm.audioDataUrl}
                                                    <div class="op0-mini-wave" aria-hidden="true">
                                                        {#each vm.waveform as bar, idx (idx)}
                                                            <span style={`height:${Math.round(20 + bar * 76)}%`}></span>
                                                        {/each}
                                                    </div>
                                                {/if}
                                                {#if vm.textNote}
                                                    <p class="op0-vm-note">{vm.textNote}</p>
                                                {/if}
                                                <div class="op0-btn-row">
                                                    {#if vm.audioDataUrl}
                                                        <button
                                                            type="button"
                                                            class="op0-secondary sm"
                                                            onclick={() => m.togglePlayAudio(vm.id, vm.audioDataUrl ?? null)}
                                                        >
                                                            {m.playingAudioId === vm.id ? '■ Pause' : '▶ Play'}
                                                        </button>
                                                    {/if}
                                                    <button
                                                        type="button"
                                                        class="op0-secondary sm"
                                                        onclick={() => operator0.markListened(vm.id, !vm.listened)}
                                                    >
                                                        {vm.listened ? 'Mark Unread' : 'Mark Read'}
                                                    </button>
                                                    <button
                                                        type="button"
                                                        class="op0-secondary sm"
                                                        onclick={() => operator0.removeVoicemail(vm.id)}
                                                    >
                                                        Delete
                                                    </button>
                                                </div>
                                            </article>
                                        {/each}
                                    {/if}
                                {/if}
                            </div>
                        {/if}
                    {/if}
                </aside>
            {/if}
        </div>
    </div>
</div>

<style>
    .op0-shell {
        --op-bg: #ffffff;
        --op-surface: #ffffff;
        --op-surface-2: #f6f7f9;
        --op-input: #ffffff;
        --op-ink: #0b0c0e;
        --op-ink-2: #3b4048;
        --op-muted: #565c66;
        --op-rule: #dcdfe4;
        --op-rule-strong: #c5c9d0;
        --op-grid: rgba(159, 15, 128, 0.055);
        --op-purple: #9f0f80;
        --op-purple-hi: #7d0563;
        --op-tint: #fceff7;
        --op-live: #007d50;
        --op-warn: #b45309;
        --op-danger: #c73831;
        position: fixed;
        inset: 0;
        z-index: 10020;
        background-color: var(--op-bg);
        background-image:
            radial-gradient(ellipse 72% 40% at 50% -10%, rgba(159, 15, 128, 0.065), transparent 64%),
            linear-gradient(var(--op-grid) 1px, transparent 1px),
            linear-gradient(90deg, var(--op-grid) 1px, transparent 1px);
        background-size: 100% 100%, 24px 24px, 24px 24px;
        background-position: 0 0, -1px -1px, -1px -1px;
        color: var(--op-ink);
        overflow-y: auto;
        padding: clamp(12px, 2.2vw, 26px);
        font-family: Inter, system-ui, -apple-system, sans-serif;
        box-sizing: border-box;
    }

    .op0-frame {
        max-width: 920px;
        margin: 0 auto;
        display: flex;
        flex-direction: column;
        gap: 14px;
    }
    .op0-frame.has-drawer {
        max-width: 1180px;
    }

    .op0-top {
        display: flex;
        align-items: center;
        justify-content: space-between;
        flex-wrap: wrap;
        gap: 12px;
        padding: 14px 18px;
        background: var(--op-surface);
        border: 1px solid var(--op-rule);
        border-radius: 16px;
        box-shadow: 0 1px 2px rgba(11, 12, 14, 0.05), 0 12px 28px -16px rgba(11, 12, 14, 0.14);
    }

    .op0-brand {
        display: flex;
        align-items: center;
        gap: 12px;
    }
    .op0-mark {
        min-width: 40px;
        height: 40px;
        padding: 0 10px;
        border-radius: 12px;
        background: var(--op-purple);
        color: #ffffff;
        display: grid;
        place-items: center;
        font-weight: 800;
        font-size: 18px;
        font-variant-numeric: tabular-nums;
        flex-shrink: 0;
        box-shadow: 0 2px 10px color-mix(in srgb, var(--op-purple) 28%, transparent);
    }
    .op0-brand-copy {
        display: flex;
        flex-direction: column;
    }
    .op0-kicker {
        font-size: 11px;
        font-weight: 700;
        letter-spacing: 0.08em;
        text-transform: uppercase;
        color: var(--op-muted);
    }
    .op0-top h1 {
        margin: 1px 0 0;
        font-size: 18px;
        font-weight: 800;
        letter-spacing: -0.02em;
    }

    .op0-top-actions {
        display: flex;
        align-items: center;
        flex-wrap: wrap;
        gap: 8px;
    }

    .op0-pill {
        display: inline-flex;
        align-items: center;
        gap: 7px;
        padding: 6px 12px;
        border-radius: 999px;
        font-size: 12px;
        font-weight: 700;
        border: 1px solid var(--op-rule);
        background: var(--op-surface-2);
    }
    .op0-pill.tone-live {
        background: color-mix(in srgb, var(--op-live) 11%, var(--op-surface));
        border-color: color-mix(in srgb, var(--op-live) 34%, transparent);
        color: var(--op-live);
    }
    .op0-pill.tone-group {
        background: var(--op-tint);
        border-color: color-mix(in srgb, var(--op-purple) 34%, transparent);
        color: var(--op-purple);
    }
    .op0-pill.tone-muted {
        background: color-mix(in srgb, var(--op-warn) 11%, var(--op-surface));
        border-color: color-mix(in srgb, var(--op-warn) 34%, transparent);
        color: var(--op-warn);
    }
    .op0-pill.tone-offline {
        color: var(--op-ink-2);
    }

    .op0-dot {
        width: 8px;
        height: 8px;
        border-radius: 50%;
        background: currentColor;
        display: inline-block;
    }
    .op0-pill.tone-offline .op0-dot {
        background: transparent;
        border: 2px solid currentColor;
        box-sizing: border-box;
    }
    .op0-dot.pulse {
        box-shadow: 0 0 0 3px color-mix(in srgb, currentColor 24%, transparent);
    }

    .op0-ghost,
    .op0-close,
    .op0-owner-btn,
    .op0-secondary {
        font: inherit;
        font-size: 13px;
        font-weight: 600;
        padding: 7px 12px;
        border-radius: 10px;
        border: 1px solid var(--op-rule);
        background: var(--op-surface);
        color: var(--op-ink);
        cursor: pointer;
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 6px;
        transition: background 120ms ease, border-color 120ms ease;
    }
    .op0-ghost:hover,
    .op0-close:hover,
    .op0-secondary:hover {
        background: var(--op-surface-2);
        border-color: var(--op-rule-strong);
    }
    .op0-owner-btn.active {
        background: var(--op-purple);
        color: #ffffff;
        border-color: var(--op-purple);
    }
    .op0-badge {
        background: var(--op-danger);
        color: #fff;
        font-size: 11px;
        font-weight: 700;
        padding: 1px 6px;
        border-radius: 999px;
    }

    .op0-deeplink-bar {
        display: flex;
        align-items: center;
        justify-content: space-between;
        flex-wrap: wrap;
        gap: 8px;
        padding: 10px 14px;
        border-radius: 12px;
        background: var(--op-tint);
        border: 1px solid color-mix(in srgb, var(--op-purple) 28%, transparent);
        font-size: 13px;
    }
    .op0-mono {
        font-family: ui-monospace, SFMono-Regular, monospace;
        font-size: 12px;
        color: var(--op-ink-2);
    }

    .op0-body {
        display: grid;
        grid-template-columns: 1fr;
        gap: 16px;
        align-items: start;
    }
    .op0-frame.has-drawer .op0-body {
        grid-template-columns: minmax(0, 1.05fr) minmax(320px, 0.95fr);
    }

    .op0-stage {
        display: grid;
        grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
        gap: 14px;
        align-items: start;
    }
    .op0-frame.has-drawer .op0-stage {
        grid-template-columns: 1fr;
    }

    .op0-status-card,
    .op0-dialpad-card,
    .op0-incall,
    .op0-vm,
    .op0-owner {
        background: var(--op-surface);
        border: 1px solid var(--op-rule);
        border-radius: 16px;
        padding: 16px 18px;
        box-shadow: 0 1px 2px rgba(11, 12, 14, 0.05), 0 12px 28px -16px rgba(11, 12, 14, 0.14);
    }

    .op0-card-row {
        display: flex;
        align-items: center;
        gap: 14px;
    }
    .op0-avatar {
        width: 48px;
        height: 48px;
        border-radius: 14px;
        background: var(--op-surface-2);
        border: 1.5px solid var(--op-rule);
        color: var(--op-ink);
        display: grid;
        place-items: center;
        font-weight: 800;
        font-size: 20px;
        font-variant-numeric: tabular-nums;
        flex-shrink: 0;
    }
    .op0-avatar.live {
        border-color: var(--op-purple);
        background: var(--op-tint);
        color: var(--op-purple);
    }
    .op0-name-line {
        display: flex;
        align-items: center;
        flex-wrap: wrap;
        gap: 7px;
        font-size: 16px;
    }
    .op0-handle {
        font-size: 13px;
        color: var(--op-muted);
    }
    .op0-ext {
        font-size: 11px;
        font-weight: 700;
        padding: 2px 8px;
        border-radius: 999px;
        background: var(--op-surface-2);
        border: 1px solid var(--op-rule);
        color: var(--op-ink-2);
    }
    .op0-sub {
        margin: 4px 0 0;
        font-size: 13px;
        color: var(--op-ink-2);
    }

    .op0-room-banner {
        margin-top: 14px;
        padding: 14px;
        border-radius: 14px;
        background: var(--op-tint);
        border: 1px solid color-mix(in srgb, var(--op-purple) 26%, transparent);
    }
    .op0-room-head {
        display: flex;
        justify-content: space-between;
        align-items: center;
        gap: 8px;
        margin-bottom: 6px;
    }
    .op0-live-tag {
        font-size: 10px;
        font-weight: 800;
        letter-spacing: 0.09em;
        color: var(--op-purple);
    }
    .op0-room-count {
        font-size: 12px;
        font-weight: 700;
        color: var(--op-ink);
    }
    .op0-room-name {
        font-size: 17px;
        font-weight: 800;
    }
    .op0-room-topic {
        margin: 4px 0 10px;
        font-size: 13px;
        color: var(--op-ink-2);
    }
    .op0-room-avatars {
        display: flex;
        align-items: center;
        gap: 6px;
        flex-wrap: wrap;
    }
    .op0-mini {
        width: 28px;
        height: 28px;
        border-radius: 50%;
        background: var(--op-surface);
        border: 1px solid var(--op-rule);
        color: var(--op-ink);
        display: grid;
        place-items: center;
        font-size: 12px;
        font-weight: 700;
    }
    .op0-mini.host {
        background: var(--op-purple);
        color: #ffffff;
        border-color: var(--op-purple);
    }
    .op0-mini.join {
        width: auto;
        padding: 0 10px;
        border-radius: 999px;
        border-style: dashed;
        border-color: var(--op-purple);
        color: var(--op-purple);
        font-size: 11px;
    }

    .op0-greeting-box {
        margin-top: 14px;
        padding: 14px 15px;
        border-radius: 12px;
        background: var(--op-surface-2);
        border: 1px solid var(--op-rule);
        border-left: 3px solid var(--op-purple);
    }
    .op0-greeting-label {
        font-size: 11px;
        font-weight: 700;
        text-transform: uppercase;
        letter-spacing: 0.06em;
        color: var(--op-muted);
        margin-bottom: 6px;
    }
    .op0-greeting-box blockquote {
        margin: 0;
        font-size: 14px;
        line-height: 1.5;
        color: var(--op-ink);
    }
    .op0-play-chip {
        margin-top: 10px;
        font: inherit;
        font-size: 12px;
        font-weight: 700;
        padding: 6px 11px;
        border-radius: 999px;
        border: 1px solid var(--op-rule);
        background: var(--op-surface);
        color: var(--op-ink);
        cursor: pointer;
    }

    .op0-direct-banner {
        margin-top: 14px;
        display: flex;
        align-items: center;
        justify-content: space-between;
        flex-wrap: wrap;
        gap: 8px;
        padding: 10px 12px;
        border-radius: 12px;
        background: var(--op-surface-2);
        border: 1px solid var(--op-rule);
        font-size: 12px;
        color: var(--op-ink-2);
    }
    .op0-tag {
        padding: 2px 8px;
        border-radius: 999px;
        background: color-mix(in srgb, var(--op-live) 14%, transparent);
        color: var(--op-live);
        font-weight: 700;
    }

    .op0-route-bar {
        margin-top: 12px;
        padding: 10px 12px;
        border-radius: 12px;
        background: var(--op-tint);
        border: 1px solid color-mix(in srgb, var(--op-purple) 24%, transparent);
        display: flex;
        align-items: center;
        justify-content: space-between;
        flex-wrap: wrap;
        gap: 8px;
    }
    .op0-route-info {
        display: flex;
        flex-direction: column;
        gap: 2px;
        min-width: 0;
    }
    .op0-route-kicker {
        font-size: 10px;
        font-weight: 800;
        text-transform: uppercase;
        letter-spacing: 0.07em;
        color: var(--op-purple);
    }
    .op0-route-trace {
        font-family: ui-monospace, SFMono-Regular, monospace;
        font-size: 11.5px;
        color: var(--op-ink);
        word-break: break-word;
    }
    .op0-route-actions {
        display: flex;
        align-items: center;
        flex-wrap: wrap;
        gap: 6px;
    }
    .op0-route-btn {
        font: inherit;
        font-size: 12px;
        font-weight: 700;
        padding: 6px 11px;
        border-radius: 9px;
        border: 1px solid var(--op-purple);
        background: var(--op-purple);
        color: #ffffff;
        cursor: pointer;
        transition: background 120ms ease;
    }
    .op0-route-btn:hover {
        background: var(--op-purple-hi);
    }
    .op0-route-desc {
        margin: 0 0 8px;
        font-size: 12.5px;
        line-height: 1.45;
        color: var(--op-ink-2);
    }
    .op0-route-diag {
        margin-top: 8px;
        padding: 9px 11px;
        border-radius: 10px;
        background: #fff7ed;
        border: 1px solid #fdba74;
        color: #9a3412;
        font-size: 12px;
        display: flex;
        flex-direction: column;
        gap: 3px;
    }

    /* Keypad */
    .op0-display {
        text-align: center;
        padding: 2px 0 10px;
        border-bottom: 1px solid var(--op-rule);
        margin-bottom: 10px;
    }
    .op0-digits-row {
        display: flex;
        align-items: center;
        justify-content: center;
        gap: 10px;
    }
    .op0-digits {
        font-size: 32px;
        font-weight: 800;
        letter-spacing: 0.06em;
        line-height: 1.05;
        font-variant-numeric: tabular-nums;
    }
    .op0-bksp {
        background: var(--op-surface-2);
        border: 1px solid var(--op-rule);
        border-radius: 10px;
        padding: 6px 10px;
        font-size: 16px;
        cursor: pointer;
        color: var(--op-ink);
    }
    .op0-display-hint {
        display: block;
        margin-top: 4px;
        font-size: 12px;
        color: var(--op-muted);
    }

    .op0-field {
        display: flex;
        flex-direction: column;
        gap: 5px;
        margin-bottom: 12px;
        font-size: 12px;
        font-weight: 600;
        color: var(--op-ink);
    }
    .op0-opt {
        font-style: normal;
        font-weight: 500;
        color: var(--op-muted);
    }
    .op0-field input,
    .op0-field textarea,
    .op0-section textarea,
    .op0-inline-form input {
        font: inherit;
        font-size: 14px;
        font-weight: 400;
        padding: 10px 12px;
        border-radius: 11px;
        border: 1px solid var(--op-rule-strong);
        background: var(--op-input);
        color: var(--op-ink);
        box-sizing: border-box;
        width: 100%;
        transition: border-color 120ms ease, box-shadow 120ms ease;
    }
    .op0-field input:focus,
    .op0-field textarea:focus,
    .op0-section textarea:focus,
    .op0-inline-form input:focus {
        outline: none;
        border-color: var(--op-purple);
        box-shadow: 0 0 0 3px color-mix(in srgb, var(--op-purple) 15%, transparent);
    }

    .op0-keys {
        display: grid;
        grid-template-columns: repeat(3, 1fr);
        gap: 7px;
        margin-bottom: 11px;
    }
    .op0-key {
        min-height: 48px;
        border-radius: 12px;
        border: 1px solid var(--op-rule);
        background: var(--op-surface-2);
        color: var(--op-ink);
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        gap: 1px;
        cursor: pointer;
        transition: transform 90ms ease, background 120ms ease, border-color 120ms ease;
    }
    .op0-key:hover {
        background: var(--op-surface);
        border-color: var(--op-rule-strong);
    }
    .op0-key:active {
        transform: scale(0.97);
    }
    .op0-key-num {
        font-size: 22px;
        font-weight: 700;
        line-height: 1;
        font-variant-numeric: tabular-nums;
    }
    .op0-key-sub {
        font-size: 9px;
        font-weight: 700;
        letter-spacing: 0.08em;
        color: var(--op-muted);
    }
    .op0-key.op-zero {
        background: var(--op-tint);
        border: 2px solid var(--op-purple);
        color: var(--op-purple);
        box-shadow: 0 4px 14px color-mix(in srgb, var(--op-purple) 16%, transparent);
    }
    .op0-key.op-zero .op0-key-sub {
        color: var(--op-purple);
        font-size: 8.5px;
    }

    .op0-cta-row {
        display: flex;
        flex-direction: column;
        gap: 8px;
    }
    .op0-call-btn,
    .op0-primary {
        width: 100%;
        min-height: 52px;
        border-radius: 14px;
        border: 0;
        background: var(--op-live);
        color: #ffffff;
        font: inherit;
        font-size: 16px;
        font-weight: 700;
        cursor: pointer;
        padding: 12px 18px;
        transition: background 120ms ease, transform 90ms ease;
    }
    .op0-call-btn:active,
    .op0-primary:active {
        transform: translateY(1px);
    }
    .op0-call-btn.mode-group,
    .op0-call-btn.mode-offline,
    .op0-primary {
        background: var(--op-purple);
        color: #ffffff;
        box-shadow: 0 4px 14px color-mix(in srgb, var(--op-purple) 26%, transparent);
    }
    .op0-call-btn.mode-group:hover,
    .op0-call-btn.mode-offline:hover,
    .op0-primary:hover {
        background: var(--op-purple-hi);
    }
    .op0-footnote {
        margin: 10px 0 0;
        font-size: 13px;
        color: var(--op-ink-2);
        text-align: center;
    }

    /* Active Call */
    .op0-incall {
        text-align: center;
    }
    .op0-incall-badge {
        display: inline-block;
        padding: 4px 10px;
        border-radius: 999px;
        font-size: 12px;
        font-weight: 700;
        background: color-mix(in srgb, var(--op-live) 14%, transparent);
        color: var(--op-live);
    }
    .op0-incall-clock {
        margin: 10px 0 4px;
        font-size: 38px;
        font-weight: 800;
        font-variant-numeric: tabular-nums;
    }
    .op0-incall-line {
        margin: 0 0 16px;
        font-size: 14px;
        color: var(--op-ink-2);
    }
    .op0-incall-controls {
        margin-top: 16px;
        display: flex;
        justify-content: center;
        flex-wrap: wrap;
        gap: 10px;
    }
    .op0-ctrl {
        padding: 11px 16px;
        border-radius: 12px;
        border: 1px solid var(--op-rule);
        background: var(--op-surface-2);
        color: var(--op-ink);
        font: inherit;
        font-weight: 600;
        cursor: pointer;
    }
    .op0-ctrl.muted {
        background: color-mix(in srgb, var(--op-warn) 14%, var(--op-surface));
        border-color: var(--op-warn);
    }
    .op0-hangup {
        padding: 11px 22px;
        border-radius: 12px;
        border: 0;
        background: var(--op-danger);
        color: #fff;
        font: inherit;
        font-weight: 700;
        cursor: pointer;
    }

    /* Waveform & Voicemail */
    .op0-vm-head {
        display: flex;
        align-items: center;
        justify-content: space-between;
        margin-bottom: 12px;
    }
    .op0-vm-head h2 {
        margin: 0;
        font-size: 18px;
    }
    .op0-vm-limit {
        font-size: 12px;
        color: var(--op-muted);
    }
    .op0-recorder {
        padding: 14px;
        border-radius: 14px;
        background: var(--op-surface-2);
        border: 1px solid var(--op-rule);
        margin-bottom: 12px;
    }
    .op0-wave {
        height: 46px;
        display: flex;
        align-items: center;
        justify-content: center;
        gap: 4px;
    }
    .op0-wave span {
        width: 5px;
        border-radius: 999px;
        background: color-mix(in srgb, var(--op-purple) 34%, var(--op-rule-strong));
        transition: height 140ms ease;
    }
    .op0-wave.recording span {
        background: var(--op-danger);
    }
    .op0-wave.live span {
        background: var(--op-live);
    }
    .op0-rec-row {
        margin-top: 12px;
        display: flex;
        align-items: center;
        justify-content: space-between;
        flex-wrap: wrap;
        gap: 8px;
    }
    .op0-rec-timer {
        font-size: 13px;
        font-weight: 700;
        font-variant-numeric: tabular-nums;
        color: var(--op-ink-2);
    }
    .op0-rec-timer.live {
        color: var(--op-danger);
    }
    .op0-rec-btns {
        display: flex;
        flex-wrap: wrap;
        gap: 6px;
    }
    .op0-rec-btn {
        font: inherit;
        font-size: 13px;
        font-weight: 700;
        padding: 8px 14px;
        border-radius: 999px;
        border: 0;
        background: var(--op-danger);
        color: #fff;
        cursor: pointer;
    }
    .op0-rec-btn.stop {
        background: var(--op-ink);
        color: var(--op-surface);
    }
    .op0-vm-actions {
        display: grid;
        grid-template-columns: auto 1fr;
        gap: 10px;
    }
    .op0-err {
        margin: 8px 0 0;
        font-size: 12px;
        color: var(--op-danger);
        font-weight: 600;
    }
    .op0-vm-sent {
        text-align: center;
        padding: 12px 4px;
    }
    .op0-sent-check {
        width: 48px;
        height: 48px;
        margin: 0 auto 10px;
        border-radius: 50%;
        background: color-mix(in srgb, var(--op-live) 14%, transparent);
        color: var(--op-live);
        display: grid;
        place-items: center;
        font-size: 24px;
        font-weight: 800;
    }
    .op0-sent-meta {
        display: flex;
        justify-content: center;
        flex-wrap: wrap;
        gap: 8px 14px;
        margin: 12px 0 18px;
        font-size: 12px;
        color: var(--op-muted);
    }

    /* Owner Controls Drawer */
    .op0-owner-head {
        display: flex;
        align-items: flex-start;
        justify-content: space-between;
        flex-wrap: wrap;
        gap: 10px;
        margin-bottom: 12px;
    }
    .op0-owner-kicker {
        font-size: 11px;
        font-weight: 700;
        text-transform: uppercase;
        letter-spacing: 0.07em;
        color: var(--op-muted);
    }
    .op0-owner-head h2 {
        margin: 2px 0 0;
        font-size: 18px;
    }
    .op0-mute-pill {
        font: inherit;
        font-size: 12px;
        font-weight: 700;
        padding: 7px 11px;
        border-radius: 999px;
        border: 1px solid var(--op-rule);
        background: var(--op-surface-2);
        color: var(--op-ink);
        cursor: pointer;
    }
    .op0-mute-pill.is-muted {
        background: color-mix(in srgb, var(--op-warn) 14%, var(--op-surface));
        border-color: var(--op-warn);
        color: var(--op-warn);
    }
    .op0-tabs {
        display: grid;
        grid-template-columns: 1fr 1fr;
        gap: 6px;
        padding: 4px;
        border-radius: 12px;
        background: var(--op-surface-2);
        border: 1px solid var(--op-rule);
        margin-bottom: 14px;
    }
    .op0-tabs button {
        font: inherit;
        font-size: 13px;
        font-weight: 700;
        padding: 8px 10px;
        border-radius: 9px;
        border: 0;
        background: transparent;
        color: var(--op-ink-2);
        cursor: pointer;
    }
    .op0-tabs button.active {
        background: var(--op-surface);
        color: var(--op-ink);
        box-shadow: 0 1px 4px rgba(11, 12, 14, 0.08);
    }

    .op0-section {
        margin-bottom: 16px;
    }
    .op0-section h3 {
        margin: 0 0 8px;
        font-size: 12px;
        font-weight: 700;
        text-transform: uppercase;
        letter-spacing: 0.06em;
        color: var(--op-muted);
    }

    .op0-mode-grid {
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 8px;
    }
    .op0-mode-btn {
        text-align: left;
        padding: 10px 11px;
        border-radius: 12px;
        border: 1px solid var(--op-rule);
        background: var(--op-surface-2);
        color: var(--op-ink);
        cursor: pointer;
        display: flex;
        flex-direction: column;
        gap: 3px;
        font: inherit;
    }
    .op0-mode-btn strong {
        font-size: 13px;
    }
    .op0-mode-btn span {
        font-size: 11px;
        color: var(--op-muted);
        line-height: 1.3;
    }
    .op0-mode-btn.selected {
        border: 2px solid var(--op-purple);
        background: var(--op-tint);
    }

    .op0-room-list {
        display: flex;
        flex-direction: column;
        gap: 7px;
        margin-bottom: 8px;
    }
    .op0-room-opt {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 8px;
        padding: 10px 12px;
        border-radius: 12px;
        border: 1px solid var(--op-rule);
        background: var(--op-surface-2);
        color: var(--op-ink);
        text-align: left;
        cursor: pointer;
        font: inherit;
    }
    .op0-room-opt strong {
        display: block;
        font-size: 13px;
    }
    .op0-room-opt span {
        font-size: 11px;
        color: var(--op-muted);
    }
    .op0-room-opt.selected {
        border: 2px solid var(--op-purple);
        background: var(--op-tint);
    }
    .op0-room-pill {
        white-space: nowrap;
        padding: 3px 8px;
        border-radius: 999px;
        background: var(--op-surface);
        border: 1px solid var(--op-rule);
        font-weight: 700;
        color: var(--op-ink) !important;
    }

    .op0-inline-form {
        display: flex;
        gap: 8px;
    }
    .op0-inline-form button {
        white-space: nowrap;
        flex-shrink: 0;
    }
    .op0-btn-row {
        display: flex;
        flex-wrap: wrap;
        gap: 6px;
        margin-top: 8px;
    }
    .op0-secondary.sm {
        font-size: 12px;
        padding: 6px 10px;
    }
    .op0-check {
        display: flex;
        align-items: center;
        gap: 8px;
        font-size: 13px;
        margin-bottom: 6px;
        cursor: pointer;
    }
    .op0-check input[type='checkbox'] {
        accent-color: var(--op-purple);
    }
    .op0-owner-status {
        margin: 8px 0 0;
        font-size: 12px;
        font-weight: 600;
        color: var(--op-live);
    }

    .op0-inbox {
        display: flex;
        flex-direction: column;
        gap: 10px;
    }
    .op0-empty {
        margin: 0;
        font-size: 13px;
        color: var(--op-muted);
        line-height: 1.5;
    }
    .op0-vm-item {
        padding: 12px;
        border-radius: 12px;
        background: var(--op-surface-2);
        border: 1px solid var(--op-rule);
    }
    .op0-vm-item.unread {
        border-left: 4px solid var(--op-purple);
    }
    .op0-vm-item-head {
        display: flex;
        justify-content: space-between;
        align-items: baseline;
        gap: 8px;
        font-size: 13px;
        margin-bottom: 6px;
    }
    .op0-vm-item-head span {
        font-size: 11px;
        color: var(--op-muted);
    }
    .op0-mini-wave {
        height: 22px;
        display: flex;
        align-items: center;
        gap: 3px;
        margin-bottom: 6px;
    }
    .op0-mini-wave span {
        width: 4px;
        border-radius: 999px;
        background: var(--op-purple);
    }
    .op0-vm-note {
        margin: 0 0 6px;
        font-size: 13px;
        line-height: 1.45;
    }
    .op0-missed {
        margin-top: 6px;
        padding-top: 10px;
        border-top: 1px solid var(--op-rule);
    }
    .op0-missed h3 {
        margin: 0 0 6px;
        font-size: 12px;
        color: var(--op-muted);
    }
    .op0-missed ul {
        list-style: none;
        padding: 0;
        margin: 0;
        display: flex;
        flex-direction: column;
        gap: 5px;
        font-size: 12px;
    }
    .op0-missed li {
        display: flex;
        justify-content: space-between;
        gap: 8px;
    }
    .op0-dim {
        color: var(--op-muted);
    }

    .op0-claim-btn {
        border: 1.5px solid var(--op-purple);
        background: var(--op-tint);
        color: var(--op-purple);
        border-radius: 999px;
        padding: 7px 14px;
        font-size: 13px;
        font-weight: 700;
        cursor: pointer;
    }
    .op0-claim-btn:hover {
        background: var(--op-purple);
        color: #ffffff;
    }
    .op0-my-ext.active {
        border-color: var(--op-purple);
        color: var(--op-purple);
        background: var(--op-tint);
    }

    .op0-ring-banner {
        display: flex;
        align-items: center;
        justify-content: space-between;
        flex-wrap: wrap;
        gap: 12px;
        padding: 14px 18px;
        border-radius: 16px;
        background: var(--op-purple);
        color: #ffffff;
        box-shadow: 0 10px 28px -10px color-mix(in srgb, var(--op-purple) 55%, transparent);
    }
    .op0-ring-info {
        display: flex;
        align-items: center;
        gap: 12px;
    }
    .op0-ring-info strong {
        display: block;
        font-size: 15px;
    }
    .op0-ring-info span {
        font-size: 13px;
        opacity: 0.9;
    }
    .op0-ring-dot {
        width: 12px;
        height: 12px;
        border-radius: 999px;
        background: #4ade80;
        box-shadow: 0 0 0 6px rgba(74, 222, 128, 0.3);
        flex-shrink: 0;
    }
    .op0-ring-actions {
        display: flex;
        flex-wrap: wrap;
        gap: 8px;
    }
    .op0-accept-btn {
        border: none;
        border-radius: 999px;
        background: #ffffff;
        color: var(--op-purple);
        padding: 8px 16px;
        font-size: 13px;
        font-weight: 800;
        cursor: pointer;
    }
    .op0-accept-btn:hover {
        background: var(--op-tint);
    }

    .op0-claim-card {
        background: var(--op-surface);
        border: 1.5px solid var(--op-purple);
        border-radius: 16px;
        padding: 18px;
        display: flex;
        flex-direction: column;
        gap: 12px;
        box-shadow: 0 12px 28px -18px rgba(159, 15, 128, 0.28);
    }
    .op0-claim-head {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 10px;
    }
    .op0-claim-head h2 {
        margin: 2px 0 0;
        font-size: 18px;
    }
    .op0-claim-form {
        display: grid;
        grid-template-columns: minmax(160px, 1fr) minmax(180px, 1.2fr) auto;
        gap: 10px;
        align-items: end;
    }
    .op0-claim-input-wrap {
        display: flex;
        align-items: center;
        border: 1px solid var(--op-rule-strong);
        border-radius: 10px;
        background: var(--op-input);
        padding-left: 10px;
    }
    .op0-claim-input-wrap input {
        border: none !important;
        background: transparent !important;
        font-size: 18px;
        font-weight: 700;
        font-variant-numeric: tabular-nums;
        padding-left: 4px;
    }
    .op0-hash-prefix {
        font-weight: 800;
        color: var(--op-purple);
        font-size: 18px;
    }
    .op0-claim-go {
        height: 42px;
        white-space: nowrap;
        padding: 0 18px;
    }
    .op0-avail-row {
        padding: 8px 12px;
        border-radius: 10px;
        font-size: 13px;
        font-weight: 700;
    }
    .op0-avail-row.is-ok {
        background: rgba(0, 125, 80, 0.1);
        color: var(--op-live);
        border: 1px solid rgba(0, 125, 80, 0.25);
    }
    .op0-avail-row.is-taken {
        background: rgba(199, 56, 49, 0.08);
        color: var(--op-danger);
        border: 1px solid rgba(199, 56, 49, 0.25);
    }
    .op0-suggestions {
        display: flex;
        align-items: center;
        flex-wrap: wrap;
        gap: 6px;
        font-size: 12px;
        color: var(--op-muted);
    }
    .op0-sug-chip {
        border: 1px solid var(--op-rule-strong);
        background: var(--op-surface-2);
        color: var(--op-purple);
        border-radius: 999px;
        padding: 4px 10px;
        font-size: 12px;
        font-weight: 700;
        cursor: pointer;
    }
    .op0-sug-chip:hover {
        border-color: var(--op-purple);
        background: var(--op-tint);
    }

    .op0-unclaimed-banner {
        display: flex;
        align-items: center;
        justify-content: space-between;
        flex-wrap: wrap;
        gap: 12px;
        padding: 14px;
        border-radius: 12px;
        background: var(--op-tint);
        border: 1.5px dashed var(--op-purple);
    }
    .op0-unclaimed-banner p {
        margin: 4px 0 0;
        font-size: 13px;
        color: var(--op-ink-2);
    }

    .op0-share-strip {
        margin-top: 12px;
        padding-top: 10px;
        border-top: 1px solid var(--op-rule);
        display: flex;
        align-items: center;
        justify-content: space-between;
        flex-wrap: wrap;
        gap: 8px;
        font-size: 12px;
    }
    .op0-share-btns {
        display: flex;
        flex-wrap: wrap;
        gap: 6px;
    }
    .op0-link-chip {
        border: 1px solid var(--op-rule);
        background: var(--op-surface-2);
        color: var(--op-ink-2);
        border-radius: 999px;
        padding: 4px 10px;
        font-size: 11px;
        font-weight: 600;
        cursor: pointer;
    }
    .op0-link-chip:hover {
        border-color: var(--op-purple);
        color: var(--op-purple);
    }

    .op0-rtc-meta {
        display: flex;
        flex-wrap: wrap;
        justify-content: center;
        gap: 10px;
        font-size: 12px;
        color: var(--op-muted);
        margin-bottom: 10px;
    }
    .op0-audio-player {
        width: 100%;
        height: 36px;
        margin: 6px 0;
    }
    .op0-danger-btn {
        border: 1px solid color-mix(in srgb, var(--op-danger) 45%, transparent);
        background: color-mix(in srgb, var(--op-danger) 8%, transparent);
        color: var(--op-danger);
        border-radius: 10px;
        padding: 6px 10px;
        font-size: 12px;
        font-weight: 700;
        cursor: pointer;
    }
    .op0-danger-btn:hover {
        background: var(--op-danger);
        color: #ffffff;
    }
    .op0-switch-owned {
        padding: 12px 0;
    }

    @media (max-width: 860px) {
        .op0-stage,
        .op0-frame.has-drawer .op0-body,
        .op0-claim-form {
            grid-template-columns: 1fr;
        }
        /* A live call is the first thing on a phone screen. */
        .op0-incall {
            order: -1;
        }
        .op0-owner {
            order: -1;
        }
        .op0-top {
            padding: 12px 14px;
            /* The keypad is taller than a phone screen: keep "Open Memex"
               in reach while the person scrolls to a key. */
            position: sticky;
            top: 0;
            z-index: 3;
        }
        .op0-mode-grid {
            grid-template-columns: 1fr;
        }
        .op0-vm-actions {
            grid-template-columns: 1fr;
        }
    }
</style>
