#!/usr/bin/env python3
"""Compare the Rust sidecar's OCR output with RapidOCR's Python pipeline.

This is an optional development/verification helper. The runtime never depends
on Python; install RapidOCR in a virtualenv to use it:

    python -m venv .venv
    .venv/bin/pip install rapidocr onnxruntime pillow
    .venv/bin/python scripts/compare_with_rapidocr.py \
        --models-dir models --bin target/release/rapidocr-rs \
        .refs/RapidOCR/python/tests/test_files/*.jpg
"""

from __future__ import annotations

import argparse
import difflib
import json
import subprocess
import sys
from pathlib import Path

from rapidocr import RapidOCR
from rapidocr.utils.typings import LangCls, LangDet, LangRec, ModelType, OCRVersion


def build_engine(root: Path) -> RapidOCR:
    models = root / "models"
    params = {
        "Global.use_cls": True,
        "Global.text_score": 0.5,
        "Det.ocr_version": OCRVersion.PPOCRV6,
        "Det.model_type": ModelType.SMALL,
        "Det.lang_type": LangDet.CH,
        "Det.model_path": str(models / "PP-OCRv6_det_small.onnx"),
        "Rec.ocr_version": OCRVersion.PPOCRV6,
        "Rec.model_type": ModelType.SMALL,
        "Rec.lang_type": LangRec.CH,
        "Rec.model_path": str(models / "PP-OCRv6_rec_small.onnx"),
        "Rec.rec_keys_path": str(models / "ppocrv6_dict.txt"),
        "Cls.ocr_version": OCRVersion.PPOCRV4,
        "Cls.model_type": ModelType.MOBILE,
        "Cls.lang_type": LangCls.CH,
        "Cls.model_path": str(models / "ch_ppocr_mobile_v2.0_cls_infer.onnx"),
    }
    return RapidOCR(params=params)


def python_result(engine: RapidOCR, image: Path) -> dict:
    result = engine(str(image))
    lines = []
    if result.txts is not None:
        for box, text, score in zip(result.boxes, result.txts, result.scores):
            lines.append(
                {
                    "text": str(text),
                    "score": float(score),
                    "box": [[float(x), float(y)] for x, y in box],
                }
            )
    return {"lines": lines}


def rust_result(binary: Path, root: Path, image: Path) -> dict:
    completed = subprocess.run(
        [str(binary), "ocr", "--models-dir", str(root / "models"), "--json", str(image)],
        cwd=root,
        capture_output=True,
        text=True,
        timeout=180,
    )
    if completed.returncode != 0:
        raise RuntimeError(f"rapidocr-rs failed: {completed.stderr.strip()}")
    return json.loads(completed.stdout)


def box_delta(left: list, right: list) -> float:
    return max(
        abs(a - b)
        for p1, p2 in zip(left, right, strict=True)
        for a, b in zip(p1, p2, strict=True)
    )


def text_similarity(left: list[str], right: list[str]) -> float:
    return difflib.SequenceMatcher(a=left, b=right).ratio()


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("images", nargs="+", type=Path)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent)
    parser.add_argument("--bin", type=Path, default=Path("target/release/rapidocr-rs"))
    parser.add_argument("--save-dir", type=Path)
    args = parser.parse_args()

    root = args.root.resolve()
    binary = args.bin if args.bin.is_absolute() else root / args.bin
    if args.save_dir:
        args.save_dir.mkdir(parents=True, exist_ok=True)
    engine = build_engine(root)

    all_exact = 0
    all_total = 0
    for image in args.images:
        image = image.resolve()
        py = python_result(engine, image)
        rs = rust_result(binary, root, image)
        py_lines, rs_lines = py["lines"], rs["lines"]
        py_texts = [line["text"] for line in py_lines]
        rs_texts = [line["text"] for line in rs_lines]
        exact = py_texts == rs_texts
        all_exact += int(exact)
        all_total += 1
        similarity = text_similarity(py_texts, rs_texts)
        max_score_delta = 0.0
        max_box_delta = 0.0
        matched = 0
        for py_line in py_lines:
            candidates = [line for line in rs_lines if line["text"] == py_line["text"]]
            if not candidates:
                continue
            best = min(candidates, key=lambda line: box_delta(py_line["box"], line["box"]))
            max_score_delta = max(max_score_delta, abs(py_line["score"] - best["score"]))
            max_box_delta = max(max_box_delta, box_delta(py_line["box"], best["box"]))
            matched += 1
        print(
            f"{image.name}: python={len(py_lines)} rust={len(rs_lines)} "
            f"exact={exact} text_similarity={similarity:.3f} "
            f"score_delta={max_score_delta:.4f} box_delta={max_box_delta:.1f} "
            f"matched={matched}"
        )
        if not exact:
            for line in py_texts:
                print(f"  py: {line}")
            for line in rs_texts:
                print(f"  rs: {line}")
        if args.save_dir:
            stem = image.stem
            (args.save_dir / f"{stem}.python.json").write_text(
                json.dumps(py, ensure_ascii=False, indent=2), encoding="utf-8"
            )
            (args.save_dir / f"{stem}.rust.json").write_text(
                json.dumps(rs, ensure_ascii=False, indent=2), encoding="utf-8"
            )
    print(f"exact sequence matches: {all_exact}/{all_total}")
    return 0 if all_exact == all_total else 1


if __name__ == "__main__":
    sys.exit(main())

