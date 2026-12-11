<script lang="ts">
    // r[impl app.voice.panel]
    import { meterPos, SENS_MIN, SENS_MAX } from './voicegate';
    import { VoiceSettingsModel, type VoiceSettingsProps } from './ui/voicesettings.gen.svelte';
    import { operator0 } from './operator0.gen.svelte';
    import { describeDirectoryPresence, type OperatorMode } from './operator0.gen';

    const OP0_MODES: { id: OperatorMode; label: string }[] = [
        { id: 'live_direct', label: 'Live Direct' },
        { id: 'live_group', label: 'Group Call' },
        { id: 'muted', label: 'Mute Rings' },
        { id: 'offline', label: 'Offline' },
    ];

    const myPrimaryExt = $derived(operator0.myNumbers[0] ?? null);
    const activeVoiceExt = $derived(myPrimaryExt ? myPrimaryExt.ext : '0');
    const activeVoiceMode = $derived(myPrimaryExt ? myPrimaryExt.mode : operator0.config.mode);
    const activeVoicePill = $derived(
        myPrimaryExt ? describeDirectoryPresence(myPrimaryExt).pillLabel : operator0.presence.pillLabel
    );
    const activeVoiceUnread = $derived(operator0.unreadInboxCountOf(activeVoiceExt));
    const activeVoiceRoutingPage = $derived(operator0.routingPageRefForExt(activeVoiceExt));
    const activeVoiceRouteDiags = $derived(operator0.diagnosticsForPage(activeVoiceRoutingPage));

    function setVoiceLineMode(mode: OperatorMode) {
        if (myPrimaryExt && operator0.backendOnline) {
            void operator0.setExtPresence(myPrimaryExt.ext, mode);
        } else {
            operator0.setMode(mode);
        }
    }

    function openOperator0Controls(ext?: string) {
        props.onClose();
        window.dispatchEvent(
            new CustomEvent('memex:open-operator0', {
                detail: { number: ext ?? activeVoiceExt, ownerPreview: true },
            })
        );
    }

    function openCustomizeDialRoutePage() {
        props.onClose();
        operator0.customizeDialRoutePage(activeVoiceExt, false);
    }

    let props: VoiceSettingsProps = $props();
    const m = new VoiceSettingsModel(() => props);
    $effect(() => m.focusEffect());
    $effect(() => {
        void operator0.bootstrapLive();
    });
</script>

<div class="voiceset" role="dialog" aria-label="Voice settings" tabindex="-1" bind:this={m.box} onkeydown={(e) => m.key(e)}>
    <header>
        <h2>Voice</h2>
        <button class="vsclose" aria-label="Close voice settings" title="close (Esc)" onclick={() => props.onClose()}>✕</button>
    </header>

    <fieldset>
        <legend>How your mic sends</legend>
        {#each m.modes as opt (opt.id)}
            <label class="vsmode">
                <input type="radio" name="voice-mode" value={opt.id} checked={props.mode === opt.id} onchange={() => props.onMode(opt.id)} />
                <span><b>{opt.name}</b> <small>{opt.hint}</small></span>
            </label>
        {/each}
    </fieldset>

    <div class="vsgroup" class:dim={props.mode !== 'vad'}>
        <div class="vshead">
            <label for="voice-sens">Input sensitivity</label>
            <label class="vscheck">
                <input type="checkbox" checked={props.auto} onchange={(e) => props.onSensitivity(e.currentTarget.checked, props.threshold)} />
                Automatic
            </label>
        </div>
        <!-- The meter is the slider's track: your level fills it, green
             while voice goes out, and the thumb is the line it must cross. -->
        <div class="vsmeter" class:auto={props.auto}>
            <div class="vsbar" aria-hidden="true">
                <div class="vsfill" class:open={m.live && props.level!.open} style:width="{meterPos(m.db) * 100}%"></div>
                {#if props.auto && m.live}
                    <div class="vsfloor" title="noise floor" style:left="{meterPos(props.level!.floor) * 100}%"></div>
                {/if}
            </div>
            <input
                id="voice-sens"
                type="range"
                min={SENS_MIN}
                max={SENS_MAX}
                step="1"
                value={props.threshold}
                disabled={props.auto}
                aria-valuetext={props.auto ? 'automatic' : `${props.threshold} dB`}
                aria-describedby="voice-sens-hint"
                oninput={(e) => props.onSensitivity(false, +e.currentTarget.value)}
            />
        </div>
        <p class="vshint" id="voice-sens-hint">
            {#if !m.live && !props.calling}
                Check your mic to see your level.
            {:else if !m.live}
                Your level shows here while your mic sends.
            {:else}
                You: {m.dbText(m.db)}{props.level!.open ? ', sending' : ''}.
            {/if}
            {props.auto
                ? 'Automatic follows the room and listens for speech.'
                : `Sounds louder than ${props.threshold} dB open the mic.`}
        </p>
        {#if !props.calling}
            <button class="vstest" aria-pressed={props.testing} onclick={() => props.onTest()}>{props.testing ? 'Stop the mic check' : 'Check mic'}</button>
        {/if}
    </div>

    <div class="vsgroup">
        <div class="vshead">
            <label for="voice-gain">Mic volume</label>
            <output for="voice-gain">{m.pct(props.gain)}</output>
        </div>
        <input
            id="voice-gain"
            type="range"
            min="0"
            max="200"
            step="5"
            value={Math.round(props.gain * 100)}
            aria-valuetext={m.pct(props.gain)}
            oninput={(e) => props.onGain(+e.currentTarget.value / 100)}
        />
        {#if m.live && props.level!.clip > 0}
            <p class="vshint warn">Too loud: your voice clips. Turn the mic volume down.</p>
        {/if}
    </div>

    {#if props.peers.length}
        <div class="vsgroup">
            <h3>People</h3>
            {#each props.peers as p (p.key)}
                <div class="vshead vspeer">
                    <label for="voice-vol-{p.key}">{p.name}</label>
                    <output for="voice-vol-{p.key}">{m.pct(p.volume)}</output>
                </div>
                <input
                    id="voice-vol-{p.key}"
                    type="range"
                    min="0"
                    max="200"
                    step="5"
                    value={Math.round(p.volume * 100)}
                    aria-valuetext={m.pct(p.volume)}
                    oninput={(e) => props.onPeerVolume(p.key, +e.currentTarget.value / 100)}
                />
            {/each}
        </div>
    {/if}

    <div class="vsgroup" data-testid="voice-operator0-controls">
        <div class="vshead">
            <h3>{myPrimaryExt ? `My Line · ext. ${myPrimaryExt.ext}` : 'Operator 0 & Personal Number'}</h3>
            <span class="vsop-pill">{activeVoicePill}</span>
        </div>
        {#if operator0.incomingRing}
            <div class="vsop-ring" role="alert">
                <strong>Incoming call on #{operator0.incomingRing.ext}</strong>
                <span>{operator0.incomingRing.caller_name}</span>
                <div class="vsop-ring-btns">
                    <button type="button" class="vsop-btn active" onclick={() => { void operator0.acceptIncomingRing(); openOperator0Controls(operator0.incomingRing?.ext); }}>
                        Accept
                    </button>
                    <button type="button" class="vsop-btn" onclick={() => operator0.declineIncomingRing(true)}>
                        Voicemail
                    </button>
                </div>
            </div>
        {/if}
        <div class="vsop-grid">
            {#each OP0_MODES as opt (opt.id)}
                <button
                    type="button"
                    class="vsop-btn"
                    class:active={activeVoiceMode === opt.id}
                    onclick={() => setVoiceLineMode(opt.id)}
                >
                    {opt.label}
                </button>
            {/each}
        </div>
        <button type="button" class="vstest vsop-open" onclick={() => openOperator0Controls()}>
            {myPrimaryExt
                ? `Manage #${myPrimaryExt.ext} & Voicemails${activeVoiceUnread > 0 ? ` (${activeVoiceUnread})` : ''}`
                : `Claim a Number / Open Dialer${activeVoiceUnread > 0 ? ` (${activeVoiceUnread})` : ''}`}
        </button>
        <button
            type="button"
            class="vstest vsop-open vsop-route-btn"
            data-testid="voice-customize-dial-route"
            onclick={() => openCustomizeDialRoutePage()}
        >
            Customize call routing Page
        </button>
        <p class="vshint vsop-route-meta">
            Routing Page: <code>{activeVoiceRoutingPage}</code>
            {#if activeVoiceRouteDiags.length > 0}
                <span class="vsop-route-warn"> · Diagnostic: {activeVoiceRouteDiags[0].message} (falling back to root)</span>
            {/if}
        </p>
    </div>
</div>

<style>
    /* Fixed over the chrome at the top right, like the friends drawer:
       a short window never pushes it under the ribbon, and the call
       tiles at the bottom right stay in sight. */
    .voiceset {
        position: fixed;
        right: 12px;
        top: 12px;
        z-index: 70;
        width: min(300px, calc(100vw - 32px));
        max-height: calc(100dvh - 24px);
        overflow-y: auto;
        box-sizing: border-box;
        padding: 10px 12px 12px;
        border-radius: 8px;
        background: #1c1c22;
        color: #eee;
        font-size: 13px;
        box-shadow: 0 6px 24px rgba(0, 0, 0, 0.5);
    }
    header {
        display: flex;
        align-items: center;
        justify-content: space-between;
    }
    h2 {
        margin: 0;
        font-size: 14px;
    }
    h3 {
        margin: 0 0 4px;
        font-size: 12px;
        font-weight: 600;
        color: #cfd2dc;
    }
    .vsclose {
        min-width: 28px;
        min-height: 28px;
        background: none;
        border: none;
        color: #cfd2dc;
        font: inherit;
        cursor: pointer;
    }
    fieldset {
        margin: 8px 0 0;
        padding: 0;
        border: none;
    }
    legend {
        padding: 0;
        margin-bottom: 2px;
        font-size: 12px;
        font-weight: 600;
        color: #cfd2dc;
    }
    .vsmode {
        display: flex;
        align-items: center;
        gap: 8px;
        min-height: 28px;
        cursor: pointer;
    }
    .vsmode small {
        color: #a9adba;
    }
    input[type='radio'],
    input[type='checkbox'] {
        flex: none;
        width: 18px;
        height: 18px;
        margin: 0;
        accent-color: #5be37a;
    }
    .vsgroup {
        margin-top: 10px;
        padding-top: 8px;
        border-top: 1px solid #2e2e38;
    }
    .vsgroup.dim .vsmeter,
    .vsgroup.dim .vshead {
        opacity: 0.6;
    }
    .vshead {
        display: flex;
        align-items: center;
        justify-content: space-between;
        min-height: 24px;
        font-weight: 600;
    }
    .vspeer {
        font-weight: 400;
    }
    .vscheck {
        display: flex;
        align-items: center;
        gap: 6px;
        min-height: 24px;
        font-weight: 400;
        cursor: pointer;
    }
    output {
        font-variant-numeric: tabular-nums;
        color: #cfd2dc;
    }
    input[type='range'] {
        display: block;
        width: 100%;
        height: 24px;
        margin: 0;
        accent-color: #5be37a;
        cursor: pointer;
    }
    input[type='range']:disabled {
        cursor: default;
    }
    input:focus-visible {
        outline: 2px solid #8ab4ff;
        outline-offset: 2px;
    }
    /* The meter sits under a see-through slider. Its ends are inset by
       half a thumb, so a level and the thumb line up. */
    .vsmeter {
        position: relative;
        height: 24px;
    }
    .vsbar {
        position: absolute;
        left: 8px;
        right: 8px;
        top: 8px;
        height: 8px;
        border-radius: 4px;
        background: #3a3a46;
        overflow: hidden;
    }
    .vsfill {
        height: 100%;
        background: #c9a227;
        transition: width 60ms linear;
    }
    .vsfill.open {
        background: #5be37a;
    }
    .vsfloor {
        position: absolute;
        top: 0;
        bottom: 0;
        width: 2px;
        margin-left: -1px;
        background: #eee;
        opacity: 0.7;
    }
    .vsmeter input[type='range'] {
        position: relative;
        appearance: none;
        -webkit-appearance: none;
        background: transparent;
    }
    .vsmeter input[type='range']::-webkit-slider-runnable-track {
        background: transparent;
        height: 24px;
    }
    .vsmeter input[type='range']::-moz-range-track {
        background: transparent;
    }
    .vsmeter input[type='range']::-webkit-slider-thumb {
        -webkit-appearance: none;
        width: 16px;
        height: 24px;
        border-radius: 3px;
        background: #f2f2f6;
        box-shadow: 0 0 0 1px #111;
    }
    .vsmeter input[type='range']::-moz-range-thumb {
        width: 16px;
        height: 24px;
        border-radius: 3px;
        border: none;
        background: #f2f2f6;
    }
    .vsmeter.auto input[type='range']::-webkit-slider-thumb {
        visibility: hidden;
    }
    .vsmeter.auto input[type='range']::-moz-range-thumb {
        visibility: hidden;
    }
    .vshint {
        margin: 4px 0 0;
        font-size: 12px;
        line-height: 1.4;
        color: #a9adba;
    }
    .vstest {
        margin-top: 6px;
        min-height: 28px;
        padding: 0 10px;
        border: 1px solid #4a4a58;
        border-radius: 5px;
        background: #26262e;
        color: #eee;
        font: inherit;
        cursor: pointer;
    }
    .vstest[aria-pressed='true'] {
        border-color: #5be37a;
    }
    .vshint.warn {
        color: #ffb35c;
    }
    .vsop-pill {
        font-size: 11px;
        font-weight: 600;
        color: #cfd2dc;
    }
    .vsop-grid {
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 6px;
        margin-top: 6px;
    }
    .vsop-btn {
        min-height: 28px;
        padding: 4px 8px;
        border: 1px solid #3c3c48;
        border-radius: 6px;
        background: #26262e;
        color: #e4e6ef;
        font: inherit;
        font-size: 12px;
        font-weight: 600;
        cursor: pointer;
    }
    .vsop-btn.active {
        border-color: #5be37a;
        background: rgba(91, 227, 122, 0.16);
        color: #ffffff;
    }
    .vsop-open {
        width: 100%;
        margin-top: 8px;
    }
    .vsop-route-btn {
        border-color: #9f0f80;
        background: rgba(159, 15, 128, 0.22);
        color: #ffffff;
        font-weight: 600;
    }
    .vsop-route-meta {
        font-size: 11px;
    }
    .vsop-route-warn {
        color: #ffb35c;
    }
    .vsop-ring {
        margin: 6px 0;
        padding: 8px;
        border-radius: 6px;
        background: rgba(159, 15, 128, 0.25);
        border: 1px solid #cf28a9;
        display: flex;
        flex-direction: column;
        gap: 4px;
    }
    .vsop-ring-btns {
        display: grid;
        grid-template-columns: 1fr 1fr;
        gap: 6px;
        margin-top: 4px;
    }
</style>
