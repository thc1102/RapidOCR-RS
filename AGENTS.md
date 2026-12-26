# AGENTS.md

rapidocr-rs 是面向本机可信进程的独立 PP-OCRv6 OCR 引擎与本地 sidecar（Unix Domain Socket / Windows Named Pipe）。主栈：Rust（edition 2024，MSRV 1.92）+ ort 2.0.0-rc.15 / 官方 ONNX Runtime 1.31.0；发布目标：Linux x86_64 / aarch64（glibc ≥ 2.28）与 Windows 10+ x64（命名管道，zip 免安装）。

## Read first

- 改代码或行为前：读 [项目概览](docs/project.md) 与 [工程约定](docs/conventions.md)。
- 改命令、环境、分支或交付前：读 [开发指南](docs/development.md)。
- 改结构、依赖、公共行为或领域流程前：按 [文档地图](docs/README.md) 找到 owner。
- 记录或修改持久决策前：读 [Agent Notes](.agents/notes/README.md)。
- 协议契约以 [docs/protocol.md](docs/protocol.md) 为准；模型清单以 [models/README.md](models/README.md) 为准；用户向导览以 [README.md](README.md) 为准。

## Standing rules

- 运行时不得依赖 RapidOCR、Python 或 OpenCV；RapidOCR 仅作为开发期对照基准，对照逻辑只在 `scripts/compare_with_rapidocr.py`。
- glibc 2.28 发布物只能由 `scripts/docker_build_glibc228.sh` 或 CI 的 manylinux_2_28 环境链接生成；不要在较新主机上直接 `cargo build --release` 后当发布物。
- Windows 发布物只能由 `scripts/build.ps1` 与 `scripts/package_release.ps1` 在 Windows 上生成，zip 必须包含 ORT DLL 与 app-local VC++ CRT DLL；模型不入 zip。
- 模型文件与 ONNX Runtime 缓存不入库；Linux 使用 `scripts/fetch_models.sh` 与 `scripts/fetch_ort.sh`（由 `scripts/build.sh` 调用），Windows 使用 `scripts/fetch_models.ps1` 与 `scripts/fetch_ort.ps1`（由 `scripts/build.ps1` 调用）获取并校验。
- 修改 sidecar 请求/响应、默认值、模型契约或 CLI 行为时，同时更新所属文档与测试（`README.md`、`docs/protocol.md`、`src/` 内测试、`tests/sidecar.rs` 等按影响范围）。
- 保持 sidecar 的单推理串行化、请求/图片上限和平台安全边界（Unix socket `0600`；Windows 命名管道仅当前用户 SID 的受保护 DACL、`FILE_FLAG_FIRST_PIPE_INSTANCE` 与 `PIPE_REJECT_REMOTE_CLIENTS`）；健康检查不占用推理锁。
- 当前文档只写现在时；为什么和取舍写进 `.agents/notes/`，不在多处复述。
- 不提交密钥、令牌或凭据；sidecar 没有 TLS/应用层鉴权，信任边界是 Unix socket 文件权限或 Windows 命名管道 DACL 与本机账户。
- 行为变化与对应测试、文档放在同一变更中。

## Commands

```sh
scripts/fetch_models.sh small   # 下载并校验 small 档模型
scripts/build.sh                # fetch ORT 并 release 构建
make test                       # 单元 + 集成测试（依赖模型的测试在缺模型时跳过）
make lint                       # clippy --all-targets -D warnings
make smoke                      # release 构建后跑 sidecar 端到端 smoke
make glibc228                   # Docker 内构建/测试/校验/打包 glibc 2.28 产物
python3 .agents/tools/check_project_docs.py --full   # 校验项目规范文档
```

```powershell
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/fetch_models.ps1 small   # 下载并校验 small 档模型
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/build.ps1                # 获取 Windows ORT 并 release 构建
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/test.ps1                 # Windows 测试（ORT DLL 放到测试可执行文件旁）
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/package_release.ps1      # 生成 zip 并校验随包依赖
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/smoke_sidecar.ps1        # named-pipe sidecar 端到端 smoke
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/verify_windows_deps.ps1 -Dir <package-dir>
```

完整命令、前置条件与发布流程见 [开发指南](docs/development.md)。只有 manifest、Makefile、CI 或脚本中存在的命令才写入本文档。
