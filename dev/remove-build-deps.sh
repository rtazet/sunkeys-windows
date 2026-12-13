#!/usr/bin/env bash
# Arch Linux: removes what install-build-deps.sh installed.  Run it yourself:  bash dev/remove-build-deps.sh
set -euo pipefail
rustup target remove x86_64-pc-windows-gnu || true
sudo pacman -Rns rustup mingw-w64-gcc
echo "Done. ~/.cargo and ~/.rustup (downloaded crates, toolchains) are left; delete them by hand if you want."
