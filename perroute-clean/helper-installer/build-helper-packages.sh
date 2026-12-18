#!/bin/sh
set -e

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
CLEAN_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$CLEAN_ROOT/.." && pwd)"
DIST_DIR="$CLEAN_ROOT/dist"

export PATH="/usr/local/bin:/opt/homebrew/bin:$HOME/.cargo/bin:$PATH"
node "$CLEAN_ROOT/browser-extension/scripts/build.mjs"

# 1. macOS Zero-Admin bundle
STAGE_MAC="$DIST_DIR/PerRoute-Helper-macOS"
cargo build --release --manifest-path "$CLEAN_ROOT/Cargo.toml" -p perroute-cli

rm -rf "$STAGE_MAC"
mkdir -p "$STAGE_MAC"

cp "$CLEAN_ROOT/target/release/perroute-cli" "$STAGE_MAC/perroute-cli"
cp "$SCRIPT_DIR/PerRoute-Helper-macOS.command" "$STAGE_MAC/PerRoute-Helper-macOS.command"
cp "$SCRIPT_DIR/setup-guide.html" "$STAGE_MAC/setup-guide.html"
cp -R "$CLEAN_ROOT/browser-extension/dist/chrome" "$STAGE_MAC/extension"
chmod +x "$STAGE_MAC/perroute-cli" "$STAGE_MAC/PerRoute-Helper-macOS.command"

if [ -x "$REPO_ROOT/tools/xray/macos-arm64/xray" ]; then
  cp "$REPO_ROOT/tools/xray/macos-arm64/xray" "$STAGE_MAC/xray"
  chmod +x "$STAGE_MAC/xray"
fi
for dat in geoip.dat geosite.dat; do
  if [ -f "$REPO_ROOT/tools/xray/macos-arm64/$dat" ]; then
    cp "$REPO_ROOT/tools/xray/macos-arm64/$dat" "$STAGE_MAC/$dat"
  fi
done

rm -f "$DIST_DIR/PerRoute-Helper-macOS.zip"
(cd "$STAGE_MAC" && zip -rq "$DIST_DIR/PerRoute-Helper-macOS.zip" .)
echo "Built complete macOS Zero-Admin setup package -> $DIST_DIR/PerRoute-Helper-macOS.zip"

# 2. Windows x86_64 Zero-Admin bundle (via MinGW cross-compile if installed)
if command -v x86_64-w64-mingw32-gcc >/dev/null 2>&1; then
  STAGE_WIN="$DIST_DIR/PerRoute-Helper-Windows"
  CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
  RUSTFLAGS="-C link-args=-static" \
  cargo build --release --manifest-path "$CLEAN_ROOT/Cargo.toml" -p perroute-cli --target x86_64-pc-windows-gnu

  rm -rf "$STAGE_WIN"
  mkdir -p "$STAGE_WIN"
  cp "$CLEAN_ROOT/target/x86_64-pc-windows-gnu/release/perroute-cli.exe" "$STAGE_WIN/perroute-cli.exe"
  cp "$SCRIPT_DIR/PerRoute-Helper-Windows.bat" "$STAGE_WIN/PerRoute-Helper-Windows.bat"
  cp "$SCRIPT_DIR/install-perroute-helper.ps1" "$STAGE_WIN/install-perroute-helper.ps1"
  cp "$SCRIPT_DIR/setup-guide.html" "$STAGE_WIN/setup-guide.html"
  cp -R "$CLEAN_ROOT/browser-extension/dist/chrome" "$STAGE_WIN/extension"

  if [ -f "$REPO_ROOT/tools/xray/windows-amd64/xray.exe" ]; then
    cp "$REPO_ROOT/tools/xray/windows-amd64/xray.exe" "$STAGE_WIN/xray.exe"
  fi
  for dat in geoip.dat geosite.dat; do
    if [ -f "$REPO_ROOT/tools/xray/windows-amd64/$dat" ]; then
      cp "$REPO_ROOT/tools/xray/windows-amd64/$dat" "$STAGE_WIN/$dat"
    elif [ -f "$REPO_ROOT/tools/xray/macos-arm64/$dat" ]; then
      cp "$REPO_ROOT/tools/xray/macos-arm64/$dat" "$STAGE_WIN/$dat"
    fi
  done

  rm -f "$DIST_DIR/PerRoute-Helper-Windows.zip"
  (cd "$STAGE_WIN" && zip -rq "$DIST_DIR/PerRoute-Helper-Windows.zip" .)
  echo "Built complete Windows Zero-Admin setup package -> $DIST_DIR/PerRoute-Helper-Windows.zip"
fi
