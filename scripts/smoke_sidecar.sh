#!/usr/bin/env bash
# Start a real sidecar, send one request through the bundled client, and verify
# the recognized fixture text. Requires models/PP-OCRv6_*_small.onnx.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="${BIN:-$ROOT/target/release/rapidocr-rs}"
SOCK="${SOCK:-$ROOT/target/rapidocr-smoke-$$.sock}"
IMAGE="${IMAGE:-$ROOT/tests/fixtures/sample_en_zh.png}"
LOG="$ROOT/target/smoke-sidecar.log"

if [[ ! -x "$BIN" ]]; then
    echo "missing binary: $BIN (build with cargo build --release)" >&2
    exit 1
fi
if [[ ! -f "$ROOT/models/PP-OCRv6_det_small.onnx" ]]; then
    echo "missing models: run scripts/fetch_models.sh small first" >&2
    exit 1
fi
mkdir -p "$ROOT/target"
rm -f "$SOCK"

"$BIN" serve --socket "$SOCK" --models-dir "$ROOT/models" --tier small \
    >"$LOG" 2>&1 &
pid=$!
cleanup() {
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
    rm -f "$SOCK"
}
trap cleanup EXIT

for _ in $(seq 1 300); do
    if [[ -S "$SOCK" ]]; then
        break
    fi
    if ! kill -0 "$pid" 2>/dev/null; then
        echo "sidecar exited early:" >&2
        cat "$LOG" >&2
        exit 1
    fi
    sleep 0.1
done
if [[ ! -S "$SOCK" ]]; then
    echo "timed out waiting for sidecar socket" >&2
    cat "$LOG" >&2
    exit 1
fi

output="$("$BIN" client --socket "$SOCK" "$IMAGE")"
if ! grep -q 'RapidOCR-RS 2026' <<<"$output"; then
    echo "unexpected OCR output:" >&2
    echo "$output" >&2
    exit 1
fi
if ! grep -q '文档图片识别测试' <<<"$output"; then
    echo "missing Chinese line in OCR output:" >&2
    echo "$output" >&2
    exit 1
fi
echo "sidecar smoke test passed"

