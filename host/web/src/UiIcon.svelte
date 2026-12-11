<script lang="ts">
    import { UI_ICON_PATHS, type UiIconName } from './ui-icons';

    let { name, path, size = 16, filled = false }: ({ name: UiIconName; path?: never } | { name?: never; path: string }) & { size?: number; filled?: boolean } = $props();
</script>

<svg
    aria-hidden="true" width={size} height={size} viewBox="0 0 24 24" fill={filled ? 'currentColor' : 'none'}
    stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"
>
    <path d={name ? UI_ICON_PATHS[name] : path} />
</svg>

<style>
    svg {
        flex: none;
        vertical-align: -0.14em;
    }
</style>
