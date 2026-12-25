#!/usr/bin/env bash
# Build CAMP from this checkout and install it, on macOS or Linux.
#
# Usage:
#   scripts/install.sh [--build-only] [--no-launch] [--universal]
#
#   --build-only   Build into dist/ and stop there
#   --no-launch    Install without opening CAMP
#   --universal    macOS: build for Apple silicon and Intel
#
# On macOS this installs CAMP.app into /Applications (or ~/Applications), links
# the camp command and adds zsh completion. On Linux it installs into ~/.local.
#
# The steps for each system are in scripts/install/.
#
# Environment:
#   CAMP_INSTALL_DIR   macOS: put CAMP.app here instead
#   PREFIX             Where bin and share go (default: Homebrew's folder or ~/.local)
set -euo pipefail
cd "$(dirname "$0")/.."

build_only=false launch=true
for arg in "$@"; do
  case $arg in
    --build-only) build_only=true ;;
    --no-launch) launch=false ;;
    --universal) export UNIVERSAL=1 ;;
    *) sed -n '2,/^set /{/^set /d;s/^# \{0,1\}//;p;}' "$0" >&2; exit 1 ;;
  esac
done
command -v cargo >/dev/null || { echo "CAMP needs Rust. Get it from https://rustup.rs" >&2; exit 1; }

case $(uname -s) in
  Darwin)
    scripts/bundle-macos.sh release
    $build_only && exit 0
    if $launch; then scripts/install/macos.sh; else scripts/install/macos.sh --no-launch; fi
    ;;
  Linux)
    scripts/package-linux.sh
    $build_only && exit 0
    version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
    name=camp-$version-linux-$(uname -m)
    tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
    tar -C "$tmp" -xzf "${DIST:-dist}/$name.tar.gz"
    "$tmp/$name/install.sh"
    if $launch; then
      nohup "${PREFIX:-$HOME/.local}/bin/camp-app" >/dev/null 2>&1 &
    fi
    ;;
  *)
    echo "On Windows, run: cargo build --release, then iscc scripts\\install\\windows.iss" >&2
    exit 1
    ;;
esac
