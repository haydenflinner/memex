// Sight-word flash cards, printed eight to a US Letter sheet.
// `printlist.csv` is a one-row data card choosing the list to print;
// `sightwords.csv` is the editable deck table on the page.
//
// Every card carries two original-ArUco fiducials on its right machine spine:
// bit 9 of the id is the face, bit 8 is the top/bottom copy, bits 0..7 are
// the word's rank in this list. Front pages alternate with mirrored back
// pages for duplex printing on the long edge.
#set page(width: 8.5in, height: 11in, margin: 0.35in)
#set text(font: "Noto Sans", fill: rgb("24272b"))

#let rows = csv("sightwords.csv", row-type: dictionary)
#let want = csv("printlist.csv", row-type: dictionary).at(0).at("list")
#let selected = rows.filter(r => r.at("list") == want)
#let artrows = csv("sightword-art.csv", row-type: dictionary)
#let artmap = (:)
#for r in artrows { artmap.insert(r.at("word"), r) }

#let outerw = 3.9in
#let outerh = 2.55in
#let marginx = 0.17in
#let marginy = 0.17in
#let cardw = outerw - 2 * marginx
#let cardh = outerh - 2 * marginy
#let ink = rgb("24272b")
#let blue = rgb("315fa8")

// Keep these five values in step with host/web/src/livecards.ts.
#let marker-size = 0.30in
#let marker-x = cardw - 0.06in - marker-size
#let marker-top-y = 0.06in
#let marker-bottom-y = cardh - marker-top-y - marker-size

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

#let fiducial(id, y) = {
  place(top + left, dx: marker-x - 0.045in, dy: y - 0.045in)[
    #rect(width: marker-size + 0.09in, height: marker-size + 0.09in, fill: white, stroke: none)
  ]
  place(top + left, dx: marker-x, dy: y)[#aruco(id, marker-size)]
}

#let fiducials(rank, face) = {
  let base = rank + if face == "back" { 512 } else { 0 }
  fiducial(base, marker-top-y)
  fiducial(base + 256, marker-bottom-y)
}

#let word-size(w) = {
  let n = w.len()
  calc.max(28.0, calc.min(64.0, 240.0 / n)) * 1pt
}

#let tick-h(x, y) = place(top + left, dx: x, dy: y)[#line(length: 0.12in, angle: 0deg, stroke: 0.45pt + luma(80))]
#let tick-v(x, y) = place(top + left, dx: x, dy: y)[#line(length: 0.12in, angle: 90deg, stroke: 0.45pt + luma(80))]

#let crop-ticks() = {
  tick-h(0.00in, marginy)
  tick-v(marginx, 0.00in)
  tick-h(outerw - 0.12in, marginy)
  tick-v(outerw - marginx - 0.45pt, 0.00in)
  tick-h(0.00in, outerh - marginy)
  tick-v(marginx, outerh - 0.12in)
  tick-h(outerw - 0.12in, outerh - marginy)
  tick-v(outerw - marginx - 0.45pt, outerh - 0.12in)
}

#let colorsteps = (
  ("#c9474f", "#d87838", "#c99a32", "#4d9563", "#348f9d", "#5273bd", "#805daf"),
  ("#df7772", "#e69b5f", "#d9b85d", "#70ad7e", "#5aa8ad", "#7690cd", "#987cc0"),
  ("#a83e49", "#ad6333", "#9f7c2e", "#3f7852", "#2d737e", "#425e98", "#684b8e"),
  ("#eaa09a", "#efb98c", "#e5cd8b", "#99c5a2", "#87c0c3", "#9badde", "#b49dd0"),
)

#let letter-index(ch) = calc.max(0, calc.min(25, ch.to-unicode() - 97))
#let letter-color(ch) = {
  let i = letter-index(ch)
  rgb(colorsteps.at(calc.floor(i / 7)).at(calc.rem(i, 7)))
}

#let flora-points(body, ah, x0, y0, h) = {
  body.split(";").map(q => {
    let xy = q.split(" ")
    (x0 + float(xy.at(0)) * h / ah, y0 + h - float(xy.at(1)) * h / ah)
  })
}

#let flora-rec(rec, ah, x0, y0, h) = {
  if rec.len() >= 12 {
    let kind = rec.slice(0, 1)
    let col = rgb(rec.slice(1, 10))
    let pts = flora-points(rec.slice(11), ah, x0, y0, h)
    if pts.len() >= 2 {
      if kind == "F" {
        polygon(fill: col, stroke: none, ..pts)
      } else if kind == "C" {
        polygon(fill: none, stroke: 0.42pt + col, ..pts)
      } else {
        let parts = (curve.move(pts.at(0)), ..pts.slice(1).map(p => curve.line(p)))
        curve(stroke: 0.42pt + col, ..parts)
      }
    }
  }
}

#let flora-art(word) = {
  let row = artmap.at(lower(word), default: none)
  if row != none {
    let ah = float(row.at("h"))
    let x0 = 0.25in
    let y0 = 0.18in
    let h = 0.76in
    place(top + left, dx: x0, dy: y0)[
      #box(width: 0.8in, height: h)[
        #for rec in row.at("flora").split("|") [
          #place(top + left, dx: 0pt, dy: 0pt)[#flora-rec(rec, ah, 0pt, 0pt, h)]
        ]
      ]
    ]
  }
}

#let bead-row(word) = {
  let cs = lower(word).clusters()
  let n = calc.max(1, cs.len())
  let gap = calc.max(0.055in, calc.min(0.10in, 1.65in / n))
  let x0 = cardw / 2 - (n - 1) * gap / 2
  for (i, ch) in cs.enumerate() {
    place(top + left, dx: x0 + i * gap - 0.026in, dy: 1.72in)[
      #ellipse(width: 0.052in, height: 0.052in, fill: letter-color(ch), stroke: 0.35pt + white)
    ]
  }
}

#let flashcard(row) = {
  let word = row.at("word")
  let rank = int(row.at("rank"))
  box(width: outerw, height: outerh, stroke: none, fill: none)[
    #crop-ticks()
    #place(top + left, dx: marginx, dy: marginy)[
      #box(width: cardw, height: cardh)[
        #rect(width: 100%, height: 100%, fill: white, stroke: 1.7pt + blue, inset: 0pt)[]
        #fiducials(rank, "front")
        #place(center + horizon, dx: 0pt, dy: -0.20in)[
          #text(size: word-size(word), weight: "bold", fill: ink)[#word]
        ]
        // open dot, reading line, and arrow head
        #place(top + left, dx: 0.42in, dy: 1.43in)[
          #ellipse(width: 0.11in, height: 0.11in, fill: white, stroke: 1.25pt + ink)
        ]
        #place(top + left, dx: 0.54in, dy: 1.485in)[
          #line(length: 2.48in, angle: 0deg, stroke: 1.45pt + ink)
        ]
        #place(top + left, dx: 3.02in, dy: 1.485in)[
          #line(length: 0.12in, angle: 135deg, stroke: 1.45pt + ink)
        ]
        #place(top + left, dx: 3.02in, dy: 1.485in)[
          #line(length: 0.12in, angle: 225deg, stroke: 1.45pt + ink)
        ]
        #flora-art(word)
        #bead-row(word)
        #place(bottom + left, dx: 0.12in, dy: -0.07in)[
          #text(size: 5.5pt, fill: rgb("7b8794"))[nina sight words · #row.at("label") · front #rank]
        ]
      ]
    ]
  ]
}

#let cardback(row) = {
  let word = row.at("word")
  let rank = int(row.at("rank"))
  box(width: outerw, height: outerh, stroke: none, fill: none)[
    #crop-ticks()
    #place(top + left, dx: marginx, dy: marginy)[
      #box(width: cardw, height: cardh)[
        #rect(width: 100%, height: 100%, fill: white, stroke: 1.7pt + blue, inset: 0pt)[]
        #fiducials(rank, "back")
        #place(center + horizon, dx: -0.12in, dy: -0.25in)[
          #text(size: 11pt, fill: rgb("7b8794"))[answer side]
        ]
        #place(center + horizon, dx: -0.12in, dy: 0.10in)[
          #text(size: calc.max(21.0, calc.min(42.0, 180.0 / word.len())) * 1pt, weight: "bold", fill: ink)[#word]
        ]
        #place(bottom + left, dx: 0.12in, dy: -0.07in)[
          #text(size: 5.5pt, fill: rgb("7b8794"))[flip sounds the letters · back #rank]
        ]
      ]
    ]
  ]
}

// A duplex long-edge turn mirrors the sheet left/right. Reverse each pair on
// the back so a front and its answer share one cut card.
#let mirrorpairs(chunk) = {
  let out = ()
  for pair in chunk.chunks(2) {
    if pair.len() == 2 {
      out.push(pair.at(1))
      out.push(pair.at(0))
    } else {
      out.push(pair.at(0))
    }
  }
  out
}

#if selected.len() == 0 [
  #text(size: 16pt, weight: "bold")[No cards]
  #par[The `printlist` table names `#want`, but `sightwords` has no rows in that list.]
] else {
  for chunk in selected.chunks(8) {
    grid(
      columns: (outerw, outerw),
      rows: (outerh, outerh, outerh, outerh),
      gutter: 0pt,
      ..chunk.map(flashcard),
    )
    pagebreak()
    grid(
      columns: (outerw, outerw),
      rows: (outerh, outerh, outerh, outerh),
      gutter: 0pt,
      ..mirrorpairs(chunk).map(cardback),
    )
    pagebreak()
  }
}
