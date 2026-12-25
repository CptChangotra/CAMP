#!/usr/bin/env bash
# Build the macOS release: dist/camp-<version>-macos.zip for Apple silicon and
# Intel, its checksum, and a Homebrew cask that matches that exact zip.
#
# Usage:
#   scripts/release.sh [VERSION [BUILD]]
#
# With a VERSION such as 0.2.0, Cargo.toml and Cargo.lock are set to it first.
# BUILD is 1 unless given. A second build of the same version, such as
# 0.2.0 2, becomes camp-0.2.0-build2-macos.zip on the same GitHub release.
# Nothing is committed, tagged or uploaded. See docs/releasing.md for the rest.
set -euo pipefail
cd "$(dirname "$0")/.."

[[ $(uname -s) == Darwin ]] || { echo "This builds the macOS release. For Linux, run scripts/package-linux.sh" >&2; exit 1; }
current=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
current_build=$(sed -n 's/^build = //p' Cargo.toml)
version=${1:-$current}
build=${2:-1}; [[ $# -gt 0 ]] || build=$current_build
if [[ $# -gt 2 || ! $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ || ! $build =~ ^[1-9][0-9]*$ ]]; then
  echo "Usage: $0 [VERSION [BUILD]], for example $0 0.2.0" >&2
  exit 1
fi
if [[ $version != "$current" ]]; then
  sed -i '' "s/^version = \"$current\"/version = \"$version\"/" Cargo.toml
  cargo update --workspace --offline --quiet
  echo "==> Version $current is now $version"
fi

sed -i '' "s/^build = .*/build = $build/" Cargo.toml

echo "==> Building CAMP $version (build $build)"
UNIVERSAL=1 scripts/bundle-macos.sh release

suffix= cask_version=$version
if [[ $build != 1 ]]; then suffix=-build$build cask_version=$version,$build; fi
zip=dist/camp-$version$suffix-macos.zip
rm -f "$zip"
ditto -c -k --keepParent dist/CAMP.app "$zip"
sha=$(shasum -a 256 "$zip" | cut -d' ' -f1)
echo "$sha  $(basename "$zip")" >"$zip.sha256"

cask=packaging/homebrew/camp.rb
sed -i '' -e "s/^  version \".*\"/  version \"$cask_version\"/" -e "s/^  sha256 \".*\"/  sha256 \"$sha\"/" "$cask"

echo
echo "CAMP $version (build $build) is ready."
echo "  Zip:     $zip"
echo "  SHA-256: $sha"
echo "  Cask:    $cask"
