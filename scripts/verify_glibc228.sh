#!/usr/bin/env bash
# Verify that the release binary and the bundled ONNX Runtime shared library
# do not require a glibc or libstdc++ newer than the glibc 2.28 target.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="${1:-$ROOT/target/release/rapidocr-rs}"
case "${ORT_ARCH_OVERRIDE:-$(uname -m)}" in
    x86_64|amd64) ORT_ARCH="x64" ;;
    aarch64|arm64) ORT_ARCH="aarch64" ;;
    *) echo "unsupported architecture: $(uname -m)" >&2; exit 1 ;;
esac
ORT_LIB="${2:-$ROOT/.cache/onnxruntime-linux-${ORT_ARCH}-1.31.0/lib/libonnxruntime.so.1.31.0}"

[[ -f "$BIN" ]] || { echo "missing binary: $BIN" >&2; exit 1; }
[[ -f "$ORT_LIB" ]] || { echo "missing ONNX Runtime library: $ORT_LIB" >&2; exit 1; }

check_max() {
    local file="$1"
    local prefix="$2"
    local max="$3"
    local found
    found="$(objdump -T "$file" \
        | grep -oE "${prefix}_[0-9]+(\.[0-9]+)+" \
        | sed "s/^${prefix}_//" \
        | sort -Vu \
        | tail -1 || true)"
    if [[ -z "$found" ]]; then
        echo "  $prefix: none"
        return 0
    fi
    echo "  $prefix: max $found (limit $max)"
    if [[ "$(printf '%s\n%s\n' "$found" "$max" | sort -V | tail -1)" != "$max" ]]; then
        echo "FAIL: $file requires ${prefix}_$found, newer than ${prefix}_$max" >&2
        return 1
    fi
}

echo "== glibc requirements: $BIN"
check_max "$BIN" GLIBC 2.28
check_max "$BIN" GLIBCXX 3.4.22
check_max "$BIN" CXXABI 1.3.11

if ! readelf -d "$BIN" | grep -qE '(RPATH|RUNPATH).*\$ORIGIN'; then
    echo "FAIL: $BIN does not set an \$ORIGIN rpath for its bundled ONNX Runtime" >&2
    exit 1
fi
if ! ldd "$BIN" | grep -q 'libonnxruntime\.so\.1 =>'; then
    echo "FAIL: $BIN does not resolve libonnxruntime.so.1 next to itself" >&2
    ldd "$BIN" >&2 || true
    exit 1
fi

echo "== requirements: $ORT_LIB"
check_max "$ORT_LIB" GLIBC 2.28
check_max "$ORT_LIB" GLIBCXX 3.4.22
check_max "$ORT_LIB" CXXABI 1.3.11

echo "OK: glibc <= 2.28, GLIBCXX <= 3.4.22, CXXABI <= 1.3.11"
