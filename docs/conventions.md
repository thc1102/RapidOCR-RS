# Engineering conventions

本文只记录会改变本仓库编码决定的规则；能由配置、测试或门禁执行的规则，优先写清执行方式。

## Rust 代码与依赖

- 使用 [Cargo.toml](../Cargo.toml) 的 edition 2024 与 MSRV 1.92；不引入低于该基线的语法或依赖。平台依赖按 target 声明：Unix 的 `libc`、Windows 的 `windows-sys`（仅启用的 Win32 特性）。由 `Cargo.toml` 约束。
- 提交前通过 `cargo fmt --all -- --check` 与 `make lint`（`clippy --all-targets -- -D warnings`）；新增代码与现有代码采用同一默认 rustfmt/clippy 配置。由 [Makefile](../Makefile) 约束。
- 运行时依赖保持在 `Cargo.toml` 声明的纯 Rust 栈内；不得把 Python、OpenCV、RapidOCR 或参考仓库代码引入运行时。可选对照只能留在 `scripts/compare_with_rapidocr.py`。由 `Cargo.toml` 依赖与评审约束。
- 可失败路径返回 `crate::error::Error` / `Result<T>`，不用 `panic!` 处理输入、I/O 或协议错误；sidecar 的错误码与可重试性只从 `Error::code` / `Error::retryable` 产生，新增错误需同步错误码表。由 [src/error.rs](../src/error.rs)、[src/protocol.rs](../src/protocol.rs) 单元测试与 [tests/sidecar.rs](../tests/sidecar.rs) 约束。

## 模型与 ONNX Runtime

- 模型会话只通过 [src/model.rs](../src/model.rs) 的 `open_session` 创建，并保留现有的输入/输出 rank、dtype、通道数与识别类别数校验；模型模块不得绕过校验或静默接受错配模型。由 [src/model.rs](../src/model.rs)、[src/engine.rs](../src/engine.rs)、[src/cls.rs](../src/cls.rs) 与 [src/rec.rs](../src/rec.rs) 约束。
- 保持 `ort` 固定版本 `=2.0.0-rc.15` 与 `api-31` 特性；ONNX Runtime 固定为 1.31.0，由 [scripts/fetch_ort.sh](../scripts/fetch_ort.sh)（Linux）与 [scripts/fetch_ort.ps1](../scripts/fetch_ort.ps1)（Windows win-x64）下载并校验 SHA-256。升级版本需同时更新构建脚本、模型/兼容性文档与 CI 验证。由 [Cargo.toml](../Cargo.toml)、两个 `fetch_ort` 脚本与 CI 约束。
- glibc 2.28 兼容性口径为 `GLIBC` ≤ 2.28、`GLIBCXX` ≤ 3.4.22、`CXXABI` ≤ 1.3.11，并要求 `$ORIGIN` rpath 可解析随包的 `libonnxruntime.so.1`；由 [scripts/verify_glibc228.sh](../scripts/verify_glibc228.sh)、[.cargo/config.toml](../.cargo/config.toml) 与 [ci.yml](../.github/workflows/ci.yml) 约束。
- Windows 发布目标固定为 Windows 10 及以上 x64（`x86_64-pc-windows-msvc`），不提供 32 位或 ARM64 产物；发布 zip 必须包含 `onnxruntime.dll`、`onnxruntime_providers_shared.dll` 与 app-local `Microsoft.VC*.CRT` DLL，不含模型，且 [scripts/verify_windows_deps.ps1](../scripts/verify_windows_deps.ps1) 校验每个 PE 的非系统 DLL 导入都在包内。由 [scripts/package_release.ps1](../scripts/package_release.ps1)、[scripts/verify_windows_deps.ps1](../scripts/verify_windows_deps.ps1) 与 [ci.yml](../.github/workflows/ci.yml) 约束。
- 模型文件命名与档位映射由 [src/config.rs](../src/config.rs) 的 `EngineConfig::from_model_dir` 和 [scripts/fetch_models.sh](../scripts/fetch_models.sh)、[scripts/fetch_models.ps1](../scripts/fetch_models.ps1) 决定；改档位或文件名时同步更新 [models/README.md](../models/README.md)、两个下载脚本与测试。

## Sidecar 与协议

- 请求结构保持严格校验：`Request` 与 `RecognizeOptions` 的未知字段必须被拒绝；响应可加字段，但破坏请求/响应形状的修改必须提升协议版本并同步服务端、客户端与 [protocol.md](protocol.md)。由 [src/protocol.rs](../src/protocol.rs) 的 `rejects_unknown_fields` 测试与 [tests/sidecar.rs](../tests/sidecar.rs) 约束。
- 保持默认资源边界：`cpu_mem_arena = false`、`intra_threads = min(available_parallelism, 4)`、`inter_threads = 1`；服务端对 OCR 推理保持单锁串行化，`health` 不占用推理锁，并保留请求/图片大小上限与连接上限。调整默认值需同步 [README.md](../README.md)、[src/config.rs](../src/config.rs) 与测试。由 [src/config.rs](../src/config.rs)、[src/server.rs](../src/server.rs) 约束。
- 平台传输安全边界不可放宽：Unix socket 必须创建为 `0600`，启动时清理失效 socket 并拒绝与已在监听的进程冲突；Windows 命名管道必须使用仅当前用户 SID 的受保护 DACL、`FILE_FLAG_FIRST_PIPE_INSTANCE` 单实例判定与 `PIPE_REJECT_REMOTE_CLIENTS`，并拒绝与已在监听的进程冲突。Windows 端点的 `--pipe-name` 不得含路径分隔符，默认名包含当前用户 SID。由 [src/server/unix.rs](../src/server/unix.rs)、[src/server/windows.rs](../src/server/windows.rs)、[src/transport/windows.rs](../src/transport/windows.rs) 与 [tests/sidecar.rs](../tests/sidecar.rs) 的权限/ACL/单实例断言约束。

## 图像处理与测试

- 图像解码、EXIF、alpha 合成与透视裁剪归属 [src/image.rs](../src/image.rs)，敲定尺寸的固定点缩放与归一化归属 [src/resize.rs](../src/resize.rs)；不要在模型模块里增加另一套解码/缩放路径，参考实现对齐依赖这些行为。由模块边界与 [src/image.rs](../src/image.rs)、[src/resize.rs](../src/resize.rs) 单元测试约束。
- 模块内部的纯逻辑测试放在 `#[cfg(test)] mod tests`；跨模块与服务端行为放在 `tests/`。Windows 命名管道的底层读写/超时/ACL 单元测试在 [src/transport/windows.rs](../src/transport/windows.rs)，跨平台 sidecar 集成测试在 [tests/sidecar.rs](../tests/sidecar.rs)。依赖 `small` 模型的集成测试保留“缺模型时打印 skip 并返回”的行为，使无模型环境仍能跑其余测试。由 [tests/engine.rs](../tests/engine.rs)、[tests/sidecar.rs](../tests/sidecar.rs) 与 CI 约束。
- 测试 fixture 的期望文本来自 [tests/fixtures/sample_en_zh.png](../tests/fixtures/sample_en_zh.png)；有意改变识别结果时，同一变更更新 fixture 断言与相关文档，不通过放宽阈值掩盖回归。

## Review checklist

- Sidecar 改动是否覆盖未知字段拒绝、结构化错误码、畸形帧后的连接可用性、大小上限与 Unix `0600` / Windows 命名管道 ACL 与单实例约束？
- 模型/ORT 改动是否覆盖张量契约校验、版本与 SHA-256 固定、glibc 2.28 符号与 `$ORIGIN` rpath 验证？
- Windows 改动是否覆盖 `--pipe-name` 参数、命名管道 ACL、脚本语法/路径与原生 `build-windows` CI（含解压包依赖校验与 smoke）？
- 默认值/CLI 改动是否同步了 [README.md](../README.md) 的参数表、`src/config.rs` 与测试？
- 新增行为是否有单元或集成测试，并保持依赖模型测试的显式 skip 路径？
