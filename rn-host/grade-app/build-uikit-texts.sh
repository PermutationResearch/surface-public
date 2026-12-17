#!/bin/sh
# Builds uikit-texts for this Mac. It needs Xcode, and no iOS Simulator.
set -eu
cd "$(dirname "$0")"
sdk=$(xcrun --sdk macosx --show-sdk-path)
ios="$sdk/System/iOSSupport"
xcrun swiftc -O -target "$(uname -m)-apple-ios17.0-macabi" -sdk "$sdk" \
  -Fsystem "$ios/System/Library/Frameworks" -I "$ios/usr/lib/swift" -L "$ios/usr/lib/swift" \
  -Xlinker -sectcreate -Xlinker __TEXT -Xlinker __info_plist -Xlinker uikit-texts.plist \
  uikit-texts.swift -o uikit-texts
