#!/bin/sh
# Install CAMP for the current user, or take it off again with --remove.
# scripts/package-linux.sh puts this next to the built files as install.sh.
set -eu
cd "$(dirname "$0")"
prefix=${PREFIX:-$HOME/.local}
bin=$prefix/bin
apps=$prefix/share/applications
icons=$prefix/share/icons/hicolor/256x256/apps
if [ "${1:-}" = --remove ]; then
  rm -f "$bin/camp" "$bin/camp-app" "$apps/camp.desktop" "$icons/camp.png" \
    "${XDG_CONFIG_HOME:-$HOME/.config}/autostart/camp.desktop"
  echo "CAMP is removed. Your settings are kept."
  exit 0
fi
mkdir -p "$bin" "$apps" "$icons"
install -m 755 camp camp-app "$bin/"
install -m 644 camp.png "$icons/"
sed "s|^Exec=.*|Exec=\"$bin/camp-app\"|" camp.desktop >"$apps/camp.desktop"
update-desktop-database "$apps" 2>/dev/null || true
echo "CAMP is installed. Open it from your app menu, or run: $bin/camp-app"
case ":$PATH:" in *":$bin:"*) ;; *) echo "Add $bin to your PATH to use the camp command." ;; esac
