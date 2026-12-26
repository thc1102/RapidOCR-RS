# Agent Note: Windows x64 named-pipe sidecar and zero-install release

Status: implemented

## Problem

项目交付目标包含 Linux 与 Windows 两个平台，但原实现只有 Unix Domain Socket sidecar，Windows 上 `serve`/`client` 直接返回不支持错误，发布脚本也只产出 Linux 包。Windows 侧需要确定最低系统版本、支持范围、IPC 传输、运行库交付方式与验证路径，同时不能改变现有协议与 Unix 行为。

## Decision

- 目标平台限定为 Windows 10 及以上 x64（`x86_64-pc-windows-msvc`），不提供 32 位、ARM64 或 Windows 7/8.x 产物；Linux 维持 x86_64/aarch64 glibc ≥ 2.28。
- 完整对等：库、`ocr`/`check` 与 `serve`/`client` 均在 Windows 可用；Windows 下 `serve`/`client` 使用 `--pipe-name <NAME>`，默认名为 `rapidocr-rs-<当前用户 SID>`，Unix 的 `--socket` 保持不变。
- Windows sidecar 使用字节流 Named Pipe（[src/transport/windows.rs](../../../../src/transport/windows.rs)、[src/server/windows.rs](../../../../src/server/windows.rs)）。安全属性与 Unix `0600` 对等：受保护 DACL 只授予当前用户 SID、`FILE_FLAG_FIRST_PIPE_INSTANCE` 保证单实例、`PIPE_REJECT_REMOTE_CLIENTS` 拒绝远程客户端；同账户恶意进程与命名抢占不在威胁模型内。读写使用 overlapped I/O 实现连接空闲与写超时。
- 协议线格式与 `PROTOCOL_VERSION = 1` 不变，仅新增传输承载（[docs/protocol.md](../../../../docs/protocol.md)）。
- Windows 发布 zip 由 [scripts/package_release.ps1](../../../../scripts/package_release.ps1) 生成，包含 exe、官方 ONNX Runtime x64 DLL、app-local `Microsoft.VC*.CRT` DLL、文档与 `models/README.md` 及 `.sha256`，不包含模型；目标机解压即用、无需安装 VC++ 运行库。[scripts/verify_windows_deps.ps1](../../../../scripts/verify_windows_deps.ps1) 校验每个 PE 的非系统 DLL 导入都已随包。
- Windows 获取/测试/构建/打包/smoke 使用 PowerShell 脚本（`fetch_ort.ps1`、`fetch_models.ps1`、`test.ps1`、`build.ps1`、`package_release.ps1`、`smoke_sidecar.ps1`）；CI 新增 `windows-latest` 原生 `build-windows` job，执行 fmt、clippy、测试、release 构建、打包、解压 smoke 与依赖校验。Windows 系统的 `System32` 自带旧版 `onnxruntime.dll`（1.17.1）会先于 PATH 命中，因此 `test.ps1` 把校验过的 ORT DLL 复制到每个测试可执行文件同目录，让应用目录优先加载 1.31.0。

## Alternatives considered

**Windows 7/8.1、32 位或 ARM64** — 排除。Rust 自 1.78 起 Tier 1 Windows 目标最低要求 Windows 10，且本项目 MSRV 为 1.92；ONNX Runtime 1.31.0 官方 Windows 产物只有 `win-x64`、`win-arm64`、`win-arm64x`，没有 32 位包。Win7 需要整体退换工具链与 ORT，ARM64 当前没有目标硬件需求。

**只在 Windows 做库/CLI 或只做 sidecar** — 排除。FileToText 等主程序通过 sidecar 进程边界集成，要求完整对等。

**Windows 使用 AF_UNIX 或 localhost TCP** — 排除。AF_UNIX 需要 Windows 10 1803+ 且额外验证客户端支持，会抬高 Win10 内的小版本门槛；localhost TCP 无法以同等强度实现仅当前用户可连接的访问边界。

**要求目标机安装 VC++ 2019 运行库** — 排除。用户要求零安装，因此改为随包携带 app-local CRT DLL。

**Windows zip 内置模型** — 排除。保持与 Linux 发布包一致，模型通过独立脚本按 SHA-256 获取。

**复用 Git Bash 运行现有 bash 脚本** — 排除。选择 Windows 原生 PowerShell 脚本与原生 CI，不要求构建/使用机安装 Git Bash。

**提升协议版本** — 不需要。请求/响应 schema 与帧格式完全一致，仅新增传输层。

## Consequences

- 新增 target-specific `windows-sys` 依赖（`libc` 改为仅 Unix 依赖）；Windows 单元与集成测试只能在 Windows 上执行，依赖 `build-windows` CI 验证。
- Windows 发布物只能在带 Visual Studio C++ CRT 可再分发文件的 Windows 构建机生成，打包时需定位 `Microsoft.VC*.CRT`（可用 `CRT_DIR` 覆盖）。
- 新增 `scripts/` 下的 PowerShell 脚本与 Windows CI 门禁；PowerShell 脚本按 5.1+ 兼容编写，CI 使用 `pwsh` 7。
- Windows 测试不能直接依赖 PATH 定位 ORT；`scripts/test.ps1` 与 CI 负责把 DLL 放到测试可执行文件旁，发布包本身已把 DLL 放在 exe 同目录。
- 协议文档与 README 同时描述 Unix socket 与 Windows Named Pipe；后续传输或安全属性变更需同步两个平台测试、`verify_windows_deps.ps1` 与 CI。
