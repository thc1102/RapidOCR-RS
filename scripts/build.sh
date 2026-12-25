#!/usr/bin/env bash
# Build rapidocr-rs against the official ONNX Runtime 1.31.0 shared library.
#
# Resulting glibc requirements are determined by the build host. To produce a
# glibc 2.28 binary use scripts/docker_build_glibc228.sh or the CI workflow.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

export ORT_LIB_PATH="$(scripts/fetch_ort.sh)"
export ORT_PREFER_DYNAMIC_LINK=1

profile_args=(--release)
if [[ "${1:-}" == "--debug" ]]; then
    profile_args=()
    shift
fi

exec cargo build "${profile_args[@]}" --locked "$@"
