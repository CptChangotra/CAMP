#!/usr/bin/env bash
# Build the macOS release: dist/camp-<version>-macos.zip for Apple silicon and
# Intel, its checksum, and a Homebrew cask that matches that exact zip.
#
# Usage:
#   scripts/release.sh [VERSION]
#
# With a VERSION such as 0.2.0, Cargo.toml and Cargo.lock are set to it first.
# Nothing is committed, tagged or uploaded. See docs/releasing.md for the rest.
set -euo pipefail
cd "$(dirname "$0")/.."

[[ $(uname -s) == Darwin ]] || { echo "This builds the macOS release. For Linux, run scripts/package-linux.sh" >&2; exit 1; }
current=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
version=${1:-$current}
if [[ $# -gt 1 || ! $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]]; then
  echo "Usage: $0 [VERSION], for example $0 0.2.0" >&2
  exit 1
fi
if [[ $version != "$current" ]]; then
  sed -i '' "s/^version = \"$current\"/version = \"$version\"/" Cargo.toml
  cargo update --workspace --offline --quiet
  echo "==> Version $current is now $version"
fi

echo "==> Building CAMP $version"
UNIVERSAL=1 scripts/bundle-macos.sh release

zip=dist/camp-$version-macos.zip
rm -f "$zip"
ditto -c -k --keepParent dist/CAMP.app "$zip"
sha=$(shasum -a 256 "$zip" | cut -d' ' -f1)
echo "$sha  $(basename "$zip")" >"$zip.sha256"

cask=packaging/homebrew/camp.rb
sed -i '' -e "s/^  version \".*\"/  version \"$version\"/" -e "s/^  sha256 \".*\"/  sha256 \"$sha\"/" "$cask"

echo
echo "CAMP $version is ready."
echo "  Zip:     $zip"
echo "  SHA-256: $sha"
echo "  Cask:    $cask"
