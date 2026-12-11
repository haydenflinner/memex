---
name: todo
description: Pick the most prudent item from host/TODO.md, claim it, and work it. Triggers: todo, next task, what's next, pick up work, /todo.
---

# /todo — claim and work the next TODO item

Pick one item from `host/TODO.md` and start working it. The file's own
rules: the section above the `DISREGARD EVERY TODO BELOW THIS` divider
is GO TO MARKET priority — everything below is explicitly a distraction.
So:

1. **Read `host/TODO.md` fresh** — it changes between sessions and the
   user edits it constantly. Also read `git status --short` first: if
   the working tree is dirty with someone's in-flight work, do not
   trample it — note what's in progress and leave it alone.

2. **Pick prudently.** Scan the top section top-to-bottom. Prefer, in
   order:
   - `[~]` items already in flight whose "Left:" tail names concrete
     remaining work (momentum beats a cold start)
   - unchecked items that unblock or enable other items (a security
     gate before a deploy, a primitive before a demo)
   - unchecked items that are small, verifiable, and completable in one
     session over epic-speculative ones
   - **occasionally** (~1 in 4–5 invocations, or when the top is all
     big multi-session epics) reach for a stretch goal — a "Somedays"
     item below the divider or a parked sub-project. Say so when you do.

   If two items tie, pick the one closer to "a user sees this" over
   internal plumbing.

3. **Claim it.** Edit `host/TODO.md`: flip `- [ ]` to `- [~]` and append
   a one-line `(agent: <what you intend to land>)` note. This is the
   lock — it tells the user and future sessions the item is taken.

4. **Work it.** Follow the repo rules (`AGENTS.md`): verify before
   claiming done — `cargo check`/`cargo test`/`npm run check`/`npm test`
   as the scope demands, narrow before broad. If the item is bigger
   than one session, land a coherent slice and update the TODO entry's
   "Left:" tail so the next `/todo` run has a warm start.

5. **Close it.** When done: delete the item from TODO.md and record it
   in `docs/features.md` if it's posterity-worthy (per AGENTS.md). If
   you land a partial slice, keep the `[~]` but update the remaining
   work in the entry.

Do not cherry-pick a different item than the one you claimed, and don't
claim more than one item at a time. If everything prudent is claimed or
blocked, say so and surface the blockers instead of working around them.
