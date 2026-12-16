#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p .build
if [[ ! -x .build/vision || Vision.swift -nt .build/vision ]]; then
  swiftc Vision.swift -o .build/vision
fi
exec node server.mjs
