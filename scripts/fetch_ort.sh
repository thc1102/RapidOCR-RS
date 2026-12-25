#!/usr/bin/env bash
# Download and verify the official ONNX Runtime 1.31.0 shared library for
# x86_64 or aarch64 Linux, then print the directory containing libonnxruntime.so.
#
# The upstream release is built against glibc 2.28 and matches the
# `api-31` ONNX Runtime ABI used by ort 2.0.0-rc.15.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="1.31.0"
case "${ORT_ARCH_OVERRIDE:-$(uname -m)}" in
    x86_64|amd64)
        ORT_ARCH="x64"
        SHA256="cc5c72baf5ae5c8238a6841f0897227be2d02826b9cf98eaf02fdefaeeb03a57"
        ;;
    aarch64|arm64)
        ORT_ARCH="aarch64"
        SHA256="c5b8b3cca31f3d643a3b313b8f42e2d0f16a4fcefd02cda343d97bd5306afaab"
        ;;
    *)
        echo "unsupported architecture: ${ORT_ARCH_OVERRIDE:-$(uname -m)}" >&2
        exit 1
        ;;
esac
ARCHIVE="onnxruntime-linux-${ORT_ARCH}-${VERSION}.tgz"
URL="https://github.com/microsoft/onnxruntime/releases/download/v${VERSION}/${ARCHIVE}"
CACHE_DIR="${ORT_CACHE_DIR:-$ROOT/.cache}"
TARBALL="$CACHE_DIR/$ARCHIVE"
DEST="$CACHE_DIR/onnxruntime-linux-${ORT_ARCH}-${VERSION}"

mkdir -p "$CACHE_DIR"

verify() {
    local file="$1"
    local actual
    actual="$(sha256sum "$file" | awk '{print $1}')"
    if [[ "$actual" != "$SHA256" ]]; then
        echo "checksum mismatch for $file: expected $SHA256, got $actual" >&2
        return 1
    fi
}

if [[ ! -f "$TARBALL" ]] || ! verify "$TARBALL" >/dev/null 2>&1; then
    echo "fetching $URL" >&2
    tmp="$TARBALL.part.$$"
    if ! curl -fL --retry 3 --retry-delay 2 --connect-timeout 20 --max-time 300 \
        -o "$tmp" "$URL"; then
        rm -f "$tmp"
        echo "download failed: $URL" >&2
        exit 1
    fi
    if ! verify "$tmp" >&2; then
        rm -f "$tmp"
        exit 1
    fi
    mv "$tmp" "$TARBALL"
fi

if [[ ! -f "$DEST/lib/libonnxruntime.so.1.31.0" ]]; then
    tar xzf "$TARBALL" -C "$CACHE_DIR"
fi

echo "$DEST/lib"
