<script lang="ts">
    // r[impl atproto.tie.make]
    import { APP_NAME } from './brand.ts';
    import WebKeyCard from './WebKeyCard.svelte';
    import { PeoplePanelModel, type PeoplePanelProps } from './ui/peoplepanel.gen.svelte';

    let props: PeoplePanelProps = $props();
    const m = new PeoplePanelModel(() => props);
</script>

<svelte:window onkeydown={(e) => m.onKey(e)} />

<div class="scrim" onclick={() => props.onClose()} role="presentation"></div>
<div class="people" role="dialog" aria-modal="true" aria-label="people">
    <header class="head">
        <h4>You</h4>
        <button type="button" class="ghost close" aria-label="Close" title="Close (Esc)" data-testid="people-close" onclick={() => props.onClose()}>✕</button>
    </header>
    {#if props.onProfiles}
        <div class="line">
            <span>Profile: <b>{props.profileLabel || 'Default'}</b></span>
            <button class="ghost" onclick={() => props.onProfiles?.()}>switch profile…</button>
        </div>
    {/if}
    {#if !props.connected && !props.me}
        <p class="muted">Waiting for the host…</p>
    {:else if !props.me}
        <p class="muted">You're anonymous on this device. Join to share pages by name and keep them on all your devices.</p>
        <div class="row"><button class="go" onclick={() => props.onJoin()}>join</button></div>
    {:else}
        {@const me = props.me}
        <div class="line">
            <b>{me.name || 'you'}</b>
            <span class="muted">{me.handles.length ? me.handles.map((h) => `@${h}`).join(' · ') : 'no handle yet'}</span>
        </div>
        {#each me.handles as h (h)}
            <div class="line sub">
                <code>@{h}</code>
                <button class="ghost" title="give up this handle" onclick={() => props.onRelease(h)}>release</button>
            </div>
        {/each}
        <div class="row">
            <input bind:value={m.handle} placeholder="claim a handle…" maxlength="48" onkeydown={(e) => e.key === 'Enter' && void m.claim()} />
            <button disabled={!m.handle.trim() || !props.connected} onclick={() => void m.claim()}>claim</button>
        </div>
        {#if m.handleErr}<p class="err">{m.handleErr}</p>{/if}

        {#if props.atp || props.atpOffered}
        <h4>Atproto</h4>
        {/if}
        {#if props.atp}
            {@const atp = props.atp}
            <div class="line">
                <code class="did">{atp.did}</code>
                <button class="ghost" title="disconnect this account; on a signed-in device this also deletes the records this app wrote" onclick={() => m.disconnectAtp()}>disconnect</button>
            </div>
            {#if atp.here}
                <p class="muted">Pages you make public and list are also listed from this account, with their text. Private pages stay off atproto unless you share a copy from the Share sheet.</p>
            {:else}
                <p class="muted">This device is not signed in to the account. It can write nothing there: a page you unlist or delete here keeps its atproto record until a signed-in device opens {APP_NAME}. Sign in to publish and take back from this one.</p>
                <div class="row"><button disabled={!props.connected || m.atpBusy} onclick={() => void m.atpConnect(atp.did)}>sign in here</button></div>
            {/if}
        {:else if props.atpOffered}
            <p class="muted">Connect a Bluesky or other atproto account to list your public pages there. Signing in looks up a handle at bsky.social; type a DID to skip that.</p>
            <div class="row">
                <input bind:value={m.atpInput} placeholder="you.bsky.social" maxlength="253" autocapitalize="off" autocomplete="off" spellcheck="false" onkeydown={(e) => e.key === 'Enter' && m.atpInput.trim() && void m.atpConnect(m.atpInput)} />
                <button disabled={!m.atpInput.trim() || !props.connected || m.atpBusy} onclick={() => void m.atpConnect(m.atpInput)}>connect</button>
            </div>
        {/if}
        {#if m.atpErr}<p class="err">{m.atpErr}</p>{/if}

        <h4>Devices</h4>
        {#each me.devices as d (d.id)}
            <div class="line">
                <span>{#if d.bot}<span title="cryptographically stamped bot device">🤖 </span>{/if}{d.name || d.id.slice(0, 8)}{#if d.id === props.device} <span class="muted">(this one)</span>{/if}</span>
                {#if d.id !== props.device}
                    <button class="ghost" title="remove this device — it loses every page key from now on" onclick={() => m.removeDevice(d)}>remove</button>
                {/if}
            </div>
        {/each}
        <div class="row"><button disabled={!props.connected} onclick={() => props.onDock()}>add a device…</button></div>

        <h4>Keycard</h4>
        {#if me.keycard}
            <p class="warn">This device still holds your keycard. Save it (the join wizard showed it) — then tell us, and it's forgotten here.</p>
            <div class="row"><button class="go" onclick={() => props.onKeycardSaved()}>it's saved</button></div>
        {:else}
            <p class="muted">Your keycard is offline, where it belongs.</p>
        {/if}
        <div class="row"><button disabled={!props.connected || !me.keycard} title="needs the keycard on this device" onclick={() => void m.rotate()}>new keycard</button></div>
        {#if m.newCard}
            <p class="warn">Your new keycard — save it now; it's shown once:</p>
            <code class="secret">{m.newCard}</code>
        {/if}

        <!-- r[impl sec.keys.transparency.compare] The browser key and the
             key log string have a home a person reaches. -->
        <h4>Keys</h4>
        <WebKeyCard text={me.handles[0] ? `handle: ${me.handles[0]}` : ''} channels={props.channels ?? null} hub={props.hub ?? null} />
    {/if}

    <!-- r[impl send.sheet] Who has the open page is the send sheet's
         matter. This panel says the line and opens it. -->
    {#if props.pageLine}
        <h4>This page</h4>
        <p class="muted">{props.pageLine}</p>
        <div class="row"><button class="go" onclick={() => props.onPage()}>send this page…</button></div>
    {/if}
</div>

<style>
    .scrim {
        position: fixed;
        inset: 0;
        z-index: 69;
    }
    .people {
        position: fixed;
        left: 50%;
        top: 18px;
        transform: translateX(-50%);
        z-index: 70;
        width: min(440px, calc(100vw - 28px));
        max-height: min(78vh, 720px);
        overflow: auto;
        background: var(--panel, #fffdf8);
        color: var(--text, #1c1b18);
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 12px;
        box-shadow: 0 10px 30px -12px rgba(0, 0, 0, 0.35);
        padding: 12px 16px;
        font: 13px/1.45 system-ui, sans-serif;
    }
    .head {
        display: flex;
        justify-content: space-between;
        align-items: center;
        gap: 8px;
        margin-bottom: 4px;
    }
    .head h4 {
        margin: 0;
    }
    .close {
        padding: 2px 7px;
        min-height: 26px;
        border: 0;
        background: transparent;
    }
    h4 {
        margin: 12px 0 6px;
        font-size: 12px;
        text-transform: uppercase;
        letter-spacing: 0.06em;
        opacity: 0.7;
    }
    h4:first-child {
        margin-top: 0;
    }
    .muted {
        opacity: 0.6;
    }
    .warn {
        color: #8a5a00;
    }
    .err {
        color: #a0342c;
    }
    .line {
        display: flex;
        justify-content: space-between;
        align-items: center;
        gap: 8px;
        padding: 2px 0;
    }
    .line.sub {
        padding-left: 12px;
    }
    .row {
        display: flex;
        gap: 6px;
        flex-wrap: wrap;
        margin-top: 6px;
        align-items: center;
    }
    button {
        font: inherit;
        color: inherit;
        background: var(--panel, #fff);
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 6px;
        padding: 4px 9px;
        cursor: pointer;
        min-height: 30px;
    }
    button.go {
        background: #2b4f9e;
        border-color: #2b4f9e;
        color: #fff;
    }
    button.ghost {
        opacity: 0.75;
    }
    button:disabled {
        opacity: 0.45;
        cursor: default;
    }
    input {
        font: inherit;
        min-width: 0;
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 6px;
        padding: 3px 6px;
        background: transparent;
        color: inherit;
    }
    input {
        flex: 1;
    }
    .did {
        font-size: 11px;
        word-break: break-all;
    }
    .secret {
        display: block;
        font-size: 10.5px;
        word-break: break-all;
        opacity: 0.75;
        margin-top: 4px;
    }
</style>
