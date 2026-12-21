#!/bin/sh
# Compile two tiny development inputs. The ZIPs exercise member selection only.
# They have no signing, packaging resources or manifests for installation.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
mkdir -p sample/android/app sample/android/content sample/android/os sample/android/view sample/android/widget out
echo 'package android.os; public class Bundle {}' > sample/android/os/Bundle.java
echo 'package android.content; public class Context {}' > sample/android/content/Context.java
echo 'package android.view; public class View {}' > sample/android/view/View.java
echo 'package android.widget; public class TextView extends android.view.View {public TextView(android.content.Context c) {} public void setText(CharSequence s) {}}' > sample/android/widget/TextView.java
echo 'package android.app; public class Activity extends android.content.Context {protected void onCreate(android.os.Bundle b) {} public void setContentView(android.view.View v) {}}' > sample/android/app/Activity.java
javac --release 8 -Xlint:-options -g:none -d out sample/android/*/*.java "$root/scripts/preview-fixtures/Welcome.java"
d8 --classpath out --output out out/demo/Welcome.class
xcrun --sdk iphoneos clang -target arm64-apple-ios16.0 -fmodules -fmodules-cache-path=$PWD/modulecache -O1 -framework UIKit -framework Foundation -Wl,-no_fixup_chains -o out/Welcome "$root/scripts/preview-fixtures/Welcome.m"
python3 -B -S - "$root" <<'PY'
from pathlib import Path
import plistlib
import sys
from zipfile import ZipFile, ZIP_DEFLATED

sys.path.insert(0, sys.argv[1])
from surface_app.importers import read_spec
from surface_app.simulator import Simulator
from surface_app.builds import preview

for platform, source, suffix, arc in [
    ('Android','out/classes.dex','.apk','classes.dex'),
    ('iOS','out/Welcome','.ipa','Payload/Welcome.app/Welcome')
]:
    target = Path('Welcome'+suffix)
    with ZipFile(target,'w',ZIP_DEFLATED) as package:
        package.write(source,arc)
        if platform == 'iOS':
            package.writestr('Payload/Welcome.app/Info.plist',plistlib.dumps({'CFBundleExecutable':'Welcome'}))
    sim = Simulator({'spec':read_spec(target)})
    assert 'Hello from '+platform in [n['label'] for n in sim.nodes]
    # The label must originate in the executable.
    alternate = preview(Path(source).read_bytes().replace(b'Hello from',b'Built with'))
    assert 'Built with '+platform in [n['label'] for n in Simulator({'spec':alternate}).nodes]
    print(platform, 'compiled label and alternate string passed')
for data in [b'PK',b'dex\n035\0',b'not an image']:
    try:
        preview(data)
    except ValueError:
        continue
    raise AssertionError('Malformed preview accepted')
print('Invalid inputs rejected')
PY
