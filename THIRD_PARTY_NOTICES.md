# Third-party notices

This project's own source code is licensed under Apache-2.0. It has runtime and
build-time dependencies; the main ones are listed below. See `Cargo.lock` for the
complete dependency tree and each crate's own license.

## Rust crates

| Crate | License |
|---|---|
| `ort`, `ort-sys` | MIT OR Apache-2.0 |
| `image` and its image-format dependencies | MIT OR Apache-2.0 (see each crate) |
| `clap` | MIT OR Apache-2.0 |
| `serde`, `serde_json` | MIT OR Apache-2.0 |
| `thiserror` | MIT OR Apache-2.0 |
| `base64` | MIT OR Apache-2.0 |
| `kamadak-exif` | BSD-2-Clause |
| `libc` | MIT OR Apache-2.0 |

ONNX Runtime itself is distributed by Microsoft under the MIT License.
Release bundles include the official Linux binaries from
<https://github.com/microsoft/onnxruntime/releases/tag/v1.31.0>:

| Archive | SHA-256 |
|---|---|
| `onnxruntime-linux-x64-1.31.0.tgz` | `cc5c72baf5ae5c8238a6841f0897227be2d02826b9cf98eaf02fdefaeeb03a57` |
| `onnxruntime-linux-aarch64-1.31.0.tgz` | `c5b8b3cca31f3d643a3b313b8f42e2d0f16a4fcefd02cda343d97bd5306afaab` |

Each bundle contains `libonnxruntime.so.1.31.0` and
`libonnxruntime_providers_shared.so`.

## Models

The PP-OCRv6 detection/recognition ONNX models and the PP-OCRv4 mobile
text-line orientation classifier are fetched from
[RapidAI/RapidOCR](https://github.com/RapidAI/RapidOCR), which is
Apache-2.0-licensed. Model files are not committed to this repository; they are
SHA-256 `cc5c72baf5ae5c8238a6841f0897227be2d02826b9cf98eaf02fdefaeeb03a57`):

Model URLs and hashes:

- `PP-OCRv6_det_{tiny,small,medium}.onnx`
- `PP-OCRv6_rec_{tiny,small,medium}.onnx`
- `ppocrv6_tiny_dict.txt`, `ppocrv6_dict.txt` (fallback only; usually embedded)
- `ch_ppocr_mobile_v2.0_cls_infer.onnx` (from `ch_ppocr_mobile_v2.0_cls_mobile.onnx`)

See `models/README.md` and `scripts/fetch_models.sh` for details.

## Development references

The following public projects were studied for algorithm and protocol behavior
only. No source files or crates from them are vendored or linked into this
project:

- [RapidAI/RapidOCR](https://github.com/RapidAI/RapidOCR)
- [mg-chao/paddle-ocr-rs](https://github.com/mg-chao/paddle-ocr-rs)
- [go-restream/pp-ocr-rs](https://github.com/go-restream/pp-ocr-rs)
