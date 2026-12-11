// The print medium's page style and helpers (docs/medium.md), shared by
// scripts/print-chapter.ts (one chapter) and scripts/print-book.ts (a
// whole book). A chapter body imports this file for the helpers. The
// document that holds it applies `book-style` with `#show:`.

/// A chapter opener. It is a level-1 heading, so the contents and the
/// running head find it.
#let chapter-title(number, title, sub) = {
  pagebreak(weak: true)
  v(0.4in)
  heading(level: 1, outlined: true, bookmarked: true,
    if number == none [#title] else [#number #h(0.5em) #title])
  if sub != none { align(center, text(size: 13pt, style: "italic", sub)) }
  v(2pt)
  rect(width: 100%, height: 1.2pt, fill: luma(60))
}

/// The page style: Letter, a wide left margin, the book's name and the
/// current chapter in the running head.
#let book-style(name, body) = {
  set document(title: name, author: "Nina", date: auto)
  set page(paper: "us-letter", margin: (left: 1.6in, right: 1in, y: 1in), numbering: "1",
    header: context {
      let here-page = here().page()
      // no head on a page that opens a chapter
      let opens = query(heading.where(level: 1)).any(h => h.location().page() == here-page)
      if not opens and here-page > 1 {
        let before = query(heading.where(level: 1).before(here()))
        set text(size: 8pt, fill: luma(110))
        [#name #h(1fr) #if before.len() > 0 { before.last().body }]
      }
    })
  set text(size: 10.5pt, fallback: true, lang: "en")
  set par(justify: true, leading: 0.62em)
  show heading.where(level: 1): it => align(center, block(below: 0.6em, text(size: 22pt, weight: "bold", it.body)))
  show heading.where(level: 2): it => block(above: 1.6em, below: 0.8em, text(size: 13pt, weight: "bold", it.body))
  show heading.where(level: 3): it => block(above: 1.2em, below: 0.6em, text(size: 10.5pt, weight: "bold", it.body))
  show raw.where(block: true): it => block(width: 100%, fill: luma(246), inset: 8pt, radius: 2pt, text(size: 8.6pt, it))
  show raw.where(block: false): it => text(size: 0.92em, it)
  body
}

/// A code card: one Typst content value per line, colored by token.
#let mimas-code(lines) = block(width: 100%, fill: luma(246), inset: 8pt, radius: 2pt, {
  set text(font: "DejaVu Sans Mono", size: 8.6pt, fill: rgb("#383a42"))
  set par(justify: false, leading: 0.62em)
  lines.join(linebreak())
})

/// Code inside a line of prose or a table cell.
#let mimas-inline(c) = text(font: "DejaVu Sans Mono", size: 0.92em, fill: rgb("#383a42"), c)

/// A code card as the editor shows it: one row per line, each a verdict
/// (`true` ✓, `false` ✗, `none`), the line's code, and a note for the end
/// of the line (`= 30 px`, `→ hi`, a failed check's message) or `none`.
#let mimas-card(rows) = block(width: 100%, fill: luma(246), inset: (x: 4pt, y: 8pt), radius: 2pt, {
  set text(font: "DejaVu Sans Mono", size: 8.6pt, fill: rgb("#383a42"))
  set par(justify: false, leading: 0.62em)
  grid(columns: (10pt, 1fr), row-gutter: 0.62em - 0.2em, ..rows.map(((ok, code, note)) => (
    if ok == true { text(fill: rgb("#2a9d4b"), size: 7.5pt)[✓] } else if ok == false { text(fill: rgb("#d62828"), size: 7.5pt)[✗] },
    // the strut gives a blank line its height
    { box(height: 0.75em); code; if note != none { h(1.4em); text(fill: luma(120), note) } },
  )).flatten())
})

/// The pictures of one card, side by side, each over the name it is bound to.
#let pics(..items) = block(width: 100%, above: 6pt, below: 10pt, items.pos().map(it =>
  box(inset: (right: 16pt, bottom: 6pt), stack(spacing: 4pt, it.img, text(font: "DejaVu Sans Mono", size: 7.5pt, fill: luma(100), it.name)))
).join(h(0pt)))

/// A data card as the editor shows it: its name, the table as recorded,
/// then each question line with its answer at the end (rows as `mimas-card`).
/// `units` is each column's unit or dtype, as the frame reports it —
/// `lb`, `usd/lb`, `f64` — printed small under the header, the way the
/// echoed table carries it. Empty `()` prints no units row.
#let data-card(name, header, units, rows, asks) = block(width: 100%, above: 6pt, below: 10pt, {
  set par(justify: false)
  if name != none { text(size: 8pt, style: "italic", fill: luma(90), name); v(2pt) }
  table(columns: header.len(), stroke: none, inset: (x: 6pt, y: 3pt), align: left,
    table.hline(stroke: 0.6pt),
    ..header.map(h => text(size: 8.6pt, weight: "bold", h)),
    table.hline(stroke: 0.3pt),
    ..(if units.len() > 0 {
      units.map(u => text(size: 7.5pt, fill: luma(110), u)) + (table.hline(stroke: 0.3pt),)
    } else { () }),
    ..rows.flatten().map(c => text(size: 8.6pt, c)),
    table.hline(stroke: 0.6pt))
  if asks.len() > 0 { mimas-card(asks) }
})

/// A widget card: each control's name, kind and current value.
#let widget-card(name, rows) = block(width: 100%, above: 6pt, below: 10pt, inset: 6pt,
  stroke: 0.5pt + luma(180), radius: 3pt, {
  set text(size: 8.6pt)
  text(size: 8pt, style: "italic", fill: luma(90), name)
  linebreak()
  rows.map(((n, k, v)) => [#text(font: "DejaVu Sans Mono", n) #h(6pt) #text(fill: luma(110), k) #h(1fr) #text(font: "DejaVu Sans Mono", v)]).join(linebreak())
})

/// A sheet card: its name, column letters, and the computed rows.
#let sheet-card(name, head, rows) = block(width: 100%, above: 6pt, below: 10pt, {
  set par(justify: false)
  text(size: 8pt, style: "italic", fill: luma(90), name)
  v(2pt)
  table(columns: head.len(), stroke: 0.4pt + luma(190), inset: (x: 5pt, y: 3pt), align: right,
    fill: (c, r) => if r == 0 or c == 0 { luma(240) },
    ..head.map(h => text(size: 7.5pt, fill: luma(100), h)),
    ..rows.flatten().map(c => text(size: 8.6pt, c)))
})

/// A card typed as plain lines (a chart spec): its kind, then the lines.
#let spec-card(kind, lines) = block(width: 100%, fill: luma(246), inset: 8pt, radius: 2pt, above: 6pt, below: 4pt, {
  set text(font: "DejaVu Sans Mono", size: 8.6pt)
  set par(justify: false, leading: 0.5em)
  text(size: 7pt, fill: luma(120), kind)
  linebreak()
  lines.join(linebreak())
})

/// r[impl app.print.index] — the index entries a book's chapters
/// produce. Every `#metadata("term") <idx>` the chapters carry (from
/// `// index[…]` marks, see src/indexkit.ts) contributes its term and
/// its page. The result is (term, pages) pairs, sorted case-blind, the
/// page list deduped so one page cites once per term — data the test
/// queries, and index-body renders.
#let index-entries() = {
  let marks = query(<idx>)
  let by-term = (:)
  for m in marks {
    let t = str(m.value)
    let p = counter(page).at(m.location()).first()
    if t in by-term { by-term.at(t).push(p) } else { by-term.insert(t, (p,)) }
  }
  by-term.keys().sorted(key: t => lower(t)).map(t => (t, by-term.at(t).dedup().sorted()))
}

/// The index section a book appends: each entry with its page numbers.
#let index-body() = context {
  columns(2, gutter: 20pt, {
    set text(size: 8.6pt)
    set par(leading: 0.72em)
    for (t, pages) in index-entries() {
      block(below: 3pt, [#t #box(width: 1fr, repeat[.]) #pages.map(str).join(", ")])
    }
  })
}
