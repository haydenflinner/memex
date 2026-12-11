<script lang="ts">
    // r[impl phone.dial.observe] r[impl phone.dial.callback]
    import { onMount } from 'svelte';
    import UiIcon from '../UiIcon.svelte';
    import { CallsSheetModel, type CallsSheetProps } from '../ui/callssheet.gen.svelte';

    let props: CallsSheetProps = $props();
    const m = new CallsSheetModel(() => props);
    onMount(() => m.mount());
</script>

<div class="calls-veil" role="dialog" aria-modal="true" aria-label="Call state">
    <div class="calls-sheet">
        <header>
            <h1>☎ Call state</h1>
            <button class="calls-close" onclick={() => props.onclose()}>close</button>
        </header>

        <section>
            <h2>This device</h2>
            <dl>
                <dt>network</dt><dd class:bad={!m.v.linked}>{m.v.linked ? 'linked' : 'NOT linked'} · host {m.short(m.v.library)}</dd>
                <dt>person</dt><dd class:bad={!m.v.person}>{m.v.person ? m.short(m.v.person) : 'no person yet'}</dd>
                <dt>handles</dt><dd>{m.v.handles.length ? m.v.handles.map((h) => '@' + h).join(' ') : 'none'}</dd>
                <dt>devices of me</dt><dd>{m.v.devices || '—'} (a ring reaches every one that has Nina open)</dd>
                <dt>in a call</dt><dd>{m.v.calling ? 'yes' : 'no'}{m.v.party ? ` · party ${m.short(m.v.party)}` : ''}</dd>
                <dt>strangers</dt>
                <dd>
                    {m.v.policy === 'all' ? 'every ring rings' : 'capped (3 per caller, 12 in all, per hour)'}
                    <button class="calls-btn" onclick={() => m.toggleRingPolicy()}>{m.v.policy === 'all' ? 'turn cap on' : 'ring everyone'}</button>
                </dd>
            </dl>
        </section>

        <section>
            <h2>🤖 Answering machine</h2>
            <p class="dim">Put a bot on your presence while you are away. It answers incoming calls after the delay, plays your greeting and beep, and saves each recording to your <code>voicemail</code> page.</p>
            <div class="bot-row">
                <button class="calls-btn" class:bot-on={m.v.bot.cfg.enabled} data-testid="answering-toggle" onclick={() => m.toggleBot()}>
                    {m.v.bot.cfg.enabled ? '🤖 Bot in charge: take back presence' : 'Let bot take over my presence'}
                </button>
                {#if m.v.bot.handling}
                    <button class="calls-btn bot-on" onclick={() => m.takeOver()}>Take over live</button>
                {/if}
                <button class="calls-btn" onclick={() => m.openVoicemail()}>Open voicemail page</button>
            </div>
            <dl class="bot-dl">
                <dt>state</dt>
                <dd class:live={m.v.bot.cfg.enabled}>{m.v.bot.phase}{m.v.bot.detail ? ` · ${m.v.bot.detail}` : ''}</dd>
                <dt>ring delay</dt>
                <dd>
                    <input class="bot-num" type="number" min="0" max="30" bind:value={m.ringDelaySec} onchange={() => m.saveBotOpts()} /> s before bot answers (0 = instant)
                </dd>
                <dt>max clip</dt>
                <dd>
                    <input class="bot-num" type="number" min="5" max="180" bind:value={m.maxRecordSec} onchange={() => m.saveBotOpts()} /> s per voicemail
                </dd>
                <dt>greeting</dt>
                <dd>
                    <textarea class="bot-txt" rows="2" bind:value={m.greetingText} onchange={() => m.saveBotOpts()}></textarea>
                    <div class="bot-row">
                        <button class="calls-btn" onclick={() => void m.toggleRecGreeting()}>
                            {m.v.bot.recordingGreeting ? '■ Stop & save greeting' : m.v.bot.cfg.greetingAudio ? '● Re-record voice greeting' : '● Record voice greeting'}
                        </button>
                        <button class="calls-btn" onclick={() => void m.previewGreeting()}>▶ Test greeting &amp; beep</button>
                        {#if m.v.bot.cfg.greetingAudio}
                            <button class="calls-btn" onclick={() => m.clearAudio()}>Clear audio</button>
                        {/if}
                    </div>
                    {#if m.greetMsg}<p class="dim">{m.greetMsg}</p>{/if}
                </dd>
            </dl>
            {#if m.v.bot.log.length}
                <pre>{m.botLogText()}</pre>
            {/if}
        </section>

        <section>
            <h2>Dial plan</h2>
            <table>
                <tbody>
                    {#each m.planEntries() as [n, r] (n)}
                        <tr><td class="mono">{n}</td><td>{r.name}</td><td class="mono">{r.handle ? '@' + r.handle : ''}</td><td class="mono">{r.person ? 'pinned ' + m.short(r.person) : 'not pinned'}</td><td>{r.person && r.person === m.v.person ? '← this device' : ''}</td></tr>
                    {/each}
                </tbody>
            </table>
        </section>

        <section>
            <h2>Rings this device received</h2>
            {#if m.v.toasts.length}<p class="live">ringing now: {m.v.toasts.join(' · ')}</p>{/if}
            {#if m.backLine}<p class="live">{m.backLine}</p>{/if}
            {#if m.v.rings.length}
                <table>
                    <thead><tr><th>when</th><th>from</th><th>what happened</th><th></th></tr></thead>
                    <tbody>
                        {#each m.v.rings as r, i (i)}
                            <tr>
                                <td>{m.ago(r.at)}</td>
                                <td>{r.label} <span class="mono dim">{m.short(r.from)}</span></td>
                                <td class:bad={r.verdict !== 'shown'}>
                                    {r.verdict === 'shown' ? 'rang' : r.verdict === 'dropped' ? 'dropped by your cap' : r.verdict === 'busy' ? 'not rung: you are busy' : "couldn't open the call"}{r.answered ? ` · answered ${m.ago(r.answered)}` : r.declined ? ` · declined ${m.ago(r.declined)}` : r.verdict === 'shown' ? ' · not answered' : ''}
                                </td>
                                <td><button class="calls-btn" onclick={() => void m.callBack(r.from)}>call back</button></td>
                            </tr>
                        {/each}
                    </tbody>
                </table>
            {:else}
                <p class="dim">none since this tab opened</p>
            {/if}
        </section>

        <section>
            <h2>Call I placed</h2>
            {#if m.v.leg}
                <dl>
                    <dt>to</dt><dd>{m.v.leg.route?.name ?? ''} <span class="mono dim">{m.short(m.v.leg.person)}</span></dd>
                    <dt>ring reached them</dt><dd class:bad={!m.v.leg.reached}>{m.v.leg.reached ? 'yes, a device of theirs has it' : 'not yet'}</dd>
                    <dt>on the line</dt><dd class:bad={!m.v.leg.connected}>{m.v.leg.connected ? `yes · last heard ${m.ago(m.v.leg.seen)}` : 'no'}</dd>
                    <dt>started</dt><dd>{m.ago(m.v.leg.at)}</dd>
                </dl>
            {:else}
                <p class="dim">none{m.v.native !== 'idle' ? ` · phone leg ${m.v.native}` : ''}</p>
            {/if}
            {#if m.v.log.length}<pre>{m.v.log.join('\n')}</pre>{/if}
        </section>

        <section>
            <h2>Party and media</h2>
            {#if m.v.members.length}
                <table>
                    <thead><tr><th>person</th><th>on the party page</th><th>audio frames heard</th></tr></thead>
                    <tbody>
                        {#each m.v.members as mem (mem.person)}
                            {@const heard = m.heardPeers(mem.devices)}
                            <tr>
                                <td>{mem.label}</td>
                                <td>{mem.here ? `yes (${mem.devices.length} device${mem.devices.length === 1 ? '' : 's'})` : 'no'}</td>
                                <td class:bad={mem.label !== 'you' && !heard.length}>{#if mem.label === 'you'}—{:else if heard.length}{#each heard as p, i (p.key)}{i > 0 ? ', ' : ''}{p.audio}{#if p.talking} <span title="speaking"><UiIcon name="speaker" size={14} /></span>{/if}{/each}{:else}none{/if}</td>
                            </tr>
                        {/each}
                    </tbody>
                </table>
            {:else}
                <p class="dim">not in a party</p>
            {/if}
        </section>
    </div>
</div>

<style>
    .calls-veil {
        --c-bg: #ffffff;
        --c-fg: #1d1320;
        --c-dim: #6b5a70;
        --c-brand: #b0167a;
        --c-bad: #b3261e;
        --c-line: #eadde6;
        position: fixed;
        inset: 0;
        z-index: 10000;
        background: color-mix(in srgb, #000 45%, transparent);
        overflow: auto;
        padding: 16px;
    }
    @media (prefers-color-scheme: dark) {
        .calls-veil {
            --c-bg: #1c1420;
            --c-fg: #f6eef8;
            --c-dim: #b9a6c0;
            --c-brand: #e04aa8;
            --c-bad: #ff8a80;
            --c-line: #3a2834;
        }
    }
    .calls-sheet {
        background: var(--c-bg);
        color: var(--c-fg);
        border-radius: 14px;
        padding: 16px 18px;
        max-width: 760px;
        margin: 0 auto;
        font: 14px/1.4 system-ui, sans-serif;
    }
    header {
        display: flex;
        justify-content: space-between;
        align-items: center;
    }
    h1 {
        font-size: 20px;
        margin: 0;
    }
    h2 {
        font-size: 13px;
        text-transform: uppercase;
        letter-spacing: 0.06em;
        color: var(--c-brand);
        margin: 16px 0 6px;
    }
    dl {
        display: grid;
        grid-template-columns: max-content 1fr;
        gap: 4px 12px;
        margin: 0;
    }
    dt {
        color: var(--c-dim);
    }
    dd {
        margin: 0;
        min-width: 0;
        overflow-wrap: anywhere;
    }
    table {
        width: 100%;
        border-collapse: collapse;
        display: block;
        overflow-x: auto;
    }
    td,
    th {
        text-align: left;
        padding: 4px 8px 4px 0;
        border-bottom: 1px solid var(--c-line);
        vertical-align: top;
    }
    th {
        color: var(--c-dim);
        font-weight: 600;
    }
    .mono,
    pre {
        font-family: ui-monospace, monospace;
        font-size: 12px;
    }
    pre {
        white-space: pre-wrap;
        margin: 6px 0 0;
        color: var(--c-dim);
    }
    .dim {
        color: var(--c-dim);
    }
    .bad {
        color: var(--c-bad);
        font-weight: 600;
    }
    .live {
        color: var(--c-brand);
        font-weight: 700;
    }
    .calls-btn,
    .calls-close {
        font: inherit;
        font-size: 13px;
        min-height: 32px;
        padding: 4px 10px;
        border-radius: 8px;
        border: 1px solid var(--c-line);
        background: transparent;
        color: var(--c-fg);
        cursor: pointer;
        margin-left: 8px;
    }
    .bot-row {
        display: flex;
        flex-wrap: wrap;
        gap: 8px;
        margin: 8px 0;
    }
    .bot-row .calls-btn {
        margin-left: 0;
    }
    .bot-on {
        background: var(--c-brand);
        border-color: var(--c-brand);
        color: #fff;
        font-weight: 600;
    }
    .bot-dl {
        margin-top: 8px;
    }
    .bot-num {
        width: 64px;
        font: inherit;
        padding: 3px 6px;
        border-radius: 6px;
        border: 1px solid var(--c-line);
        background: transparent;
        color: var(--c-fg);
    }
    .bot-txt {
        width: 100%;
        box-sizing: border-box;
        font: inherit;
        padding: 6px 8px;
        border-radius: 6px;
        border: 1px solid var(--c-line);
        background: transparent;
        color: var(--c-fg);
    }
</style>
