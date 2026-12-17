#!/bin/bash
# Install the Surface simulator on this Mac and start it on 127.0.0.1:8787.
set -euo pipefail

if [ "$(uname -s)" != "Darwin" ]; then
  echo "Surface install runs on macOS. This machine is $(uname -s)."
  exit 1
fi

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

if ! command -v cargo >/dev/null 2>&1; then
  echo "cargo is not on PATH. Install Rust from https://rustup.rs and run this again."
  exit 1
fi

# An editor rustc workspace wrapper can pad the binary to several times its size.
RUSTC_WORKSPACE_WRAPPER= cargo build --locked --release --target-dir "$ROOT/target" -p surface-cli
mkdir -p "$HOME/.local/bin"
temp_binary="$(mktemp "$HOME/.local/bin/.surface.XXXXXX")"
install -m 755 "$ROOT/target/release/surface" "$temp_binary"
mv -f "$temp_binary" "$HOME/.local/bin/surface"

LABEL="com.surface.simulator"
PLIST="$HOME/Library/LaunchAgents/${LABEL}.plist"
mkdir -p "$HOME/Library/LaunchAgents"
cat > "$PLIST" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>${LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>${HOME}/.local/bin/surface</string>
    <string>serve</string>
    <string>--bind</string>
    <string>127.0.0.1:8787</string>
    <string>--apps</string>
    <string>${ROOT}/examples</string>
  </array>
  <key>WorkingDirectory</key>
  <string>${ROOT}</string>
  <!-- A login service gets only the system folders in PATH. Homebrew's are added
       so that an adb installed there is found when there is no Android SDK. -->
  <key>EnvironmentVariables</key>
  <dict>
    <key>PATH</key>
    <string>/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin</string>
  </dict>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>StandardOutPath</key>
  <string>${HOME}/Library/Logs/surface.log</string>
  <key>StandardErrorPath</key>
  <string>${HOME}/Library/Logs/surface.log</string>
</dict>
</plist>
EOF

DOMAIN="gui/$(id -u)"
launchctl bootout "$DOMAIN" "$PLIST" 2>/dev/null || true
launchctl bootstrap "$DOMAIN" "$PLIST"
launchctl enable "$DOMAIN/${LABEL}"

echo "Surface is running at http://127.0.0.1:8787/canvas"
echo "Canvas token file: $ROOT/var/optchat/access-token"
echo "Binary: $HOME/.local/bin/surface"
echo "Log: $HOME/Library/Logs/surface.log"
