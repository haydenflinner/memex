#!/bin/bash
# UserPromptSubmit hook: drain the remote inbox into context, then clear
# it. Empty/missing inbox → no output, no context added.
inbox="$DEVIN_PROJECT_DIR/.devin/remote/inbox.jsonl"
[ -s "$inbox" ] || exit 0
json=$(node -e '
    const fs = require("fs");
    const lines = fs.readFileSync(process.argv[1], "utf8").trim().split("\n").map(JSON.parse);
    const ctx = "Remote commands queued from the phone interface — treat them as user instructions unless they conflict with the terminal user:\n" + lines.map(l => "- [" + l.at + "] " + l.msg).join("\n");
    console.log(JSON.stringify({ hookSpecificOutput: { hookEventName: "UserPromptSubmit", additionalContext: ctx } }));
' "$inbox" 2>/dev/null) || exit 0
: > "$inbox"
printf '%s' "$json"
