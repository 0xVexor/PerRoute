#!/bin/sh
set -e

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
CLEAN_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
REPO_ROOT="$(cd "$CLEAN_ROOT/.." && pwd)"
APP_OUT="$CLEAN_ROOT/target/Egress.app"

export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --manifest-path "$CLEAN_ROOT/Cargo.toml" -p perroute-cli

rm -rf "$CLEAN_ROOT/target/PerRoute.app" 2>/dev/null || true
if [ -e "$APP_OUT" ]; then
  rm -rf "$APP_OUT" 2>/dev/null || mv "$APP_OUT" "$CLEAN_ROOT/target/.Egress.prev.$$"
fi
mkdir -p "$APP_OUT/Contents/MacOS" "$APP_OUT/Contents/Resources/desktop-app/ui" "$APP_OUT/Contents/Resources/browser-extension/src/icons"

swiftc -O \
  -framework AppKit \
  -framework WebKit \
  "$SCRIPT_DIR/PerRouteApp.swift" \
  -o "$APP_OUT/Contents/MacOS/Egress"

cp "$CLEAN_ROOT/target/release/perroute-cli" "$APP_OUT/Contents/MacOS/perroute-cli"
chmod +x "$APP_OUT/Contents/MacOS/Egress" "$APP_OUT/Contents/MacOS/perroute-cli"

if [ -x "$REPO_ROOT/tools/xray/macos-arm64/xray" ]; then
  cp "$REPO_ROOT/tools/xray/macos-arm64/xray" "$APP_OUT/Contents/MacOS/xray"
  chmod +x "$APP_OUT/Contents/MacOS/xray"
fi
if [ -x "$REPO_ROOT/tools/sing-box/sing-box" ]; then
  cp "$REPO_ROOT/tools/sing-box/sing-box" "$APP_OUT/Contents/MacOS/sing-box"
  chmod +x "$APP_OUT/Contents/MacOS/sing-box"
elif [ -x "/Applications/PerRoute.app/Contents/Library/Engines/sing-box" ]; then
  cp "/Applications/PerRoute.app/Contents/Library/Engines/sing-box" "$APP_OUT/Contents/MacOS/sing-box"
  chmod +x "$APP_OUT/Contents/MacOS/sing-box"
fi
for dat in geoip.dat geosite.dat; do
  if [ -f "$REPO_ROOT/tools/xray/macos-arm64/$dat" ]; then
    cp "$REPO_ROOT/tools/xray/macos-arm64/$dat" "$APP_OUT/Contents/Resources/$dat"
  fi
done

cp -R "$CLEAN_ROOT/desktop-app/ui/"* "$APP_OUT/Contents/Resources/desktop-app/ui/"
cp "$CLEAN_ROOT/browser-extension/src/icons/"*.png "$APP_OUT/Contents/Resources/browser-extension/src/icons/"
cp "$SCRIPT_DIR/Egress.icns" "$APP_OUT/Contents/Resources/Egress.icns"

cat > "$APP_OUT/Contents/Info.plist" << 'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDisplayName</key><string>Egress</string>
  <key>CFBundleExecutable</key><string>Egress</string>
  <key>CFBundleIconFile</key><string>Egress</string>
  <key>CFBundleIdentifier</key><string>dev.egress.desktop</string>
  <key>CFBundleName</key><string>Egress</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>beta-1.0</string>
  <key>CFBundleVersion</key><string>1.0.1</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
  <key>NSAppTransportSecurity</key>
  <dict>
    <key>NSAllowsLocalNetworking</key><true/>
  </dict>
</dict>
</plist>
EOF

xattr -dr com.apple.quarantine "$APP_OUT" 2>/dev/null || true

SIGN_ID="$(security find-identity -v -p codesigning 2>/dev/null | awk -F'"' '/Apple Development/{print $2; exit}')"
if [ -n "$SIGN_ID" ]; then
  for bin in "$APP_OUT/Contents/MacOS/xray" "$APP_OUT/Contents/MacOS/sing-box" "$APP_OUT/Contents/MacOS/perroute-cli"; do
    if [ -f "$bin" ]; then
      codesign --force --sign "$SIGN_ID" "$bin"
    fi
  done
  codesign --force --sign "$SIGN_ID" --identifier "dev.egress.desktop" "$APP_OUT"
  echo "Signed macOS bundle with -> $SIGN_ID"
else
  codesign --force --deep --sign - --identifier "dev.egress.desktop" "$APP_OUT"
  echo "Signed macOS bundle (ad-hoc)"
fi

if [ ! -x "$APP_OUT/Contents/MacOS/sing-box" ] || [ ! -x "$APP_OUT/Contents/MacOS/xray" ] || [ ! -x "$APP_OUT/Contents/MacOS/perroute-cli" ]; then
  echo "ERROR: Missing core engine binaries inside $APP_OUT/Contents/MacOS/" >&2
  exit 1
fi

mkdir -p "$CLEAN_ROOT/dist"
rm -f "$CLEAN_ROOT/dist/PerRoute-Desktop-macOS.zip" "$CLEAN_ROOT/dist/PerRoute-Installer-macOS.pkg" "$CLEAN_ROOT/dist/PerRoute-macOS.dmg"
rm -f "$CLEAN_ROOT/dist/Egress-Desktop-macOS.zip"
ditto -c -k --sequesterRsrc --keepParent "$APP_OUT" "$CLEAN_ROOT/dist/Egress-Desktop-macOS.zip"

# Build 1-click native macOS Installer (.pkg) with BundleIsRelocatable=false and Drag/Install (.dmg)
PKG_WORK="$(mktemp -d)"
trap 'rm -rf "$PKG_WORK"' EXIT
mkdir -p "$PKG_WORK/scripts" "$PKG_WORK/resources" "$PKG_WORK/dmg" "$PKG_WORK/root/Applications"
ditto "$APP_OUT" "$PKG_WORK/root/Applications/Egress.app"

cat > "$PKG_WORK/scripts/preinstall" << 'EOF'
#!/bin/sh
set +e

CONSOLE_USER="$(stat -f '%Su' /dev/console 2>/dev/null || true)"
USER_HOME=""
if [ -n "$CONSOLE_USER" ] && [ "$CONSOLE_USER" != "root" ]; then
  USER_HOME="$(dscl . -read "/Users/$CONSOLE_USER" NFSHomeDirectory 2>/dev/null | awk '{print $2}' | head -n 1)"
fi

# Best-effort graceful disconnect before stopping older Egress/PerRoute processes
if [ -n "$USER_HOME" ] && [ -f "$USER_HOME/.perroute-clean/control-token" ]; then
  TOK="$(tr -d ' \n\r' < "$USER_HOME/.perroute-clean/control-token" 2>/dev/null)"
  if [ -n "$TOK" ]; then
    /usr/bin/curl -q --noproxy "*" -fsS -m 35 -X POST -H "X-PerRoute-Token: $TOK" "http://127.0.0.1:17899/disconnect" >/dev/null 2>&1 || true
  fi
fi

# Stop running Egress/PerRoute GUI and older daemons cleanly before upgrading in-place
pkill -TERM -f '/(PerRoute|Egress)\.app/Contents/MacOS/(PerRoute|Egress)' >/dev/null 2>&1 || true
pkill -TERM -f '/(PerRoute|Egress)\.app/Contents/MacOS/perroute-cli daemon' >/dev/null 2>&1 || true
# Do not terminate the daemon in the middle of network restoration.
attempt=0
while pgrep -f '/(PerRoute|Egress)\.app/Contents/MacOS/perroute-cli daemon' >/dev/null 2>&1; do
  attempt=$((attempt + 1))
  if [ "$attempt" -ge 35 ]; then
    echo "Network restoration is still running. Installation stopped." >&2
    exit 1
  fi
  sleep 1
done

# Remove legacy v3 proxy-helper daemon from older builds
if [ -f /Library/LaunchDaemons/app.perroute.proxy-helper.plist ]; then
  launchctl bootout system /Library/LaunchDaemons/app.perroute.proxy-helper.plist >/dev/null 2>&1 || true
  rm -f /Library/LaunchDaemons/app.perroute.proxy-helper.plist
fi
rm -f /Library/PrivilegedHelperTools/app.perroute.proxy-helper

# The package replaces its own bundle. Leave other installations and user copies intact.

# Forget legacy package receipts from earlier bundle IDs
for old_pkg in app.perroute.desktop.pkg app.perroute.spike.pkg dev.perroute.clean.pkg; do
  pkgutil --forget "$old_pkg" >/dev/null 2>&1 || true
done

exit 0
EOF
chmod +x "$PKG_WORK/scripts/preinstall"

cat > "$PKG_WORK/scripts/postinstall" << 'EOF'
#!/bin/sh
set +e
APP="/Applications/Egress.app"
xattr -dr com.apple.quarantine "$APP" 2>/dev/null || true
chmod 755 "$APP/Contents/MacOS/Egress" "$APP/Contents/MacOS/perroute-cli" "$APP/Contents/MacOS/sing-box" "$APP/Contents/MacOS/xray" 2>/dev/null || true

# Install 1-time passwordless Kernel TUN daemon + bundled engines
if [ -x "$APP/Contents/MacOS/perroute-cli" ] && [ -x "$APP/Contents/MacOS/sing-box" ]; then
  mkdir -p "/Library/Application Support/PerRoute/bin" 2>/dev/null || true
  cp -f "$APP/Contents/MacOS/perroute-cli" "/Library/Application Support/PerRoute/bin/perroute-cli" 2>/dev/null || true
  cp -f "$APP/Contents/MacOS/sing-box" "/Library/Application Support/PerRoute/bin/sing-box" 2>/dev/null || true
  chown -R root:wheel "/Library/Application Support/PerRoute" 2>/dev/null || true
  chmod 755 "/Library/Application Support/PerRoute/bin/perroute-cli" "/Library/Application Support/PerRoute/bin/sing-box" 2>/dev/null || true

  cat > /Library/LaunchDaemons/dev.perroute.tun.plist << 'PLISTEOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>dev.perroute.tun</string>
  <key>ProgramArguments</key>
  <array>
    <string>/Library/Application Support/PerRoute/bin/perroute-cli</string>
    <string>tun-helper</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>StandardOutPath</key>
  <string>/var/log/perroute-tun-helper.log</string>
  <key>StandardErrorPath</key>
  <string>/var/log/perroute-tun-helper.log</string>
</dict>
</plist>
PLISTEOF
  chown root:wheel /Library/LaunchDaemons/dev.perroute.tun.plist 2>/dev/null || true
  chmod 644 /Library/LaunchDaemons/dev.perroute.tun.plist 2>/dev/null || true
  launchctl bootout system /Library/LaunchDaemons/dev.perroute.tun.plist 2>/dev/null || true
  launchctl bootstrap system /Library/LaunchDaemons/dev.perroute.tun.plist 2>/dev/null || true
fi

if [ -x "$APP/Contents/MacOS/perroute-cli" ]; then
  mkdir -p /usr/local/bin 2>/dev/null || true
  ln -sf "$APP/Contents/MacOS/perroute-cli" /usr/local/bin/perroute 2>/dev/null || true
  ln -sf "$APP/Contents/MacOS/perroute-cli" /usr/local/bin/egress 2>/dev/null || true
  CONSOLE_USER="$(stat -f '%Su' /dev/console 2>/dev/null || true)"
  if [ -n "$CONSOLE_USER" ] && [ "$CONSOLE_USER" != "root" ]; then
    chown -R "$CONSOLE_USER:staff" "$APP" 2>/dev/null || true
    su -l "$CONSOLE_USER" -c "\"$APP/Contents/MacOS/perroute-cli\" install-browser-host >/dev/null 2>&1" || true
  fi
fi

# Register immediately in Spotlight & LaunchServices (and prune stale entries)
LSREG="/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"
if [ -x "$LSREG" ]; then
  "$LSREG" -gc >/dev/null 2>&1 || true
  "$LSREG" -f -R "$APP" >/dev/null 2>&1 || true
fi
mdimport "$APP" >/dev/null 2>&1 || true
exit 0
EOF
chmod +x "$PKG_WORK/scripts/postinstall"

cat > "$PKG_WORK/resources/welcome.html" << 'EOF'
<!DOCTYPE html>
<html>
<body style="font-family:-apple-system,BlinkMacSystemFont,sans-serif;padding:12px;line-height:1.5;">
  <h2 style="margin-top:0;">Egress — Zero-Leak Desktop</h2>
  <p>This installer places <b>Egress.app</b> into <code>/Applications</code> with all bundled engines (<code>sing-box</code>, <code>xray</code>, <code>perroute-cli</code>, GeoIP/Geosite), configures the passwordless Kernel TUN daemon, registers Spotlight search, and pairs browser extensions automatically.</p>
</body>
</html>
EOF

cat > "$PKG_WORK/resources/conclusion.html" << 'EOF'
<!DOCTYPE html>
<html>
<body style="font-family:-apple-system,BlinkMacSystemFont,sans-serif;padding:12px;line-height:1.5;">
  <h2 style="margin-top:0;">Egress is ready</h2>
  <p>Open <b>Egress</b> from <b>Applications</b> or Spotlight (<code>Cmd+Space → Egress</code>). All engines and Kernel TUN support are pre-configured.</p>
</body>
</html>
EOF

cat > "$PKG_WORK/Distribution.xml" << 'EOF'
<?xml version="1.0" encoding="utf-8"?>
<installer-gui-script minSpecVersion="2">
  <title>Egress beta-1.0 Zero-Leak Desktop</title>
  <options customize="never" require-scripts="false" hostArchitectures="arm64,x86_64" />
  <domains enable_localSystem="true" />
  <welcome file="welcome.html" />
  <conclusion file="conclusion.html" />
  <pkg-ref id="dev.egress.desktop.pkg" />
  <choices-outline>
    <line choice="default">
      <line choice="dev.egress.desktop.pkg" />
    </line>
  </choices-outline>
  <choice id="default" />
  <choice id="dev.egress.desktop.pkg" visible="false">
    <pkg-ref id="dev.egress.desktop.pkg" />
  </choice>
  <pkg-ref id="dev.egress.desktop.pkg" version="1.0.1" onConclusion="none">Egress-component.pkg</pkg-ref>
</installer-gui-script>
EOF

/usr/bin/pkgbuild --analyze --root "$PKG_WORK/root" "$PKG_WORK/components.plist" >/dev/null
/usr/libexec/PlistBuddy -c "Set :0:BundleIsRelocatable false" "$PKG_WORK/components.plist" 2>/dev/null \
  || /usr/libexec/PlistBuddy -c "Add :0:BundleIsRelocatable bool false" "$PKG_WORK/components.plist"

/usr/bin/pkgbuild \
  --root "$PKG_WORK/root" \
  --component-plist "$PKG_WORK/components.plist" \
  --install-location "/" \
  --scripts "$PKG_WORK/scripts" \
  --identifier "dev.egress.desktop.pkg" \
  --version "1.0.1" \
  "$PKG_WORK/Egress-component.pkg" >/dev/null

PKG_OUT="$CLEAN_ROOT/dist/Egress-Installer-macOS.pkg"
rm -f "$PKG_OUT"
/usr/bin/productbuild \
  --distribution "$PKG_WORK/Distribution.xml" \
  --resources "$PKG_WORK/resources" \
  --package-path "$PKG_WORK" \
  "$PKG_OUT" >/dev/null

cp "$PKG_OUT" "$PKG_WORK/dmg/Install Egress.pkg"
DMG_OUT="$CLEAN_ROOT/dist/Egress-macOS.dmg"
rm -f "$DMG_OUT"
/usr/bin/hdiutil create \
  -volname "Egress beta-1.0" \
  -srcfolder "$PKG_WORK/dmg" \
  -ov \
  -format UDZO \
  "$DMG_OUT" >/dev/null

echo "Built macOS app bundle -> $APP_OUT"
echo "Built macOS zip package -> $CLEAN_ROOT/dist/Egress-Desktop-macOS.zip"
echo "Built macOS 1-click installer -> $PKG_OUT"
echo "Built macOS disk image -> $DMG_OUT"
