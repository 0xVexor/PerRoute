#!/bin/sh
set -e

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
STATE_DIR="$HOME/.perroute-browser"
BIN_DIR="$STATE_DIR/bin"
EXT_DIR="$STATE_DIR/extension"
mkdir -p "$BIN_DIR"

if [ ! -f "$SCRIPT_DIR/perroute-cli" ]; then
  echo "Error: perroute-cli binary not found next to this script."
  exit 1
fi

PLIST_DIR="$HOME/Library/LaunchAgents"
PLIST_PATH="$PLIST_DIR/com.perroute.helper.plist"
mkdir -p "$PLIST_DIR"

launchctl bootout "gui/$(id -u)/com.perroute.helper" 2>/dev/null || true
pkill -f "$BIN_DIR/perroute-cli" 2>/dev/null || true
pkill -f "$BIN_DIR/xray" 2>/dev/null || true
sleep 0.3

cp "$SCRIPT_DIR/perroute-cli" "$BIN_DIR/perroute-cli"
chmod +x "$BIN_DIR/perroute-cli"
xattr -dr com.apple.quarantine "$BIN_DIR/perroute-cli" 2>/dev/null || true

if [ -f "$SCRIPT_DIR/xray" ]; then
  cp "$SCRIPT_DIR/xray" "$BIN_DIR/xray"
  chmod +x "$BIN_DIR/xray"
  xattr -dr com.apple.quarantine "$BIN_DIR/xray" 2>/dev/null || true
fi

for dat in geoip.dat geosite.dat; do
  if [ -f "$SCRIPT_DIR/$dat" ]; then
    cp "$SCRIPT_DIR/$dat" "$BIN_DIR/$dat"
  fi
done

if [ -d "$SCRIPT_DIR/extension" ]; then
  rm -rf "$EXT_DIR"
  cp -R "$SCRIPT_DIR/extension" "$EXT_DIR"
  xattr -dr com.apple.quarantine "$EXT_DIR" 2>/dev/null || true
  printf '%s' "$EXT_DIR" | pbcopy 2>/dev/null || true
fi

"$BIN_DIR/perroute-cli" install-browser-host

# Zero-admin Login Startup (macOS LaunchAgent)
if [ -x "$BIN_DIR/xray" ]; then
  CORE_ARGS="    <string>--core</string>
    <string>$BIN_DIR/xray</string>"
else
  CORE_ARGS=""
fi

cat > "$PLIST_PATH" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>com.perroute.helper</string>
  <key>ProgramArguments</key>
  <array>
    <string>$BIN_DIR/perroute-cli</string>
    <string>browser-daemon</string>
$CORE_ARGS
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>StandardOutPath</key>
  <string>$STATE_DIR/daemon.log</string>
  <key>StandardErrorPath</key>
  <string>$STATE_DIR/daemon.log</string>
</dict>
</plist>
EOF

plutil -lint "$PLIST_PATH" >/dev/null

if ! (launchctl bootstrap "gui/$(id -u)" "$PLIST_PATH" 2>/dev/null || launchctl load -w "$PLIST_PATH" 2>/dev/null); then
  if [ -x "$BIN_DIR/xray" ]; then
    nohup "$BIN_DIR/perroute-cli" browser-daemon --core "$BIN_DIR/xray" > "$STATE_DIR/daemon.log" 2>&1 < /dev/null &
  else
    nohup "$BIN_DIR/perroute-cli" browser-daemon > "$STATE_DIR/daemon.log" 2>&1 < /dev/null &
  fi
fi

if [ -f "$SCRIPT_DIR/setup-guide.html" ] && [ -d "$EXT_DIR" ]; then
  GUIDE_URL="$(printf 'file://%s/setup-guide.html?os=mac&extPath=%s' "$SCRIPT_DIR" "$EXT_DIR" | sed 's/ /%20/g')"
  open "$GUIDE_URL" 2>/dev/null || true
fi

echo ""
echo "PerRoute Helper installed and running (no Admin required)!"
if [ -d "$EXT_DIR" ]; then
  echo "Extension folder copied to clipboard: $EXT_DIR"
  echo "In Chrome open chrome://extensions -> Developer mode -> Load unpacked -> Cmd+Shift+G -> Cmd+V"
fi
