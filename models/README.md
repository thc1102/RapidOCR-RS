# Models

Place PP-OCRv6 ONNX models and the orientation classifier here. The runtime does
not download models implicitly.

```sh
scripts/fetch_models.sh small
```

On Windows:

```powershell
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/fetch_models.ps1 small
```

The expected filenames are:

| Tier | Detection | Recognition | Optional fallback dictionary |
|---|---|---|---|
| tiny | `PP-OCRv6_det_tiny.onnx` | `PP-OCRv6_rec_tiny.onnx` | `ppocrv6_tiny_dict.txt` |
| small | `PP-OCRv6_det_small.onnx` | `PP-OCRv6_rec_small.onnx` | `ppocrv6_dict.txt` |
| medium | `PP-OCRv6_det_medium.onnx` | `PP-OCRv6_rec_medium.onnx` | `ppocrv6_dict.txt` |

The text-line orientation classifier is
`ch_ppocr_mobile_v2.0_cls_infer.onnx` (RapidOCR's PP-OCRv4 mobile classifier).
All PP-OCRv6 recognition models used here embed their character list in ONNX
metadata, so the dictionary file is only a fallback when that metadata is
absent or when `--dict` is explicitly supplied.

Model source: [RapidAI/RapidOCR](https://github.com/RapidAI/RapidOCR),
ModelScope revision `v3.10.0`. See the project README for license notes.
The binaries are intentionally ignored by git; fetch them with
`scripts/fetch_models.sh` or `scripts/fetch_models.ps1`, which verify the same
SHA-256 checksums.
