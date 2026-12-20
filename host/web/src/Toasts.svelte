<script lang="ts">
    import UiIcon from './UiIcon.svelte';
    import { hueOf } from './app/callbase.gen';
    import { ToastsModel, type ToastsProps } from './ui/toasts.gen.svelte';

    let props: ToastsProps = $props();
    const m = new ToastsModel(() => props);
</script>

{#if props.toasts.length}
    <div class="toasts" aria-live="polite">
        {#each props.toasts as t (t.id)}
            <div class="toast {t.kind}" role={t.kind === 'ring' ? 'alertdialog' : 'status'}>
                <button class="body" onclick={() => props.onOpen(t)}>
                    {#if t.person}
                        <span class="face" style:--h={hueOf(t.person)}>{m.initial(t.person)}</span>
                    {:else}
                        <span class="face icon">{t.kind === 'info' ? 'ℹ' : '•'}</span>
                    {/if}
                    <span class="text">
                        <b>{#if t.kind === 'ring'}<UiIcon name="phone" /> {/if}{t.title}</b>
                        {#if t.body}<small>{t.body}</small>{/if}
                    </span>
                </button>
                {#if t.actions.length}
                    <div class="acts">
                        {#each t.actions as a, i (a.label)}
                            <button
                                class:go={a.primary}
                                onclick={() => void m.act(t.id, i)}>{a.label}</button
                            >
                        {/each}
                    </div>
                {/if}
                {#if m.errs[t.id]}<small class="err">{m.errs[t.id]}</small>{/if}
                <button class="x" title="dismiss" onclick={() => props.onDismiss(t.id)}>✕</button>
            </div>
        {/each}
    </div>
{/if}

<style>
    .toasts {
        position: fixed;
        top: calc(60px + env(safe-area-inset-top, 0px));
        right: 12px;
        z-index: 80;
        display: flex;
        flex-direction: column;
        gap: 8px;
        width: min(320px, calc(100vw - 24px));
        pointer-events: none;
    }
    .toast {
        position: relative;
        pointer-events: auto;
        background: var(--panel, #fffdf8);
        color: var(--text, #1c1b18);
        border: 1px solid var(--border, #d8d2c4);
        border-left: 4px solid #2b4f9e;
        border-radius: 10px;
        box-shadow: 0 10px 26px -12px rgba(0, 0, 0, 0.4);
        padding: 8px 28px 8px 10px;
        font: 13px/1.4 system-ui, sans-serif;
        animation: slide 0.18s ease-out;
    }
    .toast.ring {
        border-left-color: #2e9d4e;
        animation:
            slide 0.18s ease-out,
            pulse 1.2s ease-in-out infinite;
    }
    .toast.request,
    .toast.ask {
        border-left-color: #c99a00;
    }
    .toast.online {
        border-left-color: #2e9d4e;
    }
    @keyframes slide {
        from {
            transform: translateX(16px);
            opacity: 0;
        }
    }
    @keyframes pulse {
        50% {
            box-shadow: 0 0 0 4px rgba(46, 157, 78, 0.25);
        }
    }
    .body {
        display: flex;
        gap: 10px;
        align-items: center;
        width: 100%;
        border: none;
        background: none;
        padding: 0;
        text-align: left;
        font: inherit;
        color: inherit;
        cursor: pointer;
    }
    .text {
        display: flex;
        flex-direction: column;
        min-width: 0;
    }
    .text small {
        opacity: 0.75;
        overflow: hidden;
        text-overflow: ellipsis;
        display: -webkit-box;
        -webkit-line-clamp: 2;
        line-clamp: 2;
        -webkit-box-orient: vertical;
    }
    .face {
        flex: none;
        width: 30px;
        height: 30px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        color: #fff;
        font-weight: 600;
        background: hsl(var(--h, 220) 55% 45%);
    }
    .face.icon {
        background: #8b8780;
    }
    .acts {
        display: flex;
        gap: 6px;
        margin-top: 6px;
        justify-content: flex-end;
    }
    .acts button {
        font: inherit;
        color: inherit;
        background: var(--panel, #fff);
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 6px;
        padding: 3px 10px;
        cursor: pointer;
        min-height: 28px;
    }
    .acts button.go {
        background: #2b4f9e;
        border-color: #2b4f9e;
        color: #fff;
    }
    .ring .acts button.go {
        background: #2e9d4e;
        border-color: #2e9d4e;
    }
    .x {
        position: absolute;
        top: 4px;
        right: 4px;
        border: none;
        background: none;
        color: inherit;
        opacity: 0.5;
        cursor: pointer;
        font-size: 11px;
        min-height: 0;
        padding: 2px 4px;
    }
    .err {
        color: #a0342c;
        display: block;
        margin-top: 4px;
    }
</style>
