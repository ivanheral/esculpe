#!/usr/bin/env bash
# Crea el bundle .app de esculpe en macOS.
# Uso: ./bundle.sh  (requiere cargo build --release universal o por defecto)
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(dirname "$SCRIPT_DIR")"
APP="$ROOT/esculpe.app"

BIN="$ROOT/target/release/esculpe"
if [[ ! -x "$BIN" ]]; then
    (cd "$ROOT" && cargo build --release)
fi

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/esculpe"

cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>esculpe</string>
    <key>CFBundleDisplayName</key><string>esculpe</string>
    <key>CFBundleIdentifier</key><string>dev.ivanheral.esculpe</string>
    <key>CFBundleVersion</key><string>0.1.0</string>
    <key>CFBundleShortVersionString</key><string>0.1.0</string>
    <key>CFBundleExecutable</key><string>esculpe</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

codesign --force --deep --sign - "$APP" 2>/dev/null || true
echo "Bundle creado: $APP (arrastra a /Applications; para desinstalar, bórralo)"