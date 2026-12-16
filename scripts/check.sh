#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export SURFACE_OPTCHAT_URL=''
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked --offline -- -D warnings
cargo test --workspace --locked --offline
cargo test --release --locked --offline -p surface-optchat -- --nocapture
cargo build --locked --offline --release -p surface-cli
bin="${CARGO_TARGET_DIR:-target}/release/surface"
"$bin" run --script examples/condo/check-ticket.json
"$bin" chat
"$bin" bench --sessions 100
python3 scripts/test-server.py "$bin" -v
node scripts/wasm-parity.mjs
if [[ "${SURFACE_BROWSER_TEST:-0}" == 1 ]]; then
  node scripts/test-canvas.cjs "$bin"
fi
