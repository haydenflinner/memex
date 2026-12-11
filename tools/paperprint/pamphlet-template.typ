#set page(
  width: 396pt,
  height: 612pt,
  binding: left,
  // The fore-edge is the generous margin. The vine lives there; the spine
  // side stays narrow and quiet.
  margin: (inside: 10mm, outside: 30mm, top: 13mm, bottom: 15mm),
  header: context {
    let n = counter(page).get().first()
    if n >= 3 and n <= 15 and n != 14 {
      let title = if n <= 11 { "A MODEST PROPOSAL" } else if n == 12 { "NOTES" } else if n == 13 { "COLOPHON" } else { "TLDR" }
      let even = n - 2 * calc.floor(n / 2) == 0
      let head = text(size: 7.4pt, fill: luma(88), tracking: 0.08em)[#title]
      if even { align(left)[#head] } else { align(right)[#head] }
    }
  },
  footer: context {
    let n = counter(page).get().first()
    if n >= 3 and n <= 15 and n != 14 {
      let refs = (%%REFS%%,)
      let cite = refs.at(n - 1)
      let even = n - 2 * calc.floor(n / 2) == 0
      let folio = box(width: 6mm, height: 4mm)[
        #align(right + horizon)[#str(n)]
      ]
      if cite == "" {
        if even {
          align(left)[#text(size: 9pt, fill: luma(70))[#folio]]
        } else {
          align(right)[#text(size: 9pt, fill: luma(70))[#folio]]
        }
      } else {
        if even {
          align(left)[#text(size: 9pt, fill: luma(70))[#folio #h(1fr) #cite]]
        } else {
          align(right)[#text(size: 9pt, fill: luma(70))[#cite #h(1fr) #folio]]
        }
      }
    }
  },
  background: context {
    let n = counter(page).get().first()
    if n >= 3 and n <= 15 and n != 14 {
      let vinefile = "flora-" + str(n) + ".png"
      let even = n - 2 * calc.floor(n / 2) == 0
      let vx = if even { 0mm } else { 79.7mm }
      place(top + left, dx: vx, dy: 0mm)[#image(vinefile, width: 60mm)]
    }
  },
)
#set text(font: "Libertinus Serif", size: %%SIZE%%pt, lang: "en")
#set par(justify: true, leading: 0.55em, first-line-indent: 1.15em)

// Outer front cover: the three-pence facsimile. SCAN2DX is computed
// from the ink-mass centroid, so the printed visual weight is centered
// rather than the noisy scan rectangle.
#align(center + horizon)[#move(dx: %%SCAN2DX%%mm)[#image("scan2-print.jpg", width: 100%)]]
#pagebreak()

// Inside cover: the 1729 long-title scan, clipped to its printed measure.
// SCAN1DX uses the same ink-mass visual centering measurement.
#align(center + horizon)[
  #move(dx: %%SCAN1DX%%mm)[#image("scan1-print.jpg", width: 90mm)]
  #v(2.5mm)
  #move(dx: -10mm)[
    #align(center)[#text(size: 9pt)[Reprinted in 2026 by https://vannevar.tech/ in Marietta, Ohio]]
    #v(3mm)
    #align(center)[#image("vannevar-qr.svg", width: 18mm)]
  ]
]
#pagebreak()

#align(center)[#line(length: 34mm, stroke: 0.55pt)]
#v(1mm)

%%BODY%%

#pagebreak()
#align(center)[#text(size: 13pt, weight: "bold")[Notes]]
#v(0.7mm)
#align(center)[#line(length: 30mm, stroke: 0.55pt)]
#v(2mm)
#block[
#set text(size: 9.1pt)
#set par(justify: false, leading: 0.38em, first-line-indent: 0em)
%%NOTES%%
]

#pagebreak()
#align(center)[#text(size: 13pt, weight: "bold")[Colophon and folding]]
#v(0.7mm)
#align(center)[#line(length: 30mm, stroke: 0.55pt)]
#v(1fr)
#block[
#set text(size: 10.1pt)
#set par(justify: false, leading: 0.46em, first-line-indent: 0em)
#grid(columns: (8mm, 1fr), column-gutter: 2mm, row-gutter: 0.42em,
  [#strong[set]], [Typst · verified Nina extraction · 23 repairs · 8 notes],
  [#strong[flora]], [Nina florilegium · per-page seeds · vector plates],
  [#strong[print]], [paperprint.lina · letter sheets · short-edge duplex],
)
#v(2mm)
#grid(columns: (3em, 1fr), row-gutter: 0.68em,
  [#strong[1.] #box(width: 7.5pt, height: 7.5pt, stroke: 0.8pt, fill: none, baseline: 15%)], [Collate S1–S4: spine ticks step downward in order.],
  [#strong[2.] #box(width: 7.5pt, height: 7.5pt, stroke: 0.8pt, fill: none, baseline: 15%)], [On S1 and S4, hold sheet to light: registration flowers align; offset is duplex drift.],
  [#strong[3.] #box(width: 7.5pt, height: 7.5pt, stroke: 0.8pt, fill: none, baseline: 15%)], [Fold at the dashed center ticks, odd right-hand spread outward; crease center → edges.],
  [#strong[4.] #box(width: 7.5pt, height: 7.5pt, stroke: 0.8pt, fill: none, baseline: 15%)], [Nest S1 outside → S4 innermost; spine folds flush.],
  [#strong[5.] #box(width: 7.5pt, height: 7.5pt, stroke: 0.8pt, fill: none, baseline: 15%)], [Open the center spread once; press the fold flat.],
  [#strong[6.] #box(width: 7.5pt, height: 7.5pt, stroke: 0.8pt, fill: none, baseline: 15%)], [Rubber-band the spine. No staples, thread, or glue.],
)
#v(2.4mm)
#grid(columns: (auto, 34mm, auto, 16mm), column-gutter: 2mm, align: bottom,
  [#text(size: 8.4pt)[QA complete · signed]], [#line(length: 34mm, stroke: 0.5pt)],
  [#text(size: 8.4pt)[date]], [#line(length: 16mm, stroke: 0.5pt)]
)
#v(2mm)
#grid(columns: (18mm, 1fr), column-gutter: 2mm, row-gutter: 0.28em,
  [※ p. N], [endnote return],
  [☞ § n], [TLDR line n],
  [no mark], [no back-reference],
  [spine bits], [1 start · 4-bit Gray sheet index MSB-first · parity · 00 · 1 stop],
  [bit ink], [bar = 1 · gap = 0],
)
]
#v(1fr)
%%PADS%%
#pagebreak()

// TLDR: a narrative-order outline index, closing the reading matter.
#v(2mm)
#align(center)[#text(size: 15pt, weight: "bold")[TLDR]]
#v(0.8mm)
#align(center)[#text(size: 10.9pt, style: "italic")[the whole argument, in reading order]]
#v(3mm)
#block[
#set text(size: 8.9pt)
#set par(justify: false, leading: 0.43em, first-line-indent: 0em)
%%TLDR%%
]
#v(1mm)
#align(center)[#text(size: 7.5pt, fill: luma(80))[Page numbers are the printed folios of this edition. A manicule and section sign ☞ § n in a footer cite TLDR line n; ※ marks an endnote.]]
#pagebreak()

// Modern publisher page: plain by design.
#v(10mm)
#align(center)[
#block(width: 88%, stroke: 1.1pt, inset: 7mm)[
#align(center)[
#text(size: 9pt, weight: "bold")[THE SATIRE THAT STILL BITES]
#v(4mm)
#text(size: 15pt, weight: "bold")[Jonathan Swift has a growth hack for Ireland.]
#v(2.5mm)
#text(size: 11pt)[It is disruptive. It is scalable.#linebreak()It is absolutely not okay.]
#v(5mm)
#text(size: 9.5pt)[First sold for three pence in 1729, #emph[A Modest Proposal] remains the deadpan masterclass in policy horror: one reasonable voice, one monstrous spreadsheet, zero shame.]
#v(4mm)
#text(size: 9.5pt)[Read it before your next strategy retreat.]
#v(5mm)
#text(size: 11pt, weight: "bold")[NOT A COOKBOOK.]
#v(5mm)
#text(size: 8pt)[large-print folding edition · three pence not accepted#linebreak()#link("https://vannevar.tech/")[`https://vannevar.tech/`]]
]
]
#v(5mm)
#image("provenance-qr.svg", width: 34mm)
#v(1.5mm)
#text(size: 6.3pt, font: "Libertinus Mono")[`https://nina.family/nina/reference/a-modest-proposal`]
#linebreak()
#text(size: 5.8pt, font: "Libertinus Mono")[`#?pin=v1.A-ixk_H71vyq1QEE2Z6hlKqU0MAp2gu9o7ar7fHyxD7qoQM`]
]
