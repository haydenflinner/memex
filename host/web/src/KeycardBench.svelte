<script lang="ts">
    // KeycardBench — thin Svelte 5 view over `host/web/memex/ui/keycardbench.svelte.lina`.
    // The Keycard Minting Bench: the one place to connect an agent, mint a
    // scoped key, shrink a key you hold, and revoke keys.
    import { KeycardBenchModel, benchTables, benchTtls, benchCaps, benchTtlLabel } from './ui/keycardbench.gen.svelte';

    const m = new KeycardBenchModel();
    const presets = [
        { id: 'full', label: 'Trusted agent — full access' },
        { id: 'sandbox', label: 'Agent sandbox' },
        { id: 'friends', label: 'Friends shelf' },
        { id: 'clipper', label: 'Web Clipper (clips/*, Append-only)' },
        { id: 'dropbox', label: 'Homework / voicemail dropbox' },
        { id: 'sqlite', label: 'Mounted SQLite' },
    ];
    const scopes = [
        { id: 'all', label: 'Everything' },
        { id: 'shelf', label: 'Shelves' },
        { id: 'page', label: 'This page' },
        { id: 'sqlite', label: 'Mounted SQLite DB' },
    ];
    const powers = [
        { id: 'read', label: 'Read' },
        { id: 'append', label: 'Append' },
        { id: 'edit', label: 'Edit' },
    ];
</script>

<svelte:window onkeydown={(e) => m.onKey(e)} />

<div class="kcback" role="presentation" onclick={() => m.close()}></div>
<div class="bench" role="dialog" aria-modal="true" aria-label="Connect an agent" data-testid="keycard-bench">
    <header>
        <span class="mark" aria-hidden="true">⚿</span>
        <div class="titles">
            <h2>Connect an agent</h2>
            <p>Mint a keycard: a signed key that says exactly what an agent may touch, for how long, and with which effects.</p>
        </div>
        <button class="x" aria-label="Close" data-testid="keycard-close" onclick={() => m.close()}>✕</button>
    </header>

    <div class="topbar">
        <div class="tabs" role="tablist">
            <button role="tab" class="tab" class:active={m.view === 'mint'} aria-selected={m.view === 'mint'} data-testid="kc-tab-mint" onclick={() => m.setView('mint')}>Mint</button>
            <button role="tab" class="tab" class:active={m.view === 'shrink'} aria-selected={m.view === 'shrink'} data-testid="kc-tab-shrink" onclick={() => m.setView('shrink')}>Shrink a key</button>
            <button role="tab" class="tab" class:active={m.view === 'active'} aria-selected={m.view === 'active'} data-testid="kc-tab-active" onclick={() => m.setView('active')}>Active keys <span class="count">{m.liveCount()}</span></button>
        </div>
        {#if m.view === 'mint'}
            <div class="presets">
                <span class="preset-lbl">Start from</span>
                {#each presets as p (p.id)}
                    <button class="chip" data-testid={'kc-preset-' + p.id} onclick={() => m.usePreset(p.id)}>{p.label}</button>
                {/each}
            </div>
        {/if}
    </div>

    {#if m.view === 'active'}
        <section class="panel" data-testid="kc-active">
            {#if m.rows.length === 0}
                <p class="muted">No keys yet. Mint one in the Mint tab.</p>
            {:else}
                <ul class="keys">
                    {#each m.rows as r (r.g.id)}
                        {@const st = m.statusOf(r)}
                        <li class:dead={st !== 'live'} data-testid="kc-row">
                            <div class="krow">
                                <strong>{r.g.label}</strong>
                                <code>{r.g.id}</code>
                                {#if r.g.parent}<span class="tag">child of {r.g.parent}</span>{/if}
                                <span class="status" class:live={st === 'live'}>{st}</span>
                            </div>
                            <div class="katoms">{m.atomsOf(r)}</div>
                            {#if st === 'live'}
                                <button class="revoke" data-testid={'kc-revoke-' + r.g.id} onclick={() => m.revoke(r.g.id)}>Revoke</button>
                            {/if}
                        </li>
                    {/each}
                </ul>
            {/if}
            <div class="bulk">
                <label>Revoke every key whose label or scope matches
                    <input placeholder="cs101/* or Homework*" bind:value={m.revokeGlob} data-testid="kc-revoke-glob" />
                </label>
                <button class="revoke" disabled={!m.revokeGlob.trim()} onclick={() => m.revokeMatching()}>Revoke matching</button>
            </div>
            {#if m.revokeNote}<p class="note" data-testid="kc-revoke-note">{m.revokeNote}</p>{/if}
            <p class="muted small">Revoking a key also revokes every key shrunk from it.</p>
            <!-- r[impl keycard.sync.sealed] r[impl keycard.sync.pair] -->
            <div class="sync" data-testid="kc-sync">
                <div class="sec-head"><span class="sec-title">Your devices</span></div>
                <p class="muted small">Your keys and revocations sync, sealed, to your other devices. A key you mint on your phone works on your computer.</p>
                {#if m.paired}
                    <p class="small">This computer's agent bridge is paired.</p>
                    <div class="row">
                        <button data-testid="kc-pair-again" onclick={() => void m.pairAgain()}>Send keys again</button>
                        <button onclick={() => m.unpair()}>Forget pairing</button>
                    </div>
                {:else}
                    <label>Pair this computer's agent bridge: type the code it prints when it starts
                        <input placeholder="XXXXX-XXXXX" bind:value={m.pairInput} autocapitalize="characters" autocomplete="off" spellcheck="false" data-testid="kc-pair-code" />
                    </label>
                    <button disabled={!m.pairInput.trim()} data-testid="kc-pair" onclick={() => void m.pair()}>Pair</button>
                {/if}
                {#if m.pairNote}<p class="note" role="status" data-testid="kc-pair-note">{m.pairNote}</p>{/if}
            </div>
        </section>
    {:else}
        <div class="layout">
            <section class="panel">
                {#if m.view === 'shrink'}
                    <div class="sec">
                        <div class="sec-head"><span class="sec-title">Key to shrink</span><span class="sec-hint">you can only tighten it</span></div>
                        <textarea rows="2" placeholder="paste a vcap_1… key" bind:value={m.parentToken} oninput={() => m.loadParent()} data-testid="kc-parent-token"></textarea>
                        {#if m.parentErr}<p class="err">{m.parentErr}</p>{/if}
                        {#if m.parent}<p class="parent" data-testid="kc-parent-bounds">🔒 Parent bounds: {m.parentSummary()}</p>{/if}
                    </div>
                {/if}

                <div class="sec">
                    <div class="sec-head"><span class="sec-title">Label</span></div>
                    <input bind:value={m.label} data-testid="kc-label" />
                </div>

                <div class="sec">
                    <div class="sec-head"><span class="sec-title">Scope</span><span class="sec-hint">what the key reaches</span></div>
                    <div class="seg">
                        {#each scopes as s (s.id)}
                            {@const locked = m.scopeLocked(s.id)}
                            <button class="pill" class:on={m.scopeKind === s.id} class:locked disabled={locked} aria-pressed={m.scopeKind === s.id} data-testid={'kc-scope-' + s.id} onclick={() => m.setScope(s.id)}>{#if locked}🔒 {/if}{s.label}</button>
                        {/each}
                    </div>
                    {#if m.scopeKind === 'shelf'}
                        <input class="sub" placeholder="friends, cs101/*" bind:value={m.shelves} data-testid="kc-shelves" />
                        <p class="hint">One shelf, several separated by commas, or a prefix such as <code>cs101/*</code>.</p>
                    {:else if m.scopeKind === 'page'}
                        <input class="sub" placeholder="shelf/page" bind:value={m.page} data-testid="kc-page" />
                    {:else if m.scopeKind === 'sqlite'}
                        <input class="sub" placeholder="analytics.db" bind:value={m.db} data-testid="kc-db" />
                        <div class="tables">
                            {#each benchTables() as t (t)}
                                <label class="check"><input type="checkbox" checked={m.tables.includes(t)} onchange={() => m.toggleTable(t)} /> {t}</label>
                            {/each}
                        </div>
                        <p class="hint">Enforced by the SQLite authorizer: other tables, joins into them and writes are refused.</p>
                    {:else}
                        <p class="hint">Every shelf and page you own. Use this only for an agent you trust like yourself.</p>
                    {/if}
                </div>

                <div class="sec">
                    <div class="sec-head"><span class="sec-title">Powers</span></div>
                    <div class="seg">
                        {#each powers as p (p.id)}
                            {@const locked = m.powerLocked(p.id) || (m.scopeKind === 'sqlite' && p.id !== 'read')}
                            {@const on = p.id === 'read' ? m.read : p.id === 'append' ? m.append : m.edit}
                            <button class="pill" class:on class:locked disabled={locked} aria-pressed={on} data-testid={'kc-power-' + p.id} onclick={() => m.togglePower(p.id)}>{#if locked}🔒 {/if}{p.label}</button>
                        {/each}
                    </div>
                    <label class="check share" class:locked={m.delegateLocked()}>
                        <input type="checkbox" bind:checked={m.delegate} disabled={m.delegateLocked()} data-testid="kc-delegate" />
                        <span>Allow re-sharing <span class="hint">(the holder may mint narrower keys)</span></span>
                    </label>
                </div>

                <div class="sec">
                    <div class="sec-head"><span class="sec-title">Expires</span></div>
                    <div class="seg">
                        {#each benchTtls() as t (t)}
                            {@const locked = m.ttlLocked(t)}
                            <button class="pill" class:on={m.ttl === t} class:locked disabled={locked} aria-pressed={m.ttl === t} data-testid={'kc-ttl-' + t} onclick={() => m.setTtl(t)}>{#if locked}🔒 {/if}{benchTtlLabel(t)}</button>
                        {/each}
                    </div>
                </div>

                <div class="sec">
                    <div class="sec-head"><span class="sec-title">Effects</span><span class="sec-hint">pure by default</span></div>
                    <label class="check" class:locked={m.fxLocked('net')}>
                        <input type="checkbox" bind:checked={m.fxNet} disabled={m.fxLocked('net')} data-testid="kc-fx-net" /> <span>+Net <span class="hint">fetch from the network</span></span>
                    </label>
                    <label class="check" class:locked={m.fxLocked('inference')}>
                        <input type="checkbox" bind:checked={m.fxInf} disabled={m.fxLocked('inference')} data-testid="kc-fx-inference" /> <span>+Inference <span class="hint">call a model, up to a cap</span></span>
                    </label>
                    <label class="check" class:locked={m.fxLocked('pay')}>
                        <input type="checkbox" bind:checked={m.fxPay} disabled={m.fxLocked('pay')} data-testid="kc-fx-pay" />
                        <span>+Pay <span class="hint">authorize exact token transfers</span></span>
                    </label>
                    {#if m.fxPay}
                        <label>Per request / total / networks / assets
                            <input bind:value={m.payTerms} data-testid="kc-pay-terms" placeholder="5/20/eip155:8453/0x…" />
                        </label>
                        <p class="hint">Use token base units and lowercase addresses. Separate entries with |.</p>
                    {/if}
                    {#if m.fxInf}
                        <div class="seg cap">
                            {#each benchCaps() as c (c)}
                                {@const locked = m.capLocked(c)}
                                <button class="pill" class:on={m.cap === c} class:locked disabled={locked} data-testid={'kc-cap-' + c} onclick={() => m.setCap(c)}>{#if locked}🔒 {/if}${c}</button>
                            {/each}
                            <button class="pill" class:on={m.cap === 'custom'} onclick={() => m.setCap('custom')}>Custom</button>
                            {#if m.cap === 'custom'}<input class="money" bind:value={m.customCap} aria-label="custom cap in dollars" />{/if}
                        </div>
                    {/if}
                </div>

                <details class="sec guard" bind:open={m.guardOpen}>
                    <summary class="sec-title">Custom Lina guard <span class="sec-hint">optional, needs {'{}'}</span></summary>
                    <textarea rows="4" spellcheck="false" bind:value={m.guard} data-testid="kc-guard"></textarea>
                    {#if m.guardIssues.length}
                        {#each m.guardIssues as g (g)}<p class="err">{g}</p>{/each}
                    {:else}
                        <p class="ok">✓ The guard is pure: it calls no effects.</p>
                    {/if}
                    <p class="hint">Each request must also pass <code>guard(req)</code>. <code>tools/memex key mint --guard</code> type-checks it under <code>needs {'{}'}</code>.</p>
                </details>
            </section>

            <aside class="panel receipt" data-testid="kc-receipt">
                <div class="sec-head"><span class="sec-title">Keycard</span>{#if m.view === 'shrink'}<span class="tag">chained child</span>{/if}</div>
                {#if m.askErr}
                    <p class="err" data-testid="kc-ask-err">{m.askErr}</p>
                {:else}
                    <p class="plain" data-testid="kc-receipt-text">{m.receipt}</p>
                    <div class="atoms">
                        {#each m.atoms as a (a)}<span class="atom">{a}</span>{/each}
                    </div>
                {/if}
                {#each m.widenings as w (w)}<p class="err" data-testid="kc-widening">Wider than the parent: {w}</p>{/each}
                <button class="cta" disabled={m.busy || !!m.askErr || m.widenings.length > 0 || (m.view === 'shrink' && !m.parent)} data-testid="kc-mint" onclick={() => void m.mint()}>
                    {m.view === 'shrink' ? 'Mint narrower key & copy' : 'Mint & copy key'}
                </button>
                {#if m.err}<p class="err" data-testid="kc-err">{m.err}</p>{/if}
                {#if m.token}
                    <div class="handoff">
                        <div class="sec-head"><span class="sec-title">Hand this to the agent</span>{#if m.copied}<span class="ok" data-testid="kc-copied">copied</span>{/if}</div>
                        <pre data-testid="kc-handoff">{m.handoff}</pre>
                        <div class="row">
                            <button onclick={() => m.copy()}>Copy again</button>
                            {#if m.canShare}<button data-testid="kc-share" onclick={() => void m.share()}>Share…</button>{/if}
                            {#if m.view === 'mint'}<button data-testid="kc-shrink-this" onclick={() => m.shrinkMinted()}>Shrink this key</button>{/if}
                        </div>
                        <details class="keyonly"><summary>The key alone</summary><code class="token" data-testid="kc-token">{m.token}</code></details>
                    </div>
                {/if}
            </aside>
        </div>
    {/if}
</div>

<style>
    .kcback { position: fixed; inset: 0; z-index: 94; background: rgb(0 0 0 / 0.28); }
    .bench {
        --ok: #15803d;
        --warn: #b45309;
        position: fixed; z-index: 95; left: 50%; top: 4vh; transform: translateX(-50%);
        width: min(980px, calc(100vw - 32px)); max-height: 92vh; overflow: auto; box-sizing: border-box;
        padding: 16px 18px; border-radius: 14px;
        background: var(--bg, #fff); color: var(--text, #171717); border: 1px solid var(--border2, #e2e0ea);
        box-shadow: 0 18px 48px rgb(0 0 0 / 0.28); font-size: 13px; line-height: 1.45;
    }
    .bench * { box-sizing: border-box; }
    header { display: flex; gap: 10px; align-items: flex-start; margin-bottom: 12px; }
    .mark { font-size: 22px; color: var(--accent, #9f0f80); line-height: 1; padding-top: 3px; }
    .titles { flex: 1; min-width: 0; }
    h2 { margin: 0; font-size: 18px; }
    .titles p { margin: 2px 0 0; color: var(--dim, #5a5666); }
    button { font: inherit; color: inherit; cursor: pointer; }
    button:disabled { cursor: not-allowed; }
    .x { border: 0; background: transparent; font-size: 16px; padding: 2px 6px; color: var(--dim, #666); }
    .topbar { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 8px; margin-bottom: 12px; }
    .tabs { display: inline-flex; background: var(--panel2, #f3f2f7); border: 1px solid var(--border2, #e2e0ea); border-radius: 8px; padding: 3px; gap: 2px; }
    .tab { border: 0; background: transparent; color: var(--dim, #5a5666); padding: 5px 11px; border-radius: 6px; font-weight: 600; font-size: 12px; }
    .tab.active { background: var(--panel, #fff); color: var(--text, #171717); box-shadow: 0 1px 2px rgb(0 0 0 / 0.08); }
    .count { display: inline-block; min-width: 16px; padding: 0 4px; border-radius: 8px; background: var(--accent-soft, rgb(159 15 128 / 0.1)); color: var(--accent, #9f0f80); font-size: 11px; }
    .presets { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
    .preset-lbl { font-size: 11px; color: var(--dim, #666); }
    .chip { border: 1px solid var(--border2, #dcd9e6); background: var(--panel, #fff); border-radius: 999px; padding: 3px 10px; font-size: 11.5px; font-weight: 500; }
    .chip:hover { border-color: var(--accent, #9f0f80); background: var(--accent-soft, rgb(159 15 128 / 0.1)); }
    .layout { display: grid; grid-template-columns: minmax(0, 1.35fr) minmax(0, 1fr); gap: 14px; align-items: start; }
    .panel { background: var(--panel, #fff); border: 1px solid var(--border2, #e2e0ea); border-radius: 10px; padding: 16px; }
    .sec { margin-bottom: 14px; }
    .sec:last-child { margin-bottom: 0; }
    .sec-head { display: flex; justify-content: space-between; align-items: baseline; gap: 8px; margin-bottom: 6px; }
    .sec-title { font-size: 11px; font-weight: 700; text-transform: uppercase; letter-spacing: 0.05em; color: var(--dim, #645f72); }
    .sec-hint, .hint { font-size: 11px; color: var(--dim, #767084); font-weight: 400; text-transform: none; letter-spacing: 0; }
    .hint { margin: 4px 0 0; }
    .seg { display: flex; flex-wrap: wrap; gap: 6px; }
    .pill { border: 1px solid var(--border2, #dcd9e6); background: var(--input, #fff); border-radius: 999px; padding: 4px 12px; font-size: 12px; font-weight: 600; }
    .pill.on { background: var(--accent, #9f0f80); border-color: var(--accent, #9f0f80); color: var(--on-accent, #fff); }
    .pill.locked, .check.locked { opacity: 0.45; }
    input, textarea { font: inherit; color: inherit; background: var(--input, #fff); border: 1px solid var(--border2, #dcd9e6); border-radius: 6px; padding: 5px 8px; width: 100%; }
    textarea { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 12px; resize: vertical; }
    input[type='checkbox'] { width: auto; accent-color: var(--accent, #9f0f80); }
    .sub { margin-top: 8px; }
    .tables { display: flex; flex-wrap: wrap; gap: 4px 14px; margin-top: 8px; }
    .check { display: flex; align-items: baseline; gap: 6px; margin: 4px 0; }
    .keyonly { margin-top: 6px; font-size: 11px; color: var(--dim, #666); }
    .keyonly summary { cursor: pointer; }
    .share { margin-top: 8px; }
    .cap { margin: 6px 0 0 22px; align-items: center; }
    .money { width: 80px; }
    .guard summary { cursor: pointer; }
    .guard textarea { margin-top: 6px; }
    .receipt { position: sticky; top: 0; border-color: var(--accent, #9f0f80); box-shadow: 0 0 0 3px var(--accent-soft, rgb(159 15 128 / 0.1)); }
    .plain { margin: 0 0 8px; font-size: 13.5px; }
    .atoms { display: flex; flex-wrap: wrap; gap: 4px; margin-bottom: 12px; }
    .atom { font-size: 11px; padding: 2px 7px; border-radius: 4px; background: var(--panel2, #f3f2f7); border: 1px solid var(--border2, #e2e0ea); font-family: ui-monospace, SFMono-Regular, Menlo, monospace; }
    .cta { width: 100%; border: 0; border-radius: 8px; padding: 9px 12px; font-weight: 700; background: var(--accent, #9f0f80); color: var(--on-accent, #fff); }
    .cta:hover:not(:disabled) { background: var(--accent-hi, #b8189a); }
    .cta:disabled { opacity: 0.5; }
    .handoff { margin-top: 12px; }
    pre { margin: 0; padding: 8px; border-radius: 6px; background: var(--panel2, #f3f2f7); white-space: pre-wrap; overflow-wrap: anywhere; font-size: 11.5px; }
    .token { display: block; margin-top: 6px; font-size: 10.5px; overflow-wrap: anywhere; color: var(--dim, #666); }
    .row { display: flex; gap: 6px; margin-top: 6px; }
    .row button, .revoke { border: 1px solid var(--border2, #dcd9e6); background: transparent; border-radius: 6px; padding: 3px 10px; font-size: 12px; }
    .revoke { color: #b42318; border-color: rgb(180 35 24 / 0.4); }
    .tag { font-size: 11px; padding: 1px 6px; border-radius: 4px; background: var(--accent-soft, rgb(159 15 128 / 0.1)); color: var(--accent, #9f0f80); }
    .parent { margin: 6px 0 0; font-size: 12px; }
    .err { color: #b42318; margin: 6px 0 0; }
    .ok { color: var(--ok); margin: 6px 0 0; font-size: 12px; }
    .muted { color: var(--dim, #666); }
    .small { font-size: 11px; }
    .note { margin: 6px 0 0; font-weight: 600; }
    .sync { margin-top: 16px; padding-top: 12px; border-top: 1px solid color-mix(in srgb, currentColor 15%, transparent); }
    .sync label { display: block; margin: 6px 0; }
    .sync input { display: block; margin-top: 4px; font-family: ui-monospace, monospace; letter-spacing: 0.05em; }
    .keys { list-style: none; margin: 0 0 12px; padding: 0; }
    .keys li { display: grid; grid-template-columns: 1fr auto; gap: 2px 10px; padding: 8px 0; border-top: 1px solid var(--border2, #e2e0ea); }
    .keys li:first-child { border-top: 0; }
    .keys li.dead { opacity: 0.55; }
    .krow { display: flex; flex-wrap: wrap; gap: 6px; align-items: baseline; }
    .krow code { font-size: 11px; color: var(--dim, #666); }
    .katoms { grid-column: 1; font-size: 11.5px; color: var(--dim, #666); }
    .keys .revoke { grid-column: 2; grid-row: 1 / span 2; align-self: center; }
    .status { font-size: 11px; color: var(--warn); }
    .status.live { color: var(--ok); }
    .bulk { display: flex; gap: 8px; align-items: flex-end; flex-wrap: wrap; }
    .bulk label { flex: 1; min-width: 200px; font-size: 12px; }
    :global(:root[data-theme='dark']) .err, :global(:root[data-theme='dark']) .revoke { color: #ff8a80; }
    :global(:root[data-theme='dark']) .ok, :global(:root[data-theme='dark']) .status.live { color: #6ee7a0; }
    @media (max-width: 720px) {
        .bench { top: 0; left: 0; transform: none; width: 100vw; max-height: 100vh; height: 100vh; border-radius: 0; padding: 12px; }
        .layout { grid-template-columns: 1fr; }
        .receipt { position: static; }
    }
</style>
