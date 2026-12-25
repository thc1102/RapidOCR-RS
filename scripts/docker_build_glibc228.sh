#!/usr/bin/env bash
# Build, test and package a glibc 2.28 (manylinux_2_28) release artifact using
# Docker. Requires Docker and the workspace to be writable by the current user.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

if ! command -v docker >/dev/null 2>&1; then
    echo "docker is required; on Debian: sudo apt-get install -y docker.io" >&2
    exit 1
fi

case "$(uname -m)" in
    x86_64|amd64) MANYLINUX_ARCH="x86_64" ;;
    aarch64|arm64) MANYLINUX_ARCH="aarch64" ;;
    *)
        echo "unsupported architecture: $(uname -m)" >&2
        exit 1
        ;;
esac

BASE_IMAGE="${BASE_IMAGE:-quay.io/pypa/manylinux_2_28_${MANYLINUX_ARCH}:2026.12.24-1}"
IMAGE="${IMAGE:-rapidocr-rs-glibc228-${MANYLINUX_ARCH}}"
HOME_DIR="$ROOT/.cache/docker-home"
mkdir -p "$HOME_DIR"

docker build --pull \
    --build-arg "BASE_IMAGE=$BASE_IMAGE" \
    -f docker/glibc228.Dockerfile \
    -t "$IMAGE" .

docker run --rm \
    --user "$(id -u):$(id -g)" \
    -e HOME=/home/ci \
    -e CARGO_HOME=/home/ci/.cargo \
    -e RUSTUP_HOME=/opt/rust/rustup \
    -e CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" \
    -v "$ROOT:/src" \
    -v "$HOME_DIR:/home/ci" \
    -w /src \
    "$IMAGE" \
    bash -c 'export PATH=/opt/rust/cargo/bin:$PATH && scripts/ci_manylinux.sh'

scripts/package_release.sh
