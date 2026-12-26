#!/usr/bin/env bash
# Instalador de esculpe en Linux: copia a /opt/esculpe (o --prefix) e integra en el menú.
# Opciones: --prefix DIR, --no-desktop, --help
set -euo pipefail

PREFIX="/opt/esculpe"
DESKTOP=1
while [[ $# -gt 0 ]]; do
    case "$1" in
        --prefix) PREFIX="$2"; shift 2 ;;
        --no-desktop) DESKTOP=0; shift ;;
        --help|-h)
            echo "Uso: $0 [--prefix DIR] [--no-desktop]"
            exit 0
            ;;
        *) echo "opción desconocida: $1" >&2; exit 1 ;;
    esac
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(dirname "$(dirname "$SCRIPT_DIR")")"
BIN="$ROOT/target/release/esculpe"

if [[ ! -x "$BIN" ]]; then
    echo "Compilando release..."
    (cd "$ROOT" && cargo build --release)
fi

sudo mkdir -p "$PREFIX/bin"
sudo cp "$BIN" "$PREFIX/bin/esculpe"
sudo chmod 755 "$PREFIX/bin/esculpe"
sudo ln -sf "$PREFIX/bin/esculpe" /usr/local/bin/esculpe

if [[ $DESKTOP -eq 1 ]]; then
    sed "s|^Exec=.*|Exec=$PREFIX/bin/esculpe|" "$SCRIPT_DIR/esculpe.desktop" \
        | sudo tee /usr/share/applications/esculpe.desktop >/dev/null
    update-desktop-database /usr/share/applications 2>/dev/null || true
fi

echo "esculpe instalado en $PREFIX (ejecuta: esculpe)"
