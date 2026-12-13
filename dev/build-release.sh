#!/usr/bin/env bash
# Builds the Windows programs, runs the unit tests and assembles the release package.
#
#   bash dev/build-release.sh [--out DIR] [--serve DIR]
#
#   --out DIR    where to put the package (default: dist/ in the repository, git-ignored)
#   --serve DIR  also copy the files there for the test VM (the folder served by `python3 -m http.server`),
#                together with SHA256SUMS.txt, so that dev/vm-update.ps1 can verify them
#
# Needs: rustup with the x86_64-pc-windows-gnu target and mingw-w64 gcc (dev/install-build-deps.sh), python3.
# Never uploads anything. Rebuilt binaries have different bytes than a published release (paths are embedded);
# publish only what you tested.
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out="$repo/dist"
serve=""
while [ $# -gt 0 ]; do
  case "$1" in
    --out) out="$2"; shift 2 ;;
    --serve) serve="$2"; shift 2 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
done
export PATH="$HOME/.cargo/bin:$PATH"

version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/source/core/Cargo.toml" | head -1)"
name="sunkeys-windows-$version"
pkg="$out/$name"
[ -e "$pkg" ] && { echo "$pkg already exists: remove it or use --out" >&2; exit 1; }

echo "==> tests (configuration parser, run natively)"
(cd "$repo/source" && cargo test -p sunkeys-core --target x86_64-unknown-linux-gnu 2>&1 | grep -E "^test result|FAILED|error" )

echo "==> build"
(cd "$repo/source" && cargo build --release)
rel="$repo/source/target/x86_64-pc-windows-gnu/release"

echo "==> package $pkg"
mkdir -p "$pkg"
cp "$rel"/sunkeys-{service,helper,finder,probe}.exe "$pkg/"
cp "$repo"/source/scripts/*.ps1 "$repo/LICENSE" "$repo/README_RU.md" "$pkg/"
cp "$repo/docs/DEPLOYMENT.md" "$pkg/"
cat > "$pkg/README.txt" <<TXT
SunKeys $version: left-hand keys of Sun Type 6 / Type 7 keyboards on Windows.
Sun Type 7 is tested; Sun Type 6 is NOT tested on real hardware. The programs are not code-signed.
Start with DEPLOYMENT.md (English) or README_RU.md (Russian, short).
Verify the files first:  Get-FileHash .\\*.exe   and compare with SHA256SUMS.txt
TXT
(cd "$pkg" && sha256sum *.exe *.ps1 > SHA256SUMS.txt)
python3 -I - "$out" "$name" <<'PY'
import os, sys, zipfile
out, name = sys.argv[1:3]
d = os.path.join(out, name)
with zipfile.ZipFile(os.path.join(out, name + ".zip"), "w", zipfile.ZIP_DEFLATED) as z:
    for f in sorted(os.listdir(d)):
        z.write(os.path.join(d, f), name + "/" + f)
PY

if [ -n "$serve" ]; then
  echo "==> copying to $serve"
  mkdir -p "$serve"
  cp "$pkg"/*.exe "$pkg"/*.ps1 "$pkg/SHA256SUMS.txt" "$serve/"
fi

echo "==> done. First 12 characters of the SHA-256 of each file:"
(cd "$pkg" && sha256sum *.exe | cut -c1-12,65-)
echo "package: $out/$name.zip"
