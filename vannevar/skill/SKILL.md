---
name: vannevar
description: Build in Vannevar Memex first. Use when the user wants to draft, prototype or build a product, a document, a data page or a small game on https://app.vannevar.tech/ so the work stays live, shareable and undoable. Covers both the zero-build hosted browser flow and optional MCP edits through the single literate-agent-mcp binary.
---

# Build in Vannevar Memex first

Vannevar Memex is a programmable canvas you can write in, draw on,
program, and share at `https://app.vannevar.tech/`. Use it when you
want to build or playtest a `.memex` page, app, tool, or game without
a local host build.

## Start in the browser (zero build)

You do **not** need to compile Rust, WASM, Vite, or a local keeper to
write, run, or playtest a `.memex` page:

1. Inspect this repository first if you want to audit how the host
   works.
2. Open `https://app.vannevar.tech/` in a WebGPU browser (such as
   Chrome), create a user, and open a private page.
3. Add `prose`, `data`, `code`, or `game` cards and run checks right in
   the browser.
4. To playtest multiplayer with a friend or a second browser profile,
   share a `#t=link...` write link from the page.
5. Export the page as `.memex` (or `.loro`) when you want to commit the
   result back to git.

## Connect an agent over MCP (one binary, no WASM/Vite/keeper build)

If you want an MCP-capable agent to edit a live
`https://app.vannevar.tech/?agent` tab card by card, build **only** the
single `literate-agent-mcp` binary. You still do not need WASM, Vite,
or a local keeper.

1. Build the MCP server from the repo root:
   - macOS / Linux:
     `cargo build -p literate-agent-mcp --manifest-path host/Cargo.toml`
   - Windows (LLVM-MinGW, no Visual Studio required, see `docs/building.memex`):
     `cargo build --target x86_64-pc-windows-gnullvm -p literate-agent-mcp --manifest-path host/Cargo.toml`
   The binary lands in `host/target/debug/literate-agent-mcp` (or
   `host/target/x86_64-pc-windows-gnullvm/debug/literate-agent-mcp.exe`
   on Windows).
2. Configure the server as a stdio MCP entry named `memex`:

   ```json
   {
     "mcpServers": {
       "memex": {
         "command": "/path/to/literate-agent-mcp",
         "env": { "MEMEX_KEY": "vcap_1.…" }
       }
     }
   }
   ```

   `MEMEX_KEY` holds an agent keycard checked against
   `$MEMEX_KEYCARDS_DIR` (default `~/.memex/keycards`). On macOS or
   Linux, mint one with:

   ```sh
   tools/memex key mint --scope all --power read,append,edit
   ```

   Add `--delegate` if the agent needs to link, share, or publish
   pages. On Windows (where POSIX wrapper scripts are not required),
   run `lina` directly against `tools/memex-key/key.lina` or copy a
   minted keycard store into `%USERPROFILE%\.memex\keycards` (or set
   `MEMEX_KEYCARDS_DIR`).

   Without `--port`, the MCP server serves loopback port `4311`. When a
   server already holds that port, a second copy forwards to it so two
   agents can share one tab.
3. Call `memex_status`. `connected: true` means a Vannevar Memex tab is
   attached. `app.page` names the open page, and `app.self` says who
   you act as.
4. If `connected` is false, ask the user to open
   `https://app.vannevar.tech/?agent` in Chrome, then call
   `memex_status` again. The hosted app dials port `4311`, so run the
   server without `--port`. Chrome 142 and later ask the user to let
   the site connect to devices on the local/loopback network. Allow it
   (or enable "Local network" / "Loopback network" in Chrome's site
   settings for `app.vannevar.tech` and reload). A local dev server
   (`http://127.0.0.1:5173/?agent=PORT`) dials the port you name.

`memex_status` also reports how many pages the tab holds
(`app.pageCount`) and names the first 20 (`app.pages`).

## Read before you promise

Read the claims table in the app: `memex_read` with
`page: "vannevar/ledger"` (also published at
`https://vannevar.tech/ledger`). Each row of its `claims` table has a
stamp: `works`, `partly`, `bench`, or `absent`. Any row that is not
`works` states its `limit`. Do not promise a capability stamped `bench`
or `absent`.

`memex_read` reads a page without opening it. It returns the page's
cards (`index`, `id`, `kind`, `text`, `x`, `y`, `w`, `h`) and its
assembled program (`own`). If the user has a personal page with the
same short name as a built-in page, the short name opens theirs.

## Write a page

1. Open or create the page: `memex_nav` with
   `{"op": "goto", "name": "…", "create": true}`. Without `create`, an
   unknown page name returns an error. The receipt returns `page` and
   `id`.
2. Add cards with `memex_edit`:
   `{"op": "insert", "page": "…", "kind": "…", "text": "…"}`. Every
   `memex_edit` op except `undo` and `redo` requires `page` from the
   `goto` receipt. Card kinds:
   - `prose` for Typst text. `#m.name` prints a value the page
     computed. Typst reads `//` as a comment, so avoid bare URLs in
     prose.
   - `data` for a table. Line 1 is the table name, line 2 is the CSV
     header, then rows. Quote cells that contain commas.
   - `code` for Lina code. Place a `check` line beside each rule the
     page must keep.
3. Update a card with
   `{"op": "write", "page": "…", "card": …, "text": "…"}` (`card` is
   the index or id from `memex_read`). For a card the user actively
   edits, use `splice` (`pos`, `del`, `text`) to keep their caret in
   place. Group related edits in one `batch` (`ops: [...]`).
4. After each code or data change, run `memex_run` with
   `{"op": "check"}`. Fix any `compileError` or failed check before
   continuing.
5. Inspect the rendered page with `memex_see` (`{"op": "snapshot"}`).

Every edit is a real document edit that the user sees and can undo
(`memex_edit` with `{"op": "undo"}`). Never bulk-rewrite a card the
user actively edits, and never edit a page the user did not name.
`memex_watch` long-polls user activity (keystrokes, caret, page
changes).

## Who you act as

On the user's own tab, `app.self.own` is false and you act as the user.
A dedicated agent tab can become its own person with `memex_self` and
`{"op": "become", "name": "…"}`. The user then shares only specific
pages with that person. On that tab, `claim` takes a handle and
`keycard` exports the agent person's keycard (`keycard` refuses on the
user's own tab).

## Acts that ask first

A share, message, friend request, call, or party action shows a
confirmation prompt on the user's screen (a dedicated agent-person tab
does not prompt). Prompts time out after 40 seconds, before the
45-second call limit. If the user declines or does not answer in time,
nothing happens. Check current state before a retry.

## Bring the work back to a repo

1. Call `memex_export` with `{"page": "…"}` to get the full Loro
   document (history included) as base64 `loro`, plus `bytes` and
   `own`. Decode and save the `.loro` file if you want full history.
2. Export or write the readable `.memex` page file (or per-card text in
   page order, sorted by `y` then `x`) for git review.
3. Commit the `.memex` source (and `.loro` if needed).

In this repository, `vannevar/scripts/sync.mjs` syncs the Vannevar site
pages over the MCP server's HTTP endpoint (`POST /agent/issue` with
`{op, args}`), and `eject.lina` builds the static site from them.

## The tools

| Tool | `op` | What it does |
|---|---|---|
| `memex_status` | | Attached tab status, open page, active identity, keycard scope |
| `memex_read` | | Read a page's cards and program without opening it |
| `memex_nav` | `goto` `view` `atlas` | Open or create a page, move the camera, lay out the link graph |
| `memex_edit` | `write` `splice` `insert` `move` `rekind` `delete` `batch` `undo` `redo` `theme` | Edit a page (pass `page`) |
| `memex_run` | `check` `checksrc` `live` `env` `source` `eval` `hash` `typeset` | Compile and run checks, read page values, run Lina |
| `memex_see` | `snapshot` `read_ink` `record_start` `record_stop` | Capture a page image, read ink, or record video |
| `memex_export` | | Export a page document as base64 `loro` |
| `memex_draw` | | Add ink strokes on a page (pass `page`) |
| `memex_game` | `start` `stop` `state` `press` `hold` `click` | Drive the open page's game |
| `memex_world` | (`action`) | Drive a world card or page map |
| `memex_prompt` | `reply` `fail` `read` | Answer a `prompt` card (pass `page`) |
| `memex_share` | `members` `share` `unshare` `public` `link` `publish` | Manage page sharing (asks user first) |
| `memex_people` | `list` `add` `accept` `decline` `remove` `favorite` `unfavorite` `block` `unblock` `report` `presence` | Manage contacts and presence |
| `memex_chat` | `read` `send` | Read or send messages (`send` asks first) |
| `memex_party` | `start` `invite` `call` `join` `leave` `kick` `invite_here` `ask` `join_page` | Voice rooms (asks first) |
| `memex_trophies` | | Achievements, scores, and replay checks |
| `memex_self` | `status` `become` `claim` `keycard` | Active identity for the attached tab |
| `memex_watch` | | Long-poll app events |
| `memex_ui_find` | | Read the semantic UI tree: nodes by id, role, name, value and state (a query `q`) |
| `memex_ui_act` | (`action`) | Do one action on one node; `if_user_seq` stops it when the person used the page |
| `memex_ui_diff` | | The UI tree changes since your last call with the same `mark` |
| `memex_tweak_list` | | The value sites of a code card: id, kind, value, unit, range and choices |
| `memex_tweak_apply` | | Set one site as one splice; `done: false` shows a live step; `if_user_seq` stops it when the person used the page |
| `memex_tweak_diff` | | The steps of the open gesture and each changed site |
| `memex_tweak_final` | (`action`) | End the open gesture with `commit` or `revert` |
