<script lang="ts">
    import { onMount } from 'svelte';
    import { LETTER_NOTE_LIMIT, LETTER_SUBJECT_LIMIT } from './letter';
    import { LetterComposerModel, type LetterComposerProps } from './ui/lettercomposer.gen.svelte';

    let props: LetterComposerProps = $props();
    const m = new LetterComposerModel(() => props);
    onMount(() => m.mount());
</script>

<section class="letter" aria-label="Write a letter">
    <div class="heading">
        <h3>Write a letter</h3>
        <p>To <strong>{props.recipient}</strong> · Delivered to their Nina inbox</p>
    </div>
    <label>
        <span>Subject <small>(optional)</small></span>
        <input data-glyph-ctx="title" bind:this={m.subjectInput} bind:value={m.subject} maxlength={LETTER_SUBJECT_LIMIT} disabled={m.sending} />
    </label>
    <label>
        <span>Letter</span>
        <textarea data-glyph-ctx="chat" bind:value={m.body} rows={8} maxlength={LETTER_NOTE_LIMIT} disabled={m.sending}></textarea>
    </label>
    {#if m.tooLong}<p class="error" role="alert">Shorten your letter by {m.text.length - LETTER_NOTE_LIMIT} characters to fit in a Nina note.</p>{/if}
    {#if m.error}<p class="error" role="alert">Couldn’t send the letter: {m.error}</p>{/if}
    <div class="actions">
        <button type="button" class="cancel" disabled={m.sending} onclick={() => props.onClose(false)}>Cancel</button>
        <button type="button" class="send onaccent" disabled={m.sending || !m.text || m.tooLong} onclick={() => void m.send()}>
            {m.sending ? 'Sending…' : 'Send letter'}
        </button>
    </div>
</section>

<style>
    .letter {
        display: grid;
        gap: 14px;
    }
    h3 {
        margin: 0;
        font-size: 18px;
    }
    p {
        margin: 3px 0 0;
        color: var(--dim);
    }
    label {
        display: grid;
        gap: 5px;
        font-weight: 600;
    }
    small {
        color: var(--dim);
        font-size: inherit;
        font-weight: 400;
    }
    input, textarea {
        box-sizing: border-box;
        width: 100%;
        min-width: 0;
        padding: 9px 11px;
        border: 1px solid var(--border);
        border-radius: 8px;
        background: var(--panel2);
        color: inherit;
        font: 400 14px/1.5 system-ui, sans-serif;
    }
    textarea {
        resize: vertical;
    }
    input:focus-visible, textarea:focus-visible {
        outline: 2px solid var(--focus);
        outline-offset: 2px;
    }
    .actions {
        display: flex;
        flex-wrap: wrap;
        justify-content: flex-end;
        gap: 8px;
    }
    button {
        min-height: 44px;
        padding: 0 14px;
        border: 1px solid var(--border);
        border-radius: 8px;
        background: transparent;
        color: inherit;
        font: inherit;
        cursor: pointer;
    }
    .send {
        background: var(--accent-fill);
        color: var(--on-accent);
        border-color: transparent;
    }
    button:disabled {
        opacity: 0.55;
        cursor: default;
    }
    .error {
        color: var(--fail-text);
    }
</style>
