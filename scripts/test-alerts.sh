#!/bin/bash
# Build and open "dist/CAMP Test.app", which sends one made-up alert of each kind
# with your chosen sounds and then quits. Open it again to repeat. It leaves the
# real CAMP and its data alone.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build -p camp-app
app="dist/CAMP Test.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/debug/camp-app "$app/Contents/MacOS/"
cp assets/CAMP.icns assets/sounds/*.wav assets/robots/*.png "$app/Contents/Resources/"
cat >"$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>dev.camp.CAMP.test-alerts</string>
  <key>CFBundleName</key><string>CAMP Test</string>
  <key>CFBundleExecutable</key><string>camp-app</string>
  <key>CFBundleIconFile</key><string>CAMP</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0</string>
  <key>CFBundleVersion</key><string>0</string>
  <key>LSUIElement</key><true/>
  <key>LSEnvironment</key>
  <dict>
    <key>CAMP_TEST_ALERTS</key><string>1</string>
    <key>CAMP_STATE_DIR</key><string>$PWD/dist/test-state</string>
  </dict>
</dict>
</plist>
PLIST
codesign --force --deep --sign - "$app"
open -g --stderr "$PWD/dist/test-alerts.log" "$app"
echo "Opened $app. Allow its notifications if macOS asks."
