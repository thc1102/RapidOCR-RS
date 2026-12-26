# Development

## Prerequisites

- Linux x86_64 或 aarch64（sidecar 使用 Unix Domain Socket；发布构建脚本按主机架构选择工具链）：C/C++ 工具链、curl、ca-certificates；Docker（本地执行 glibc 2.28 容器构建）；binutils（`objdump`、`readelf`、`ldd`，供 [scripts/verify_glibc228.sh](../scripts/verify_glibc228.sh) 使用）。
- Windows 10 及以上 x64（sidecar 使用 Named Pipe）：Rust MSVC 工具链、Visual Studio C++ Build Tools 与 x64 `Microsoft.VC*.CRT` 可再分发 DLL（供 [scripts/package_release.ps1](../scripts/package_release.ps1) 打包）、PowerShell 5.1+（CI 使用 PowerShell 7 `pwsh`）；下载使用 `curl.exe`（Windows 10 1803+ 自带，缺失时脚本回退到 `Invoke-WebRequest`）。
- Rust ≥ 1.92（[Cargo.toml](../Cargo.toml) 的 `rust-version`，edition 2024）；使用 rustup 安装最新 stable。仓库记录的验证环境为 Rust 1.101.0（[README.md](../README.md)）。
- Python 3（可选）：运行 [scripts/compare_with_rapidocr.py](../scripts/compare_with_rapidocr.py) 的对照和 [.agents/tools/check_project_docs.py](../.agents/tools/check_project_docs.py) 的文档校验；运行时不依赖 Python。

## Setup

```sh
scripts/fetch_models.sh small
scripts/build.sh
```

`scripts/build.sh` 调用 `scripts/fetch_ort.sh` 下载并校验 ONNX Runtime 1.31.0，然后执行 `cargo build --release --locked`。模型来源与 SHA-256 校验见 [models/README.md](../models/README.md) 与 [scripts/fetch_models.sh](../scripts/fetch_models.sh)。

Windows 构建：

```powershell
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/fetch_models.ps1 small
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/build.ps1
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/package_release.ps1
```

`scripts/build.ps1` 调用 `scripts/fetch_ort.ps1` 下载并校验 `onnxruntime-win-x64-1.31.0.zip`，设置 `ORT_LIB_PATH` 与 `ORT_PREFER_DYNAMIC_LINK=1` 后执行 `cargo build --release --locked`。`scripts/package_release.ps1` 生成 `dist/rapidocr-rs-<version>-x86_64-windows.zip` 与同名 `.sha256`，包内包含 `rapidocr-rs.exe`、`onnxruntime.dll`、`onnxruntime_providers_shared.dll`、app-local `Microsoft.VC*.CRT` DLL、文档与 `models/README.md`，不含模型；C++ CRT 目录自动从 Visual Studio 可再分发目录定位，可用 `CRT_DIR` 覆盖，ORT 库目录可用 `ORT_LIB_DIR` 覆盖。

## Checks

| 用途 | 命令 | 来源 / 何时运行 |
|---|---|---|
| 格式检查 | `cargo fmt --all -- --check`（`make fmt-check`） | [Makefile](../Makefile)；改 Rust 代码后 |
| Clippy | `make lint` | [Makefile](../Makefile)；改 Rust 代码后 |
| 单元 + 集成测试 | `make test` | [Makefile](../Makefile)；改行为后；依赖 small 模型的测试在缺模型时打印 skip |
| Sidecar 端到端 smoke | `make smoke`（先准备 small 模型） | [Makefile](../Makefile)、[scripts/smoke_sidecar.sh](../scripts/smoke_sidecar.sh)；改 serve/client/protocol 后 |
| glibc 2.28 构建、测试、校验与打包 | `make glibc228` 或 `./scripts/docker_build_glibc228.sh` | [Makefile](../Makefile)、[ci.yml](../.github/workflows/ci.yml)；发布或兼容性变更后 |
| glibc 符号与 rpath 校验 | `scripts/verify_glibc228.sh` | [scripts/verify_glibc228.sh](../scripts/verify_glibc228.sh)；检查已有产物时 |
| 发布包 | `make package` | [Makefile](../Makefile)、[scripts/package_release.sh](../scripts/package_release.sh)；release 构建后 |
| Windows 模型下载 | `pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/fetch_models.ps1 small` | [scripts/fetch_models.ps1](../scripts/fetch_models.ps1)；Windows 构建前 |
| Windows ORT 获取与 release 构建 | `pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/build.ps1` | [scripts/build.ps1](../scripts/build.ps1)；Windows 构建后 |
| Windows 测试 | `pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/test.ps1` | [scripts/test.ps1](../scripts/test.ps1)；Windows 改代码后；把校验通过的 ORT DLL 复制到每个测试可执行文件旁，避免 Windows 系统自带的旧版 `onnxruntime.dll` 抢占加载 |
| Windows 发布包与依赖自包含校验 | `pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/package_release.ps1`；单独校验：`pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/verify_windows_deps.ps1 -Dir <package-dir>` | [scripts/package_release.ps1](../scripts/package_release.ps1)、[scripts/verify_windows_deps.ps1](../scripts/verify_windows_deps.ps1)；Windows release 构建后 |
| Windows sidecar 端到端 smoke | `pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/smoke_sidecar.ps1 [-Bin <exe>] [-ModelsDir <dir>]` | [scripts/smoke_sidecar.ps1](../scripts/smoke_sidecar.ps1)；改 Windows serve/client/命名管道后 |
| 文档规范校验 | `python3 .agents/tools/check_project_docs.py --full` | [.agents/tools/check_project_docs.py](../.agents/tools/check_project_docs.py)；改项目文档或 Notes 后 |
| 与 RapidOCR 可选对照 | `.venv/bin/python scripts/compare_with_rapidocr.py` | [README.md](../README.md) 的可选流程；需要 Python 环境与 RapidOCR |

依赖模型的集成测试在缺少 `models/PP-OCRv6_det_small.onnx` 或 `models/PP-OCRv6_rec_small.onnx` 时会打印提示并直接返回（[tests/engine.rs](../tests/engine.rs)、[tests/sidecar.rs](../tests/sidecar.rs)）；完整验证先执行 `scripts/fetch_models.sh small` 或 `scripts/fetch_models.ps1 small`。Windows 单元测试覆盖命名管道 ACL、单实例拒绝、超时与克隆；集成测试覆盖命名管道/Unix socket 的 health、OCR、畸形帧和同端点二次启动拒绝。

## Workflow

- **主分支与 CI：** 主分支为 `main`；[.github/workflows/ci.yml](../.github/workflows/ci.yml) 在 push 到 `main`、pull request 与 `workflow_dispatch` 时运行，`build-glibc228` 矩阵覆盖 `ubuntu-24.04`（x86_64）与 `ubuntu-24.04-arm`（aarch64）；`build-windows` 在 `windows-latest` 上执行 fmt、clippy、测试、release 构建、打包、解压 smoke 与 DLL 依赖校验。
- **提交与 PR：** 现有提交直接落在 `main`；仓库没有额外记录提交信息或分支命名约定，PR 与 push 都由 CI 验证。
- **完成前：** 至少运行受影响范围的 `make fmt-check`、`make lint` 与 `make test`；改 serve/client/protocol 加跑 `make smoke`（Windows 侧加跑 `scripts/smoke_sidecar.ps1`）；改文档加跑文档校验；改发布、ORT 或 glibc 相关时用 `make glibc228` 或依赖 CI 验证；改 Windows 传输、脚本或打包时依赖 `build-windows` CI 验证。

## Secrets and environment

- 不提交密钥、令牌、私钥、模型文件或 ONNX Runtime 缓存；[.gitignore](../.gitignore) 忽略 `target/`、`.cache/`、`dist/`、`.refs/`、`.venv/`、`models/*.onnx` 与 `models/*.txt`。
- 模型/ORT 下载遵循标准 curl 的 `HTTP(S)_PROXY` 变量（[scripts/fetch_models.sh](../scripts/fetch_models.sh)、[scripts/fetch_models.ps1](../scripts/fetch_models.ps1)）；脚本级变量包括 `MODELS_DIR`、`ORT_CACHE_DIR`、`ORT_ARCH_OVERRIDE`、`BASE_IMAGE`、`IMAGE`、`CARGO_BUILD_JOBS`、`VERSION`、`TARGET_ARCH`、`ORT_LIB_DIR`、`CRT_DIR`、`BIN`、`SOCK`，默认值与行为由对应 `scripts/` 文件定义。
- sidecar 没有 TLS 或应用层认证；安全边界是 Unix socket 文件权限 `0600` 或 Windows 命名管道仅当前用户 SID 的受保护 DACL 与本机账户隔离（Windows 同时拒绝远程客户端），不要把端点暴露给不可信用户（[protocol.md](protocol.md)）。

## Release

发布产物必须在 glibc 2.28 链接环境中生成。[scripts/docker_build_glibc228.sh](../scripts/docker_build_glibc228.sh) 使用 [docker/glibc228.Dockerfile](../docker/glibc228.Dockerfile) 的 `manylinux_2_28` 基础镜像，在容器内执行 [scripts/ci_manylinux.sh](../scripts/ci_manylinux.sh)（获取 small 模型、构建、`verify_glibc228.sh`、`cargo test --release --locked`、`check`、fixture OCR 与 `smoke_sidecar.sh`），随后调用 [scripts/package_release.sh](../scripts/package_release.sh) 生成：

- `dist/rapidocr-rs-<version>-<x86_64|aarch64>-linux-glibc228.tar.gz`
- 同名 `.sha256`

版本来自 [Cargo.toml](../Cargo.toml)（当前 `0.2.0`）。CI 在 x86_64 与 aarch64 两个 runner 上执行同一脚本并上传 artifact（保留 14 天）。包内容与校验口径见 [README.md](../README.md) 与 [scripts/verify_glibc228.sh](../scripts/verify_glibc228.sh)；包布局的 owner 是 [scripts/package_release.sh](../scripts/package_release.sh)。

Windows 发布物在 Windows x64 上通过 [scripts/build.ps1](../scripts/build.ps1) 与 [scripts/package_release.ps1](../scripts/package_release.ps1) 生成 `dist/rapidocr-rs-<version>-x86_64-windows.zip` 与同名 `.sha256`；打包时调用 [scripts/verify_windows_deps.ps1](../scripts/verify_windows_deps.ps1) 检查所有 PE 的非系统 DLL 依赖均已随包。CI 的 `build-windows` 在解压产物上再执行一次依赖校验与 [scripts/smoke_sidecar.ps1](../scripts/smoke_sidecar.ps1)，并上传 `rapidocr-rs-windows-x64` artifact（保留 14 天）。Windows 发布物仅支持 x64，目标机为 Windows 10 及以上，解压即用、无需安装 VC++ 运行库。
