#!/usr/bin/env bash
# Instalador de esculpe en Linux: copia a /opt/esculpe, integra en el menú.
# Opciones: --prefix DIR (por defecto /opt/esculpe), --no-desktop (sin .desktop)
set -euo pipefail

PREFIX="/opt/esculpe"
DESKTOP=1
while [[ $# -gt 0 ]]; do
    case "$1" in
        --prefix) PREFIX="$2"; shift 2 ;;
        --no-desktop) DESKTOP=0; shift ;;
        *) echo "opción desconocida: $1" >&2; exit 1 ;;
    esac
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(dirname "$SCRIPT_DIR")"
BIN="$ROOT/target/release/esculpe"

if [[ ! -x "$BIN" ]]; then
    echo "Compilando release..."
    (cd "$ROOT" && cargo build --release)
fi

sudo mkdir -p "$PREFIX/bin"
sudo cp "$BIN" "$PREFIX/bin/esculpe"
sudo chmod +x "$PREFIX/bin/esculpe"
sudo ln -sf "$PREFIX/bin/esculpe" /usr/local/bin/esculpe

if [[ $DESKTOP -eq 1 ]]; then
    sudo cp "$SCRIPT_DIR/esculpe.desktop" /usr/share/applications/esculpe.desktop
    update-desktop-database /usr/share/applications 2>/dev/null || true
fi

echo "esculpe instalado en $PREFIX (ejecuta: esculpe)"