#!/usr/bin/env bash
# Desinstalador de esculpe en Linux: borra binarios, symlink y entrada de menú.
# Opciones: --prefix DIR (debe coincidir con la instalación), --keep-desktop, --help
set -euo pipefail

PREFIX="/opt/esculpe"
KEEP_DESKTOP=0
while [[ $# -gt 0 ]]; do
    case "$1" in
        --prefix) PREFIX="$2"; shift 2 ;;
        --keep-desktop) KEEP_DESKTOP=1; shift ;;
        --help|-h)
            echo "Uso: $0 [--prefix DIR] [--keep-desktop]"
            exit 0
            ;;
        *) echo "opción desconocida: $1" >&2; exit 1 ;;
    esac
done

sudo rm -f /usr/local/bin/esculpe
sudo rm -rf "$PREFIX"

if [[ $KEEP_DESKTOP -eq 0 ]]; then
    sudo rm -f /usr/share/applications/esculpe.desktop
    update-desktop-database /usr/share/applications 2>/dev/null || true
fi

echo "esculpe desinstalado."
