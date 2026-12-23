#!/bin/sh
# One optional full iPhone alongside Surface's independent native sessions.
set -eu
cd "$(dirname "$0")/.."
export SURFACE_IOS_MACHINE="${SURFACE_IOS_MACHINE:-SurfaceLocal16}"
# The VM needs fast random I/O. It runs from the internal SSD, or stays on the
# LaCie with what it changes and reads kept on the SSD: see scripts/ios-disk.py.
ssd_home="$HOME/Library/Application Support/Surface/ios"
parked_home=/Volumes/SurfaceIOS/surface-vphone-parked
if [ -z "${SURFACE_IOS_HOME:-}" ]; then
  if [ -f "$ssd_home/library/$SURFACE_IOS_MACHINE/config.plist" ]; then
    export SURFACE_IOS_HOME="$ssd_home"
  elif [ -f "$parked_home/library/$SURFACE_IOS_MACHINE/config.plist" ]; then
    export SURFACE_IOS_HOME="$parked_home"
  fi
fi
export SURFACE_OPTCHAT_DIR="${SURFACE_OPTCHAT_DIR:-var/surface-local}"
export SURFACE_METAL="${SURFACE_METAL:-1}"
if [ -z "${SURFACE_ANDROID_HOME:-}" ] && [ -f /Volumes/SurfaceAndroid/surface-local/phone-1.json ]; then
  SURFACE_ANDROID_HOME=/Volumes/SurfaceAndroid/surface-local
fi
export SURFACE_ANDROID_HOME="${SURFACE_ANDROID_HOME:-$PWD/var/android-local}"
case "${1:-serve}" in
  android) shift; exec python3 -B scripts/local-phone.py "$@" ;;
  serve) exec ./surface serve --local-dashboard --bind "127.0.0.1:${SURFACE_IOS_PORT:-8795}" --adb "${SURFACE_ADB:-adb}" --ios-on-demand ;;
  start|status|check|stop)
    bin="${CARGO_TARGET_DIR:-target}/release/surface"
    [ -x "$bin" ] || { echo 'Run cargo build --locked --release -p surface-cli first.' >&2; exit 1; }
    exec "$bin" ios "$1" ;;
  *) echo 'Usage: scripts/surface-local.sh [serve|start|status|check|stop|android start|android status|android check|android stop]' >&2; exit 2 ;;
esac
