# Architecture

## Context

`rapidocr-rs` 是一个 Rust crate，同时提供库与 `rapidocr-rs` 可执行文件。库负责把 PP-OCRv6 的检测、方向分类与识别 ONNX 模型封装成 `OcrEngine`；可执行文件通过 `ocr`、`check`、`serve`、`client` 暴露本地 OCR 与本地 sidecar（Unix 使用 Unix Domain Socket，Windows 使用 Named Pipe）。模型文件由外部提供，ONNX Runtime 以官方动态库形式随发布包分发（[README.md](../README.md)）。

## Modules and boundaries

| 区域 | 职责 | 拥有 | 不应负责 |
|---|---|---|---|
| [src/engine.rs](../src/engine.rs) | `OcrEngine` 流水线编排：选项解析、全局缩放、纵向 padding、检测调用、裁剪、可选分类、识别、框映射回原图、过滤与耗时汇总 | `OcrEngine`、`EngineInfo`、`OcrResult` 组装顺序 | 模型张量契约、socket 或协议细节 |
| [src/det.rs](../src/det.rs) | DB 文本检测：输入尺寸计算、归一化、推理、阈值/膨胀/连通域/最小面积矩形/评分/unclip 与阅读顺序排序 | 检测结果 `Quad` 与检测后处理 | 识别、方向分类、协议 |
| [src/cls.rs](../src/cls.rs) | 文本行方向分类：长行中心裁剪、按宽高比批处理、推理、`180` 度旋转 | 分类标签/置信度与旋转动作 | 检测与识别 |
| [src/rec.rs](../src/rec.rs) | 识别：按宽高比批处理、宽度上限、字典解析（ONNX `character` metadata 优先，文件回退）、CTC 贪心解码 | 识别文本与置信度 | 检测、分类与传输 |
| [src/image.rs](../src/image.rs) | 图像字节解码、EXIF 方向、alpha 合成、BGR 转换、垂直 padding、矩形/四边形透视裁剪与旋转 | 图像表示与几何变换 | 模型推理与协议 |
| [src/resize.rs](../src/resize.rs) | 固定点双线性缩放、CHW 归一化、BGR 尺寸校验 | 数值缩放与归一化 | I/O、模型会话、业务规则 |
| [src/model.rs](../src/model.rs) | 进程级 ONNX Runtime 环境（`OnceLock`）、会话构造（优化级别、线程、CPUExecutionProvider、arena）、模型输入/输出契约校验 | ORT 会话生命周期与模型契约 | 后处理、配置默认值、socket |
| [src/config.rs](../src/config.rs) | `EngineConfig` 及子配置、默认值、校验与按模型目录推导路径 | 所有运行时默认值与配置合法性 | 推理实现 |
| [src/types.rs](../src/types.rs) | 公共输出类型 `OcrResult`、`OcrLine`、`Quad`、`Orientation`、`Timings` 与请求覆盖 `RecognizeOptions` 的 serde 形状 | JSON 输出 schema 与 per-request 覆盖字段 | 推理与传输 |
| [src/error.rs](../src/error.rs) | 统一 `Error` 枚举、与 I/O/图像/ORT 错误的转换、协议错误码与可重试性映射 | 稳定错误码与 retryable 判定 | 协议编解码 |
| [src/protocol.rs](../src/protocol.rs) | `Request` / `Response` / `ErrorBody` 线格式、`PROTOCOL_VERSION`、未知字段拒绝 | 协议 schema 与版本常量 | socket 监听与连接管理 |
| [src/server.rs](../src/server.rs) | 服务配置校验、共享状态与连接线程、连接上限/超时、行帧读取、请求分发、引擎互斥锁与 `health` 快路径 | 服务生命周期与协议调度 | 平台端点细节、协议字段语义与 OCR 算法 |
| [src/server/unix.rs](../src/server/unix.rs)、[src/server/windows.rs](../src/server/windows.rs) | 平台监听循环：Unix 绑定 socket/`0600`/失效清理；Windows 绑定命名管道/仅当前用户 DACL/单实例/拒绝远程客户端 | Unix socket 与 Windows named pipe 的监听生命周期 | 请求处理与连接线程 |
| [src/transport.rs](../src/transport.rs)、[src/transport/windows.rs](../src/transport/windows.rs) | 本地流 `LocalStream`；Unix 类型别名与连接；Windows overlapped Named Pipe 读写/超时/克隆、当前用户 SID、仅当前用户 DACL、`--pipe-name` 默认名与校验 | 本地传输字节流与平台连接原语 | 协议 JSON、OCR 推理 |
| [src/cli.rs](../src/cli.rs)、[src/main.rs](../src/main.rs) | clap 命令定义（`ocr`/`serve`/`client`/`check`）、参数到配置的映射（Unix `--socket` / Windows `--pipe-name`）、文本/JSON 输出与退出码 | CLI 表面与输出格式 | 流水线实现 |
| [src/lib.rs](../src/lib.rs) | 模块声明与公开 API re-export | 公共导出面 | 具体机制 |

测试位于各模块的 `#[cfg(test)]`、[tests/engine.rs](../tests/engine.rs) 与 [tests/sidecar.rs](../tests/sidecar.rs)；模型与 ORT 的获取脚本位于 [scripts/](../scripts/)。

## Main flows

本地 OCR（库或 `rapidocr-rs ocr`）：

1. `EngineConfig::from_model_dir`（或 CLI 覆盖）得到配置，`OcrEngine::new` 校验配置并通过 `model::open_session` 打开检测、识别与可选分类会话，同时对张量契约做校验。
2. `OcrEngine::recognize` 解析 per-request 覆盖与默认值，`BgrImage::decode` 解码并应用 EXIF/alpha，再执行全局缩放与纵向 padding。
3. `Detector::detect` 产出文本框；`BgrImage::crop_quad` 逐框透视裁剪；可选 `Classifier::classify_and_rotate` 分类并旋转；`Recognizer::recognize` 做 CTC 解码。
4. 按 `text_score` 过滤空文本与低分行，把框从预处理坐标映射回原图并裁剪到原图范围，组装 `OcrResult` 与各阶段耗时。

Sidecar（`rapidocr-rs serve`）：

1. `ServerConfig` 校验后由平台监听模块绑定端点：Unix 绑定 Unix socket，创建时即设为 `0600` 并注册退出清理；Windows 以仅当前用户 SID 的受保护 DACL、`FILE_FLAG_FIRST_PIPE_INSTANCE` 与 `PIPE_REJECT_REMOTE_CLIENTS` 创建命名管道。已有活跃进程监听同一端点时拒绝启动。
2. 主循环接受连接（Windows 通过 overlapped I/O），超过 `max_connections` 时返回 `server_busy`；每个连接在独立线程中读取一行 JSON（受 `max_request_bytes` 限制，容忍 `\r\n`，超时由平台流实现）。
3. `protocol::Request` 解析后：`health` 直接读取启动时间与静态 `EngineInfo`；`ocr` 先做 base64 与图片大小检查，再获取引擎互斥锁执行识别，所有请求按连接顺序返回一行 `Response`。
4. 畸形 JSON 返回 `bad_request` 且连接继续可用；超大帧返回 `request_too_large` 并关闭连接（[protocol.md](protocol.md)）。

## Change guide

- 结构、依赖或公共契约变化：先读 [project.md](project.md)、[conventions.md](conventions.md) 与对应模块；同步更新 owner 文档与测试。
- 新增模型档位或模型文件：修改 [src/config.rs](../src/config.rs)、[scripts/fetch_models.sh](../scripts/fetch_models.sh)、[scripts/fetch_models.ps1](../scripts/fetch_models.ps1)、[models/README.md](../models/README.md) 与 fixture/集成测试。
- 新增或调整 sidecar 请求/响应：修改 [src/protocol.rs](../src/protocol.rs)、[src/server.rs](../src/server.rs)、[protocol.md](protocol.md) 与 [tests/sidecar.rs](../tests/sidecar.rs)；破坏性变更提升 `PROTOCOL_VERSION`。
- 新增或调整传输/CLI 端点参数：同步修改 [src/transport.rs](../src/transport.rs)、[src/transport/windows.rs](../src/transport/windows.rs)、[src/server/unix.rs](../src/server/unix.rs)、[src/server/windows.rs](../src/server/windows.rs)、[src/cli.rs](../src/cli.rs)、[protocol.md](protocol.md)、README 与平台测试；安全属性（Unix `0600`、Windows 仅当前用户 DACL/单实例/拒绝远程）不可放宽。
- 新增或替换 execution provider：修改 [src/model.rs](../src/model.rs) 与运行时配置，同时更新发布包脚本、兼容性校验、README 与 CI；当前只使用 CPUExecutionProvider。

## Extension points and constraints

- 流水线扩展点在 `OcrEngine::recognize` 的分阶段组合；单个阶段通过各自的 `Detector` / `Classifier` / `Recognizer` 独立持有会话与配置，修改时保持 `engine.rs` 的编排职责。
- 模型契约校验集中在 [src/model.rs](../src/model.rs)；新增模型类型需扩展 `ModelKind`、rank/通道校验与调用方测试。
- 进程级 ORT 环境是 `OnceLock` 单例；服务端所有 OCR 请求共享一个 `Mutex<OcrEngine>`，并发只做连接级隔离，不并行推理。
- Linux 发布链接环境、`$ORIGIN` rpath 与 glibc 符号上限由 [scripts/verify_glibc228.sh](../scripts/verify_glibc228.sh)、[.cargo/config.toml](../.cargo/config.toml) 与 [ci.yml](../.github/workflows/ci.yml) 固定；Windows 发布包由 [scripts/package_release.ps1](../scripts/package_release.ps1) 打包 ORT DLL 与 app-local CRT DLL，并由 [scripts/verify_windows_deps.ps1](../scripts/verify_windows_deps.ps1) 校验非系统依赖全部随包；`ort` 的 `copy-dylibs` 在 Windows 上把 DLL 放到可执行文件目录。相关决策理由见 [Agent Notes](../.agents/notes/README.md)。
