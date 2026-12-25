# rapidocr-rs

基于 **Rust + ONNX Runtime (`ort`)** 的 **PP-OCRv6** 文本检测、方向分类与文字识别实现，同时提供一个通过 Unix Domain Socket 调用的本地 OCR sidecar，便于像 FileToText 这样的 Go 主程序以进程边界方式接入。

本项目是独立实现：运行时不依赖 RapidOCR、Python、OpenCV 或任何参考仓库的代码。算法与协议都是本仓库自己编写的，开发期只把 RapidOCR 当作结果对照的 golden reference。

## 特性

- **完整 PP-OCRv6 流水线**：DB 文本检测 → 文本行方向分类（PP-OCRv4 mobile cls，可选）→ CTC 识别 → 按阅读顺序输出文本框与置信度。
- **Rust 原生前后处理**：EXIF 方向校正、透明图合成、固定点双线性缩放、透视裁剪与双三次采样、DB 后处理（阈值、2×2 膨胀、连通域、最小面积外接矩形、多边形均值打分、unclip）、CTC 贪心解码。
- **字符表自动发现**：优先读取 PP-OCRv6 recognition ONNX 内嵌的 `character` metadata；缺失时再回退到 `--dict` 指定的 txt。
- **PP-OCRv6 tiny / small / medium**：按模型目录和 `--tier` 选择，默认 `small`。
- **两层接口**：
  - 命令行本地 OCR：`rapidocr-rs ocr`
  - Unix Socket sidecar：`rapidocr-rs serve`，行分隔 JSON 协议，见 [docs/protocol.md](docs/protocol.md)
- **ONNX Runtime 1.31.0（官方动态库）**：使用微软官方 Linux（x86_64 / aarch64）版 `libonnxruntime.so.1.31.0`，发布包随二进制附带该库与 `libonnxruntime_providers_shared.so`，通过 `$ORIGIN` rpath 从可执行文件同目录加载；目标机无需另装 ONNX Runtime。官方库实测最高依赖 `GLIBC_2.28`、`GLIBCXX_3.4.22`。
- **资源可控**：默认关闭 ORT CPU memory arena；线程数默认 `min(可用 CPU, 4)`，可显式指定；sidecar 对并发推理串行化，避免多个大张量同时占用内存。
- **可审计的 sidecar 协议**：严格未知字段校验、请求/图片大小上限、socket 权限 `0600`、结构化错误码、连接级错误隔离。

## 快速开始

环境要求：Linux x86_64 / aarch64（sidecar 使用 Unix Domain Socket），Rust **≥ 1.92**（用 rustup 安装最新 stable），C/C++ 工具链与 curl。当前在 Debian 13、Rust 1.101.0 上验证。

目标设备最低要求：**glibc ≥ 2.28** 且 `libstdc++` 提供 `GLIBCXX_3.4.22` + `CXXABI_1.3.11`（Debian 10、RHEL/Rocky 8 等自带版本满足）。要生产 glibc 2.28 兼容产物，请使用下面“glibc 2.28 兼容构建”一节的方式，不要在较新的系统上直接链接。

```bash
# 1) 依赖（Debian/Ubuntu）
sudo apt-get update
sudo apt-get install -y build-essential curl ca-certificates

# 2) Rust 最新 stable
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
. "$HOME/.cargo/env"

# 3) 拉取 small 档模型（tiny / small / medium / all 都可选）
scripts/fetch_models.sh small

# 4) 构建（自动下载并校验官方 ONNX Runtime 1.31.0）
scripts/build.sh

# 5) 检查模型与 ORT 会话
./target/release/rapidocr-rs check

# 6) 单图识别
./target/release/rapidocr-rs ocr --json tests/fixtures/sample_en_zh.png
```

模型放在 `models/`，文件命名约定与 SHA-256 见 [models/README.md](models/README.md)。模型二进制不入库，由 `scripts/fetch_models.sh` 下载并校验。

> 没有安装 `rustup`、而是使用发行版自带老版本 Rust 时，可能因 `ort 2.0.0-rc.15` 的 MSRV 而无法编译。建议始终用最新 stable。

### glibc 2.28 兼容构建

二进制最终依赖的 glibc 符号版本由**链接环境**决定，因此必须在 glibc 2.28 的构建环境里完成最终链接。仓库使用 `manylinux_2_28`（AlmaLinux 8，glibc 2.28）作为构件环境，链接官方 ONNX Runtime 1.31.0 动态库。脚本会按当前机器架构自动选择 x86_64 或 aarch64 工具链与官方库；CI 同时构建两种架构：

```bash
# 本地需要 Docker；按当前主机架构构建、编译、测试、校验并生成 dist/ 产物
./scripts/docker_build_glibc228.sh

# 也可以直接跑 make 目标
make glibc228
```

推送 `main`、提交 PR 或手动触发（workflow_dispatch）时，`.github/workflows/ci.yml` 会在 GitHub Actions 中并行构建 x86_64（`ubuntu-24.04`）与 aarch64（`ubuntu-24.04-arm`）两套产物，并在通过后分别上传 artifact：

- `rapidocr-rs-linux-x86_64-glibc228`
- `rapidocr-rs-linux-aarch64-glibc228`

本地 Docker 脚本只构建当前主机架构；要直接构建 aarch64 产物需要 ARM64 主机（CI 已覆盖）。

发布包目录内容（`dist/rapidocr-rs-<version>-<x86_64|aarch64>-linux-glibc228.tar.gz`）：

```text
rapidocr-rs
libonnxruntime.so.1.31.0
libonnxruntime.so.1 -> libonnxruntime.so.1.31.0
libonnxruntime.so -> libonnxruntime.so.1
libonnxruntime_providers_shared.so
models/README.md
docs/protocol.md
LICENSE  README.md  THIRD_PARTY_NOTICES.md
```

部署时把发布包解压后，将模型放入同级的 `models/`，直接执行 `./rapidocr-rs` 即可；可执行文件的 rpath 为 `$ORIGIN`，无需设置 `LD_LIBRARY_PATH`。发布包附带 `.sha256` 校验文件。

用以下脚本可复核最终产物（构建环境内或任意装有 binutils 的主机）：

```bash
scripts/verify_glibc228.sh target/release/rapidocr-rs \
  .cache/onnxruntime-linux-x64-1.31.0/lib/libonnxruntime.so.1.31.0
```

脚本要求二进制与 ONNX Runtime 库的最高 `GLIBC` ≤ 2.28、`GLIBCXX` ≤ 3.4.22、`CXXABI` ≤ 1.3.11，并检查 `$ORIGIN` rpath 与 `libonnxruntime.so.1` 的解析结果。

> 如果直接执行 `cargo build --release`，需要自行设置 `ORT_LIB_PATH`（官方 ONNX Runtime 的 `lib/` 目录）与 `ORT_PREFER_DYNAMIC_LINK=1`；`scripts/build.sh` 已封装这些步骤。

## CLI

### 本地单图识别

```bash
rapidocr-rs ocr [选项] <图片路径>
```

- `--models-dir <DIR>`：模型目录，默认 `models`
- `--tier <tiny|small|medium>`：默认 `small`
- `--det-model` / `--rec-model` / `--dict` / `--cls-model`：逐项覆盖模型或字典路径
- `--no-cls`：不加载方向分类器
- `--intra-threads` / `--inter-threads` / `--cpu-mem-arena`：ORT 线程与内存配置
- `--text-score` / `--box-thresh` / `--unclip-ratio`：本次请求的阈值覆盖
- `--json`：输出完整 JSON；否则每行一个识别文本

示例：

```bash
./target/release/rapidocr-rs ocr --json --text-score 0.6 tests/fixtures/sample_en_zh.png
```

### 模型检查

```bash
./target/release/rapidocr-rs check
./target/release/rapidocr-rs check --json
```

会实际打开三个 ONNX 会话并校验输入输出 tensor 契约，因此既能检查文件存在，也能尽早发现模型错配、字典类数不一致等问题。

### Sidecar 服务端

```bash
./target/release/rapidocr-rs serve \
  --socket /tmp/rapidocr-rs.sock \
  --models-dir models --tier small
```

- socket 默认 `/tmp/rapidocr-rs.sock`，创建时即使用 `0600` 权限
- 启动时会清理同路径下已失效的 socket；如果已有进程在监听则拒绝启动
- `--max-request-bytes`（默认 64 MiB）、`--max-image-bytes`（默认 32 MiB）、`--idle-timeout-secs`（默认 300）、`--max-connections`（默认 32）
- 服务端不主动下载模型，不执行任何外部程序
- 同一时刻只运行一个 OCR 推理，其他请求按互斥锁排队；健康检查不占用推理锁

### Sidecar 客户端

```bash
./target/release/rapidocr-rs client --socket /tmp/rapidocr-rs.sock \
  --json tests/fixtures/sample_en_zh.png
```

客户端会读取图片、base64 编码、发送一条 `ocr` 请求并打印结果。它适合手工联调；生产集成建议按 [docs/protocol.md](docs/protocol.md) 直接实现 Unix Socket 客户端。

## Sidecar 协议速览

传输：Unix Domain Socket。每行一条 UTF-8 JSON 请求，每行一条 JSON 响应；支持在同一连接上连续发送多条请求。

```json
{"op":"health","id":"h1"}
```

```json
{"op":"ocr","id":"req-1","image_base64":"<base64>","options":{"text_score":0.5,"use_cls":true}}
```

成功响应：

```json
{
  "id": "req-1",
  "ok": true,
  "result": {
    "width": 960,
    "height": 260,
    "lines": [
      {
        "text": "RapidOCR-RS 2026",
        "score": 0.999,
        "box": [[35, 23], [512, 19], [513, 76], [35, 81]],
        "orientation": {"label": "0", "score": 0.99}
      }
    ],
    "timings_ms": {"decode_ms": 0.5, "preprocess_ms": 0.1, "det_ms": 190.0, "cls_ms": 3.0, "rec_ms": 60.0, "total_ms": 255.0}
  }
}
```

失败响应：

```json
{"id":"req-1","ok":false,"error":{"code":"invalid_image","message":"invalid image: ...","retryable":false}}
```

完整字段、错误码、Go 客户端示例、边界与超时建议见 [docs/protocol.md](docs/protocol.md)。

## 工作流与默认参数

```text
图像字节
  └─ 解码 (PNG/JPEG/WebP/BMP/TIFF/GIF, EXIF 方向, alpha 合成)
      └─ 全局缩放：max side ≤ 2000, min side ≥ 30，边长取 32 倍数
          └─ 纵向 padding：h ≤ 30 或 w/h > 8 时居中补黑边
              └─ 检测：limit_side_len=736(min), thresh=0.3, box_thresh=0.5,
              │         unclip=1.6, 2×2 膨胀, DB 后处理
              ├─ 透视裁剪（双三次）+ 竖排裁剪自动转 90°
              └─ 方向分类（PP-OCRv4 mobile cls, 3×48×192, 阈值 0.9）
                  └─ 识别（PP-OCRv6 rec, 3×48×320, batch=6, CTC 贪心）
                      └─ 过滤空文本与低分，框映射回原图
```

主要默认值：

| 项 | 默认 |
|---|---|
| 全局 `text_score` | 0.5 |
| 全局缩放 | min 30 / max 2000 |
| 纵向 padding | `min_height=30`, `width_height_ratio=8` |
| 检测缩放 | `limit_side_len=736`, `limit_type=min` |
| DB | `thresh=0.3`, `box_thresh=0.5`, `unclip_ratio=1.6`, dilation on |
| 识别 | `[3,48,320]`, batch 6, 单样本宽度上限 4096 |
| 分类 | `[3,48,192]`, batch 6, `cls_thresh=0.9` |
| ORT | intra=`min(cpu,4)`, inter=1, CPU memory arena off |

每请求可覆盖 `text_score`、`box_thresh`、`unclip_ratio`、`use_cls`。当 `use_cls=true` 但引擎没有加载分类模型时，请求会返回明确错误，不会静默跳过。

## 验证

```bash
cargo test                 # 单元 + 集成测试
cargo clippy --all-targets -- -D warnings
cargo fmt --all -- --check
scripts/smoke_sidecar.sh   # 真实启动 sidecar + bundled client 的端到端 smoke test
```

当前有 26 个单元测试与 3 个集成测试。集成测试覆盖：

- 真实加载 small 模型并识别 `tests/fixtures/sample_en_zh.png`（中英文、混合行）
- 启动真实 sidecar 子进程，验证 `0600` socket、`health`、`ocr`、畸形 JSON 错误隔离
- 非图片字节被拒绝

如果模型文件不存在，依赖模型的集成测试会打印 skip 提示并正常返回，方便在没有模型的 CI 机器上跑其余测试。

### 与 RapidOCR 的可选对照

仓库附带 [scripts/compare_with_rapidocr.py](scripts/compare_with_rapidocr.py)，仅用于开发期对照，运行时不需要 Python：

```bash
git clone --depth 1 https://github.com/RapidAI/RapidOCR.git .refs/RapidOCR
python -m venv .venv
.venv/bin/pip install rapidocr onnxruntime pillow
.venv/bin/python scripts/compare_with_rapidocr.py \
  --models-dir models \
  .refs/RapidOCR/python/tests/test_files/*.png \
  .refs/RapidOCR/python/tests/test_files/*.jpg
```

在当前 30 张 RapidOCR 测试图上，最终实现有 21/30 张图的文本序列与 Python 完全一致；其余差异主要是：

- 1–2 px 的检测框差异导致的密集排版行顺序差异（如 `ch_en_num.jpg`）；
- 个别多语言字符的单字差异（如 `￥`/`¥`、天城文、泰米尔文）；
- 合成图片上 Python 未检出而 Rust 多检出一行，或少检出透明图中极低置信度的一行；
- `return_word_box` 专用压力图未实现单字框，因此行数不同。

这些差异不影响本项目作为独立 OCR sidecar 使用；如果目标是与某个 RapidOCR 版本逐像素一致，需要继续对齐 JPEG 解码器、OpenCV 的固定点插值/最小外接矩形细节。文本内容与核心识别准确率已经对齐到可以直接上线的水平。

## 资源与性能观察

在一台 4 vCPU 的 Linux 主机、`small` 模型、release 构建下实测（单进程、冷启动，含模型加载的 wall time）：

| 图片 | 线程 | wall | 内部 `total_ms` | 峰值 RSS |
|---|---|---|---|---|
| `ch_doc_server.png` 323×430 | auto(4) | ~0.39 s | ~223 ms | ~249 MB |
| `ch_en_num.jpg` 323×430 | auto(4) | ~0.47 s | ~304 ms | ~164 MB |
| `sample_en_zh.png` 960×260 | auto(4) | ~0.68 s | ~501 ms | ~332 MB |

注意检测输入由 `limit_side_len(min)` 决定，宽而矮的图片会被放大到约 736 高、数千宽，耗时和峰值 RSS 都会上升；这是 PP-OCRv6 默认策略的行为。可以用 `--intra-threads 1/2` 降低 CPU 使用，或对过宽的输入在上层做切片。sidecar 同时只运行一个推理，额外连接会排队，不会叠加多份大张量内存。

## 目录结构

```text
src/
  main.rs, cli.rs          # CLI 与 client/server 子命令
  engine.rs                # 流水线编排、全局缩放、padding、框映射
  det.rs                   # DB 检测模型、连通域、最小面积矩形、unclip
  cls.rs                   # 文本行方向分类
  rec.rs                   # 识别预处理与 CTC 解码
  image.rs                 # 解码、EXIF、alpha、透视裁剪、旋转
  resize.rs                # 固定点双线性缩放、归一化
  model.rs                 # ORT 环境、会话构建、tensor 契约校验
  protocol.rs, server.rs   # sidecar 协议与 Unix Socket 服务
  config.rs, types.rs      # 配置与输出类型
tests/                     # 集成测试与自生成的测试图片
scripts/                   # 模型下载、RapidOCR 对照、smoke test
docs/protocol.md           # sidecar 协议完整说明
models/README.md           # 模型命名、来源与校验
```

## 已知限制

- sidecar 只支持 Unix Domain Socket；Windows 需要改成 Named Pipe 或 localhost TCP，目前未实现。
- sidecar 没有 TLS/鉴权层，安全性依赖 socket 文件权限（`0600`）和本机账户隔离。
- 请求图片以 base64 放在 JSON 中，有约 33% 的传输开销；对超大图建议在调用方先压缩或切片。
- 未实现 `return_word_box` 单字框、多页 PDF、GPU/CUDA EP。当前只使用 CPUExecutionProvider，以获得最简单、可复现的部署。
- 识别结果中的 `box` 为原图像素坐标，顺序为左上、右上、右下、左下；sidecar 会保证每条有效行都有该字段，但不对框做像素级跨实现一致性承诺。

## 许可证与第三方

- 本仓库代码：Apache-2.0，见 [LICENSE](LICENSE)。
- 模型：来自 [RapidAI/RapidOCR](https://github.com/RapidAI/RapidOCR) 的 APACHE-2.0 发布物，具体来源与 SHA-256 见 [models/README.md](models/README.md) 和 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
- Rust 依赖：`ort` (MIT OR Apache-2.0)、`image` (MIT OR Apache-2.0)、`clap`、`serde`、`base64`、`thiserror`、`kamadak-exif`、`libc` 等，许可证以各自 crate 为准。
