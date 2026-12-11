// The link card of /exotic-4 (1200 × 630 at --ppi 144). The two SVGs are
// written by exotic-4-card.mjs from the page's own code and data.
#set page(width: 600pt, height: 315pt, margin: 0pt, fill: white)
#set text(font: "Helvetica Neue", fill: rgb("#0b0c0e"))
#let accent = rgb("#9f0f80")

#place(top + left, rect(width: 100%, height: 5pt, fill: accent))
#place(top + left, dx: 26pt, dy: 22pt, block(width: 340pt)[
  #text(size: 8.5pt, tracking: 0.08em, fill: accent, weight: "bold")[FOR DINGRAM · 4 DECEMBER 2026]
  #v(2pt)
  #text(font: "Libertinus Serif", size: 25pt, weight: "bold")[Can you tie a sphere \ in a knot?]
  #v(-2pt)
  #text(size: 12pt)[Exotic smoothness in dimension 4, on the night the 4-sphere was claimed to fall.]
  #v(1pt)
  #text(size: 9pt, fill: luma(70))[Scrub the film of a knotted 2-sphere · copy the whole page as a prompt]
  #v(4pt)
  #image("exotic-4-chart.svg", width: 236pt)
  #v(-4pt)
  #text(size: 8pt, fill: luma(70))[Smooth structures on $S^n$, $n = 1, ..., 15$ (Kervaire–Milnor). $n = 4$: unknown.]
])
#place(top + right, dx: -14pt, dy: 20pt, image("exotic-4-film.svg", width: 226pt))
#place(bottom + right, dx: -30pt, dy: -26pt, text(size: 12pt, weight: "bold", fill: accent)[vannevar.tech/exotic-4])
