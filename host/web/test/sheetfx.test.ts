// node test/sheetfx.test.ts
import { evalWorkbook, fmtVal, shiftFormula, transposeFormula, addrToColRow, colRowToAddr } from '../src/sheetfx.ts';
import { sheetCells, sheetBody, sheetFills, sheetFmts, sheetBorders, sheetMerges, sheetCf, sheetColW, sheetColWSet, sheetBorder, sheetFont, sheetFonts, sheetAligns, fontSpecCss, sheetMergeSet, sheetWraps, sheetCfSet, sheetDv, sheetDvSet, sheetAf, sheetAfSet, sheetAfRule, sheetFreeze, sheetFreezeSet, sheetRowH, sheetRowHSet, sheetHideRows, sheetHideCols, sheetHideSet, sheetNotes, sheetNoteSet, sheetNameOf, sheetNames, sheetNameSet, evalSheets, sheetCsv, sheetShift, sheetSort, sheetStyleSet, remapRefsForSheet } from '../src/sheetkit.ts';
import { fmtCell } from '../src/numfmt.ts';
import { exportXlsx, readXlsx } from '../src/xlsx.ts';
import { unzipSync, strFromU8 } from 'fflate';
let failed = 0;
const check = (n: string, ok: boolean) => { console.log(`${ok ? '✅' : '❌'} ${n}`); if (!ok) failed++; };

const book = (sheets: Record<string, Record<string, string>>, fills?: Record<string, Record<string, string>>) =>
    evalWorkbook(
        new Map(Object.entries(sheets).map(([k, v]) => [k, new Map(Object.entries(v))])),
        fills ? new Map(Object.entries(fills).map(([k, v]) => [k, new Map(Object.entries(v))])) : undefined
    );
const cv = (wb: ReturnType<typeof evalWorkbook>, s: string, a: string) => fmtVal(wb.cell(s, ...addrToColRow(a)));

// ---- basics ---------------------------------------------------------
{
    const wb = book({ S: { A1: '2', A2: '3', A3: '=A1*A2', B1: '=SUM(A1:A3)', C1: '=IF(A1>1,"yes","no")' } });
    check('arith + ref', cv(wb, 'S', 'A3') === '6');
    check('range sum', cv(wb, 'S', 'B1') === '11');
    check('if', cv(wb, 'S', 'C1') === 'yes');
}

// ---- LET / SWITCH ----------------------------------------------------
{
    const wb = book({
        S: {
            A1: '10',
            B1: '=LET(x, A1*2, x+1)',
            B2: '=LET(a, 3, b, a*4, a+b)',
            B3: '=LET(x, 1, x, x+5, x)', // rebinding sees prior value
            B4: '=SWITCH(A1, 9, "low", 10, "mid", "hi")',
            B5: '=SWITCH(7, 1, "a", 2, "b")',
            B6: '=SWITCH(7, 1, "a", "none")',
            B7: '=LET(t, A1, SWITCH(t, 10, "ten", "other"))',
        },
    });
    check('let basic', cv(wb, 'S', 'B1') === '21');
    check('let chains', cv(wb, 'S', 'B2') === '15');
    check('let dup', cv(wb, 'S', 'B3') === '6');
    check('switch hit', cv(wb, 'S', 'B4') === 'mid');
    check('switch default-none → #N/A', cv(wb, 'S', 'B5') === '#N/A');
    check('switch default', cv(wb, 'S', 'B6') === 'none');
    check('let+switch', cv(wb, 'S', 'B7') === 'ten');
}

// ---- LAMBDA + helpers -------------------------------------------------
{
    const wb = book({
        S: {
            A1: '1', A2: '2', A3: '3',
            B1: '10', B2: '20', B3: '30',
            C1: '=LET(f, LAMBDA(x, x*2), f(3))',
            C2: '=LET(k, 10, LET(f, LAMBDA(x, x+k), f(1)))',
            C3: '=ISLAMBDA(LAMBDA(x, x))',
            C4: '=ISLAMBDA(5)',
            C5: '=LAMBDA(x, x*2)',
            C6: '=REDUCE(0, A1:A3, LAMBDA(a, b, a+b))',
            C7: '=REDUCE(1, A1:A3, LAMBDA(a, b, a*b))',
            C8: '=LET(f, LAMBDA(n, IF(n<=0, 0, f(n-1)+1)), f(4))',
            C9: '=LET(f, LAMBDA(n, IF(n<=0, 0, f(n-1)+1)), f(500))',
            C10: '=LET(f, LAMBDA(x, x*2), MAP(A1:A3, f))',
            C13: '=LET(f, LAMBDA(x, x), ISLAMBDA(f))',
            E1: '=MAP(A1:A3, LAMBDA(x, x*2))',
            E5: '=MAP(A1:A3, B1:B3, LAMBDA(x, y, x+y))',
            H1: '=SCAN(0, A1:A3, LAMBDA(a, b, a+b))',
            H5: '=BYROW(A1:B3, LAMBDA(r, SUM(r)))',
            H9: '=BYCOL(A1:B3, LAMBDA(c, SUM(c)))',
            K1: '=MAKEARRAY(2, 3, LAMBDA(r, c, r*c))',
            K5: '=MAP(A1:A3, LAMBDA(x, 1/(x-2)))',
        },
    });
    check('lambda via let', cv(wb, 'S', 'C1') === '6');
    check('lambda captures env', cv(wb, 'S', 'C2') === '11');
    check('islambda yes', cv(wb, 'S', 'C3') === 'TRUE');
    check('islambda no', cv(wb, 'S', 'C4') === 'FALSE');
    check('uncalled lambda → #CALC!', cv(wb, 'S', 'C5') === '#CALC!');
    check('reduce sum', cv(wb, 'S', 'C6') === '6');
    check('reduce product', cv(wb, 'S', 'C7') === '6');
    check('lambda recursion', cv(wb, 'S', 'C8') === '4');
    check('recursion depth cap → #CIRC!', cv(wb, 'S', 'C9') === '#CIRC!');
    check('map via bound name', cv(wb, 'S', 'C10') === '2' && cv(wb, 'S', 'C12') === '6');
    check('islambda bound', cv(wb, 'S', 'C13') === 'TRUE');
    check('map doubles', cv(wb, 'S', 'E1') === '2' && cv(wb, 'S', 'E3') === '6');
    check('map two arrays', cv(wb, 'S', 'E5') === '11' && cv(wb, 'S', 'E7') === '33');
    check('scan running total', cv(wb, 'S', 'H1') === '1' && cv(wb, 'S', 'H3') === '6');
    check('byrow sums', cv(wb, 'S', 'H5') === '11' && cv(wb, 'S', 'H7') === '33');
    check('bycol sums', cv(wb, 'S', 'H9') === '6' && cv(wb, 'S', 'I9') === '60');
    check('makearray', cv(wb, 'S', 'K1') === '1' && cv(wb, 'S', 'M2') === '6');
    check('map error propagates', cv(wb, 'S', 'K5') === '-1' && cv(wb, 'S', 'K6') === '#DIV/0!');
}

// ---- defined names ----------------------------------------------------
{
    const names = new Map([
        ['TAXRATE', { sheet: 'S', src: 'S!$B$1' }],
        ['RATE2', { sheet: 'S', src: '=TaxRate*2' }],
        ['DBL', { sheet: 'S', src: '=LAMBDA(x, x*2)' }],
        ['LOCAL', { sheet: 'S', src: 'C1' }], // unqualified → defining sheet
        ['PING', { sheet: 'S', src: '=PONG' }],
        ['PONG', { sheet: 'S', src: '=PING' }],
    ]);
    const wb = evalWorkbook(
        new Map([
            ['S', new Map(Object.entries({
                B1: '=0.1*2', C1: '9',
                A1: '=100*TaxRate',
                A2: '=TaxRate*50',
                A3: '=RATE2*10',
                A4: '=DBL(21)',
                A5: '=PING',
            }))],
            ['T', new Map(Object.entries({ A1: '=LOCAL' }))],
        ]),
        undefined,
        names,
    );
    check('defined name', cv(wb, 'S', 'A1') === '20');
    check('name in expression', cv(wb, 'S', 'A2') === '10');
    check('name → name chain', cv(wb, 'S', 'A3') === '4');
    check('lambda name call', cv(wb, 'S', 'A4') === '42');
    check('name cycle → #CIRC!', cv(wb, 'S', 'A5') === '#CIRC!');
    check('unqualified ref binds home sheet', cv(wb, 'T', 'A1') === '9');
}
// text layer: @name lines, evalSheets plumbing, shift remap
{
    let t = 'S\nB1\t0.2\nA1\t=TaxRate*100\n';
    t = sheetNameSet(t, 'TaxRate', 'S!$B$1');
    check('@name writes', t.includes('@name\tTAXRATE\tS!$B$1'));
    check('@name parses', JSON.stringify(sheetNames(t)) === '[["TAXRATE","S!$B$1"]]');
    check('@name not a cell', sheetCells(t).size === 2);
    const ev = evalSheets([{ name: 'S', cells: sheetCells(t), names: sheetNames(t) }]);
    check('name evaluates', fmtVal(ev.wb.cell('S', 0, 0)) === '20');
    // ref-looking names rejected like Excel's Name Manager
    check('ref-like name rejected', sheetNameSet(t, 'B2', 'S!$B$1') === t);
    const sh = sheetShift('S\nA1\tx\n@name\tTAXRATE\t$B$1', 'col', 0, 1);
    check('name shifts', sheetNames(sh)[0][1] === '$C$1');
    t = sheetNameSet(t, 'TaxRate', null);
    check('name clears', !sheetNames(t).length && !t.includes('@name'));
    // xlsx round trip, workbook <definedName> with localSheetId
    const buf = exportXlsx([
        { name: 'S', cells: new Map([['A1', 'x']]), fills: new Map(), fmts: new Map(), borders: new Map(), merges: [], cf: [], names: [['TAXRATE', 'S!$B$1']] },
        { name: 'T', cells: new Map([['A1', 'y']]), fills: new Map(), fmts: new Map(), borders: new Map(), merges: [], cf: [], names: [['OTHER', '=T!$A$1']] },
    ]);
    const wbx = strFromU8(unzipSync(buf)['xl/workbook.xml']);
    check('xlsx emits definedName', /<definedName name="TAXRATE">=S!\$B\$1<\/definedName>/.test(wbx));
    check('xlsx emits localSheetId', /<definedName name="OTHER" localSheetId="1">=T!\$A\$1<\/definedName>/.test(wbx));
}

// ---- spill operator A1# -----------------------------------------------
{
    const wb = book({
        S: {
            A1: '1', A2: '2', A3: '3',
            E1: '=TOCOL(A1:A3)', // spills E1:E3
            C1: '=SUM(E1#)',
            C2: '=E1#', // re-spills the anchor's whole array
            C5: '=B1#', // not a spill anchor → #REF!
            C6: '=E2#', // a spill follower isn't an anchor → #REF!
            G9: '=MAX(E1#)',
        },
        T: { A1: '=SUM(S!E1#)' },
    });
    check('spillref sum', cv(wb, 'S', 'C1') === '6');
    check('spillref respills', cv(wb, 'S', 'C2') === '1' && cv(wb, 'S', 'C4') === '3');
    check('spillref non-anchor → #REF!', cv(wb, 'S', 'C5') === '#REF!');
    check('spillref follower → #REF!', cv(wb, 'S', 'C6') === '#REF!');
    check('spillref max', cv(wb, 'S', 'G9') === '3');
    check('spillref cross-sheet', cv(wb, 'T', 'A1') === '6');
}

// ---- range intersection (space operator) -----------------------------
{
    const wb = book({
        S: {
            A1: '1', B1: '2', C1: '3',
            A2: '4', B2: '5', C2: '6',
            E1: '=SUM(A1:B2 B1:C3)',
            E2: '=SUM(A1:C2 B1:B2)',
            E3: '=A1:A2 A5:A6',
            E4: '=SUM(A:C B:B)',
            E5: '=SUM((A1:C1) B1)',
        },
    });
    check('isect overlap', cv(wb, 'S', 'E1') === '7');
    check('isect single col', cv(wb, 'S', 'E2') === '7');
    check('isect disjoint → #NULL!', cv(wb, 'S', 'E3') === '#NULL!');
    check('isect whole cols', cv(wb, 'S', 'E4') === '7');
    check('isect paren range', cv(wb, 'S', 'E5') === '2');
}

// ---- @-marker, INDIRECT names, FORMULATEXT/ISFORMULA ------------------
{
    const names = new Map([['TAXRATE', { sheet: 'S', src: 'S!$B$1' }]]);
    const wb = evalWorkbook(
        new Map([['S', new Map(Object.entries({
            A1: '1', A2: '2',
            B1: '0.2', B2: '=B1*10',
            D1: '=@A1',          // legacy implicit-intersection marker
            D2: '=INDIRECT("TAXRATE")*100',
            D3: '=FORMULATEXT(B2)',
            D4: '=FORMULATEXT(A1)',
            D5: '=ISFORMULA(B2)',
            D6: '=ISFORMULA(A1)',
        }))]]),
        undefined,
        names,
    );
    check('@ marker tolerated', cv(wb, 'S', 'D1') === '1');
    check('indirect defined name', cv(wb, 'S', 'D2') === '20');
    check('formulatext', cv(wb, 'S', 'D3') === '=B1*10');
    check('formulatext literal → #N/A', cv(wb, 'S', 'D4') === '#N/A');
    check('isformula yes', cv(wb, 'S', 'D5') === 'TRUE');
    check('isformula no', cv(wb, 'S', 'D6') === 'FALSE');
}

// ---- SUBTOTAL / AGGREGATE ---------------------------------------------
{
    // af hides row 3 (idx 2), man hides row 2 (idx 1)
    const hidden = new Map([['S', { af: new Set([2]), man: new Set([1]) }]]);
    const wb = evalWorkbook(
        new Map([['S', new Map(Object.entries({
            A1: '1', A2: '2', A3: '3', A4: '4', A5: '5',
            B1: '1', B2: '2', B3: '3', B4: '4', B5: '=1/0',
            E1: '=SUBTOTAL(9,A1:A2)', F1: '7',
            D1: '=SUBTOTAL(9,A1:A5)',
            D2: '=SUBTOTAL(109,A1:A5)',
            D3: '=SUBTOTAL(9,E1:F1)',
            D4: '=AGGREGATE(9,0,B1:B5)',
            D5: '=AGGREGATE(9,2,B1:B5)',
            D6: '=AGGREGATE(14,6,B1:B5,2)',
            D7: '=AGGREGATE(16,6,A1:A5,0.5)',
            D8: '=AGGREGATE(9,1,A1:A5)',
        }))]]),
        undefined,
        undefined,
        hidden,
    );
    check('subtotal skips af-hidden', cv(wb, 'S', 'D1') === '12');       // 15 − 3
    check('subtotal 109 skips both', cv(wb, 'S', 'D2') === '10');       // 15 − 3 − 2
    check('subtotal skips nested', cv(wb, 'S', 'D3') === '7');          // E1's subtotal ignored
    check('aggregate keeps errors', cv(wb, 'S', 'D4') === '#DIV/0!');
    check('aggregate opt 2 drops errors', cv(wb, 'S', 'D5') === '7');
    check('aggregate large k', cv(wb, 'S', 'D6') === '2');              // 2nd of {1,2,4}
    check('aggregate percentile', cv(wb, 'S', 'D7') === '3');           // median of {1,2,4,5}
    check('aggregate opt 1 drops man', cv(wb, 'S', 'D8') === '10');
}

// ---- array reshape ---------------------------------------------------
{
    const wb = book({
        S: {
            A1: '1', B1: '2', C1: '3',
            A2: '4', C2: '6', // B2 stays blank for the ignore flag
            E1: '=TOCOL(A1:C2)', F1: '=TOCOL(A1:C2,1)', G1: '=TOROW(A1:C2)',
            E8: '=WRAPROWS(A1:C2,4)', E11: '=WRAPCOLS(A1:C2,3)',
            J4: '=CHOOSECOLS(A1:C2,1,-1)', J7: '=CHOOSEROWS(A1:C2,2)',
            M4: '=EXPAND(A1:B1,2,3,"x")',
            P4: '=RANDARRAY(3,2,1,9,TRUE)',
        },
    });
    check('tocol', cv(wb, 'S', 'E1') === '1' && cv(wb, 'S', 'E6') === '6');
    check('tocol skip blanks', cv(wb, 'S', 'F5') === '6');
    check('torow', cv(wb, 'S', 'G1') === '1' && cv(wb, 'S', 'L1') === '6');
    check('wraprows', cv(wb, 'S', 'E8') === '1' && cv(wb, 'S', 'H8') === '4' && cv(wb, 'S', 'G9') === '#N/A');
    check('wraprows pad', cv(wb, 'S', 'F9') === '6');
    check('wrapcols', cv(wb, 'S', 'E11') === '1' && cv(wb, 'S', 'F11') === '4' && cv(wb, 'S', 'F13') === '6');
    check('choosecols', cv(wb, 'S', 'J4') === '1' && cv(wb, 'S', 'K4') === '3');
    check('choosecols neg', cv(wb, 'S', 'K5') === '6');
    check('chooserows', cv(wb, 'S', 'J7') === '4');
    check('expand', cv(wb, 'S', 'M4') === '1' && cv(wb, 'S', 'O5') === 'x');
    const r = cv(wb, 'S', 'P4');
    check('randarray int', /^[1-9]$/.test(r));
}
{
    const wb = book({
        A: { A1: '10', B1: "=B!A1*2" },
        B: { A1: '7' },
    });
    check('cross-sheet ref', cv(wb, 'A', 'B1') === '14');
}
{
    const wb = book({ S: { A1: '=ROUND(VLOOKUP("b",$D$1:$E$3,2,FALSE)*2,0)', D1: 'a', E1: '5', D2: 'b', E2: '12', D3: 'c', E3: '9' } });
    check('vlookup+round', cv(wb, 'S', 'A1') === '24');
}
{
    const wb = book({
        S: {
            A1: '1', A2: '2', A3: '3',
            B1: '=SUMIF($A$1:$A$3,">=2")', B2: '=SUMPRODUCT($A$1:$A$3,$A$1:$A$3)',
            B3: '=MINIFS($A$1:$A$3,$A$1:$A$3,">1")', B4: '=COUNTIF($A$1:$A$3,"<3")',
        },
    });
    check('sumif', cv(wb, 'S', 'B1') === '5');
    check('sumproduct', cv(wb, 'S', 'B2') === '14');
    check('minifs', cv(wb, 'S', 'B3') === '2');
    check('countif', cv(wb, 'S', 'B4') === '2');
}
{
    const wb = book({
        S: {
            A1: 'Map!B2', B1: '=INDIRECT(A1)',
        },
        Map: { B2: 'hello' },
    });
    check('indirect cross-sheet', cv(wb, 'S', 'B1') === 'hello');
}
{
    const wb = book({ S: { A1: '=SUM(INDIRECT("B1:B3"))', B1: '4', B2: '5', B3: '6' } });
    check('indirect range', cv(wb, 'S', 'A1') === '15');
}
{
    const wb = book({ S: { A1: '=DATE(2023,11,27)-DATE(2023,11,1)', A2: '=MONTH(DATE(2023,10,15))' } });
    check('date arith', cv(wb, 'S', 'A1') === '26');
    check('month', cv(wb, 'S', 'A2') === '10');
}
{
    // "" inside ranges is ignored (Excel semantics), SUM, MIN, MAX
    const wb = book({ S: { A1: '=MIN(B1:B3)', A2: '=SUM(B1:B3)', B1: '5', B2: '=""', B3: '7' } });
    check('min skips ""', cv(wb, 'S', 'A1') === '5');
    check('sum skips ""', cv(wb, 'S', 'A2') === '12');
}
{
    const wb = book({ S: { A1: '="T"&268&"G"&1', A2: '=LEFT("abc",2)&UPPER("x")' } });
    check('concat num', cv(wb, 'S', 'A1') === 'T268G1');
    check('text fns', cv(wb, 'S', 'A2') === 'abX');
}

// ---- FILL() ---------------------------------------------------------
{
    const wb = book(
        { S: { A1: '=FILL(B1)', A2: '=MATCH(FILL(B2),FILL($B$4:$B$6),0)', B2: 'x', B4: 'a', B5: 'b', B6: 'c' } },
        { S: { B1: 'FFC000', B2: 'ZZZZZZ', B4: 'AAAAAA', B5: 'ZZZZZZ', B6: 'CCCCCC' } }
    );
    check('fill cell', cv(wb, 'S', 'A1') === 'FFC000');
    check('fill range match', cv(wb, 'S', 'A2') === '2');
}
{
    const wb = book(
        { S: { A1: 'Map!B2', B1: '=FILL(INDIRECT(A1))' } },
        { Map: { B2: 'FF0000' } }
    );
    check('fill indirect', cv(wb, 'S', 'B1') === 'FF0000');
}

// ---- shiftFormula ---------------------------------------------------
{
    check('shift rel', shiftFormula('=A1+B2', 1, 2) === '=B3+C4');
    check('shift abs', shiftFormula('=$A$1+A$1+$A1', 1, 1) === '=$A$1+B$1+$A2');
    check('shift string untouched', shiftFormula('="A1"&B1', 1, 1) === '="A1"&C2');
    check('shift sheet ref', shiftFormula("='S 2'!A1", 0, 1) === "='S 2'!A2");
    check('shift fn', shiftFormula('=SUM(A1:A3)', 0, 1) === '=SUM(A2:A4)');
}

// ---- transposeFormula -------------------------------------------------
{
    // host A2 (0,1) → dest E1 (4,0): ref A1 is "one up" → "one left" = D1
    check('tp rel', transposeFormula('A1*2', 0, 1, 4, 0) === 'D1*2');
    // $ flags swap axes too: $A1 → A$1, then re-coordinated
    check('tp flags', transposeFormula('$A$1+$A2+A$3', 0, 1, 4, 0) === '$A$1+E$1+$C1');
    // source-cell identity transposes a ref to itself
    check('tp self', transposeFormula('B2', 1, 1, 1, 1) === 'B2');
    check('tp string untouched', transposeFormula('"A1"&A1', 0, 1, 4, 0) === '"A1"&D1');
    // a ref that rotates off the grid
    check('tp oob', transposeFormula('A1', 5, 5, 0, 0) === '#REF!');
}

// ---- sheetkit --------------------------------------------------------
{
    const text = 'Prices\nA1\t5\nB2\t=A1*2\tFF00FF\n';
    check('name', sheetNameOf(text) === 'Prices');
    const cells = sheetCells(text);
    check('cells', cells.get('A1') === '5' && cells.get('B2') === '=A1*2');
    check('fills', sheetFills(text).get('B2') === 'FF00FF');
    const ev = evalSheets([{ name: 'Prices', cells, fills: sheetFills(text) }]);
    check('evalSheets', fmtVal(ev.wb.cell('Prices', ...addrToColRow('B2'))) === '10');
    const csv = sheetCsv(ev, 'Prices', cells);
    check('csv letter headers', csv.split('\n')[0].startsWith('A,B'));
}
{
    // round-trip keeps formulas + fills
    const m = new Map([['A1', '1'], ['B2', '=A1*2']]);
    const f = new Map([['B2', 'ABCDEF']]);
    const t = sheetBody(m, f);
    const m2 = sheetCells('X\n' + t), f2 = sheetFills('X\n' + t);
    check('body round-trip', m2.get('B2') === '=A1*2' && f2.get('B2') === 'ABCDEF');
}

// ---- dependency order / chained --------------------------------------
{
    const wb = book({ S: { A1: '=B1+1', B1: '=C1+1', C1: '5', A2: '=IF(TRUE,10,20)', A3: '=IFERROR(1/0,42)' } });
    check('dep chain', cv(wb, 'S', 'A1') === '7');
    check('iferror', cv(wb, 'S', 'A3') === '42');
    check('bool if', cv(wb, 'S', 'A2') === '10');
}
// ---- GROUPBY / PIVOTBY -----------------------------------------------
{
    // sales table: region, quarter, amount, group by region
    const wb = book({
        S: {
            A1: 'Region', B1: 'Amt',
            A2: 'N', B2: '10', A3: 'S', B3: '20', A4: 'N', B4: '30', A5: 'S', B5: '40',
            D1: '=GROUPBY(A1:A5,B1:B5,SUM)',
            D7: '=PIVOTBY(A1:A5,C1:C5,B1:B5,SUM)',
            C1: 'Q', C2: 'q1', C3: 'q2', C4: 'q1', C5: 'q2',
        },
    });
    const g = wb.cell('S', ...addrToColRow('D1'));
    // header + 2 groups + Total: [[Region,SUM Amt],[N,40],[S,60],[Total,100]]
    const gtxt = Array.isArray(g) ? g.map((r) => r.map(fmtVal).join('|')).join(';') : fmtVal(g);
    check('groupby header', gtxt.startsWith('Region|SUM Amt'));
    check('groupby sums', gtxt.includes('N|40') && gtxt.includes('S|60'));
    check('groupby total', gtxt.includes('Total|100'));
    const p = wb.cell('S', ...addrToColRow('D7'));
    // cross-tab: value-header row [|SUM Amt|SUM Amt|SUM Amt], then
    // [Region|q1|q2|Total]; N row 40|0(null)|40, S row 0|60|60
    const ptxt = Array.isArray(p) ? p.map((r) => r.map(fmtVal).join('|')).join(';') : fmtVal(p);
    check('pivotby header', ptxt.includes('Region|q1|q2|Total'));
    check('pivotby vheader', ptxt.startsWith('|SUM Amt|SUM Amt|SUM Amt'));
    check('pivotby cells', ptxt.includes('N|40||40') && ptxt.includes('S||60|60'));
    check('pivotby total', ptxt.endsWith('Total|40|60|100'));
}
{
    // bare eta-name works too (PIVOTBY(..,SUM) parses SUM as 0-arg call)
    const wb = book({ S: { A1: 'a', B1: '1', A2: 'a', B2: '2', C1: '=GROUPBY(A1:A2,B1:B2,SUM)' } });
    const g = wb.cell('S', ...addrToColRow('C1'));
    const gtxt = Array.isArray(g) ? g.map((r) => r.map(fmtVal).join('|')).join(';') : fmtVal(g);
    check('groupby no hdr', gtxt === 'a|3;Total|3');
}
{
    // optional args: total_depth=0 drops Total; sort_order=-2 sorts by
    // the aggregate desc; field_headers=0 treats row 1 as data
    const wb = book({
        S: {
            A1: 'x', B1: '5', A2: 'y', B2: '9', A3: 'x', B3: '7',
            D1: '=GROUPBY(A1:A3,B1:B3,SUM,0,0)',
            G1: '=GROUPBY(A1:A3,B1:B3,SUM,0,1,-2)',
            J1: '=PIVOTBY(A1:A3,A1:A3,B1:B3,SUM,0,0)',
        },
    });
    const t = (v: unknown) =>
        Array.isArray(v) ? (v as unknown[][]).map((r) => r.map(fmtVal).join('|')).join(';') : fmtVal(v);
    check('groupby td0', t(wb.cell('S', ...addrToColRow('D1'))) === 'x|12;y|9');
    check('groupby sort desc', t(wb.cell('S', ...addrToColRow('G1'))).startsWith('x|12;y|9'));
    // |x|y header; x row sums 5+7, y row 9; td=0 → no Total col/row
    check('pivotby td0', t(wb.cell('S', ...addrToColRow('J1'))) === '|x|y;x|12|;y||9');
}
{
    // filter_array, boolean column aligned with the ranges (header
    // included); falsy rows leave groups AND the grand total
    const wb = book({
        S: {
            A1: 'Region', B1: 'Amt', C1: 'F',
            A2: 'N', B2: '10', C2: 'TRUE',
            A3: 'S', B3: '20', C3: 'FALSE',
            A4: 'N', B4: '30', C4: 'TRUE',
            A5: 'S', B5: '40', C5: 'TRUE',
            D1: '=GROUPBY(A1:A5,B1:B5,SUM,1,1,0,C1:C5)',
        },
    });
    const g = wb.cell('S', ...addrToColRow('D1'));
    const gtxt = Array.isArray(g) ? g.map((r) => r.map(fmtVal).join('|')).join(';') : fmtVal(g);
    // S loses its 20 (filtered) → 40; N keeps both → 40; Total 80
    check('groupby filter', gtxt === 'Region|SUM Amt;N|40;S|40;Total|80');
}
{
    // total_depth=2 → per-prefix subtotals on multi-col row fields
    const wb = book({
        S: {
            A1: 'R', B1: 'City', C1: 'Amt',
            A2: 'N', B2: 'Bos', C2: '10',
            A3: 'N', B3: 'NY', C3: '20',
            A4: 'S', B4: 'Mia', C4: '30',
            A5: 'S', B5: 'Jax', C5: '40',
            D1: '=GROUPBY(A1:B5,C1:C5,SUM,3,2)',
            G1: '=GROUPBY(A1:B5,C1:C5,SUM,3,-2)',
        },
    });
    const t = (v: unknown) =>
        Array.isArray(v) ? (v as unknown[][]).map((r) => r.map(fmtVal).join('|')).join(';') : fmtVal(v);
    check('groupby subtotals', t(wb.cell('S', ...addrToColRow('D1'))) ===
        'R|City|SUM Amt;N|Bos|10;N|NY|20;N|Total|30;S|Jax|40;S|Mia|30;S|Total|70;Total||100');
    // negative depth: grand total + subtotals above their groups
    check('groupby subs top', t(wb.cell('S', ...addrToColRow('G1'))) ===
        'R|City|SUM Amt;Total||100;N|Total|30;N|Bos|10;N|NY|20;S|Total|70;S|Jax|40;S|Mia|30');
}

// ---- number formats ---------------------------------------------------
{
    check('fmt pct', fmtCell(0.125, '0.0%') === '12.5%');
    check('fmt thou', fmtCell(1234567.891, '#,##0.00') === '1,234,567.89');
    check('fmt int', fmtCell(42.7, '0') === '43');
    check('fmt neg paren', fmtCell(-5, '#,##0;(#,##0)') === '(5)');
    check('fmt date', fmtCell(45257, 'm/d/yyyy') === '11/27/2023');
    check('fmt date long', fmtCell(45257, 'd-mmm-yy') === '27-Nov-23');
    check('fmt time', fmtCell(0.5, 'h:mm AM/PM') === '12:00 PM');
    check('fmt currency', fmtCell(9.5, '"$"#,##0.00') === '$9.50');
    check('fmt text passthru', fmtCell('abc', '0.00') === 'abc');
    check('fmt null', fmtCell(null, '0.00') === '');
}

// ---- style round-trip (fmts/borders/merges) ---------------------------
{
    const cells = new Map([['A1', '45257'], ['B2', '=A1*2']]);
    const t = sheetBody(cells, {
        fills: new Map([['B2', 'ABCDEF']]),
        fmts: new Map([['A1', 'm/d/yyyy']]),
        borders: new Map([['B2', 'lrtb+']]),
        merges: ['D1:E3'],
        cf: ['A1:B3|cellIs:greaterThan|5|FF0000|'],
    });
    const text = 'X\n' + t;
    check('fmt round-trip', sheetFmts(text).get('A1') === 'm/d/yyyy');
    check('border round-trip', sheetBorders(text).get('B2') === 'lrtb+');
    check('fill round-trip', sheetFills(text).get('B2') === 'ABCDEF');
    check('merge round-trip', sheetMerges(text).join(',') === 'D1:E3');
    check('cf round-trip', sheetCf(text)[0] === 'A1:B3|cellIs:greaterThan|5|FF0000|');
    check('cells ignore style', sheetCells(text).get('A1') === '45257' && sheetCells(text).get('B2') === '=A1*2');
}

{
    // spilled pivots land in data(), anchor matrix expands over followers
    const cells = sheetCells('P\nE1\t=GROUPBY(B1:B3,C1:C3,SUM)\nB1\ta\nC1\t1\nB2\ta\nC2\t2\nB3\tb\nC3\t5');
    const ev = evalSheets([{ name: 'P', cells }]);
    const csv = sheetCsv(ev, 'P', cells);
    check('csv spill group', csv.includes(',a,3'));
    check('csv spill total', csv.includes('Total,8'));
}

// ---- xlsx export (writes a real workbook; unzip + grep the XML) -----
{
    const cells = new Map([
        ['A1', 'Region'], ['B1', 'Amt'],
        ['A2', 'N'], ['B2', '3'], ['A3', 'S'], ['B3', '4'],
        ['D1', '=SUM(B2:B3)'], ['E1', 'TRUE'],
    ]);
    const buf = exportXlsx([{
        name: 'S',
        cells,
        fills: new Map([['A1', 'FFD700']]),
        fmts: new Map([['B2', '#,##0.00']]),
        borders: new Map([['A1', 'lrtb+']]),
        merges: ['F1:G2'],
        cf: ['B2:B3|cellIs:greaterThan|3|FF0000|'],
    }], (name, c, r) => (name === 'S' && c === 3 && r === 0 ? 7 : null));
    const zip = unzipSync(buf);
    const sh = strFromU8(zip['xl/worksheets/sheet1.xml']);
    const styles = strFromU8(zip['xl/styles.xml']);
    const sstXml = strFromU8(zip['xl/sharedStrings.xml']);
    const wbXml = strFromU8(zip['xl/workbook.xml']);
    check('export: zip parts', !!zip['[Content_Types].xml'] && !!zip['xl/_rels/workbook.xml.rels']);
    check('export: literal', sh.includes('<c r="B2" s="') && sh.includes('<v>3</v>'));
    check('export: formula + cached', sh.includes('<c r="D1"') && sh.includes('<f>SUM(B2:B3)</f><v>7</v>'));
    check('export: bool', sh.includes('<c r="E1"') && sh.includes('t="b"') && sh.includes('<v>1</v>'));
    check('export: shared strings', sstXml.includes('<t xml:space="preserve">Region</t>'));
    check('export: numfmt', styles.includes('formatCode="#,##0.00"'));
    check('export: fill', styles.includes('rgb="FFFFD700"'));
    check('export: border', styles.includes('style="medium"'));
    check('export: merge', sh.includes('<mergeCell ref="F1:G2"/>'));
    check('export: cf', sh.includes('type="cellIs"') && sh.includes('operator="greaterThan"'));
    check('export: recalc', wbXml.includes('fullCalcOnLoad'));
}

// ---- spill-follower reads (Forecasting Power found these) -----------
{
    const wb = book({
        T: {
            A1: '=TRANSPOSE(A3:A5)', // spills 10,20,30 across A1:C1
            D1: '=B1*10', // reads spill follower
            E1: '=SUM(A1:C1)', // range over anchor+followers
            F1: '=A1', // single ref to anchor = implicit intersection
            A3: '10', A4: '20', A5: '30',
        },
    });
    check('spill follower read', cv(wb, 'T', 'D1') === '200');
    check('spill range sum', cv(wb, 'T', 'E1') === '60');
    check('anchor implicit intersect', cv(wb, 'T', 'F1') === '10');
}
{
    // a real cell in the spill rect blocks it → #SPILL! at anchor and
    // on reads of the would-be followers
    const wb = book({
        T: { A1: '=SEQUENCE(3)', A2: 'x', B1: '=A2' },
    });
    check('blocked spill anchor', cv(wb, 'T', 'A1') === '#SPILL!');
}
{
    // styled-empty cells carry raw '', they read blank and don't
    // block or shadow a spill (xlsx keeps them for fills/borders)
    const wb = book({
        T: { A1: '=TRANSPOSE(A3:A5)', B1: '', C1: '', D1: '=C1*2', A3: '10', A4: '20', A5: '30' },
    });
    check('styled-empty no block', cv(wb, 'T', 'A1') === '10');
    check('styled-empty follower read', cv(wb, 'T', 'D1') === '60');
}
// ---- COUNTIFS / empty-range aggregates (Forecasting Power) ----------
{
    const wb = book({
        T: {
            A1: '2024', A2: '2025', A3: '2024', B1: 'x', B2: 'y', B3: 'x',
            C1: '=COUNTIFS(A1:A3,2024)',
            C2: '=COUNTIFS(A1:A3,2024,B1:B3,"x")',
            C3: '=COUNTIFS(A1:A3,">2020",B1:B3,"<>x")',
            D1: '=MAX(E1:E3)', // all-text range → 0, not #DIV/0!
            E1: 'a', E2: 'b', E3: 'c',
            D2: '=AVERAGE(E1:E3)', // no numbers → #DIV/0!
            D3: '=PRODUCT(E1:E3)', // empty product → 1
        },
    });
    check('countifs basic', cv(wb, 'T', 'C1') === '2');
    check('countifs multi-pair', cv(wb, 'T', 'C2') === '2');
    check('countifs ops', cv(wb, 'T', 'C3') === '1');
    check('max of text range = 0', cv(wb, 'T', 'D1') === '0');
    check('average of text range', cv(wb, 'T', 'D2') === '#DIV/0!');
    check('product of text range = 1', cv(wb, 'T', 'D3') === '1');
}

// ---- structural edits: insert/delete rows+cols -------------------------
{
    const base = 'S\nA1\t10\nA2\t20\nB1\t=A1+A2\nC5\t=SUM(A1:C10)';
    const ic = sheetCells(sheetShift(base, 'row', 0, 1));
    check('ins row shifts cells', ic.get('A2') === '10' && ic.get('A3') === '20');
    check('ins row remaps formula', ic.get('B2') === '=A2+A3');
    check('ins row remaps range', ic.get('C6') === '=SUM(A2:C11)');

    const dc = sheetCells(sheetShift(base, 'row', 1, -1));
    check('del row drops cells', dc.get('A2') === undefined && dc.get('A1') === '10');
    check('del row ref dies', dc.get('B1') === '=A1+#REF!');
    check('del row shrinks range', dc.get('C4') === '=SUM(A1:C9)');

    const cin = sheetCells(sheetShift(base, 'col', 0, 1));
    check('ins col remaps', cin.get('C1') === '=B1+B2' && cin.get('D5') === '=SUM(B1:D10)');
    const cdc = sheetCells(sheetShift(base, 'col', 1, -1));
    check('del col drops cell', cdc.get('B1') === undefined);
    check('del col range shrinks', cdc.get('B5') === '=SUM(A1:B10)');

    // whole-row/col + absolute refs
    const wr = 'S\nA1\t=SUM(A:A)+SUM(2:2)+$A$2';
    const wc = sheetCells(sheetShift(wr, 'row', 0, 1));
    check('whole-col range survives row ins', wc.get('A2') === '=SUM(A:A)+SUM(3:3)+$A$3');

    // styles + merges ride along
    const st = 'S\nA1\t10\tFF0000\n@merge\tA1:B2';
    const shifted = sheetShift(st, 'row', 0, 1);
    check('ins row moves fill', shifted.includes('A2\t10\tFF0000'));
    check('ins row shifts merge', shifted.includes('@merge\tA2:B3'));

    // refs to OTHER sheets never move under this sheet's edit
    const other = 'T\nA1\t=S!A1+S!A3';
    check('other-sheet refs untouched', sheetCells(sheetShift(other, 'col', 0, 1)).get('B1') === '=S!A1+S!A3');
    const remap = remapRefsForSheet('S', 'row', 0, 1);
    check('named-sheet remap', remap('S!A1+B2') === 'S!A2+B3');
}
// ---- sort --------------------------------------------------------------
{
    const data = 'S\nA1\tname\nA2\tc\nA3\ta\nA4\tb\nB1\tx\nB2\t30\nB3\t10\nB4\t20\nC1\t=out';
    // rows 2-4 sort by col A (names), keys as evaluated scalars
    const asc = sheetCells(sheetSort(data, { c1: 0, r1: 1, c2: 1, r2: 3 }, ['c', 'a', 'b'], 1));
    check('sort asc reorders rows', asc.get('A2') === 'a' && asc.get('A3') === 'b' && asc.get('A4') === 'c');
    check('sort carries the row', asc.get('B2') === '10' && asc.get('B3') === '20' && asc.get('B4') === '30');
    check('sort leaves outside cells', asc.get('A1') === 'name' && asc.get('C1') === '=out');
    const dsc = sheetCells(sheetSort(data, { c1: 0, r1: 1, c2: 1, r2: 3 }, ['c', 'a', 'b'], -1));
    check('sort desc', dsc.get('A2') === 'c' && dsc.get('A4') === 'a');
    // numeric keys rank numbers; type order never flips
    const num = sheetCells(sheetSort(data, { c1: 0, r1: 1, c2: 1, r2: 3 }, [30, 10, 20], 1));
    check('sort numeric keys', num.get('B2') === '10' && num.get('B3') === '20' && num.get('B4') === '30');
    const bl = sheetCells(sheetSort('S\nA1\tx\nA2\ty\nA3\t5', { c1: 0, r1: 0, c2: 0, r2: 2 }, ['x', 'y', 5], -1));
    check('sort types desc: num first', bl.get('A1') === '5' && bl.get('A2') === 'y' && bl.get('A3') === 'x');
    // fills ride along
    const st = sheetSort('S\nA1\t2\tFF0000\nA2\t1\t00FF00', { c1: 0, r1: 0, c2: 0, r2: 1 }, [2, 1], 1);
    check('sort moves fills', st.includes('A1\t1\t00FF00') && st.includes('A2\t2\tFF0000'));
}
{
    // style writes, fmt codes, fills, styled-empties, clearing
    const t = 'S\nA1\t0.125\nB2\t9';
    check('fmt write', sheetStyleSet(t, ['A1'], 'fmt', '0.0%').includes('A1\t0.125\t\t0.0%'));
    const fe = sheetStyleSet(t, ['C3'], 'fill', 'ffd166');
    check('fill writes styled-empty', fe.includes('C3\t\tffd166'));
    check('fill round-trips', sheetFills(fe).get('C3') === 'ffd166');
    check('clearing removes field', !sheetStyleSet(t, ['A1'], 'fmt', '0.0%').includes('B2\t9\t\t'));
}
{ // column widths
    const t = sheetColWSet('S\nA1\t1\n', 1, 140);
    check('colw writes directive', t.includes('@colw\tB\t140'));
    check('colw parses', sheetColW(t).get(1) === 140);
    check('colw not a cell', sheetCells(t).size === 1 && !sheetCells(t).has('@colw'));
    const shifted = sheetShift(t, 'col', 0, 1);
    check('colw shifts on insert', sheetColW(shifted).get(2) === 140 && !sheetColW(shifted).has(1));
    const killed = sheetShift(t, 'col', 1, -1);
    check('colw dies in deleted col', !sheetColW(killed).has(1));
    const round = sheetColWSet(t, 1, null);
    check('colw clears', !round.includes('@colw'));
    const minw = sheetColWSet('S\nA1\t1\n', 0, 5);
    check('colw clamps ≥24', sheetColW(minw).get(0) === 24);
    // xlsx round-trip: export <cols>, re-import same px
    const buf = exportXlsx([{ name: 'S', cells: new Map([['A1', '1']]), fills: new Map(), fmts: new Map(), borders: new Map(), merges: [], colw: new Map([[0, 140], [1, 140], [3, 50]]), cf: [] }]);
    const shelf = strFromU8(unzipSync(buf)['xl/worksheets/sheet1.xml']);
    check('xlsx emits col runs', /<col min="1" max="2"[^/]*customWidth/.test(shelf) && /<col min="4" max="4"/.test(shelf));
}
{ // borders
    const t = sheetBorder('S\nA1\t1\nB1\t2\nA2\t3\nB2\t4\n', { c1: 0, r1: 0, c2: 1, r2: 1 }, 'outline');
    check('outline corners', sheetBorders(t).get('A1') === 'lt' && sheetBorders(t).get('B2') === 'rb');
    check('outline edges', sheetBorders(t).get('B1') === 'rt' && sheetBorders(t).get('A2') === 'lb');
    const t3 = sheetBorder('S\nA1\t1\nB1\t2\nC1\t3\nA2\t4\nB2\t5\nC2\t6\nA3\t7\nB3\t8\nC3\t9\n', { c1: 0, r1: 0, c2: 2, r2: 2 }, 'outline');
    check('outline leaves interior', !sheetBorders(t3).has('B2'));
    const tall = sheetBorder(t3, { c1: 0, r1: 0, c2: 2, r2: 2 }, 'all');
    check('all boxes interior', sheetBorders(tall).get('B2') === 'lrtb');
    const none = sheetBorder(tall, { c1: 0, r1: 0, c2: 2, r2: 2 }, 'none');
    check('none clears', sheetBorders(none).size === 0);
    check('border tracks rows on insert', sheetBorders(sheetShift(t3, 'row', 1, 1)).get('B4') === 'b');
    check('border shifts on col delete', sheetBorders(sheetShift(t3, 'col', 1, -1)).get('B1') === 'rt');
}
{ // merges
    const m = sheetMergeSet('S\nA1\t1\nB1\t2\nA2\t3\nB2\t4\n', { c1: 0, r1: 0, c2: 1, r2: 0 }, true);
    check('merge writes @merge', sheetMerges(m).includes('A1:B1'));
    check('merge noops on one cell', sheetMerges(sheetMergeSet(m, { c1: 0, r1: 0, c2: 0, r2: 0 }, true)).includes('A1:B1'));
    const mm = sheetMergeSet(m, { c1: 0, r1: 0, c2: 2, r2: 0 }, true);
    check('merge replaces overlap', sheetMerges(mm).length === 1 && sheetMerges(mm)[0] === 'A1:C1');
    check('unmerge removes', sheetMerges(sheetMergeSet(mm, { c1: 1, r1: 0, c2: 1, r2: 0 }, false)).length === 0);
    check('merge survives shift', sheetMerges(sheetShift(mm, 'row', 0, 1))[0] === 'A2:C2');
}
{ // freeze panes
    const f = sheetFreezeSet('S\nA1\t1\nB2\t2\n', 2, 1);
    check('freeze writes @freeze', /@freeze\t2\t1/.test(f));
    const fp = sheetFreeze(f);
    check('freeze parses', fp?.rows === 2 && fp?.cols === 1);
    check('freeze not a cell', sheetCells(f).size === 2);
    check('freeze clears', sheetFreeze(sheetFreezeSet(f, 0, 0)) === null);
    check('freeze survives shift', sheetFreeze(sheetShift(f, 'row', 0, 1))?.rows === 2);
    // xlsx round-trip: <pane> out, freeze back in
    const fbuf = exportXlsx([{ name: 'S', cells: new Map([['A1', '1']]), fills: new Map(), fmts: new Map(), borders: new Map(), merges: [], cf: [], freeze: { rows: 1, cols: 2 } }]);
    const fws = strFromU8(unzipSync(fbuf)['xl/worksheets/sheet1.xml']);
    check('xlsx emits frozen pane', /<pane[^>]*xSplit="2"[^>]*ySplit="1"[^>]*state="frozen"/.test(fws) && /topLeftCell="C2"/.test(fws));
    if (typeof DOMParser !== 'undefined') {
        const fre = readXlsx(fbuf)[0];
        check('xlsx freeze re-imports', fre.freeze?.rows === 1 && fre.freeze?.cols === 2);
    }
}
{ // row heights
    const h = sheetRowHSet('S\nA1\t1\nA2\t2\n', 0, 60);
    check('rowh writes', /@rowh\t1\t60/.test(h));
    check('rowh parses', sheetRowH(h).get(0) === 60);
    check('rowh not a cell', sheetCells(h).size === 2);
    check('rowh clears', sheetRowH(sheetRowHSet(h, 0, null)).size === 0);
    check('rowh clamps ≥12', sheetRowH(sheetRowHSet('S\nA1\t1\n', 0, 4)).get(0) === 12);
    check('rowh shifts on insert', sheetRowH(sheetShift(h, 'row', 0, 1)).get(1) === 60);
    check('rowh dies in deleted row', sheetRowH(sheetShift(h, 'row', 0, -1)).size === 0);
    // xlsx round-trip: <row ht customHeight> out
    const hbuf = exportXlsx([{ name: 'S', cells: new Map([['A1', '1']]), fills: new Map(), fmts: new Map(), borders: new Map(), merges: [], cf: [], rowh: new Map([[0, 60]]) }]);
    const hws = strFromU8(unzipSync(hbuf)['xl/worksheets/sheet1.xml']);
    check('xlsx emits row ht', /<row r="1" ht="45\.00" customHeight="1">/.test(hws));
}
// ---------------- fonts: b/i/u + color, 'biu#RRGGBB' spec ----------------
{
    let t = 'S\nA1\tx\n';
    t = sheetFont(t, { c1: 0, r1: 0, c2: 1, r2: 1 }, { flag: 'b', on: true });
    check('font writes b spec', sheetFonts(t).get('A1') === 'b');
    check('font styled-empty', sheetFonts(t).get('B2') === 'b');
    t = sheetFont(t, { c1: 0, r1: 0, c2: 0, r2: 0 }, { flag: 'i', on: true });
    check('font merges flags', sheetFonts(t).get('A1') === 'bi');
    t = sheetFont(t, { c1: 0, r1: 0, c2: 0, r2: 0 }, { color: 'ff0000' });
    check('font color', sheetFonts(t).get('A1') === 'bi#FF0000');
    t = sheetFont(t, { c1: 0, r1: 0, c2: 0, r2: 0 }, { flag: 'b', on: false });
    check('font untoggle keeps rest', sheetFonts(t).get('A1') === 'i#FF0000');
    t = sheetFont(t, { c1: 0, r1: 0, c2: 0, r2: 0 }, { color: null });
    check('font color clear', sheetFonts(t).get('A1') === 'i');
    t = sheetFont(t, { c1: 0, r1: 0, c2: 0, r2: 0 }, { clear: true });
    check('font clear', !sheetFonts(t).has('A1'));
    check('font css', fontSpecCss('bi#FF0000') === 'font-weight:600;font-style:italic;color:#FF0000;');
    // spec survives shift + sort
    const f = 'S\nA1\ta\t\t\t\tb\nA2\tb\nB1\t1\nB2\t2\n';
    check('font shifts', sheetFonts(sheetShift(f, 'row', 0, 1)).get('A2') === 'b');
    const fs = sheetSort(f, { c1: 0, r1: 0, c2: 1, r2: 1 }, ['b', 'a'], 1);
    check('font sorts with row', sheetFonts(fs).get('A2') === 'b');
    // xlsx round-trip: <font><b/><i/><color> out
    const fbuf = exportXlsx([{ name: 'S', cells: new Map([['A1', 'x']]), fills: new Map(), fmts: new Map(), borders: new Map(), merges: [], cf: [], fonts: new Map([['A1', 'bi#FF0000']]) }]);
    const fst = strFromU8(unzipSync(fbuf)['xl/styles.xml']);
    check('xlsx emits font', /<font><b\/><i\/><sz val="11"\/><color rgb="FFFF0000"\/>/.test(fst));
    check('xlsx xf applyFont', /fontId="1"[^>]*applyFont="1"/.test(fst));
}
// ---------------- alignment: 'l'|'c'|'r' seventh field ----------------
{
    const a0 = 'S\nA1\tx\n';
    let t = sheetStyleSet(a0, ['A1'], 'align', 'c');
    check('align writes', sheetAligns(t).get('A1') === 'c');
    check('align line shape', t.includes('A1\tx\t\t\t\t\tc'));
    t = sheetStyleSet(t, ['A1'], 'align', null);
    check('align clears', !sheetAligns(t).has('A1'));
    // survives shift + sort
    const sh = 'S\nA1\tx\t\t\t\t\tr\nA2\ty\n';
    check('align shifts', sheetAligns(sheetShift(sh, 'row', 0, 1)).get('A2') === 'r');
    const so = sheetSort(sh, { c1: 0, r1: 0, c2: 0, r2: 1 }, ['y', 'x'], 1);
    check('align sorts with row', sheetAligns(so).get('A2') === 'r');
    // xlsx emit
    const abuf = exportXlsx([{ name: 'S', cells: new Map([['A1', 'x']]), fills: new Map(), fmts: new Map(), borders: new Map(), merges: [], cf: [], aligns: new Map([['A1', 'c']]) }]);
    const ast = strFromU8(unzipSync(abuf)['xl/styles.xml']);
    check('xlsx emits alignment', /<alignment horizontal="center"\/>/.test(ast) && /applyAlignment="1"/.test(ast));
}
// ---------------- hidden rows/cols: @hider / @hidec ----------------
{
    const h0 = 'S\nA1\tx\nB1\ty\nA2\tz\n';
    let t = sheetHideSet(h0, 'row', [1], true);
    t = sheetHideSet(t, 'col', [1], true);
    check('hide writes', sheetHideRows(t).has(1) && sheetHideCols(t).has(1));
    check('hide not cells', sheetCells(t).size === 3);
    t = sheetHideSet(t, 'row', [1], false);
    check('unhide row', !sheetHideRows(t).size && sheetHideCols(t).has(1));
    check('hide lines gone', !t.includes('@hider'));
    // hidden indices shift/die with structural edits
    t = sheetHideSet(h0, 'row', [2], true);
    check('hider shifts on insert', sheetHideRows(sheetShift(t, 'row', 0, 1)).has(3));
    check('hider dies in deleted row', !sheetHideRows(sheetShift(t, 'row', 2, -1)).size);
    t = sheetHideSet(h0, 'col', [0], true);
    check('hidec shifts on insert', sheetHideCols(sheetShift(t, 'col', 0, 1)).has(1));
    // xlsx emit
    const hbuf = exportXlsx([{ name: 'S', cells: new Map([['A1', 'x']]), fills: new Map(), fmts: new Map(), borders: new Map(), merges: [], cf: [], hider: new Set([1]), hidec: new Set([2]) }]);
    const hws = strFromU8(unzipSync(hbuf)['xl/worksheets/sheet1.xml']);
    check('xlsx emits hidden row', /<row r="2" hidden="1">/.test(hws));
    check('xlsx emits hidden col', /<col min="3" max="3" hidden="1"\/>/.test(hws));
}
// ---------------- sticky notes: @note ----------------
{
    const n0 = 'S\nA1\tx\nA2\ty\n';
    let t = sheetNoteSet(n0, 'B3', 'hi\nthere\ttab');
    check('note writes', sheetNotes(t).get('B3') === 'hi\nthere\ttab');
    check('note line json', t.includes('@note\tB3\t"hi\\nthere\\ttab"'));
    check('note not a cell', sheetCells(t).size === 2);
    t = sheetNoteSet(t, 'B3', null);
    check('note deletes', !sheetNotes(t).size && !t.includes('@note'));
    t = sheetNoteSet(n0, 'A1', 'keep');
    check('note shifts', sheetNotes(sheetShift(t, 'row', 0, 1)).get('A2') === 'keep');
    const so = sheetSort(sheetNoteSet(n0, 'A2', 'n2'), { c1: 0, r1: 0, c2: 0, r2: 1 }, ['y', 'x'], 1);
    check('note sorts with row', sheetNotes(so).get('A1') === 'n2');
}
// ---------------- wrap text: 'w' eighth field ----------------
{
    const w0 = 'S\nA1\tx\nA2\ty\n';
    let t = sheetStyleSet(w0, ['A1'], 'wrap', 'w');
    check('wrap writes', sheetWraps(t).has('A1'));
    check('wrap line shape', t.includes('A1\tx\t\t\t\t\t\tw'));
    t = sheetStyleSet(t, ['A1'], 'wrap', null);
    check('wrap clears', !sheetWraps(t).has('A1'));
    const w1 = 'S\nA1\tx\t\t\t\t\t\tw\nA2\ty\n';
    check('wrap shifts', sheetWraps(sheetShift(w1, 'row', 0, 1)).has('A2'));
    const so = sheetSort(w1, { c1: 0, r1: 0, c2: 0, r2: 1 }, ['y', 'x'], 1);
    check('wrap sorts with row', sheetWraps(so).has('A2'));
    const wbuf = exportXlsx([{ name: 'S', cells: new Map([['A1', 'x']]), fills: new Map(), fmts: new Map(), borders: new Map(), merges: [], cf: [], wraps: new Set(['A1']) }]);
    const wst = strFromU8(unzipSync(wbuf)['xl/styles.xml']);
    check('xlsx emits wrapText', /<alignment wrapText="1"\/>/.test(wst) && /applyAlignment="1"/.test(wst));
}
// ---------------- conditional format authoring: sheetCfSet ----------------
{
    const c0 = 'S\nA1\t5\nA2\t12\n';
    let t = sheetCfSet(c0, { c1: 0, r1: 0, c2: 0, r2: 1 }, 'cellIs:greaterThan|10|fc8a8a|');
    check('cf rule writes', t.includes('@cf\tA1:A2|cellIs:greaterThan|10|fc8a8a|'));
    check('cf parses back', sheetCf(t)[0] === 'A1:A2|cellIs:greaterThan|10|fc8a8a|');
    check('cf not a cell', sheetCells(t).size === 2);
    // same-sqref rule replaces; different sqref coexists
    t = sheetCfSet(t, { c1: 0, r1: 0, c2: 0, r2: 1 }, 'cellIs:lessThan|0|a8d8f0|');
    check('cf replaces same sqref', sheetCf(t).length === 1 && sheetCf(t)[0].includes('lessThan'));
    t = sheetCfSet(t, { c1: 0, r1: 0, c2: 0, r2: 0 }, 'cellIs:equal|5|ffd166|');
    check('cf single-addr sqref', t.includes('@cf\tA1|cellIs:equal|5|ffd166|'));
    t = sheetCfSet(t, { c1: 0, r1: 0, c2: 0, r2: 1 }, null);
    check('cf clears exact range', sheetCf(t).length === 1 && sheetCf(t)[0].startsWith('A1|'));
    // shift remaps cf sqrefs
    const sh = sheetShift('S\nA1\tx\n@cf\tA1:B2|cellIs:greaterThan|3|ff0000|', 'row', 0, 1);
    check('cf shifts', sheetCf(sh)[0].startsWith('A2:B3|'));
}
// ---------------- data validation: @dv ----------------
{
    const d0 = 'S\nA1\tx\n';
    let t = sheetDvSet(d0, { c1: 0, r1: 0, c2: 0, r2: 2 }, ['a', 'b', 'c']);
    check('dv writes', t.includes('@dv\tA1:A3\t["a","b","c"]'));
    check('dv parses', JSON.stringify(sheetDv(t)) === '[["A1:A3",["a","b","c"]]]');
    check('dv not a cell', sheetCells(t).size === 1);
    t = sheetDvSet(t, { c1: 0, r1: 0, c2: 0, r2: 2 }, ['x', 'y']);
    check('dv replaces', sheetDv(t)[0][1].join() === 'x,y');
    check('dv shifts', sheetDv(sheetShift(t, 'row', 0, 1))[0][0] === 'A2:A4');
    t = sheetDvSet(t, { c1: 0, r1: 0, c2: 0, r2: 2 }, null);
    check('dv clears', !sheetDv(t).length && !t.includes('@dv'));
    const dbuf = exportXlsx([{ name: 'S', cells: new Map([['A1', 'a']]), fills: new Map(), fmts: new Map(), borders: new Map(), merges: [], cf: [], dv: [['A1:A3', ['a', 'b']]] }]);
    const dws = strFromU8(unzipSync(dbuf)['xl/worksheets/sheet1.xml']);
    check('xlsx emits dataValidation', /<dataValidation type="list" allowBlank="1" sqref="A1:A3"><formula1>&quot;a,b&quot;<\/formula1>/.test(dws));
}
// ---------------- autofilter: @af ----------------
{
    const a0 = 'S\nA1\th\nA2\tx\nA3\ty\n';
    let t = sheetAfSet(a0, { c1: 0, r1: 0, c2: 1, r2: 2 });
    check('af writes', t.includes('@af\tA1:B3'));
    check('af parses', sheetAf(t)?.sqref === 'A1:B3');
    t = sheetAfRule(t, 1, ['v1', 'v2']);
    check('af rule writes', JSON.stringify(sheetAf(t)?.rules) === '{"1":["v1","v2"]}');
    check('af not a cell', sheetCells(t).size === 3);
    // col insert left of the region moves the sqref; relative offsets
    // are unchanged. Insert inside the region re-keys offsets past it.
    check('af shifts whole', sheetAf(sheetShift(t, 'col', 0, 1))?.sqref === 'B1:C3'
        && JSON.stringify(sheetAf(sheetShift(t, 'col', 0, 1))?.rules) === '{"1":["v1","v2"]}');
    const amid = sheetAf(sheetShift(t, 'col', 1, 1));
    check('af shifts inside', amid?.sqref === 'A1:C3' && JSON.stringify(amid.rules) === '{"2":["v1","v2"]}');
    t = sheetAfRule(t, 1, null);
    check('af rule clears', JSON.stringify(sheetAf(t)?.rules) === '{}');
    t = sheetAfSet(t, null);
    check('af removes', sheetAf(t) === null && !t.includes('@af'));
    const abuf = exportXlsx([{ name: 'S', cells: new Map([['A1', 'a']]), fills: new Map(), fmts: new Map(), borders: new Map(), merges: [], cf: [], af: { sqref: 'A1:B3', rules: { 1: ['x'] } } }]);
    const aws = strFromU8(unzipSync(abuf)['xl/worksheets/sheet1.xml']);
    check('xlsx emits autoFilter', /<autoFilter ref="A1:B3"><filterColumn colId="1"><filters><filter val="x"\/><\/filters><\/filterColumn><\/autoFilter>/.test(aws));
    // autoFilter must precede mergeCells per the worksheet schema
    check('autoFilter before merges', aws.indexOf('<autoFilter') < aws.indexOf('</sheetData>') + 100);
    // @contains: flattens to OR'd wildcard customFilters
    const abuf2 = exportXlsx([{ name: 'S', cells: new Map([['A1', 'a']]), fills: new Map(), fmts: new Map(), borders: new Map(), merges: [], cf: [], af: { sqref: 'A1:B3', rules: { 0: ['x', '@contains:ee'] } } }]);
    const aws2 = strFromU8(unzipSync(abuf2)['xl/worksheets/sheet1.xml']);
    check('xlsx customFilters', /<customFilters and="0"><customFilter operator="equal" val="x"\/><customFilter operator="equal" val="\*ee\*"\/><\/customFilters>/.test(aws2));
}
process.exit(failed ? 1 : 0);
