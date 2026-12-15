<script lang="ts">
    // JoinWizard — thin Svelte 5 view over `host/web/memex/ui/joinwizard.svelte.lina`.
    import { APP_NAME } from './brand.ts';
    import QrScan from './QrScan.svelte';
    import { JoinWizardModel, type JoinWizardProps } from './ui/joinwizard.gen.svelte';

    let props: JoinWizardProps = $props();
    const m = new JoinWizardModel(() => props);
    $effect(() => m.qrEffect());
</script>

<div class="wizveil" role="dialog" aria-label="join {APP_NAME}">
    <div class="wizcard">
        {#if !props.required}<button class="wizx" title="close" onclick={() => props.onClose()}>✕</button>{/if}
        {#if m.stepProgress}
            <p class="wizprog" aria-label="Step {m.stepProgress.n} of {m.stepProgress.total}">Step {m.stepProgress.n} of {m.stepProgress.total} · {m.stepProgress.label}</p>
        {/if}

        {#if m.step === 'home'}
            <h2>Join {APP_NAME}</h2>
            <p>Be someone here: your pages follow you to every device, and you can share them with people by name.</p>
            <div class="wizrow">
                <button class="go" disabled={!props.connected} onclick={() => (m.step = 'name')}>I'm new here</button>
                <button disabled={!props.connected} onclick={() => (m.step = 'restore')}>I already use {APP_NAME}</button>
            </div>
            <p class="dim">{props.connected ? 'No email, no password — your devices and a keycard you keep are the account.' : 'Waiting for the host…'}</p>
            <p class="dim"><a href="/privacy/" target="_blank" rel="noopener">What {APP_NAME} keeps about you</a></p>

        {:else if m.step === 'name'}
            <h2>What should we call you?</h2>
            <p>The name your devices show. You can pick a handle (<code>@you</code>) next.</p>
            <p class="dim">The host and the people you share with can read this name. <a href="/privacy/" target="_blank" rel="noopener">Privacy</a></p>
            <input bind:value={m.name} placeholder="your name…" maxlength="40" onkeydown={(e) => e.key === 'Enter' && void m.create()} />
            {#if m.err}<p class="err">{m.err}</p>{/if}
            <div class="wizrow">
                <button onclick={() => (m.step = 'home')}>back</button>
                <button class="go" disabled={m.busy || !m.name.trim()} onclick={() => void m.create()}>{m.busy ? 'making you…' : 'Next'}</button>
            </div>

        {:else if m.step === 'pin'}
            <h2>Lock this phone</h2>
            <p>Choose a PIN in the phone's own sheet. It keeps this phone's Nina secrets closed.</p>
            <p class="dim">Waiting for the PIN sheet…</p>

        {:else if m.step === 'qr'}
            <h2>Save your keycard</h2>
            <p>This keycard is the only way back if you lose every device. Save the link in a password manager, download a backup file, or photograph the QR from another device.</p>
            {#if m.keycardQr}<img class="qr" src={m.keycardQr} alt="your keycard" />{:else if m.qrErr}<p class="err" data-testid="keycard-qr-error">{m.qrErr}</p>{/if}
            <div class="wizacts">
                <button type="button" onclick={() => m.copyKeycard()}>{m.copied ? 'Copied ✓' : 'Copy link'}</button>
                <button type="button" onclick={() => m.downloadKeycard()}>Download backup</button>
            </div>
            <label class="wizcheck">
                <input type="checkbox" bind:checked={m.savedIt} />
                I saved my keycard backup
            </label>
            <div class="wizrow">
                <button class="go" disabled={!m.savedIt} onclick={() => void m.saved()}>saved — next</button>
            </div>
            <p class="dim">Treat it like a password — keep it out of public chats or shared photos.</p>

        {:else if m.step === 'handle'}
            <h2>Pick a handle</h2>
            <p>How people find you: <code>@handle</code>. First come, first served — or skip it for now.</p>
            <input bind:value={m.handle} placeholder="handle…" maxlength="48" onkeydown={(e) => e.key === 'Enter' && void m.claim()} />
            {#if m.err}<p class="err">{m.err}</p>{/if}
            <div class="wizrow">
                <button onclick={() => m.afterHandle()}>{props.goal ? `skip, ${props.goal}` : 'skip'}</button>
                <button class="go" disabled={m.busy || !m.handle.trim()} onclick={() => void m.claim()}>{m.busy ? 'claiming…' : 'Claim it'}</button>
            </div>

        {:else if m.step === 'tour'}
            <h2>You're in{m.handle.trim() ? `, @${m.handle.trim().toLowerCase()}` : ''}</h2>
            <p>Two minutes with the guide, or straight in?</p>
            <div class="wizrow">
                <button class="go" onclick={() => props.onLand('tour')}>Take the tour</button>
                <button onclick={() => (m.step = 'land')}>skip</button>
            </div>

        {:else if m.step === 'restore'}
            <h2>Welcome back</h2>
            <p>Best: scan or paste a device link from a device that is already you. A saved keycard works too.</p>
            <p class="dim">On your other device, open Connect and tap "show code". Scan its QR code here, or copy its link. A device link adds this device and does not copy your keycard.</p>
            <div class="wizscan"><QrScan kinds={['keycard', 'link']} onLink={(url) => void m.restore(url)} /></div>
            <label class="wizfile">Or pick a photo of the code<input type="file" accept="image/*" onchange={(e) => void m.restoreFile(e)} /></label>
            <textarea bind:value={m.recText} placeholder="https://…#t=link.… or keycard.…" rows="2" spellcheck="false"></textarea>
            {#if m.err}<p class="err">{m.err}</p>{/if}
            <div class="wizrow">
                <button onclick={() => (m.step = 'home')}>back</button>
                <button class="go" disabled={m.busy || !m.recText.trim()} onclick={() => void m.restore(m.recText)}>{m.busy ? 'checking…' : "It's me"}</button>
            </div>

        {:else if m.step === 'land'}
            <h2>Where to?</h2>
            <div class="lands">
                {#each props.landChoices as c}
                    <button class="land" onclick={() => props.onLand(c.name)}>
                        <b>{c.label}</b><span>{c.hint}</span>
                    </button>
                {/each}
            </div>
            <button class="dimb" onclick={() => props.onClose()}>just wander</button>
        {/if}
    </div>
</div>

<style>
    .wizveil {
        position: fixed;
        inset: 0;
        background: rgba(20, 22, 28, 0.58);
        backdrop-filter: blur(3px);
        display: flex;
        align-items: center;
        justify-content: center;
        padding: max(12px, env(safe-area-inset-top, 0px)) 12px max(12px, env(safe-area-inset-bottom, 0px));
        box-sizing: border-box;
        z-index: 90;
    }
    .wizcard {
        --wc-bg: var(--paper, #fbf7ef);
        --wc-fg: #26282e;
        --wc-dim: #6f6b60;
        --wc-line: #c8c3b4;
        --wc-btn: #fffdf8;
        --wc-inp: #ffffff;
        --wc-go: #2b4f9e;
        position: relative;
        background: var(--wc-bg);
        color: var(--wc-fg);
        border-radius: 14px;
        box-shadow: 0 12px 48px rgba(0, 0, 0, 0.35);
        padding: 22px 22px 20px;
        width: min(430px, 100%);
        max-height: min(90dvh, 720px);
        overflow-y: auto;
        -webkit-overflow-scrolling: touch;
        box-sizing: border-box;
        font-size: 15px;
        line-height: 1.45;
    }
    :global(:root[data-theme='dark']) .wizcard {
        --wc-bg: #202228;
        --wc-fg: #e8e6e1;
        --wc-dim: #a4a29b;
        --wc-line: #3e4049;
        --wc-btn: #2a2c34;
        --wc-inp: #17181d;
        --wc-go: #4b74d6;
    }
    @media (prefers-color-scheme: dark) {
        .wizcard {
            --wc-bg: #202228;
            --wc-fg: #e8e6e1;
            --wc-dim: #a4a29b;
            --wc-line: #3e4049;
            --wc-btn: #2a2c34;
            --wc-inp: #17181d;
            --wc-go: #4b74d6;
        }
    }
    .wizprog {
        margin: 0 0 8px !important;
        font-size: 12.5px;
        font-weight: 600;
        letter-spacing: 0.02em;
        color: var(--wc-dim);
    }
    .wizcard h2 {
        margin: 0 0 8px;
        font-size: 22px;
    }
    .wizcard p {
        margin: 8px 0;
    }
    .wizx {
        position: absolute;
        top: 8px;
        right: 8px;
        min-width: 44px;
        min-height: 44px;
        border: none;
        background: none;
        font-size: 16px;
        cursor: pointer;
        color: var(--wc-dim);
    }
    .wizrow,
    .wizacts {
        display: flex;
        flex-wrap: wrap;
        gap: 10px;
        margin-top: 14px;
        justify-content: flex-end;
    }
    .wizacts {
        justify-content: stretch;
        margin-top: 10px;
    }
    .wizacts button {
        flex: 1 1 130px;
    }
    .wizcard button {
        font: inherit;
        min-height: 44px;
        padding: 9px 14px;
        border-radius: 8px;
        border: 1px solid var(--wc-line);
        background: var(--wc-btn);
        color: var(--wc-fg);
        cursor: pointer;
        touch-action: manipulation;
    }
    .wizcard button.go {
        background: var(--wc-go);
        border-color: var(--wc-go);
        color: #fff;
        font-weight: 600;
    }
    .wizcard button:disabled {
        opacity: 0.5;
        cursor: default;
    }
    .wizcard input:not([type]),
    .wizcard textarea {
        font: inherit;
        font-size: 16px;
        width: 100%;
        box-sizing: border-box;
        min-height: 44px;
        padding: 10px 12px;
        border: 1px solid var(--wc-line);
        border-radius: 8px;
        background: var(--wc-inp);
        color: var(--wc-fg);
        margin-top: 8px;
    }
    .wizcard input[type='file'] {
        font-size: 14px;
        margin-top: 4px;
        display: block;
    }
    .wizscan {
        margin-top: 10px;
    }
    .wizscan :global(.qrscan-btn) {
        width: 100%;
        font-weight: 600;
    }
    .wizfile {
        display: inline-block;
        margin-top: 8px;
        font-size: 13px;
        color: var(--wc-dim);
        text-decoration: underline;
        text-underline-offset: 3px;
        cursor: pointer;
    }
    .wizfile:hover,
    .wizfile:focus-within {
        color: inherit;
    }
    .wizfile input {
        position: absolute;
        width: 1px;
        height: 1px;
        opacity: 0;
        overflow: hidden;
    }
    .qr {
        display: block;
        width: min(200px, 60vw);
        margin: 12px auto 6px;
        padding: 8px;
        border-radius: 8px;
        background: #fff;
        image-rendering: pixelated;
    }
    .wizcheck {
        display: flex;
        gap: 10px;
        align-items: center;
        min-height: 44px;
        margin: 10px 0 0;
        cursor: pointer;
    }
    .wizcheck input {
        width: 20px;
        height: 20px;
        flex: none;
    }
    .err {
        color: #c94a3f;
    }
    .dim {
        color: var(--wc-dim);
        font-size: 13px;
    }
    .dim a {
        color: inherit;
        text-decoration: underline;
    }
    .lands {
        display: grid;
        gap: 8px;
        margin-top: 10px;
    }
    .land {
        display: flex;
        flex-direction: column;
        align-items: flex-start;
        text-align: left;
        padding: 10px 12px;
    }
    .land span {
        font-size: 13px;
        color: var(--wc-dim);
    }
    .dimb {
        border: none !important;
        background: none !important;
        color: var(--wc-dim) !important;
        margin-top: 10px;
    }
</style>
