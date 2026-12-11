// papercomputer-print. Four US-letter sheets of paper controls for the
// `papercomputer` page: a camera on a stand reads the AprilTags (family
// tag36h11) and `paper-kit` turns them into presses. Print at 100 %, not
// "fit to page": the 100 mm gauge on sheet 1 says whether the printer did.
//
// Sheet 1: flat pads (cover a tag with a finger) and the command strip.
// Sheet 2: tents (a 2 in square on four folded corners).
// Sheet 3: the slit strip (four keys that bow up over an index card).
// Sheet 4: a flap (a switch that keeps its state) and a slider.
//
// Line code on every sheet: a solid line is a cut, long dashes fold away
// from you (a mountain), short dots fold toward you (a valley).
//
// The ids are the ones `games/papercomputer.lina` binds. The codes come
// from `tools/papertags/table.py --typst`.

#set page(width: 215.9mm, height: 279.4mm, margin: 0pt)
#set text(size: 8pt, fill: rgb("#334155"))

#let codes = (
  "40": 46698622409,
  "41": 50628429021,
  "42": 56523138939,
  "43": 58488042245,
  "44": 61435397204,
  "45": 67330107122,
  "46": 6470243610,
  "47": 10400050222,
  "60": 36978383827,
  "61": 37960835480,
  "62": 38943287133,
  "63": 44837997051,
  "64": 46802900357,
  "65": 49750255316,
  "66": 49802394290,
  "67": 57662007514,
  "70": 21363435327,
  "71": 27258145245,
  "72": 44942274999,
  "73": 63608856406,
  "80": 24415068234,
  "81": 31292229805,
  "90": 21624130197,
  "91": 36360904992,
  "92": 45202969869,
  "100": 21728408145,
  "101": 27623118063,
  "102": 40447128526,
  "103": 41429580179,
  "104": 46341838444,
  "105": 52236548362,
  "106": 37551912541,
  "107": 59165848907,
)

// Payload bit n of a 36-bit code, counted from the least significant.
#let bit(code, n) = calc.rem(calc.quo(code, calc.pow(2, n)), 2)

// Tag `id` with a black square of side `size`. The box is the square
// plus one white cell of quiet zone on every side: 1.25 × size.
#let tag(id, size) = {
  let code = codes.at(str(id))
  let cell = size / 8
  box(width: size + 2 * cell, height: size + 2 * cell, fill: white)[
    #place(top + left, dx: cell, dy: cell)[#rect(width: size, height: size, fill: black, stroke: none)]
    #for r in range(6) {
      for c in range(6) {
        if bit(code, 35 - (r * 6 + c)) == 1 {
          place(top + left, dx: (c + 2) * cell, dy: (r + 2) * cell)[#rect(width: cell, height: cell, fill: white, stroke: none)]
        }
      }
    }
  ]
}

#let at(x, y, body) = place(top + left, dx: x, dy: y, body)
// A tag with its black square's top-left corner at (x, y).
#let tag-at(id, x, y, size) = at(x - size / 8, y - size / 8, tag(id, size))
#let cut = 0.5pt + rgb("#0f172a")
#let mountain = (paint: rgb("#64748b"), thickness: 0.5pt, dash: (6pt, 3pt))
#let valley = (paint: rgb("#64748b"), thickness: 0.5pt, dash: (1pt, 2.5pt))
#let seg(x1, y1, x2, y2, s) = place(top + left, line(start: (x1, y1), end: (x2, y2), stroke: s))
#let label(x, y, body, size: 8pt, fill: rgb("#334155"), weight: "regular") = at(x, y, text(size: size, fill: fill, weight: weight, body))
#let title(n, name, how) = {
  label(12mm, 10mm, [paper computer · sheet #n of 4 · #name], size: 13pt, fill: rgb("#0f172a"), weight: "bold")
  at(12mm, 17mm, box(width: 192mm, text(size: 8.5pt, how)))
}
#let legend(y) = {
  seg(12mm, y, 26mm, y, cut)
  label(28mm, y - 1.2mm, [cut])
  seg(40mm, y, 54mm, y, mountain)
  label(56mm, y - 1.2mm, [fold away from you])
  seg(88mm, y, 102mm, y, valley)
  label(104mm, y - 1.2mm, [fold toward you])
}

// ---------------------------------------------------------------- sheet 1
#title(1, [flat pads and the command strip], [
  Nothing to cut. Lay the sheet under the camera and tap a tag with one finger: the finger covers
  the tag and the table sounds. The four corner tags tell the page where the sheet is; keep them in view.
  Check the print first: the gauge below must measure 100 mm.
])
#seg(12mm, 33mm, 112mm, 33mm, cut)
#seg(12mm, 31.5mm, 12mm, 34.5mm, cut)
#seg(112mm, 31.5mm, 112mm, 34.5mm, cut)
#label(114mm, 31.8mm, [100 mm])

// corner tags: where the sheet is
#tag-at(40, 14mm, 40mm, 20mm)
#tag-at(41, 181.9mm, 40mm, 20mm)
#tag-at(42, 181.9mm, 247mm, 20mm)
#tag-at(43, 14mm, 247mm, 20mm)

// four pads
#let pad(id, x, y, name, what) = {
  at(x, y, rect(width: 38mm, height: 62mm, radius: 3mm, stroke: 0.8pt + rgb("#94a3b8")))
  tag-at(id, x + 6.5mm, y + 6mm, 25mm)
  label(x + 3mm, y + 39mm, name, size: 13pt, fill: rgb("#0f172a"), weight: "bold")
  at(x + 3mm, y + 46mm, box(width: 32mm, text(size: 7.5pt, what)))
  label(x + 3mm, y + 56.5mm, [tag #id], size: 6pt, fill: rgb("#94a3b8"))
}
#pad(60, 30mm, 78mm, [confetti], [poof])
#pad(61, 70mm, 78mm, [hello], [says hello, world])
#pad(62, 110mm, 78mm, [count], [adds one])
#pad(63, 150mm, 78mm, [clear], [back to zero])

// the command strip: the app's most used commands
#label(30mm, 152mm, [command strip · the page "paperchrome" runs these], size: 9pt, fill: rgb("#0f172a"), weight: "bold")
#let cmd(id, x, y, name) = {
  at(x, y, rect(width: 36mm, height: 36mm, radius: 2.5mm, stroke: 0.8pt + rgb("#94a3b8")))
  tag-at(id, x + 9mm, y + 4mm, 18mm)
  at(x, y + 26.5mm, box(width: 36mm, align(center, text(size: 10pt, fill: rgb("#0f172a"), weight: "bold", name))))
  at(x, y + 31.5mm, box(width: 36mm, align(center, text(size: 5.5pt, fill: rgb("#94a3b8"))[tag #id])))
}
#cmd(100, 30mm, 158mm, [run])
#cmd(101, 68mm, 158mm, [undo])
#cmd(102, 106mm, 158mm, [redo])
#cmd(103, 144mm, 158mm, [draw])
#cmd(104, 30mm, 196mm, [page back])
#cmd(105, 68mm, 196mm, [page on])
#cmd(106, 106mm, 196mm, [move])
#cmd(107, 144mm, 196mm, [graph])

// ---------------------------------------------------------------- sheet 2
#pagebreak()
#title(2, [tents], [
  Cut out each 2 in square. Fold the four corners down along the dashed lines so the square stands on four legs,
  about 8 mm off the table. Press the middle: the tag drops toward the table and a finger covers it.
  Office paper gets tired after some dozens of presses. For a button that lasts, glue the square to an index card first.
  The two small tags at the bottom are loose corner tags: cut them out and tape them to the table beside the tents.
])
#legend(40mm)
#let tent(id, x, y, name) = {
  let s = 50.8mm
  let l = 14mm
  at(x, y, rect(width: s, height: s, stroke: cut))
  seg(x + l, y, x, y + l, mountain)
  seg(x + s - l, y, x + s, y + l, mountain)
  seg(x + s, y + s - l, x + s - l, y + s, mountain)
  seg(x + l, y + s, x, y + s - l, mountain)
  tag-at(id, x + 12.7mm, y + 9.5mm, 25.4mm)
  at(x, y + 40.5mm, box(width: s, align(center, text(size: 10pt, fill: rgb("#0f172a"), weight: "bold", name))))
  at(x, y + 45.5mm, box(width: s, align(center, text(size: 5.5pt, fill: rgb("#94a3b8"))[tag #id])))
}
#tent(64, 40mm, 52mm, [confetti])
#tent(65, 125mm, 52mm, [hello])
#tent(66, 40mm, 125mm, [count])
#tent(67, 125mm, 125mm, [clear])
// loose corner tags
#at(40mm, 205mm, rect(width: 34mm, height: 34mm, stroke: cut))
#tag-at(44, 47mm, 212mm, 20mm)
#at(125mm, 205mm, rect(width: 34mm, height: 34mm, stroke: cut))
#tag-at(45, 132mm, 212mm, 20mm)
#label(40mm, 242mm, [corner tag 44 · tape flat to the table], size: 6.5pt)
#label(125mm, 242mm, [corner tag 45 · tape flat to the table], size: 6.5pt)

// ---------------------------------------------------------------- sheet 3
#pagebreak()
#title(3, [the slit strip], [
  You need one 3 × 5 in index card. Cut around the outside. Cut the five slits: the solid lines beside the keys.
  Fold the two flaps away from you along the long dashed lines, lay the card under the keys, wrap the flaps around the card's long edges and tape them at the back.
  The paper between the folds is 3 mm longer than the card is tall, so each key bows up about 9 mm.
  Press a key on its finger mark: the bow goes down and the tag above it sinks and tilts.
])
#legend(40mm)
#let strip-x = 44.45mm        // 127 mm of keys, centred on the sheet
#let strip-y = 68mm           // the first fold
#let strip-span = 79.2mm      // card height 76.2 mm + 3 mm of bow
#let strip-flap = 16mm
#at(strip-x, strip-y - strip-flap, rect(width: 127mm, height: strip-span + 2 * strip-flap, stroke: cut))
#seg(strip-x, strip-y, strip-x + 127mm, strip-y, mountain)
#seg(strip-x, strip-y + strip-span, strip-x + 127mm, strip-y + strip-span, mountain)
#label(strip-x + 2mm, strip-y - 9mm, [flap · wrap around the card and tape at the back], size: 6.5pt)
#label(strip-x + 2mm, strip-y + strip-span + 6mm, [flap · wrap around the card and tape at the back], size: 6.5pt)
// slits: the keys are 30 mm wide, with a 3.5 mm rail on each side
#for i in range(5) {
  let x = strip-x + 3.5mm + i * 30mm
  seg(x, strip-y + 3mm, x, strip-y + strip-span - 3mm, cut)
}
#let key(i, id, name) = {
  let x = strip-x + 3.5mm + i * 30mm
  tag-at(id, x + 5mm, strip-y + 8mm, 20mm)
  at(x, strip-y + 33mm, box(width: 30mm, align(center, text(size: 9pt, fill: rgb("#0f172a"), weight: "bold", name))))
  at(x + 8mm, strip-y + 44mm, circle(radius: 7mm, stroke: 0.6pt + rgb("#94a3b8")))
  at(x, strip-y + 49.6mm, box(width: 30mm, align(center, text(size: 6pt, fill: rgb("#94a3b8"))[press])))
  at(x, strip-y + 68mm, box(width: 30mm, align(center, text(size: 5.5pt, fill: rgb("#94a3b8"))[tag #id])))
}
#key(0, 70, [confetti])
#key(1, 71, [hello])
#key(2, 72, [count])
#key(3, 73, [clear])
#label(strip-x, 186mm, [The card: 76.2 × 127 mm. For a card of another size, make the distance between the two folds the card's height plus 3 mm.], size: 7pt)

// ---------------------------------------------------------------- sheet 4
#pagebreak()
#title(4, [a flap and a slider], [
  The flap is a switch that keeps its state: the paper remembers it, and the page reads it when it looks.
  Cut out the strip of three panels. Fold panel C behind panel B along the long dashes and glue them back to back.
  The doubled flap then folds toward you over panel A. Flap down: the camera sees tag 80. Flap open: it sees tag 81.
  The slider is a puck between two fixed tags: cut out the puck and slide it along the lane.
])
#legend(40mm)
// the flap: A (tag 81) | B (blank) | C (tag 80)
#let fx = 30mm
#let fy = 52mm
#let fw = 40mm
#at(fx, fy, rect(width: 3 * fw, height: 40mm, stroke: cut))
#seg(fx + fw, fy, fx + fw, fy + 40mm, valley)
#seg(fx + 2 * fw, fy, fx + 2 * fw, fy + 40mm, mountain)
#tag-at(81, fx + 7.5mm, fy + 4mm, 25mm)
#tag-at(80, fx + 2 * fw + 7.5mm, fy + 4mm, 25mm)
#label(fx + 2mm, fy + 35mm, [A · tag 81 · light off], size: 6.5pt)
#label(fx + fw + 2mm, fy + 17mm, [B · glue C behind me], size: 6.5pt)
#label(fx + 2 * fw + 2mm, fy + 35mm, [C · tag 80 · light on], size: 6.5pt)

// the slider
#let sx = 22mm
#let sy = 130mm
#label(sx, sy - 8mm, [slider · the puck's place between the two end tags is a number from 0 to 1], size: 9pt, fill: rgb("#0f172a"), weight: "bold")
#tag-at(90, sx, sy + 6mm, 18mm)
#tag-at(91, sx + 154mm, sy + 6mm, 18mm)
#at(sx + 26mm, sy, rect(width: 120mm, height: 30mm, radius: 2mm, fill: rgb("#e0f2fe"), stroke: 0.6pt + rgb("#7dd3fc")))
#for i in range(11) {
  let x = sx + 41mm + i * 9mm
  seg(x, sy + 26mm, x, sy + 30mm, 0.5pt + rgb("#0369a1"))
}
#label(sx + 39.5mm, sy + 32mm, [0], size: 7pt)
#label(sx + 129.5mm, sy + 32mm, [1], size: 7pt)
#label(sx + 2mm, sy + 32mm, [tag 90], size: 6pt, fill: rgb("#94a3b8"))
#label(sx + 156mm, sy + 32mm, [tag 91], size: 6pt, fill: rgb("#94a3b8"))
// the puck, to cut out
#at(sx + 71mm, sy + 50mm, rect(width: 30mm, height: 30mm, stroke: cut))
#tag-at(92, sx + 77mm, sy + 56mm, 18mm)
#label(sx + 71mm, sy + 82mm, [puck · tag 92 · cut out, slide along the lane], size: 6.5pt)
// two more loose corner tags
#at(30mm, 225mm, rect(width: 34mm, height: 34mm, stroke: cut))
#tag-at(46, 37mm, 232mm, 20mm)
#at(125mm, 225mm, rect(width: 34mm, height: 34mm, stroke: cut))
#tag-at(47, 132mm, 232mm, 20mm)
#label(30mm, 261mm, [corner tag 46 · spare], size: 6.5pt)
#label(125mm, 261mm, [corner tag 47 · spare], size: 6.5pt)
