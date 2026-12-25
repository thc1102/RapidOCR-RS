#!/usr/bin/env bash
# Runs inside the manylinux_2_28 container (glibc 2.28): build, test, verify
# runtime compatibility, and exercise the real sidecar.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"

export ORT_LIB_PATH="$(scripts/fetch_ort.sh)"
export ORT_PREFER_DYNAMIC_LINK=1

scripts/fetch_models.sh small
scripts/build.sh
scripts/verify_glibc228.sh

cargo test --release --locked

./target/release/rapidocr-rs check
ocr_json="$(./target/release/rapidocr-rs ocr --json tests/fixtures/sample_en_zh.png)"
grep -q 'RapidOCR-RS 2026' <<<"$ocr_json"
scripts/smoke_sidecar.sh
