<script lang="ts">
    // WebKeyCard — thin Svelte 5 view over `host/web/memex/ui/webkeycard.svelte.lina`.
    // r[impl sec.keys.transparency.compare]
    import { WebKeyCardModel, type WebKeyCardProps } from './ui/webkeycard.gen.svelte';

    let props: WebKeyCardProps = $props();
    const m = new WebKeyCardModel(() => props);
    $effect(() => m.handleSyncEffect());
    $effect(() => m.inboxSubEffect());
    $effect(() => m.hubSyncEffect());
</script>

<div class="webkey">
    <div class="head">✳ browser key</div>
    <p>
        This key signs and encrypts with WebCrypto. The private keys are non-extractable in this browser's IndexedDB. They never leave this
        device, but this browser storage is their only copy: clearing site data or losing this profile loses the identity. Publishing the
        public key cannot recover it.
    </p>
    {#if m.fingerprint}
        <div class="fp"><span>compare out-of-band</span><code>{m.fingerprint}</code></div>
        <div class="algs">{m.algs}</div>
    {:else}
        <div class="none">no encryption key on this browser yet</div>
    {/if}
    <div class="fp keylog">
        <span>key log — compare this text with a friend. The same text means the host showed you both the same key history up to that count.</span>
        {#if m.logCompare}
            <code class="compare" bind:this={m.logCode}>{m.logCompare}</code>
        {:else if m.logErr}
            <div class="err">{m.logErr}</div>
        {:else}
            <div class="none">{!props.hub ? 'not linked to a host' : !props.hub.keyTransparency ? 'this host keeps no key log' : m.logBusy ? 'reading the key log…' : 'not read yet'}</div>
        {/if}
        <div class="row">
            <button class="copylog" disabled={!m.logCompare} onclick={() => void m.copyLog()}>copy</button>
            <button class="checklog" disabled={!props.hub || m.logBusy} onclick={() => void m.checkLog()} title="read the key log again: it grows as people publish keys">check again</button>
            {#if m.logCopy}<span class="copynote">{m.logCopy}</span>{/if}
        </div>
    </div>
    <div class="row">
        <button onclick={() => void m.make(false)}>{m.fingerprint ? 'load key' : 'generate key'}</button>
        {#if m.fingerprint}<button onclick={() => void m.make(true)} title="Makes a new encryption identity; old messages do not decrypt">new encryption key</button>{/if}
    </div>
    <div class="row">
        <input bind:value={m.handle} placeholder="your handle" />
        <button disabled={!props.channels || !props.hub || !m.handle || !m.fingerprint} onclick={() => void m.publish()}>publish public key</button>
    </div>
    <div class="row">
        <input bind:value={m.peer} placeholder="peer handle" />
        <input class="msg" bind:value={m.message} placeholder="message" />
        <button disabled={!props.channels || !props.hub || !m.peer || !m.message} onclick={() => void m.send()}>send sealed</button>
    </div>
    {#if m.status}<div class="ok">{m.status}</div>{/if}
    {#if m.err}<div class="err">{m.err}</div>{/if}
    {#each m.cryptoErrors as e}<div class="err">{e.error}</div>{/each}
    {#if m.inbox.length}
        <div class="msgs">
            {#each m.inbox as msg}
                <div><b>@{msg.from}</b> {msg.text}{#if !msg.published}<span class="warn"> · key not verified against #keys</span>{/if}</div>
            {/each}
        </div>
    {/if}
</div>

<style>
    /* Live in draw mode too: without it the inputs and buttons are dead
       pixels and a click falls through to the canvas (cards-chart.css
       has the same opt-in). */
    .webkey { pointer-events: auto; padding: 10px 12px; border: 1px solid var(--line, #8888); border-radius: 8px; font-size: 13px; display: grid; gap: 8px; }
    .head { color: var(--dim, #888); font-size: 11px; letter-spacing: .06em; text-transform: uppercase; }
    p { margin: 0; line-height: 1.35; }
    .fp { display: grid; gap: 2px; }
    .fp span, .algs { color: var(--dim, #888); font-size: 11px; }
    code { font-size: 14px; letter-spacing: .04em; }
    /* keeper:count:chain is long: let it wrap anywhere, and one click
       selects all of it */
    code.compare { font-size: 12px; letter-spacing: 0; word-break: break-all; user-select: all; }
    .copynote { color: var(--dim, #888); font-size: 12px; align-self: center; }
    .row { display: flex; gap: 6px; flex-wrap: wrap; }
    input, button { font: inherit; border: 1px solid var(--line, #8888); border-radius: 6px; padding: 3px 8px; background: transparent; color: inherit; }
    input { min-width: 9em; }
    .msg { flex: 1; }
    button { cursor: pointer; }
    button:disabled { opacity: .45; cursor: default; }
    .ok { color: var(--ok, #4a4); }
    .err, .warn { color: var(--bad, #a44); }
    .none { color: var(--dim, #888); }
    .msgs { border-top: 1px solid var(--line, #8885); padding-top: 6px; display: grid; gap: 4px; }
</style>
