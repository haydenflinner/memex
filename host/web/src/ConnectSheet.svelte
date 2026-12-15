<script lang="ts">
    // ConnectSheet — thin Svelte 5 view over `host/web/memex/ui/connectsheet.svelte.lina`.
    import UiIcon from './UiIcon.svelte';
    import QrScan from './QrScan.svelte';
    import {
        CONNECT_SIGNAL_TEXT,
        CONNECT_WHO,
        ConnectSheetModel,
        type ConnectSheetProps,
    } from './ui/connectsheet.gen.svelte';

    let props: ConnectSheetProps = $props();
    const m = new ConnectSheetModel(() => props);
    $effect(() => m.focusEffect());
</script>

<div class="cscrim" onclick={() => props.onClose()} role="presentation"></div>
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div
    class="connect"
    role="dialog"
    aria-label="connect"
    tabindex="-1"
    bind:this={m.sheet}
    onkeydown={(e) => m.keydown(e)}
    onpointerdown={(e) => e.stopPropagation()}
>
    <div class="cbar">
        <span class="bars" title="signal: {CONNECT_SIGNAL_TEXT[props.signal]}" aria-label="signal: {CONNECT_SIGNAL_TEXT[props.signal]}">
            {#each [1, 2, 3] as b (b)}<i class:on={props.signal >= b} style:height="{3 + b * 3}px"></i>{/each}
            <span class="sigtxt">{CONNECT_SIGNAL_TEXT[props.signal]}</span>
        </span>
        {#if props.peers > 0}
            <span class="beamled" title="{props.peers} beamed in">● {props.peers}</span>
        {/if}
        <button
            class="who"
            class:w={props.who === 'write'}
            class:r={props.who === 'read'}
            disabled={!props.onWho}
            title={props.onWho ? 'who has this page — click to send it or take it back' : 'who has this page'}
            onclick={() => props.onWho?.()}
        ><UiIcon name={CONNECT_WHO[props.who].icon} /> {props.whoText || CONNECT_WHO[props.who].text}</button>
        <button class="cx" title="close (Esc)" aria-label="close" onclick={() => props.onClose()}>✕</button>
    </div>
    <ol class="rows">
        {#each m.rows as r (r.n)}
            {@const blocked = (r.n === 2 && !!props.textBlock) || (r.n === 4 && !props.callOn && !!props.callBlock)}
            <li>
                <button
                    class="row"
                    class:sel={m.sel === r.n}
                    class:openrow={m.open === r.n}
                    class:blocked
                    data-row={r.n}
                    aria-expanded={r.n === 1 || r.n === 3 || r.n === 5 ? m.open === r.n : undefined}
                    onclick={() => m.pick(r.n)}
                    onfocus={() => (m.sel = r.n)}
                >
                    <span class="key">{r.n}</span>
                    <span class="ico"><UiIcon name={r.icon} size={22} /></span>
                    <span class="txt"><b>{r.name}</b><small>{r.sub}</small></span>
                    {#if r.n === 1 && props.onBeamStop}<span class="led" title="beaming"></span>{/if}
                </button>
                {#if m.open === 1 && r.n === 1}
                    <div class="pane">
                        {#if props.busy}
                            <p class="dim">{props.busy}</p>
                        {:else if props.beam}
                            <img class="qr" src={props.beam.qr} alt="scan to join" />
                            <p class="dim">Scan or send the link. {props.beam.readOnly ? 'Watch only.' : 'They can edit.'}</p>
                            <div class="btns">
                                <button class="go" onclick={() => void m.copy(props.beam!.url)}>{m.copied ? '✓ copied' : 'copy link'}</button>
                                <button onclick={() => props.onBeam(!props.beam!.readOnly)}>{props.beam.readOnly ? 'let them edit' : 'watch only'}</button>
                                <button title="put the QR on the page" onclick={() => props.onBeamPin()}>pin QR</button>
                                {#if props.onBeamNfc}<button title="write the link to an NFC tag — phones tap it to join" onclick={() => props.onBeamNfc?.()}>write NFC tag</button>{/if}
                                {#if props.onBeamStop}<button class="stop" onclick={() => props.onBeamStop?.()}>stop</button>{/if}
                            </div>
                        {:else}
                            <button class="go" onclick={() => props.onBeam(false)}>beam</button>
                        {/if}
                    </div>
                {/if}
                {#if m.open === 3 && r.n === 3}
                    <div class="pane">
                        {#if props.sendMode === 'post'}
                            <p class="dim">Share it with someone by handle; it waits in their inbox.</p>
                        {:else}
                            <p class="dim">Not connected — it's a file.</p>
                        {/if}
                        <div class="btns">
                            {#if props.sendMode !== 'off'}
                                <button class="go" onclick={() => props.onSend()}>share…</button>
                            {/if}
                            <button class:go={props.sendMode === 'off'} onclick={() => props.onSaveFile()}>save file</button>
                        </div>
                    </div>
                {/if}
                {#if props.callOn && r.n === 4}
                    <div class="pane">
                        <div class="btns">
                            <button onclick={() => props.onScreen()}>screen ↔ camera</button>
                            <button class="stop" onclick={() => props.onHangup()}>hang up</button>
                        </div>
                    </div>
                {/if}
                {#if m.open === 5 && r.n === 5}
                    <div class="pane">{@render props.dock()}</div>
                {/if}
            </li>
        {/each}
    </ol>
    <div class="foot">
        <input
            placeholder="paste a link or code"
            bind:value={m.joinText}
            spellcheck="false"
            aria-label="link or code to join"
            onkeydown={(e) => e.key === 'Enter' && m.join()}
        />
        <button class="go" disabled={!m.joinText.trim()} onclick={() => m.join()}>join</button>
        <button class="names" title="your names" onclick={() => props.onNames()}>names</button>
        <div class="footscan"><QrScan onLink={(url) => m.joinLink(url)} /></div>
    </div>
</div>

<style>
    .cscrim {
        position: fixed;
        inset: 0;
        z-index: 69;
    }
    .connect {
        position: fixed;
        right: 16px;
        bottom: 64px;
        z-index: 70;
        width: min(380px, calc(100vw - 32px));
        max-height: calc(100vh - 96px);
        overflow-y: auto;
        background: var(--panel, #fffdf8);
        color: var(--text, #1c1b18);
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 14px;
        box-shadow: 0 10px 30px -12px rgba(0, 0, 0, 0.35);
        font: 13px/1.4 system-ui, sans-serif;
        outline: none;
    }
    /* The status bar. Signal, who-can, close. */
    .cbar {
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 8px 10px 6px 12px;
        border-bottom: 1px solid var(--border, #d8d2c4);
    }
    .bars {
        display: inline-flex;
        align-items: flex-end;
        gap: 2px;
        height: 12px;
    }
    .bars i {
        width: 4px;
        border-radius: 1px;
        background: var(--border, #d8d2c4);
    }
    .bars i.on {
        background: var(--ok, #2f855a);
    }
    .sigtxt {
        margin-left: 5px;
        font-size: 11px;
        color: var(--dim, #6b675e);
    }
    .beamled {
        font-size: 11px;
        color: var(--ok, #2f855a);
        animation: blink 1.2s steps(2, start) infinite;
    }
    .who {
        margin-left: auto;
        height: 24px;
        padding: 0 9px;
        font-size: 12px;
        white-space: nowrap;
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 12px;
        background: transparent;
        color: var(--dim, #6b675e);
        cursor: pointer;
    }
    .who.r {
        color: #2563eb;
        border-color: rgba(37, 99, 235, 0.4);
    }
    .who.w {
        color: #b45309;
        border-color: rgba(180, 83, 9, 0.45);
    }
    .who:disabled {
        cursor: default;
    }
    .cx {
        border: 0;
        background: none;
        color: var(--dim, #6b675e);
        font-size: 14px;
        cursor: pointer;
        padding: 2px 4px;
    }
    .rows {
        list-style: none;
        margin: 0;
        padding: 4px 0;
    }
    .row {
        display: flex;
        align-items: center;
        gap: 10px;
        width: 100%;
        padding: 8px 12px;
        border: 0;
        background: none;
        color: inherit;
        text-align: left;
        font: inherit;
        cursor: pointer;
    }
    .row.sel,
    .row:hover {
        background: var(--panel2, rgba(0, 0, 0, 0.04));
    }
    .row.blocked {
        opacity: 0.5;
        cursor: default;
    }
    .key {
        flex: none;
        width: 18px;
        height: 18px;
        display: grid;
        place-items: center;
        font: 600 11px/1 var(--lit-codefont, ui-monospace, monospace);
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 4px;
        color: var(--dim, #6b675e);
    }
    .ico {
        flex: none;
        font-size: 20px;
        width: 26px;
        text-align: center;
    }
    .txt {
        display: flex;
        flex-direction: column;
        min-width: 0;
    }
    .txt small {
        color: var(--dim, #6b675e);
        font-size: 12px;
    }
    .led {
        margin-left: auto;
        width: 8px;
        height: 8px;
        border-radius: 50%;
        background: var(--ok, #2f855a);
        animation: blink 1.2s steps(2, start) infinite;
    }
    @keyframes blink {
        to {
            visibility: hidden;
        }
    }
    @media (prefers-reduced-motion: reduce) {
        .led,
        .beamled {
            animation: none;
        }
    }
    .pane {
        padding: 2px 12px 10px 66px;
    }
    .pane p {
        margin: 4px 0 8px;
    }
    .dim {
        color: var(--dim, #6b675e);
    }
    .qr {
        display: block;
        width: 168px;
        height: 168px;
        image-rendering: pixelated;
        background: #fff;
        border-radius: 6px;
    }
    .btns {
        display: flex;
        flex-wrap: wrap;
        gap: 6px;
    }
    .connect :global(button.go),
    .btns button,
    .foot button {
        padding: 5px 10px;
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 8px;
        background: var(--input, #fff);
        color: inherit;
        font: inherit;
        cursor: pointer;
    }
    .connect :global(button.go) {
        background: var(--accent, #2563eb);
        border-color: var(--accent, #2563eb);
        color: #fff;
    }
    .btns .stop {
        color: var(--fail, #c0392b);
    }
    .foot button:disabled {
        opacity: 0.5;
        cursor: default;
    }
    .foot {
        display: flex;
        flex-wrap: wrap;
        gap: 6px;
        padding: 8px 10px 10px;
        border-top: 1px solid var(--border, #d8d2c4);
    }
    .footscan {
        flex: 1 0 100%;
    }
    .footscan :global(.qrscan-btn) {
        width: 100%;
        min-height: 36px;
        padding: 5px 10px;
    }
    .foot input {
        flex: 1;
        min-width: 0;
        padding: 5px 8px;
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 8px;
        background: var(--input, #fff);
        color: inherit;
        font: inherit;
    }
    /* Phone: a bottom sheet, thumb-sized rows. */
    @media (max-width: 640px), (pointer: coarse) and (max-width: 1024px) {
        .connect {
            left: 8px;
            right: 8px;
            bottom: 8px;
            width: auto;
            max-height: calc(100vh - 24px);
        }
        .row {
            padding: 11px 12px;
        }
        .key {
            display: none;
        }
        .pane {
            padding-left: 48px;
        }
    }
</style>
