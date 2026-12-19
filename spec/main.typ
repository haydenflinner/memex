#import "memex-spec.typ": *

#show: spec.with(title: "Memex and Lina, a specification")

#cover(
  title: [Memex and Lina],
  subtitle: [How pages, cells, sync and the language actually work],
  version: "0.1",
  date: "2026-10-30",
)

#how-to-read()

#pagebreak()
#outline(title: [Contents], depth: 2)

// Chapters are authored as native Memex `.memex` pages under `chapters/*.memex`
// and included in place. The typesetter (`memex-typeset`, `host/typeset`) reads each
// page in memory as its Typst prose and blanks the cards (`tools/memex spec`).
#include "chapters/00-vocabulary.memex"
#include "chapters/01-model.memex"
#include "chapters/02-pages.memex"
#include "chapters/03-sync.memex"
#include "chapters/04-lina.memex"
#include "chapters/05-companions.memex"
#include "chapters/06-world.memex"
#include "chapters/07-app.memex"
#include "chapters/08-spot.memex"
#include "chapters/09-security.memex"
#include "chapters/10-capabilities.memex"
#include "chapters/11-remotes.memex"
#include "chapters/12-outside.memex"
#include "chapters/13-geography.memex"
#include "chapters/14-offline.memex"
#include "chapters/15-durable.memex"
#include "chapters/16-spacetime.memex"
#include "chapters/17-switchboard.memex"
#include "chapters/18-grades.memex"

#chapter("back", 0)
#heading(level: 1, numbering: none)[Level map]
Every level 0 requirement with the requirements that refine it, level by level.
#v(4pt)
#level-map()

#pagebreak()
#heading(level: 1, numbering: none)[Index of requirements]
#req-index()

#pagebreak()
#heading(level: 1, numbering: none)[Glossary index]
#glossary-index()
