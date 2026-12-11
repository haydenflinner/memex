<script lang="ts">
    // r[impl outbox.visible.list] r[impl outbox.visible.why]
    import { onMount } from 'svelte';
    import { DevicePanelModel } from './ui/devicepanel.gen.svelte';

    const m = new DevicePanelModel();
    onMount(() => m.mount());
</script>

<div class="devback" role="presentation" onclick={() => m.close()}></div>
<section class="device" role="dialog" aria-label="On this device" data-testid="device-panel">
    <header>
        <h3>On this device</h3>
        <button class="x" title="close" onclick={() => m.close()}>✕</button>
    </header>
    {#if m.err}<p class="err">{m.err}</p>{/if}
    {#if m.hasGuardianControls()}
        <h4>Parental controls</h4>
        <p class="muted">Keep this installation on a drawing sheet. It won't connect to Nina or share the drawing. Use a guardian grant or the Nina PIN to change profiles.</p>
        <button onclick={() => m.configureGuardian()}>Set guardian signing key</button>
        <button onclick={() => m.enablePrivateDrawing()}>Enable private drawing</button>
    {/if}
    {#if m.guardianKeyId()}
        <details>
            <summary>Sign a parental-control grant</summary>
            <p class="muted">Pin this device's key on the child device, then sign a request from its Guardian screen. A grant expires in 10 minutes.</p>
            <label>Guardian key ID <input readonly value={m.guardianKeyId()} /></label>
            <label>Child device request <input bind:value={m.guardianRequest} oninput={() => m.clearGuardian()} /></label>
            <button disabled={!m.canSignGuardian()} onclick={() => m.signGuardianGrant()}>Sign grant</button>
            {#if m.guardianError}<p class="err">{m.guardianError}</p>{/if}
            {#if m.guardianGrant}<label>Signed grant <textarea readonly value={m.guardianGrant}></textarea></label>{/if}
        </details>
    {/if}

    <h4>Waiting to send</h4>
    {#if !m.outbox}
        <p class="muted">No sync session: everything you make stays on this device.</p>
    {:else if !m.outbox.count}
        <p class="muted" data-testid="outbox-empty">Nothing waits. The host has everything this device made.</p>
    {:else}
        <p class="muted">
            {m.outbox.linkUp ? 'These go to the host on their own. You can close the page.' : 'Offline. These stay on this device and go out when the network returns. You can close the page.'}
        </p>
        <ul class="rows" data-testid="outbox-list">
            {#each m.outbox.pages as p (p.local)}
                <li data-testid="outbox-row" data-state={p.state}>
                    <b>{m.nameOf(p.local)}</b>
                    <span class="st st-{p.state}">{m.stateWord(p.state)}</span>
                    {#if p.blobs}<span class="muted">{p.blobs} file{p.blobs === 1 ? '' : 's'}{p.bytes !== null ? `, ${m.fmt(p.bytes)}` : ''}</span>{/if}
                    {#if p.why}<span class="why">{p.why}{p.retries ? ` · tried ${p.retries}×` : ''}</span>{/if}
                </li>
            {/each}
            {#if m.outbox.posts}<li data-testid="outbox-row" data-state="posts"><b>messages</b><span class="muted">{m.outbox.posts} not confirmed yet</span></li>{/if}
        </ul>
    {/if}

    <h4>Space budget</h4>
    {#if m.report}
        <div class="meter" data-testid="space-meter" title="cached copies against the space envelope">
            <div class="fill" style:width="{Math.min(100, (100 * m.report.plan.cachedBytes) / Math.max(1, m.report.envelope.amount))}%"></div>
        </div>
        <p class="line" data-testid="space-line">
            Cached copies {m.fmt(m.report.plan.cachedBytes)} of {m.fmt(m.report.envelope.amount)}{m.report.envelope.auto ? ' (default)' : ''}.
            Kept {m.fmt(m.report.plan.keptBytes)}, outside the envelope.
        </p>
        <p class="muted small">
            Inside the envelope the app decides for you: it keeps copies of pages you visited and drops the oldest when it must, without asking.
            Your own pages and pages you keep are never dropped.
        </p>
        <label class="line">
            Space envelope (MiB)
            <input type="number" min="0" step="64" bind:value={m.spaceText} data-testid="space-input" />
            <button disabled={!!m.busy} onclick={() => m.applySpace()} data-testid="space-set">{m.busy === 'space' ? 'setting…' : 'set'}</button>
        </label>
        {#if m.report.held}<p class="why">{m.report.held}</p>{/if}
        <p class="muted small">
            {m.report.persisted === true
                ? 'The browser keeps this storage for good.'
                : m.report.persisted === false
                  ? 'The browser may clear this storage when the device runs low.'
                  : ''}
            {m.report.usage !== null && m.report.quota !== null ? ` This site uses ${m.fmt(m.report.usage)} of ${m.fmt(m.report.quota)} the browser allows.` : ''}
        </p>

        <h4>Cached copies</h4>
        {#if m.report.plan.pages.length || m.report.kept.length}
            <ul class="rows" data-testid="cached-list">
                {#each m.report.plan.pages as p (p.page)}
                    <li data-testid="cached-row">
                        <b>{m.nameOf(p.page)}</b>
                        <span class="muted">{p.blobs ? `${p.blobs} file${p.blobs === 1 ? '' : 's'}, ${m.fmt(p.bytes)}` : 'no files on this device'}</span>
                        <button class="ghost" disabled={!!m.busy} onclick={() => m.keepPage(p.page)} data-testid="keep-btn">keep</button>
                        {#if p.bytes}<button class="ghost" disabled={!!m.busy} onclick={() => m.dropPage(p.page)}>drop</button>{/if}
                    </li>
                {/each}
                {#each m.report.kept as k (k)}
                    <li data-testid="kept-row">
                        <b>{m.nameOf(k)}</b>
                        <span class="st st-kept">kept</span>
                        <button class="ghost" disabled={!!m.busy} onclick={() => m.unkeepPage(k)}>stop keeping</button>
                    </li>
                {/each}
            </ul>
            {#if m.report.plan.cachedBlobs}
                <button class="ghost" disabled={!!m.busy} onclick={() => m.dropAll()} data-testid="drop-all">drop every cached copy ({m.fmt(m.report.plan.cachedBytes)})</button>
            {/if}
        {:else}
            <p class="muted">No cached copies. Pages you visit keep their files here, inside the envelope.</p>
        {/if}

        <h4>Ledger</h4>
        {#if m.ledger.length}
            <ul class="ledger" data-testid="ledger">
                {#each m.ledger as e, i (i)}
                    <li><time>{m.formatAt(e.at)}</time> {m.entryText(e)}</li>
                {/each}
            </ul>
        {:else}
            <p class="muted">Nothing yet. Each eviction, keep and envelope change is written here.</p>
        {/if}
    {:else}
        <p class="muted">Reading this device's stores…</p>
    {/if}
</section>

<style>
    .devback {
        position: fixed;
        inset: 0;
        z-index: 9400;
        background: rgba(0, 0, 0, 0.25);
    }
    .device {
        position: fixed;
        z-index: 9401;
        left: 50%;
        top: 50%;
        transform: translate(-50%, -50%);
        width: min(520px, calc(100vw - 32px));
        max-height: calc(100dvh - 48px);
        overflow-y: auto;
        box-sizing: border-box;
        padding: 14px 18px 18px;
        border-radius: 12px;
        border: 1px solid var(--border);
        background: var(--panel2);
        color: var(--text);
        font: 14px/1.4 Inter, system-ui, sans-serif;
        box-shadow: 0 10px 40px rgba(0, 0, 0, 0.25);
    }
    header {
        display: flex;
        justify-content: space-between;
        align-items: center;
    }
    h3 {
        margin: 0;
        font-size: 17px;
    }
    h4 {
        margin: 16px 0 6px;
        font-size: 13px;
        text-transform: uppercase;
        letter-spacing: 0.05em;
        color: var(--dim);
    }
    .x,
    button {
        min-height: 32px;
        min-width: 32px;
        border-radius: 6px;
        border: 1px solid var(--border);
        background: var(--input);
        color: var(--text);
        font: inherit;
        font-size: 13px;
        cursor: pointer;
    }
    button.ghost {
        background: transparent;
    }
    .rows,
    .ledger {
        list-style: none;
        margin: 0;
        padding: 0;
    }
    .rows li {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: 6px 10px;
        padding: 6px 0;
        border-bottom: 1px solid var(--border3);
    }
    .rows li b {
        flex: 1 1 140px;
        overflow-wrap: anywhere;
    }
    .ledger li {
        font-size: 12.5px;
        padding: 3px 0;
    }
    .ledger time {
        color: var(--dim);
        margin-right: 6px;
    }
    .st {
        font-size: 12px;
        padding: 1px 8px;
        border-radius: 999px;
        background: var(--input);
    }
    .st-retrying {
        color: var(--fail-text);
    }
    .st-kept {
        color: var(--ok);
    }
    .why,
    .err {
        color: var(--fail-text);
        font-size: 12.5px;
        flex-basis: 100%;
    }
    .muted {
        color: var(--dim);
    }
    .small {
        font-size: 12.5px;
    }
    .line {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: 8px;
        margin: 6px 0;
    }
    input[type='number'] {
        width: 96px;
        min-height: 32px;
        border-radius: 6px;
        border: 1px solid var(--border);
        background: var(--input);
        color: var(--text);
        padding: 0 8px;
        font: inherit;
    }
    .meter {
        height: 10px;
        border-radius: 5px;
        background: var(--input);
        overflow: hidden;
        border: 1px solid var(--border3);
    }
    .meter .fill {
        height: 100%;
        background: var(--accent);
    }
</style>
