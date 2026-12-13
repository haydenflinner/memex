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
// and extracted to `build/generated-chapters/*.typ` by `tools/memex spec`
// (`tools/memex-spec/spec-tool.lina`).
#include "build/generated-chapters/00-vocabulary.typ"
#include "build/generated-chapters/01-model.typ"
#include "build/generated-chapters/02-pages.typ"
#include "build/generated-chapters/03-sync.typ"
#include "build/generated-chapters/04-lina.typ"
#include "build/generated-chapters/05-companions.typ"
#include "build/generated-chapters/06-world.typ"
#include "build/generated-chapters/07-app.typ"
#include "build/generated-chapters/08-spot.typ"
#include "build/generated-chapters/09-security.typ"
#include "build/generated-chapters/10-capabilities.typ"
#include "build/generated-chapters/11-remotes.typ"
#include "build/generated-chapters/12-outside.typ"
#include "build/generated-chapters/13-geography.typ"
#include "build/generated-chapters/14-offline.typ"
#include "build/generated-chapters/15-durable.typ"
#include "build/generated-chapters/16-spacetime.typ"
#include "build/generated-chapters/17-switchboard.typ"
#include "build/generated-chapters/18-grades.typ"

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
