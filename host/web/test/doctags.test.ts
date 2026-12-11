// node test/doctags.test.ts
// Comprehensive unit tests for pure-Lina DocTags/OTSL parser, DoclingDocument JSON,
// LaTeX-to-Typst math, column type inference, click-to-verify provenance crop math,
// audit review state, opt-in Granite-Docling-258M loader state & Inference escalation hook,
// and PDF/photo Docling import integration.
//
// Credits: Docling (IBM Research / LF AI & Data, MIT) & Granite-Docling-258M (IBM Research, Apache-2.0).

import test from 'node:test';
import assert from 'node:assert/strict';
import {
    extractLocBBox,
    normalizeJsonBBox,
    latexToTypst,
    inferColumnType,
    parseOtslTable,
    parseDocTags,
    parseDoclingJson,
    tableToDataCardText,
} from '../src/doctags.ts';
import {
    computeProvenanceCrop,
    bboxToOverlayPercent,
    createReviewState,
    selectProvenance,
    selectCell,
    hoverProvenance,
    clearHover,
    setVerified,
    toggleVerified,
    verifyAllInCard,
    reviewProgress,
    cardReviewProgress,
    jumpToNextUnverified,
    activeProvenance,
    hitTestScanPoint,
    provenanceToDataCard,
    parseProvenanceDataCard,
} from '../src/docprov.ts';
import {
    GRANITE_DOCLING_MODEL_ID,
    DOCLING_CREDITS,
    doclingState,
    registerInferenceHandler,
    hasInferenceHandler,
    selectLowConfidenceEntries,
    escalateToFrontier,
} from '../src/docling.ts';
import {
    doclingDocToImportDoc,
    photoToDoclingImport,
    pdfToDoclingImport,
} from '../src/app/importpdf.ts';

test('extractLocBBox parses 0..500 coordinates and strips loc tags', () => {
    const r = extractLocBBox('<loc_36><loc_198><loc_464><loc_232>Thermistor A', 2);
    assert.equal(r.text, 'Thermistor A');
    assert.ok(r.bbox);
    assert.equal(r.bbox.page, 2);
    assert.equal(r.bbox.x0, 36);
    assert.equal(r.bbox.y0, 198);
    assert.equal(r.bbox.x1, 464);
    assert.equal(r.bbox.y1, 232);

    const noLoc = extractLocBBox('Plain text only', 1);
    assert.equal(noLoc.text, 'Plain text only');
    assert.equal(noLoc.bbox, null);
});

test('normalizeJsonBBox converts BOTTOMLEFT and TOPLEFT into 0..500 top-left space', () => {
    const bl = normalizeJsonBBox(61.2, 712.8, 306.0, 673.2, 'BOTTOMLEFT', 1, 612, 792);
    assert.equal(bl.page, 1);
    assert.equal(bl.x0, 50);
    assert.equal(bl.y0, 50);
    assert.equal(bl.x1, 250);
    assert.equal(bl.y1, 75);

    const tl = normalizeJsonBBox(100, 200, 400, 300, 'TOPLEFT', 3, 1000, 1000);
    assert.equal(tl.page, 3);
    assert.equal(tl.x0, 50);
    assert.equal(tl.y0, 100);
    assert.equal(tl.x1, 200);
    assert.equal(tl.y1, 150);
});

test('latexToTypst converts fractions, roots, sums, Greek, text, subscripts, and relations', () => {
    assert.equal(
        latexToTypst('\\frac{\\Delta V}{R_0} = \\sum_{i=1}^{n} \\alpha_i \\sqrt{T_i} \\leq 2.5'),
        '(Delta V)/(R_0) = sum_(i=1)^(n) alpha_i sqrt(T_i) <= 2.5',
    );
    assert.equal(
        latexToTypst('$$\\sqrt[3]{\\frac{a + b}{c}} \\approx \\text{rms} \\pm \\sigma$$'),
        'root(3, (a + b)/(c)) approx "rms" plus.minus sigma',
    );
    assert.equal(
        latexToTypst('\\left( x^{2k} \\times \\nabla \\phi \\right) \\neq 0'),
        '( x^(2k) times nabla phi ) != 0',
    );
});

test('inferColumnType detects dec money, percent, int, float, engineering units, and str', () => {
    const money = inferColumnType(['$14.50', '-$2.25', '($1,200.00)', '-']);
    assert.equal(money.colType, 'dec');
    assert.equal(money.unit, 'USD');
    assert.deepEqual(money.normalized, ['14.50', '-2.25', '-1200.00', '']);

    const eur = inferColumnType(['€19.99', '€4.50']);
    assert.equal(eur.colType, 'dec');
    assert.equal(eur.unit, 'EUR');

    const pct = inferColumnType(['0.4%', '1.2%', '-0.1%']);
    assert.equal(pct.colType, 'percent');
    assert.equal(pct.unit, '%');
    assert.deepEqual(pct.normalized, ['0.4', '1.2', '-0.1']);

    const ints = inferColumnType(['4', '1,250', '-8']);
    assert.equal(ints.colType, 'int');
    assert.deepEqual(ints.normalized, ['4', '1250', '-8']);

    const floats = inferColumnType(['1.25', '3', '2.5e-3']);
    assert.equal(floats.colType, 'float');

    const mm = inferColumnType(['12.5 mm', '8.0 mm', '5.5 mm']);
    assert.equal(mm.colType, 'unit');
    assert.equal(mm.unit, 'mm');
    assert.deepEqual(mm.normalized, ['12.5', '8.0', '5.5']);

    const mixed = inferColumnType(['12.5 mm', '3.3 V']);
    assert.equal(mixed.colType, 'str');
});

test('parseOtslTable resolves colspan (<lcel>), rowspan (<ucel>), 2D merge (<xcel>), headers, <rhed>, <srow>, and <ecel>', () => {
    const otsl = [
        '<otsl><loc_32><loc_124><loc_468><loc_348>',
        '<ched><loc_36><loc_130><loc_170><loc_160>Component<ched><loc_174><loc_130><loc_334><loc_160>Measurements<lcel><ched><loc_338><loc_130><loc_464><loc_160>Cost<nl>',
        '<ucel><ched><loc_174><loc_164><loc_252><loc_190>Length<ched><loc_256><loc_164><loc_334><loc_190>Drift<ched><loc_338><loc_164><loc_464><loc_190>Unit Price<nl>',
        '<srow><loc_36><loc_192><loc_464><loc_210>Sensors<lcel><lcel><lcel><nl>',
        '<rhed><loc_36><loc_214><loc_170><loc_244>Thermistor A<fcel><loc_174><loc_214><loc_252><loc_244>12.5 mm<fcel><loc_256><loc_214><loc_334><loc_244>0.4%<fcel><loc_338><loc_214><loc_464><loc_244>$14.50<nl>',
        '<rhed><loc_36><loc_248><loc_170><loc_278>Photodiode B<ecel><fcel><loc_256><loc_248><loc_334><loc_278>1.2%<fcel><loc_338><loc_248><loc_464><loc_278>$22.00<nl>',
        '</otsl>',
    ].join('');

    const tbl = parseOtslTable(otsl, 'bench_parts', 'Calibration table', 1);
    assert.equal(tbl.numCols, 4);
    assert.equal(tbl.numRows, 5);
    assert.deepEqual(tbl.headers, [
        'Component',
        'Measurements Length',
        'Measurements Drift',
        'Cost Unit Price',
    ]);
    assert.equal(tbl.dataRows.length, 2);

    const compCell = tbl.cells.find((c) => c.text === 'Component');
    const measCell = tbl.cells.find((c) => c.text === 'Measurements');
    const secCell = tbl.cells.find((c) => c.kind === 'section_row');
    assert.ok(compCell && compCell.rowSpan === 2 && compCell.colSpan === 1);
    assert.ok(measCell && measCell.colSpan === 2 && measCell.rowSpan === 1);
    assert.ok(secCell && secCell.text === 'Sensors' && secCell.colSpan === 4);

    assert.equal(tbl.columns[0].colType, 'str');
    assert.equal(tbl.columns[1].colType, 'unit');
    assert.equal(tbl.columns[1].unit, 'mm');
    assert.equal(tbl.columns[2].colType, 'percent');
    assert.equal(tbl.columns[3].colType, 'dec');
    assert.equal(tbl.columns[3].unit, 'USD');

    const dataCard = tableToDataCardText(tbl);
    assert.ok(dataCard.startsWith('bench_parts\ncomponent,measurements_length,measurements_drift,cost_unit_price\n'));
    assert.ok(dataCard.includes('Thermistor A,12.5,0.4,14.50'));

    // 2D cross-merge with <xcel>
    const twoD = parseOtslTable('<otsl><ched>Block<lcel><ched>Value<nl><ucel><xcel><ched>Sub<nl><fcel>A<fcel>B<fcel>42<nl></otsl>');
    const blockCell = twoD.cells.find((c) => c.text === 'Block');
    assert.ok(blockCell && blockCell.rowSpan === 2 && blockCell.colSpan === 2);
});

test('parseDocTags parses full multi-page markup into blocks, cards, and cell/card provenance', () => {
    const dt = [
        '<doctag>',
        '<title><loc_40><loc_20><loc_460><loc_55>Lab Report</title>',
        '<section_header_level_2><loc_40><loc_65><loc_300><loc_90>Method</section_header_level_2>',
        '<text><loc_40><loc_95><loc_460><loc_125>Measured across two runs.</text>',
        '<list_item><loc_50><loc_130><loc_400><loc_150>Check zero drift</list_item>',
        '<formula><loc_80><loc_160><loc_420><loc_195>\\frac{a}{b} = \\pi</formula>',
        '<code><loc_40><loc_200><loc_460><loc_240>let x = 1;</code>',
        '<page_break>',
        '<caption><loc_40><loc_30><loc_320><loc_50>Table 1: Summary</caption>',
        '<otsl><loc_40><loc_60><loc_460><loc_160><ched><loc_45><loc_65><loc_220><loc_95>Part<ched><loc_230><loc_65><loc_450><loc_95>Price<nl><fcel><loc_45><loc_100><loc_220><loc_130>Fuse<fcel><loc_230><loc_100><loc_450><loc_130>$4.50<nl></otsl>',
        '<picture><loc_40><loc_200><loc_460><loc_360><caption>Wiring diagram</caption></picture>',
        '</doctag>',
    ].join('');

    const doc = parseDocTags(dt, 'lab-report.pdf');
    assert.equal(doc.title, 'Lab Report');
    assert.equal(doc.engine, 'doctags');
    assert.equal(doc.tables.length, 1);
    assert.ok(doc.blocks.some((b) => b.kind === 'formula' && b.typst === '$ (a)/(b) = pi $'));
    assert.ok(doc.blocks.some((b) => b.kind === 'code' && b.typst.includes('let x = 1;')));
    assert.ok(doc.blocks.some((b) => b.kind === 'picture' && b.bbox?.page === 2));

    // Page break moved table and cell provenance to page 2
    const priceProv = doc.provenance.find((p) => p.rawText === '$4.50');
    assert.ok(priceProv);
    assert.equal(priceProv.page, 2);
    assert.equal(priceProv.row, 1);
    assert.equal(priceProv.col, 1);
    assert.equal(priceProv.x0, 230);
    assert.equal(priceProv.verified, false);

    assert.ok(doc.litSource.includes('Granite-Docling-258M'));
    assert.ok(doc.litSource.includes('docling_provenance'));
});

test('parseDoclingJson parses DoclingDocument JSON with prov, BOTTOMLEFT coords, table_cells, and grid', () => {
    const jsonDoc = {
        schema_name: 'DoclingDocument',
        name: 'Field Sheet',
        pages: { '1': { size: { width: 612, height: 792 } } },
        body: { children: [{ $ref: '#/texts/0' }, { $ref: '#/texts/1' }, { $ref: '#/tables/0' }] },
        texts: [
            {
                label: 'title',
                text: 'Field Sheet',
                prov: [{ page_no: 1, bbox: { l: 61.2, t: 712.8, r: 306.0, b: 673.2, coord_origin: 'BOTTOMLEFT' } }],
            },
            {
                label: 'formula',
                text: '\\alpha + \\beta = 1',
                prov: [{ page_no: 1, bbox: { l: 61.2, t: 650.0, r: 244.8, b: 620.0, coord_origin: 'BOTTOMLEFT' } }],
            },
        ],
        tables: [
            {
                caption: 'Plot Readings',
                prov: [{ page_no: 1, bbox: { l: 61.2, t: 580.0, r: 550.8, b: 400.0, coord_origin: 'BOTTOMLEFT' } }],
                data: {
                    num_rows: 2,
                    num_cols: 2,
                    table_cells: [
                        { start_row_offset_idx: 0, end_row_offset_idx: 1, start_col_offset_idx: 0, end_col_offset_idx: 1, text: 'Site', column_header: true },
                        { start_row_offset_idx: 0, end_row_offset_idx: 1, start_col_offset_idx: 1, end_col_offset_idx: 2, text: 'Yield', column_header: true },
                        { start_row_offset_idx: 1, end_row_offset_idx: 2, start_col_offset_idx: 0, end_col_offset_idx: 1, text: 'North', bbox: { l: 61.2, t: 300, r: 244.8, b: 340, coord_origin: 'TOPLEFT' } },
                        { start_row_offset_idx: 1, end_row_offset_idx: 2, start_col_offset_idx: 1, end_col_offset_idx: 2, text: '18.5 kg', bbox: { l: 250, t: 300, r: 450, b: 340, coord_origin: 'TOPLEFT' } },
                    ],
                },
            },
        ],
    };

    const parsed = parseDoclingJson(JSON.stringify(jsonDoc), 'field-sheet.json');
    assert.equal(parsed.engine, 'docling_json');
    assert.equal(parsed.title, 'Field Sheet');
    assert.equal(parsed.blocks[0].bbox?.x0, 50);
    assert.equal(parsed.blocks[0].bbox?.y0, 50);
    assert.equal(parsed.blocks[1].typst, '$ alpha + beta = 1 $');
    assert.equal(parsed.tables[0].columns[1].colType, 'unit');
    assert.equal(parsed.tables[0].columns[1].unit, 'kg');
    assert.equal(parsed.tables[0].normalizedRows[0][1], '18.5');
});

test('computeProvenanceCrop and bboxToOverlayPercent clamp cleanly and place highlight inside crop', () => {
    const mid = computeProvenanceCrop({ page: 1, x0: 200, y0: 200, x1: 300, y1: 250 }, 1000, 800, 0.35, 24);
    assert.equal(mid.boxPxX, 400);
    assert.equal(mid.boxPxY, 320);
    assert.equal(mid.boxPxW, 200);
    assert.equal(mid.boxPxH, 80);
    assert.ok(mid.x >= 0 && mid.x + mid.w <= 1000);
    assert.ok(mid.y >= 0 && mid.y + mid.h <= 800);
    assert.equal(mid.highlightW, 200);
    assert.equal(mid.highlightH, 80);
    assert.equal(mid.x + mid.highlightX, mid.boxPxX);
    assert.equal(mid.y + mid.highlightY, mid.boxPxY);

    // Corner clamping near (0, 0)
    const corner = computeProvenanceCrop({ page: 1, x0: 2, y0: 4, x1: 30, y1: 20 }, 500, 500, 0.35, 24);
    assert.equal(corner.x, 0);
    assert.equal(corner.y, 0);
    assert.equal(corner.highlightX, 2);
    assert.equal(corner.highlightY, 4);

    const pct = bboxToOverlayPercent({ page: 1, x0: 50, y0: 100, x1: 300, y1: 250 });
    assert.equal(pct.leftPct, 10);
    assert.equal(pct.topPct, 20);
    assert.equal(pct.widthPct, 50);
    assert.equal(pct.heightPct, 30);
});

test('ReviewState tracks click/hover selection, verified audit progress, jumpToNextUnverified, hitTest, and CSV round-trip', () => {
    const dt = '<doctag><otsl><loc_40><loc_80><loc_460><loc_220><ched><loc_45><loc_85><loc_200><loc_110>Item<ched><loc_210><loc_85><loc_450><loc_110>Amount<nl><fcel><loc_45><loc_120><loc_200><loc_150>Sensor<fcel><loc_210><loc_120><loc_450><loc_150>$12.50<nl><fcel><loc_45><loc_160><loc_200><loc_190>Cable<fcel><loc_210><loc_160><loc_450><loc_190>$3.25<nl></otsl></doctag>';
    const doc = parseDocTags(dt, 'audit.pdf');
    let st = createReviewState('audit.pdf', doc.provenance);

    const p0 = reviewProgress(st);
    assert.equal(p0.totalCells, 6);
    assert.equal(p0.verifiedCount, 0);
    assert.equal(p0.unverifiedCount, 6);
    assert.equal(p0.allVerified, false);

    // Select a specific cell and verify it
    st = selectCell(st, 'doc_table_1', 1, 1);
    assert.equal(st.selectedId, 'doc_table_1:r1:c1');
    assert.equal(activeProvenance(st)?.rawText, '$12.50');

    // Hover overrides active preview without losing selection
    st = hoverProvenance(st, 'doc_table_1:r2:c1');
    assert.equal(activeProvenance(st)?.rawText, '$3.25');
    st = clearHover(st);
    assert.equal(activeProvenance(st)?.rawText, '$12.50');

    // Toggle verified and jump to next unverified cell
    st = toggleVerified(st, 'doc_table_1:r1:c1');
    assert.equal(reviewProgress(st).verifiedCount, 1);
    st = jumpToNextUnverified(st);
    assert.equal(st.selectedId, 'doc_table_1:r2:c0');

    // Reverse scan click hit-testing prefers the specific cell over the outer table box
    const hit = hitTestScanPoint(st, 1, 250, 175);
    assert.ok(hit);
    assert.equal(hit.id, 'doc_table_1:r2:c1');
    assert.equal(hit.rawText, '$3.25');

    // Verify all entries in card and check progress
    st = verifyAllInCard(st, 'doc_table_1', true);
    const pDone = cardReviewProgress(st, 'doc_table_1');
    assert.equal(pDone.allVerified, true);
    assert.equal(pDone.percent, 100);

    // Round-trip through Nina `data` card CSV format
    st = setVerified(st, 'doc_table_1:r2:c1', false);
    const csvCard = provenanceToDataCard(st.entries);
    const reloaded = parseProvenanceDataCard(csvCard);
    assert.equal(reloaded.length, st.entries.length);
    const reloadedCell = reloaded.find((e) => e.id === 'doc_table_1:r2:c1');
    assert.ok(reloadedCell && reloadedCell.verified === false && reloadedCell.rawText === '$3.25');
});

test('Granite-Docling-258M loader metadata and fail-closed Inference effect escalation hook', async () => {
    assert.equal(GRANITE_DOCLING_MODEL_ID, 'onnx-community/granite-docling-258M-ONNX');
    assert.ok(DOCLING_CREDITS.includes('MIT') && DOCLING_CREDITS.includes('Apache-2.0'));
    assert.equal(doclingState().phase, 'off');

    registerInferenceHandler(null);
    assert.equal(hasInferenceHandler(), false);

    const lowConf = selectLowConfidenceEntries([
        { id: 'a', cardId: 'c1', row: 0, col: 0, sourceFile: 's.pdf', page: 1, x0: 10, y0: 10, x1: 50, y1: 30, confidence: 0.72, rawText: 'blurry', verified: false },
        { id: 'b', cardId: 'c1', row: 0, col: 1, sourceFile: 's.pdf', page: 1, x0: 60, y0: 10, x1: 90, y1: 30, confidence: 0.96, rawText: 'crisp', verified: false },
    ], 0.85);
    assert.equal(lowConf.length, 1);
    assert.equal(lowConf[0].id, 'a');

    // Fails closed when no Inference handler is granted
    const blocked = await escalateToFrontier({
        capability: 'frontier_escalate',
        reason: 'Low confidence handwritten total',
        sourceFile: 's.pdf',
        page: 1,
        imageDataUrl: 'data:image/png;base64,AA==',
        localDocTags: '<doctag><text>blurry</text></doctag>',
        lowConfidenceBoxes: lowConf,
        maxTokens: 512,
    });
    assert.equal(blocked.ok, false);
    assert.equal(blocked.escalated, false);
    assert.equal(blocked.docTags, '<doctag><text>blurry</text></doctag>');

    // Routes cleanly when an explicit typed Inference handler is registered
    registerInferenceHandler(async (req) => ({
        ok: true,
        provider: 'test-frontier-handler',
        docTags: `<doctag><text>refined:${req.lowConfidenceBoxes.length}</text></doctag>`,
        notes: 'audited via explicit Inference grant',
        escalated: true,
    }));
    assert.equal(hasInferenceHandler(), true);
    const granted = await escalateToFrontier({
        capability: 'frontier_escalate',
        reason: 'Low confidence handwritten total',
        sourceFile: 's.pdf',
        page: 1,
        imageDataUrl: 'data:image/png;base64,AA==',
        localDocTags: '<doctag><text>blurry</text></doctag>',
        lowConfidenceBoxes: lowConf,
        maxTokens: 512,
    });
    assert.equal(granted.ok, true);
    assert.equal(granted.escalated, true);
    assert.equal(granted.docTags, '<doctag><text>refined:1</text></doctag>');
    registerInferenceHandler(null);
});

test('importpdf Docling integration emits executable data ImportBlocks and ReviewState', async () => {
    const sampleDt = '<doctag><title><loc_20><loc_20><loc_480><loc_50>Receipt</title><otsl><loc_20><loc_70><loc_480><loc_180><ched>Item<ched>Total<nl><fcel>Coffee<fcel>$4.75<nl></otsl></doctag>';
    const res = await photoToDoclingImport('data:image/png;base64,AAAA', 'receipt.png', { docTags: sampleDt });
    assert.equal(res.importDoc.title, 'Receipt');
    assert.equal(res.pageImages.length, 1);
    const dataBlocks = res.importDoc.sections[0].blocks.filter((b) => b.kind === 'data');
    assert.equal(dataBlocks.length, 2); // imported_table_1 + docling_provenance
    assert.ok(dataBlocks[0].text.includes('Coffee,4.75'));
    assert.equal(reviewProgress(res.review).totalCells, 4);

    const pdfRes = await pdfToDoclingImport(new Uint8Array([0x25, 0x50, 0x44, 0x46]), 'receipt.pdf', { docTags: sampleDt });
    assert.equal(pdfRes.importDoc.title, 'Receipt');
    assert.equal(doclingDocToImportDoc(pdfRes.parsed, 'MIT').license, 'MIT');
});
