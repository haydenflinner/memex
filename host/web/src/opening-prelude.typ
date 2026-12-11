// Measured opening letters for prose and print. `opening` is deliberately
// plain-text v1: it measures candidate lines with Typst's own `measure`,
// emits those lines with real indentation and justified forced breaks, and
// lets the remainder return to the full measure. It is not a `place` hack:
// the cap is zero-width ink, while the text lines are actually shortened.
#let __opening_words(s) = s.trim().split(regex("\\s+")).filter(w => w != "")

#let __opening_fitlines(words, avail, count) = {
  let lines = ()
  let current = ""
  let wi = 0
  while lines.len() < count and wi < words.len() {
    while wi < words.len() {
      let cand = if current == "" { words.at(wi) } else { current + " " + words.at(wi) }
      let ww = measure(width: auto, [#cand]).width
      if ww <= avail or current == "" {
        current = cand
        wi = wi + 1
      } else {
        break
      }
    }
    lines.push(current)
    current = ""
  }
  (lines: lines, rest: words.slice(wi).join(" "))
}

#let __opening_vine(width, height, ink) = {
  place(top + left, dx: 0.8pt, dy: 1pt)[#line(length: height - 2pt, angle: 90deg, stroke: (paint: ink, thickness: 0.45pt))]
  for i in range(4) {
    let yy = 6pt + i * (height - 13pt) / 4
    let side = if calc.even(i) { 1.8pt } else { 4.4pt }
    place(top + left, dx: side, dy: yy)[#ellipse(width: 5.2pt, height: 2.2pt, stroke: (paint: ink, thickness: 0.38pt), fill: none)]
  }
}

// kind: "drop" sinks to the Nth baseline; "raised" keeps the initial on
// the first baseline and indents only the opening line. `width` can widen
// the measured initial box for letters like I that need a margin presence.
#let opening(body, kind: "drop", lines: 3, gap: 4pt, width: auto, ink: rgb("8f1f1f"), ornament: "vine", flora: none) = layout(size => {
  let s = body.trim()
  if s.len() < 2 { [#s] } else {
    let cap = s.slice(0, 1)
    let rest0 = s.slice(1).trim()
    let oneline = measure(width: size.width)[Ag].height
    let twoline = measure(width: size.width)[Ag#linebreak()Ag].height
    let pitch = twoline - oneline
    let n = if kind == "raised" { 1 } else { lines }
    let capsize = pitch * lines * 1.28
    let glyph = text(size: capsize, fill: ink, weight: "bold")[#cap]
    let natural = measure(width: auto, glyph).width
    let capwidth = if width == auto { calc.max(natural + 8pt, 28pt) } else { width }
    let capbox = box(width: capwidth)[
      #if flora != none { place(center + horizon)[#flora] } else if ornament == "vine" { __opening_vine(capwidth, pitch * lines, luma(116)) }
      #align(center)[#glyph]
    ]
    let indent = capwidth + gap
    let avail = size.width - indent
    if avail < 42pt or n < 1 {
      // Narrow measures get an honest fallback: no fake compression, just
      // the original paragraph with its letter in reading order.
      [#s]
    } else {
      let fit = __opening_fitlines(__opening_words(rest0), avail, n)
      let shift = if kind == "raised" { 0pt } else { pitch * (n - 1) }
      block(width: size.width)[
        #set par(first-line-indent: 0pt, linebreaks: "simple")
        #set text(hyphenate: false)
        #box(width: 0pt, height: 0pt, baseline: 0pt)[#move(dy: shift)[#capbox]]
        #for line in fit.lines {
          [#h(indent)#line#linebreak(justify: true)]
        }
        #fit.rest
      ]
    }
  }
})
