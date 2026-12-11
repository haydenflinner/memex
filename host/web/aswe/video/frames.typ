// Frames for the two-minute As We May Think film. One page is one scene;
// render.sh names them by the scene keys in script.txt, in this order.
// Compile from the repo root: typst compile --root ../../../.. frames.typ
#let W = 1280pt
#let H = 720pt
#set page(width: W, height: H, margin: 0pt, fill: white)
#let ink = rgb("#111111")
#let grey = rgb("#6b6b6b")
#let faint = rgb("#d9d9d9")
#let red = rgb("#9f0f80")
#let tint = rgb("#f7eaf4")
#set text(font: "Libertinus Serif", size: 24pt, fill: ink, lang: "en")
#let mono(s, size: 13pt, fill: grey) = text(font: "Iosevka", size: size, fill: fill, tracking: 0.06em, s)
#let quote-face = "Hoefler Text"

#let shots = "/vannevar/public/shots/"

// The running head and foot every scene shares.
#let frame(no, label, cite: none, body) = {
  place(top + left, dx: 64pt, dy: 36pt, mono(upper("As We May Think · Vannevar Bush · 1945")))
  place(top + right, dx: -64pt, dy: 36pt, mono([#no · #label], fill: red))
  place(top + left, dx: 64pt, dy: 60pt, line(length: W - 128pt, stroke: 0.6pt + faint))
  if cite != none {
    place(bottom + left, dx: 64pt, dy: -34pt, mono(cite, size: 12pt))
  }
  body
}

// A quotation from the essay, set large.
#let bigquote(body, size: 44pt, width: 1000pt) = block(width: width)[
  #set par(leading: 0.5em, justify: false)
  #text(font: quote-face, size: size, style: "italic", body)
]

// A small card on a diagram: an item in a record.
#let item(x, y, w, h, top, bottom: none, on: false, red-edge: false) = place(dx: x, dy: y,
  rect(width: w, height: h, inset: 10pt, fill: if on { tint } else { white },
    stroke: if red-edge { 1.6pt + red } else if on { 1.4pt + ink } else { 0.9pt + rgb("#9a9a9a") })[
    #set par(leading: 0.42em)
    #text(size: 17pt, weight: if on { "semibold" } else { "regular" }, top)
    #if bottom != none { linebreak(); text(size: 13pt, fill: grey, bottom) }
  ])
#let seg(a, b, stroke: 1pt + rgb("#9a9a9a")) = place(line(start: a, end: b, stroke: stroke))
#let dot(p, r: 5pt, fill: red) = place(dx: p.at(0) - r, dy: p.at(1) - r, circle(radius: r, fill: fill, stroke: 0.8pt + ink))
#let arrowhead(p, dir, color: red, s: 9pt) = {
  // dir: unit vector (dx, dy) as floats
  let (dx, dy) = dir
  let (x, y) = p
  let b = (x - dx * s, y - dy * s)
  let n = (-dy * s * 0.5, dx * s * 0.5)
  place(polygon(fill: color, stroke: none, (x, y), (b.at(0) + n.at(0), b.at(1) + n.at(1)), (b.at(0) - n.at(0), b.at(1) - n.at(1))))
}

// ───────────────────────── 1. title
#frame("1945", "The Atlantic Monthly, July", cite: [Portrait: Harris & Ewing, 1939 · Library of Congress, no known restrictions])[
  #place(dx: 64pt, dy: 96pt, box(clip: true, width: 420pt, height: 560pt,
    image("/vannevar/public/art/bush-1939-800.webp", width: 420pt, height: 560pt, fit: "cover")))
  #place(dx: 544pt, dy: 150pt, block(width: 672pt)[
    #mono("an essay", size: 16pt, fill: red)
    #v(4pt)
    #text(font: quote-face, size: 74pt, weight: "bold", tracking: -0.01em)[As We May Think]
    #v(-6pt)
    #text(size: 30pt)[Vannevar Bush]
    #v(26pt)
    #line(length: 120pt, stroke: 2pt + red)
    #v(10pt)
    #set par(leading: 0.55em)
    #text(size: 22pt, fill: grey)[Director of the Office of Scientific Research and Development, writing as the war ended, about what scientists should build next.]
  ])
]

#pagebreak()
// ───────────────────────── 2. problem: filing by subclass
#frame("§5", "Selection is the real problem", cite: [As We May Think, ¶65])[
  #let N = (
    rec: (380pt, 110pt), sci: (100pt, 230pt), his: (380pt, 230pt), law: (600pt, 230pt),
    phy: (20pt, 350pt), che: (180pt, 350pt), cru: (380pt, 350pt),
    mec: (20pt, 470pt), bow: (380pt, 470pt), ela: (20pt, 590pt),
  )
  #let c(k) = (N.at(k).at(0) + 70pt, N.at(k).at(1))
  #let link(a, b, s: 1pt + rgb("#9a9a9a")) = seg((c(a).at(0), c(a).at(1) + 52pt), c(b), stroke: s)
  #place(dx: 20pt, dy: 0pt)[
    #link("rec", "sci", s: 2.2pt + ink) #link("rec", "his") #link("rec", "law")
    #link("sci", "phy", s: 2.2pt + ink) #link("sci", "che") #link("his", "cru")
    #link("phy", "mec", s: 2.2pt + ink) #link("cru", "bow") #link("mec", "ela", s: 2.2pt + ink)
    #for (k, t, sub, on) in (
      ("rec", "The record", "everything", true), ("sci", "Science", none, true), ("his", "History", none, false),
      ("law", "Law", none, false), ("phy", "Physics", none, true), ("che", "Chemistry", none, false),
      ("cru", "The Crusades", none, false), ("mec", "Mechanics", none, true), ("bow", "The Turkish bow", none, false),
      ("ela", "Elasticity", "found", true),
    ) { item(N.at(k).at(0), N.at(k).at(1), 140pt, 52pt, t, bottom: sub, on: on) }
    // the climb back out to the top, and down a new path
    #place(curve(stroke: (paint: red, thickness: 1.8pt, dash: "dashed"),
      curve.move((160pt, 616pt)),
      curve.cubic((300pt, 616pt), (350pt, 600pt), (350pt, 520pt)),
      curve.line((350pt, 180pt)),
      curve.cubic((350pt, 150pt), (356pt, 136pt), (378pt, 136pt)),
    ))
    #place(curve(stroke: (paint: red, thickness: 1.8pt, dash: "dashed"),
      curve.move((522pt, 136pt)),
      curve.cubic((556pt, 136pt), (560pt, 160pt), (560pt, 190pt)),
      curve.line((560pt, 470pt)),
      curve.cubic((560pt, 492pt), (548pt, 496pt), (524pt, 496pt)),
    ))
    #arrowhead((522pt, 496pt), (-1.0, 0.0))
    #place(dx: 200pt, dy: 650pt, mono("climb back out · re-enter on a new path", fill: red, size: 13pt))
  ]
  #place(dx: 820pt, dy: 140pt, block(width: 396pt)[
    #set par(leading: 0.55em)
    #text(font: quote-face, size: 27pt, style: "italic")[“…information is found (when it is) by tracing it down from subclass to subclass. It can be in only one place … Having found one item, moreover, one has to emerge from the system and re-enter on a new path.”]
    #v(18pt)
    #text(size: 20pt, fill: grey)[A filing system asks you to know where a thing lives before you can find it.]
  ])
]

#pagebreak()
// ───────────────────────── 3. mind
#frame("§6", "The human mind", cite: [As We May Think, ¶66])[
  // a faint web of trails around the words, one trail lit
  #let pts = range(90).map(i => {
    let a = calc.rem(i * 7919 + 13, 997) / 997
    let b = calc.rem(i * 104729 + 71, 991) / 991
    (70pt + a * 1140pt, 90pt + b * 580pt)
  }).filter(p => not (p.at(1) > 180pt and p.at(1) < 540pt and p.at(0) > 150pt and p.at(0) < 1130pt))
  #let dist(p, q) = calc.sqrt(calc.pow((p.at(0) - q.at(0)) / 1pt, 2) + calc.pow((p.at(1) - q.at(1)) / 1pt, 2))
  #for i in range(pts.len()) {
    for j in range(i + 1, pts.len()) {
      if dist(pts.at(i), pts.at(j)) < 150 { seg(pts.at(i), pts.at(j), stroke: 0.7pt + rgb("#e3e3e3")) }
    }
  }
  #for p in pts { place(dx: p.at(0) - 3pt, dy: p.at(1) - 3pt, circle(radius: 3pt, fill: rgb("#d4d4d4"), stroke: none)) }
  // walk from the leftmost top point to its nearest unvisited neighbour, five steps
  #let top = pts.filter(p => p.at(1) < 180pt).sorted(key: p => p.at(0))
  #let walk = (top.at(0),)
  #for _ in range(6) {
    let last = walk.last()
    let cand = top.filter(p => p not in walk).sorted(key: p => dist(p, last))
    if cand.len() > 0 { walk.push(cand.at(0)) }
  }
  #for k in range(walk.len() - 1) { seg(walk.at(k), walk.at(k + 1), stroke: 2pt + red) }
  #for p in walk { dot(p, r: 6pt) }
  #place(center + horizon, dy: 10pt, block(inset: (x: 36pt, y: 26pt))[
    #align(center)[
      #text(font: quote-face, size: 50pt, style: "italic")[“The human mind does not work that way.]\
      #v(-6pt)
      #text(font: quote-face, size: 72pt, style: "italic", fill: red)[It operates by association.”]
      #v(10pt)
      #text(size: 22pt, fill: grey)[“With one item in its grasp, it snaps instantly to the next …”]
    ]
  ])
]

#pagebreak()
// ───────────────────────── 4. the memex desk
#frame("§6", "The memex", cite: [Drawn from ¶68–¶71 · after the vannevar.tech drawing])[
  #let S = 1.5 // drawing scale: svg units to pt
  #let ox = 230pt
  #let oy = 110pt
  #place(dx: ox, dy: oy, image("memex.svg", width: 480pt * S))
  #let lab(px, py, tx, ty, body, w: 250pt, rt: false) = {
    let a = (ox + px * S * 1pt, oy + py * S * 1pt)
    seg(a, (tx, ty), stroke: 0.9pt + red)
    place(dx: a.at(0) - 3.5pt, dy: a.at(1) - 3.5pt, circle(radius: 3.5pt, fill: red, stroke: none))
    place(dx: if rt { tx + 8pt } else { tx - w - 8pt }, dy: ty - 14pt, block(width: w)[
      #set par(leading: 0.42em)
      #set align(if rt { left } else { right })
      #text(size: 18pt, body)
    ])
  }
  #lab(110, 80, 320pt, 150pt, [“slanting translucent screens”], w: 220pt)
  #lab(226, 174, 600pt, 590pt, [“a keyboard, and sets of buttons and levers”], w: 300pt, rt: true)
  #lab(386, 234, 1020pt, 470pt, [“in one end is the stored material”: microfilm], rt: true, w: 200pt)
  #lab(390, 172, 1020pt, 300pt, [“a transparent platen” for longhand notes], rt: true, w: 200pt)
  // the trail: a leader up through the gap between the screens
  #let tp = (ox + 203 * S * 1pt, oy + 136 * S * 1pt)
  #seg(tp, (tp.at(0), 112pt), stroke: 0.9pt + red)
  #place(dx: tp.at(0) - 200pt, dy: 82pt, block(width: 400pt, align(center, text(size: 18pt, fill: red)[two items, tied: a trail])))
  #place(dx: 64pt, dy: 560pt, block(width: 420pt)[
    #set par(leading: 0.5em)
    #text(font: quote-face, size: 28pt, style: "italic")[“An enlarged intimate supplement to his memory.”]
  ])
]

#pagebreak()
// ───────────────────────── 5. tying
#frame("§7", "Associative indexing", cite: [As We May Think, ¶75])[
  #place(dx: 120pt, dy: 120pt, bigquote(size: 56pt, width: 1040pt)[“The process of tying two items together is #text(fill: red)[the important thing].”])
    #item(120pt, 380pt, 300pt, 80pt, [An encyclopedia], bottom: [“an interesting but sketchy article” on the bow], on: true)
  #item(860pt, 380pt, 300pt, 80pt, [A history], bottom: [“another pertinent item”], on: true)
  #place(curve(stroke: 2.4pt + red, curve.move((420pt, 420pt)), curve.line((640pt, 510pt)), curve.line((860pt, 420pt))))
  #dot((420pt, 420pt), r: 7pt) #dot((640pt, 510pt), r: 7pt) #dot((860pt, 420pt), r: 7pt)
  #place(dx: 520pt, dy: 540pt, block(width: 240pt, align(center, mono("one tap · the tie is kept", fill: red, size: 14pt))))
]

#pagebreak()
// ───────────────────────── 6. the bow-and-arrow trail
#frame("§7", "A trail", cite: [As We May Think, ¶78–¶79])[
  #place(dx: 64pt, dy: 92pt, text(size: 30pt)[Why was the short Turkish bow better than the English long bow?])
  // main trail along the top, side trail branching down
  #let Y = 220pt
  #let cards = (
    (64pt, [Encyclopedia], [the bow and arrow]),
    (334pt, [History], [the Crusades]),
    (604pt, [Materials], [what bows were made of]),
    (874pt, [His own note], [“longhand analysis of his own”]),
  )
  #for k in range(cards.len() - 1) {
    let x1 = cards.at(k).at(0) + 210pt
    let x2 = cards.at(k + 1).at(0)
    seg((x1, Y + 45pt), (x2, Y + 45pt), stroke: 2.4pt + red)
    arrowhead((x2, Y + 45pt), (1.0, 0.0))
  }
  #for (x, t, b) in cards { item(x, Y, 210pt, 80pt, t, bottom: b, on: true) }
  // side trail
  #let SY = 430pt
  #place(curve(stroke: (paint: red, thickness: 1.8pt, dash: "dashed"),
    curve.move((709pt, Y + 90pt)), curve.cubic((709pt, 380pt), (500pt, 360pt), (440pt, SY))))
  #arrowhead((440pt, SY), (-0.5, 0.86))
  #item(334pt, SY, 230pt, 90pt, [Textbook], bottom: [elasticity], red-edge: true)
  #seg((564pt, SY + 45pt), (624pt, SY + 45pt), stroke: (paint: red, thickness: 1.8pt, dash: "dashed"))
  #arrowhead((624pt, SY + 45pt), (1.0, 0.0))
  #item(624pt, SY, 260pt, 90pt, [Tables], bottom: [of physical constants], red-edge: true)
  #place(dx: 64pt, dy: SY + 20pt, block(width: 250pt)[
    #set par(leading: 0.45em)
    #mono("side trail", fill: red, size: 14pt)\
    #text(size: 17pt, fill: grey)[“he branches off on a side trail”]
  ])
  // the copy for a friend
  #place(dx: 940pt, dy: SY - 10pt, block(width: 280pt)[
    #set par(leading: 0.5em)
    #rect(width: 270pt, inset: 12pt, stroke: (paint: ink, thickness: 1pt, dash: "dotted"))[
      #mono("years later", fill: red, size: 13pt)\
      #text(size: 18pt)[“photographs the whole trail out, and passes it to his friend”]
    ]
  ])
  #place(dx: 64pt, dy: 600pt, text(size: 22pt, fill: grey)[The trail is a named, ordered thing. It does not fade, and it can be handed on.])
]

#pagebreak()
// ───────────────────────── 7. what he got right and wrong
#frame("1945 → now", "What he saw, what he missed", cite: [Commentary from the edition's trail pages: storage-density, new-encyclopedias, memex-trails])[
  #let col(x, head, rows, mark) = place(dx: x, dy: 110pt, block(width: 520pt)[
    #mono(head, size: 16pt, fill: if mark == "+" { ink } else { red })
    #v(4pt)
    #line(length: 520pt, stroke: 1.2pt + ink)
    #set par(leading: 0.48em)
    #for (a, b) in rows {
      v(12pt)
      grid(columns: (34pt, 1fr),
        text(size: 22pt, fill: if mark == "+" { ink } else { red }, weight: "bold", mark),
        [#text(size: 22pt, a)\ #text(size: 16pt, fill: grey, b)])
    }
  ])
  #col(64pt, "HE SAW", (
    ([The trail as the primitive], [tie two items, keep the path, hand it on]),
    ([A library at desk scale], [512 GB holds about 853,000 books of plain text]),
    ([The walnut camera], [“a lump a little larger than a walnut” on the forehead]),
    ([Speech into the record], [the Vocoder and the stenotype, closing the loop]),
  ), "+")
  #col(696pt, "HE MISSED", (
    ([The mechanism], [microfilm, levers and dry photography, not chips]),
    ([Consumption came first], [the first memexes were feeds and search boxes]),
    ([The cost of indexing power], [who holds the index, and what they do with it]),
  ), "–")
  #place(dx: 64pt, dy: 590pt, block(width: 1150pt)[
    #line(length: 1150pt, stroke: 0.6pt + faint)
    #v(6pt)
    #text(font: quote-face, size: 34pt, style: "italic")[The web kept his link, and dropped his #text(fill: red)[trail].]
  ])
]

#pagebreak()
// ───────────────────────── 8. Nina: the edition
#let cards = json("/host/web/aswe/payload/cards.json").main
#let typecard = cards.at(0).text.split("\n").slice(1).join("\n")
#let delink(s) = s.replace(regex("\[\[([^|\]]+)\|([^\]]+)\]\]"), m => "#underline[#text(fill: rgb(\"#000072\"))[" + m.captures.at(1) + "]]")
#frame("2026", "Nina", cite: [Left: the edition's first two cards, set from their own Typst source in host/web/aswe/payload/cards.json])[
  #place(dx: 64pt, dy: 92pt, block(width: 600pt, height: 560pt, inset: 26pt, fill: white, stroke: 0.8pt + rgb("#bdbdbd"), clip: true)[
    #set text(size: 14pt)
    #show heading.where(level: 1): set text(size: 30pt)
    #show heading.where(level: 2): set text(size: 19pt)
    #eval(typecard + "\n" + delink(cards.at(1).text) + "\n" + delink(cards.at(2).text), mode: "markup")
  ])
  #place(dx: 720pt, dy: 120pt, block(width: 500pt)[
    #set par(leading: 0.5em)
    #mono("THE SYSTEM", size: 14pt, fill: red)\
    #text(size: 60pt, weight: "bold")[Nina]\
    #v(-10pt)
    #text(size: 21pt, fill: grey)[documents where prose, data, code and checks share one page]
    #v(26pt)
    #mono("THE COMPANY", size: 14pt, fill: red)\
    #text(size: 60pt, weight: "bold")[Vannevar]\
    #v(-10pt)
    #text(size: 21pt, fill: grey)[named after him]
    #v(30pt)
    #line(length: 500pt, stroke: 0.6pt + faint)
    #v(8pt)
    #grid(columns: (130pt, 1fr), row-gutter: 18pt, align: horizon,
      text(size: 26pt, weight: "bold")[7,904], text(size: 17pt)[words, from the MIT PDF's text layer],
      text(size: 26pt, weight: "bold")[0.9995], text(size: 17pt)[match against an independent extractor],
      text(size: 26pt, weight: "bold")[8], text(size: 17pt)[transcription errors, kept and named],
      text(size: 26pt, weight: "bold")[8], text(size: 17pt)[trail pages that test his claims],
    )
  ])
]

#pagebreak()
// ───────────────────────── 9. a trail page: storage density
#frame("2026", "Trail page: storage-density", cite: [Screenshot: the storage-density page in Nina, computed live from its three sliders])[
  #place(dx: 64pt, dy: 88pt, rect(inset: 0pt, stroke: 0.8pt + rgb("#bdbdbd"),
    box(clip: true, width: 760pt, height: 566pt, image(shots + "aswe-storage-density.webp", width: 760pt))))
  #place(dx: 868pt, dy: 120pt, block(width: 350pt)[
    #set par(leading: 0.5em)
    #text(font: quote-face, size: 26pt, style: "italic")[“The Encyclopoedia Britannica could be reduced to the volume of a matchbox. A library of a million volumes could be compressed into one end of a desk.”]
    #v(6pt)
    #mono("¶33", size: 12pt)
    #v(24pt)
    #text(size: 52pt, weight: "bold", fill: red)[853,333]\
    #v(-8pt)
    #text(size: 20pt)[books of plain text in a 512 GB phone, at 300 pages of 2,000 characters]
    #v(14pt)
    #text(size: 17pt, fill: grey)[The page says the honest half too: scanned page images are much heavier.]
  ])
]

#pagebreak()
// ───────────────────────── 10. honest: where Nina falls short
#frame("2026", "Trail versus link", cite: [Left: the memex-trails page in Nina. Right: the reading bar, as committed on 4 December 2026])[
  #place(dx: 64pt, dy: 88pt, rect(inset: 0pt, stroke: 0.8pt + rgb("#bdbdbd"),
    box(clip: true, width: 640pt, height: 454pt, image(shots + "aswe-memex-trails.webp", width: 640pt))))
  #place(dx: 64pt, dy: 560pt, block(width: 640pt)[
    #set par(leading: 0.5em)
    #text(size: 19pt)[“Nina still needs a trail object: ordered links, named branches, comments at nodes, export of the trail itself.”]
    #v(2pt)
    #mono("memex-trails, Trail versus mention", size: 12pt)
  ])
  #place(dx: 760pt, dy: 110pt, block(width: 460pt)[
    #set par(leading: 0.5em)
    #mono("A NINA LINK", size: 14pt, fill: red)\
    #text(size: 22pt)[one edge: what points here?]
    #v(16pt)
    #mono("A BUSH TRAIL", size: 14pt, fill: red)\
    #text(size: 22pt)[an authored path: how did I get here, and how can you walk it too?]
    #v(30pt)
    #mono("TONIGHT · THE READING BAR", size: 14pt, fill: red)
    #v(6pt)
    #rect(width: 460pt, inset: 12pt, stroke: 1pt + ink, radius: 3pt)[
      #set text(font: "Iosevka", size: 13.5pt)
      #text(fill: grey)[as-we-may-think]#text(fill: red)[ › ]#text(fill: grey)[memex-trails]#text(fill: red)[ › ]*new-encyclopedias*
    ]
    #v(4pt)
    #text(size: 17pt, fill: grey)[Each page you came through is a crumb, and a press walks back. The full trail object is next.]
  ])
]

#pagebreak()
// ───────────────────────── 11. trail blazers
#frame("§8", "The far record", cite: [As We May Think, ¶82 · narration: macOS voice Samantha · made in Nina's repository, 4 December 2026])[
  #place(dx: 120pt, dy: 150pt, bigquote(size: 46pt, width: 1040pt)[“There is a new profession of #text(fill: red)[trail blazers], those who find delight in the task of establishing useful trails through the enormous mass of the common record.”])
  // the mark: two items tied through a third
  #let m0 = (604pt, 520pt)
  #place(curve(stroke: 3pt + red, curve.move((560pt, 500pt)), curve.line((604pt, 556pt)), curve.line((648pt, 500pt))))
  #dot((560pt, 500pt), r: 9pt) #dot((604pt, 556pt), r: 9pt) #dot((648pt, 500pt), r: 9pt)
  #place(dx: 0pt, dy: 590pt, block(width: W, align(center)[
    #text(size: 30pt, weight: "bold")[Nina]
    #h(14pt)
    #text(size: 20pt, fill: grey)[As We May Think, as a live edition: reference/as-we-may-think]
  ]))
]
