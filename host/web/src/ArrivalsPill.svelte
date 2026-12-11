<script lang="ts">
    // r[impl send.arrive.tray] r[impl send.arrive.says]
    import { arrivalLine } from './arrivals';
    import { soc } from './app/state/soc.svelte';
    import { declineArrival, acceptArrival } from './app/arrivalsui';
    import UiIcon from './UiIcon.svelte';
    import { ArrivalsPillModel } from './ui/arrivalspill.gen.svelte';

    const m = new ArrivalsPillModel();
    $effect(() => m.sweepEffect());
</script>

<svelte:window onkeydowncapture={(e) => m.onKey(e)} />
{#if soc.arrivals.length}
    <button class="arrivalspill" data-testid="arrivals-pill" title="pages people sent you — accept or decline each one" onclick={() => (soc.arrivalsOpen = !soc.arrivalsOpen)}>
        <UiIcon name="mail" size={14} />
        <span>{soc.arrivals.length} sent to you</span>
    </button>
{/if}

{#if soc.arrivalsOpen && soc.arrivals.length}
    <div class="arrivalsscrim" onclick={() => (soc.arrivalsOpen = false)} role="presentation"></div>
    <div class="arrivals" role="dialog" aria-label="sent to you" tabindex="-1">
        <div class="grab" aria-hidden="true"></div>
        <header>
            <b>Sent to you</b>
            <button class="x" aria-label="close" onclick={() => (soc.arrivalsOpen = false)}>✕</button>
        </header>
        <p class="muted">Nothing here is among your pages until you accept it.</p>
        {#each [...soc.arrivals].reverse() as a (a.page)}
            <article class="arrival" data-page={a.page}>
                <b class="name">{a.name || 'A page'}</b>
                <p>{arrivalLine(a, (p) => m.label(p))}</p>
                {#if !a.from}
                    <p class="warn">The sender could not be checked against the page.</p>
                {:else if !m.isFriend(a.from)}
                    <p class="muted">{m.label(a.from)} is not in your friends list.</p>
                {/if}
                <div class="row">
                    <button class="go accept" onclick={() => void acceptArrival(a.page)}>Accept</button>
                    <button class="decline" onclick={() => void declineArrival(a.page)}>Decline</button>
                </div>
            </article>
        {/each}
    </div>
{/if}

<style>
    .arrivalspill {
        position: fixed;
        left: 12px;
        bottom: 104px;
        z-index: 8650;
        display: inline-flex;
        align-items: center;
        gap: 6px;
        min-height: 32px;
        padding: 4px 12px;
        border-radius: 999px;
        border: 1px solid #b0167a;
        background: var(--panel2, #fff);
        color: var(--text, #1c1b18);
        font: 600 12.5px/1 Inter, system-ui, sans-serif;
        box-shadow: 0 2px 10px rgba(0, 0, 0, 0.12);
        cursor: pointer;
    }
    .arrivalsscrim {
        position: fixed;
        inset: 0;
        z-index: 8660;
        background: color-mix(in srgb, #000 22%, transparent);
    }
    .arrivals {
        position: fixed;
        left: 12px;
        bottom: 144px;
        z-index: 8661;
        box-sizing: border-box;
        width: min(380px, calc(100vw - 24px));
        max-height: min(70vh, 560px);
        overflow: auto;
        overscroll-behavior: contain;
        background: var(--panel, #fffdf8);
        color: var(--text, #1c1b18);
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 14px;
        box-shadow: 0 14px 40px -14px rgba(0, 0, 0, 0.4);
        padding: 12px 14px;
        font: 14px/1.45 system-ui, sans-serif;
    }
    .grab {
        display: none;
    }
    header {
        display: flex;
        justify-content: space-between;
        align-items: center;
    }
    .arrival {
        margin-top: 10px;
        padding-top: 10px;
        border-top: 1px solid color-mix(in srgb, currentColor 12%, transparent);
    }
    .name {
        display: block;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    p {
        margin: 4px 0;
    }
    .muted {
        opacity: 0.65;
    }
    .warn {
        color: #8a5a00;
    }
    .row {
        display: flex;
        gap: 8px;
        margin-top: 8px;
    }
    button {
        font: inherit;
        color: inherit;
        background: var(--panel, #fff);
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 8px;
        padding: 6px 14px;
        cursor: pointer;
        min-height: 34px;
    }
    .arrivals .row button {
        flex: 1;
    }
    button.go {
        background: #b0167a;
        border-color: #b0167a;
        color: #fff;
        font-weight: 700;
    }
    button.x {
        border: 0;
        background: transparent;
        min-width: 34px;
    }
    button:focus-visible {
        outline: 2px solid var(--focus, #2b4f9e);
        outline-offset: 2px;
    }
    @media (max-width: 640px), (pointer: coarse) and (max-width: 1024px) {
        .arrivalspill {
            left: 8px;
            bottom: 122px;
            min-height: 44px;
            font-size: 14px;
        }
        .arrivalsscrim {
            background: color-mix(in srgb, #000 40%, transparent);
        }
        .arrivals {
            left: 0;
            right: 0;
            bottom: 0;
            width: auto;
            max-height: 85dvh;
            border-radius: 18px 18px 0 0;
            border-bottom: 0;
            padding: 6px 16px calc(14px + env(safe-area-inset-bottom));
            font-size: 16px;
        }
        .grab {
            display: block;
            width: 40px;
            height: 4px;
            margin: 2px auto 8px;
            border-radius: 2px;
            background: color-mix(in srgb, currentColor 25%, transparent);
        }
        button {
            min-height: 44px;
        }
        button.x {
            min-width: 44px;
        }
    }
</style>
