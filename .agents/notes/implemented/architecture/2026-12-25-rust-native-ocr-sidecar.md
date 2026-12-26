# Agent Note: Rust-native OCR sidecar instead of Python RapidOCR

Status: implemented

## Problem

FileToText 一类的 Go 主程序需要在本机完成 OCR，并以进程边界调用 OCR 能力。开发初期曾把 Python + RapidOCR sidecar 作为第一版建议方案；该方案会把 Python、OpenCV 与 RapidOCR 带入运行时交付物，与本项目要求的独立 Rust 实现和原生单发布包目标冲突。

## Decision

OCR 引擎与 sidecar 完全用 Rust 实现，使用 `ort` 对接官方 ONNX Runtime 1.31.0 动态库，并自行实现图像解码、缩放、DB 检测后处理、方向分类、CTC 识别解码与 sidecar 协议。RapidOCR 只作为开发期 golden reference，由可选的 `scripts/compare_with_rapidocr.py` 对照，不进入库、CLI 或 sidecar 的运行时依赖。

## Alternatives considered

**Python + RapidOCR sidecar** — FileToText OCR 方案评估中建议的第一版方案，最终未采用：运行时需要 Python、OpenCV 与 RapidOCR，无法满足独立 Rust 实现与原生单发布包的要求；保留为开发期结果对照基准。

## Consequences

- 预处理、后处理、模型张量契约与协议全部由本仓库维护；新增行为需要同时维护 Rust 实现和测试，不能依赖上游 Python 实现兜底。
- 可选对照脚本需要 Python 3、RapidOCR 与 ONNX Runtime Python 包，只在开发期运行；当前文档与验证结果见 [README.md](../../../../README.md)。
- 与 RapidOCR 的差异只作为开发期对照信号，不承诺逐像素一致；核心约束与当前能力见 [docs/project.md](../../../../docs/project.md)。
