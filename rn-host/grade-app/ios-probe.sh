#!/bin/bash
# Builds ios-probe.swift, runs it in a booted iOS simulator and prints what iOS
# says. Needs Xcode. It runs until the app is closed or Ctrl-C.
#   bash ios-probe.sh [simulator id]
set -euo pipefail
device=${1:-booted}
cd "$(dirname "$0")"
folder=$(mktemp -d)
trap 'xcrun simctl uninstall "$device" dev.surface.probe 2> /dev/null || true; rm -rf "$folder"' EXIT
app=$folder/Probe.app
mkdir "$app"
# Compiled as main.swift, the one file name that may hold top-level code.
cp ios-probe.swift "$folder/main.swift"
xcrun --sdk iphonesimulator swiftc -target "$(uname -m)-apple-ios17.0-simulator" "$folder/main.swift" -o "$app/Probe"
cat > "$app/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>dev.surface.probe</string>
  <key>CFBundleName</key><string>Probe</string>
  <key>CFBundleExecutable</key><string>Probe</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>CFBundleShortVersionString</key><string>1</string>
  <key>MinimumOSVersion</key><string>17.0</string>
  <key>UIDeviceFamily</key><array><integer>1</integer></array>
  <key>UILaunchScreen</key><dict/>
  <key>UISupportedInterfaceOrientations</key><array>
    <string>UIInterfaceOrientationPortrait</string>
    <string>UIInterfaceOrientationLandscapeLeft</string>
    <string>UIInterfaceOrientationLandscapeRight</string>
  </array>
</dict></plist>
PLIST
codesign --sign - --force "$app" 2> /dev/null
xcrun simctl install "$device" "$app"
xcrun simctl launch --console "$device" dev.surface.probe
