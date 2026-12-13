<script lang="ts">
    import { APP_NAME } from './brand';
    import { KeypadModel } from './ui/keypad.gen.svelte';

    let { onopen, ondial }: { onopen: () => void; ondial: (number: string) => void } = $props();
    const m = new KeypadModel(() => ({ onopen, ondial }));
</script>

<!-- r[impl app.phone.targets] -->
<main>
    <form onsubmit={(event) => m.submit(event)}>
        <span>{APP_NAME} Phone</span>
        <h1>Keypad</h1>
        <p class="hint">Call a friend by number, or open pages to draw, write, and share.</p>
        <input aria-label="Number to dial" type="tel" inputmode="none" autocomplete="off" value={m.number}
            oninput={(event) => m.onInput(event.currentTarget.value)}
            placeholder="Number to dial" />
        <div class="quick">
            <button type="button" class="chip" onclick={() => m.setPreset('666')}>Try 666 · call Hayden</button>
        </div>
        <div class="keys">
            {#each '123456789*0#' as key}
                <button type="button" onclick={() => m.pressKey(key)}>{key}</button>
            {/each}
        </div>
        <div class="actions">
            <button type="button" aria-label="Delete digit" disabled={!m.number} onclick={() => m.backspace()}>⌫</button>
            <button class="continue" type="submit" disabled={!m.number}>Continue to call</button>
        </div>
        <button class="pages" type="button" onclick={onopen}>Open {APP_NAME} pages</button>
    </form>
</main>

<style>
    main {
        position: fixed;
        inset: 0;
        overflow: auto;
        display: grid;
        place-items: center;
        background: Canvas;
        color: CanvasText;
        color-scheme: light dark;
        font: 16px/1.4 system-ui, sans-serif;
    }
    form {
        width: min(360px, calc(100% - 36px));
        padding-block: 16px;
        margin: auto;
        text-align: center;
    }
    span { font-weight: 600; }
    h1 { margin: 0 0 6px; font-size: 28px; }
    .hint {
        margin: 0 0 10px;
        font-size: 14px;
        opacity: 0.72;
    }
    input {
        box-sizing: border-box;
        width: 100%;
        height: 52px;
        font: inherit;
        font-size: 24px;
        text-align: center;
        background: transparent;
        border: 0;
        color: inherit;
        margin-bottom: 6px;
    }
    .quick {
        display: flex;
        justify-content: center;
        margin-bottom: 12px;
    }
    .chip {
        min-height: 36px;
        padding: 4px 12px;
        border-radius: 999px;
        font-size: 14px;
        opacity: 0.88;
    }
    .keys, .actions {
        display: grid;
        grid-template-columns: repeat(3, 1fr);
        gap: 8px;
        margin-bottom: 8px;
    }
    .actions { grid-template-columns: 1fr 2fr; }
    button {
        min-height: 52px;
        border: 1px solid color-mix(in srgb, CanvasText 24%, transparent);
        border-radius: 14px;
        background: transparent;
        color: inherit;
        font: inherit;
        cursor: pointer;
        touch-action: manipulation;
    }
    .keys button { font-size: 24px; }
    .continue:not(:disabled) { background: #166946; color: white; border-color: #166946; }
    button:disabled { opacity: .55; cursor: default; }
    .pages {
        width: 100%;
        margin-top: 6px;
        font-weight: 600;
        background: color-mix(in srgb, CanvasText 7%, transparent);
    }
</style>
