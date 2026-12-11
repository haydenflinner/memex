<script lang="ts">
    import MessageComposer from './MessageComposer.svelte';
    import { noteDrafts } from './note-draft';
    import { NoteComposerModel, type NoteComposerProps } from './ui/notecomposer.gen.svelte';

    let props: NoteComposerProps = $props();
    const m = new NoteComposerModel(() => props);
</script>

<div class="note-composer">
    <MessageComposer
        bind:value={() => noteDrafts.get(m.key), (text) => noteDrafts.set(m.key, text)}
        bind:picture={() => noteDrafts.picture(m.key), (file) => noteDrafts.setPicture(m.key, file)}
        pictures
        rows={props.rows ?? 1}
        placeholder={props.placeholder}
        canSend={!(props.busy ?? false) && noteDrafts.canSend(m.key)}
        onSend={() => void m.send()}
    />
    {#if m.sendError}<p class="error" role="alert">{m.sendError}</p>{/if}
</div>

<style>
    .note-composer { min-width: 0; }
    .error { margin: 4px 0 0; }
</style>
