#!/usr/bin/env bash
# Arch Linux: installs everything needed to cross-compile the Windows programs (rustup + mingw-w64 gcc).
# Run it yourself (it uses sudo):  bash dev/install-build-deps.sh      Undo: bash dev/remove-build-deps.sh
set -euo pipefail

echo "==> Packages (sudo password needed): rustup, mingw-w64-gcc"
sudo pacman -S --needed rustup mingw-w64-gcc

echo "==> Rust stable and the Windows target (x86_64-pc-windows-gnu)"
rustup default stable
rustup target add x86_64-pc-windows-gnu

echo "==> Check"
rustc --version
cargo --version
x86_64-w64-mingw32-gcc --version | head -1
rustup target list --installed
echo "Done."
