<script lang="ts">
    // The `bot` kind's registered host face (ICardFace@1 `structured`):
    // the chip the App.svelte branch drew — an ambient program's home
    // and handle, its state named by botNote (edit mode shows source).
    import type { PageCard } from './page';
    import { botNote } from './app/bots';

    let { card }: { card: PageCard } = $props();
</script>

<div
    class="botchip"
    class:boterr={botNote(card.id) !== 'bot'}
    title="ambient bot — a Mimas program always running on this page (edit mode to change it)"
>
    ✳︎ {botNote(card.id)}
</div>
