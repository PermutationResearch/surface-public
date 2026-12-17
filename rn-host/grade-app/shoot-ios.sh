#!/bin/bash
# Shows a screen in Expo Go in the booted iOS simulator and photographs it.
#   bash shoot-ios.sh <Screen> <picture.png> [simulator id]
# The screen is one that index.js imports. Run `npm install` here first. The
# picture is taken once two in a row are the same.
set -euo pipefail
screen=$1
picture=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
device=${3:-booted}
port=${PORT:-8099}
cd "$(dirname "$0")"
log=$(mktemp)
node copy-screen.mjs > /dev/null
xcrun simctl terminate "$device" host.exp.Exponent 2> /dev/null || true
CI=1 EXPO_PUBLIC_SCREEN=$screen npx expo start --localhost --port "$port" --clear > "$log" 2>&1 &
server=$!
trap 'pkill -P $server 2> /dev/null || true; kill $server 2> /dev/null || true; rm -f "$log"' EXIT

until curl -s "localhost:$port/status" | grep -q running; do
  kill -0 $server 2> /dev/null || { cat "$log" >&2; exit 1; }
  sleep 1
done
xcrun simctl openurl "$device" "exp://127.0.0.1:$port?__expo_disable_fab=1&__expo_disable_auto_launch=1&__expo_disable_onboarding=1"
for _ in $(seq 120); do grep -q Bundled "$log" && break; sleep 1; done
grep -q Bundled "$log" || { echo "The simulator never asked for the app" >&2; exit 1; }
last=
for _ in $(seq 20); do
  sleep 2
  xcrun simctl io "$device" screenshot --mask=ignored "$picture" > /dev/null 2>&1
  now=$(md5 -q "$picture")
  [ "$now" = "$last" ] && { echo "$screen: $picture"; exit 0; }
  last=$now
done
echo "$screen never came to rest" >&2
exit 1
