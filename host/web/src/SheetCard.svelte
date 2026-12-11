<script lang="ts">
    // Lazy-mounted spreadsheet card shell: keeps SheetGrid, sheetkit, sheetfx,
    // and app/sheet completely out of the initial boot closure on non-sheet pages.
    import type { PageCard } from './page';
    import SheetGrid from './SheetGrid.svelte';
    import {
        sheetCells, sheetFills, sheetFmts, sheetBorders, sheetMerges, sheetCf,
        sheetColW, sheetNameOf, sheetFonts, sheetAligns, sheetWraps, sheetDv,
        sheetAf, sheetFreeze, sheetRowH, sheetHideRows, sheetHideCols,
        sheetNotes, sheetNames, type SheetEval,
    } from './sheetkit';
    import {
        sheetWrite, sheetStruct, sheetSortRange, sheetAfRegion, sheetAfCol,
        sheetDvRange, sheetCfRange, sheetStyleRange, sheetPaintRange,
        sheetFontRange, sheetHideRange, sheetNote, sheetColWidth,
        sheetRowHeight, sheetFreezeRange, sheetDName, sheetMergeRange,
        sheetChart, sheetRename, sheetSpawn, exportBook,
    } from './app/sheet';
    import { sheetTabOp, sheetTabGo } from './app/sheettabs';
    import { doUndo, doRedo } from './app/undo';

    let {
        card,
        ev,
        tabs,
    }: {
        card: PageCard;
        ev: SheetEval;
        tabs: string[];
    } = $props();
</script>

<SheetGrid
    name={sheetNameOf(card.text)}
    cells={sheetCells(card.text)}
    fills={sheetFills(card.text)}
    fmts={sheetFmts(card.text)}
    borders={sheetBorders(card.text)}
    merges={sheetMerges(card.text)}
    cf={sheetCf(card.text)}
    {ev}
    onwrite={(addr, raw) => sheetWrite(card.id, [[addr, raw]])}
    onwriteall={(edits) => sheetWrite(card.id, edits)}
    onname={(n) => sheetRename(card.id, n)}
    onnew={(text) => sheetSpawn(card.id, text)}
    onexport={exportBook}
    onstruct={(axis, kind, at) => sheetStruct(card.id, axis, kind, at)}
    onsort={(range, keys, dir) => sheetSortRange(card.id, range, keys, dir)}
    onstyle={(range, field, value) => sheetStyleRange(card.id, range, field, value)}
    onpaint={(range, style) => sheetPaintRange(card.id, range, style)}
    fonts={sheetFonts(card.text)}
    onfont={(range, op) => sheetFontRange(card.id, range, op)}
    aligns={sheetAligns(card.text)}
    wraps={sheetWraps(card.text)}
    onmerge={(range, on) => sheetMergeRange(card.id, range, on)}
    freeze={sheetFreeze(card.text)}
    onfreeze={(rows, cols) => sheetFreezeRange(card.id, rows, cols)}
    hider={sheetHideRows(card.text)}
    hidec={sheetHideCols(card.text)}
    onhide={(axis, idxs, on) => sheetHideRange(card.id, axis, idxs, on)}
    notes={sheetNotes(card.text)}
    onnote={(addr, text) => sheetNote(card.id, addr, text)}
    oncf={(range, rule) => sheetCfRange(card.id, range, rule)}
    dv={sheetDv(card.text)}
    ondv={(range, options) => sheetDvRange(card.id, range, options)}
    af={sheetAf(card.text)}
    onaf={(range) => sheetAfRegion(card.id, range)}
    onafcol={(off, vals) => sheetAfCol(card.id, off, vals)}
    onundo={() => void doUndo()}
    onredo={() => void doRedo()}
    onchart={(range) => sheetChart(card.id, range)}
    colw={sheetColW(card.text)}
    oncolw={(col, px) => sheetColWidth(card.id, col, px)}
    rowh={sheetRowH(card.text)}
    onrowh={(row, px) => sheetRowHeight(card.id, row, px)}
    names={sheetNames(card.text)}
    ondname={(n, ref) => sheetDName(card.id, n, ref)}
    {tabs}
    ontab={sheetTabGo}
    onsheetop={(op) => sheetTabOp(card.id, op)}
/>
