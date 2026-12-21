#!/bin/sh
# Local development builds. The IPA has no provisioning profile.
set -eu
src=$(cd "$(dirname "$0")" && pwd)
dest=${1:?Output directory required}
mkdir -p "$dest"
dest=$(cd "$dest" && pwd)
android=${ANDROID_JAR:-"$ANDROID_HOME/platforms/android-34/android.jar"}
bt=${BUILD_TOOLS:-"$ANDROID_HOME/build-tools/34.0.0"}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
mkdir -p Payload/Split.app
export PATH="$bt:$PATH"
keytool -genkeypair -keystore debug.jks -alias debug -keyalg RSA -validity 30 -storepass android -keypass android -dname 'CN=Local Development'
build_apk() {
    name=$1
    shift
    mkdir "$name"
    cd "$name"
    if [ "$name" = Tally ]; then
        aapt2 compile --dir "$src/tally/res" -o res.zip
        aapt2 link -I "$android" --manifest "$src/tally/AndroidManifest.xml" --java . -o initial.apk res.zip
        set -- "$@" dev/surface/tally/R.java
    else
        aapt2 link -I "$android" --manifest "$src/AndroidManifest.xml" -o initial.apk
    fi
    javac --release 8 -Xlint:-options -encoding UTF-8 -classpath "$android" -d . "$@"
    d8 --lib "$android" --min-api 24 --output . dev/surface/*/*.class
    zip -q initial.apk classes.dex
    zipalign 4 initial.apk aligned.apk
    java -jar "$bt/lib/apksigner.jar" sign --ks ../debug.jks --ks-pass pass:android --out "$dest/$name.apk" aligned.apk
    java -jar "$bt/lib/apksigner.jar" verify --verbose "$dest/$name.apk"
    cd ..
}
build_apk Tally "$src/tally/TallyActivity.java"
build_apk Split "$src/SplitActivity.java"
xcrun --sdk iphoneos clang -target arm64-apple-ios16.0 -O1 -fmodules -fmodules-cache-path="$work/modules" -framework UIKit -framework Foundation -o Payload/Split.app/Split "$src/Split.m"
python3 - <<'PY'
import plistlib
with open('Payload/Split.app/Info.plist','wb') as f:
    plistlib.dump(dict(CFBundleName='Split',CFBundleDisplayName='Split check',
                       CFBundleIdentifier='dev.surface.split',CFBundleExecutable='Split',
                       CFBundlePackageType='APPL', CFBundleVersion='1',CFBundleShortVersionString='1.0',
                       LSRequiresIPhoneOS=True, UIDeviceFamily=[1],MinimumOSVersion='16.0',
                       CFBundleSupportedPlatforms=['iPhoneOS'], UILaunchScreen={}),f)
PY
zip -qr "$dest/Split.ipa" Payload
