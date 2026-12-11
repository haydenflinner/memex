<script lang="ts">
    import { NOTE_H, NOTE_R, NOTE_W, NotePickerModel, type NotePickerProps } from './ui/notepicker.gen.svelte';

    let props: NotePickerProps = $props();
    const m = new NotePickerModel(() => props);
    $effect(() => m.rafEffect());
</script>

<div class="np" role="dialog" aria-label="pick a note">
    <div class="nphead">
        <b>{m.nameOf(props.midi)}</b>
        <span class="npdim">Wicki-Hayden · click a hex to set this note</span>
        <button class="npx" onclick={() => props.onclose()} aria-label="close">×</button>
    </div>
    <svg viewBox="0 0 {NOTE_W} {NOTE_H}" width={NOTE_W} height={NOTE_H}>
        {#each m.hexes as h (h.m + ':' + h.x)}
            {@const g = m.glow(h.m)}
            <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
            <g class="hex" onclick={() => m.pick(h.m)}>
                <polygon
                    points={m.pts(h.x, h.y, NOTE_R - 1.5)}
                    fill={g > 0 ? `hsl(${m.hue(h.m)} 90% ${45 + g * 25}%)` : `hsl(${m.hue(h.m)} 35% ${h.m === props.midi ? 34 : 22}%)`}
                    stroke={h.m === props.midi ? '#fff' : 'hsl(220 20% 12%)'}
                    stroke-width={h.m === props.midi ? 2.5 : 1}
                />
                <text x={h.x} y={h.y + 4} text-anchor="middle">{m.nameOf(h.m)}</text>
            </g>
        {/each}
    </svg>
</div>

<style>
    .np {
        background: #0f172a;
        border: 1px solid #334155;
        border-radius: 10px;
        padding: 8px 10px 10px;
        box-shadow: 0 10px 40px #0008;
        color: #e2e8f0;
        font: 12px system-ui, sans-serif;
    }
    .nphead {
        display: flex;
        align-items: baseline;
        gap: 10px;
        margin-bottom: 4px;
    }
    .nphead b {
        font-size: 16px;
    }
    .npdim {
        color: #94a3b8;
        flex: 1;
    }
    .npx {
        background: none;
        border: 0;
        color: #94a3b8;
        font-size: 18px;
        cursor: pointer;
    }
    svg {
        display: block;
    }
    .hex {
        cursor: pointer;
    }
    text {
        font-size: 9px;
        fill: #f1f5f9;
        pointer-events: none;
        user-select: none;
    }
</style>
