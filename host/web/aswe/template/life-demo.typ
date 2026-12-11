// A proof of life.typ: the narration of the two-minute film, set as a
// LIFE opening page. The art is the memex drawn from Bush's own words
// (vannevar/src/components/MemexArt.astro), not LIFE's. After the stars,
// the edition's own "Editorial verdict" from the new-encyclopedias page.
//   typst compile life-demo.typ life-demo.pdf
#import "life.typ": life-article, stars
#show: life-article.with(
  art: align(center + horizon, image("memex.svg", height: 92%, fit: "contain")),
  caption: [THE MEMEX, DRAWN FROM BUSH'S OWN WORDS: SLANTING SCREENS, A KEYBOARD AND LEVERS, AND TWO ITEMS ON THE SCREENS TIED INTO A TRAIL],
  head: [THE MEMEX, BUILT],
  deck: ([A 1945 ESSAY DESCRIBED A DESK THAT TIES IDEAS INTO TRAILS], [EIGHTY-ONE YEARS LATER, NINA IS TRYING TO BUILD IT]),
  byline: [THE NINA EDITION],
  office: [NOTES ON AS WE MAY THINK, BY VANNEVAR BUSH],
  source: [From the narration of a two-minute film, 4 December 2026],
  folio: 1,
)
In July 1945, the man who ran American science during the war published an essay in The Atlantic. Vannevar Bush called it, As We May Think. His problem sounds like ours. We make records faster than anyone can read them, and we file them badly. Each item lives in one place, traced down from subclass to subclass. Find one thing, and you climb back out to look for the next.

"The human mind does not work that way," he wrote. "It operates by association." So he imagined a desk, and called it the memex. Microfilm inside, slanting screens on top, a keyboard and levers. A whole library, consulted in seconds. "An enlarged intimate supplement to his memory."

But storage was not the big idea. "The process of tying two items together is the important thing." His reader studies the Turkish bow. He ties an encyclopedia article to a history, branches off into a textbook on elasticity, and adds notes as he goes. The path becomes a thing he keeps: a trail. He can copy it out for a friend.

#stars()

He got the machinery wrong: microfilm, not chips. And the first real memexes were feeds and search boxes, built to consume the record more than to build on it. The web kept his link, and dropped his trail.

Nina is our try at the memex. Its company is named Vannevar, after him. In Nina, his essay is a live edition: every word of the source, even its typos, kept and named. Its links lead to pages that test his claims. How many books fit in a phone? Close to a million, in plain text.

The pages also say where Nina falls short. A Nina link is one edge, not a trail you can hand on. As of tonight, the reading bar keeps the trail of pages you walked. The full trail object comes next.

Bush ended with a new profession: trail blazers, who find delight in making useful trails through the common record. Eighty-one years later, that is the job.

#stars()

Bush underestimated how much of the memex would first arrive as consumption machinery: feeds, search boxes and media devices. He also underestimated the social cost of indexing power. But his central technical judgment stands. The important object is not the store, the camera or the calculator. It is the scaffold of associations that lets a later mind inherit the path of inquiry.

That is why “map” is the better word for this edition. A portal promises transport into the thing itself. A map admits a representational act and can be wrong, annotated, forked and improved. Nina pages can be both territory and map: they are the working document, and they are also the explicit structure around it. This essay-page is a map when read in Nina because its links, measurements and comparisons are part of the edition rather than citations outside it.
