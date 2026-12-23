#!/usr/bin/env bash
# A separate, local iOS VM and Surface server. No updates on launch.
set -euo pipefail
cd "$(dirname "$0")/.."
version=3.1.1
base=ca6644837e20ada2c931de0c5a9ed4bafee5ae6e
digest=a3bc0acb07cd95f6994ba9f3ab21a378caf31436884e8ef58f18cb0e9e7959d9
upstream=https://github.com/Lakr233/vphone-cli
root=${SURFACE_IOS_HOME:-/Volumes/SurfaceAndroid/surface-vphone}
if [[ -z ${SURFACE_IOS_HOME:-} ]]; then
  if [[ -d /Volumes/SurfaceIOS/surface-vphone ]]; then
    root=/Volumes/SurfaceIOS/surface-vphone
  elif [[ -d /Volumes/LaCie/SurfaceIOS.sparsebundle ]]; then
    echo "Mount /Volumes/LaCie/SurfaceIOS.sparsebundle or set SURFACE_IOS_HOME." >&2
    exit 1
  fi
fi
name=${SURFACE_IOS_MACHINE:-Surface16}
cache=${SURFACE_IOS_IPSWS:-"$root/ipsws"}
log="$root/$name.log"
source_dir="$root/source"
runtime="$root/runtime"
archive="$root/VPhone-$version.zip"
if [[ "$root" == /Volumes/SurfaceAndroid/surface-vphone || "$root" == /Volumes/SurfaceIOS/surface-vphone ]]; then
  if [[ -z ${SURFACE_IOS_IPSWS:-} && -d /Volumes/LaCie/Surface-vphone-ipsws ]]; then
    cache=/Volumes/LaCie/Surface-vphone-ipsws
  fi
  # The pinned host starts its 30 s timer before vphone-hv has loaded.
  # Keep just the executable bundle on the SSD, beside no VM state.
  runtime="$HOME/Library/Application Support/Surface/vphone-$version"
  original=/Volumes/SurfaceAndroid/surface-vphone
  if [[ ! -e "$source_dir" && -d "$original/source/.git" ]]; then
    source_dir="$original/source"
  fi
  if [[ ! -f "$archive" && -f "$original/VPhone-$version.zip" ]]; then
    archive="$original/VPhone-$version.zip"
  fi
fi
# A home moved elsewhere can do without a host of its own.
if [[ ! -e "$runtime" && -d "$HOME/Library/Application Support/Surface/vphone-$version" ]]; then
  runtime="$HOME/Library/Application Support/Surface/vphone-$version"
fi
bundle="$runtime/VPhone.bundle"
built="$source_dir/.build/XcodeBundle/Build/Products/Debug/VPhone.bundle"
case ${SURFACE_IOS_APP:-standalone} in
  standalone) bin=./surface ;;
  rust) bin="${CARGO_TARGET_DIR:-target}/release/surface" ;;
  *) echo "Use SURFACE_IOS_APP=standalone or rust." >&2; exit 1 ;;
esac

fail() { echo "$*" >&2; exit 1; }
[[ "$root" = /* && "$root" != / ]] || fail "Set SURFACE_IOS_HOME to an absolute directory."
[[ "$name" =~ ^[A-Za-z0-9_-][A-Za-z0-9_.-]*$ ]] || fail "Invalid iPhone machine name."
export VPHONE_ROOT="$root" VPHONE_LIBRARY_ROOT="$root/library"
export SURFACE_IOS_VM_SOCKET="$VPHONE_LIBRARY_ROOT/$name/vphone.sock"
export SURFACE_IOS_SIMULATORS=""

# Whether the VM runs. A host that crashed leaves its socket behind, which goes
# away here once nothing answers on it and nothing uses the disk.
running() {
  [[ -S "$SURFACE_IOS_VM_SOCKET" ]] || return 1
  local answer=0
  python3 -B -c 'import sys; from pathlib import Path; from surface_app.machines import running
sys.exit(0 if running(Path(sys.argv[1])) else 3)' "$VPHONE_LIBRARY_ROOT/$name" || answer=$?
  [[ $answer == 3 ]] || return 0
  rm -f "$SURFACE_IOS_VM_SOCKET"
  return 1
}
# Held until this script and the programs it runs have ended, however they end.
lock_setup() {
  mkdir -p "$root"
  exec 9>> "$root/$name.setup.lock"
  python3 -c 'import fcntl, sys, time
for _ in range(20):
    try:
        sys.exit(fcntl.flock(9, fcntl.LOCK_EX | fcntl.LOCK_NB))
    except BlockingIOError:
        time.sleep(.1)
sys.exit(1)' || fail "Setup of $name is already in progress."
}
prepare() {
  mkdir -p "$root/tmp" "$root/cache" "$VPHONE_LIBRARY_ROOT"
  export TMPDIR="$root/tmp/" XDG_CACHE_HOME="$root/cache"
}
check_fork() {
  [[ -d "$source_dir/.git" ]] || fail "Run $0 fork first."
  git -C "$source_dir" merge-base --is-ancestor "$base" HEAD ||
    fail "The source fork must descend from $base."
}
run_cli() (
  prepare || exit 1
  # Select a local build explicitly so a failed compilation cannot switch hosts.
  case ${SURFACE_IOS_HOST:-release} in
    release)
      if [[ ! -d "$bundle" && -d "$root/runtime/VPhone.bundle" ]]; then
        mkdir -p "$runtime"
        ditto "$root/runtime/VPhone.bundle" "$bundle" || exit 1
      fi
      if [[ "$runtime" != "$root/runtime" && -d "$bundle" ]]; then
        codesign --verify --deep --strict "$bundle" || exit 1
      fi
      ;;
    source) check_fork || exit 1; bundle=$built ;;
    *) fail "Use SURFACE_IOS_HOST=source or release." ;;
  esac
  export VPHONE_CLI="$bundle/Contents/MacOS/vphone-cli"
  [[ -x "$VPHONE_CLI" ]] || { fail "Missing $VPHONE_CLI. Run $0 runtime or $0 build-host."; exit 1; }
  if [[ "$1" == dfu-check ]]; then
    python3 scripts/ios-preflight.py probe
  elif [[ "$1" == restore-prepared ]]; then
    python3 scripts/ios-external-restore.py "$name"
  else
    cd "$root" || exit 1
    "$VPHONE_CLI" "$@"
  fi
)
prepare_restore_host() {
  prepare
  export SURFACE_RESTORE_HOST="$runtime/standalone/vphone-hv"
  if [[ ! -x "$SURFACE_RESTORE_HOST" ]]; then
    check_fork
    make -C "$source_dir/VPhoneHypervisor" -j2 OUT="$runtime/standalone"
  fi
  codesign --verify --strict "$SURFACE_RESTORE_HOST"
}
restore_prepared() {
  umask 077
  if [[ -f "$root/$name.restore.log" ]] && grep -Fxq 'DONE' "$root/$name.restore.log"; then
    fail "Restore already completed. Check status before continuing."
  fi
  prepare_restore_host
  echo '=== Restore phase ===' >> "$log"
  if ! run_cli restore-prepared > "$root/$name.restore.log" 2>&1; then
    echo "Error: restore failed. See $root/$name.restore.log" | tee -a "$log" >&2
    return 1
  fi
  install_restored
}
install_restored() {
  umask 077
  local vm="$VPHONE_LIBRARY_ROOT/$name"
  [[ -s "$vm/Disk.img" && -s "$vm/PatchReceipt.plist" && -s "$vm/nvram.bin" && -s "$vm/SEPStorage" ]] &&
    grep -Fxq 'DONE' "$root/$name.restore.log" ||
    fail "A completed restore and saved VM state are required for installation."
  ! running || fail "Stop $name before installation."
  echo '=== CFW install (host-mount) ===' >> "$log"
  if ! run_cli cfw install "$name" >> "$root/$name.install.log" 2>&1; then
    echo "Error: installation failed. See $root/$name.install.log" | tee -a "$log" >&2
    return 1
  fi
  echo 'CFW VM created. Run the launcher with start.' | tee -a "$log"
}
# Finish a saved install. Downloads and restores nothing.
resume() {
  if running; then exec scripts/ios-vm.sh check; fi
  lock_setup
  [[ -f "$root/$name.restore.log" ]] || fail "A completed restore is required. No firmware was changed."
  if ! tail -c 8192 "$log" 2>/dev/null | grep -Fq 'CFW VM created.'; then
    echo 'Stay at the Mac to approve guest disk mounts as they appear.'
    install_restored
  fi
  echo '=== First boot check ===' >> "$log"
  # The iPhone outlives this script, so it must not keep the lock.
  if ! (exec 9>&-; start && scripts/ios-vm.sh check); then
    echo 'Error: first boot was not verified. Check VM status.' | tee -a "$log" >&2
    return 1
  fi
  echo 'CFW VM created. Surface live check passed.' >> "$log"
}
start() {
  if ! running; then
    run_cli vm launch "$name" --detach
  fi
}
serve() {
  [[ -x "$bin" ]] || fail "Run $0 build first."
  if [[ "$bin" == ./surface ]]; then
    export SURFACE_IOS_HOME="$root" SURFACE_IOS_MACHINE="$name" SURFACE_IOS_IPSWS="$cache"
    exec "$bin" serve --bind "127.0.0.1:${SURFACE_IOS_PORT:-8788}" --adb off --local-dashboard
  fi
  export SURFACE_IOS_PROGRESS_STDIN=1
  exec "$bin" serve --bind "127.0.0.1:${SURFACE_IOS_PORT:-8788}" --adb off --local-dashboard \
    < <(exec python3 scripts/ios-progress.py "$VPHONE_LIBRARY_ROOT/$name" "$cache" "$log")
}

# These keep or put back the disk, which only holds together while nothing runs.
stopped() {
  [[ -d "$VPHONE_LIBRARY_ROOT/$name" ]] || fail "There is no iPhone named $name."
  ! running || fail "Stop $name first."
  lock_setup
}

case ${1:-help} in
  copy)
    copy=${2:-}
    [[ "$copy" =~ ^[A-Za-z0-9_][A-Za-z0-9_.-]*$ ]] || fail "Name the copy: $0 copy Surface16-2"
    [[ ! -e "$VPHONE_LIBRARY_ROOT/$copy" ]] || fail "$copy already exists."
    stopped
    # With the same identity the two could not run side by side.
    run_cli vm clone "$name" "$copy" --new-identity
    echo "Start it with: SURFACE_IOS_MACHINE=$copy $0 start"
    ;;
  keep|back)
    [[ -n ${2:-} ]] || fail "Name the saved state: $0 $1 clean"
    stopped
    if [[ "$1" == keep ]]; then
      run_cli vm snapshot create "$name" "$2"
    elif [[ ${3:-} == --sure ]]; then
      run_cli vm snapshot revert "$name" "$2" --force
    else
      # The host asks first, and without a terminal it would wait for ever.
      [[ -t 0 ]] || fail "This drops all that changed since. Add --sure: $0 back $2 --sure"
      run_cli vm snapshot revert "$name" "$2"
    fi
    ;;
  kept) run_cli vm snapshot list "$name" ;;
  fork)
    prepare
    if [[ ! -e "$source_dir" ]]; then
      git clone --single-branch --depth 1 --branch "$version" "$upstream.git" "$source_dir"
      [[ "$(git -C "$source_dir" rev-parse HEAD)" = "$base" ]] || fail "Unexpected upstream commit."
      git -C "$source_dir" switch -c "codex/surface-ios-$version"
    fi
    check_fork
    git -C "$source_dir" log -1 --format='%H %s'
    ;;
  runtime)
    prepare
    if [[ ! -f "$archive" ]]; then
      curl -fL --retry 3 -o "$archive.part" "$upstream/releases/download/$version/VPhone-$version.zip"
      mv "$archive.part" "$archive"
    fi
    echo "$digest  $archive" | shasum -a 256 -c -
    if [[ ! -e "$bundle" ]]; then
      mkdir -p "$runtime"
      ditto -x -k "$archive" "$runtime"
    fi
    codesign --verify --deep --strict "$bundle"
    SURFACE_IOS_HOST=release run_cli host preflight
    ;;
  build-host)
    prepare
    check_fork
    zsh "$source_dir/scripts/build-bundle.zsh"
    SURFACE_IOS_HOST=source run_cli host preflight
    ;;
  build)
    if [[ "$bin" == ./surface ]]; then
      "$bin" --help >/dev/null
      echo "Standalone Surface is ready. No build required."
    else
      cargo build --locked --release -p surface-cli
    fi
    ;;
  dfu-check) run_cli dfu-check ;;
  restore-prepared) lock_setup; restore_prepared ;;
  install) lock_setup; install_restored ;;
  resume) resume ;;
  create|create-cached)
    [[ ! -e "$VPHONE_LIBRARY_ROOT/$name" ]] || fail "$name already exists. Use status or start."
    [[ "$cache" = /* ]] || fail "Set SURFACE_IOS_IPSWS to an absolute directory."
    lock_setup
    run_cli host preflight
    if [[ "$1" == create-cached ]]; then
      archives=$(python3 scripts/ios-preflight.py archives "$cache")
      sources=(--iphone-source "${archives%%$'\n'*}" --cloudos-source "${archives#*$'\n'}")
    else
      mkdir -p "$cache"
      sources=(--iphone-version 26.6.2)
    fi
    gpu="$root/gpu-drivers/26.4_23E5207q/AppleParavirtGPUMetalIOGPUFamily.bundle"
    if [[ "$1" == create-cached && -d "$gpu" && "$root" == /Volumes/* ]]; then
      # With the donor already cached, keep only latency-sensitive state on the SSD.
      umask 077
      prepare_restore_host
      run_cli vm new "$name" --cpu 2 --memory 2048 --disk-size 32
      echo '=== fw prepare ===' > "$log"
      run_cli fw prepare "$name" --device iPhone17,3 "${sources[@]}" \
        --gpu-driver-bundle "$gpu" --ipsw-cache "$cache" >> "$log" 2>&1
      echo '=== fw patch ===' >> "$log"
      run_cli fw patch "$name" >> "$log" 2>&1
      restore_prepared
      exit 0
    fi
    run_cli dfu-check
    run_cli vm create "$name" --device iPhone17,3 "${sources[@]}" \
      --cpu 4 --memory 4096 --disk-size 32 --no-template --ipsw-cache "$cache" 2>&1 | tee "$log"
    ;;
  status) run_cli vm list ;;
  check)
    running || fail "Start $name before checking it."
    [[ -x "$bin" ]] || fail "Run $0 build first."
    export SURFACE_IOS_HOME="$root" SURFACE_IOS_MACHINE="$name"
    exec "$bin" ios check
    ;;
  start) start ;;
  serve) serve ;;
  up) start; serve ;;
  stop) run_cli vm stop "$name" ;;
  *) echo "Usage: $0 {fork|runtime|build-host|build|dfu-check|create|create-cached|restore-prepared|install|resume|status|check|start|serve|up|stop|copy NAME|keep NAME|back NAME [--sure]|kept}"
     [[ ${1:-help} == help ]] ;;
esac
