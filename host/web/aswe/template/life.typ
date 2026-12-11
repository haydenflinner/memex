// LIFE's opening-page layout, as a Typst template for any article.
//
// Every dimension comes from the scan of LIFE, 10 September 1945, page
// 112 (host/web/aswe/life/life.json names the PDF; sha256 25d42a00…).
// The scan is 1280 × 1772 px. The body text keeps one line pitch on
// every page, 19.22 px, so the template counts in that unit, `b`: change
// the paper and every measure follows. lessons/devlog-aswe-video-2026-12-04.memex
// card 7 has the table of measurements.
//
//   #import "life.typ": life-article, stars
//   #show: life-article.with(
//     art: image("picture.png"), caption: [WHAT THE PICTURE SHOWS],
//     head: [AS WE MAY THINK],
//     deck: ([A TOP U.S. SCIENTIST FORESEES A POSSIBLE FUTURE WORLD], [IN WHICH MAN-MADE MACHINES WILL START TO THINK]),
//     byline: [VANNEVAR BUSH], office: [DIRECTOR OF THE OFFICE …], source: [Condensed from the _Atlantic Monthly_, July 1945],
//     folio: 112,
//   )
//   Body paragraphs. #stars() Then more.

// The scan's own numbers, in pixels of the 1280-px-wide page.
#let SCAN = (
  page-w: 1280, page-h: 1772,
  pitch: 19.22,            // body baseline to baseline, all pages
  margin-top: 123, margin-left: 57, measure: 1183,
  plate-h: 722,            // the art: 37.6 lines, 40.7 % of the page height
  cap-gap: 11, cap-cap: 10, // caption: gap below the art, cap height
  head-gap: 52, head-cap: 80,
  deck-gap: 30, deck-cap: 29, deck-pitch: 49,
  by-gap: 18, by-cap: 14, office-gap: 14, office-cap: 10, src-gap: 12, src-cap: 10,
  body-gap: 24, gutter: 32, folio-y: 1717,
)

// A run of capitals with a given cap height, whatever the face.
#let caps(body, cap, font, weight: "bold", tracking: 0em) = context {
  let probe = measure(text(font: font, weight: weight, size: 100pt, top-edge: "cap-height", bottom-edge: "baseline")[H]).height
  text(font: font, weight: weight, size: cap * (100pt / probe), top-edge: "cap-height", bottom-edge: "baseline", tracking: tracking, body)
}

// LIFE's section break: three asterisks, centred, a line above and below.
#let stars() = align(center, block(above: 1em, below: 1em)[\*#h(3em)\*#h(3em)\*])

#let life-article(
  art: none, caption: none, head: [], deck: (), byline: none, office: none, source: none, folio: none,
  paper: (10.5in, 10.5in * 1772 / 1280),
  head-font: "Futura", body-font: "Baskerville",
  ink: rgb("#17130f"), paper-fill: white,
  body,
) = {
  let (pw, ph) = paper
  let px(v) = pw * v / SCAN.page-w
  let b = px(SCAN.pitch)
  set page(width: pw, height: ph, fill: paper-fill,
    margin: (top: px(SCAN.margin-top), left: px(SCAN.margin-left), right: pw - px(SCAN.margin-left + SCAN.measure), bottom: ph - px(SCAN.folio-y) + b),
    footer: if folio != none { context align(if calc.even(counter(page).get().first() + folio - 1) { left } else { right },
      caps(str(folio + counter(page).get().first() - 1), px(12), head-font)) },
    footer-descent: 0pt)
  set text(font: body-font, size: 0.84 * b, fill: ink, lang: "en", hyphenate: true)
  // the body's line pitch is b: leading is the pitch less the face's own height
  set par(justify: true, leading: b - 0.84 * b * 0.72, spacing: b - 0.84 * b * 0.72, first-line-indent: (amount: 1em, all: false))
  set text(top-edge: 0.72em, bottom-edge: 0em)

  // the art, the full measure wide and 37.6 lines tall
  if art != none {
    block(width: 100%, height: px(SCAN.plate-h), clip: true, below: px(SCAN.cap-gap), {
      set image(width: 100%, height: 100%, fit: "cover")
      art
    })
  }
  if caption != none {
    block(width: 100%, below: px(SCAN.head-gap), par(justify: true, leading: px(5))[#caps(caption, px(SCAN.cap-cap), head-font, tracking: 0.03em)])
  }
  align(center, block(below: px(SCAN.deck-gap), caps(head, px(SCAN.head-cap), head-font, weight: "medium", tracking: 0.01em)))
  for (i, line) in deck.enumerate() {
    block(width: 100%, above: 0pt, below: if i + 1 < deck.len() { px(SCAN.deck-pitch - SCAN.deck-cap) } else { px(SCAN.by-gap) },
      layout(size => {
        // LIFE writes each deck line to fill the measure; a line that is too long is set smaller to fit
        let w = measure(caps(line, px(SCAN.deck-cap), head-font)).width
        let cap = if w > size.width { px(SCAN.deck-cap) * (size.width / w) * 0.98 } else { px(SCAN.deck-cap) }
        par(justify: true, caps(line, cap, head-font) + linebreak(justify: true))
      }))
  }
  if byline != none {
    align(center, block(below: px(SCAN.office-gap), [#caps(lower[by], px(SCAN.by-cap) * 0.95, head-font) #caps(byline, px(SCAN.by-cap), head-font)]))
  }
  if office != none { align(center, block(below: px(SCAN.src-gap), caps(office, px(SCAN.office-cap), head-font))) }
  if source != none {
    align(center, block(below: px(SCAN.body-gap), text(font: head-font, weight: "medium", size: px(SCAN.src-cap) * 1.4, source)))
  }
  // two columns on the opening page, a gutter of 1.66 lines
  columns(2, gutter: px(SCAN.gutter), body)
}
