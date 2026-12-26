# rapidocr-rs

## Purpose

rapidocr-rs 为需要本机 OCR 的可信进程（例如 Go 主程序 FileToText）提供独立的 PP-OCRv6 文本检测、方向分类与文字识别能力，既可作为 Rust 库/CLI 单次调用，也可作为 Unix Domain Socket（Unix）或 Named Pipe（Windows）sidecar 以进程边界方式接入。用户向功能与使用示例见 [README.md](../README.md)。

## Scope

本仓库拥有：PP-OCRv6 检测、方向分类与识别流水线及 Rust 原生前后处理；模型张量契约校验；本地 CLI（`ocr`、`check`、`serve`、`client`）；sidecar 协议、Unix Domain Socket 传输与 Windows Named Pipe 传输；模型与 ONNX Runtime 获取脚本（Linux bash 与 Windows PowerShell）；Linux glibc 2.28 兼容构建/校验/打包、Windows x64 构建/校验/打包与两平台 CI；单元/集成测试及开发期对照脚本。模型与 ORT 的获取细节分别见 [models/README.md](../models/README.md)、[scripts/fetch_ort.sh](../scripts/fetch_ort.sh) 与 [scripts/fetch_ort.ps1](../scripts/fetch_ort.ps1)。

## Constraints and non-goals

- 运行时只使用 Rust 与 ONNX Runtime（`ort` + 官方 `libonnxruntime` 动态库）；不依赖 RapidOCR、Python、OpenCV 或参考仓库代码；RapidOCR 仅作为开发期 golden reference（[README.md](../README.md)）。
- Linux 发布与 CI 面向 x86_64 / aarch64，目标 glibc ≥ 2.28，随包携带 ONNX Runtime 动态库并通过 `$ORIGIN` rpath 加载（[README.md](../README.md)、[.cargo/config.toml](../.cargo/config.toml)）。
- Windows 发布与 CI 面向 Windows 10 及以上 x64，随包携带官方 ONNX Runtime x64 DLL 与 app-local VC++ CRT DLL，目标机解压即用、零安装；不提供 32 位或 ARM64 产物，发布 zip 不含模型（[README.md](../README.md)、[scripts/package_release.ps1](../scripts/package_release.ps1)）。
- 非目标（当前）：其他本地传输（例如 Windows localhost TCP）、TLS 与应用层鉴权、GPU/CUDA execution provider、`return_word_box` 单字框、多页 PDF、与 RapidOCR 的像素级逐实现一致性。
- 模型二进制不入库，由 `scripts/fetch_models.sh` 或 `scripts/fetch_models.ps1` 下载并校验同一组 SHA-256；模型名与来源见 [models/README.md](../models/README.md)。
- 许可证：代码 Apache-2.0（[LICENSE](../LICENSE)）；模型与第三方声明见 [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md)。
- 默认资源策略：ORT CPU memory arena 关闭；`intra_threads = min(可用 CPU, 4)`、`inter_threads = 1`；sidecar 同一时刻只运行一个 OCR 推理（[README.md](../README.md)、[src/config.rs](../src/config.rs)、[src/server.rs](../src/server.rs)）。

## Interfaces

| 接口 | Owner | 说明 |
|---|---|---|
| CLI | [README.md](../README.md)、[src/cli.rs](../src/cli.rs) | `ocr`、`check`、`serve`、`client` 子命令 |
| Rust 库 | [src/lib.rs](../src/lib.rs) | 导出 `OcrEngine`、`EngineConfig`、`Error`、输出与协议类型，以及 `server`、`transport` 模块 |
| Sidecar 协议 | [protocol.md](protocol.md) | 行分隔 JSON、Unix Domain Socket / Windows Named Pipe、协议版本 1 |
| 模型目录 | [models/README.md](../models/README.md) | tiny/small/medium 模型与字典命名 |
| Linux 发布包 | [README.md](../README.md)、[scripts/package_release.sh](../scripts/package_release.sh) | 可执行文件、ORT Linux 动态库、文档与第三方声明 |
| Windows 发布包 | [README.md](../README.md)、[scripts/package_release.ps1](../scripts/package_release.ps1)、[scripts/verify_windows_deps.ps1](../scripts/verify_windows_deps.ps1) | exe、ORT Windows DLL、app-local VC++ CRT DLL、文档与依赖自包含校验 |

## Glossary

| 术语 | 含义 |
|---|---|
| Tier | 模型档位：`tiny` / `small` / `medium`，对应不同检测与识别 ONNX 文件；默认 `small`。 |
| Sidecar | `rapidocr-rs serve` 启动的本机服务进程；Unix 监听 Unix Domain Socket，Windows 监听 Named Pipe。 |
| ORT | ONNX Runtime；本仓库固定使用官方 1.31.0 动态库与 `ort` 的 `api-31` ABI。 |
| Det / Cls / Rec | 文本检测 / 文本行方向分类 / 文字识别三个 PP-OCRv6 阶段。 |
| DB | 文本检测后处理（阈值、膨胀、连通域、最小面积矩形、unclip 等）。 |
| CTC | 识别输出的贪心解码方式，用于合并 blank 与重复 token。 |
| RapidOCR | RapidAI 的 Python OCR 实现，仅作为开发期对照基准。 |
