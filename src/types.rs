use serde::{Deserialize, Serialize};

/// Four image points, ordered top-left, top-right, bottom-right, bottom-left.
pub type Quad = [[f32; 2]; 4];

/// Per-request overrides. Missing fields fall back to the engine defaults.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RecognizeOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_score: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_cls: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub box_thresh: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unclip_ratio: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Orientation {
    pub label: String,
    pub score: f32,
}

/// A single recognized line. `box` is in original image pixel coordinates, ordered
/// top-left, top-right, bottom-right, bottom-left.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OcrLine {
    pub text: String,
    pub score: f32,
    #[serde(rename = "box")]
    pub bbox: [[f32; 2]; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orientation: Option<Orientation>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Timings {
    pub decode_ms: f64,
    pub preprocess_ms: f64,
    pub det_ms: f64,
    pub cls_ms: f64,
    pub rec_ms: f64,
    pub total_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OcrResult {
    pub width: u32,
    pub height: u32,
    pub lines: Vec<OcrLine>,
    pub timings_ms: Timings,
}

impl OcrResult {
    /// Newline-joined recognition text.
    pub fn text(&self) -> String {
        self.lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }
}
