# vannevar.tech

## Lina is the lingua franca (repo-wide rule)

> **Lina is the lingua franca of this repo.** Write ALL new scripts, tools, tests, E2E checks, probes, and app logic in **Lina (`.lina` / `.memex`)**. NEVER write new `.js`, `.mjs`, `.cjs`, or `.ts` scripts or tests (use `tools/lib/cdp.lina` for Chrome E2E, `@test`/`check` in `.lina` for unit tests, and `host/web/memex/*.lina` + `tsgen` for browser code).

- Browser E2E: include the driver with a path relative to your suite, `use "drive";` from `host/web/e2e/` (it includes `tools/lib/cdp.lina`), and run the suite with `tools/lina run host/web/e2e/<suite>.lina`. `host/web/e2e/boot_smoke.lina` is the worked example; `host/web/e2e/cdp_selftest.lina` runs the whole stack with no Node.js at all. The stack is `std::ws` (CDP over WebSocket), `std::http::serve_dir` (fixture server), `std::process` and `std::parse`.
- `lina run` and `lina check` resolve `use "./path";` to a file relative to the including file (`spec lina.use.file`), so a script shares a library without a splice.
- tracey reads `// r[verify id]` in `.lina` files through `spec/build/generated-lina/` (`tools/memex spec extract` stages it), so a test that moves from `.js` to `.lina` keeps its spec coverage.
- Ratchet 7 (`no-new-js-ts`, `tools/memex bg ratchets`, also run by `tools/memex self-check` and `tools/memex bg test`) fails on any hand-written `.js`/`.mjs`/`.cjs`/`.ts`/`.tsx` file that is not in `tools/js-ts-ceiling.txt`. The ceiling only shrinks: delete or port a file, then run `tools/memex bg ratchets --tighten-js-ts`. Never add a line to it by hand. `.d.ts`, `vendor/`, `*stub-pkg/` and 2-line `// Generated from Nina` shims do not count.
- A missing Lina feature is a reason to add it to Lina (`lina/crates/library`), not to fall back to JS.
- Here that means: the Astro site keeps its existing `.mjs`/`.ts` files (they are in the ceiling), but a new check, eject step or build tool for the site is written in Lina and run through `tools/memex`. See the root [AGENTS.md](../AGENTS.md).

Static site built with **Astro** (no framework islands, and three small
first-party scripts: `/theme.js`, the theme toggle and the phone menu,
on every page; `/foley.js`, the sounds of the LIFE pages, on the
essay page of a full build only; and the /source search box's own
bundled script, only on /source, which loads Pagefind's wasm and index
on the first keystroke, never on page load). It deploys to
Cloudflare Workers static assets at `vannevar.tech` with `wrangler`.
The folder, the npm package and the Memex book share the site's name:
`vannevar/`, pages `vannevar/<leaf>`, the index `guide/vannevar`.

`site.mjs` holds the two addresses: `SITE` (this site,
`https://vannevar.tech`) and `APP` (the Memex editor,
`https://app.vannevar.tech/`). The
eject, the build config and the checks read them from there.

The site states nothing of its own. Its words, tables, stamps and counts
come from the Memex pages of the `vannevar` book. Edit the book in
Nina, pull, eject, build. Two more pages are games with no route on the
site: `bench` draws every device signal a page can read, and `mirror`
is the body-tracking demo (`host::pose()`). The site links to them in
Nina.

## Commands

- `npm run dev`: dev server at `localhost:4321`
- `npm run source`: `host/web` catalog → `src/data/source.gen.json` (the
  /source copy's file list; gitignored, rebuilt at every `npm run build`)
- `npm run eject`: `pages/` → `src/data/book.json` (needs the `typst` CLI)
- `npm run build`: `astro build` → `dist/`
- `npm run preview`: serve `dist/`
- `../tools/lina run scripts/shots.lina -- <out-dir> [/path …]`: screenshots at desktop
  and phone width, both themes (needs `npm run preview -- --port 4466`)
- `npm run og`: build, then draw `public/og/<page>.png` (the card a
  shared link shows: the page's h1 and eyebrow) and the PNG icons from
  `public/favicon.svg`, in chrome-headless-shell (one run at a time).
  Run it after a new page, a new h1, or a new favicon, palette or font.
- `npm run linkcheck`: every internal link, fragment and sitemap address
  in `dist/`, each `<APP>#/<name>` against the pages the app ships
  (and the deployed app at `APP`), and the status of each external link.
  `--offline` skips the network, `--app DIR` names the app's `host/web`
- `npm run pagecheck`: lang, one h1, heading levels, alt text, landmarks,
  skip link and weight for each built page, then `_headers` against the
  built files: one Cache-Control per file, and a CSP that allows
  everything the pages load

Deploy: `npm run deploy:assemble|deploy:stage|deploy:promote` (or
`./deploy.sh [assemble|stage|promote]`). `wrangler.jsonc` serves
`deploy/`. `deploy:stage` goes to staging.vannevar.tech and
`deploy:promote` to vannevar.tech. Do NOT run promote unless the user
asks. Hayden allowed staging on 2026-12-03. The first `wrangler deploy`
of each worker makes it and its custom domain.

`deploy.sh` builds, checks that `_headers`, `404.html`, `robots.txt`,
the sitemap and the manifest are in `dist/`, runs `linkcheck --offline`
and `pagecheck`, and only then copies `dist/` to `deploy/`. Promote
also runs `linkcheck --deployed`, which fails while an app link names a
page the app at `APP` does not serve (or while `APP` does not answer at
all). Stage runs the same check and only reports it.
`NO_CI=1 ./deploy.sh` skips `npm ci` and so makes no network request.
After a change to the pages: `npm run eject`, `npm run og`,
`npm run linkcheck`, then assemble. `public/_headers` caches fonts and
`/video/` for a year: a changed font or video takes a new file name.

## The waitlist

The home page's form posts to `worker/index.js`, which runs only for
`/api/*` (`wrangler.jsonc` `run_worker_first`); every other request is
the static site. It stores the address, and optionally a persona from a
fixed list and up to 1,000 characters of "what do you want to make", in
D1 (`vannevar-waitlist`, and `vannevar-waitlist-staging` for staging),
then redirects to a `#waitlist-*` anchor that CSS shows, so the form
needs no script. A honeypot field and five sign-ups per client per day
(a salted daily hash in the `hits` table, deleted after a day, never
stored with an address) keep bots out. The salt is the `SALT` secret on
each worker. Schema changes are files in `migrations/`:
`npx wrangler d1 migrations apply vannevar-waitlist --remote` (add
`--env staging` for staging). Read the list with
`npx wrangler d1 execute vannevar-waitlist --remote --command "SELECT * FROM waitlist ORDER BY created_at"`.
The form's words are `waitlist-*` rows in the home page's copy table;
the credits page's Privacy section says what is kept. Change both
together with the worker.

### Owner notification (local proof, not deployed)

`npm run test:worker` runs the worker against in-memory SQLite with a
mocked email binding. It sends no email. Use Node 22.13 or newer for
`node:sqlite`. `worker/form.js` reads `src/data/waitlist.json`, which eject
generates from the home page's `waitlist_fields` and `waitlist_personas`
tables. The HTML and worker validation share this narrow definition.
The `/forms` page comes from `pages/forms/`, not Astro copy.
`SITE_BASE=http://127.0.0.1:4468 ../tools/build-lock npm run test:form`
checks the built proof page and native form with page scripts disabled at
1280px and 390px. First run `npm run preview -- --host 127.0.0.1 --port 4468`.
It never submits the form or sends mail.

The notification path uses Cloudflare Email Service's current structured
`send()` API, not MailChannels or legacy MIME construction:
https://developers.cloudflare.com/email-service/api/send-emails/workers-api/
`FORM_EMAIL` is a native `send_email` binding in both environments.
Never set `remote: true` for local tests: that can send real mail.

Before an authorized release, the operator must:

1. Onboard the sending domain in Cloudflare dashboard → Compute → Email
   Service → Email Sending. Wait for the SPF/DKIM status to become ready.
2. Verify the owner's destination address if the account's plan requires
   it. Optionally restrict the binding to that destination in the dashboard
   or private deployment configuration. Never commit a personal address.
3. From `vannevar/`, run `npx wrangler secret put FORM_TO` and
   `npx wrangler secret put FORM_FROM`. Enter only the destination and
   verified sender at the prompts. Repeat with `--env staging` for staging.
   Keep the existing `SALT` secret. Do not paste values in logs or git.
4. After separate permission for a remote database change, apply migrations
   with `npx wrangler d1 migrations apply vannevar-waitlist --remote`
   (staging: use `vannevar-waitlist-staging --env staging --remote`).
5. Complete the Nina round trip listed in the typeform devlog, then obtain
   deploy permission. A push to master is not deploy permission.
6. Only after permission to send real mail, submit once and inspect the
   owner's inbox and reply-to. A resolved `send()` is acceptance, not a
   receipt. No receipt has been obtained by this lane.

A D1 transaction saves the waitlist upsert and one notification row.
An atomic `queued` → `sending` claim permits at most one send attempt per
address. Success marks it `sent`; rejection marks it `failed`. Missing
configuration leaves it `queued`. The form redirects to `waitlist-saved`
whenever notification acceptance is not confirmed, without losing answers.
Repeated submissions update nonempty answers but do not send again after
an attempt. This is at-most-one attempt, not exactly-once delivery.

Inspect pending work with `SELECT state, count(*) FROM
waitlist_notifications GROUP BY state`. Inspect individual rows only in
an authorized operator session. A crash after claiming can leave `sending`
even when email was accepted. Do not blindly reset `sending` or `failed`:
check Cloudflare Email Service activity and the owner's inbox first.
There is no automatic retry worker. A queued row can be claimed by another
submission after configuration is repaired; old rows are not bulk-mailed.
Deletion of a waitlist row cascades to its notification row; remove the
owner's email copy too when handling a deletion request.

The 2026-12-04 typeform edits are a manual source-card projection because
the local app wasm is stale. `sync.lina stale` must continue to report that
until a real push/check/pull. Do not forge `env.json` hashes or check counts.
See `docs/devlog/typeform-waitlist-2026-12-04.md` at the repo root for the
commands, evidence and remaining verification.

## The loop: Nina page → git → site

```
Memex app  ──sync.lina pull──▶  pages/<leaf>/*.txt + env.json   ──eject.lina──▶  src/data/book.json  ──astro──▶  dist/
          ◀──sync.lina push──  (and ../host/web/src/assets/vannevar/<leaf>.loro)
```

- `pages/<leaf>/NN-kind[-slug].txt`: one file for each card, in page
  order. `env.json` holds the page's computed scalar values, how its
  checks stood at the pull, the date of the pull (`pulled`) and a hash
  of the card files the values came from (`cards`).
- `scripts/sync.lina push|pull|check|links|stale [leaf…] [--bridge PORT]`
  talks to a running app through the agent bridge. Its header says how
  to start one. `push` makes the page match the files (each change is a
  document edit) and runs the checks. `pull` rewrites the files, so a
  card's file name can change when its heading does. `links` checks
  that every `see` cell and `[[link]]` names a page the app has.
  `stale` needs no app: it names each leaf whose card files changed
  after its last pull, so its `env.json` counts are old. Run it before
  an eject.
- Every verb works only on the built-in pages (`nina/vannevar/<leaf>`,
  `nina/guide/vannevar`) and stops before a write when the app lands
  anywhere else. A leaf the app does not ship yet needs `--new`
  (`push --new <leaf>`, then `pull --new` and `check --new`). It makes a
  person's page, which hides the built-in one in that browser profile
  once the app ships the leaf.
- `scripts/tab.lina` starts the app tab that the bridge drives: a dev
  server and one headless Chrome on a kept profile, opened with `?demo`
  so that the dev mint does not run. `scripts/loop.sh VERB [leaf…]` runs
  one sync verb leaf by leaf and reloads the tab when it grows past
  2.5 GB. `scripts/pass.lina` runs a whole pass: it pushes every stale
  leaf, checks every leaf, pulls, then runs `links`, `stale`, eject and
  build (`NEW="manifesto bret-review"` lists the leaves that need `--new`,
  `PULL=stale` pulls only what was stale). Each script's header has its
  commands.
- `scripts/eject.lina` turns prose (Typst) into HTML with
  `typst compile --format html`, data cards into rows, and gives prose
  the page's values for `#m.name`. It fails on a table row with the
  wrong number of cells (an unquoted comma) and on a manifesto phrase
  that cites a ledger key the ledger does not have.
- The bake lives inside `scripts/eject.lina` (`bake_page`/`link_for`):
  it turns one Nina page's cards into static blocks the site lays out,
  so the site is the reading experience and the app (Vannevar Editor)
  is one link away for what only works live. The interface is one call:

  ```lina
  bake_page(cards, BakeOpts { env, link, still, split })
  ```

  `cards` is `[{ kind, text }]` in page order (card files, or a payload
  such as `host/web/aswe/payload/cards.json`). A block is
  `{ kind: 'prose', html, body, site?, heading?, paras?, figs? }`,
  `{ kind: 'data', name, cols, rows, asks, bad }`,
  `{ kind: 'code', text, checks }` or a live card left as
  `{ kind, text }`; each carries `at`, its card's index. `link(name)`
  says where `[[name]]` goes (`linker({ baked, editor })` sends a baked
  page to its site address, anything else to the editor or to plain
  text), and `still(name)` gives the HTML that stands in for a
  `#fig("name")`. The eject's bake section has the whole contract. The
  eject bakes every book page and the As We May Think edition through
  it; bake the next books the same way.
- Editor links: call the app Vannevar Editor in a hook ("Open in
  Vannevar Editor ↗"), never Nina, and never as the main way to read.
  A hook shows only when the live app has the page: the essay's hooks
  wait for `src/data/deployed.json` `essay: true`.
- `/as-we-may-think` is the essay. Its words are the `aswethink` leaf;
  the essay text is the Nina edition's payload and LIFE's pages are
  `host/web/aswe/life/` (`article.json`, `life.json`). `ESSAY_TEXT` in
  `site.mjs` (default `'excerpts'`; `ESSAY_TEXT=full npm run build` for
  a check) decides whether LIFE's pages, the scans (`life-art/`, cut by
  `scripts/life-art.mjs`, copied to `dist/life/` only in a full build)
  and `/as-we-may-think/atlantic` ship. Both printings are under
  copyright until 2040: `docs/devlog/aswe-page-2026-12-04.md`. Both
  editions open with a "Read the original" row from the leaf's
  `originals` table (LIFE first, because it has the ads). Each LIFE ad
  is a `<details>`: the open note takes the ad's place and pushes the ad
  down (`src/components/aswe/Ad.astro`), and its words are the `ads`
  table: context for the week of 10 September 1945, each claim with a
  source.
- `/a-modest-proposal` is the second eject: Swift's 1729 pamphlet from
  the Nina edition `reference/a-modest-proposal`
  (`host/web/modest/payload/cards.json` + `modest.paragraphs.json`, the
  importer's folio map). It sets as eight leaves (folios 5–12): a
  paragraph keeps whole on its first leaf with a `continued` turn when
  the source ran it overleaf, the source's six footnotes are `<details>`
  at their leaf's foot and each `*`/`**` mark in the text links to its
  note, and the provenance, colophon and errata bake from the edition's
  own cards. The text is out of copyright, so it ships in full. The
  edition's mark pairing is checked in the eject: every `\*` escape must
  consume the next source note segment, mark for mark.
- `/source` is the static source copy: every `.lina` file the app's source
  book serves, as a highlighted page `/source/<slug>` with line anchors and
  import links, folder pages `/source/dir-<slug>`, plain text at
  `/source/raw/<repo path>.txt`, and a machine index (`files.txt`,
  `files.json`). `scripts/source-eject.lina` runs the app's own
  `scanLitSourceFiles` (the one implementation of the allowlist and the
  secret gate) in `host/web` and writes `src/data/source.gen.json`;
  `npm run build` runs it first, and the pages fail the build when a file's
  hash no longer matches the list. Search is Pagefind over the file pages
  only, run after `astro build` inside `npm run build`. A file page links the
  editor only for paths in `src/data/deployed-source.json`: after an app
  deploy, run `npm run deployed` so new files get their editor link. The
  browser check of app links opens `src/` pages only as a sample of three.
  linkcheck --deployed checks the rest against the deployed app's source
  catalog. A link whose page was renamed counts as working when the app
  opens the page this repo's app resolves the old name to.
- `src/data/book.json` is committed. `astro build` and `deploy.sh` need
  no Nina and no Typst.
- The same `.loro` files ship in the app as the `vannevar` book on
  the "nina, the tool" shelf (`VANNEVAR` in `host/web/src/bundle.ts`).

## The honesty rule

A claim goes on the site only as a row of the `claims` table on the
`ledger` page. Each row has a stamp: `works`, `partly`, `bench` or
`absent`. The page's `check` lines hold the rules: a row names its
evidence, a row that is not `works` states its limit, a `works` row
states none. To change a stamp, change the row in Nina with the evidence,
run the checks, pull, eject. Do not write a claim, a count or a stamp in
an `.astro` file.

The four stamps mean (the ledger prose holds the words): `works`, you can
open the app today and do it; `partly`, real work with a limit,
including a tool that only we run today; `bench`, a design note or a
prototype that has not done real work yet; `absent`, not built. The live
app decides `works`: a row about work newer than the deployed app says
"It is not deployed yet." first in its limit. The devlog
`docs/devlog/vannevar-tech-launch-2026-12-03.md` lists the rows to change
after an app deploy.

Machines hold the rule in place:

- Other stamped tables (harness `devices`, eject `roads` and
  room `signals`) name a ledger row in a `key` column. `eject.lina` fails
  when a key is missing or a row's stamp outranks its ledger row
  (absent < bench < partly < works). It also fails when a manifesto
  phrase (manifesto `pitch`) or a logbook entry (log `entries`) cites a key
  the ledger lacks.
- The home page's fix list matches each item to its ledger row by its
  words (`src/components/FixList.astro`, `RULES`). The build fails when
  an item matches no rule, or two.
- Counts come from `env.json`, which Nina writes at a pull. `eject.lina`
  warns when a count disagrees with its table (`EJECT_STRICT=1` makes it
  an error), and `deploy.sh` stops when `sync.lina stale` names a page
  whose cards changed after its last pull.
- A page's summary for search and link cards is a `// description:` line
  in its first prose card, never a string in an `.astro` file.
- `src/data/deployed.json` says whether the app at `APP` ships this
  book (`npm run deployed` reads the live app). A page links to its Nina
  page only when it does. After an app deploy: `npm run deployed`, then
  `npm run eject` and `npm run build`.

## Copy and UI text

Write each line for an intelligent reader who meets the page cold, and
let the page speak. The repo-wide rule is in `../AGENTS.md`; this is how
it applies here.

- No promptisms. Copy that reads as proof it obeyed a prompt goes:
  "Not X, not Y: Z", "This isn't a mock widget, it's a real ...",
  "not just X, but Y", unprompted comparisons that argue with no one,
  and task or item numbers (`Item 72`, "per owner request") in a
  comment, a class name or the UI. Keep a contrast only when the reader
  really believes X (a Remotion user does think in React frames).
- No dense-yet-sparse clutter. Cut a pill row that repeats the toolbar
  beside it (`Draw | Type | Live presence` above a toolbar with those
  tools), an LED-dot kicker (`● Live multiplayer sheet · real Vannevar
  Memex`), a three-stat box that repeats the heading or the paragraph
  above it, and a footer that lists internal mechanism nobody asked
  about (`Synced via encrypted CRDTs`, `Public guardrails on · delete &
  rename locked`). Code bars name the file; they do not re-list the
  card's features.
- Theory of mind. Ask what this reader knows already from the heading,
  the picture, the section around the line, or common sense, and cut
  that. "Zero setup, zero account, zero lock-in" says three times what
  one plain sentence says once ("You need no account").
- Keep the substance: every number, name, date, limit ("works locally,
  not packaged yet"), runnable link and highlighted code sample.
- Plain words, short sentences, no em dashes (the ste80-humanizer
  skill). Sentence case for headings, labels and buttons. A button says
  what it does ("Open the editor"), not a slogan.

Before and after, from the guestbook band:

> ● Live multiplayer sheet · real Vannevar Memex. Sign the live
> guestbook. This isn't a mock widget — it's a real, local-first
> Vannevar page embedded right inside the homepage. …
> Synced via encrypted CRDTs · Public guardrails on · delete & rename
> locked

> Sign the guestbook. Draw with the pen or type a note. Other visitors
> see it as you write, and you see theirs.

## Layout

- `src/lib/book.ts`: typed access to `book.json` (`page`, `table`,
  `section`, `copy`, `claims`, `areas`, `tally`)
- `src/layouts/Base.astro`: head, Nav, Footer. `BookPage.astro` wraps it
  for a site page that is one ejected Nina page
- `src/components/Head.astro`: everything in `<head>`: title,
  description, canonical address, Open Graph and Twitter cards, icons,
  theme colour, JSON-LD. It takes the page's own title and description
- `src/components/brand.ts`: the site's name (`WORD`, `TLD`, `SITE`).
  The nav and footer wordmarks, the page titles, Open Graph, JSON-LD and
  `scripts/og.lina` read it. `public/site.webmanifest` spells the name
  itself, so change both
- `src/components/`: `PageBody` (cards in page order), `DataTable`,
  `ClaimList`, `Stamp`, `Tally` (the four-part bar), `Catalog`, `Roads`,
  `Devices`, `Trail`, `Mark`, `Nav`, `Footer`. Section styles are scoped
  to their component. Shared styles and the rules for ejected prose
  (`.card-prose`) are in `src/styles/global.css`
- `src/pages/`: `index` (the `vannevar` page: the `copy` table and one
  prose card for each section, keyed by a `// site: key` first line),
  `ledger`, `log`, `eject`, `capabilities` (page `caps`), `harness`,
  `room`, `manifesto`,
  `credits` (page `shed`: a bare `credits` is the help book's page),
  `[leaf]` (a routed page with no file of its own), `404`
- `skill/SKILL.md`: a draft agent skill. It is not published: the bridge
  it needs is not packaged
- `astro.config.mjs`: `build.format: 'file'` emits real `*.html` files.
  Cloudflare assets 307 `/x.html` to `/x`, so internal links have no
  extension

## Theming

The site is black ink on a white field, with one brand colour: Redbud, a
deep fuchsia with a little purple in it (`oklch(0.48 0.2 340)`, about
`#9f0f80`). The bootstrap in `Head.astro` sets `data-theme` before first paint
(query, saved theme, then OS). If you edit it, run `pagecheck` on the build
and update its hash in `public/_headers`. With no script,
`prefers-color-scheme` picks the theme.

Colours are CSS variables on `:root` in `src/styles/global.css`. Use the
tokens. A component writes its own colour only where a surface stays the
same in both themes: the near-black film bezel, the white button on the
closing band, and the plum count band, which takes the dark theme's
stamp colours.

- One hue does every job. `--redbud` is the brand: the headline, the
  wordmark, links, the main button and the bands (`--block`). `--bloom`
  is a lighter Redbud for links and marks on dark ground. `--plum` is a
  near-black Redbud for the dark ground and the deep blocks (`--deep`).
  `--tint` is a pale Redbud. Use it rarely.
- Light theme: white `--paper`, cool grey `--paper-2`, near-black `--ink`.
- Dark theme: plum-black `--paper`, light `--ink`, `--bloom` links, and a
  lighter Redbud for `--block` (`#b51b92`), so white text on a band keeps
  AA contrast.
- Wide gamut: `@media (color-gamut: p3)` gives the Redbud tokens a more
  vivid `oklch()`, and `rec2020` with `dynamic-range: high` gives the
  widest. That is more colour, not more brightness.
- The four stamps are flat cells: `--works` green, `--partly` amber,
  `--bench` teal and `--absent` grey. Each has an `-ink` for the word on
  the cell and a `-text` for a word on paper. Each stamp also has its own
  pip (a full disc, a half disc, a stippled disc, a dotted ring), so the
  four stay apart without colour. Keep green cells off a Redbud band: the
  hero film's stamps go white there, and the count band is plum.

The mark is a trail: three linked nodes that draw a V. Two items are
tied together through a third, the way Vannevar Bush's memex tied one
record to the next. It is `src/components/Mark.astro`, in `--mark`
(Redbud by day, bloom at night), and `public/favicon.svg`, white on a
Redbud square. `Trail.astro` draws the same idea long, above the
footer. After a change to the favicon, run `npm run og`: it draws the
PNG icons and `favicon.ico` from `favicon.svg`.

Type is one family: Archivo, a variable font (weight 100 to 900, width 62
to 125%), cut to Latin as woff2 with its OFL licence in
`public/fonts/archivo/`. Headlines are weight 900 at 125% width. Code uses
the reader's system monospace face. Labels, table headers and buttons are
in sentence case: the first letter up.

Motion is CSS only, with each transition named, and there is none under
`prefers-reduced-motion`.

Sound: `/foley.js` is the one other script. It loads with `defer`, only
on `/as-we-may-think` in a full build (`ESSAY_TEXT=full`), where the
LIFE pages have notes to open. It makes a microfiche reader's sounds
with Web Audio from noise and a sine (no recordings, so no licence): a
film carrier that slides and lands when a note opens, a lever's two
clicks when it closes, each under half a second and quiet. It plays only
after a reader's own press or key, never on load, and is silent under
`prefers-reduced-motion` and while the page's mute button is pressed
(localStorage `foley`, read and written in try/catch). The button is
`hidden` in the markup and the script shows it, so a reader without the
script sees no control for a sound that cannot play. The script also
scrolls an opened ad note into view when the ad's top was above the
screen, and closes a note on Escape. CSP needs no change: `script-src
'self'` covers it, and Web Audio fetches nothing. `/theme.js` also starts and pauses the film
loops while they are on screen (none under reduced motion) and closes the
phone menu on Escape. A browser that refuses to start a muted film
leaves it stopped, so the first press on its button plays it.

Share cards: `npm run og` draws them in the same system
(`scripts/og.lina`): the wordmark and the mark in white on a Redbud
block, the page's h1, and the page's own drawing beside it. The script
shrinks a headline until it fits and until no line above the last holds
one short word alone. Run it after a change to a page title, the name,
the mark or the palette. `Head.astro` reads the theme colour from the
tokens.

Every page chooses its own iconography: its link card shows the page
(its question, its hook, a picture drawn from its own figures), and
the platform never eats the page's identity. A new page does not ship
with a borrowed card (`cardOf` to another page) or the front page's
card. A page that draws its own card passes `image="/<page>/card.png"`
(a 1200 × 630 PNG) to `Base`; `Head.astro` then puts it in `og:image`,
`twitter:image` and the JSON-LD. Templates give each page this slot.
`/exotic-4` is the first: `scripts/exotic-4-card.mjs` and `.typ` draw
its card from the page's own code with typst, no browser needed. See
`host/web/lessons/devlog-exotic-4-card-2026-12-05.memex`.
