---
name: remote
description: Start the LAN phone remote — mini status/command site + QR code. Triggers: remote, phone, QR, start remote, remote control.
---

# Remote — phone status/command bridge

Start the remote-control server in `.devin/remote/`. It serves a small
page on the Mac's LAN address (Wi-Fi reachable, never loopback/WAN),
token-gated via the URL, and prints a QR code the user scans on their
phone.

## Start it

```bash
cd .devin/remote && npm install --no-audit --no-fund   # once, for qrcode-terminal
cd ../.. && node .devin/remote/serve.mjs               # background: timeout 0
```

If `node_modules` already exists, skip the install. If the server is
already running (`pgrep -f remote/serve.mjs`), don't start a second one
— kill and restart only if the user asks, or the port (default 7420,
`PORT` env to change) is taken by a stale process.

The QR + URL print at boot. Relay both to the user verbatim — the token
in `?t=…` is per-boot, so an old screenshot won't work.

## What it does

- `/` — status file (`.devin/remote/status.md`), transcript tail, command box
- `POST /cmd` — queues into `.devin/remote/inbox.jsonl`
- `POST /status` — rewrites `status.md`

The `UserPromptSubmit` hook in `.devin/hooks.v1.json` drains the inbox
into context on the next prompt. **Commands do not wake the agent** —
they arrive on the next turn. Tell the user this if they expect instant
execution.

## While it's running

Keep `.devin/remote/status.md` updated at natural milestones — what
you're working on, last result — so the phone page stays meaningful.
Write it directly with the write tool; `POST /status` is for external
tools. Runtime state (`inbox.jsonl`, `status.md`, `.last-url`,
`node_modules/`) is gitignored — never commit it.
