<script lang="ts">
    // r[impl invite.terms.ask] r[impl invite.terms.says]
    import UiIcon from './UiIcon.svelte';
    import { JOIN_CLASS, JOIN_ICON, JoinSheetModel, type JoinSheetProps } from './ui/joinsheet.gen.svelte';

    let props: JoinSheetProps = $props();
    const m = new JoinSheetModel(() => props);
    $effect(() => m.focusEffect());
</script>

<svelte:window onkeydowncapture={(e) => m.onKey(e)} />
<div class="joinscrim" role="presentation"></div>
<div class="joinsheet" role="dialog" aria-modal="true" aria-label="join this page" tabindex="-1" bind:this={m.el}>
    <div class="grab" aria-hidden="true"></div>
    <p class="kicker">{props.byLabel ? `${props.byLabel} invites you to` : 'You are invited to'}</p>
    <b class="pname">{props.name || 'a page'}</b>
    <ul>
        {#each m.lines as l (l.text)}
            <li class={JOIN_CLASS[l.kind.tag]}><UiIcon name={JOIN_ICON[l.kind.tag]} /><span>{l.text}</span></li>
        {/each}
    </ul>
    {#if !props.byLabel}<p class="muted">This device could not check who owns the page. Join only if you know who sent the link.</p>{/if}
    <div class="row">
        <button class="go join" disabled={m.busy} onclick={() => void m.join()}>{m.busy ? 'Joining…' : 'Join'}</button>
        <button class="decline" onclick={() => props.onDecline()}>Not now</button>
    </div>
</div>

<style>
    .joinscrim {
        position: fixed;
        inset: 0;
        z-index: 9990;
        background: color-mix(in srgb, #000 45%, transparent);
    }
    .joinsheet {
        position: fixed;
        left: 50%;
        top: 50%;
        transform: translate(-50%, -50%);
        z-index: 9991;
        box-sizing: border-box;
        width: min(440px, calc(100vw - 28px));
        max-height: 86vh;
        overflow: auto;
        background: var(--panel, #fffdf8);
        color: var(--text, #1c1b18);
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 16px;
        box-shadow: 0 18px 60px rgb(0 0 0 / 35%);
        padding: 18px 20px 16px;
        font: 15px/1.45 system-ui, sans-serif;
    }
    .joinsheet:focus {
        outline: none;
    }
    .grab {
        display: none;
    }
    .kicker {
        margin: 0;
        opacity: 0.7;
    }
    .pname {
        display: block;
        font-size: 22px;
        margin: 2px 0 10px;
        overflow-wrap: anywhere;
    }
    ul {
        list-style: none;
        margin: 0;
        padding: 0;
        display: grid;
        gap: 8px;
    }
    li {
        display: flex;
        gap: 9px;
        align-items: flex-start;
    }
    li :global(svg) {
        margin-top: 3px;
    }
    li.bound {
        font-weight: 600;
        color: color-mix(in srgb, #c98a12 65%, var(--text, #1c1b18));
    }
    li.never {
        opacity: 0.7;
    }
    .muted {
        opacity: 0.7;
        margin: 10px 0 0;
    }
    .row {
        display: flex;
        gap: 8px;
        margin-top: 16px;
    }
    button {
        flex: 1;
        font: inherit;
        color: inherit;
        background: var(--panel, #fff);
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 10px;
        padding: 8px 14px;
        cursor: pointer;
        min-height: 44px;
    }
    button.go {
        background: #b0167a;
        border-color: #b0167a;
        color: #fff;
        font-weight: 700;
    }
    button:disabled {
        opacity: 0.5;
    }
    button:focus-visible {
        outline: 2px solid var(--focus, #2b4f9e);
        outline-offset: 2px;
    }
    @media (max-width: 640px), (pointer: coarse) and (max-width: 1024px) {
        .joinsheet {
            left: 0;
            right: 0;
            top: auto;
            bottom: 0;
            transform: none;
            width: auto;
            border-radius: 18px 18px 0 0;
            border-bottom: 0;
            padding: 8px 18px calc(16px + env(safe-area-inset-bottom));
            font-size: 16px;
        }
        .grab {
            display: block;
            width: 40px;
            height: 4px;
            margin: 2px auto 10px;
            border-radius: 2px;
            background: color-mix(in srgb, currentColor 25%, transparent);
        }
    }
</style>
