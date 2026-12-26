# Agent Note: glibc 2.28 release build inside manylinux_2_28

Status: implemented

## Problem

发布产物目标为 glibc ≥ 2.28 的 Linux x86_64 / aarch64 设备，而开发主机可能链接更新版本的 glibc。glibc 符号版本由最终链接环境决定，在较新系统直接构建的二进制无法保证在目标设备启动；ONNX Runtime 也必须在目标环境中正确解析。

## Decision

最终链接固定在与 glibc 2.28 对齐的 `manylinux_2_28` 容器（[docker/glibc228.Dockerfile](../../../../docker/glibc228.Dockerfile)）中完成，由 [scripts/docker_build_glibc228.sh](../../../../scripts/docker_build_glibc228.sh) 执行构建、测试、兼容性校验与打包。发布包携带官方 ONNX Runtime 1.31.0 动态库，可执行文件通过 `.cargo/config.toml` 中 x86_64 与 aarch64 两个目标的 `$ORIGIN` rpath 加载同目录库；[scripts/verify_glibc228.sh](../../../../scripts/verify_glibc228.sh) 检查 `GLIBC` ≤ 2.28、`GLIBCXX` ≤ 3.4.22、`CXXABI` ≤ 1.3.11 与 `$ORIGIN` 解析，CI 在 x86_64 与 aarch64 上并行执行同一流程。

## Alternatives considered

**在较新开发主机直接 `cargo build --release` 后发布** — 被排除，因为最终链接会引用主机较新的 glibc 符号版本，无法满足 glibc 2.28 兼容底线；[README.md](../../../../README.md) 也明确要求在 glibc 2.28 构建环境内完成最终链接。

## Consequences

- 本地可发布构建依赖 Docker 与 `manylinux_2_28` 基础镜像；Docker 只构建当前主机架构，另一架构由 CI 的 ARM64 runner 覆盖。
- 发布包必须同时携带 `libonnxruntime.so.1.31.0`、`libonnxruntime_providers_shared.so` 与 soname 链接，部署时无需设置 `LD_LIBRARY_PATH`；包布局由 [scripts/package_release.sh](../../../../scripts/package_release.sh) 拥有。
- 升级 ORT、glibc 底线或兼容库版本时，必须同步更新 `scripts/fetch_ort.sh`、`scripts/verify_glibc228.sh`、CI 与相关文档，并以 `make glibc228` 或 CI 结果重新验证。
