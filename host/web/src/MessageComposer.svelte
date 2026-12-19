<script lang="ts">
    import { NOTE_PICTURE_TYPES } from './note-picture';
    import { MessageComposerModel } from './ui/messagecomposer.gen.svelte';

    let {
        value = $bindable(''),
        picture = $bindable<File | undefined>(),
        pictures = false,
        placeholder,
        rows = 1,
        canSend = true,
        onSend,
        onkeydown,
    }: {
        value?: string;
        picture?: File;
        pictures?: boolean;
        placeholder: string;
        rows?: number;
        canSend?: boolean;
        onSend: () => void;
        onkeydown?: (event: KeyboardEvent) => void;
    } = $props();

    const m = new MessageComposerModel(() => ({
        value,
        picture,
        pictures,
        canSend,
        onSend,
        onkeydown,
        setPicture: (f) => {
            picture = f;
        },
    }));
    $effect(() => m.previewEffect());
</script>

{#if pictures && picture && m.preview}
    <div class="picture-preview">
        <img src={m.preview} alt="Attachment preview" onerror={() => m.clearPicture('This picture could not be opened.')} />
        <button class="remove" type="button" aria-label="Remove picture" onclick={() => m.clearPicture('')}>×</button>
    </div>
{/if}
{#if pictures && m.pictureError}<p class="picture-error" role="alert">{m.pictureError}</p>{/if}
<div class="composer" class:with-picture-picker={pictures}>
    {#if pictures}
        <input bind:this={m.picker} type="file" hidden accept={NOTE_PICTURE_TYPES.join(',')} onchange={(event) => {
            m.pick(event.currentTarget.files?.[0]);
            event.currentTarget.value = '';
        }} />
        <button class="attach" type="button" aria-label="Attach picture" title="Attach picture" onclick={() => m.picker?.click()}>
            <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <rect x="3" y="3" width="18" height="18" rx="3" />
                <path d="m3 16 5-5 4 4 3-3 6 6M16 8h.01" />
            </svg>
        </button>
    {/if}
    <textarea {rows} data-glyph-ctx="chat" bind:value {placeholder} aria-label={placeholder} maxlength="4000" onkeydown={(e) => m.key(e)} onpaste={(e) => m.paste(e)} ondragover={(e) => m.dragover(e)} ondrop={(e) => m.drop(e)}></textarea>
    <button class="send" type="button" aria-label="Send message" title="Send message" disabled={m.disabled} onclick={onSend}>
        <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M12 19V5m-6 6 6-6 6 6" />
        </svg>
    </button>
</div>

<style>
    .composer {
        display: grid;
        position: relative;
        min-width: 0;
        --send-size: 32px;
        --send-inset: 6px;
    }
    .with-picture-picker { grid-template-columns: auto minmax(0, 1fr); gap: 8px; align-items: end; }
    textarea {
        box-sizing: border-box;
        width: 100%;
        min-width: 0;
        min-height: calc(var(--send-size) + 2 * var(--send-inset));
        max-height: 120px;
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 14px;
        padding: 11px calc(var(--send-size) + 2 * var(--send-inset) + 2px) 11px 12px;
        resize: none;
        field-sizing: content;
        background: var(--panel2, #fff);
        color: inherit;
        font: inherit;
    }
    textarea::placeholder {
        color: var(--dim, #545a64);
    }
    textarea:focus-visible,
    button:focus-visible {
        outline: 2px solid var(--focus, #2b4f9e);
        outline-offset: 2px;
    }
    .send, .attach, .remove {
        display: grid;
        place-items: center;
        padding: 0;
        border: 0;
        border-radius: 10px;
        cursor: pointer;
    }
    .send {
        position: absolute;
        inset-inline-end: var(--send-inset);
        inset-block-end: var(--send-inset);
        width: var(--send-size);
        height: var(--send-size);
        background: var(--accent-fill, #2b4f9e);
        color: var(--on-accent, #fff);
    }
    .send:hover:not(:disabled),
    .send:active:not(:disabled) {
        background: var(--accent-hi, #203c7a);
    }
    .send:disabled {
        background: var(--input, #e9ebef);
        color: var(--dim, #545a64);
        cursor: default;
    }
    .attach, .remove {
        width: 44px;
        height: 44px;
        background: var(--input, #e9ebef);
        color: var(--dim, #545a64);
    }
    .attach:hover, .remove:hover { color: var(--focus, #2b4f9e); }
    .remove { font-size: 24px; align-self: flex-start; }
    .picture-preview { display: flex; gap: 8px; margin: 6px 0; }
    .picture-preview img { max-width: min(75%, 160px); max-height: 100px; object-fit: contain; border-radius: 8px; }
    .picture-error { margin: 4px 0; }
    @media (max-width: 600px), (pointer: coarse) {
        .composer {
            --send-size: 44px;
            --send-inset: 0px;
            grid-template-columns: minmax(0, 1fr) auto;
            align-items: end;
            gap: 8px;
        }
        .with-picture-picker { grid-template-columns: auto minmax(0, 1fr) auto; }
        textarea {
            padding: 10px 12px;
            font-size: 16px;
        }
        .send {
            position: static;
            border-radius: 14px;
        }
    }
</style>
