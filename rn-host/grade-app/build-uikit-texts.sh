#!/bin/sh
# Builds uikit-texts. It needs Xcode.
#   sh build-uikit-texts.sh        for this Mac, with no simulator: uikit-texts
#   sh build-uikit-texts.sh ios    for the iOS Simulator: uikit-texts-ios, run with
#                                  xcrun simctl spawn booted "$PWD/uikit-texts-ios" texts.json out.png out.json
set -eu
cd "$(dirname "$0")"
if [ "${1:-}" = ios ]; then
  xcrun --sdk iphonesimulator swiftc -O -target "$(uname -m)-apple-ios17.0-simulator" \
    uikit-texts.swift -o uikit-texts-ios
  exit
fi
sdk=$(xcrun --sdk macosx --show-sdk-path)
ios="$sdk/System/iOSSupport"
xcrun swiftc -O -target "$(uname -m)-apple-ios17.0-macabi" -sdk "$sdk" \
  -Fsystem "$ios/System/Library/Frameworks" -I "$ios/usr/lib/swift" -L "$ios/usr/lib/swift" \
  -Xlinker -sectcreate -Xlinker __TEXT -Xlinker __info_plist -Xlinker uikit-texts.plist \
  uikit-texts.swift -o uikit-texts
