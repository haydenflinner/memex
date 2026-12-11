<script lang="ts">
    import { onMount } from 'svelte';
    import { audit } from './app/state/audit.svelte';
    import { net } from './app/state/net.svelte';
    import { fmtBytes } from './blobuse';
    import { AccessAuditPanelModel } from './ui/accessauditpanel.gen.svelte';

    const m = new AccessAuditPanelModel();
    onMount(() => m.mount());
</script>

<div class="auditback" role="presentation" onclick={() => (audit.open = false)}></div>
<section class="auditpanel" role="dialog" aria-label="Access audit" data-testid="access-audit">
    <header>
        <h3>Access audit</h3>
        <button onclick={() => m.copyReport()} disabled={!m.page}>copy report</button>
        <button class="x" title="close" onclick={() => (audit.open = false)}>✕</button>
    </header>
    {#if m.err}<p class="err">{m.err}</p>{/if}
    {#if !net.session}
        <p class="muted">No session yet. The audit needs this device's roster store and host link.</p>
    {:else if !m.page}
        <p class="muted">Reading the roster chain…</p>
    {:else}
        <h4>{m.page.pageName}</h4>
        <div class="grid">
            <span>roster</span><code>{m.page.roster ? `${m.page.roster.slice(0, 16)}…` : 'none'}</code>
            <span>access floor</span><strong>{m.page.access ?? 'unknown'}</strong>
            <span>listed</span><strong>{m.page.listed ? 'yes' : 'no'}</strong>
            <span>your role</span><strong>{m.page.role || 'none'}</strong>
            <span>roster seq</span><strong>{m.page.seq ?? 'not here'}</strong>
            {#if m.page.stage}<span>reader delay</span><strong>{m.page.stage}s</strong>{/if}
        </div>

        <h4>Who can reach it, through which chain</h4>
        {#if !m.page.rows.length}
            <p class="muted">No readers beyond direct local possession are derivable.</p>
        {:else}
            <table>
                <thead><tr><th>who</th><th>role</th><th>chain</th><th>what that means</th></tr></thead>
                <tbody>
                    {#each m.page.rows as r}
                        <tr><td>{r.who}</td><td>{r.role}</td><td>{r.chain}</td><td>{r.detail}</td></tr>
                    {/each}
                </tbody>
            </table>
        {/if}
        {#if m.page.refusals.length}
            <h4>Explicitly refused</h4>
            {#each m.page.refusals as r}<p class="deny">{r.who}: {r.detail}</p>{/each}
        {/if}

        <h4>What is enforced</h4>
        {#each m.page.facts as f}<p class="fact">{f}</p>{/each}

        <h4>Not knowable from here</h4>
        {#each m.page.unknowable as f}<p class="unk">{f}</p>{/each}
    {/if}

    <h4>Host activity this client can measure</h4>
    {#if m.host}
        <div class="grid">
            <span>host link</span><strong>{m.host.connected ? 'connected' : 'not connected'}</strong>
            <span>host</span><code>{m.host.target ? `${m.host.target.slice(0, 16)}…` : 'none'}</code>
            <span>tracked pages</span><strong>{m.host.pages}</strong>
            <span>first serve landed</span><strong>{m.host.served}</strong>
            <span>writeable here</span><strong>{m.host.writeable}</strong>
            <span>sync retries</span><strong>{m.host.retries}</strong>
            <span>outbox pages</span><strong>{m.host.outboxPages}</strong>
            <span>outbox entries</span><strong>{m.host.outboxOps}</strong>
            {#if m.host.hostBlobCount !== null}
                <span>host-held blobs</span><strong>{m.host.hostBlobCount}</strong>
                <span>host blob bytes</span><strong>{fmtBytes(m.host.hostBlobBytes ?? 0)}{m.host.hostBlobCap ? ` / ${fmtBytes(m.host.hostBlobCap)}` : ''}</strong>
            {/if}
            <span>keeper chunks</span><strong>{m.host.keeperChunks}</strong>
            <span>keeper bytes</span><strong>{fmtBytes(m.host.keeperBytes)}</strong>
            <span>peer serves</span><strong>{m.host.peerServes}</strong>
            <span>peer serve bytes</span><strong>{fmtBytes(m.host.peerServeBytes)}</strong>
            <span>peer receives</span><strong>{m.host.peerRx}</strong>
            <span>peer receive bytes</span><strong>{fmtBytes(m.host.peerRxBytes)}</strong>
            <span>peer confirms/rejects</span><strong>{m.host.confirmed}/{m.host.rejected}</strong>
        </div>
        <p class="unk">This is session-local evidence, not the keeper's global dashboard. Per-page hit counts and every subscriber exist only in the keeper operator's `keeper admin stats` / `keeper admin person …` view or the tokened `/__admin/activity` dashboard; a public host does not expose them to ordinary users, and this panel does not pretend otherwise.</p>
    {/if}
</section>

<style>
    .auditback { position: fixed; inset: 0; z-index: 89; background: rgb(0 0 0 / 0.18); }
    .auditpanel {
        position: fixed; z-index: 90; right: 18px; top: 58px; width: min(820px, calc(100vw - 36px)); max-height: calc(100vh - 80px);
        overflow: auto; box-sizing: border-box; padding: 14px 16px; border-radius: 12px;
        background: var(--paper, #f8f5ec); color: var(--ink, #28251e); border: 1px solid rgb(0 0 0 / 0.18);
        box-shadow: 0 12px 38px rgb(0 0 0 / 0.24); font-size: 13px;
    }
    header { display: flex; align-items: center; gap: 8px; }
    h3 { margin: 0 auto 0 0; font-size: 18px; }
    h4 { margin: 16px 0 6px; font-size: 13px; text-transform: uppercase; letter-spacing: 0.04em; opacity: 0.78; }
    button { font: inherit; border: 1px solid rgb(0 0 0 / 0.2); border-radius: 6px; background: transparent; color: inherit; padding: 2px 8px; }
    .x { margin-left: auto; }
    .grid { display: grid; grid-template-columns: minmax(120px, 0.32fr) 1fr minmax(120px, 0.32fr) 1fr; gap: 4px 12px; }
    .grid span { opacity: 0.62; }
    .grid strong, .grid code { overflow-wrap: anywhere; }
    table { border-collapse: collapse; width: 100%; }
    th, td { border-top: 1px solid rgb(0 0 0 / 0.12); padding: 5px 7px; vertical-align: top; text-align: left; }
    th { font-size: 11px; opacity: 0.62; }
    td:first-child { font-weight: 650; white-space: nowrap; }
    .fact, .unk, .deny, .muted, .err { margin: 5px 0; line-height: 1.35; }
    .fact::before { content: '• '; }
    .unk { opacity: 0.78; }
    .unk::before { content: '? '; font-weight: 700; }
    .deny { color: #8b2e2e; }
    .muted { opacity: 0.62; }
    .err { color: #9b1c1c; }
    @media (max-width: 680px) {
        .auditpanel { right: 0; top: 0; width: 100vw; max-height: 100vh; border-radius: 0; }
        .grid { grid-template-columns: 112px 1fr; }
        table { font-size: 12px; }
    }
</style>
