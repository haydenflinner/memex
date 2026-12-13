<script lang="ts">
    // SheetGrid — thin Svelte 5 view over `host/web/memex/ui/SheetGrid.svelte.lina`.
    import { colRowToAddr, colName, fmtVal, isErr } from './sheetfx';
    import { SheetGridModel, type SheetGridProps } from './ui/SheetGrid.gen.svelte';

    let props: SheetGridProps = $props();
    const m = new SheetGridModel(() => props);
    const gridGestures = (node: HTMLElement) => m.gridGestures(node);
    $effect(() => m.effectSyncBar());
    $effect(() => m.effectPointMode());
</script>

{#snippet cellD(c: number, r: number)}
    {@const raw = m.rawAt(c, r)}
    {@const v = m.valAt(c, r)}
    {@const s = m.inSel(c, r)}
    {@const addr = colRowToAddr(c, r)}
    {#if !(m.editing && m.editing.c === c && m.editing.r === r)}
        {@const ico = m.cfIcon(c, r)}
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
            class="cell"
            class:sel={s === 'sel'}
            class:anchor={s === 'anchor'}
            class:err={isErr(v)}
            class:formula={m.isFormula(raw)}
            class:spilled={!props.cells.has(addr) && m.spilled.has(addr)}
            style={m.cellCss(c, r)}
            title={(raw !== '' && m.isFormula(raw) ? raw : isErr(v) ? `${raw} → ${v.e}` : '') + (props.notes?.has(addr) ? `${raw !== '' || isErr(v) ? ' • ' : ''}Note: ${props.notes?.get(addr)}` : '') || undefined}
            onpointerdown={(e) => m.cellDown(e, c, r)}
            onpointerover={() => m.cellOver(c, r)}
            onpointermove={(e) => m.cellEdge(e, c, r)}
            oncontextmenu={(e) => m.ctxOpen(e, c, r)}
            ondblclick={() => m.startEdit(c, r)}
        >{m.mergeRects.cover.has(addr) || ico?.hide ? '' : m.dispAt(c, r)}{#if ico}<span
                class="cfico"
                style:color="#{ico.color}"
            >{ico.g}</span>{/if}{#if props.notes?.has(addr)}<span class="notei"></span>{/if}{#if m.afAt(c, r) !== null}<span
                class="afcaret"
                class:afon={props.af?.rules[c - m.afAt(c, r)!] !== undefined}
                title="filter this column"
                onpointerdown={(e) => { e.stopPropagation(); m.afOpen(e, c); }}
            >▾</span>{/if}</div>
    {/if}
{/snippet}

<div class="sheetgrid" class:filling={m.filling} class:movehint={m.moveHint} use:gridGestures>
    <div class="fx">
        <input
            bind:this={m.nameBox}
            class="namebox"
            value={m.selAddr}
            spellcheck="false"
            title="name box — type A1 or A1:B2 to go (Ctrl+G)"
            onfocus={(e) => (e.target as HTMLInputElement).select()}
            onkeydown={(e) => {
                e.stopPropagation();
                if (e.key === 'Enter') {
                    m.goToBox((e.target as HTMLInputElement).value);
                    (e.target as HTMLInputElement).blur();
                    m.viewport?.focus();
                } else if (e.key === 'Escape') (e.target as HTMLInputElement).blur();
            }}
            onblur={(e) => ((e.target as HTMLInputElement).value = m.selAddr)}
        />
        {#if m.findOpen}
            <input
                bind:this={m.findInput}
                class="findbox"
                bind:value={m.findTxt}
                placeholder="find…"
                spellcheck="false"
                onkeydown={(e) => {
                    e.stopPropagation();
                    if (e.key === 'Enter') {
                        e.preventDefault();
                        m.findNext(e.shiftKey);
                    } else if (e.key === 'Escape') {
                        m.findOpen = false;
                        m.viewport?.focus();
                    }
                }}
            />
            {#if m.findRepOpen}
                <input
                    class="findbox repbox"
                    bind:value={m.findRep}
                    placeholder="replace with…"
                    spellcheck="false"
                    onkeydown={(e) => {
                        e.stopPropagation();
                        if (e.key === 'Enter') {
                            e.preventDefault();
                            m.findReplace(e.shiftKey);
                        } else if (e.key === 'Escape') {
                            m.findOpen = false;
                            m.viewport?.focus();
                        }
                    }}
                />
                <button class="repbtn" title="replace the selected cell, then find next" onclick={() => m.findReplace(false)}>⇄</button>
                <button class="repbtn" title="replace all matches" onclick={() => m.findReplace(true)}>⇄*</button>
            {/if}
        {/if}
        <span class="fxl">fx</span>
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <input
            bind:this={m.barInput}
            class="bar"
            value={m.barVal}
            onfocus={() => (m.barFocused = true)}
            onblur={() => {
                m.barFocused = false;
                m.commit(m.barVal, m.anchor);
            }}
            oninput={(e) => { m.barVal = (e.target as HTMLInputElement).value; if (m.barInput) m.acUpdate(m.barInput, 'bar'); }}
            onkeydown={(e) => {
                if (m.barInput && m.acKey(e, m.barInput, (v) => (m.barVal = v))) { e.stopPropagation(); return; }
                if (e.key === 'Enter') {
                    e.preventDefault();
                    m.commit(m.barVal, m.anchor);
                    m.viewport?.focus();
                } else if (e.key === 'Escape') {
                    m.barVal = m.selRaw;
                    (e.target as HTMLInputElement).blur();
                }
                e.stopPropagation();
            }}
            spellcheck="false"
        />
        {#if m.ac && m.ac.host === 'bar'}
            <!-- formula-fn suggestions under the fx bar -->
            <!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
            <div class="ac acbar" onpointerdown={(e) => e.preventDefault()}>
                {#each m.ac.list as it, i (it.v)}
                    <div class="aci" class:sel={i === m.ac.i} class:nm={!it.fn} onpointerdown={() => m.barInput && m.acAccept(m.barInput, (v) => (m.barVal = v), it)}>{it.v}</div>
                {/each}
            </div>
        {/if}
        <input
            bind:this={m.nameInput}
            class="sheetname"
            value={props.name}
            onchange={(e) => props.onname?.((e.target as HTMLInputElement).value.trim() || props.name)}
            onkeydown={(e) => e.stopPropagation()}
            spellcheck="false"
            title="sheet name — other sheets reach it as 'name!A1'"
        />
        {#if props.onnew}
            <button
                class="pvbtn"
                onclick={m.openPivot}
                disabled={m.sel.c2 - m.sel.c1 < 1}
                title="pivot the selection onto a new sheet"
            >Σ⧗</button>
        {/if}
        {#if props.onexport}
            <button
                class="pvbtn"
                onclick={() => props.onexport?.()}
                title="download workbook as .xlsx"
            >⬇</button>
        {/if}
        {#if m.selStats}
            <span class="selstats" title="average / count / sum of the selection">{m.selStats}</span>
        {/if}
        {#if props.onnew}
            {#if m.pivotUi}
                <!-- svelte-ignore a11y_no_static_element_interactions -->
                <div class="pvpop" onkeydown={(e) => e.stopPropagation()}>
                    {#each m.pRoles as role, i}
                        <label>
                            <span class="pvcol">{colName(m.sel.c1 + i)}</span>
                            <span class="pvhdr">{fmtVal(m.valAt(m.sel.c1 + i, m.sel.r1))}</span>
                            <select bind:value={m.pRoles[i]}>
                                <option value="-">—</option>
                                <option value="r">Rows</option>
                                <option value="c">Columns</option>
                                <option value="v">Values</option>
                            </select>
                        </label>
                    {/each}
                    <label>
                        <span class="pvcol">ƒ</span>
                        <select bind:value={m.pAgg}>
                            {#each m.PV_AGGS as ag (ag)}<option value={ag}>{ag}</option>{/each}
                        </select>
                    </label>
                    <label>
                        <span class="pvcol">∑</span>
                        <select bind:value={m.pTd}>
                            <option value={0}>no totals</option>
                            <option value={1}>grand total</option>
                            <option value={2}>totals + subtotals</option>
                            <option value={-1}>grand total on top</option>
                            <option value={-2}>totals + subtotals on top</option>
                        </select>
                    </label>
                    <label>
                        <span class="pvcol">hdr</span>
                        <select bind:value={m.pHdr}>
                            <option value={1}>auto</option>
                            <option value={3}>yes</option>
                            <option value={0}>no</option>
                            <option value={2}>no — generate</option>
                        </select>
                    </label>
                    <div class="pvgo">
                        <button onclick={() => (m.pivotUi = false)}>cancel</button>
                        <button onclick={m.mkPivot}>pivot</button>
                    </div>
                </div>
            {/if}
        {/if}
    </div>
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="gridwrap" onkeydown={(e) => m.keydown(e)}>
        <div class="corner"></div>
        <div class="colstrip">
            <div class="colin" style:transform="translateX({-m.scrollL}px)">
                {#each m.view.cols as c (c)}
                    <!-- svelte-ignore a11y_no_static_element_interactions -->
                    <div class="colh" class:colsel={c >= m.sel.c1 && c <= m.sel.c2} style:left="{m.colGeom.xs[c]}px" style:width="{m.colGeom.shelf[c]}px" onpointerdown={(e) => m.hdrClick(e, 'col', c)} oncontextmenu={(e) => m.ctxOpen(e, c, 0)}>
                        {colName(c)}
                        {#if props.oncolw}
                            <!-- svelte-ignore a11y_no_static_element_interactions -->
                            <div class="colrsz" onpointerdown={(e) => m.colwStart(e, c)} ondblclick={(e) => { e.stopPropagation(); m.colAutofit(c); }}></div>
                        {/if}
                    </div>
                {/each}
            </div>
        </div>
        <div class="rowstrip">
            <div class="rowin" style:transform="translateY({-m.scrollT}px)">
                {#each m.view.rows as r (r)}
                    <!-- svelte-ignore a11y_no_static_element_interactions -->
                    <div class="rowh" class:rowsel={r >= m.sel.r1 && r <= m.sel.r2} style:top="{m.rowGeom.ys[r]}px" style:height="{m.rowGeom.hs[r]}px" onpointerdown={(e) => m.hdrClick(e, 'row', r)} oncontextmenu={(e) => m.ctxOpen(e, 0, r)}>{r + 1}<!-- svelte-ignore a11y_no_static_element_interactions -->{#if props.onrowh}<div class="rowrsz" onpointerdown={(e) => m.rowhStart(e, r)} ondblclick={(e) => { e.stopPropagation(); props.onrowh?.(r, null); }}></div>{/if}</div>
                {/each}
            </div>
        </div>
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
            bind:this={m.viewport}
            class="viewport"
            role="grid"
            tabindex="0"
            onscroll={() => {
                if (m.viewport) {
                    m.scrollT = m.viewport.scrollTop;
                    m.scrollL = m.viewport.scrollLeft;
                }
            }}
            bind:clientWidth={m.vw}
            bind:clientHeight={m.vh}
            onpointerdown={() => (m.dragging = true)}
            onpointerup={() => { m.dragging = false; m.refIns = null; m.pointDrag = null; }}
            onpointerleave={() => { m.dragging = false; m.refIns = null; m.pointDrag = null; }}
        >
        <div
            class="canvas"
            style:width="{m.colGeom.total}px"
            style:height="{m.rowGeom.total}px"
        >
            {#each m.view.rows as r (r)}
                {#each m.view.cols as c (c)}
                    {@render cellD(c, r)}
                {/each}
            {/each}
            {#each m.mergeRects.rects as mg (mg.c1 + '-' + mg.r1)}
                <!-- svelte-ignore a11y_no_static_element_interactions -->
                <div
                    class="cell merged"
                    style={m.cellCss(mg.c1, mg.r1, mg.c2 - mg.c1 + 1, mg.r2 - mg.r1 + 1)}
                    onpointerdown={(e) => m.cellDown(e, mg.c1, mg.r1)}
                    oncontextmenu={(e) => m.ctxOpen(e, mg.c1, mg.r1)}
                    ondblclick={() => m.startEdit(mg.c1, mg.r1)}
                >{m.dispAt(mg.c1, mg.r1)}</div>
            {/each}
            {#if m.ctxMenu}
                <button type="button" class="ctxback" aria-label="dismiss" onclick={() => (m.ctxMenu = null)} oncontextmenu={(e) => { e.preventDefault(); m.ctxMenu = null; }}></button>
                <div class="ctxmenu" style:left="{m.ctxMenu.x}px" style:top="{m.ctxMenu.y}px">
                    {#if props.onsort}
                        <button onclick={() => m.sortDo(1)}>sort A→Z</button>
                        <button onclick={() => m.sortDo(-1)}>sort Z→A</button>
                    {/if}
                    {#if props.onchart}
                        <button onclick={m.chartDo}>chart columns</button>
                    {/if}
                    {#if props.onwriteall}
                        <button onclick={m.sumDo}>Σ autosum</button>
                    {/if}
                    <button onclick={() => m.pasteSpecial('values')}>paste values</button>
                    <button onclick={() => m.pasteSpecial('transpose')}>paste transpose</button>
                    {#if props.onstyle}
                        {@const waddr = colRowToAddr(m.ctxMenu.c, m.ctxMenu.r)}
                        <div class="ctxfmt">
                            {#each [['gen', null], ['0.00', '0.00'], [',.00', '#,##0.00'], ['0.0%', '0.0%'], ['$0.00', '$#,##0.00'], ['date', 'yyyy-mm-dd']] as [label, code]}
                                <button onclick={() => m.styleDo('fmt', code)}>{label}</button>
                            {/each}
                        </div>
                        <div class="ctxfill">
                            <button title="no fill" onclick={() => m.styleDo('fill', null)}>×</button>
                            {#each ['ffd166', 'fc8a8a', 'a9e5a9', 'a8d8f0', 'd0b8f0', 'f2e4a0'] as hex}
                                <button class="swatch" title="#{hex}" style:background="#{hex}" onclick={() => m.styleDo('fill', hex)}></button>
                            {/each}
                        </div>
                        <div class="ctxfmt">
                            {#each [['▣', 'outline'], ['⊞', 'all'], ['▢', 'none']] as [label, mode]}
                                <button title="{mode} border" onclick={() => m.styleDo('border', mode)}>{label}</button>
                            {/each}
                        </div>
                        <div class="ctxfmt">
                            {#each [['⇤', 'l', 'align left'], ['≡', 'c', 'align center'], ['⇥', 'r', 'align right'], ['×', null, 'auto align']] as [label, mode, tip]}
                                <button title={tip} onclick={() => m.styleDo('align', mode)}>{label}</button>
                            {/each}
                            <button title="wrap text" onclick={() => m.styleDo('wrap', props.wraps?.has(waddr) ? null : 'w')}>{props.wraps?.has(waddr) ? 'unwrap' : 'wrap'}⏎</button>
                        </div>
                        {#if props.onpaint}
                            <button onclick={m.paintCopy}>copy format</button>
                            {#if m.painter}
                                <button onclick={m.paintApply}>paste format</button>
                            {/if}
                        {/if}
                    {/if}
                    {#if props.onfont}
                        <div class="ctxfmt">
                            <button style:font-weight="700" title="bold" onclick={() => m.fontDo({ flag: 'b' })}>B</button>
                            <button style:font-style="italic" title="italic" onclick={() => m.fontDo({ flag: 'i' })}>I</button>
                            <button style:text-decoration="underline" title="underline" onclick={() => m.fontDo({ flag: 'u' })}>U</button>
                            <button style:text-decoration="line-through" title="strikethrough" onclick={() => m.fontDo({ flag: 's' })}>S</button>
                            <button title="clear font" onclick={() => m.fontDo({ clear: true })}>Aa</button>
                        </div>
                        <div class="ctxfill">
                            <button title="default text color" onclick={() => m.fontDo({ color: null })}>×</button>
                            {#each ['1a1a1a', 'c0392b', 'd35400', '27ae60', '2980b9', '8e44ad'] as hex}
                                <button class="swatch" style:background="#{hex}" title="text #{hex}" onclick={() => m.fontDo({ color: hex })}></button>
                            {/each}
                        </div>
                    {/if}
                    {#if props.onmerge}
                        {#if m.ctxMerged}
                            <button onclick={() => m.mergeDo(false)}>unmerge</button>
                        {:else if m.sel.c1 !== m.sel.c2 || m.sel.r1 !== m.sel.r2}
                            <button onclick={() => m.mergeDo(true)}>merge cells</button>
                        {/if}
                    {/if}
                    {#if props.onfreeze}
                        {#if m.fz.rows || m.fz.cols}
                            <button onclick={() => m.freezeDo(0, 0)}>unfreeze panes</button>
                        {/if}
                        {#if m.ctxMenu.r || m.ctxMenu.c}
                            {@const cm = m.ctxMenu}
                            <button onclick={() => m.freezeDo(cm.r, cm.c)}>
                                freeze panes{cm.r ? ` above ${cm.r + 1}` : ''}{cm.c ? ` left of ${colName(cm.c)}` : ''}
                            </button>
                        {/if}
                    {/if}
                    {#if props.onnote}
                        <button onclick={m.noteDo}>{props.notes?.has(colRowToAddr(m.ctxMenu.c, m.ctxMenu.r)) ? 'edit' : 'add'} note…</button>
                    {/if}
                    {#if props.oncf}
                        <button onclick={m.cfDo}>format if…</button>
                        <button onclick={m.cfClear}>clear rules</button>
                    {/if}
                    {#if props.ondv}
                        <button onclick={m.dvDo}>data list…</button>
                        {#if props.onaf}
                            <button onclick={m.afDo}>{props.af ? 'remove filter' : 'filter'}</button>
                        {/if}
                    {/if}
                    {#if props.onhide}
                        <button onclick={() => m.hideDo('row', true)}>hide row {(m.sel.r1 <= m.ctxMenu.r && m.ctxMenu.r <= m.sel.r2) ? `${m.sel.r1 + 1}–${m.sel.r2 + 1}` : m.ctxMenu.r + 1}</button>
                        <button onclick={() => m.hideDo('col', true)}>hide column {(m.sel.c1 <= m.ctxMenu.c && m.ctxMenu.c <= m.sel.c2) ? `${colName(m.sel.c1)}–${colName(m.sel.c2)}` : colName(m.ctxMenu.c)}</button>
                        {#if props.hider?.size}
                            <button onclick={() => m.hideDo('row', false)}>unhide rows</button>
                        {/if}
                        {#if props.hidec?.size}
                            <button onclick={() => m.hideDo('col', false)}>unhide columns</button>
                        {/if}
                    {/if}
                    {#if props.onstruct}
                        <button onclick={() => m.structDo('row', 'ins')}>insert row above</button>
                        <button onclick={() => m.structDo('col', 'ins')}>insert column left</button>
                        <button onclick={() => m.structDo('row', 'del')}>delete row {m.ctxMenu.r + 1}</button>
                        <button onclick={() => m.structDo('col', 'del')}>delete column {colName(m.ctxMenu.c)}</button>
                    {/if}
                </div>
            {/if}
        </div>
        </div>
        {#if m.noteEd}
            <!-- sticky-note editor — commits @note on save/delete -->
            {@const ne = m.noteEd}
            <button type="button" class="ctxback" aria-label="dismiss" onclick={() => (m.noteEd = null)}></button>
            <div class="noted" style:left="{ne.x}px" style:top="{ne.y}px">
                <div class="notehead">{ne.addr}</div>
                <textarea
                    bind:value={ne.v}
                    placeholder="note…"
                    onkeydown={(e) => { if (e.key === 'Escape') m.noteEd = null; }}
                ></textarea>
                <div class="notefoot">
                    <button onclick={() => { props.onnote?.(ne.addr, ne.v.trim() || null); m.noteEd = null; }}>save</button>
                    {#if props.notes?.has(ne.addr)}
                        <button onclick={() => { props.onnote?.(ne.addr, null); m.noteEd = null; }}>delete</button>
                    {/if}
                    <button onclick={() => (m.noteEd = null)}>cancel</button>
                </div>
            </div>
        {/if}
        {#if m.cfEd}
            <!-- conditional-format rule editor — 'cellIs:op|f1~f2|fill|color' -->
            {@const ce = m.cfEd}
            <button type="button" class="ctxback" aria-label="dismiss" onclick={() => (m.cfEd = null)}></button>
            <div class="cfed" style:left="{ce.x}px" style:top="{ce.y}px">
                <div class="notehead">format {colRowToAddr(ce.box.c1, ce.box.r1)}{ce.box.c1 === ce.box.c2 && ce.box.r1 === ce.box.r2 ? '' : `:${colRowToAddr(ce.box.c2, ce.box.r2)}`} if</div>
                <div class="cfrow">
                    <select bind:value={ce.op}>
                        {#each m.CF_OPS as [op, label]}
                            <option value={op}>{label}</option>
                        {/each}
                    </select>
                    <input class="cfv" placeholder="value" bind:value={ce.v1} onkeydown={(e) => { if (e.key === 'Enter') m.cfCommit(); if (e.key === 'Escape') m.cfEd = null; }} />
                    {#if ce.op === 'between' || ce.op === 'notBetween'}
                        <input class="cfv" placeholder="and" bind:value={ce.v2} onkeydown={(e) => { if (e.key === 'Enter') m.cfCommit(); if (e.key === 'Escape') m.cfEd = null; }} />
                    {/if}
                </div>
                <div class="cfrow">
                    <span class="cflabel">fill</span>
                    <button class="swatch" title="no fill" onclick={() => (ce.fill = '')}>×</button>
                    {#each ['ffd166', 'fc8a8a', 'a9e5a9', 'a8d8f0', 'd0b8f0', 'f2e4a0'] as hex}
                        <button class="swatch" class:swon={ce.fill === hex} style:background="#{hex}" title="fill #{hex}" onclick={() => (ce.fill = hex)}></button>
                    {/each}
                </div>
                <div class="cfrow">
                    <span class="cflabel">text</span>
                    <button class="swatch" title="default" onclick={() => (ce.color = '')}>×</button>
                    {#each ['111111', 'c0392b', '2764b0', '1d7a3d', '7d3cbd', '8a6d00'] as hex}
                        <button class="swatch" class:swon={ce.color === hex} style:background="#{hex}" title="text #{hex}" onclick={() => (ce.color = hex)}></button>
                    {/each}
                </div>
                <div class="notefoot">
                    <button onclick={m.cfCommit}>apply</button>
                    <button onclick={() => (m.cfEd = null)}>cancel</button>
                </div>
            </div>
        {/if}
        {#if m.dvPick}
            <!-- option dropdown for a validated cell -->
            {@const dp = m.dvPick}
            <button type="button" class="ctxback" aria-label="dismiss" onclick={() => (m.dvPick = null)}></button>
            <div class="dvpick" style:left="{dp.x}px" style:top="{dp.y}px">
                {#each dp.opts as o}
                    <button type="button" class="dvopt" onclick={() => { props.onwrite(dp.addr, o); m.dvPick = null; }}>{o}</button>
                {/each}
            </div>
        {/if}
        {#if m.dvEd}
            <!-- data-list editor — one option per line -->
            {@const de = m.dvEd}
            <button type="button" class="ctxback" aria-label="dismiss" onclick={() => (m.dvEd = null)}></button>
            <div class="cfed" style:left="{de.x}px" style:top="{de.y}px">
                <div class="notehead">list for {colRowToAddr(de.box.c1, de.box.r1)}{de.box.c1 === de.box.c2 && de.box.r1 === de.box.r2 ? '' : `:${colRowToAddr(de.box.c2, de.box.r2)}`}</div>
                <textarea
                    class="dved"
                    placeholder="one option per line"
                    bind:value={de.v}
                    onkeydown={(e) => { if (e.key === 'Escape') m.dvEd = null; }}
                ></textarea>
                <div class="notefoot">
                    <button onclick={m.dvCommit}>apply</button>
                    {#if m.dvAt(de.box.c1, de.box.r1)}
                        <button onclick={() => { props.ondv?.(de.box, null); m.dvEd = null; }}>delete</button>
                    {/if}
                    <button onclick={() => (m.dvEd = null)}>cancel</button>
                </div>
            </div>
        {/if}
        {#if m.afPick}
            <!-- autofilter checklist for one column -->
            {@const ap = m.afPick}
            <button type="button" class="ctxback" aria-label="dismiss" onclick={() => (m.afPick = null)}></button>
            <div class="dvpick" style:left="{ap.x}px" style:top="{ap.y}px">
                {#if props.onsort}
                    <button type="button" class="dvopt" onclick={() => m.afSort(1)}>sort A→Z</button>
                    <button type="button" class="dvopt" onclick={() => m.afSort(-1)}>sort Z→A</button>
                {/if}
                <div class="afrow afcon">
                    <input
                        class="afctx"
                        placeholder="contains…"
                        value={ap.contains}
                        oninput={(e) => (ap.contains = (e.currentTarget as HTMLInputElement).value)}
                        onkeydown={(e) => { e.stopPropagation(); if (e.key === 'Enter') m.afCommit(); }}
                    />
                </div>
                <div class="dvopt afrow">
                    <input type="checkbox" checked={ap.checked.size === ap.vals.length}
                        onchange={(e) => { ap.checked = (e.currentTarget as HTMLInputElement).checked ? new Set(ap.vals) : new Set(); }} />
                    <span>(select all)</span>
                </div>
                {#each ap.vals as v}
                    <div class="dvopt afrow">
                        <input type="checkbox" checked={ap.checked.has(v)}
                            onchange={(e) => { const s = new Set(ap.checked); (e.currentTarget as HTMLInputElement).checked ? s.add(v) : s.delete(v); ap.checked = s; }} />
                        <span>{v}</span>
                    </div>
                {/each}
                <div class="notefoot">
                    <button onclick={m.afCommit}>apply</button>
                    <button onclick={() => { props.onafcol?.(ap.off, null); m.afPick = null; }}>clear</button>
                </div>
            </div>
        {/if}
        {#if m.fz.rows > 0}
            <!-- frozen top rows: header strip + cells slide with scrollL only -->
            <div class="fzrows" style:height="{m.fzH}px">
                <div class="fzrh">
                    {#each { length: m.fz.rows } as _, r}
                        <!-- svelte-ignore a11y_no_static_element_interactions -->
                        <div class="rowh" class:rowsel={r >= m.sel.r1 && r <= m.sel.r2} style:top="{m.rowGeom.ys[r]}px" style:height="{m.rowGeom.hs[r]}px" onpointerdown={(e) => m.hdrClick(e, 'row', r)} oncontextmenu={(e) => m.ctxOpen(e, 0, r)}>{r + 1}<!-- svelte-ignore a11y_no_static_element_interactions -->{#if props.onrowh}<div class="rowrsz" onpointerdown={(e) => m.rowhStart(e, r)} ondblclick={(e) => { e.stopPropagation(); props.onrowh?.(r, null); }}></div>{/if}</div>
                    {/each}
                </div>
                <div class="fzrc">
                    <div class="fzrin" style:transform="translateX({-m.scrollL}px)">
                        {#each m.view.cols as c (c)}
                            {#if c >= m.fz.cols}
                                {#each { length: m.fz.rows } as _, r}
                                    {@render cellD(c, r)}
                                {/each}
                            {/if}
                        {/each}
                    </div>
                </div>
            </div>
        {/if}
        {#if m.fz.cols > 0}
            <!-- frozen left cols: corner + col headers fixed, rows
                 slide with scrollT only. Covers fzrows' left edge. -->
            <div class="fzcols" style:width="{44 + m.fzW}px">
                <div class="fzcc"></div>
                <div class="fzch">
                    {#each { length: m.fz.cols } as _, c}
                        <!-- svelte-ignore a11y_no_static_element_interactions -->
                        <div class="colh" class:colsel={c >= m.sel.c1 && c <= m.sel.c2} style:left="{m.colGeom.xs[c]}px" style:width="{m.colGeom.shelf[c]}px" onpointerdown={(e) => m.hdrClick(e, 'col', c)} oncontextmenu={(e) => m.ctxOpen(e, c, 0)}>{colName(c)}</div>
                    {/each}
                </div>
                <div class="fzcr">
                    <div class="fzcin" style:transform="translateY({-m.scrollT}px)">
                        {#each m.view.rows as r (r)}
                            {#if r >= m.fz.rows}
                                <!-- svelte-ignore a11y_no_static_element_interactions -->
                                <div class="rowh" class:rowsel={r >= m.sel.r1 && r <= m.sel.r2} style:top="{m.rowGeom.ys[r]}px" style:height="{m.rowGeom.hs[r]}px" onpointerdown={(e) => m.hdrClick(e, 'row', r)} oncontextmenu={(e) => m.ctxOpen(e, 0, r)}>{r + 1}<!-- svelte-ignore a11y_no_static_element_interactions -->{#if props.onrowh}<div class="rowrsz" onpointerdown={(e) => m.rowhStart(e, r)} ondblclick={(e) => { e.stopPropagation(); props.onrowh?.(r, null); }}></div>{/if}</div>
                            {/if}
                        {/each}
                    </div>
                </div>
                <div class="fzcs">
                    <div class="fzcf" style:height="{m.fzH}px">
                        {#each { length: m.fz.rows } as _, r}
                            {#each { length: m.fz.cols } as _, c}
                                {@render cellD(c, r)}
                            {/each}
                        {/each}
                    </div>
                    <div class="fzcscroll" style:transform="translateY({-m.scrollT}px)">
                        {#each m.view.rows as r (r)}
                            {#if r >= m.fz.rows}
                                {#each { length: m.fz.cols } as _, c}
                                    {@render cellD(c, r)}
                                {/each}
                            {/if}
                        {/each}
                    </div>
                </div>
            </div>
        {/if}
        {#if m.editing}
            <input
                bind:this={m.editInput}
                class="cellinput"
                class:dvb={m.dvBad !== null}
                style:left="{44 + m.colGeom.xs[m.editing.c] - (m.editing.c >= m.fz.cols ? m.scrollL : 0)}px"
                style:top="{22 + m.rowGeom.ys[m.editing.r] - (m.editing.r >= m.fz.rows ? m.scrollT : 0)}px"
                style:width="{Math.max(m.colGeom.shelf[m.editing.c], (m.editVal.length + 2) * 8)}px"
                style:height="{m.rowGeom.hs[m.editing.r]}px"
                bind:value={m.editVal}
                onblur={() => m.commit()}
                oninput={() => { m.dvBad = null; if (m.editInput) m.acUpdate(m.editInput, 'cell'); }}
            />
            {#if m.ac && m.ac.host === 'cell'}
                <!-- formula-fn suggestions, Excel style -->
                <!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
                <div
                    class="ac"
                    style:left="{44 + m.colGeom.xs[m.editing.c] - (m.editing.c >= m.fz.cols ? m.scrollL : 0)}px"
                    style:top="{22 + m.rowGeom.ys[m.editing.r] - (m.editing.r >= m.fz.rows ? m.scrollT : 0) + m.rowGeom.hs[m.editing.r]}px"
                    onpointerdown={(e) => e.preventDefault()}
                >
                    {#each m.ac.list as it, i (it.v)}
                        <div class="aci" class:sel={i === m.ac.i} class:nm={!it.fn} onpointerdown={() => m.editInput && m.acAccept(m.editInput, (v) => (m.editVal = v), it)}>{it.v}</div>
                    {/each}
                </div>
            {/if}
        {/if}
        {#if !m.editing}
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <div
                class="fill"
                style:left="{44 + m.colGeom.xs[m.sel.c2 + 1] - (m.sel.c2 + 1 >= m.fz.cols ? m.scrollL : 0) - 4}px"
                style:top="{22 + m.rowGeom.ys[m.sel.r2 + 1] - (m.sel.r2 + 1 >= m.fz.rows ? m.scrollT : 0) - 4}px"
                onpointerdown={m.fillStart}
                ondblclick={m.fillDbl}
                title="drag to fill — double-click fills to the data edge"
            ></div>
        {/if}
        {#if !m.editing && m.dvAt(m.anchor.c, m.anchor.r)}
            <!-- Excel's floating list arrow — click or Alt+↓ opens it -->
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <div
                class="dvbtn"
                style:left="{44 + m.colGeom.xs[m.anchor.c + 1] - (m.anchor.c + 1 >= m.fz.cols ? m.scrollL : 0) - 16}px"
                style:top="{22 + m.rowGeom.ys[m.anchor.r] - (m.anchor.r >= m.fz.rows ? m.scrollT : 0) + 3}px"
                onpointerdown={(e) => { e.stopPropagation(); m.dvOpen(e, m.anchor.c, m.anchor.r); }}
                title="pick from list (Alt+↓)"
            >▾</div>
        {/if}
        {#if m.cutBox}
            <!-- marching-ants marquee over the copied/cut range -->
            <div
                class="clipbox"
                style:left="{44 + m.colGeom.xs[m.cutBox.c1] - (m.cutBox.c1 >= m.fz.cols ? m.scrollL : 0)}px"
                style:top="{22 + m.rowGeom.ys[m.cutBox.r1] - (m.cutBox.r1 >= m.fz.rows ? m.scrollT : 0)}px"
                style:width="{(m.colGeom.xs[m.cutBox.c2 + 1] ?? m.colGeom.total) - m.colGeom.xs[m.cutBox.c1]}px"
                style:height="{(m.rowGeom.ys[m.cutBox.r2 + 1] ?? m.rowGeom.total) - m.rowGeom.ys[m.cutBox.r1]}px"
            ></div>
        {/if}
        {#if m.refBox}
            <!-- dashed marquee over the range being pointed into a formula -->
            <div
                class="clipbox refbox"
                style:left="{44 + m.colGeom.xs[m.refBox.c1] - (m.refBox.c1 >= m.fz.cols ? m.scrollL : 0)}px"
                style:top="{22 + m.rowGeom.ys[m.refBox.r1] - (m.refBox.r1 >= m.fz.rows ? m.scrollT : 0)}px"
                style:width="{(m.colGeom.xs[m.refBox.c2 + 1] ?? m.colGeom.total) - m.colGeom.xs[m.refBox.c1]}px"
                style:height="{(m.rowGeom.ys[m.refBox.r2 + 1] ?? m.rowGeom.total) - m.rowGeom.ys[m.refBox.r1]}px"
            ></div>
        {/if}
        {#if m.moveRect}
            <div
                class="moveto"
                style:left="{44 + m.moveRect.x - (m.moveRect.x >= m.fzW ? m.scrollL : 0)}px"
                style:top="{22 + m.moveRect.y - (m.moveRect.y >= m.fzH ? m.scrollT : 0)}px"
                style:width="{m.moveRect.w}px"
                style:height="{m.moveRect.h}px"
            ></div>
        {/if}
    </div>
    {#if props.tabs && props.tabs.length > 1}
        <!-- Excel's sheet tab strip — every sheet cell on the page -->
        <div class="tabs">
            {#each props.tabs as t (t)}
                <button
                    class="tab"
                    class:active={t === props.name}
                    onpointerdown={(e) => { e.preventDefault(); props.ontab?.(t); }}
                    oncontextmenu={(e) => { if (t === props.name) { e.preventDefault(); m.tabMenu = { x: e.clientX, y: e.clientY }; } }}
                >{t}</button>
            {/each}
            {#if props.onnew}
                <button class="tab tabnew" title="new sheet" onpointerdown={(e) => { e.preventDefault(); props.onnew?.('sheet\n'); }}>+</button>
            {/if}
        </div>
        {#if m.tabMenu}
            <button type="button" class="ctxback" aria-label="dismiss" onclick={() => (m.tabMenu = null)} oncontextmenu={(e) => { e.preventDefault(); m.tabMenu = null; }}></button>
            <div class="ctxmenu tabmenu" style:left="{m.tabMenu.x}px" style:top="{m.tabMenu.y}px">
                <button
                    onclick={() => {
                        m.tabMenu = null;
                        m.nameInput?.focus();
                        m.nameInput?.select();
                    }}
                >rename</button>
                <button disabled={!props.onsheetop} onclick={() => { m.tabMenu = null; props.onsheetop?.('dup'); }}>duplicate</button>
                <button disabled={!props.onsheetop} onclick={() => { m.tabMenu = null; props.onsheetop?.('del'); }}>delete</button>
            </div>
        {/if}
    {/if}
</div>

<style>
    .sheetgrid {
        display: flex;
        flex-direction: column;
        height: 100%;
        min-height: 200px;
        pointer-events: auto;
        background: var(--input, #fff);
        font-family: var(--lit-codefont, ui-monospace, monospace);
        font-size: 11px;
        color: var(--text, #222);
        user-select: none;
    }
    .fx {
        position: relative;
        display: flex;
        align-items: center;
        gap: 6px;
        padding: 3px 6px;
        border-bottom: 1px solid var(--border, #ccc);
        flex: none;
    }
    .namebox {
        min-width: 58px;
        width: 58px;
        color: var(--dim, #888);
        border: 1px solid var(--border, #ccc);
        border-radius: 3px;
        padding: 1px 6px;
        text-align: center;
        font: inherit;
        background: transparent;
    }
    .findbox {
        width: 90px;
        font: inherit;
        border: 1px solid var(--accent, #2563eb);
        border-radius: 3px;
        padding: 1px 6px;
        background: transparent;
        color: inherit;
        outline: none;
    }
    .repbox {
        border-color: var(--border, #ccc);
        width: 110px;
    }
    .repbtn {
        background: transparent;
        border: 1px solid var(--border, #ccc);
        border-radius: 3px;
        color: var(--dim, #888);
        font: inherit;
        padding: 0 5px;
        cursor: pointer;
    }
    .repbtn:hover {
        color: var(--accent, #2563eb);
        border-color: var(--accent, #2563eb);
    }
    .fxl {
        color: var(--accent, #2563eb);
        font-style: italic;
    }
    .bar {
        flex: 1;
        background: transparent;
        border: none;
        color: inherit;
        font: inherit;
        outline: none;
        min-width: 0;
    }
    .sheetname {
        width: 110px;
        background: transparent;
        border: 1px solid transparent;
        border-radius: 3px;
        color: var(--dim, #888);
        font: inherit;
        text-align: right;
    }
    .sheetname:focus {
        border-color: var(--border, #ccc);
        outline: none;
        color: var(--text, #222);
    }
    .pvbtn {
        background: transparent;
        border: 1px solid var(--border, #ccc);
        border-radius: 3px;
        color: var(--dim, #888);
        font: inherit;
        padding: 0 5px;
        cursor: pointer;
    }
    .pvbtn:not(:disabled):hover {
        color: var(--accent, #2563eb);
        border-color: var(--accent, #2563eb);
    }
    .pvbtn:disabled {
        opacity: 0.4;
        cursor: default;
    }
    .pvpop {
        position: absolute;
        right: 6px;
        top: 100%;
        z-index: 30;
        display: flex;
        flex-direction: column;
        gap: 4px;
        padding: 8px;
        background: var(--panel2, #fff);
        border: 1px solid var(--border, #ccc);
        border-radius: 6px;
        box-shadow: 0 4px 16px rgba(0, 0, 0, 0.18);
        min-width: 210px;
    }
    .pvpop label {
        display: flex;
        align-items: center;
        gap: 6px;
    }
    .pvcol {
        width: 22px;
        color: var(--accent, #2563eb);
        text-align: center;
    }
    .pvhdr {
        flex: 1;
        color: var(--faint, #999);
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        max-width: 110px;
    }
    .pvpop select {
        margin-left: auto;
        background: var(--input, #fff);
        color: var(--text, #222);
        border: 1px solid var(--border, #ccc);
        border-radius: 3px;
        font: inherit;
    }
    .pvgo {
        display: flex;
        justify-content: flex-end;
        gap: 6px;
        margin-top: 2px;
    }
    .pvgo button {
        background: var(--input, #fff);
        border: 1px solid var(--border, #ccc);
        border-radius: 3px;
        color: var(--text, #222);
        font: inherit;
        padding: 1px 10px;
        cursor: pointer;
    }
    .pvgo button:last-child {
        color: var(--accent, #2563eb);
        border-color: var(--accent, #2563eb);
    }
    .cfico {
        float: right;
        font-size: 9px;
        line-height: 1;
        padding: 2px 2px 0 0;
    }
    .gridwrap {
        position: relative;
        flex: 1;
        min-height: 0;
    }
    .viewport {
        position: absolute;
        inset: 0;
        padding-top: 22px;
        padding-left: 44px;
        overflow: auto;
        outline: none;
    }
    .canvas {
        position: relative;
    }
    /* header strips: fixed chrome over the scrollport, inner offset
       by the scroll position — one element per visible header */
    .colstrip {
        position: absolute;
        top: 0;
        left: 44px;
        right: 0;
        height: 22px;
        overflow: hidden;
        background: var(--panel, #f4f2ec);
        border-bottom: 1px solid var(--border, #ccc);
        z-index: 8;
        pointer-events: none;
    }
    .rowstrip {
        position: absolute;
        top: 22px;
        left: 0;
        bottom: 0;
        width: 44px;
        overflow: hidden;
        background: var(--panel, #f4f2ec);
        border-right: 1px solid var(--border, #ccc);
        z-index: 8;
        pointer-events: none;
    }
    .corner {
        position: absolute;
        top: 0;
        left: 0;
        width: 44px;
        height: 22px;
        background: var(--panel, #f4f2ec);
        border-right: 1px solid var(--border, #ccc);
        border-bottom: 1px solid var(--border, #ccc);
        z-index: 9;
    }
    .colin,
    .rowin {
        position: relative;
        width: 100%;
        height: 100%;
    }
    .colh,
    .rowh {
        position: absolute;
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--dim, #888);
        box-sizing: border-box;
        border-right: 1px solid var(--border, #ccc);
        border-bottom: 1px solid var(--border, #ccc);
        cursor: pointer;
        user-select: none;
        pointer-events: auto;
    }
    .colh.colsel,
    .rowh.rowsel {
        background: var(--accent-soft, #d8e6f8);
        color: var(--text, #222);
    }
    .rowh {
        left: 0;
        width: 44px;
    }
    .colh {
        top: 0;
        height: 22px;
    }
    .colrsz {
        position: absolute;
        right: -4px;
        top: 0;
        width: 8px;
        height: 100%;
        cursor: col-resize;
        z-index: 3;
        pointer-events: auto;
    }
    .rowrsz {
        position: absolute;
        left: 0;
        right: 0;
        bottom: -4px;
        height: 8px;
        cursor: row-resize;
        z-index: 3;
        pointer-events: auto;
    }
    .cell {
        position: absolute;
        box-sizing: border-box;
        border-right: 1px solid var(--ghost, #e4e4e4);
        border-bottom: 1px solid var(--ghost, #e4e4e4);
        padding: 0 4px;
        line-height: 21px;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
        text-align: left;
        cursor: cell;
    }
    .cell.sel {
        background: color-mix(in srgb, var(--accent, #2563eb) 14%, transparent);
    }
    .sheetgrid.movehint .cell.sel,
    .sheetgrid.movehint .cell.anchor {
        cursor: move;
    }
    /* marching-ants marquee over a copied/cut range */
    .clipbox {
        position: absolute;
        border: 2px dashed var(--accent, #2563eb);
        pointer-events: none;
        z-index: 5;
        box-sizing: border-box;
    }
    /* ghost outline tracking a move-drag */
    .moveto {
        position: absolute;
        border: 2px dashed var(--accent, #2563eb);
        pointer-events: none;
        z-index: 6;
        box-sizing: border-box;
    }
    .cell.anchor {
        outline: 2px solid var(--accent, #2563eb);
        outline-offset: -2px;
        z-index: 2;
    }
    .cell.err {
        color: var(--fail, #c33);
    }
    .cell.formula {
        color: var(--text, #222);
    }
    .cell.spilled {
        color: var(--dim, #888);
    }
    .cell.merged {
        z-index: 1;
        text-align: left;
        /* covers member cells, must be opaque even unfilled */
        background: var(--input, #fff);
        overflow: hidden;
    }
    /* frozen panes: opaque bands over the scrollport. .fzrows slides
       horizontally with the sheet; .fzcols vertically; their overlap
       (top-left) lives inside .fzcols which stacks on top. Cells keep
       pointer events so frozen cells select/edit like normal. */
    .fzrows,
    .fzcols {
        position: absolute;
        overflow: hidden;
        pointer-events: none;
    }
    .fzrows {
        top: 22px;
        left: 0;
        right: 0;
        z-index: 10;
    }
    .fzcols {
        top: 0;
        left: 0;
        bottom: 0;
        z-index: 11;
    }
    .fzrh {
        position: absolute;
        top: 0;
        left: 0;
        bottom: 0;
        width: 44px;
        background: var(--panel, #f4f2ec);
        border-right: 1px solid var(--border, #ccc);
    }
    .fzrc {
        position: absolute;
        top: 0;
        left: 44px;
        right: 0;
        bottom: 0;
        overflow: hidden;
        background: var(--input, #fff);
        border-bottom: 1px solid var(--dim, #888);
    }
    .fzrin,
    .fzcin {
        position: relative;
        width: 100%;
        height: 100%;
    }
    .fzcc {
        position: absolute;
        top: 0;
        left: 0;
        width: 44px;
        height: 22px;
        background: var(--panel, #f4f2ec);
        border-right: 1px solid var(--border, #ccc);
        border-bottom: 1px solid var(--border, #ccc);
        z-index: 2;
    }
    .fzch {
        position: absolute;
        top: 0;
        left: 44px;
        right: 0;
        height: 22px;
        overflow: hidden;
        background: var(--panel, #f4f2ec);
        border-bottom: 1px solid var(--border, #ccc);
    }
    .fzcr {
        position: absolute;
        top: 22px;
        left: 0;
        bottom: 0;
        width: 44px;
        overflow: hidden;
        background: var(--panel, #f4f2ec);
        border-right: 1px solid var(--border, #ccc);
    }
    .fzcs {
        position: absolute;
        top: 22px;
        left: 44px;
        right: 0;
        bottom: 0;
        overflow: hidden;
        background: var(--input, #fff);
        border-right: 1px solid var(--dim, #888);
    }
    .fzcf {
        position: absolute;
        top: 0;
        left: 0;
        right: 0;
        overflow: hidden;
        border-bottom: 1px solid var(--dim, #888);
    }
    .fzcscroll {
        position: absolute;
        top: 0;
        left: 0;
        right: 0;
        bottom: 0;
    }
    .fzrows .cell,
    .fzcols .cell {
        pointer-events: auto;
        background: var(--input, #fff);
    }
    .fzrows .cell.sel,
    .fzcols .cell.sel {
        background: color-mix(in srgb, var(--accent, #2563eb) 14%, var(--input, #fff));
    }
    .cellinput {
        position: absolute;
        z-index: 20;
        background: var(--input, #fff);
        color: var(--text, #222);
        border: 2px solid var(--accent, #2563eb);
        font: inherit;
        padding: 0 3px;
        outline: none;
    }
    .ac {
        position: absolute;
        z-index: 30;
        min-width: 140px;
        background: var(--input, #fff);
        color: var(--text, #222);
        border: 1px solid var(--border, #ccc);
        box-shadow: 0 4px 12px #0003;
        font: inherit;
        font-size: 12px;
        user-select: none;
    }
    .acbar {
        position: absolute;
        top: 100%;
        left: 170px;
    }
    .aci {
        padding: 2px 8px;
        cursor: default;
        font-family: ui-monospace, monospace;
    }
    .aci.nm {
        font-style: italic;
        opacity: 0.85;
    }
    .aci.sel {
        background: var(--accent, #2563eb);
        color: var(--input, #fff);
    }
    .selstats {
        margin-left: auto;
        font-size: 11px;
        color: var(--dim, #666);
        white-space: pre;
        user-select: none;
    }
    .tabs {
        display: flex;
        flex: none;
        overflow-x: auto;
        border-top: 1px solid var(--border, #ccc);
        background: var(--panel, #f5f5f5);
    }
    .tab {
        border: none;
        border-right: 1px solid var(--border, #ccc);
        background: transparent;
        color: var(--dim, #666);
        font: inherit;
        font-size: 11px;
        padding: 3px 10px;
        cursor: pointer;
        white-space: nowrap;
    }
    .tab.active {
        background: var(--input, #fff);
        color: var(--accent, #2563eb);
        font-weight: 600;
        box-shadow: inset 0 -2px 0 var(--accent, #2563eb);
    }
    .tab:hover:not(.active) {
        color: var(--text, #222);
    }
    .tabnew {
        font-weight: 700;
        padding: 3px 8px;
    }
    .tabmenu {
        transform: translateY(-100%);
        min-width: 110px;
    }
    .fill {
        position: absolute;
        width: 8px;
        height: 8px;
        z-index: 20;
        background: var(--accent, #2563eb);
        border: 1px solid var(--input, #fff);
        cursor: crosshair;
    }
    .colh,
    .rowh {
        position: absolute;
        background: var(--panel, #f4f2ec);
        color: var(--dim, #888);
        display: flex;
        align-items: center;
        justify-content: center;
        border-right: 1px solid var(--border, #ccc);
        border-bottom: 1px solid var(--border, #ccc);
        box-sizing: border-box;
    }
    .colh {
        top: 0;
        height: 22px;
    }
    .rowh {
        left: 0;
        width: 44px;
    }
    .corner {
        position: sticky;
        top: 0;
        left: 0;
        width: 44px;
        height: 22px;
        margin-top: -22px;
        background: var(--panel, #f4f2ec);
        z-index: 5;
        border-right: 1px solid var(--border, #ccc);
        border-bottom: 1px solid var(--border, #ccc);
        pointer-events: none;
    }

    .ctxback {
        position: fixed;
        inset: 0;
        z-index: 40;
        border: 0;
        padding: 0;
        background: none;
        cursor: default;
    }
    .ctxmenu {
        position: fixed;
        z-index: 41;
        display: flex;
        flex-direction: column;
        min-width: 150px;
        background: var(--panel, #f4f2ec);
        border: 1px solid var(--border, #ccc);
        box-shadow: 0 4px 14px rgba(0, 0, 0, 0.25);
    }
    .ctxmenu button {
        all: unset;
        padding: 5px 12px;
        font: inherit;
        font-size: 12px;
        cursor: pointer;
    }
    .ctxmenu button:hover {
        background: var(--accent-soft, #dfe7ee);
    }
    .ctxfmt,
    .ctxfill {
        display: grid;
        grid-template-columns: repeat(3, 1fr);
        border-top: 1px solid var(--border, #ddd);
        padding: 4px 6px;
        gap: 2px;
    }
    .ctxfmt button,
    .ctxfill button {
        padding: 3px 4px;
        font-size: 11px;
        text-align: center;
    }
    .ctxfill {
        grid-template-columns: repeat(7, 1fr);
    }
    .ctxfill .swatch {
        height: 14px;
        width: 16px;
        padding: 0;
        border: 1px solid rgba(0, 0, 0, 0.2);
        border-radius: 2px;
    }
    /* sticky-note corner marker (Excel's red triangle) */
    .notei {
        position: absolute;
        top: 0;
        right: 0;
        width: 0;
        height: 0;
        border-left: 6px solid transparent;
        border-top: 6px solid #e05a3a;
    }
    .noted {
        position: fixed;
        z-index: 42;
        display: flex;
        flex-direction: column;
        width: 220px;
        background: #fff8c4;
        border: 1px solid #d8c96a;
        border-radius: 4px;
        box-shadow: 0 4px 14px rgba(0, 0, 0, 0.2);
        padding: 6px;
        gap: 4px;
    }
    .notehead {
        font-size: 10px;
        color: #8a7d3a;
        font-weight: 600;
    }
    .noted textarea {
        font: inherit;
        font-size: 11px;
        height: 64px;
        resize: none;
        border: 1px solid #d8c96a;
        border-radius: 3px;
        background: #fffdf0;
        padding: 4px;
        outline: none;
    }
    .notefoot {
        display: flex;
        gap: 4px;
        justify-content: flex-end;
    }
    .notefoot button {
        font: inherit;
        font-size: 10px;
        border: 1px solid #c9b95c;
        border-radius: 3px;
        background: #fff3a8;
        padding: 2px 8px;
        cursor: pointer;
    }
    /* conditional-format editor, panel chrome mirrors .ctxmenu */
    .cfed {
        position: fixed;
        z-index: 42;
        display: flex;
        flex-direction: column;
        gap: 5px;
        background: var(--panel, #f4f2ec);
        border: 1px solid var(--border, #ccc);
        border-radius: 6px;
        box-shadow: 0 6px 18px rgba(0, 0, 0, 0.18);
        padding: 8px;
        min-width: 220px;
    }
    .cfrow {
        display: flex;
        align-items: center;
        gap: 4px;
    }
    .cfrow select,
    .cfrow input {
        font: inherit;
        font-size: 11px;
    }
    .cfrow .cfv {
        width: 64px;
        border: 1px solid var(--border, #ccc);
        border-radius: 3px;
        padding: 2px 4px;
        outline: none;
    }
    .cflabel {
        font-size: 10px;
        color: var(--dim, #888);
        width: 24px;
    }
    .cfed .swatch {
        width: 14px;
        height: 14px;
        border-radius: 3px;
        border: 1px solid var(--border, #ccc);
        cursor: pointer;
        padding: 0;
        font-size: 10px;
        line-height: 1;
        background: var(--panel, #fff);
    }
    .cfed .swon {
        outline: 2px solid var(--accent, #2563eb);
        outline-offset: 1px;
    }
    .cfed .notefoot button {
        border-color: var(--border, #ccc);
        background: var(--input, #fff);
    }
    /* data-validation: floating pick arrow + option dropdown */
    .dvbtn {
        position: absolute;
        width: 14px;
        height: 14px;
        line-height: 13px;
        text-align: center;
        font-size: 9px;
        color: var(--accent, #2563eb);
        background: var(--input, #fff);
        border: 1px solid var(--border, #ccc);
        border-radius: 2px;
        cursor: pointer;
        z-index: 5;
        user-select: none;
    }
    .dvpick {
        position: fixed;
        z-index: 43;
        min-width: 80px;
        max-height: 160px;
        overflow-y: auto;
        background: var(--input, #fff);
        border: 1px solid var(--border, #ccc);
        border-radius: 4px;
        box-shadow: 0 4px 14px rgba(0, 0, 0, 0.18);
        font-size: 11px;
    }
    .afcaret {
        position: absolute;
        right: 1px;
        top: 50%;
        transform: translateY(-50%);
        font-size: 9px;
        color: var(--dim, #888);
        cursor: pointer;
        padding: 0 2px;
        z-index: 3;
    }
    .afcaret:hover {
        color: var(--text, #222);
    }
    .afcaret.afon {
        color: var(--accent, #2563eb);
    }
    .afrow {
        display: flex;
        align-items: center;
        gap: 6px;
    }
    .afrow input {
        margin: 0;
    }
    .afcon {
        padding: 4px 10px;
        border-bottom: 1px solid var(--border, #eee);
    }
    .afctx {
        width: 100%;
        border: 1px solid var(--border, #ccc);
        border-radius: 3px;
        font-size: 11px;
        padding: 2px 5px;
        background: var(--input, #fff);
        color: var(--text, #222);
    }
    .dvpick .notefoot {
        padding: 4px 10px;
        display: flex;
        gap: 6px;
    }
    .dvopt {
        display: block;
        width: 100%;
        text-align: left;
        border: 0;
        background: none;
        font: inherit;
        color: inherit;
        padding: 3px 10px;
        cursor: pointer;
        white-space: nowrap;
    }
    .dvopt:hover {
        background: var(--accent-soft, #d8e6f8);
    }
    .cfed .dved {
        font: inherit;
        font-size: 11px;
        height: 72px;
        resize: none;
        border: 1px solid var(--border, #ccc);
        border-radius: 3px;
        background: var(--input, #fff);
        padding: 4px;
        outline: none;
    }
    .cellinput.dvb {
        outline: 2px solid #c0392b;
        outline-offset: -2px;
    }
</style>
