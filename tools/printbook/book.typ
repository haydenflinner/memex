#set page(width: 396pt, height: 612pt, margin: (x: 22pt, top: 24pt, bottom: 23pt))
#set text(size: 8.5pt)
#set par(justify: false, leading: 0.62em)
#let ink = rgb("#202020")
#let quiet = rgb("#777777")
#let rule = line(length: 100%, stroke: 0.45pt + quiet)
#let big(n) = text(size: 22pt, weight: "bold", fill: ink)[#n]
#let small = text.with(size: 6.5pt, fill: quiet)
#let tiny = text.with(size: 5.8pt, fill: quiet)
#let jig(name) = image("out/assets/" + name + ".svg", width: 100%)
#let qr(width: 44mm) = image("out/assets/printbook-qr.svg", width: width)
#let pict(name) = image("out/assets/" + name + ".svg", width: 100%)
#let action(n, name, label) = block(stroke: 0.55pt + quiet, radius: 2pt, inset: 4pt)[#grid(columns: (21pt, 1fr), gutter: 4pt, align: horizon, big[#n], [#align(center)[#image("out/assets/" + name + ".svg", width: 94%)]#v(1pt)#align(center)[#small[#label]]])]
#let smallaction(n, name, label) = block(stroke: 0.55pt + quiet, radius: 2pt, inset: 3pt)[#grid(columns: (16pt, 1fr), gutter: 3pt, align: horizon, text(size: 15pt, weight: "bold", fill: ink)[#n], [#align(center)[#image("out/assets/" + name + ".svg", width: 96%)]#align(center)[#tiny[#label]]])]
#let midaction(n, name, label) = block(stroke: 0.55pt + quiet, radius: 2pt, inset: 3pt)[#grid(columns: (18pt, 1fr), gutter: 4pt, align: horizon, text(size: 17pt, weight: "bold", fill: ink)[#n], [#align(center)[#image("out/assets/" + name + ".svg", width: 70%)]#align(center)[#tiny[#label]]])]
#let compare(good, bad) = grid(columns: (1fr, 1fr), gutter: 6pt, align(center)[#pict(good)#v(1pt)#small[do]], align(center)[#pict(bad)#v(1pt)#small[do not]])
#let footer(n) = place(bottom + center, tiny[#n / 16])

// 1 — cover
#align(center)[
#v(18pt)
#text(size: 30pt, weight: "bold")[PRINT THIS BOOK]
#v(12pt)
#box(width: 78mm)[#jig("folding-jig")]
#v(5pt)
#text(size: 11pt)[make the tools • make the book • remake the book]
#v(9pt)
#qr(width: 36mm)
#v(3pt)
#small[scan → change → print your own]
]
#footer(1)
#pagebreak()

// 2 — the circular contract
#text(size: 16pt, weight: "bold")[THE LOOP]
#v(5pt)
This paper copy is one edition. The QR opens the living Nina page with the parametric geometry, files, and press source.
#v(6pt)
#align(center)[#qr(width: 48mm)]
#v(5pt)
#grid(columns: (1fr, 22pt, 1fr), gutter: 4pt, align: horizon,
align(center)[#text(size: 15pt)[paper]#v(1pt)#small[this copy]],
align(center)[#text(size: 18pt)[⇄]],
align(center)[#text(size: 15pt)[Nina]#v(1pt)#small[the press]])
#v(7pt)
Change dimensions in Nina. Export again. Print again. The next copy can differ and still be the same book.
#v(5pt)
#rule
#small[pin slot: the QR payload is replaceable. pinprov exists; this public artifact still uses the live page until an exact shared edition pin is captured.]
#footer(2)
#pagebreak()

// 3 — inventory
#text(size: 16pt, weight: "bold")[INVENTORY]
#v(5pt)
#grid(columns: (1fr, 1fr, 1fr), gutter: 5pt,
align(center)[#image("out/assets/folding-jig.svg", width: 100%) #v(1pt) #text(size: 6.5pt)[1× folding jig]],
align(center)[#image("out/assets/awl-cradle.svg", width: 100%) #v(1pt) #text(size: 6.5pt)[1× awl cradle]],
align(center)[#image("out/assets/corner-trim-guide.svg", width: 100%) #v(1pt) #text(size: 6.5pt)[1× corner guide]])
#v(6pt)
#rule
#v(4pt)
#grid(columns: (1fr, 1fr), gutter: 7pt,
[
#text(weight: "bold")[machines]
#v(2pt)
#align(center)[#text(size: 12pt)[printer]#v(7pt)#text(size: 12pt)[3D printer]]
],
[
#text(weight: "bold")[hand tools]
#v(2pt)
#align(center)[#text(size: 12pt)[bone folder]#v(7pt)#text(size: 12pt)[awl • needle • thread]#v(7pt)#text(size: 12pt)[knife]]
])
#v(6pt)
#rule
#align(center)[#text(size: 10pt)[8 sheets • 16 pages • 3 holes]]
#footer(3)
#pagebreak()

// 4 — make the tools
#text(size: 16pt, weight: "bold")[MAKE THE TOOLS]
#v(4pt)
#action(1, "print-jig-1", "copy the STL files to the printer")
#v(4pt)
#action(2, "print-jig-2", "place each jig flat on the print bed")
#v(4pt)
#action(3, "print-jig-3", "lift each jig and check the flat edges")
#v(3pt)
#align(center)[#small[print one of each • flat side down • no supports]]
#footer(4)
#pagebreak()

// 5 — print sheets
#text(size: 16pt, weight: "bold")[PRINT THE SHEETS]
#v(5pt)
#action(1, "print-sheet-1", "open imposed.pdf and print")
#v(4pt)
#action(2, "print-sheet-2", "print at 100%, duplex on the short edge")
#v(4pt)
#action(3, "print-sheet-3", "check the descending spine ticks")
#footer(5)
#pagebreak()

// 6 — why the folding jig exists
#text(size: 16pt, weight: "bold")[WHY THE FOLDING JIG]
#v(4pt)
#compare("fold-4", "fold-problem")
#v(5pt)
#rule
#v(4pt)
The jig gives the sheet a fixed edge and a fixed center channel. The bone folder works in that channel. The fold lands in the same place on every sheet.
#v(4pt)
#align(center)[#box(width: 88mm)[#jig("folding-jig")]]
#footer(6)
#pagebreak()

// 7 — fold actions 1 and 2
#text(size: 16pt, weight: "bold")[FOLD]
#v(5pt)
#action(1, "fold-1", "place the jig flat on the table")
#v(6pt)
#action(2, "fold-2", "slide the paper edge against the fence")
#footer(7)
#pagebreak()

// 8 — fold actions 3 and 4 plus error
#text(size: 16pt, weight: "bold")[FOLD]
#v(4pt)
#action(3, "fold-3", "pull the bone folder along the center channel")
#v(5pt)
#action(4, "fold-4", "lift the paper and close the fold")
#v(4pt)
#align(center)[#box(width: 62mm)[#pict("fold-wrong")]#v(1pt)#small[do not fold away from the channel]]
#footer(8)
#pagebreak()

// 9 — collate
#text(size: 16pt, weight: "bold")[COLLATE]
#v(5pt)
#action(1, "collate-1", "fold every sheet the same way")
#v(4pt)
#action(2, "collate-2", "nest each sheet inside the previous sheet")
#v(4pt)
#action(3, "collate-3", "read the black ticks before punching")
#footer(9)
#pagebreak()

// 10 — cradle purpose and first action
#text(size: 16pt, weight: "bold")[WHY THE AWL CRADLE]
#v(4pt)
#compare("punch-1", "punch-problem")
#v(4pt)
#rule
#v(3pt)
The cradle holds the folded signature open. The awl enters the fold, not the table.
#v(4pt)
#action(1, "punch-1", "open the signature and seat it in the cradle")
#footer(10)
#pagebreak()

// 11 — punch three stations
#text(size: 16pt, weight: "bold")[PUNCH]
#v(4pt)
#action(2, "punch-2", "punch the left station")
#v(4pt)
#action(3, "punch-3", "punch the center station")
#v(4pt)
#action(4, "punch-4", "punch the right station")
#footer(11)
#pagebreak()

// 12 — punch error and sew first half
#text(size: 16pt, weight: "bold")[SEW I]
#v(3pt)
#align(center)[#box(width: 52mm)[#pict("punch-wrong")]#v(1pt)#small[do not lean the awl sideways]]
#v(4pt)
#align(center)[#tiny[solid thread = outside • dashed thread = inside]]
#v(3pt)
#midaction(1, "sew-1", "measure three spine lengths")
#v(1.5pt)
#midaction(2, "sew-2", "start inside at hole 2")
#v(1.5pt)
#midaction(3, "sew-3", "enter hole 1 from outside")
#footer(12)
#pagebreak()

// 13 — sew second half
#text(size: 16pt, weight: "bold")[SEW II]
#v(6pt)
#midaction(4, "sew-4", "leave hole 2; exit at hole 3")
#v(5pt)
#midaction(5, "sew-5", "return through hole 2")
#v(5pt)
#midaction(6, "sew-6", "tie the ends inside")
#footer(13)
#pagebreak()

// 14 — corner guide purpose and seat
#text(size: 16pt, weight: "bold")[SQUARE THE BOOK]
#v(4pt)
#compare("trim-1", "trim-problem")
#v(4pt)
#rule
#v(3pt)
The two fences make one true corner. The shallow grooves mark 3, 5, and 10 mm.
#v(4pt)
#action(1, "trim-1", "press the book corner into both fences")
#footer(14)
#pagebreak()

// 15 — trim and final remake loop
#text(size: 16pt, weight: "bold")[TRIM • CHECK • REMAKE]
#v(3pt)
#action(2, "trim-2", "choose one trim mark")
#v(3pt)
#action(3, "trim-3", "pull the knife in small cuts")
#v(3pt)
#action(4, "trim-4", "check the corner against both fences")
#v(3pt)
#align(center)[#small[16 pages in order • thread snug • corners square • scan → remake]]
#footer(15)
#pagebreak()

// 16 — back cover
#align(center)[
#v(34pt)
#text(size: 23pt, weight: "bold")[PRINT THIS BOOK]
#v(14pt)
#text(size: 12pt)[this copy is one edition]
#v(8pt)
#qr(width: 42mm)
#v(8pt)
#small[scan • change • export • print • fold • sew]
#v(20pt)
#small[composed in Nina • imposed for letter duplex • instruction-first circular edition]
]
#footer(16)
