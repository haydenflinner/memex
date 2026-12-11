#set page(width: 198pt, height: 306pt, margin: (x: 5mm, y: 5mm))
#set text(font: "Libertinus Serif", size: 7.0pt, lang: "en")
#set par(justify: false, leading: 0.34em, first-line-indent: 0em)
#let panelhead(title) = align(center)[#text(size: 0.72em, fill: luma(80), tracking: 0.08em)[#smallcaps[#title]]]
#let sec(title) = block(above: 0.8em, below: 0.35em)[#text(weight: "bold", size: 1.08em)[#title]]
#let note(body) = block(fill: rgb("#eef3ed"), inset: 4pt, radius: 3pt)[#text(fill: rgb("#203026"), size: 0.9em)[#body]]
#let warn(body) = block(fill: rgb("#f7eddc"), inset: 4pt, radius: 3pt)[#text(fill: rgb("#45351c"), size: 0.9em)[#body]]
#let small(body) = text(size: 0.84em)[#body]
#let yes(body) = text(fill: rgb("#146c43"), weight: "bold")[#body]
#let no(body) = text(fill: rgb("#9a3412"), weight: "bold")[#body]
#panelhead[Typesetting techniques]
= #smallcaps[Typesetting techniques]
#text(fill: rgb("8f1f1f"))[❦ ❦ ❦]

#small[cheat-sheet zine · names, origins, Nina calls, honest status · 2026-12-03]

#sec[Status key]
#table(columns: (0.7fr,1.9fr), inset: 1.5pt, stroke: 0.3pt + luma(170),
[YES],[shipped machinery],
[PART],[primitive or one-edition proof],
[NO],[design work · absence is the honest specimen],
)

#sec[Self-demonstrations]
#table(columns: (1fr,1.6fr), inset: 1.5pt, stroke: 0.3pt + luma(170),
[small caps],[this title · `#smallcaps`],
[running head],[the head above this panel],
[foliation],[outer footer leaf numbers],
[imposition],[this sheet's 8,1,2,7 / 4,5,6,3 arrangement],
[rubrication],[red ceremonial ink here],
[manicule],[☞ a real pointing reference],
)
#pagebreak()

#panelhead[Opening letters]
#sec[Opening letters]
#table(columns: (0.75fr,0.85fr,1.45fr,0.42fr), inset: 1.3pt, stroke: 0.3pt + luma(170),
[*name*],[*origin*],[*Nina path*],[*st*],
[versal],[medieval manuscript],[measured initial primitive · margin/drop slots],[NO],
[drop cap],[manuscript + early print],[measure N line pitches · shape first N lines],[NO],
[historiated],[medieval illumination],[letter + frame + scene object · alt text],[NO],
[illumination],[gold/colour manuscript],[layered vector opening ornament · florilegium family],[PART],
)

#warn[NO fake initial is printed here. The missing measured baseline primitive is the content.]

#sec[Rubrication]
#table(columns: (0.8fr,1.8fr), inset: 1.5pt, stroke: 0.3pt + luma(170),
[origin],[medieval red directions + headings],
[Nina],[named spot-ink layer needed · this panel uses real red foreground],
[status],[PART],
)
#text(fill: rgb("8f1f1f"), weight: "bold")[RUBRIC SPECIMEN · red ink, not yet a separate plate]
#pagebreak()

#panelhead[Letterforms]
#sec[Letterforms]
#table(columns: (0.78fr,0.9fr,1.38fr,0.42fr), inset: 1.3pt, stroke: 0.3pt + luma(170),
[*name*],[*origin*],[*Nina path*],[*st*],
[ligature],[scribal + type sorts],[Typst/OpenType policy: standard · discretionary · historical],[PART],
[long s],[medieval–18th c. print],[period typography profile chooses alphabet/rules],[NO],
[swash capital],[renaissance italic],[OpenType swash + collision measurement],[NO],
[small capitals],[early-modern print],[`#smallcaps` / OpenType `smcp`],[YES],
)

#sec[Specimens]
#table(columns: (0.8fr,1.8fr), inset: 1.5pt, stroke: 0.3pt + luma(170),
[ligature],[fi fl ff ffi — shaped by the font],
[long s],[ſhadow ſpecimen only · no policy],
[small caps],[#smallcaps[Small Capitals Running Correctly]],
[swash],[no honest font feature here · absence marked],
)
#pagebreak()

#panelhead[Navigation]
#sec[Navigation + collation]
#table(columns: (0.78fr,0.9fr,1.38fr,0.42fr), inset: 1.3pt, stroke: 0.3pt + luma(170),
[*name*],[*origin*],[*Nina path*],[*st*],
[running head],[early print],[section title → recto/verso head margin],[YES],
[foliation],[manuscript leaf count],[parity-aware outer-edge print folios],[PART],
[catchword],[medieval + early print],[copy next page's first word after pagination],[NO],
[signature],[folded gatherings],[paperprint gathering marks + collation bits],[PART],
[imposition],[hand-press folding],[typed pages → vector imposed sheets],[YES],
)

#note[This zine is itself an imposed single gathering: panel order 8,1,2,7 over 4,5,6,3; top row rotated. Signature A is accurate but too small to prove a multi-sheet collation system.]
#pagebreak()

#panelhead[Margins]
#sec[Margin system]
#table(columns: (0.82fr,0.88fr,1.36fr,0.42fr), inset: 1.3pt, stroke: 0.3pt + luma(170),
[*name*],[*origin*],[*Nina path*],[*st*],
[marginalia],[scholarly gloss],[anchored typed marginal blocks],[NO],
[marginal figure],[manuscript/print margin],[figure card anchored to paragraph · outer placement],[NO],
[manicule],[medieval pointing hand],[vector/glyph marginal primitive · paperprint `☞` proof],[PART],
[headpiece],[renaissance print],[opening slot: ornaments · vector plates · florilegium],[PART],
[tailpiece],[early print close],[end slot after pagination · suppress when no room],[PART],
)

#sec[Attention specimen]
☞ #small[A manicule points; it does not explain.]
#image("fleuron-row.svg", width: 78pt)
#small[headpiece specimen: repeatable fleuron band]
#pagebreak()

#panelhead[Ornament]
#sec[Printer's flowers + florilegium]
#table(columns: (0.84fr,0.88fr,1.34fr,0.42fr), inset: 1.3pt, stroke: 0.3pt + luma(170),
[*name*],[*origin*],[*Nina path*],[*st*],
[printer's flowers],[cast ornament sorts],[fleuron library · repeatable vector sorts],[PART],
[florilegium],[botanical manuscript margins],[obstacle-aware deterministic growth → print plates],[YES],
[printer's device],[early printer emblem],[vector device + metadata + colophon placement],[PART],
)

#grid(columns: (1fr, 22pt), gutter: 3pt,
[#table(columns: (0.7fr,1.8fr), inset: 1.5pt, stroke: 0.3pt + luma(170),
[flowers],[❦ ❦ ❦ repeatable sorts],
[device],[#image("floret.svg", width: 10pt) stand-in floret · metadata lane open],
[florilegium],[real plate at right →],
)],[#image("flora-15.png", height: 74pt)])
#pagebreak()

#panelhead[Illustration + cover]
#sec[Illustration + cover]
#table(columns: (0.82fr,0.9fr,1.34fr,0.42fr), inset: 1.3pt, stroke: 0.3pt + luma(170),
[*name*],[*origin*],[*Nina path*],[*st*],
[woodblock],[relief print],[relief-aware image treatment · print plates],[NO],
[engraving],[incised metal/wood],[stroke modeling · hatch fields · resolution-independent print],[NO],
[cover wrap],[binding structure],[one measured flat cover: front · spine · back · hinges · turn-ins],[NO],
)

#warn[No counterfeit woodcut or engraving texture. Nina needs plate/stroke semantics, not a bitmap filter.]

#sec[Gap order]
#table(columns: (0.3fr,2.2fr), inset: 1.4pt, stroke: none,
[1],[measured opening letters],
[2],[anchored margin content],
[3],[ink + letterform policy],
[4],[computed colophon + device metadata],
[5],[catchwords after final pagination],
)
#pagebreak()

#panelhead[Colophon]
#sec[Colophon · real production facts]
#table(columns: (0.72fr,1.88fr), inset: 1.45pt, stroke: 0.3pt + luma(170),
[source],[`host/web/lessons/typesetting.memex`],
[kit],[`typesetting-kit` catalog/status discipline],
[pipeline],[`tools/paperprint/typesetting-zine.lina`],
[composer],[Nina/Mimas → Typst → PDF],
[format],[one letter sheet · eight panels · single-sided zine fold],
[imposition],[8,1,2,7 over 4,5,6,3 · top row 180°],
[paper size],[792×612 pt sheet · 198×306 pt panels],
[date],[2026-12-03],
[status],[PART · hand-written print colophon, not yet computed provenance],
)

#sec[Tailpiece specimen]
#image("fleuron-row.svg", width: 82pt)
#align(center)[#small[finis · the ornament closes the sheet]]
