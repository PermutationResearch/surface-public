#!/bin/sh
# Builds the runner Surface starts in an iOS Simulator, from Runner.swift,
# Server.swift and the XCTest files that come with Xcode, without an Xcode project.
#   sh build.sh <folder for the result>
set -eu
out=${1:?folder for the result}
here=$(cd "$(dirname "$0")" && pwd)
platform=$(xcrun --sdk iphonesimulator --show-sdk-platform-path)
developer=$platform/Developer
arch=$(uname -m)
rm -rf "$out"
mkdir -p "$out"
app=$out/SurfaceRunner-Runner.app
cp -R "$developer/Library/Xcode/Agents/XCTRunner.app" "$app"
mv "$app/XCTRunner" "$app/SurfaceRunner-Runner"
plutil -replace CFBundleExecutable -string SurfaceRunner-Runner "$app/Info.plist"
plutil -replace CFBundleName -string SurfaceRunner-Runner "$app/Info.plist"
plutil -replace CFBundleIdentifier -string dev.surface.runner.xctrunner "$app/Info.plist"
# Without a launch screen iOS runs it in a small screen of old phones.
plutil -replace UILaunchScreen -dictionary "$app/Info.plist"
mkdir -p "$app/Frameworks" "$app/PlugIns/SurfaceRunner.xctest"
# Every testing framework Xcode has for the Simulator, as XCTest loads several.
cp -R "$developer/Library/Frameworks/"*.framework "$app/Frameworks/"
for framework in XCTestCore XCUnit XCTAutomationSupport XCTestSupport; do
  cp -R "$developer/Library/PrivateFrameworks/$framework.framework" "$app/Frameworks/"
done
cp "$developer/usr/lib/libXCTestSwiftSupport.dylib" "$developer/usr/lib/lib_TestingInterop.dylib" "$app/Frameworks/" 2>/dev/null || cp "$developer/usr/lib/libXCTestSwiftSupport.dylib" "$app/Frameworks/"
bundle=$app/PlugIns/SurfaceRunner.xctest
xcrun --sdk iphonesimulator swiftc -O -parse-as-library -emit-library \
  -target "$arch-apple-ios17.0-simulator" -module-name SurfaceRunner \
  -F "$developer/Library/Frameworks" -I "$developer/usr/lib" -L "$developer/usr/lib" \
  -framework XCTest -framework XCUIAutomation \
  -Xlinker -rpath -Xlinker @loader_path/../../Frameworks -Xlinker -rpath -Xlinker @executable_path/Frameworks \
  "$here/Runner.swift" "$here/Server.swift" -o "$bundle/SurfaceRunner"
cat > "$bundle/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>dev.surface.runner</string>
  <key>CFBundleExecutable</key><string>SurfaceRunner</string>
  <key>CFBundleName</key><string>SurfaceRunner</string>
  <key>CFBundlePackageType</key><string>BNDL</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>CFBundleSupportedPlatforms</key><array><string>iPhoneSimulator</string></array>
</dict></plist>
PLIST
codesign --force --sign - "$bundle" >/dev/null 2>&1
codesign --force --deep --sign - "$app" >/dev/null 2>&1
cat > "$out/SurfaceRunner.xctestrun" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>SurfaceRunner</key><dict>
    <key>TestHostPath</key><string>__TESTROOT__/SurfaceRunner-Runner.app</string>
    <key>TestBundlePath</key><string>__TESTHOST__/PlugIns/SurfaceRunner.xctest</string>
    <key>TestHostBundleIdentifier</key><string>dev.surface.runner.xctrunner</string>
    <key>IsUITestBundle</key><true/>
    <key>IsXCTRunnerHostedTestBundle</key><true/>
    <key>UseUITargetAppProvidedByTests</key><true/>
    <key>TestingEnvironmentVariables</key><dict/>
    <key>EnvironmentVariables</key><dict/>
  </dict>
  <key>__xctestrun_metadata__</key><dict><key>FormatVersion</key><integer>1</integer></dict>
</dict></plist>
PLIST
echo "$out"
