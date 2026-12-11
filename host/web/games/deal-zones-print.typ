// deal-zones-print. One US-letter table mat: six labeled zones, each with
// four original-ArUco corner fiducials. Ranks 224–247 are zone/corner
// identities; face and copy bits stay front/top so js-aruco and livecards
// decode them without a format fork.

#set page(width: 8.5in, height: 11in, margin: 0pt)
#set text(font: "Noto Sans", size: 9pt)

#let powers = (1, 2, 4, 8, 16, 32, 64, 128, 256, 512)
#let bit(id, n) = calc.rem(calc.quo(id, powers.at(n)), 2)
#let aruco-patterns = ((1, 0, 0, 0, 0), (1, 0, 1, 1, 1), (0, 1, 0, 0, 1), (0, 1, 1, 1, 0))
#let aruco(id, size) = {
  let cell = size / 7
  box(width: size, height: size)[
    #rect(width: 100%, height: 100%, fill: black, stroke: none)
    #for r in range(5) {
      let b1 = bit(id, 9 - 2 * r)
      let b3 = bit(id, 8 - 2 * r)
      let row = aruco-patterns.at(b1 * 2 + b3)
      for c in range(5) {
        if row.at(c) == 1 { place(top + left, dx: (c + 1) * cell, dy: (r + 1) * cell)[#rect(width: cell, height: cell, fill: white, stroke: none)] }
      }
    }
  ]
}

#let marker(id, x, y) = {
  place(top + left, dx: x - 0.045in, dy: y - 0.045in)[#rect(width: 0.39in, height: 0.39in, fill: white, stroke: none)]
  place(top + left, dx: x, dy: y)[#aruco(id, 0.30in)]
}

#let zone(x, y, title, body, base) = {
  place(top + left, dx: x, dy: y)[
    #box(width: 3.65in, height: 3.05in)[
      #rect(width: 100%, height: 100%, fill: rgb("f8fafc"), stroke: 1.4pt + rgb("334155"), radius: 0.10in)[]
      #place(center + top, dy: 0.42in)[#text(size: 20pt, weight: "bold", fill: rgb("172033"))[#title]]
      #place(center + top, dy: 0.82in)[#text(size: 8pt, fill: rgb("64748b"))[#body]]
      #place(bottom + left, dx: 0.13in, dy: -0.08in)[#text(size: 5.5pt, fill: rgb("94a3b8"))[ranks #base–#(base + 3) · deal table zone]]
    ]
  ]
  // corner order tl tr br bl; marker positions match src/dealzones.ts
  marker(base + 0, x + 0.12in, y + 0.12in)
  marker(base + 1, x + 3.65in - 0.42in, y + 0.12in)
  marker(base + 2, x + 3.65in - 0.42in, y + 3.05in - 0.42in)
  marker(base + 3, x + 0.12in, y + 3.05in - 0.42in)
}

#rect(width: 100%, height: 100%, fill: rgb("e8edf3"), stroke: none)
#place(center + top, dy: 0.12in)[#text(size: 8pt, weight: "bold", fill: rgb("334155"))[deal table — cut or fold nothing; the zones themselves are machine-readable]]
#zone(0.45in, 0.45in, "DRAW", "face-down draw pile", 224)
#zone(4.40in, 0.45in, "DISCARD", "face-up discard pile", 228)
#zone(0.45in, 3.80in, "BANK", "money and banked actions", 232)
#zone(4.40in, 3.80in, "PROPERTY", "sets, wilds and improvements", 236)
#zone(0.45in, 7.15in, "HAND", "one observed player; keep corner tags clear", 240)
#zone(4.40in, 7.15in, "PLAY", "pending action or payment offer", 244)
