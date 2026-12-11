#set page(width: 198pt, height: 306pt, margin: (x: 5mm, y: 5mm))
#set text(font: "Libertinus Serif", size: 7.0pt, lang: "en")
#set par(justify: false, leading: 0.34em, first-line-indent: 0em)
#let panelhead(title) = align(center)[#text(size: 0.72em, fill: luma(80), tracking: 0.08em)[#smallcaps[#title]]]
#let sec(title) = block(above: 0.8em, below: 0.35em)[#text(weight: "bold", size: 1.08em)[#title]]
#let note(body) = block(fill: rgb("#eef3ed"), inset: 4pt, radius: 3pt)[#text(fill: rgb("#203026"), size: 0.9em)[#body]]
#let warn(body) = block(fill: rgb("#f7eddc"), inset: 4pt, radius: 3pt)[#text(fill: rgb("#45351c"), size: 0.9em)[#body]]
#let small(body) = text(size: 0.84em)[#body]
#let yes(body) = text(fill: rgb("#146c43"), weight: "bold")[#body]
#let no(body) = text(fill: rgb("#9a3412"), weight: "bold")[#body]
= Nina in pictures
#text(size: 1.02em)[what happens to your pages · a mental model]

#image("guide-model.svg", width: 100%)

#table(columns: (0.75fr,1.85fr), inset: 1.7pt, stroke: 0.3pt + luma(170),
[page],[lives first on your devices],
[roster],[who/what may open the page],
[seal],[page locked for transport],
[relay],[moves sealed copies · cannot read],
[keeper],[stores sealed copies · cannot read],
)
#pagebreak()

#panelhead[Sync]
#sec[What sync means]
#image("guide-model.svg", width: 100%)

#table(columns: (1fr,1.6fr), inset: 1.7pt, stroke: 0.3pt + luma(170),
[sync],[sealed copies move between your devices],
[relay/keeper see],[timing · size · presence · shape],
[relay/keeper do not see],[page text],
[test],[they are pipes/mailboxes, not readers],
)
#pagebreak()

#panelhead[Invite]
#sec[Sharing with a person]
#image("guide-share.svg", width: 100%)

#table(columns: (0.8fr,1.8fr), inset: 1.7pt, stroke: 0.3pt + luma(170),
[invite],[a copy of the key/capability],
[roster],[the page's list of allowed people],
[read],[they can open the page],
[write],[they can change the page],
[admin],[they can change access],
)
#pagebreak()

#panelhead[Bearer links]
#sec[A link is a key]
#image("guide-share.svg", width: 100%)

#table(columns: (0.85fr,1.75fr), inset: 1.7pt, stroke: 0.3pt + luma(170),
[read link],[whoever holds it can read],
[write link],[whoever holds it can write],
[capability],[the power travels with the link],
[paste/log],[same as handing out the key],
[not listing],[hidden address ≠ safe address],
)
#warn[Treat a write link like a key to the page.]
#pagebreak()

#panelhead[Publish]
#sec[The one opening act]
#image("guide-publish.svg", width: 100%)

#warn[#strong[PUBLISH = OPEN THE SEAL]#linebreak()`anyone with the link can view` or `can edit` means link holders can read the page.]

#table(columns: (1.05fr,1.55fr), inset: 1.7pt, stroke: 0.3pt + luma(170),
[`only people added`],[still sealed],
[`anyone … can view`],[open for reading],
[`anyone … can edit`],[open for writing],
[`list in My pages`],[also publish the name],
)
#pagebreak()

#panelhead[Revoke]
#sec[Changing the locks]
#image("guide-revoke.svg", width: 100%)

#table(columns: (0.9fr,1.7fr), inset: 1.7pt, stroke: 0.3pt + luma(170),
[remove link],[that key stops working],
[remove person],[later keys change],
[cannot recall],[copies already made],
[lost device],[remove it with the keycard],
)
#pagebreak()

#panelhead[Pin]
#sec[A pin freezes time]
#table(columns: (0.9fr,1.7fr), inset: 1.7pt, stroke: 0.3pt + luma(170),
[pin],[pointer to one exact version],
[pinned view],[frozen read-only copy of history],
[live page],[keeps changing],
[access],[same access rules as the page],
[use],[show exactly what you saw · cite · print],
[not],[a lock · a hiding mechanism],
)

#sec[What the machines know]
#table(columns: (0.9fr,1.7fr), inset: 1.7pt, stroke: 0.3pt + luma(170),
[content],[sealed],
[metadata visible],[who · when · size · timing · connections],
)
#small[The cryptography is post-quantum secure. Operational mistakes are still the common risk.]
#pagebreak()

#panelhead[Predict the button]
#sec[Predict the button]
#table(columns: (0.92fr,1.68fr), inset: 1.7pt, stroke: 0.3pt + luma(170),
[capture],[writes to your page · still sealed],
[sync],[sealed copies move],
[share by handle],[give that person a key],
[copy read link],[make a bearer read key],
[copy write link],[make a bearer write key],
[publish],[open the seal],
[remove access],[change later keys],
[pin],[freeze one version],
)

#note[If a machine only carries sealed copies, it cannot leak the words by reading them. If a key or open copy escapes, encryption cannot recall it.]

#small[Model-first condensation of `reference/user-guide` · print v4 · 2026-12-03]
