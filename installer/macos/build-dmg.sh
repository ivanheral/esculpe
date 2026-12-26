#!/usr/bin/env bash
# Empaqueta esculpe.app en un DMG distribuible para macOS.
# Uso: ./build-dmg.sh
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(dirname "$(dirname "$SCRIPT_DIR")")"
APP="$ROOT/esculpe.app"
DMG="$ROOT/esculpe-0.1.0.dmg"
STAGE="$(mktemp -d)"

trap 'rm -rf "$STAGE"' EXIT

if [[ ! -d "$APP" ]]; then
    "$SCRIPT_DIR/bundle.sh"
fi

cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"

rm -f "$DMG"
hdiutil create -volname "esculpe" -srcfolder "$STAGE" -ov -format UDZO "$DMG"
echo "DMG generado: $DMG"
