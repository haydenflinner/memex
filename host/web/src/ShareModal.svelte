<script lang="ts">
    // ShareModal — Share link and live Beam QR modal over `sharemodal.svelte.lina`.
    import { acl } from "./app/state/acl.svelte";
    import { desk } from './app/state/desk.svelte';
    import { deskmode } from './app/state/deskmode.gen.svelte';
    import { dialogFocus } from './app/dialogfocus';
    import { ShareModalModel } from './ui/sharemodal.gen.svelte';

    const m = new ShareModalModel();

    $effect(() => {
        if (deskmode.shareOpen) {
            void m.refresh();
        }
    });
</script>

{#if deskmode.shareOpen}
    <div class="sm-scrim" role="presentation" onclick={() => deskmode.closeShare()}></div>
    <div
        class="sm-modal"
        role="dialog"
        aria-modal="true"
        aria-label="Share page"
        tabindex="-1"
        data-testid="share-modal"
        use:dialogFocus
        onkeydown={(e) => m.onKey(e)}
    >
        <header class="sm-head">
            <div>
                <h2>Share "{desk.pageLabelCur}"</h2>
                <p class="sm-sub">{m.shareUrl ? "Scan the code or copy the link." : "Only this device holds this page."}</p>
            </div>
            <button class="sm-close" aria-label="Close share dialog" onclick={() => deskmode.closeShare()}>
                <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 4 L12 12 M12 4 L4 12" /></svg>
            </button>
        </header>

        {#if m.shareUrl}
        <div class="sm-qr-box">
            {#if m.qrUrl}
                <img class="sm-qr" src={m.qrUrl} alt="QR code for this page" />
            {:else if m.qrErr}
                <div class="sm-qr-placeholder sm-err" data-testid="share-qr-error">{m.qrErr}</div>
            {:else}
                <div class="sm-qr-placeholder">Generating QR code…</div>
            {/if}
        </div>

        {/if}
        {#if m.localOnly && !acl.me}
            <p>Join to send pages to people. Until then this page stays on this device.</p>
            <button class="sm-copy onaccent" data-testid="share-join" onclick={() => { deskmode.closeShare(); acl.wizGoal = 'share'; acl.wizOpen = true; }}>Join to share</button>
        {:else}
        <div class="sm-link-row">
            <input
                class="sm-link"
                type="text"
                readonly
                aria-label="Page URL"
                placeholder={m.localOnly ? 'No link yet' : ''}
                value={m.shareUrl}
                onfocus={(e) => (e.currentTarget as HTMLInputElement).select()}
            />
            <button class="sm-copy onaccent" data-testid="share-copy" disabled={m.busy} onclick={() => void m.copyCurrent()}>
                {m.copied ? 'Copied' : m.localOnly ? 'Make a link' : 'Copy link'}
            </button>
        </div>

        {/if}
        {#if m.linkErr}
            <p class="sm-note sm-err" role="alert" data-testid="share-link-error">{m.linkErr}</p>
        {/if}
        {#if m.pinNote}
            <p class="sm-note" data-testid="share-note">{m.pinNote}</p>
        {:else if m.shareUrl}
            <!-- r[impl app.share.says-what] -->
            <p class="sm-note" data-testid="share-can">People who open this link can view the page and draw their own notes on it. They cannot change it.</p>
        {/if}

        <div class="sm-actions">
            {#if !m.guest && acl.me && !m.localOnly}
                <!-- r[impl app.share.says-what] The way to an edit link is in Share, not only behind the privacy chip. -->
                <button class="sm-row" data-testid="share-who" onclick={() => m.openSend()}>
                    <span>Let a friend edit, or choose who can see it</span>
                    <span class="sm-meta">People</span>
                </button>
            {/if}
            {#if m.guest}
                <button class="sm-row" data-testid="share-copy-for-me" onclick={() => void m.copyForMe()}>
                    <span>Make a copy that is yours</span>
                    <span class="sm-meta">Copy</span>
                </button>
            {/if}
            <details><summary>More options</summary>
                <button class="sm-row" disabled={m.busy} onclick={() => void m.toggleVersionPin()}>
                    <span>{m.pinMode ? 'Switch back to live link' : 'Pin link to this exact version'}</span>
                    <span class="sm-meta">{m.pinMode ? 'Pinned' : 'Snapshot'}</span>
                </button>
                <button class="sm-row" data-testid="share-venti-snap" disabled={m.busy} onclick={() => void m.snapVentiPin()}>
                    <span title="An unchangeable page@hash copy (venti pin)">Save a snapshot and copy its link</span>
                    <span class="sm-meta">History</span>
                </button>
                {#if !m.guest}
                    <button class="sm-row" data-testid="share-assign" disabled={m.busy} onclick={() => void m.assignHomework()}>
                        <span>Create student homework copy link</span>
                        <span class="sm-meta">Assign</span>
                    </button>
                {/if}
                <button class="sm-row" onclick={() => void m.pinToProfile()}>
                    <span>Add link card to my profile</span>
                    <span class="sm-meta">Profile</span>
                </button>
                <button class="sm-row" onclick={() => m.openBeamConnect()}>
                    <span>Beam, pair, or start live voice call</span>
                    <span class="sm-meta">Connect</span>
                </button>
            </details>
        </div>
    </div>
{/if}

<style>
    summary { cursor: pointer; padding: 10px; }
    details .sm-row { width: 100%; }
    .sm-scrim {
        position: fixed;
        inset: 0;
        z-index: 60;
        background: rgba(15, 18, 26, 0.36);
        backdrop-filter: blur(3px);
    }

    .sm-modal {
        position: fixed;
        top: 50%;
        left: 50%;
        transform: translate(-50%, -50%);
        z-index: 62;
        /* border-box: the padding and border fit inside the min(), so the
           sheet keeps a 12px gutter on a 390px phone instead of 408px wide */
        box-sizing: border-box;
        width: min(440px, calc(100vw - 24px));
        max-height: calc(100dvh - 24px);
        overflow-y: auto;
        padding: 18px 20px 20px;
        border-radius: 16px;
        border: 1px solid var(--border2);
        background: var(--panel2, #ffffff);
        color: var(--text);
        box-shadow: 0 24px 64px rgba(15, 23, 42, 0.24);
        display: flex;
        flex-direction: column;
        gap: 14px;
        font-family: -apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Inter', system-ui, sans-serif;
    }

    .sm-head {
        display: flex;
        align-items: flex-start;
        justify-content: space-between;
        gap: 12px;
    }

    .sm-head h2 {
        margin: 0;
        font-size: 16px;
        font-weight: 600;
        letter-spacing: -0.015em;
    }

    .sm-sub {
        margin: 3px 0 0;
        font-size: 12.5px;
        color: var(--dim);
    }

    .sm-close {
        width: 30px;
        height: 30px;
        border: 0;
        border-radius: 8px;
        background: transparent;
        color: var(--dim);
        display: inline-flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
    }

    .sm-close:hover {
        background: var(--panel);
        color: var(--text);
    }

    .sm-close svg {
        width: 15px;
        height: 15px;
        fill: none;
        stroke: currentColor;
        stroke-width: 2;
        stroke-linecap: round;
    }

    .sm-qr-box {
        display: flex;
        justify-content: center;
        padding: 16px;
        border-radius: 12px;
        background: var(--panel);
        border: 1px solid var(--border2);
    }

    .sm-qr {
        width: 180px;
        height: 180px;
        border-radius: 8px;
        background: #ffffff;
        padding: 8px;
        box-sizing: border-box;
        display: block;
    }

    .sm-note.sm-err,
    .sm-qr-placeholder.sm-err {
        color: var(--danger, #a0342c);
    }

    .sm-qr-placeholder {
        width: 180px;
        height: 180px;
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--dim);
        font-size: 13px;
        text-align: center;
        padding: 8px;
        box-sizing: border-box;
    }

    .sm-link-row {
        display: flex;
        gap: 8px;
    }

    .sm-link {
        flex: 1 1 auto;
        min-width: 0;
        height: 36px;
        padding: 0 10px;
        border: 1px solid var(--border2);
        border-radius: 8px;
        background: var(--panel);
        color: var(--text);
        font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
        font-size: 12px;
    }

    .sm-copy {
        height: 36px;
        padding: 0 14px;
        border: 0;
        border-radius: 8px;
        background: var(--accent-fill, var(--accent));
        color: var(--on-accent, #ffffff);
        font-family: inherit;
        font-size: 13px;
        font-weight: 600;
        cursor: pointer;
        white-space: nowrap;
        transition: background-color 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .sm-copy:hover {
        background: var(--accent-hi);
    }

    .sm-note {
        margin: -4px 0 0;
        font-size: 12px;
        color: var(--dim);
    }

    .sm-actions {
        display: flex;
        flex-direction: column;
        gap: 6px;
    }

    .sm-row {
        width: 100%;
        height: 38px;
        padding: 0 12px;
        border: 1px solid var(--border2);
        border-radius: 9px;
        background: var(--panel);
        color: var(--text);
        font-family: inherit;
        font-size: 13px;
        font-weight: 500;
        display: flex;
        align-items: center;
        justify-content: space-between;
        cursor: pointer;
        transition: background-color 140ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .sm-row:hover {
        background: var(--input);
    }

    .sm-meta {
        font-size: 12px;
        color: var(--accent);
        font-weight: 600;
    }

    @media (prefers-reduced-motion: reduce) {
        .sm-copy,
        .sm-row {
            transition: none;
        }
    }
</style>
