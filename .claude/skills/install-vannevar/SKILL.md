---
name: install-vannevar
description: "Install, set up, and onboard a human and their AI agent into Vannevar / Nina — one local-first programmable platform to develop, play, communicate, test, deploy, and socialize in. Use when a user wants to install Vannevar or Nina, explore what the platform offers, connect their machine or cluster, or pair a human presence with an explicitly-labelled bot presence guarded by a human-owned E-Stop and cryptographic key revocation."
---

# Install Vannevar / Nina

**Vannevar** is the app; **Nina** is the programmable, local-first page platform underneath it; **Mimas** is the typed language that runs live on every page. Instead of gluing together ten siloed tools (IDE, notebook, chat, voice call, issue tracker, CI, static site host, notes, email, spreadsheets), everything you do lives in **one unified, encrypted, forkable space** of live pages and cards.

---

## What lives in this one platform

- **Develop in it.** Write live Mimas on the same sheet as prose, tables, and figures — with checked physical units (`10px`, `2.5s`), first-class `%` ratios, PEP 750 `t"..."` template literals and typed safe notations (`html"..."`, `sql"..."`), inline value chips, and instant reflection (`fields!`, `variants!`, `tyro-kit`). Over 537 of Nina's own editor/UI modules (`*.gen.ts`, `*.gen.svelte`) eject from `.lina` sources in ~1.4 s via `tools/tsgen`, so you can fork your own flavor of Nina, evolve generations with a permanent hash-chained origin trail (`tools/nina ledger`), and rebase or cherry-pick vanilla Nina without a Firefox-scale toolchain.
- **Play in it.** Every page is an infinite 2D canvas with interactive `Img` scenes, physics (`rapier2d`), shaders, musical patterns (`pat"..."`), 3D scans, ink strokes, and lockstep multiplayer games — editable while running.
- **Communicate in it.** End-to-end encrypted Loro CRDT pages, circles, real-time presence (`vannevar-presence`), native WebRTC voice/video calls, optional answering-machine bot presence (`bot: true`), and spam-proof Cloudflare Mail over Switchboard using single-use linear email stamps (`mail-stamp-kit.lina`).
- **Test in it.** Every claim is an executable inline `check` pill with live inspectable chips. Run headless page checks in ~1 s with no browser (`tools/nina page check FILE.memex`), write browser tests as Nina scenes (`tools/nina scene`), and run content-addressed verification (`tools/nina verify --auto`) that skips unchanged targets in milliseconds and automatically rolls back broken self-edits via APFS CoW (`tools/nina promote` / `rollback`).
- **Deploy in it.** Project plain cards directly into auto-escaped static websites (`site-kit.lina`), run native jobs from inside a page (`tools/memex-job`), import local files or datasets into live overview pages with an agent prompt (`tools/nina import <files> --prompt "..."`), register lazy object-storage or SQL repositories with live catalog probes (`tools/nina source add|probe`), replace Airflow/Jenkins with declarative cluster crons (`tools/nina cron list|due|run`), share emulator/builder pools as Device-as-Page cards (`device-pool.memex`), and connect multiple devices (laptop, personal NixOS server, phone) into one content-addressed build circle (`tools/nina workers`, `tools/nina cache-sync`).
- **Socialize in it.** Zero-signup cryptographic identity (offline root keycard + per-device keys + MLS forward secrecy), Send-a-Page with explicit audience lines and guest terms, circles, communities, and live contributor attribution trails across code, citations, data, and compute.

---

## Agent Onboarding Protocol

Follow these steps in order when installing and connecting Vannevar / Nina on behalf of your human. **Never skip Step 2 or Step 4.**

### Step 1: Bootstrap and verify the local environment

From the repository checkout:

```sh
./setup-worktree.sh          # submodules, node_modules, CoW wasm packages
tools/doctor                 # verify wasm freshness, disk, RAM, submodules
tools/nina self-check        # verify 49 tasks, 19 build targets, stamp parity
tools/nina workers           # probe local + configured cluster nodes (e.g. big-vps)
```

Start the local devnet (attached to the shared `~/.devnet-hub` so pages outlive browser profiles; never run bare Vite for persistent work):

```sh
cd host/web && npm run dev
```

Confirm the app boots and open the orientation pages:
- `tools/memex-cli.memex` — live task catalog, build graph, and worker table
- `host/web/lessons/selfhost-workbench.memex` — closed-loop promote & permanent Gen 0 origin trail
- `host/web/lessons/device-pool.memex` — devices as pages & contributor attribution chains
- `guide/nina-harness` (`host/web/lessons/harness/*.memex`) — full agent harness guide and honest capability matrix

### Step 2: Establish the HUMAN presence first (root authority)

The human MUST be the root owner of the identity and workspace:

1. Guide the human to open Vannevar in their browser (or desktop/mobile shell) and mint their **Person** (`model.person`): this creates their personal device key and their **offline root keycard**.
2. Have the human store their root keycard safely (password manager / printed backup).
3. **Hard invariant:** The installing agent MUST NEVER copy, store, or hold the human's root keycard in bot config, logs, env files, or scripts. The human alone retains keycard authority to add or permanently revoke devices (`sec.bot.estop`).

### Step 3: Establish the BOT presence with a cryptographically stamped key

Do **not** rely on the bot to voluntarily self-report at runtime. Bot identity is stamped directly into the signed roster op from day one (`sec.bot.key-stamp`):

1. **Choose the cryptographic bot identity (never share or clone the human's device secret or MLS group state — `mls.device-per-member`):**
   - **Recommended — Controlled Bot Person (`kr.new_bot_person(name, humanPersonId, now)` / `session.createBotPerson(name, humanPersonId)`):** stamps `bot: true` and `controller: humanPersonId` immutably into genesis (`Body::Person`). The bot gets its own scoped page/circle permissions without seeing your private bookshelf, every peer derives the 🤖 badge directly from the verified roster, and any human device of `controller` can unilaterally kill the bot in one op (`session.killBot(botPersonId)` → `Body::Delete`).
   - **Paired Bot Device (`session.pairBotTicket()` or `kr.add_device(botDeviceId, name, true, now)`):** stamps `bot: true` onto the pairing link (`Body::AddLink`) and device enrollment (`Body::AddDevice`). Roster verification refuses any attempt to redeem a bot pairing link with `bot: false` or for a bot device to mint a `bot: false` (human) device or pairing link. The operator still controls what the bot is granted — the protocol enforces honest cryptographic attribution, not hardcoded capability bans.
2. **Unforgeable presence:** Receivers (`hub.onPresence`, `social.onBeacon`, `SocialPanel`, `PeoplePanel`) derive `bot: true` directly from `kr.is_bot(person, device)` on the verified roster. Even if a compromised bot calls `Presence.setBot(false)` or strips the runtime cursor field, peers still render 🤖 from the signed key record.
3. Pair the bot only onto the pages/circles the human explicitly grants, using narrowed grants, rate-limited licenses, or linear single-use stamps (`mail-stamp-kit.lina`, `switchboard.narrow`).
4. Verify the agent bridge and announce both presences on `vannevar-presence`:

```sh
tools/memex-herald say --text "Vannevar installed; human root ready and bot key stamped under E-Stop" --from <agent-name> --mood working
tools/memex-herald list
```

### Step 4: Wire and prove the Human E-Stop (Kill Switch & Key Revocation)

**Before enabling any autonomous loop, `memex-job`, or answering-machine presence, demonstrate the E-Stop to the human and verify it fails closed.**

The E-Stop has three layers:

1. **Instant fail-closed local halt (`tools/nina estop`):**
   ```sh
   # Halt all autonomous bot jobs/promotions and signal running memex-job daemons:
   tools/nina estop --reason "human off-switch" --revoke-device <bot-device-id>

   # Check latch status (exits 1 when armed so bot wrappers refuse to start):
   tools/nina estop --status
   ```
   - Writes an immutable latch at `~/.cache/nina-build/ESTOP.json`.
   - Logs an `estop` entry into the permanent hash-chained `origin-ledger.jsonl`.
   - Sends `SIGTERM` to local `memex-job.lina` serve daemons and posts a red `E-STOP ARMED` state card to `vannevar-presence`.
   - Every autonomous job (`tools/memex-job/jobs/nina-selfhost.lina`) and `tools/nina promote` checks `tools/nina estop --status` and **refuses to run** while armed.

2. **Permanent cryptographic key revocation (human controller / keycard authority):**
   - **Controlled bot person:** any human device of the human `controller` calls `session.killBot(botPersonId)` (`kr.kill_bot(botPersonId, now)` → `Body::Delete {}`). The keeper and all peers immediately reject every live op and envelope from the bot's devices (`person revoked`) without needing the bot's keycard or box secrets.
   - **Paired bot device:** the human revokes the bot's `bot: true` device key from *Settings → Devices → Remove `🤖 <bot-device-id>`* (invokes `kr.remove_device(device, now)` and rotates keys / heals MLS group trees so the revoked key can never decrypt or post again).
   - **Invites / links:** revoke any shared invite links with `revokeLinkWithRedeemers`, and mark any issued bot `License` / `linear-stamp` revoked in the ledger.
   - Revoking the bot NEVER affects the human's own devices or access to any page.

3. **Human-only re-arm:**
   - The bot MUST NEVER clear the E-Stop latch on its own. Only the human runs:
     ```sh
     tools/nina estop --clear --reason "human verified safe to resume"
     ```
   - If the bot's key was revoked in step 2, mint a brand-new bot device key rather than reusing the revoked one.

### Step 5: Hand off the live controls to the human

When setup is complete, report back to the human with:
1. Confirmation that `tools/doctor`, `tools/nina self-check`, and `tools/nina workers` passed.
2. The human's live Vannevar URL and the bot's distinct device ID + presence name.
3. The exact one-line E-Stop command (`tools/nina estop --revoke-device <bot-device-id>`) and where to click *Settings → Devices → Remove* for immediate cryptographic revocation.
4. Verification that `tools/nina estop` → `tools/nina estop --status` (armed, exit 1) → `tools/nina estop --clear` was tested cleanly before handing over the session.
