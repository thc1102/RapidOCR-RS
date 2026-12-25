use std::{fs, path::PathBuf};

use rapidocr_rs::{BgrImage, EngineConfig, Error, ModelTier, OcrEngine, RecognizeOptions};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn small_models_available() -> bool {
    let models = repo_root().join("models");
    models.join("PP-OCRv6_det_small.onnx").is_file()
        && models.join("PP-OCRv6_rec_small.onnx").is_file()
}

#[test]
fn recognizes_generated_fixture() {
    if !small_models_available() {
        eprintln!("skipping OCR fixture test: run scripts/fetch_models.sh small first");
        return;
    }
    let config = EngineConfig::from_model_dir(repo_root().join("models"), ModelTier::Small, true);
    let mut engine = OcrEngine::new(config).expect("engine should load");
    let bytes = fs::read(repo_root().join("tests/fixtures/sample_en_zh.png"))
        .expect("fixture image should exist");
    let result = engine
        .recognize(&bytes, &RecognizeOptions::default())
        .expect("OCR should succeed");

    assert_eq!((result.width, result.height), (960, 260));
    let texts: Vec<&str> = result.lines.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(
        texts,
        vec![
            "RapidOCR-RS 2026",
            "文档图片识别测试",
            "ONNX Runtime / PP-OCRv6 / sidecar",
        ]
    );
    assert!(result.lines.iter().all(|line| line.score >= 0.5));
    assert!(result.lines.iter().all(|line| line.orientation.is_some()));
    assert!(result.timings_ms.total_ms > 0.0);
}

#[test]
fn rejects_non_image_payload() {
    let error = BgrImage::decode(b"not an image").expect_err("garbage bytes must fail");
    assert!(matches!(error, Error::Image(_)));
}
