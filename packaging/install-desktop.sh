#!/usr/bin/env bash
# Installs the CORROSION launcher and icon for the current user (no root needed).
#   ./packaging/install-desktop.sh [path/to/corrosion-binary]
# Default binary: target/release/corrosion (build it with `cargo build --release`).
# Remove again with: ./packaging/install-desktop.sh --uninstall
set -euo pipefail
cd "$(dirname "$0")/.."
data="${XDG_DATA_HOME:-$HOME/.local/share}"
sizes=(16 32 48 64 128 256 512)

if [[ "${1:-}" == "--uninstall" ]]; then
    rm -f "$data/applications/corrosion.desktop"
    for s in "${sizes[@]}"; do rm -f "$data/icons/hicolor/${s}x${s}/apps/corrosion.png"; done
    echo "Removed the CORROSION launcher."
    exit 0
fi

bin="$(realpath "${1:-target/release/corrosion}")"
if [[ ! -x "$bin" ]]; then
    echo "No executable at $bin - build it first: cargo build --release" >&2
    exit 1
fi
for s in "${sizes[@]}"; do
    install -Dm644 "assets/icon/corrosion-$s.png" "$data/icons/hicolor/${s}x${s}/apps/corrosion.png"
done
mkdir -p "$data/applications"
# Run from the repository so the default config/client.toml is found.
sed -e "s|^Exec=.*|Exec=$bin|" -e "/^Exec=/a Path=$(pwd)" packaging/corrosion.desktop > "$data/applications/corrosion.desktop"
command -v update-desktop-database >/dev/null && update-desktop-database "$data/applications" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q "$data/icons/hicolor" || true
echo "Installed CORROSION launcher -> $data/applications/corrosion.desktop (binary: $bin)"
