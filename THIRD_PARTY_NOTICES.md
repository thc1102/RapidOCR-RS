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
| `windows-sys` | MIT OR Apache-2.0 |

ONNX Runtime itself is distributed by Microsoft under the MIT License.
Release bundles include the official binaries from
<https://github.com/microsoft/onnxruntime/releases/tag/v1.31.0>:

| Archive | SHA-256 |
|---|---|
| `onnxruntime-linux-x64-1.31.0.tgz` | `cc5c72baf5ae5c8238a6841f0897227be2d02826b9cf98eaf02fdefaeeb03a57` |
| `onnxruntime-linux-aarch64-1.31.0.tgz` | `c5b8b3cca31f3d643a3b313b8f42e2d0f16a4fcefd02cda343d97bd5306afaab` |
| `onnxruntime-win-x64-1.31.0.zip` | `3958d8a44984160692c1b4ffd0de3cb48f8c39f9d34bb31e433db06e30b82195` |

Linux bundles contain `libonnxruntime.so.1.31.0` and
`libonnxruntime_providers_shared.so`. The Windows release zip contains
`onnxruntime.dll` and `onnxruntime_providers_shared.dll` from the official
archive.

## Microsoft Visual C++ Redistributable runtime

Windows release zips include app-local copies of the Microsoft Visual C++
Redistributable CRT DLLs (the `Microsoft.VC*.CRT` folder from the Visual Studio
installation, such as `msvcp140.dll`, `msvcp140_1.dll`, `vcruntime140.dll`, and
`vcruntime140_1.dll`) so the target machine needs no separate runtime
installation. These Microsoft DLLs are redistributed unmodified under the
Microsoft Visual Studio license terms; they are not part of this project's
source code or its Apache-2.0 license.

## Models

The PP-OCRv6 detection/recognition ONNX models and the PP-OCRv4 mobile
text-line orientation classifier are fetched from
[RapidAI/RapidOCR](https://github.com/RapidAI/RapidOCR), which is
Apache-2.0-licensed. Model files are not committed to this repository; they are
downloaded with SHA-256 verification by `scripts/fetch_models.sh` or
`scripts/fetch_models.ps1`.

Model URLs and hashes:

- `PP-OCRv6_det_{tiny,small,medium}.onnx`
- `PP-OCRv6_rec_{tiny,small,medium}.onnx`
- `ppocrv6_tiny_dict.txt`, `ppocrv6_dict.txt` (fallback only; usually embedded)
- `ch_ppocr_mobile_v2.0_cls_infer.onnx` (from `ch_ppocr_mobile_v2.0_cls_mobile.onnx`)

See `models/README.md`, `scripts/fetch_models.sh`, and `scripts/fetch_models.ps1`
for details.

## Development references

The following public projects were studied for algorithm and protocol behavior
only. No source files or crates from them are vendored or linked into this
project:

- [RapidAI/RapidOCR](https://github.com/RapidAI/RapidOCR)
- [mg-chao/paddle-ocr-rs](https://github.com/mg-chao/paddle-ocr-rs)
- [go-restream/pp-ocr-rs](https://github.com/go-restream/pp-ocr-rs)
