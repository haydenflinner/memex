// The link card of /printers (1200 × 630 at --ppi 144). The chart and the
// figures come from printers-card.mjs, which runs the page's own model.
#let f = json("printers-card.json")
#set page(width: 600pt, height: 315pt, margin: 0pt, fill: white)
#set text(font: "Helvetica Neue", fill: rgb("#0b0c0e"))
#let accent = rgb("#9f0f80")
#place(top + left, rect(width: 100%, height: 5pt, fill: accent))
#place(top + left, dx: 26pt, dy: 24pt, block(width: 282pt)[
  #text(size: 8.5pt, tracking: 0.08em, fill: accent, weight: "bold")[THE OFFICE · 5 DECEMBER 2026]
  #v(3pt)
  #text(font: "Libertinus Serif", size: 27pt, weight: "bold")[Is it worth moving \ the printer?]
  #v(0pt)
  #text(size: 12pt)[Four ways to print 7 sheets a day, priced in money, minutes and refills.]
  #v(10pt)
  #grid(columns: (auto, 1fr), column-gutter: 8pt, row-gutter: 7pt,
    text(size: 20pt, weight: "bold", fill: accent)[#f.savedHours h],
    align(horizon, text(size: 9.5pt)[a year back with the bottle printer in the room]),
    text(size: 20pt, weight: "bold", fill: accent)[\$#f.savedMoney],
    align(horizon, text(size: 10pt)[a year less on ink]),
    text(size: 20pt, weight: "bold")[#f.refillsNow → #f.refillsB],
    align(horizon, text(size: 10pt)[tray refills a year, with a used office laser]),
  )
])
#place(bottom + left, dx: 26pt, dy: -18pt, text(size: 11pt, weight: "bold", fill: accent)[vannevar.tech/printers])
#place(top + right, dx: -14pt, dy: 30pt, image("printers-chart.svg", width: 268pt))
#place(bottom + right, dx: -20pt, dy: -18pt, text(size: 8.5pt, fill: luma(80))[total a year, money + time at \$30/h · sliders on the page])
