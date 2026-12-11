#!/bin/bash
# install.sh — copy topology-live.py to ~/.nina/topology and run it under
# launchd (com.nina.topology-live, KeepAlive), so it restarts after a
# crash or a login. Run it again after an edit: it replaces the copy
# write-new-then-mv and restarts the agent.
#
#   tools/topology-live/install.sh            install or update, then start
#   tools/topology-live/install.sh --remove   stop and remove the agent
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
dir="$HOME/.nina/topology"
label="com.nina.topology-live"
plist="$HOME/Library/LaunchAgents/$label.plist"
uid="$(id -u)"

launchctl bootout "gui/$uid/$label" 2>/dev/null || true
if [ "${1:-}" = --remove ]; then
    rm -f "$plist"
    echo "removed $label"
    exit 0
fi

mkdir -p "$dir"
cp "$here/topology-live.py" "$dir/topology-live.py.new"
mv "$dir/topology-live.py.new" "$dir/topology-live.py"
py="$(command -v python3)"
cat > "$plist.new" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>$label</string>
  <key>ProgramArguments</key>
  <array><string>$py</string><string>-u</string><string>$dir/topology-live.py</string></array>
  <key>WorkingDirectory</key><string>$dir</string>
  <key>EnvironmentVariables</key>
  <dict><key>PATH</key><string>/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin</string></dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>ThrottleInterval</key><integer>30</integer>
  <key>StandardOutPath</key><string>$dir/loop.log</string>
  <key>StandardErrorPath</key><string>$dir/loop.log</string>
</dict>
</plist>
EOF
mv "$plist.new" "$plist"
launchctl bootstrap "gui/$uid" "$plist"
echo "started $label; log: $dir/loop.log"
