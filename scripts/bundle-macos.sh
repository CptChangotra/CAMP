#!/bin/bash
# Build dist/CAMP.app: a menu bar app with no Dock icon, and the camp command inside it.
#
# Usage:
#   scripts/bundle-macos.sh [release|debug]
#
# Environment:
#   UNIVERSAL=1       Build for Apple silicon and Intel
#   CAMP_APP_NAME     Name of the app (default: CAMP)
#   CAMP_BUNDLE_ID    Its identifier (default: dev.camp.CAMP)
#   CAMP_DATA_DIR     Keep settings and state in this folder, not in the usual places
set -euo pipefail
cd "$(dirname "$0")/.."

profile=${1:-release}
flags=(); [[ $profile == release ]] && flags=(--release)
if [[ ${UNIVERSAL:-} ]]; then
  # One app for Apple silicon and Intel Macs.
  targets=(aarch64-apple-darwin x86_64-apple-darwin)
  for t in "${targets[@]}"; do cargo build --locked "${flags[@]}" --target "$t"; done
else
  cargo build "${flags[@]+"${flags[@]}"}"
fi

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
build=$(sed -n 's/^build = //p' Cargo.toml)
name=${CAMP_APP_NAME:-CAMP}
id=${CAMP_BUNDLE_ID:-dev.camp.CAMP}
app=dist/$name.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
for bin in camp-app camp; do
  if [[ ${UNIVERSAL:-} ]]; then
    lipo -create "target/${targets[0]}/$profile/$bin" "target/${targets[1]}/$profile/$bin" -output "$app/Contents/MacOS/$bin"
  else
    cp "target/$profile/$bin" "$app/Contents/MacOS/"
  fi
done
cp assets/CAMP.icns assets/sounds/*.wav assets/robots/*.png LICENSE NOTICE.md crates/camp-app/ui/fonts/OFL.txt "$app/Contents/Resources/"
completions=$app/Contents/Resources/completions
mkdir "$completions"
"$app/Contents/MacOS/camp" completions zsh >"$completions/_camp"
"$app/Contents/MacOS/camp" completions bash >"$completions/camp.bash"
"$app/Contents/MacOS/camp" completions fish >"$completions/camp.fish"
cat >"$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>$id</string>
  <key>CFBundleName</key><string>$name</string>
  <key>CFBundleExecutable</key><string>camp-app</string>
  <key>CFBundleIconFile</key><string>CAMP</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$build</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSAppleEventsUsageDescription</key><string>CAMP switches to the terminal tab of the session you click.</string>
</dict>
</plist>
PLIST
if [[ -n ${CAMP_DATA_DIR:-} ]]; then
  plutil -insert LSEnvironment -json '{}' "$app/Contents/Info.plist"
  plutil -insert LSEnvironment.CAMP_STATE_DIR -string "$CAMP_DATA_DIR/state" "$app/Contents/Info.plist"
  plutil -insert LSEnvironment.CAMP_CONFIG_DIR -string "$CAMP_DATA_DIR/config" "$app/Contents/Info.plist"
fi
# Signed for this Mac only; notifications need a signature.
codesign --force --deep --sign - "$app"
echo "Built $app"
