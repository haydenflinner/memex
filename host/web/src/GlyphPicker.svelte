<script lang="ts">
    // Uniform Slack-style :colon autocomplete picker for chats, messages,
    // letters, and page/item titles. Attaches via delegated listeners to any
    // `<input>` or `<textarea>` marked with `data-glyph-ctx="chat" | "title"`.
    // Zero duplication across composers and zero static imports into editor-cm.
    // r[impl app.glyph-picker]
    import { onMount } from 'svelte';
    import type { ColonTrigger, GlyphHit } from './glyph-catalog.gen.ts';

    type GlyphMods = {
        cat: typeof import('./glyph-catalog.gen.ts');
        svg: typeof import('./glyph-svg.gen.ts');
    };

    let mods = $state<GlyphMods | null>(null);
    let modsLoading: Promise<GlyphMods> | null = null;

    function loadMods(): Promise<GlyphMods> {
        if (mods) return Promise.resolve(mods);
        if (!modsLoading) {
            modsLoading = Promise.all([
                import('./glyph-catalog.gen.ts'),
                import('./glyph-svg.gen.ts'),
            ]).then(([cat, svg]) => {
                mods = { cat, svg };
                return mods;
            });
        }
        return modsLoading;
    }

    let open = $state(false);
    let hits = $state<GlyphHit[]>([]);
    let activeIdx = $state(0);
    let leftPx = $state(8);
    let topPx = $state(8);
    let queryLabel = $state('');
    let activeEl: HTMLInputElement | HTMLTextAreaElement | null = null;
    let activeTrig: ColonTrigger | null = null;

    const PICKER_W = 300;
    const PICKER_H = 260;

    function targetOf(node: EventTarget | null): HTMLInputElement | HTMLTextAreaElement | null {
        if (!(node instanceof HTMLInputElement || node instanceof HTMLTextAreaElement)) return null;
        const ctx = node.dataset.glyphCtx;
        if (ctx !== 'chat' && ctx !== 'title') return null;
        return node;
    }

    function close(): void {
        open = false;
        hits = [];
        activeIdx = 0;
        activeTrig = null;
    }

    function place(el: HTMLInputElement | HTMLTextAreaElement): void {
        if (!mods) return;
        const r = el.getBoundingClientRect();
        const w = Math.min(PICKER_W, Math.max(220, window.innerWidth - 16));
        const pos = mods.cat.clampPickerPos(r.left, r.top, r.height, w, PICKER_H, window.innerWidth, window.innerHeight, 8);
        leftPx = pos.left;
        topPx = pos.top;
    }

    function refresh(el: HTMLInputElement | HTMLTextAreaElement): void {
        const sel = el.selectionStart;
        if (sel == null || el.selectionEnd !== sel) {
            close();
            return;
        }
        if (!el.value.slice(0, sel).includes(':')) {
            close();
            return;
        }
        if (!mods) {
            void loadMods().then(() => {
                if (document.activeElement === el) refresh(el);
            });
            return;
        }
        const ctx = el.dataset.glyphCtx === 'title' ? 'title' : 'chat';
        const charCur = mods.cat.utf16ToCharIdx(el.value, sel);
        const trig = mods.cat.detectColonTrigger(el.value, charCur, ctx, 1);
        if (!trig) {
            close();
            return;
        }
        const found = mods.cat.searchGlyphs(trig.query, ctx, 12);
        if (!found.length) {
            close();
            return;
        }
        activeEl = el;
        activeTrig = trig;
        queryLabel = trig.query;
        hits = found;
        activeIdx = Math.min(activeIdx, found.length - 1);
        place(el);
        open = true;
    }

    function choose(hit: GlyphHit): void {
        const el = activeEl;
        const trig = activeTrig;
        if (!el || !trig || !mods) {
            close();
            return;
        }
        const fromU16 = mods.cat.charIdxToUtf16(el.value, trig.start);
        const toU16 = mods.cat.charIdxToUtf16(el.value, trig.end);
        const nextText = mods.cat.applyColonReplacement(el.value, trig, hit.glyph);
        if (typeof el.setRangeText === 'function') {
            el.setRangeText(hit.glyph, fromU16, toU16, 'end');
        } else {
            el.value = nextText;
        }
        const nextCur = fromU16 + hit.glyph.length;
        el.setSelectionRange(nextCur, nextCur);
        el.dispatchEvent(new Event('input', { bubbles: true }));
        el.focus();
        close();
    }

    function onInput(e: Event): void {
        const el = targetOf(e.target);
        if (!el) return;
        refresh(el);
    }

    function onClick(e: Event): void {
        const el = targetOf(e.target);
        if (el) {
            refresh(el);
            return;
        }
        if (open && e.target instanceof Element && !e.target.closest('.gv-picker')) {
            close();
        }
    }

    function onFocusOut(e: FocusEvent): void {
        if (!open) return;
        const next = e.relatedTarget;
        if (next instanceof Element && next.closest('.gv-picker')) return;
        if (targetOf(e.target)) close();
    }

    function onKeyDown(e: KeyboardEvent): void {
        if (!open) return;
        const el = targetOf(e.target);
        if (!el || el !== activeEl) return;
        if (e.key === 'ArrowDown') {
            e.preventDefault();
            e.stopPropagation();
            activeIdx = (activeIdx + 1) % hits.length;
            return;
        }
        if (e.key === 'ArrowUp') {
            e.preventDefault();
            e.stopPropagation();
            activeIdx = (activeIdx - 1 + hits.length) % hits.length;
            return;
        }
        if (e.key === 'Enter' || e.key === 'Tab') {
            const pick = hits[activeIdx];
            if (pick) {
                e.preventDefault();
                e.stopPropagation();
                choose(pick);
            }
            return;
        }
        if (e.key === 'Escape') {
            e.preventDefault();
            e.stopPropagation();
            close();
        }
    }

    function onResize(): void {
        if (open && activeEl) place(activeEl);
    }

    onMount(() => {
        document.addEventListener('input', onInput, true);
        document.addEventListener('click', onClick, true);
        document.addEventListener('focusout', onFocusOut, true);
        window.addEventListener('keydown', onKeyDown, true);
        window.addEventListener('resize', onResize);
        return () => {
            document.removeEventListener('input', onInput, true);
            document.removeEventListener('click', onClick, true);
            document.removeEventListener('focusout', onFocusOut, true);
            window.removeEventListener('keydown', onKeyDown, true);
            window.removeEventListener('resize', onResize);
        };
    });
</script>

{#if open && hits.length}
    <div
        class="gv-picker"
        role="listbox"
        aria-label="Emoji and glyph suggestions"
        data-testid="glyph-picker"
        style:left="{leftPx}px"
        style:top="{topPx}px"
    >
        <div class="gv-picker-head">
            <span>:{queryLabel}</span>
            <span>↑↓ · Enter · Esc</span>
        </div>
        {#each hits as hit, i (hit.shortcode + ':' + hit.word)}
            <button
                type="button"
                class="gv-picker-item"
                class:active={i === activeIdx}
                role="option"
                aria-selected={i === activeIdx}
                data-shortcode={hit.shortcode}
                data-glyph={hit.glyph}
                onpointerdown={(e) => {
                    e.preventDefault();
                    choose(hit);
                }}
            >
                <span class="gv-picker-glyph" aria-hidden="true">
                    {#if hit.svg_id && mods}
                        {@html mods.svg.glyphSvgMarkup(hit.svg_id, 18)}
                    {:else}
                        {hit.glyph}
                    {/if}
                </span>
                <span class="gv-picker-code">:{hit.shortcode}:</span>
                {#if hit.is_code}
                    <span class="gv-picker-badge">{hit.word}</span>
                {/if}
                <span class="gv-picker-meta">{hit.summary}</span>
            </button>
        {/each}
    </div>
{/if}
