# Build environment for Linux binaries targeting glibc 2.28.
# manylinux_2_28 is based on AlmaLinux 8 (glibc 2.28); pass BASE_IMAGE to pick
# the x86_64 or aarch64 image matching the host.
ARG BASE_IMAGE=quay.io/pypa/manylinux_2_28_x86_64:2026.12.24-1
FROM ${BASE_IMAGE}

RUN dnf -y install --setopt=install_weak_deps=False \
        ca-certificates curl git tar gzip xz \
    && dnf clean all

ENV RUSTUP_HOME=/opt/rust/rustup \
    CARGO_HOME=/opt/rust/cargo \
    PATH=/opt/rust/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin

RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
        | sh -s -- -y --profile minimal --default-toolchain 1.101.0

WORKDIR /src
