#!/bin/sh
# Install or replace the user launchd software-factory service.
# Reversible removal:
#   launchctl bootout gui/$UID/family.nina.switchboard-factory
#   rm ~/Library/LaunchAgents/family.nina.switchboard-factory.plist
set -eu
label=family.nina.switchboard-factory
root="$HOME/lib/nina-switchboard-factory"
conf="$HOME/.config/nina-switchboard"
state="$HOME/Library/Application Support/nina-switchboard-factory"
logs="$HOME/Library/Logs"
plist="$HOME/Library/LaunchAgents/$label.plist"
token="$conf/worker-token"
src=${1:-}
mkdir -p "$root" "$conf" "$state/inbox" "$logs" "$HOME/Library/LaunchAgents"
chmod 700 "$conf" "$state"
for f in switchboard-worker.lina switchboard-worker-client.lina swfactory-orca-dispatch.sh swfactory-direct-dispatch.sh swfactory-direct-dispatch.lina switchboard-factory-service.py; do
    install -m 0755 "tools/$f" "$root/$f"
done
worktree=${SWFACTORY_WORKTREE:-$HOME/orca/workspaces/movsoft/swfactory}
if [ -d "$worktree/.devin" ] && [ ! -f "$worktree/.devin/config.local.json" ]; then
    cat > "$worktree/.devin/config.local.json" <<'EOF'
{
  "permissions": {
    "allow": ["Write(**)"],
    "deny": ["Write(.env*)", "Write(**/.env*)"]
  }
}
EOF
fi
if [ ! -f "$token" ]; then
    if [ -z "$src" ]; then src="$(pwd)/.scratch/switchboard/worker-token"; fi
    if [ ! -f "$src" ]; then echo "missing worker token; pass its local file as argument" >&2; exit 2; fi
    install -m 0600 "$src" "$token"
fi
py=$(command -v python3)
cat > "$plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>$label</string>
  <key>ProgramArguments</key><array>
    <string>$py</string>
    <string>$root/switchboard-factory-service.py</string>
  </array>
  <key>WorkingDirectory</key><string>$root</string>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>ThrottleInterval</key><integer>10</integer>
  <key>ProcessType</key><string>Background</string>
  <key>StandardOutPath</key><string>$logs/nina-switchboard-factory.out.log</string>
  <key>StandardErrorPath</key><string>$logs/nina-switchboard-factory.err.log</string>
</dict></plist>
EOF
plutil -lint "$plist" >/dev/null
launchctl bootout "gui/$(id -u)/$label" 2>/dev/null || true
i=0
while launchctl print "gui/$(id -u)/$label" >/dev/null 2>&1 && [ "$i" -lt 40 ]; do
    sleep 0.25
    i=$((i+1))
done
launchctl bootstrap "gui/$(id -u)" "$plist"
launchctl kickstart -k "gui/$(id -u)/$label"
echo "installed $label"
echo "inspect: launchctl print gui/$(id -u)/$label"
echo "logs: $logs/nina-switchboard-factory.out.log and .err.log"
