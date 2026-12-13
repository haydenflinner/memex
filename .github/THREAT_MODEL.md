# Vannevar and Memex security threat model

## Purpose and project security role

Use this model to decide if a report shows a security failure, a missing
test, or a hardening opportunity. It applies to researchers, contributors,
and automated agents.

Memex pages combine documents, data, and programs in Lina. A reader can
open a page from someone else. **Permission to edit a page gives the author
no general right to act as the reader.** Follow that rule across imports,
rendering, sync, and local services.

| Surface | Security role |
| --- | --- |
| `vannevar.tech` | Static site. Treat published files as public. |
| `app.vannevar.tech` | Browser editor. Holds local state, runs cards, and opens sealed data. |
| Quick and the Mac editor | Display web content in a native window. Native actions use the local user's authority. |
| `tools/memex` and `tools/lina` | Run local tasks and Lina programs with the caller's permissions. |
| Local bridge and `memex-job` | Give authorized clients access to local data or computation. |
| Keeper and relay | Store or carry sync traffic between devices. Clients must protect sealed content even from the operator. |
| Optional DataFusion and DICE cluster | Distribute queries, data, or commands to nodes the operator selects. |

## Protected assets and security goals

- Keep device signing keys, identity secrets, page keys, and keycard roots
  secret. Protect bearer links, keycards, and local service tokens like passwords.
- Keep sealed pages and friends' ink confidential. Check the author and
  their authority before you accept a change. Keep private ink on the device.
- Limit file access to the user's grant. Preserve unrelated files and
  concurrent edits.
- Keep page code inside its declared and granted effects. Protect the app
  origin, other pages, and native services from content the reader opens.
- Preserve memory safety and bound resource use when the host processes untrusted
  input in native code and WebAssembly (WASM).
- Keep private repository content, credentials, and local data out of public
  builds, logs, exports, and flight recorder fixtures.

## Trust boundaries

### Page and card execution

Treat every shared `.memex` page, `.lina` module, and embedded card as
untrusted, even when a known collaborator signed the update.

- **Imports.** The CLI resolves `use "./lib"` relative to the including
  file in `lina/crates/solve/src/file_uses.rs`. The web editor resolves
  `use "page:lib"` through `host/web/memex/app/usepins.lina` and strips
  module checks. Record which source and revision the reader actually ran.
  A page name alone cannot authorize a local file read.
- **Effects.** The type and effect checker in `lina/crates/solve` rejects
  an inferred effect outside an explicit `needs {}` declaration. The host
  still controls which operations the bytecode VM can call. Check the
  actual host bindings in the affected native or WASM build.
- **Open cards.** `host/web/memex/cardqi.lina` defines `IRenderTree@1`.
  `host/web/memex/app/rendertree.lina` selects a host adapter or a tree
  from the page. `host/web/src/RenderTree.svelte` interpolates ordinary
  text, uses raw markup for SVG, and binds link destinations. Treat these
  as separate inputs. A page must never get script privileges in the
  app origin through a rendered face.
- **Prose and math.** The Typst world in `host/typeset/src/lib.rs` supplies
  one source and looks up files in a supplied map. Markup must have no
  access to unrelated host files.
- **Embeds.** `host/web/src/EmbedNode.svelte` shows a read-only projection.
  `host/web/memex/ui/embednode.svelte.lina` isolates input events and
  uses a `MountScope` for teardown. Both pages share a browser origin.
  A child must never redirect an edit to its parent or keep the
  parent's authority after unmount.

### Identity, sealed pages, and sync

Assume a relay or Keeper can see traffic metadata, delay delivery,
drop updates, or serve old bytes. A storage operator must be unable to
read sealed payloads or forge accepted edits. Delivery and freshness are
separate concerns.

- `host/seal/src/roster.rs` defines membership and roles.
  `host/seal/src/envelope.rs` binds a device signature to a page write
  encrypted with AES-256-GCM under an epoch key. Check the roster state
  for that write. Older work can stay valid after a writer loses access.
- `host/keeper/src/lib.rs` checks reads and calls `roster::authorize`
  for writes. `host/keeper/src/sealedlog.rs` persists envelopes.
  Distinguish a server access check from a client's ability to decrypt.
- Identify the crypto path in use. `host/seal/src/boxkey.rs` wraps keys
  with X25519. The hybrid path in `host/seal/src/pqhybrid.rs` combines
  X25519 with ML-KEM-768 and requires both Ed25519 and ML-DSA-65
  signatures. Do not assume every page uses the hybrid path.
- `host/web/memex/app/share.lina` handles link tickets.
  `host/web/memex/app/join.lina` records guest state in `acl.guest`.
  Compare the link's rights with the operation the recipient can complete.
  A disabled button alone cannot enforce an access control list (ACL).
- `host/web/memex/app/navigate.svelte.lina` defaults the pen to private
  on a locked page under `app.anno.default-private`.
  `host/web/memex/annotate.lina` keeps ink separate from page edits.
  Private ink skips publication. Friends' ink uses the social page key.
  Public ink travels in plaintext. A signature authenticates the author
  in either shared mode.

### Native windows and local files

Quick opens the editor in a `WKWebView` in `host/quick/src/memexwin.rs`.
The source can be local or hosted. Record the URL that loaded after
any fallback. Opening content gives it no implicit native permissions.

Apply the following requirements to builds that offer project folders or
Finder support. Check that the feature exists in the reported build first.

- In a Mac host such as `Memex.app`, accept privileged messages only from
  the trusted origin in the main frame. Limit an `NSOpenPanel` grant to
  the selected resource. Opening a `.memex` file in Finder must give no
  access to sibling files.
- In Chrome, scope access to the handle returned by `showDirectoryPicker()`
  and its current permissions. A page path cannot grant access by itself.
- Keep each resolved path within the selected root. Exclude symlinks.
  Check for external changes before a save and use atomic replacement
  where supported. A complete write can still overwrite a newer edit.

### Loopback services and cluster nodes

Loopback identifies a destination. A hostile web origin can still try
to contact it.

- `host/web/memex/csp.lina` defines the Content Security Policy (CSP).
  It permits same-origin scripts, hashed boot code, and WASM compilation.
  It also permits network connections to selected loopback URLs and other hosts.
  Each service must authorize its own requests.
- The thin client function `gate` in `host/thin/src/httpd.rs` rejects requests with
  an Origin header and checks the Host header when present. It requires
  JSON for POST and a local token except for `GET /agent/health`.
  Quick talks to the thin client through `host/quick/src/bridge.rs`.
- `tools/memex-job/memex-job.lina` checks a supplied Origin against its
  configured policy. Clients may omit Origin. Health and preflight requests
  skip bearer authentication. Job submission requires the token and a
  trusted source hash or matching approval in the request. The authorized
  client can approve new code.
- `host/seal/src/keycard.rs` verifies the HMAC chain, parent links, scope,
  expiry, and revocations. `host/sqlite-repo/src/keycard_gate.rs` intersects
  keycard tables with the mount allowlist. SQLite enforces the resulting
  read restrictions through its authorizer and query-only mode.
- `tools/memex-cluster/spread.lina` runs work locally or over SSH.
  `tools/memex-cluster/cluster-node.lina` executes coordinator commands
  as the node user. Trust the coordinator with that account and trust
  selected workers with the fragments and data they receive. Keep cluster
  traffic on a trusted network.

### Parsers, compiler, and resource limits

Parsers handle untrusted bytes before a program runs. Follow source through
`lina/crates/parse` and `lina/crates/compile`. Follow Loro snapshots
and updates through `host/page/src/lib.rs`. Even authorized writers can
supply malformed input.

The VM memory limit defaults to unlimited in `lina/crates/vm/src/mem.rs`.
`host/eval/src/lib.rs` sets memory and operation limits for specific
evaluation paths. Identify the active limit. VM fuel cannot bound all
compiler, renderer, or host allocations.

`host/streamtab/src/lib.rs` indexes CSV and TSV row groups.
`host/dfworker/src/sql.rs` selects formats including Parquet and Arrow.
`host/dfworker/src/distributed.rs` serves Arrow Flight and configures
memory and spill limits. Record the worker settings and measure peak
memory, disk, and CPU use against input size.

### Upstream dependencies

Loro, Typst, DataFusion, Arrow, and the Rust crypto crates process data
across these boundaries. Svelte, CodeMirror, Rapier, and Three.js run
inside the web application. Identify the dependency version, enabled
features, and Memex call site. Distinguish a library defect from an unsafe
choice of inputs or options in the caller.

## In-scope vulnerability classes

| Class | Example of a security failure |
| --- | --- |
| Cross-site scripting (XSS) or sandbox escape | Viewing another author's card runs script in the editor origin or performs a denied effect. |
| Sealing or access control | A reader can forge a new write, a revoked keycard still reads a table, or a stranger decrypts friends' ink. |
| File or native bridge access | An embedded frame invokes a privileged action or a save replaces a file outside the selected folder. |
| Cross-site request forgery or unauthorized jobs | An unrelated origin starts a local job or reads protected bridge data without a grant. |
| Memory safety or denial of service | A small shared document causes memory corruption, persistent failure on open, or disproportionate resource use in a victim's process. |
| Disclosure | A public bundle contains private source, or a diagnostic export includes a usable token. |

## Known limitations and open work

These entries in `host/web/lessons/todo.memex` describe existing limits.
Check the affected revision. Report a new path, wider impact, or regression
even when it touches one of these entries.

| Tracked entry | Current consequence |
| --- | --- |
| `group roster is plaintext` | Group call heartbeats expose device IDs and caller names to channel listeners. |
| `bridge accepts MEMEX_KEY` and `one root secret per person` | General bridge support is pending. Browser and CLI roots and revocation lists are separate. |
| `guard type-check in the browser` and `guards are not enforced` | Browser lint checks text. The SQLite gate refuses guarded keys because it cannot run the guard. |
| `homework is link-public` | Anyone with the student's copy link can read it. The intended narrower audience is the teaching assistant. |
| `a node runs any command` | Cluster nodes lack a command allowlist. Joining delegates command execution to the coordinator. |
| `join ticket is not a Keycard signature` | Join tickets use a shared-secret HMAC. They do not establish an independent owner signature. |
| `redaction is strict` | The flight recorder can mask ordinary code values. Actual disclosure of a secret is a separate finding. |

Review fixture contents before you share them. The redactor in
`host/web/memex/flightrecorder.lina` recognizes patterns. It cannot
decide which ordinary text the user considers private.

## Out of scope or usually non-vulnerabilities

- Physical access, CPU flaws, or an already compromised operating system,
  browser, root account, or trusted build environment.
- Actions the user explicitly permits when they run a local program with
  `lina run` or assign work to their own SSH cluster.
- Self-XSS confined to an author's unsaved local script, with no other
  principal or privilege involved.
- Access to public data or copies of plaintext a person received while
  authorized. Revocation cannot erase another person's copy.
- A source pattern, dependency advisory, or scanner warning without a
  reachable case. Classify it as a lead until the impact is clear.
- A duplicate of a tracked limitation with no additional impact.

## Component and platform priority

Use the highest affected tier. Rank actual impact separately. A parser
bug that compromises the editor deserves the editor's priority.

| Tier | Review first |
| --- | --- |
| 1 | `host/seal`, the `host/web` browser sandbox, RenderTree and Typst, `host/keeper` authentication and ACLs, the Mac native bridge, and the SQLite keycard gate |
| 2 | Lina compiler, VM and WASM paths, `host/dfworker`, and `tools/memex-job` |
| 3 | Experimental cluster modes, local development tools, and test fixtures |

## Report quality requirements

Use an isolated local setup with test identities and synthetic data.
Include a minimal input, exact steps, expected behavior, observed result,
and sanitized evidence. Keep live keys, invite links, private pages, and
raw recordings out of reports.

### Triage checklist for researchers and agents

1. Which revision, platform, browser or runtime, and build options reproduce it?
2. Which tier and trust boundary apply? Is the feature on by default?
3. Who controls the input? What credentials, prior access, and user actions
   does the case require?
4. Which entry point accepts the input? Trace it to the operation that
   violates a specific security goal.
5. Can a fresh profile or isolated worker reproduce it with the supplied
   steps? Include a control case that respects the boundary.
6. What changed for another user, page, process, or origin? Show the
   smallest observable effect with test data.
7. Which evidence supports the claim? Include a sanitized trace, a failed
   authorization check, a memory diagnostic, or resource measurements.
8. Does the issue match a tracked issue or an upstream advisory? State what
   the current build adds to the known impact.
9. Is this a confirmed vulnerability, a hardening request, a missing test, or
   an unresolved lead? List assumptions and any steps you could not confirm.
