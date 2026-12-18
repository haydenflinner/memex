// memex-spec.typ -- theme and requirement machinery for the Memex / Lina
// specification.
//
// Public API (see README.md):
//   #show: spec.with(..)        document template
//   #cover(..)  #how-to-read()  front matter
//   #chapter("id", tier)        start a chapter (sets default tier)
//   #chapter-glance()           per-chapter level summary
//   #r("a.b", ..)[body]         a requirement (traced by tools/memex spec trace)
//   #refr("a.b")                clickable reference to a requirement
//   #dfn[..] #note[..] #drift[..] #example[..]   prose helpers
//   #level-map()  #req-index()  back matter
//
// Tracey reads `#r("id", level: "must", ..)[body]` straight from the source
// text and ignores every other named argument; this file gives those extra
// arguments (tier, title, refines, depends, see, status) their meaning.

// ---------------------------------------------------------------- tokens

#let ink = rgb("#1c1c21")
#let muted = rgb("#6a6a75")
#let hair = rgb("#d9d6cf")
#let paper = rgb("#fdfcf9")

#let serif = "Libertinus Serif"
#let sans = "Atkinson Hyperlegible Next"
#let mono = "Atkinson Hyperlegible Mono"

// Levels (tiers). L0 is the model, L1 behaviour, L2 formats and language.
#let tiers = (
  "0": (short: "L0", name: "Model", color: rgb("#4a3f9e"), tint: rgb("#f1effb")),
  "1": (short: "L1", name: "Behaviour", color: rgb("#0b716c"), tint: rgb("#e9f5f4")),
  "2": (short: "L2", name: "Reference", color: rgb("#9c540a"), tint: rgb("#fbf1e4")),
)
#let tier-of(t) = tiers.at(str(t))

// ---------------------------------------------------------------- state

#let cur-tier = state("memex-cur-tier", 0)
#let cur-chap = state("memex-cur-chapter", "")
#let reg = <memex-req>
// A term use is `<memex-term-use>`; inside a requirement's body a show rule
// restamps it `<memex-term-in-req>` with the requirement's id, so "used in"
// comes from where the text is written, not from a state read that only
// settles after the layout does.
#let term-use = <memex-term-use>
#let term-in-req = <memex-term-in-req>
// A reference to an id that isn't there. Checked once, at the end of the
// document (`spec`), instead of panicking on the spot: Typst swallows a
// panic in an intermediate layout pass and drops that `context`'s output,
// so the next pass sees a shorter registry, more lookups miss, and the
// document never converges.
#let ref-miss = <memex-ref-miss>

#let as-array(x) = if x == none { () } else if type(x) == array { x } else { (x,) }

#let all-reqs() = query(reg).map(e => e.value)

// ---------------------------------------------------------------- badges

#let badge(body, fill: ink, color: white, stroke: none) = box(
  fill: fill,
  stroke: stroke,
  radius: 2.2pt,
  inset: (x: 4.2pt, y: 0pt),
  outset: (y: 2.2pt),
  baseline: 0pt,
  text(font: sans, size: 6.6pt, weight: 700, tracking: 0.07em, fill: color, upper(body)),
)

#let tier-badge(t) = {
  let T = tier-of(t)
  badge(T.short, fill: T.color)
}

#let level-badge(l) = {
  let l = lower(l)
  if l == "must" { badge("must", fill: rgb("#7a1d2b")) }
  else if l == "should" { badge("should", fill: rgb("#b0701a")) }
  else if l == "may" { badge("may", fill: white, color: muted, stroke: 0.6pt + muted) }
  else { panic("unknown requirement level: " + l) }
}

#let status-badge(s) = badge(s, fill: white, color: muted, stroke: (paint: muted, thickness: 0.6pt, dash: "dashed"))

// ------------------------------------------------------------- references

// Look an id up in the registry (`none` while the first pass sees it empty).
#let lookup(id) = all-reqs().find(x => x.id == id)

// Marks a reference to an id that isn't in the registry; the build then
// fails at the end (`ref-miss`) instead of printing a dead link.
#let check-id(id, from: none) = if all-reqs().len() > 0 and lookup(id) == none {
  [#metadata("unknown requirement id `" + id + "`" + if from != none { " (referenced from `" + from + "`)" } else { "" })#ref-miss]
}

#let id-text(id, color) = text(font: mono, size: 0.8em, fill: color, id)

// A clickable reference to a requirement. `#refr("a.b")` prints the id in
// its level colour; `title: true` appends the short title.
#let refr(id, title: false) = context {
  let hit = lookup(id)
  if hit == none { return check-id(id) + text(font: mono, size: 0.8em, id) }
  let T = tier-of(hit.tier)
  link(label(id), {
    id-text(id, T.color)
    super(text(font: sans, size: 0.55em, weight: 700, fill: T.color, T.short))
    if title and hit.title != none { [ ] + emph(hit.title) }
  })
}

#let refs(ids) = as-array(ids).map(i => refr(i)).join([, ])

// -------------------------------------------------------------- relations

#let rel-row(label, ids) = if ids.len() > 0 {
  (
    text(font: sans, size: 6.8pt, weight: 700, tracking: 0.06em, fill: muted, upper(label)),
    text(size: 8.6pt, ids.map(i => refr(i)).join([,  ])),
  )
} else { () }

// ------------------------------------------------------------ requirement

#let keyword-re = regex("\b(MUST NOT|MUST|SHALL NOT|SHALL|SHOULD NOT|SHOULD|REQUIRED|RECOMMENDED|NOT RECOMMENDED|MAY|OPTIONAL)\b")

#let render-req(id, T, t, title, level, status, relations, body) = {
  block(
    width: 100%,
    breakable: false,
    above: 0.8em,
    below: 0.8em,
    fill: T.tint,
    stroke: (left: 2.4pt + T.color),
    inset: (left: 11pt, right: 11pt, top: 8pt, bottom: 8pt),
    radius: (right: 3pt),
    {
      // header line: tier, id, status, level
      grid(
        columns: (auto, auto, 1fr, auto),
        column-gutter: 7pt,
        align: horizon,
        tier-badge(t),
        text(font: mono, size: 8.6pt, weight: 700, fill: T.color, id),
        if title != none { text(font: sans, size: 8.8pt, weight: 600, fill: ink, title) } else { [] },
        {
          if status != none { status-badge(status); h(4pt) }
          if level != none { level-badge(level) }
        },
      )
      v(4pt)
      {
        show keyword-re: it => text(weight: 700, fill: rgb("#7a1d2b"), it)
        show term-use: it => [#metadata((term: it.value, req: id))#term-in-req]
        body
      }
      if relations.len() > 0 {
        v(5pt)
        line(length: 100%, stroke: 0.4pt + T.color.lighten(55%))
        v(3pt)
        grid(columns: (auto, 1fr), column-gutter: 9pt, row-gutter: 3.5pt, align: horizon, ..relations)
      }
    },
  )
}

// A requirement. `id` is the stable requirement id; `level` is the RFC 2119 level
// tracked by `tools/memex spec trace` ("must" / "should" / "may", omit for pure definitions).
#let r(
  id,
  title: none,
  level: none,
  tier: none,
  status: none,
  refines: (),
  parts: (),
  depends: (),
  see: (),
  since: none,
  until: none,
  body,
) = [#context {
  let t = if tier != none { tier } else { cur-tier.get() }
  let ch = cur-chap.get()
  let T = tier-of(t)
  let refines = as-array(refines)
  let parts = as-array(parts)
  let depends = as-array(depends)
  let see = as-array(see)

  // Cross-level discipline, checked once the registry is complete.
  for p in refines {
    let hit = lookup(p)
    if hit != none and hit.tier >= t {
      panic("`" + id + "` (L" + str(t) + ") refines `" + p + "` (L" + str(hit.tier) + "): refinement must point to a lower level number")
    }
  }
  // `parts` is decomposition on one level: this rule is one part of the
  // rule it names, so a bundled claim can be split without inventing a
  // lower-level parent. `refines` stays the only edge that crosses levels.
  for p in parts {
    let hit = lookup(p)
    if hit != none and hit.tier != t {
      panic("`" + id + "` (L" + str(t) + ") is a part of `" + p + "` (L" + str(hit.tier) + "): parts stay on one level, use `refines` across levels")
    }
  }

  let all = all-reqs()
  let refined-by = all.filter(x => id in x.refines).map(x => x.id)
  let parts-of = all.filter(x => id in x.parts).map(x => x.id)
  let needed-by = all.filter(x => id in x.depends).map(x => x.id)
  let relations = (
    ..rel-row("refines ↑", refines),
    ..rel-row("refined by ↓", refined-by),
    ..rel-row("part of ↑", parts),
    ..rel-row("parts ↓", parts-of),
    ..rel-row("depends on", depends),
    ..rel-row("needed by", needed-by),
    ..rel-row("see also", see),
  )

  // the label sits on the `context` element below, whose identity holds
  // across passes; on this changing output a link's target would move
  render-req(id, T, t, title, level, status, relations, body)
  for p in refines + parts + depends + see { check-id(p, from: id) }
  [#metadata((
    id: id, title: title, tier: t, level: level, status: status, chapter: ch,
    refines: refines, parts: parts, depends: depends, see: see,
  ))#reg]
}#label(id)]

#let req = r

// ------------------------------------------------------------ prose helpers

#let dfn(body) = text(style: "italic", weight: 600, body)

// ------------------------------------------------------------- vocabulary

#let term-reg = <memex-term>
#let all-terms() = query(term-reg).map(e => e.value)
#let term-color = tier-of(0).color

#let term-lookup(id) = all-terms().find(x => x.id == id)

// Inline link to a vocabulary entry: `#term("page")`, or
// `#term("page", [pages])` to choose the printed words. Each use is recorded so the
// entry can list where it is used.
#let term(id, ..shown) = context {
  let t = term-lookup(id)
  if t == none and all-terms().len() > 0 {
    [#metadata("unknown vocabulary term `" + id + "`: add it to chapters/00-vocabulary.memex")#ref-miss]
  }
  let words = if shown.pos().len() > 0 { shown.pos().first() } else if t == none { id } else { lower(t.name.split(" (").first()) }
  [#metadata(id)#term-use]
  link(label("term." + id), underline(
    stroke: (paint: term-color.lighten(35%), thickness: 0.7pt, dash: "dotted"),
    offset: 1.8pt,
    words,
  ))
}

// A vocabulary entry. `see` are requirements that define the behaviour; `src` names
// the code that confirms a fact in the definition.
#let gl(id, name, qual: none, see: (), src: none, body) = [#context {
  let see = as-array(see)
  for p in see { check-id(p, from: "term." + id) }
  let uses = query(term-in-req).map(e => e.value).filter(u => u.term == id).map(u => u.req).dedup().sorted()
  let rows = (
    ..rel-row("defined by", see),
    ..rel-row("used in", uses),
    ..if src != none { (
      text(font: sans, size: 6.8pt, weight: 700, tracking: 0.06em, fill: muted, upper("checked in")),
      text(font: mono, size: 7.4pt, fill: muted, src),
    ) } else { () },
  )
  [#block(
    width: 100%,
    breakable: false,
    above: 0.85em,
    below: 0.85em,
    inset: (left: 11pt, y: 1pt),
    stroke: (left: 1.6pt + term-color.lighten(50%)),
    {
      grid(
        columns: (1fr, auto),
        align: (left + horizon, right + horizon),
        {
          text(font: serif, size: 12.4pt, weight: 600, name)
          if qual != none { text(font: sans, size: 7pt, fill: muted, tracking: 0.04em)[ #h(5pt) #upper(qual)] }
        },
        text(font: mono, size: 7.2pt, fill: muted, "term." + id),
      )
      v(1pt)
      body
      if rows.len() > 0 {
        v(3pt)
        grid(columns: (auto, 1fr), column-gutter: 9pt, row-gutter: 3pt, align: top, ..rows)
      }
    },
  )]
  [#metadata((id: id, name: name, qual: qual))#term-reg]
}#label("term." + id)]

#let ambiguity-table(rows) = {
  table(
    columns: (auto, 1fr, 1fr, auto),
    stroke: (x, y) => if y > 0 { (top: 0.3pt + hair) } else { none },
    inset: (x: 6pt, y: 6pt),
    align: (left + top, left + top, left + top, left + top),
    table.header(..([Word], [Meanings today], [Use], [Entries]).map(h => text(font: sans, size: 7pt, weight: 700, tracking: 0.06em, fill: muted, upper(h)))),
    ..for (w, m, u, ids) in rows {
      (
        text(font: serif, size: 11pt, weight: 600, w),
        text(size: 9.2pt, m),
        text(size: 9.2pt, u),
        text(size: 8.5pt, ids.map(i => term(i, i)).join(linebreak())),
      )
    },
  )
}


#let callout(label, color, body) = block(
  width: 100%,
  breakable: true,
  above: 1em,
  below: 1em,
  inset: (left: 11pt, y: 2pt),
  stroke: (left: 1.2pt + color),
  {
    text(font: sans, size: 6.8pt, weight: 700, tracking: 0.08em, fill: color, upper(label))
    linebreak()
    set text(size: 9.4pt)
    body
  },
)

#let note(body) = callout("Note", muted, body)
#let example(body) = callout("Example", tier-of(1).color, body)
#let drift(body) = callout("Docs and code disagree", rgb("#7a1d2b"), body)
#let resolved(body) = callout("Resolved", rgb("#2f6b3a"), body)

// -------------------------------------------------------------- chapters

#let chapter(id, tier) = {
  cur-chap.update(id)
  cur-tier.update(tier)
  pagebreak(weak: true)
}

// Level summary for the current chapter: counts, keyword mix, cross-level
// links. Drawn from the registry, so it can never drift from the text.
#let chapter-glance() = context {
  let ch = cur-chap.get()
  let mine = all-reqs().filter(x => x.chapter == ch)
  let n = mine.len()
  if n == 0 { return }
  let count(f) = mine.filter(f).len()
  let up = count(x => x.refines.len() > 0)
  let down = count(x => all-reqs().any(y => x.id in y.refines))
  let cell(num, lab, color: ink) = block(inset: (right: 16pt), {
    text(font: serif, size: 20pt, weight: 600, fill: color, number-type: "lining", str(num))
    linebreak()
    text(font: sans, size: 6.8pt, weight: 700, tracking: 0.07em, fill: muted, upper(lab))
  })
  v(4pt)
  block(
    width: 100%,
    inset: (y: 8pt),
    stroke: (top: 0.5pt + hair, bottom: 0.5pt + hair),
    {
      grid(
        columns: (auto,) * 8,
        cell(n, "requirements"),
        ..for k in (0, 1, 2) {
          let c = count(x => x.tier == k)
          if c > 0 { (cell(c, tier-of(k).short + " " + tier-of(k).name, color: tier-of(k).color),) } else { () }
        },
        cell(count(x => x.level == "must"), "must"),
        cell(count(x => x.level == "should"), "should"),
        ..(if mine.any(x => x.tier > 0) { (cell(up, "trace up"),) } else { () }),
        cell(down, "refined below"),
      )
    },
  )
  v(2pt)
}

// -------------------------------------------------------------- back matter

// A fixed-width box, so a page number gaining a digit between passes
// doesn't rewrap the index and push the pages after it along.
#let page-of(id) = box(width: 1.8em, align(right, context {
  let hits = query(label(id))
  if hits.len() == 0 { return [?] }
  link(label(id), numbering("1", ..counter(page).at(hits.first().location())))
}))

#let glossary-index() = context {
  let all = all-terms().sorted(key: x => lower(x.name) + "~" + x.id)
  let cols = ()
  columns(2, gutter: 18pt, {
    set text(size: 8.8pt)
    for t in all {
      block(above: 0pt, below: 3.2pt, width: 100%, {
        link(label("term." + t.id), t.name)
        if t.qual != none { text(font: sans, size: 6.8pt, fill: muted)[ #upper(t.qual)] }
        h(1fr)
        text(font: sans, size: 8pt)[#page-of("term." + t.id)]
      })
    }
  })
}

#let req-index() = context {
  let all = all-reqs().sorted(key: x => x.id)
  table(
    columns: (auto, 1fr, auto, auto, auto),
    stroke: (x, y) => if y > 0 { (top: 0.3pt + hair) } else { none },
    inset: (x: 5pt, y: 4.5pt),
    align: (left, left, center, center, right),
    table.header(
      ..([Id], [Title], [Level], [Keyword], [Page]).map(h => text(font: sans, size: 7pt, weight: 700, tracking: 0.06em, fill: muted, upper(h)))
    ),
    ..for x in all {
      (
        refr(x.id),
        text(size: 9pt, if x.title != none { x.title } else { text(fill: muted)[–] }),
        tier-badge(x.tier),
        if x.level != none { level-badge(x.level) } else { [] },
        text(font: sans, size: 8.5pt, page-of(x.id)),
      )
    },
  )
}

// Every L0 requirement with the lower-level requirements that refine it,
// transitively: the cross-level trace in one view.
#let level-map() = context {
  let all = all-reqs()
  let kids(id) = all.filter(x => id in x.refines).sorted(key: x => x.id)
  let tree(id, depth) = {
    for k in kids(id) {
      block(
        above: 0pt,
        below: 3pt,
        inset: (left: 14pt * depth),
        {
          text(font: sans, size: 7pt, fill: muted)[└ ]
          refr(k.id)
          if k.title != none { text(size: 8.8pt)[ #h(2pt) #k.title] }
        },
      )
      tree(k.id, depth + 1)
    }
  }
  for root in all.filter(x => x.tier == 0).sorted(key: x => x.id) {
    block(breakable: false, above: 9pt, below: 3pt, {
      refr(root.id)
      if root.title != none { text(size: 9.4pt, weight: 600)[ #h(2pt) #root.title] }
      v(2pt)
      tree(root.id, 1)
    })
  }
  let orphans = all.filter(x => x.tier > 0 and x.refines.len() == 0)
  if orphans.len() > 0 {
    v(8pt)
    text(font: sans, size: 7pt, weight: 700, tracking: 0.07em, fill: muted)[NOT YET TRACED TO A HIGHER LEVEL]
    v(3pt)
    orphans.sorted(key: x => x.id).map(x => refr(x.id)).join([,  ])
  }
}

// ---------------------------------------------------------------- front matter

#let cover(title: [], subtitle: [], version: "", date: "") = {
  set page(header: none, footer: none, margin: (x: 1.5in, y: 1.4in), fill: paper)
  set par(justify: false, leading: 0.5em)
  v(1fr)
  text(font: sans, size: 8pt, weight: 700, tracking: 0.22em, fill: muted)[SPECIFICATION]
  v(12pt)
  text(font: serif, size: 50pt, weight: 600, tracking: -0.01em, title)
  v(10pt)
  text(font: serif, size: 15pt, style: "italic", fill: muted, subtitle)
  v(34pt)
  // The three levels, drawn as the spec's own legend.
  for k in (0, 1, 2) {
    let T = tier-of(k)
    block(above: 0pt, below: 7pt, width: 100%, {
      grid(
        columns: (36pt, auto, 1fr),
        column-gutter: 10pt,
        align: horizon,
        box(fill: T.color, radius: 2pt, width: 36pt, height: 20pt, align(center + horizon, text(font: sans, size: 8pt, weight: 700, fill: white, tracking: 0.06em, T.short))),
        text(font: sans, size: 10.5pt, weight: 600, fill: T.color, T.name),
        text(size: 9.8pt, fill: muted, (
          [what the words mean: pages, cells, hosts],
          [what each part does, and must do],
          [formats, wire details, the Lina language],
        ).at(k)),
      )
    })
    if k < 2 { block(above: 0pt, below: 7pt, inset: (left: 14pt), text(font: sans, size: 9pt, fill: muted)[↓ refined by]) }
  }
  v(1fr)
  grid(
    columns: (1fr, auto),
    align: (left + bottom, right + bottom),
    text(font: sans, size: 8.5pt, fill: muted)[Draft #version · #date#linebreak()Requirements traced in Lina],
    context text(font: serif, size: 28pt, weight: 600, fill: ink, number-type: "lining", str(all-reqs().len())) + text(font: sans, size: 8pt, fill: muted)[ requirements],
  )
  pagebreak()
}

#let how-to-read() = {
  heading(level: 1, numbering: none, outlined: false)[How to read this specification]
  [
    This document describes how Memex and Lina actually work. Every normative
    statement is a #dfn[requirement]: one atomic, testable sentence with a stable
    id such as #text(font: mono, size: 0.85em)[include.order]. Ids never change
    meaning; when the text of a requirement changes in a way that matters, the id
    gets a new version and code that cites the old one is flagged as stale.

    The requirements live on three #dfn[levels]. Reading down the levels goes
    from why to how:
  ]
  for k in (0, 1, 2) {
    let T = tier-of(k)
    block(above: 9pt, below: 9pt, inset: (left: 12pt, y: 1pt), stroke: (left: 2.4pt + T.color), {
      text(font: sans, weight: 700, size: 9pt, fill: T.color)[#T.short #T.name]
      v(1pt)
      (
        [Defines the vocabulary and the invariants everything else relies on. One word names one idea. L0 requirements are the roots of the trace.],
        [Says what each part does, in terms of L0 words. Behaviour is checked against code and tests.],
        [Pins down exact formats, wire details and the Lina language: things two implementations must agree on byte for byte.],
      ).at(k)
    })
  }
  [
    A requirement may #dfn[refine] a requirement on a lower level number (an L1
    requirement refines an L0 one), #dfn[depend on] another that must hold first,
    or point to related ones with #dfn[see also]. Each link is printed on both
    ends, and the #emph[Level map] at the back shows the whole trace. Every id
    printed in colour is a link.

    The key words MUST, MUST NOT, SHOULD, SHOULD NOT and MAY are used as in
    RFC 2119 and are set in bold. A requirement marked #status-badge("draft") has
    been checked against the project's documents but not yet against code or a test.
    Where the documents and the code disagree, this specification follows the code
    and says so in a red-ruled note.
  ]
  v(6pt)
  render-req(
    "example.id", tier-of(1), 1, "A sample requirement", "must", none,
    rel-row("refines ↑", ("model.page",)),
    [This is what a requirement looks like. The id and level badge are at the top; the body states one thing a conforming implementation MUST do.],
  )
}

// ---------------------------------------------------------------- template

#let spec(title: "", doc) = {
  set document(title: title, author: "Memex project")
  set page(
    paper: "us-letter",
    margin: (x: 1.3in, top: 0.95in, bottom: 1.0in),
    fill: paper,
    header: context {
      let n = counter(page).get().first()
      let all-h = query(heading.where(level: 1))
      // none on the cover or on a chapter's opening page
      if n <= 1 or all-h.any(h => counter(page).at(h.location()).first() == n) { return }
      let hs = all-h.filter(h => h.outlined and counter(page).at(h.location()).first() <= n)
      if hs.len() == 0 { return }
      set text(font: sans, size: 6.6pt, fill: muted, tracking: 0.08em)
      upper(hs.last().body)
    },
    footer: context {
      let n = counter(page).get().first()
      if n <= 1 { return }
      set text(font: sans, size: 7.5pt, fill: muted)
      align(center, str(n))
    },
  )
  set text(font: serif, size: 10.4pt, fill: ink, lang: "en", hyphenate: false, number-type: "old-style")
  set par(justify: true, leading: 0.68em, spacing: 0.95em, first-line-indent: 0pt)
  set heading(numbering: "1.1")
  set list(indent: 0.4em, body-indent: 0.6em, spacing: 0.7em)
  set enum(indent: 0.4em, body-indent: 0.6em)
  set table(stroke: none)

  show heading.where(level: 1): it => context {
    let t = cur-tier.get()
    let T = tier-of(t)
    v(0.35in)
    if it.numbering != none {
      text(font: sans, size: 8pt, weight: 700, tracking: 0.2em, fill: T.color)[
        CHAPTER #counter(heading).display("1") #h(6pt) #tier-badge(t) #h(3pt) #text(fill: T.color, upper(T.name))
      ]
      v(6pt)
    }
    text(font: serif, size: 30pt, weight: 600, tracking: -0.005em, it.body)
    v(10pt)
  }
  show heading.where(level: 2): it => {
    v(1.1em, weak: true)
    block(sticky: true, below: 0.6em, {
      text(font: sans, size: 6.5pt, weight: 700, tracking: 0.1em, fill: muted, counter(heading).display(it.numbering))
      h(7pt)
      text(font: serif, size: 15pt, weight: 600, it.body)
    })
  }
  show heading.where(level: 3): it => {
    v(0.8em, weak: true)
    block(sticky: true, below: 0.5em, text(font: sans, size: 9.6pt, weight: 700, tracking: 0.02em, it.body))
  }

  show raw: set text(font: mono, size: 0.82em)
  show raw.where(block: false): it => box(fill: rgb("#efece5"), radius: 2pt, outset: (x: 1.6pt, y: 2.4pt), it)
  show raw.where(block: true): it => block(
    width: 100%,
    fill: rgb("#f3f0ea"),
    radius: 3pt,
    inset: (x: 10pt, y: 8pt),
    above: 0.9em,
    below: 0.9em,
    breakable: false,
    it,
  )
  show link: set text(fill: rgb("#2a4d8f"))
  show strong: set text(weight: 650)

  show outline.entry.where(level: 1): it => {
    v(7pt, weak: true)
    set text(font: sans, size: 9.6pt, weight: 600)
    it
  }
  show outline.entry.where(level: 2): it => {
    set text(size: 9.4pt)
    it
  }

  doc

  context {
    let misses = query(ref-miss).map(e => e.value).dedup()
    if misses.len() > 0 { panic(misses.join("; ")) }
  }
}
