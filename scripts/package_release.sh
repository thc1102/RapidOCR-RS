#!/usr/bin/env bash
# Package the already-built glibc 2.28 binary with its ONNX Runtime libraries.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION="${VERSION:-$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)}"
ORT_VERSION="1.31.0"
case "${TARGET_ARCH:-$(uname -m)}" in
    x86_64|amd64)
        PACKAGE_ARCH="x86_64"
        ORT_ARCH="x64"
        ;;
    aarch64|arm64)
        PACKAGE_ARCH="aarch64"
        ORT_ARCH="aarch64"
        ;;
    *)
        echo "unsupported architecture: ${TARGET_ARCH:-$(uname -m)}" >&2
        exit 1
        ;;
esac
ORT_LIB_DIR="${ORT_LIB_DIR:-$ROOT/.cache/onnxruntime-linux-${ORT_ARCH}-${ORT_VERSION}/lib}"
NAME="rapidocr-rs-${VERSION}-${PACKAGE_ARCH}-linux-glibc228"
OUT="$ROOT/dist/$NAME"
BIN="$ROOT/target/release/rapidocr-rs"

[[ -x "$BIN" ]] || { echo "missing binary: $BIN" >&2; exit 1; }
[[ -f "$ORT_LIB_DIR/libonnxruntime.so.${ORT_VERSION}" ]] || {
    echo "missing ONNX Runtime libraries in $ORT_LIB_DIR" >&2
    exit 1
}

rm -rf "$OUT" "$ROOT/dist/$NAME.tar.gz" "$ROOT/dist/$NAME.tar.gz.sha256"
mkdir -p "$OUT/docs" "$OUT/models"

install -m 755 "$BIN" "$OUT/rapidocr-rs"
install -m 755 "$ORT_LIB_DIR/libonnxruntime.so.${ORT_VERSION}" "$OUT/"
install -m 755 "$ORT_LIB_DIR/libonnxruntime_providers_shared.so" "$OUT/"
ln -sfn "libonnxruntime.so.${ORT_VERSION}" "$OUT/libonnxruntime.so.1"
ln -sfn "libonnxruntime.so.1" "$OUT/libonnxruntime.so"

install -m 644 LICENSE README.md THIRD_PARTY_NOTICES.md "$OUT/"
install -m 644 docs/protocol.md "$OUT/docs/"
install -m 644 models/README.md "$OUT/models/"

tar -C "$ROOT/dist" -czf "$ROOT/dist/$NAME.tar.gz" "$NAME"
(cd "$ROOT/dist" && sha256sum "$NAME.tar.gz" > "$NAME.tar.gz.sha256")
echo "$ROOT/dist/$NAME.tar.gz"
