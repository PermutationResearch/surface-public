#!/bin/sh
# Serve one of the two text readers on this computer. Both need llama.cpp.
#   ./ocr.sh paddle     PaddleOCR-VL-1.8: the text and where it is
#   ./ocr.sh psy        VisionPsy2-850M: the text only, in half the memory
set -eu
models=${PHONE_AGENT_MODELS:-/Volumes/LaCie/surface-models}
case ${1:-paddle} in
  # The places are special tokens, which are left out of the answer unless asked for.
  paddle) set -- PaddleOCR-VL-1.8-GGUF.gguf PaddleOCR-VL-1.8-GGUF-mmproj.gguf --special --image-max-tokens 2048 ;;
  psy) set -- VisionPsy2-850M-q4_k_m-imat.gguf mmproj-VisionPsy2-850M-q8.gguf --jinja --reasoning off ;;
  *) echo "use: ./ocr.sh paddle|psy" >&2; exit 2 ;;
esac
model=$1 eyes=$2
shift 2
exec llama-server -m "$models/$model" --mmproj "$models/$eyes" --host 127.0.0.1 --port "${PHONE_AGENT_OCR_PORT:-8795}" -c 8192 -np 1 --temp 0 "$@"
