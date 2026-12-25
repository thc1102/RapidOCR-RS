#!/usr/bin/env bash
# Fetch the PP-OCRv6 ONNX models used by rapidocr-rs and verify their SHA-256.
#
# Usage:
#   scripts/fetch_models.sh [tiny|small|medium|all ...]
#
# Environment:
#   MODELS_DIR   Destination directory (default: <repo>/models)
#   HTTP(S)_PROXY Standard curl proxy variables are honored.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DEST="${MODELS_DIR:-$ROOT/models}"
BASE="https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0"
mkdir -p "$DEST"

if [[ $# -eq 0 ]]; then
    set -- small
fi

tiers=()
for arg in "$@"; do
    case "$arg" in
        tiny|small|medium) tiers+=("$arg") ;;
        all) tiers=(tiny small medium) ;;
        *)
            echo "unknown tier: $arg (expected tiny, small, medium, or all)" >&2
            exit 2
            ;;
    esac
done

fetch() {
    local rel="$1"
    local name="$2"
    local expected="$3"
    local target="$DEST/$name"
    if [[ -f "$target" ]]; then
        local existing
        existing="$(sha256sum "$target" | awk '{print $1}')"
        if [[ "$existing" == "$expected" ]]; then
            echo "ok       $name (cached)"
            return
        fi
        echo "refetch  $name (checksum mismatch)" >&2
    fi
    local tmp="$target.part.$$"
    echo "fetch    $name"
    if ! curl -fL --retry 3 --retry-delay 2 --connect-timeout 15 --max-time 600 \
        -o "$tmp" "$BASE/$rel"; then
        rm -f "$tmp"
        echo "download failed: $BASE/$rel" >&2
        exit 1
    fi
    local actual
    actual="$(sha256sum "$tmp" | awk '{print $1}')"
    if [[ "$actual" != "$expected" ]]; then
        rm -f "$tmp"
        echo "checksum mismatch for $name: expected $expected, got $actual" >&2
        exit 1
    fi
    mv "$tmp" "$target"
    echo "verified $name"
}

tiny_done=0
normal_dict_done=0
for tier in "${tiers[@]}"; do
    case "$tier" in
        tiny)
            fetch "onnx/PP-OCRv6/det/PP-OCRv6_det_tiny.onnx" \
                "PP-OCRv6_det_tiny.onnx" \
                "f42c0fbd294d95eac1a550e131b277dac97462c8025fa4b6c3cec1b7894bd3d5"
            fetch "onnx/PP-OCRv6/rec/PP-OCRv6_rec_tiny.onnx" \
                "PP-OCRv6_rec_tiny.onnx" \
                "e16e242de5937ad92609223f19bc2aff3727ee40b095f996907c24749bad251b"
            if [[ "$tiny_done" -eq 0 ]]; then
                fetch "paddle/PP-OCRv6/rec/PP-OCRv6_rec_tiny/ppocrv6_tiny_dict.txt" \
                    "ppocrv6_tiny_dict.txt" \
                    "c5cbe34ef40c29c4df07ed012bf96569cb69a2d2a01a07027e9f13cb832bd9cd"
                tiny_done=1
            fi
            ;;
        small)
            fetch "onnx/PP-OCRv6/det/PP-OCRv6_det_small.onnx" \
                "PP-OCRv6_det_small.onnx" \
                "090f04abcd9d9a7498bc4ebf677e4cb9bdce1fe4197ddb7e529f1ef44e1ff94f"
            fetch "onnx/PP-OCRv6/rec/PP-OCRv6_rec_small.onnx" \
                "PP-OCRv6_rec_small.onnx" \
                "6f327246b50388f3c176ae304bd95767ea6dc0c9ae92153ef8cbe210b3c14884"
            if [[ "$normal_dict_done" -eq 0 ]]; then
                fetch "paddle/PP-OCRv6/rec/PP-OCRv6_rec_small/ppocrv6_dict.txt" \
                    "ppocrv6_dict.txt" \
                    "b5f2bfe2bdd9448429e3e82b51c789775d9b42f2403d082b00662eb77e401c5d"
                normal_dict_done=1
            fi
            ;;
        medium)
            fetch "onnx/PP-OCRv6/det/PP-OCRv6_det_medium.onnx" \
                "PP-OCRv6_det_medium.onnx" \
                "92078b7355007ccfffcd4c8cd441a3afd4538904d06881b29a155e1e679907c2"
            fetch "onnx/PP-OCRv6/rec/PP-OCRv6_rec_medium.onnx" \
                "PP-OCRv6_rec_medium.onnx" \
                "eef444829dbbe18d7fea59a3f6eb75647518d2b3a9568d27c92e42940204894b"
            if [[ "$normal_dict_done" -eq 0 ]]; then
                fetch "paddle/PP-OCRv6/rec/PP-OCRv6_rec_small/ppocrv6_dict.txt" \
                    "ppocrv6_dict.txt" \
                    "b5f2bfe2bdd9448429e3e82b51c789775d9b42f2403d082b00662eb77e401c5d"
                normal_dict_done=1
            fi
            ;;
    esac
done

fetch "onnx/PP-OCRv4/cls/ch_ppocr_mobile_v2.0_cls_mobile.onnx" \
    "ch_ppocr_mobile_v2.0_cls_infer.onnx" \
    "e47acedf663230f8863ff1ab0e64dd2d82b838fceb5957146dab185a89d6215c"

echo "models ready in $DEST"

