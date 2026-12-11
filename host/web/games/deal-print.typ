// deal-print. Physical Monopoly Deal cards from the page's editable
// `deal-cards` table. Six poker-sized cards per US Letter sheet; fronts
// alternate with mirrored backs for long-edge duplex. ArUco bits follow
// livecards: bit 9 face, bit 8 spatial copy, low byte = physical id + 63.

#set page(width: 8.5in, height: 11in, margin: (x: 0.35in, y: 0.35in))
#set text(font: "Noto Sans", size: 8pt)

#let rows = csv("deal-cards.csv", row-type: dictionary)
#let ids = rows.map(row => int(row.at("id")))
#assert(ids.len() == ids.dedup().len(), message: "Deal physical ids must be unique")
#assert(ids.all(id => id >= 1 and id <= 106), message: "Deal physical ids must be in 1..106")
#let cardw = 2.5in
#let cardh = 3.5in
#let pad = 0.05in
#let outerw = cardw + 2 * pad
#let outerh = cardh + 2 * pad

#let powers = (1, 2, 4, 8, 16, 32, 64, 128, 256, 512)
#let bit(id, n) = calc.rem(calc.quo(id, powers.at(n)), 2)
#let aruco-patterns = (
  (1, 0, 0, 0, 0),
  (1, 0, 1, 1, 1),
  (0, 1, 0, 0, 1),
  (0, 1, 1, 1, 0),
)

#let aruco(id, size) = {
  let cell = size / 7
  box(width: size, height: size)[
    #rect(width: 100%, height: 100%, fill: black, stroke: none)
    #for r in range(5) {
      let b1 = bit(id, 9 - 2 * r)
      let b3 = bit(id, 8 - 2 * r)
      let row = aruco-patterns.at(b1 * 2 + b3)
      for c in range(5) {
        if row.at(c) == 1 {
          place(top + left, dx: (c + 1) * cell, dy: (r + 1) * cell)[
            #rect(width: cell, height: cell, fill: white, stroke: none)
          ]
        }
      }
    }
  ]
}

#let marker-size = 0.30in
#let marker-x = cardw - 0.06in - marker-size
#let marker-top-y = 0.06in
#let marker-bottom-y = cardh - marker-top-y - marker-size

#let fiducial(id, y) = {
  place(top + left, dx: marker-x - 0.045in, dy: y - 0.045in)[
    #rect(width: marker-size + 0.09in, height: marker-size + 0.09in, fill: white, stroke: none)
  ]
  place(top + left, dx: marker-x, dy: y)[#aruco(id, marker-size)]
}

#let fiducials(rank, face) = {
  let base = rank + 63 + if face == "back" { 512 } else { 0 }
  fiducial(base, marker-top-y)
  fiducial(base + 256, marker-bottom-y)
}

#let cropbox(body) = box(width: outerw, height: outerh)[
  #place(dx: pad, dy: pad, body)
  #place(dx: 0in, dy: pad + cardh / 2, line(start: (0pt, 0pt), end: (pad, 0pt), stroke: 0.35pt + black))
  #place(dx: pad + cardw, dy: pad + cardh / 2, line(start: (0pt, 0pt), end: (pad, 0pt), stroke: 0.35pt + black))
  #place(dx: pad + cardw / 2, dy: 0in, line(start: (0pt, 0pt), end: (0pt, pad), stroke: 0.35pt + black))
  #place(dx: pad + cardw / 2, dy: pad + cardh, line(start: (0pt, 0pt), end: (0pt, pad), stroke: 0.35pt + black))
]

#let front(row) = {
  let n = int(row.at("id"))
  cropbox(box(width: cardw, height: cardh, fill: white, stroke: 1.2pt + rgb(row.at("hex")), radius: 0.08in)[
    #place(dx: 0in, dy: 0in, box(width: cardw, height: 0.34in, fill: rgb(row.at("hex"))))
    #place(dx: 0.12in, dy: 0.09in, text(fill: white, weight: "bold", size: 12pt)[#row.at("label")])
    #place(dx: 0.12in, dy: 0.48in, text(size: 21pt, weight: "bold")[#row.at("value")M])
    #place(dx: 0.12in, dy: 0.94in, text(size: 9pt)[#row.at("kind")])
    #place(dx: 0.12in, dy: 1.18in, text(size: 7pt)[#row.at("colors").replace("+", " / ")])
    #fiducials(n, "front")
    #place(dx: 0.12in, dy: 3.22in, text(size: 5.5pt)[physical #n])
  ])
}

#let back(row) = {
  let n = int(row.at("id"))
  cropbox(box(width: cardw, height: cardh, fill: rgb("#172033"), stroke: 1.2pt + black, radius: 0.08in)[
    #place(dx: 0.43in, dy: 1.15in, text(fill: white, size: 30pt, weight: "bold")[deal])
    #fiducials(n, "back")
  ])
}

#let mirrorrows(chunk) = {
  let out = ()
  for row in chunk.chunks(3) {
    if row.len() == 3 {
      out.push(row.at(2)); out.push(row.at(1)); out.push(row.at(0))
    } else if row.len() == 2 {
      out.push(row.at(1)); out.push(row.at(0))
    } else {
      out.push(row.at(0))
    }
  }
  out
}

#for chunk in rows.chunks(6) {
  grid(columns: (outerw, outerw, outerw), rows: (outerh, outerh), gutter: 0pt, ..chunk.map(front))
  pagebreak()
  grid(columns: (outerw, outerw, outerw), rows: (outerh, outerh), gutter: 0pt, ..mirrorrows(chunk).map(back))
  pagebreak()
}
