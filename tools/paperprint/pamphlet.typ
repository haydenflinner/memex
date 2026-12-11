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
#set page(
  width: 396pt,
  height: 612pt,
  binding: left,
  // The fore-edge is the generous margin. The vine lives there; the spine
  // side stays narrow and quiet.
  margin: (inside: 10mm, outside: 30mm, top: 13mm, bottom: 15mm),
  header: context {
    let n = counter(page).get().first()
    if n >= 3 and n <= 15 and n != 14 {
      let title = if n <= 11 { "A MODEST PROPOSAL" } else if n == 12 { "NOTES" } else if n == 13 { "COLOPHON" } else { "TLDR" }
      let even = n - 2 * calc.floor(n / 2) == 0
      let head = text(size: 7.4pt, fill: luma(88), tracking: 0.08em)[#title]
      if even { align(left)[#head] } else { align(right)[#head] }
    }
  },
  footer: context {
    let n = counter(page).get().first()
    if n >= 3 and n <= 15 and n != 14 {
      let refs = ("", "", "☞ § 1, 2, 3", "☞ § 4, 5", "☞ § 6, 7", "☞ § 8", "☞ § 9, 10, 11", "☞ § 12", "☞ § 13, 14", "☞ § 15", "☞ § 16", "※ p.4, p.5, p.6, p.7, p.8, p.10", "", "", "", "",)
      let cite = refs.at(n - 1)
      let even = n - 2 * calc.floor(n / 2) == 0
      let folio = box(width: 6mm, height: 4mm)[
        #align(right + horizon)[#str(n)]
      ]
      if cite == "" {
        if even {
          align(left)[#text(size: 9pt, fill: luma(70))[#folio]]
        } else {
          align(right)[#text(size: 9pt, fill: luma(70))[#folio]]
        }
      } else {
        if even {
          align(left)[#text(size: 9pt, fill: luma(70))[#folio #h(1fr) #cite]]
        } else {
          align(right)[#text(size: 9pt, fill: luma(70))[#cite #h(1fr) #folio]]
        }
      }
    }
  },
  background: context {
    let n = counter(page).get().first()
    if n >= 3 and n <= 15 and n != 14 {
      let vinefile = "flora-" + str(n) + ".png"
      let even = n - 2 * calc.floor(n / 2) == 0
      let vx = if even { 0mm } else { 79.7mm }
      place(top + left, dx: vx, dy: 0mm)[#image(vinefile, width: 60mm)]
    }
  },
)
#set text(font: "Libertinus Serif", size: 11.200000000000003pt, lang: "en")
#set par(justify: true, leading: 0.55em, first-line-indent: 1.15em)

// Outer front cover: the three-pence facsimile. SCAN2DX is computed
// from the ink-mass centroid, so the printed visual weight is centered
// rather than the noisy scan rectangle.
#align(center + horizon)[#move(dx: 14.787946116806708mm)[#image("scan2-print.jpg", width: 100%)]]
#pagebreak()

// Inside cover: the 1729 long-title scan, clipped to its printed measure.
// SCAN1DX uses the same ink-mass visual centering measurement.
#align(center + horizon)[
  #move(dx: -10.703673781660664mm)[#image("scan1-print.jpg", width: 90mm)]
  #v(2.5mm)
  #move(dx: -10mm)[
    #align(center)[#text(size: 9pt)[Reprinted in 2026 by https://vannevar.tech/ in Marietta, Ohio]]
    #v(3mm)
    #align(center)[#image("vannevar-qr.svg", width: 18mm)]
  ]
]
#pagebreak()

#align(center)[#line(length: 34mm, stroke: 0.55pt)]
#v(1mm)

#opening("IT IS A MELANCHOLY OBJECT to those who walk through this great town or travel in the country, when they see the streets, the roads, and cabin doors, crowded with beggars of the female sex, followed by three, four, or six children, all in rags and importuning every passenger for an alms. These mothers, instead of being able to work for their honest livelihood, are forced to employ all their time in strolling to beg sustenance for their helpless infants, who, as they grow up, either turn thieves for want of work, or leave their dear native country to fight for the Pretender in Spain, or sell themselves to the Barbadoes.", lines: 3, kind: "drop", flora: image("opening-flora.svg", width: 11mm, height: 15mm))


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 0.8mm, right: 0.0mm))[I think it is agreed by all parties that this prodigious number of children in the arms, or on the backs, or at the heels of their mothers, and frequently of their fathers, is in the present deplorable state of the kingdom a very great additional grievance; and therefore whoever could find out a fair, cheap, and easy method of making these children sound, useful members of the commonwealth would deserve so well of the public as to have his statue set up for a preserver of the nation.]
  } else {
    block(inset: (left: 0.0mm, right: 0.8mm))[I think it is agreed by all parties that this prodigious number of children in the arms, or on the backs, or at the heels of their mothers, and frequently of their fathers, is in the present deplorable state of the kingdom a very great additional grievance; and therefore whoever could find out a fair, cheap, and easy method of making these children sound, useful members of the commonwealth would deserve so well of the public as to have his statue set up for a preserver of the nation.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 1.5mm, right: 0.0mm))[But my intention is very far from being confined to provide only for the children of professed beggars; it is of a much greater extent, and shall take in the whole number of infants at a certain age who are born of parents in effect as little able to support them as those who demand our charity in the streets.]
  } else {
    block(inset: (left: 0.0mm, right: 1.5mm))[But my intention is very far from being confined to provide only for the children of professed beggars; it is of a much greater extent, and shall take in the whole number of infants at a certain age who are born of parents in effect as little able to support them as those who demand our charity in the streets.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 1.9mm, right: 0.25mm))[As to my own part, having turned my thoughts for many years upon this important subject, and maturely weighed the several schemes of other projectors, I have always found them grossly mistaken in their computation. It is true, a child just dropped from its dam may be supported by her milk for a solar year, with little other nourishment; at most not above the value of two shillings, which the mother may certainly get, or the value in scraps, by her lawful occupation of begging; and it is exactly at one year old that I propose to provide for them in such a manner as instead of being a charge upon their parents or the parish, or wanting food and raiment for the rest of their lives, they shall on the contrary contribute to the feeding, and partly to the clothing, of many thousands.]
  } else {
    block(inset: (left: 0.25mm, right: 1.9mm))[As to my own part, having turned my thoughts for many years upon this important subject, and maturely weighed the several schemes of other projectors, I have always found them grossly mistaken in their computation. It is true, a child just dropped from its dam may be supported by her milk for a solar year, with little other nourishment; at most not above the value of two shillings, which the mother may certainly get, or the value in scraps, by her lawful occupation of begging; and it is exactly at one year old that I propose to provide for them in such a manner as instead of being a charge upon their parents or the parish, or wanting food and raiment for the rest of their lives, they shall on the contrary contribute to the feeding, and partly to the clothing, of many thousands.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 1.4mm, right: 0.0mm))[There is likewise another great advantage in my scheme, that it will prevent those voluntary abortions, and that horrid practice of women murdering their bastard children, alas, too frequent among us, sacrificing the poor innocent babes, I doubt, more to avoid the expense than the shame, which would move tears and pity in the most savage and inhuman breast.]
  } else {
    block(inset: (left: 0.0mm, right: 1.4mm))[There is likewise another great advantage in my scheme, that it will prevent those voluntary abortions, and that horrid practice of women murdering their bastard children, alas, too frequent among us, sacrificing the poor innocent babes, I doubt, more to avoid the expense than the shame, which would move tears and pity in the most savage and inhuman breast.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 0.7mm, right: 0.0mm))[The number of souls in this kingdom#super[※1] being usually reckoned one million and a half, of these I calculate there may be about two hundred thousand couple whose wives are breeders; from which number I subtract thirty thousand couples who are able to maintain their own children, although I apprehend there cannot be so many under the present distress of the kingdom; but this being granted, three will remain an hundred seventy thousand breeders. I again subtract fifty thousand for those women who miscarry, or whose children die by accident or disease within the year. There only remain an hundred and twenty thousand children of poor parents annually born. The question therefore is, how this number shall be reared and provided for, which, as I have already said, under the present situation of affairs, is utterly impossible by all the methods hitherto proposed. For we can neither employ them in handicraft or agriculture; we neither build houses (I mean in the country) nor cultivate land. They can very seldom pick up a livelihood by stealing till they arrive at six years old, except where they are of towardly parts; although I confess they learn the rudiments much earlier, during which time they can however be looked upon only as probationers, as I have been informed by a principal gentleman in the county of Cavan, who protested to me that he never knew above one or two instances under the age of six, even in a part of the kingdom so renowned for the quickest proficiency in that art.]
  } else {
    block(inset: (left: 0.0mm, right: 0.7mm))[The number of souls in this kingdom#super[※1] being usually reckoned one million and a half, of these I calculate there may be about two hundred thousand couple whose wives are breeders; from which number I subtract thirty thousand couples who are able to maintain their own children, although I apprehend there cannot be so many under the present distress of the kingdom; but this being granted, three will remain an hundred seventy thousand breeders. I again subtract fifty thousand for those women who miscarry, or whose children die by accident or disease within the year. There only remain an hundred and twenty thousand children of poor parents annually born. The question therefore is, how this number shall be reared and provided for, which, as I have already said, under the present situation of affairs, is utterly impossible by all the methods hitherto proposed. For we can neither employ them in handicraft or agriculture; we neither build houses (I mean in the country) nor cultivate land. They can very seldom pick up a livelihood by stealing till they arrive at six years old, except where they are of towardly parts; although I confess they learn the rudiments much earlier, during which time they can however be looked upon only as probationers, as I have been informed by a principal gentleman in the county of Cavan, who protested to me that he never knew above one or two instances under the age of six, even in a part of the kingdom so renowned for the quickest proficiency in that art.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 0.3mm, right: 0.25mm))[I am assured by our merchants that a boy or a girl before twelve years old is no salable commodity; and even when they come to this age they will not yield above three pounds, or three pounds and half a crown at most on the Exchange; which cannot turn to account either to the parents or the kingdom, the charge of nutriment and rags having been at least four times that value.]
  } else {
    block(inset: (left: 0.25mm, right: 0.3mm))[I am assured by our merchants that a boy or a girl before twelve years old is no salable commodity; and even when they come to this age they will not yield above three pounds, or three pounds and half a crown at most on the Exchange; which cannot turn to account either to the parents or the kingdom, the charge of nutriment and rags having been at least four times that value.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 0.2mm, right: 0.0mm))[I shall now therefore humbly propose my own thoughts, which I hope will not be liable to the least objection.]
  } else {
    block(inset: (left: 0.0mm, right: 0.2mm))[I shall now therefore humbly propose my own thoughts, which I hope will not be liable to the least objection.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 0.8mm, right: 0.0mm))[I have been assured by a very knowing American of my acquaintance in London, that a young healthy child well nursed is at a year old a most delicious, nourishing, and wholesome food, whether stewed, roasted, baked, or boiled; and I make no doubt that it will equally serve in a fricassee or a ragout#super[※2].]
  } else {
    block(inset: (left: 0.0mm, right: 0.8mm))[I have been assured by a very knowing American of my acquaintance in London, that a young healthy child well nursed is at a year old a most delicious, nourishing, and wholesome food, whether stewed, roasted, baked, or boiled; and I make no doubt that it will equally serve in a fricassee or a ragout#super[※2].]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 1.5mm, right: 0.25mm))[I do therefore humbly offer it to public consideration that of the hundred and twenty thousand children, already computed, twenty thousand may be reserved for breed, whereof only one fourth part to be males, which is more than we allow to sheep, black cattle, or swine; and my reason is that these children are seldom the fruits of marriage, a circumstance not much regarded by our savages, therefore one male will be sufficient to serve four females. That the remaining hundred thousand may at a year old be offered in sale to the persons of quality and fortune through the kingdom, always advising the mother to let them suck plentifully in the last month, so as to render them plump and fat for a good table. A child will make two dishes at an entertainment for friends; and when the family dines alone, the fore or hind quarter will make a reasonable dish, and seasoned with a little pepper or salt will be very good boiled on the fourth day, especially in winter.]
  } else {
    block(inset: (left: 0.25mm, right: 1.5mm))[I do therefore humbly offer it to public consideration that of the hundred and twenty thousand children, already computed, twenty thousand may be reserved for breed, whereof only one fourth part to be males, which is more than we allow to sheep, black cattle, or swine; and my reason is that these children are seldom the fruits of marriage, a circumstance not much regarded by our savages, therefore one male will be sufficient to serve four females. That the remaining hundred thousand may at a year old be offered in sale to the persons of quality and fortune through the kingdom, always advising the mother to let them suck plentifully in the last month, so as to render them plump and fat for a good table. A child will make two dishes at an entertainment for friends; and when the family dines alone, the fore or hind quarter will make a reasonable dish, and seasoned with a little pepper or salt will be very good boiled on the fourth day, especially in winter.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 1.9mm, right: 0.0mm))[I have reckoned upon a medium that a child just born will weigh twelve pounds, and a solar year if tolerably nursed increaseth to twenty-eight pounds.]
  } else {
    block(inset: (left: 0.0mm, right: 1.9mm))[I have reckoned upon a medium that a child just born will weigh twelve pounds, and a solar year if tolerably nursed increaseth to twenty-eight pounds.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 1.4mm, right: 0.0mm))[I grant this food will be somewhat dear, and therefore very proper for landlords, who, as they have already devoured most of the parents, seem to have the best title to the children.]
  } else {
    block(inset: (left: 0.0mm, right: 1.4mm))[I grant this food will be somewhat dear, and therefore very proper for landlords, who, as they have already devoured most of the parents, seem to have the best title to the children.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 0.7mm, right: 0.25mm))[Infant’s flesh will be in season throughout the year, but more plentiful in March, and a little before and after. For we are told by a grave author, an eminent French physician \[François Rabelais\], that fish being a prolific diet, there are more children born in Roman Catholic countries about nine months after Lent than at any other season; therefore, reckoning a year after Lent, the markets will be more glutted than usual, because the number of popish infants is at least three to one in this kingdom; and therefore it will have one other collateral advantage, by lessening the number of Papists among us.]
  } else {
    block(inset: (left: 0.25mm, right: 0.7mm))[Infant’s flesh will be in season throughout the year, but more plentiful in March, and a little before and after. For we are told by a grave author, an eminent French physician \[François Rabelais\], that fish being a prolific diet, there are more children born in Roman Catholic countries about nine months after Lent than at any other season; therefore, reckoning a year after Lent, the markets will be more glutted than usual, because the number of popish infants is at least three to one in this kingdom; and therefore it will have one other collateral advantage, by lessening the number of Papists among us.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 0.3mm, right: 0.0mm))[I have already computed the charge of nursing a beggar’s child (in which list I reckon all cottagers, laborers, and four fifths of the farmers) to be about two shillings per annum, rags included; and I believe no gentleman would repine to give ten shillings for the carcass of a good fat child, which, as I have said, will make four dishes of excellent nutritive meat, when he hath only some particular friend or his own family to dine with him. Thus the squire will learn to be a good landlord, and grow popular among the tenants; the mother will have eight shillings net profit, and be fit for work till she produces another child.]
  } else {
    block(inset: (left: 0.0mm, right: 0.3mm))[I have already computed the charge of nursing a beggar’s child (in which list I reckon all cottagers, laborers, and four fifths of the farmers) to be about two shillings per annum, rags included; and I believe no gentleman would repine to give ten shillings for the carcass of a good fat child, which, as I have said, will make four dishes of excellent nutritive meat, when he hath only some particular friend or his own family to dine with him. Thus the squire will learn to be a good landlord, and grow popular among the tenants; the mother will have eight shillings net profit, and be fit for work till she produces another child.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 0.2mm, right: 0.0mm))[Those who are more thrifty (as I must confess the times require) may flay the carcass; the skin of which artificially dressed#super[※3] will make admirable gloves for ladies, and summer boots for fine gentlemen.]
  } else {
    block(inset: (left: 0.0mm, right: 0.2mm))[Those who are more thrifty (as I must confess the times require) may flay the carcass; the skin of which artificially dressed#super[※3] will make admirable gloves for ladies, and summer boots for fine gentlemen.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 0.8mm, right: 0.25mm))[As to our city of Dublin, shambles#super[※4] may be appointed for this purpose in the most convenient parts of it, and butchers we may be assured will not be wanting; although I rather recommend buying the children alive, and dressing them hot from the knife as we do roasting pigs.]
  } else {
    block(inset: (left: 0.25mm, right: 0.8mm))[As to our city of Dublin, shambles#super[※4] may be appointed for this purpose in the most convenient parts of it, and butchers we may be assured will not be wanting; although I rather recommend buying the children alive, and dressing them hot from the knife as we do roasting pigs.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 1.5mm, right: 0.0mm))[A very worthy person, a true lover of his country, and whose virtues I highly esteem, was lately pleased in discoursing on this matter to offer a refinement upon my scheme. He said that many gentlemen of this kingdom, having of late destroyed their deer, he conceived that the want of venison might be well supplied by the bodies of young lads and maidens, not exceeding fourteen years of age nor under twelve, so great a number of both sexes in every county being now ready to starve for want of work and service; and these to be disposed of by their parents, if alive, or otherwise by their nearest relations. But with due deference to so excellent a friend and so deserving a patriot, I cannot be altogether in his sentiments; for as to the males, my American acquaintance assured me from frequent experience that their flesh was generally tough and lean, like that of our school-boys, by continual exercise, and their taste disagreeable; and to fatten them would not answer the charge. Then as to the females, it would, I think with humble submission, be a loss to the public, because they soon would become breeders themselves: and besides, it is not improbable that some scrupulous people might be apt to censure such a practice (although indeed very unjustly) as a little bordering upon cruelty; which, I confess, hath always been with me the strongest objection against any project, how well soever intended.]
  } else {
    block(inset: (left: 0.0mm, right: 1.5mm))[A very worthy person, a true lover of his country, and whose virtues I highly esteem, was lately pleased in discoursing on this matter to offer a refinement upon my scheme. He said that many gentlemen of this kingdom, having of late destroyed their deer, he conceived that the want of venison might be well supplied by the bodies of young lads and maidens, not exceeding fourteen years of age nor under twelve, so great a number of both sexes in every county being now ready to starve for want of work and service; and these to be disposed of by their parents, if alive, or otherwise by their nearest relations. But with due deference to so excellent a friend and so deserving a patriot, I cannot be altogether in his sentiments; for as to the males, my American acquaintance assured me from frequent experience that their flesh was generally tough and lean, like that of our school-boys, by continual exercise, and their taste disagreeable; and to fatten them would not answer the charge. Then as to the females, it would, I think with humble submission, be a loss to the public, because they soon would become breeders themselves: and besides, it is not improbable that some scrupulous people might be apt to censure such a practice (although indeed very unjustly) as a little bordering upon cruelty; which, I confess, hath always been with me the strongest objection against any project, how well soever intended.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 1.9mm, right: 0.0mm))[But in order to justify my friend, he confessed that this expedient was put into his head by the famous Psalmanazar#super[※5], a native of the island Formosa, who came from thence to London above twenty years ago, and in conversation told my friend that in his country when any young person happened to be put to death, the executioner sold the carcass to persons of quality as a prime dainty; and that in his time the body of a plump girl of fifteen, who was crucified for an attempt to poison the emperor, was sold to his Imperial Majesty’s prime minister of state, and other great mandarins of the court, in joints from the gibbet, at four hundred crowns. Neither indeed can I deny that if the same use were made of several plump young girls in this town, who without a chair, and appear at the playhouse and assemblies in foreign fineries which they never will pay for, the kingdom would not be worse.]
  } else {
    block(inset: (left: 0.0mm, right: 1.9mm))[But in order to justify my friend, he confessed that this expedient was put into his head by the famous Psalmanazar#super[※5], a native of the island Formosa, who came from thence to London above twenty years ago, and in conversation told my friend that in his country when any young person happened to be put to death, the executioner sold the carcass to persons of quality as a prime dainty; and that in his time the body of a plump girl of fifteen, who was crucified for an attempt to poison the emperor, was sold to his Imperial Majesty’s prime minister of state, and other great mandarins of the court, in joints from the gibbet, at four hundred crowns. Neither indeed can I deny that if the same use were made of several plump young girls in this town, who without a chair, and appear at the playhouse and assemblies in foreign fineries which they never will pay for, the kingdom would not be worse.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 1.4mm, right: 0.25mm))[Some persons of a desponding spirit are in great concern about that vast number of poor people who are aged, diseased, or maimed, and I have been desired to employ my thoughts what course may be taken to ease the nation of so grievous an encumbrance. But I am not in the least pain upon that matter, because it is very well known that they are every day dying and rotting by cold and famine, and filth and vermin, as fast as can be reasonably expected. And as to the younger laborers, they are now in almost as hopeful a condition. They cannot get work, and consequently pine away for want of nourishment to a degree that if at any time they are accidentally hired to common labor, they have not strength to perform it; and thus the country and themselves are happily delivered from the evils to come.]
  } else {
    block(inset: (left: 0.25mm, right: 1.4mm))[Some persons of a desponding spirit are in great concern about that vast number of poor people who are aged, diseased, or maimed, and I have been desired to employ my thoughts what course may be taken to ease the nation of so grievous an encumbrance. But I am not in the least pain upon that matter, because it is very well known that they are every day dying and rotting by cold and famine, and filth and vermin, as fast as can be reasonably expected. And as to the younger laborers, they are now in almost as hopeful a condition. They cannot get work, and consequently pine away for want of nourishment to a degree that if at any time they are accidentally hired to common labor, they have not strength to perform it; and thus the country and themselves are happily delivered from the evils to come.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 0.7mm, right: 0.0mm))[I have too long digressed, and therefore shall return to my subject. I think the advantages by the proposal which I have made are obvious and many, as well as of the highest importance.]
  } else {
    block(inset: (left: 0.0mm, right: 0.7mm))[I have too long digressed, and therefore shall return to my subject. I think the advantages by the proposal which I have made are obvious and many, as well as of the highest importance.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 0.3mm, right: 0.0mm))[For first, as I have already observed, it would greatly lessen the number of Papists, with whom we are yearly overrun, being the principal breeders of the nation as well as our most dangerous enemies; and who stay at home on purpose to deliver the kingdom to the Pretender#super[※6], hoping to take their advantage by the absence of so many good Protestants, who have chosen rather to leave their country than stay at home and pay tithes against their conscience to an Episcopal curate.]
  } else {
    block(inset: (left: 0.0mm, right: 0.3mm))[For first, as I have already observed, it would greatly lessen the number of Papists, with whom we are yearly overrun, being the principal breeders of the nation as well as our most dangerous enemies; and who stay at home on purpose to deliver the kingdom to the Pretender#super[※6], hoping to take their advantage by the absence of so many good Protestants, who have chosen rather to leave their country than stay at home and pay tithes against their conscience to an Episcopal curate.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 0.2mm, right: 0.25mm))[Secondly, the poorer tenants will have something valuable of their own, which by law may be made liable to distress \[legal action taken by seizing property for debts\], and help to pay their landlord’s rent, their corn and cattle being already seized and money a thing unknown.]
  } else {
    block(inset: (left: 0.25mm, right: 0.2mm))[Secondly, the poorer tenants will have something valuable of their own, which by law may be made liable to distress \[legal action taken by seizing property for debts\], and help to pay their landlord’s rent, their corn and cattle being already seized and money a thing unknown.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 0.8mm, right: 0.0mm))[Thirdly, whereas the maintenance of an hundred thousand children, from two years old and upwards, cannot be computed at less than ten shillings a piece per annum, the nation’s stock will be thereby increased fifty thousand pounds per annum, besides the profit of a new dish introduced to the tables of all gentlemen of fortune in the kingdom who have any refinement in taste. And the money will circulate among ourselves, the goods being entirely of our own growth and manufacture.]
  } else {
    block(inset: (left: 0.0mm, right: 0.8mm))[Thirdly, whereas the maintenance of an hundred thousand children, from two years old and upwards, cannot be computed at less than ten shillings a piece per annum, the nation’s stock will be thereby increased fifty thousand pounds per annum, besides the profit of a new dish introduced to the tables of all gentlemen of fortune in the kingdom who have any refinement in taste. And the money will circulate among ourselves, the goods being entirely of our own growth and manufacture.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 1.5mm, right: 0.0mm))[Fourthly, the constant breeders, besides the gain of eight shillings sterling per annum by the sale of their children, will be rid of the charge of maintaining them after the first year.]
  } else {
    block(inset: (left: 0.0mm, right: 1.5mm))[Fourthly, the constant breeders, besides the gain of eight shillings sterling per annum by the sale of their children, will be rid of the charge of maintaining them after the first year.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 1.9mm, right: 0.25mm))[Fifthly, this food would likewise bring great custom to taverns, where the vintners will certainly be so prudent as to procure the best receipts for dressing it to perfection, and consequently have their houses frequented by all the fine gentlemen, who justly value themselves upon their knowledge in good eating; and a skillful cook, who understands how to oblige his guests, will contrive to make it as expensive as they please.]
  } else {
    block(inset: (left: 0.25mm, right: 1.9mm))[Fifthly, this food would likewise bring great custom to taverns, where the vintners will certainly be so prudent as to procure the best receipts for dressing it to perfection, and consequently have their houses frequented by all the fine gentlemen, who justly value themselves upon their knowledge in good eating; and a skillful cook, who understands how to oblige his guests, will contrive to make it as expensive as they please.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 1.4mm, right: 0.0mm))[Sixthly, this would be a great inducement to marriage, which all wise nations have either encouraged by rewards or enforced by laws and penalties. It would increase the care and tenderness of mothers toward their children, when they were sure of a settlement for life to the poor babes, provided in some sort by the public, to their annual profit instead of expense. We should see an honest emulation among the married women, which of them could bring the fattest child to the market. Men would become as fond of their wives during the time of their pregnancy as they are now of their mares in foal, their cows in calf, or sows when they are ready to farrow; nor offer to beat or kick them (as is too frequent a practice) for fear of a miscarriage.]
  } else {
    block(inset: (left: 0.0mm, right: 1.4mm))[Sixthly, this would be a great inducement to marriage, which all wise nations have either encouraged by rewards or enforced by laws and penalties. It would increase the care and tenderness of mothers toward their children, when they were sure of a settlement for life to the poor babes, provided in some sort by the public, to their annual profit instead of expense. We should see an honest emulation among the married women, which of them could bring the fattest child to the market. Men would become as fond of their wives during the time of their pregnancy as they are now of their mares in foal, their cows in calf, or sows when they are ready to farrow; nor offer to beat or kick them (as is too frequent a practice) for fear of a miscarriage.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 0.7mm, right: 0.0mm))[Many other advantages might be enumerated. For instance, the addition of some thousand carcasses in our exportation of barreled beef, the propagation of swine’s flesh, and improvement in the art of making good bacon, so much wanted among us by the great destruction of pigs, too frequent at our tables, which are no way comparable in taste or magnificence to a well-grown, fat, yearling child, which roasted whole will make a considerable figure at a lord mayor’s feast or any other public entertainment. But this and many others I omit, being studious of brevity.]
  } else {
    block(inset: (left: 0.0mm, right: 0.7mm))[Many other advantages might be enumerated. For instance, the addition of some thousand carcasses in our exportation of barreled beef, the propagation of swine’s flesh, and improvement in the art of making good bacon, so much wanted among us by the great destruction of pigs, too frequent at our tables, which are no way comparable in taste or magnificence to a well-grown, fat, yearling child, which roasted whole will make a considerable figure at a lord mayor’s feast or any other public entertainment. But this and many others I omit, being studious of brevity.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 0.3mm, right: 0.25mm))[Supposing that one thousand families in this city would be constant customers for infants’ flesh, besides others who might have it at merry meetings, particularly weddings and christenings, I compute that Dublin would take off annually about twenty thousand carcasses, and the rest of the kingdom (where probably they will be sold somewhat cheaper) the remaining eighty thousand.]
  } else {
    block(inset: (left: 0.25mm, right: 0.3mm))[Supposing that one thousand families in this city would be constant customers for infants’ flesh, besides others who might have it at merry meetings, particularly weddings and christenings, I compute that Dublin would take off annually about twenty thousand carcasses, and the rest of the kingdom (where probably they will be sold somewhat cheaper) the remaining eighty thousand.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 0.2mm, right: 0.0mm))[I can think of no one objection that will possibly be raised against this proposal, unless it should be urged that the number of people will be thereby much lessened in the kingdom. This I freely own, and it was indeed one principal design in offering it to the world. I desire the reader will observe, that I calculate my remedy for this one individual kingdom of Ireland and for no other that ever was, is, or I think ever can be upon earth. Therefore let no man talk to me of other expedients: of taxing our absentees at five shillings a pound: of using neither clothes nor household furniture except what is of our own growth and manufacture: of utterly rejecting the materials and instruments that promote foreign luxury: of curing the expensiveness of pride, vanity, idleness, and gaming in our women: of introducing a vein of parsimony, prudence, and temperance: of learning to love our country, in the want of which we differ even from Laplanders and the inhabitants of Topinamboo: of quitting our animosities and factions, nor acting any longer like the Jews, who were murdering one another at the very moment their city was taken#super[※7]: of being a little cautious not to sell our country and conscience for nothing: of teaching landlords to have at least one degree of mercy toward their tenants: lastly, of putting a spirit of honesty, industry, and skill into our shopkeepers; who, if a resolution could now be taken to buy only our native goods, would immediately unite to cheat and exact upon us in the price, the measure, and the goodness, nor could ever yet be brought to make one fair proposal of just dealing, though often and earnestly invited to it.#super[※8] Therefore I repeat, let no man talk to me of these and the like expedients, till he hath at least some glimpse of hope that there will ever be some hearty and sincere attempt to put them in practice.]
  } else {
    block(inset: (left: 0.0mm, right: 0.2mm))[I can think of no one objection that will possibly be raised against this proposal, unless it should be urged that the number of people will be thereby much lessened in the kingdom. This I freely own, and it was indeed one principal design in offering it to the world. I desire the reader will observe, that I calculate my remedy for this one individual kingdom of Ireland and for no other that ever was, is, or I think ever can be upon earth. Therefore let no man talk to me of other expedients: of taxing our absentees at five shillings a pound: of using neither clothes nor household furniture except what is of our own growth and manufacture: of utterly rejecting the materials and instruments that promote foreign luxury: of curing the expensiveness of pride, vanity, idleness, and gaming in our women: of introducing a vein of parsimony, prudence, and temperance: of learning to love our country, in the want of which we differ even from Laplanders and the inhabitants of Topinamboo: of quitting our animosities and factions, nor acting any longer like the Jews, who were murdering one another at the very moment their city was taken#super[※7]: of being a little cautious not to sell our country and conscience for nothing: of teaching landlords to have at least one degree of mercy toward their tenants: lastly, of putting a spirit of honesty, industry, and skill into our shopkeepers; who, if a resolution could now be taken to buy only our native goods, would immediately unite to cheat and exact upon us in the price, the measure, and the goodness, nor could ever yet be brought to make one fair proposal of just dealing, though often and earnestly invited to it.#super[※8] Therefore I repeat, let no man talk to me of these and the like expedients, till he hath at least some glimpse of hope that there will ever be some hearty and sincere attempt to put them in practice.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 0.8mm, right: 0.0mm))[But as to myself, having been wearied out for many years with offering vain, idle, visionary thoughts, and at length utterly despairing of success, I fortunately fell upon this proposal, which, as it is wholly new, so it hath something solid and real, of no expense and little trouble, full in our own power, and whereby we can incur no danger in disobliging England. For this kind of commodity will not bear exportation, the flesh being of too tender a consistence in salt, although perhaps I could name a country which would be glad to eat up our whole nation without it.]
  } else {
    block(inset: (left: 0.0mm, right: 0.8mm))[But as to myself, having been wearied out for many years with offering vain, idle, visionary thoughts, and at length utterly despairing of success, I fortunately fell upon this proposal, which, as it is wholly new, so it hath something solid and real, of no expense and little trouble, full in our own power, and whereby we can incur no danger in disobliging England. For this kind of commodity will not bear exportation, the flesh being of too tender a consistence in salt, although perhaps I could name a country which would be glad to eat up our whole nation without it.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 1.5mm, right: 0.25mm))[After all, I am not so violently bent upon my own opinion as to reject any offer proposed by wise men, which shall be found equally innocent, cheap, easy, and effectual. But before something of that kind shall be advanced in contradiction to my scheme, and offering a better, I desire the author or authors will be pleased maturely to consider two points. First, as things now stand, how they will be able to find food and raiment for an hundred thousand useless mouths and backs. And secondly, there being a round million of creatures in human figure throughout this kingdom, whose sole subsistence put into a common stock would leave them in debt two millions of pounds sterling, adding those who are beggars by profession to the bulk of farmers, cottagers, and laborers, with their wives and children who are beggars in effect; I desire those politicians who dislike my overture, and may perhaps be so bold to attempt an answer, that they will first ask the parents of these mortals whether they would not at this day think it a great happiness to have been sold for food at a year old in the manner I prescribe, and thereby have avoided such a perpetual scene of misfortunes as they have since gone through by the oppression of landlords, the want of common sustenance, with neither house nor clothes to cover them from the inclemencies of the weather, and the most inevitable prospect of entailing the like or greater miseries upon their breed forever.]
  } else {
    block(inset: (left: 0.25mm, right: 1.5mm))[After all, I am not so violently bent upon my own opinion as to reject any offer proposed by wise men, which shall be found equally innocent, cheap, easy, and effectual. But before something of that kind shall be advanced in contradiction to my scheme, and offering a better, I desire the author or authors will be pleased maturely to consider two points. First, as things now stand, how they will be able to find food and raiment for an hundred thousand useless mouths and backs. And secondly, there being a round million of creatures in human figure throughout this kingdom, whose sole subsistence put into a common stock would leave them in debt two millions of pounds sterling, adding those who are beggars by profession to the bulk of farmers, cottagers, and laborers, with their wives and children who are beggars in effect; I desire those politicians who dislike my overture, and may perhaps be so bold to attempt an answer, that they will first ask the parents of these mortals whether they would not at this day think it a great happiness to have been sold for food at a year old in the manner I prescribe, and thereby have avoided such a perpetual scene of misfortunes as they have since gone through by the oppression of landlords, the want of common sustenance, with neither house nor clothes to cover them from the inclemencies of the weather, and the most inevitable prospect of entailing the like or greater miseries upon their breed forever.]
  }
}


#context {
  let n = counter(page).get().first()
  let even = n - 2 * calc.floor(n / 2) == 0
  if even {
    block(inset: (left: 1.9mm, right: 0.0mm))[I profess, in the sincerity of my heart, that I have not the least personal interest in endeavoring to promote this necessary work, having no other motive than the public good of my country, by giving some pleasure to the rich. I have no children by which I can propose to get a single penny; the youngest being nine years old, and my wife past childbearing.]
  } else {
    block(inset: (left: 0.0mm, right: 1.9mm))[I profess, in the sincerity of my heart, that I have not the least personal interest in endeavoring to promote this necessary work, having no other motive than the public good of my country, by giving some pleasure to the rich. I have no children by which I can propose to get a single penny; the youngest being nine years old, and my wife past childbearing.]
  }
}




#pagebreak()
#align(center)[#text(size: 13pt, weight: "bold")[Notes]]
#v(0.7mm)
#align(center)[#line(length: 30mm, stroke: 0.55pt)]
#v(2mm)
#block[
#set text(size: 9.1pt)
#set par(justify: false, leading: 0.38em, first-line-indent: 0em)
#par(leading: 0.36em)[#text(size: 11.5pt, weight: "bold")[※1]#h(0.35em)#strong[p. 4]#h(0.45em)Ireland]
#v(0.45mm)
#par(leading: 0.36em)[#text(size: 11.5pt, weight: "bold")[※2]#h(0.35em)#strong[p. 5]#h(0.45em)highly seasoned meat stew]
#v(0.45mm)
#par(leading: 0.36em)[#text(size: 11.5pt, weight: "bold")[※3]#h(0.35em)#strong[p. 6]#h(0.45em)well made.]
#v(0.45mm)
#par(leading: 0.36em)[#text(size: 11.5pt, weight: "bold")[※4]#h(0.35em)#strong[p. 6]#h(0.45em)slaughterhouses.]
#v(0.45mm)
#par(leading: 0.36em)[#text(size: 11.5pt, weight: "bold")[※5]#h(0.35em)#strong[p. 7]#h(0.45em)famous imposter, who convinced a number of church leaders, noblemen and scientist that he was from Formosa; wrote a fictitious account of Formosa describing human sacrifice and cannibalism.]
#v(0.45mm)
#par(leading: 0.36em)[#text(size: 11.5pt, weight: "bold")[※6]#h(0.35em)#strong[p. 8]#h(0.45em)James II’s son.]
#v(0.45mm)
#par(leading: 0.36em)[#text(size: 11.5pt, weight: "bold")[※7]#h(0.35em)#strong[p. 10]#h(0.45em)reference to the Roman seige of Jerusalem in 70 A.D., during which time the city was torn between factions fighting for control; reflects the general antiSemitism in Europe during Swift’s time.]
#v(0.45mm)
#par(leading: 0.36em)[#text(size: 11.5pt, weight: "bold")[※8]#h(0.35em)#strong[p. 10]#h(0.45em)Swift made all of these proposals in serious pamphlets during his life- time.]
#v(0.45mm)

]

#pagebreak()
#align(center)[#text(size: 13pt, weight: "bold")[Colophon and folding]]
#v(0.7mm)
#align(center)[#line(length: 30mm, stroke: 0.55pt)]
#v(1fr)
#block[
#set text(size: 10.1pt)
#set par(justify: false, leading: 0.46em, first-line-indent: 0em)
#grid(columns: (8mm, 1fr), column-gutter: 2mm, row-gutter: 0.42em,
  [#strong[set]], [Typst · verified Nina extraction · 23 repairs · 8 notes],
  [#strong[flora]], [Nina florilegium · per-page seeds · vector plates],
  [#strong[print]], [paperprint.lina · letter sheets · short-edge duplex],
)
#v(2mm)
#grid(columns: (3em, 1fr), row-gutter: 0.68em,
  [#strong[1.] #box(width: 7.5pt, height: 7.5pt, stroke: 0.8pt, fill: none, baseline: 15%)], [Collate S1–S4: spine ticks step downward in order.],
  [#strong[2.] #box(width: 7.5pt, height: 7.5pt, stroke: 0.8pt, fill: none, baseline: 15%)], [On S1 and S4, hold sheet to light: registration flowers align; offset is duplex drift.],
  [#strong[3.] #box(width: 7.5pt, height: 7.5pt, stroke: 0.8pt, fill: none, baseline: 15%)], [Fold at the dashed center ticks, odd right-hand spread outward; crease center → edges.],
  [#strong[4.] #box(width: 7.5pt, height: 7.5pt, stroke: 0.8pt, fill: none, baseline: 15%)], [Nest S1 outside → S4 innermost; spine folds flush.],
  [#strong[5.] #box(width: 7.5pt, height: 7.5pt, stroke: 0.8pt, fill: none, baseline: 15%)], [Open the center spread once; press the fold flat.],
  [#strong[6.] #box(width: 7.5pt, height: 7.5pt, stroke: 0.8pt, fill: none, baseline: 15%)], [Rubber-band the spine. No staples, thread, or glue.],
)
#v(2.4mm)
#grid(columns: (auto, 34mm, auto, 16mm), column-gutter: 2mm, align: bottom,
  [#text(size: 8.4pt)[QA complete · signed]], [#line(length: 34mm, stroke: 0.5pt)],
  [#text(size: 8.4pt)[date]], [#line(length: 16mm, stroke: 0.5pt)]
)
#v(2mm)
#grid(columns: (18mm, 1fr), column-gutter: 2mm, row-gutter: 0.28em,
  [※ p. N], [endnote return],
  [☞ § n], [TLDR line n],
  [no mark], [no back-reference],
  [spine bits], [1 start · 4-bit Gray sheet index MSB-first · parity · 00 · 1 stop],
  [bit ink], [bar = 1 · gap = 0],
)
]
#v(1fr)

#pagebreak()
// Intentionally blank padding page.

#pagebreak()

// TLDR: a narrative-order outline index, closing the reading matter.
#v(2mm)
#align(center)[#text(size: 15pt, weight: "bold")[TLDR]]
#v(0.8mm)
#align(center)[#text(size: 10.9pt, style: "italic")[the whole argument, in reading order]]
#v(3mm)
#block[
#set text(size: 8.9pt)
#set par(justify: false, leading: 0.43em, first-line-indent: 0em)
#grid(columns: (1.7em, 1fr, 2.4em), row-gutter: 0.46em,
  [#strong[1]], [Beggars and infants crowd Ireland, and the speaker promises a cheap public remedy.], [p. #strong[3]],
  [#strong[2]], [He narrows the scheme to children whose parents cannot support them.], [p. #strong[3]],
  [#strong[3]], [After dismissing earlier schemes, he fixes one year as the age at which a child becomes useful.], [p. #strong[3]],
  [#strong[4]], [Ireland's infants become entries in a ledger of breeders, deaths, survivors, and cost.], [p. #strong[4]],
  [#strong[5]], [A child under twelve has no market value, so the projector promises a new use.], [p. #strong[4]],
  [#strong[6]], [The proposal is unveiled: a well-nursed child is to be eaten.], [p. #strong[5]],
  [#strong[7]], [Twenty thousand children are reserved for breeding; the rest are sold as meat.], [p. #strong[5]],
  [#strong[8]], [Dublin gains shambles, gloves, boots, and a cuisine, all in the tone of sound administration.], [p. #strong[6]],
  [#strong[9]], [A friend's refinement, teenagers as venison, is weighed and rejected on cost.], [p. #strong[7]],
  [#strong[10]], [Psalmanazar's Formosan cannibal market supplies the solemn precedent.], [p. #strong[7]],
  [#strong[11]], [The aged and poor are waved away because famine and disease already remove them.], [p. #strong[7]],
  [#strong[12]], [The advantages begin: fewer Papists, rent security, national income, and cheaper child-rearing.], [p. #strong[8]],
  [#strong[13]], [Taverns, marriage, exports, and annual sales complete the mock economics.], [p. #strong[9]],
  [#strong[14]], [The objection that Ireland would lose people is admitted as the plan's principal virtue.], [p. #strong[9]],
  [#strong[15]], [Every practical reform is refused in advance because nobody expects Ireland to practice it.], [p. #strong[10]],
  [#strong[16]], [The speaker ends by professing perfect disinterest: his wife is past childbearing and his youngest is nine.], [p. #strong[11]],
)
]
#v(1mm)
#align(center)[#text(size: 7.5pt, fill: luma(80))[Page numbers are the printed folios of this edition. A manicule and section sign ☞ § n in a footer cite TLDR line n; ※ marks an endnote.]]
#pagebreak()

// Modern publisher page: plain by design.
#v(10mm)
#align(center)[
#block(width: 88%, stroke: 1.1pt, inset: 7mm)[
#align(center)[
#text(size: 9pt, weight: "bold")[THE SATIRE THAT STILL BITES]
#v(4mm)
#text(size: 15pt, weight: "bold")[Jonathan Swift has a growth hack for Ireland.]
#v(2.5mm)
#text(size: 11pt)[It is disruptive. It is scalable.#linebreak()It is absolutely not okay.]
#v(5mm)
#text(size: 9.5pt)[First sold for three pence in 1729, #emph[A Modest Proposal] remains the deadpan masterclass in policy horror: one reasonable voice, one monstrous spreadsheet, zero shame.]
#v(4mm)
#text(size: 9.5pt)[Read it before your next strategy retreat.]
#v(5mm)
#text(size: 11pt, weight: "bold")[NOT A COOKBOOK.]
#v(5mm)
#text(size: 8pt)[large-print folding edition · three pence not accepted#linebreak()#link("https://vannevar.tech/")[`https://vannevar.tech/`]]
]
]
#v(5mm)
#image("provenance-qr.svg", width: 34mm)
#v(1.5mm)
#text(size: 6.3pt, font: "Libertinus Mono")[`https://nina.family/nina/reference/a-modest-proposal`]
#linebreak()
#text(size: 5.8pt, font: "Libertinus Mono")[`#?pin=v1.A-ixk_H71vyq1QEE2Z6hlKqU0MAp2gu9o7ar7fHyxD7qoQM`]
]
