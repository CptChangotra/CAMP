#!/usr/bin/env bash
# Used by the install scripts: replace-app.sh <new.app> <installed.app>
# Quits the running copy first and never replaces an app that is still open.
set -euo pipefail
new=$1 installed=$2
id=$(plutil -extract CFBundleIdentifier raw "$new/Contents/Info.plist")
running() { [[ $(osascript -e "application id \"$id\" is running" 2>/dev/null) == true ]]; }
if running; then
  osascript -e "tell application id \"$id\" to quit" >/dev/null 2>&1 || true
  for _ in {1..20}; do running || break; sleep 0.5; done
  if running; then
    echo "$(basename "$installed" .app) is still open. Quit it, then run this again." >&2
    exit 1
  fi
fi
rm -rf "$installed"
ditto "$new" "$installed"
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$installed" || true
