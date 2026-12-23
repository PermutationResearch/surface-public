#!/bin/sh
# The whole service: two small models on this computer read and see the
# phone's screen, and Claude Opus 5.5 decides each step from what they tell it.
#   PaddleOCR-VL-1.8  the text and where it is, at every step
#   VisionPsy2-850M   what is selected, on top or in a picture, and questions
# Claude is reached through the Claude Code program, signed in once with
# `claude auth login`, so your Claude subscription pays. Set CLAUDE_CODE to
# the program when it is not on the PATH.
set -eu
here=$(dirname "$0")
surface=${SURFACE:-surface}
claude=${CLAUDE_CODE:-claude}
if ! "$claude" auth status 2>/dev/null | grep -q '"loggedIn": true'; then
  echo "Sign Claude Code in first: $claude auth login --claudeai" >&2
  exit 1
fi
models=${PHONE_AGENT_MODELS:-/Volumes/LaCie/surface-models}
for file in PaddleOCR-VL-1.8-GGUF.gguf PaddleOCR-VL-1.8-GGUF-mmproj.gguf VisionPsy2-850M-q4_k_m-imat.gguf mmproj-VisionPsy2-850M-q8.gguf; do
  [ -f "$models/$file" ] || { echo "$models/$file is missing. Set PHONE_AGENT_MODELS to the folder that has it." >&2; exit 1; }
done
logs=${PHONE_AGENT_DIR:-var/phone-agent}
mkdir -p "$logs"
PHONE_AGENT_OCR_PORT=8795 "$here/ocr.sh" paddle > "$logs/paddle.log" 2>&1 &
reader=$!
PHONE_AGENT_OCR_PORT=8796 "$here/ocr.sh" psy > "$logs/eyes.log" 2>&1 &
eyes=$!
trap 'kill $reader $eyes 2>/dev/null' EXIT INT TERM
echo "Loading the two small models. From a slow disk this takes a few minutes."
for port in 8795 8796; do
  until curl -sf "http://127.0.0.1:$port/health" > /dev/null; do
    kill -0 $reader 2>/dev/null && kill -0 $eyes 2>/dev/null || { echo "A small model did not start. See $logs/paddle.log and $logs/eyes.log." >&2; exit 1; }
    sleep 2
  done
done
program=$(printf %s "$claude" | sed 's/[\\"]/\\&/g')
opus="{\"kind\": \"claude-code\", \"model\": \"claude-opus-5-5\", \"program\": \"$program\"}"
export PHONE_AGENT_MODEL="${PHONE_AGENT_MODEL:-$opus}"
# PHONE_AGENT_FAST can name a faster model for the ordinary moves. Through
# Claude Code, Haiku 5.5 was no faster than Opus and chose worse ways, so
# Opus decides every step unless it is set.
export PHONE_AGENT_OCR='{"kind": "paddle", "url": "http://127.0.0.1:8795/v1"}'
export PHONE_AGENT_EYES='{"kind": "openai", "model": "eyes", "url": "http://127.0.0.1:8796/v1"}'
"$surface" agent serve
