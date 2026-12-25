#!/bin/bash
# Build dist/camp-<version>-linux-<arch>.tar.gz, and a .deb where dpkg-deb exists.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked --release
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
arch=$(uname -m)
out=${CARGO_TARGET_DIR:-target}/release
dist=${DIST:-dist}
name=camp-$version-linux-$arch
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
mkdir -p "$dist" "$tmp/$name"
cp "$out/camp" "$out/camp-app" packaging/linux/camp.desktop LICENSE NOTICE.md crates/camp-app/ui/fonts/OFL.txt "$tmp/$name/"
cp scripts/install/linux.sh "$tmp/$name/install.sh"
cp assets/icon.png "$tmp/$name/camp.png"
tar -C "$tmp" -czf "$dist/$name.tar.gz" "$name"
echo "Built $dist/$name.tar.gz"

command -v dpkg-deb >/dev/null || exit 0
root=$tmp/deb
install -Dm755 -t "$root/usr/bin" "$out/camp" "$out/camp-app"
install -Dm644 -t "$root/usr/share/applications" packaging/linux/camp.desktop
install -Dm644 assets/icon.png "$root/usr/share/icons/hicolor/256x256/apps/camp.png"
install -Dm644 -t "$root/usr/share/doc/camp-agents" LICENSE NOTICE.md crates/camp-app/ui/fonts/OFL.txt
"$out/camp" completions zsh | install -Dm644 /dev/stdin "$root/usr/share/zsh/vendor-completions/_camp"
"$out/camp" completions bash | install -Dm644 /dev/stdin "$root/usr/share/bash-completion/completions/camp"
"$out/camp" completions fish | install -Dm644 /dev/stdin "$root/usr/share/fish/vendor_completions.d/camp.fish"
mkdir -p "$root/DEBIAN"
cat >"$root/DEBIAN/control" <<CONTROL
Package: camp-agents
Version: $version
Architecture: $(dpkg --print-architecture)
Maintainer: CptChangotra <CptChangotra@users.noreply.github.com>
Section: devel
Priority: optional
Depends: libc6, libfontconfig1, libfreetype6, libxkbcommon0, libxkbcommon-x11-0, libgl1, libegl1
Recommends: libsecret-1-0
Homepage: https://github.com/CptChangotra/CAMP
Description: Limits and live sessions of your coding agents
 A tray app and a terminal command that show how much of your Claude, Codex,
 Copilot, OpenCode and Antigravity quota is left, and which agent needs you.
CONTROL
dpkg-deb --root-owner-group --build "$root" "$dist/$name.deb"
