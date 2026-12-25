#!/usr/bin/env bash
# Write the winget manifests for a Windows installer: dist/camp-<version>-winget.zip,
# with the folders laid out as microsoft/winget-pkgs expects them.
#
# Usage:
#   scripts/winget.sh [dist/camp-<version>-windows-x86_64-setup.exe]
#
# The Release workflow runs this. The checksum belongs to that exact installer,
# and winget downloads it from the published GitHub release.
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
setup=${1:-dist/camp-$version-windows-x86_64-setup.exe}
[[ -f $setup ]] || { echo "There is no $setup. Build it on Windows first; see scripts/install/windows.iss" >&2; exit 1; }
sha=$(shasum -a 256 "$setup" | cut -d' ' -f1 | tr a-f A-F)

id=CptChangotra.CAMP
schema=1.28.0
repo=https://github.com/CptChangotra/CAMP
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
dir=$tmp/manifests/c/CptChangotra/CAMP/$version
mkdir -p "$dir"

# manifest <file suffix> <type>: the lines every manifest shares, then stdin.
manifest() {
  {
    echo "# yaml-language-server: \$schema=https://aka.ms/winget-manifest.$2.$schema.schema.json"
    echo
    echo "PackageIdentifier: $id"
    echo "PackageVersion: $version"
    cat
    echo "ManifestType: $2"
    echo "ManifestVersion: $schema"
  } >"$dir/$id$1.yaml"
}

manifest "" version <<YAML
DefaultLocale: en-US
YAML

manifest .installer installer <<YAML
InstallerType: inno
Scope: user
UpgradeBehavior: install
Commands:
- camp
ProductCode: dev.camp.CAMP_is1
Dependencies:
  PackageDependencies:
  - PackageIdentifier: Microsoft.VCRedist.2015+.x64
Installers:
- Architecture: x64
  InstallerUrl: $repo/releases/download/v$version/$(basename "$setup")
  InstallerSha256: $sha
YAML

manifest .locale.en-US defaultLocale <<YAML
PackageLocale: en-US
Publisher: CptChangotra
PublisherUrl: https://github.com/CptChangotra
PublisherSupportUrl: $repo/issues
PackageName: CAMP
PackageUrl: $repo
License: GPL-3.0-only
LicenseUrl: $repo/blob/v$version/LICENSE
ShortDescription: Limits and live sessions of your coding agents, in the system tray and the terminal
Description: Central Agent Management Platform. CAMP shows the limits and live sessions of Claude, Codex, Copilot, OpenCode and Antigravity side by side, and notifies you when an agent needs you, a limit is close or your quota is back. The camp command shows the same in a terminal.
Moniker: camp
Tags:
- agents
- claude
- codex
- copilot
- opencode
- system-tray
ReleaseNotesUrl: $repo/releases/tag/v$version
YAML

zip=$PWD/dist/camp-$version-winget.zip
rm -f "$zip"
(cd "$tmp" && zip -qr "$zip" manifests)
echo "Wrote ${zip#"$PWD"/} for $id $version"
