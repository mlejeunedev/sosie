#!/usr/bin/env bash
# Builds the Windows installer (model included), in target/dist.
# Run in Git Bash on Windows, with Inno Setup 6 installed.
set -euo pipefail
cd "$(dirname "$0")/../../../.."
packaging=apps/sosie-desktop/packaging

version="$(sed -n 's/^version = "\(.*\)"/\1/p' apps/sosie-desktop/Cargo.toml | head -1 | tr -d '\r')"
"$packaging/fetch-model.sh"
# Static C runtime: no Visual C++ redistributable to install.
RUSTFLAGS="-C target-feature=+crt-static" \
  cargo build -p sosie-desktop --release --locked --target x86_64-pc-windows-msvc

iscc="$(command -v iscc || true)"
[[ -n "$iscc" ]] || iscc="/c/Program Files (x86)/Inno Setup 6/ISCC.exe"
# MSYS would turn /D… into a path.
MSYS2_ARG_CONV_EXCL='*' "$iscc" "/DAppVersion=$version" "apps\\sosie-desktop\\packaging\\windows\\sosie.iss"
ls -lh target/dist/Sosie-*-windows-*
