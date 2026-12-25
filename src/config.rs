use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

pub const DEFAULT_TEXT_SCORE: f32 = 0.5;
pub const DEFAULT_DET_THRESH: f32 = 0.3;
pub const DEFAULT_DET_BOX_THRESH: f32 = 0.5;
pub const DEFAULT_UNCLIP_RATIO: f32 = 1.6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelTier {
    Tiny,
    Small,
    Medium,
}

impl ModelTier {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tiny => "tiny",
            Self::Small => "small",
            Self::Medium => "medium",
        }
    }

    pub const fn dict_file(self) -> &'static str {
        match self {
            Self::Tiny => "ppocrv6_tiny_dict.txt",
            Self::Small | Self::Medium => "ppocrv6_dict.txt",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitType {
    Min,
    Max,
}

impl LimitType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Min => "min",
            Self::Max => "max",
        }
    }
}

#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    pub intra_threads: usize,
    pub inter_threads: usize,
    pub cpu_mem_arena: bool,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            intra_threads: default_intra_threads(),
            inter_threads: 1,
            cpu_mem_arena: false,
        }
    }
}

/// Default ONNX Runtime intra-op threads: available parallelism capped at 4.
pub fn default_intra_threads() -> usize {
    std::thread::available_parallelism()
        .map(|value| value.get())
        .unwrap_or(1)
        .clamp(1, 4)
}

#[derive(Debug, Clone)]
pub struct GlobalConfig {
    /// Text recognition confidence below which a line is dropped.
    pub text_score: f32,
    /// Resize preprocessing bounds. Set `max_side_len` to 0 to disable.
    pub min_side_len: usize,
    pub max_side_len: usize,
    /// Add letterbox padding around very short/very wide lines before detection.
    pub use_vertical_padding: bool,
    pub min_height: usize,
    pub width_height_ratio: f32,
}

impl Default for GlobalConfig {
    fn default() -> Self {
        Self {
            text_score: DEFAULT_TEXT_SCORE,
            min_side_len: 30,
            max_side_len: 2000,
            use_vertical_padding: true,
            min_height: 30,
            width_height_ratio: 8.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DetConfig {
    pub limit_side_len: usize,
    pub limit_type: LimitType,
    pub mean: [f32; 3],
    pub std: [f32; 3],
    pub thresh: f32,
    pub box_thresh: f32,
    pub max_candidates: usize,
    pub unclip_ratio: f32,
    pub use_dilation: bool,
    pub min_size: usize,
}

impl Default for DetConfig {
    fn default() -> Self {
        Self {
            limit_side_len: 736,
            limit_type: LimitType::Min,
            mean: [0.5; 3],
            std: [0.5; 3],
            thresh: DEFAULT_DET_THRESH,
            box_thresh: DEFAULT_DET_BOX_THRESH,
            max_candidates: 1000,
            unclip_ratio: DEFAULT_UNCLIP_RATIO,
            use_dilation: true,
            min_size: 3,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RecConfig {
    pub image_shape: [usize; 3],
    pub batch_num: usize,
    /// Safety cap for a single recognition tensor's width.
    pub max_image_width: usize,
}

impl Default for RecConfig {
    fn default() -> Self {
        Self {
            image_shape: [3, 48, 320],
            batch_num: 6,
            max_image_width: 4096,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ClsConfig {
    pub image_shape: [usize; 3],
    pub batch_num: usize,
    pub cls_thresh: f32,
    pub labels: Vec<String>,
    /// PP-OCRv4 text-line orientation classifiers are trained on squeezed lines and
    /// need long lines cropped around the center instead of being squeezed.
    pub crop_long_lines: bool,
}

impl Default for ClsConfig {
    fn default() -> Self {
        Self {
            image_shape: [3, 48, 192],
            batch_num: 6,
            cls_thresh: 0.9,
            labels: vec!["0".to_string(), "180".to_string()],
            crop_long_lines: true,
        }
    }
}

/// Everything needed to construct an [`crate::OcrEngine`].
#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub det_model: PathBuf,
    pub rec_model: PathBuf,
    /// Optional fallback dictionary. Models that embed `character` metadata do not
    /// need a dictionary file.
    pub rec_dict: Option<PathBuf>,
    pub cls_model: Option<PathBuf>,
    pub runtime: RuntimeConfig,
    pub global: GlobalConfig,
    pub det: DetConfig,
    pub rec: RecConfig,
    pub cls: ClsConfig,
}

impl EngineConfig {
    /// Build a config for the standard PP-OCRv6 layout inside `models_dir`.
    pub fn from_model_dir(models_dir: impl AsRef<Path>, tier: ModelTier, use_cls: bool) -> Self {
        let models_dir = models_dir.as_ref();
        let det_model = models_dir.join(format!("PP-OCRv6_det_{}.onnx", tier.as_str()));
        let rec_model = models_dir.join(format!("PP-OCRv6_rec_{}.onnx", tier.as_str()));
        let dict = models_dir.join(tier.dict_file());
        let cls_model = if use_cls {
            Some(models_dir.join("ch_ppocr_mobile_v2.0_cls_infer.onnx"))
        } else {
            None
        };
        Self {
            det_model,
            rec_model,
            rec_dict: dict.is_file().then_some(dict),
            cls_model,
            ..Self::default()
        }
    }

    pub fn validate(&self) -> Result<()> {
        if !self.det_model.is_file() {
            return Err(Error::ModelNotFound(self.det_model.clone()));
        }
        if !self.rec_model.is_file() {
            return Err(Error::ModelNotFound(self.rec_model.clone()));
        }
        if let Some(dict) = &self.rec_dict
            && !dict.is_file()
        {
            return Err(Error::ModelNotFound(dict.clone()));
        }
        if let Some(cls) = &self.cls_model
            && !cls.is_file()
        {
            return Err(Error::ModelNotFound(cls.clone()));
        }

        let global = &self.global;
        check_ratio("global.text_score", global.text_score)?;
        if global.min_side_len == 0 {
            return Err(Error::Config(
                "global.min_side_len must be greater than zero".to_string(),
            ));
        }
        if global.max_side_len != 0 && global.max_side_len < global.min_side_len {
            return Err(Error::Config(format!(
                "global.max_side_len ({}) must be >= global.min_side_len ({})",
                global.max_side_len, global.min_side_len
            )));
        }
        if global.min_height == 0 {
            return Err(Error::Config(
                "global.min_height must be greater than zero".to_string(),
            ));
        }
        if global.width_height_ratio != -1.0
            && !(global.width_height_ratio.is_finite() && global.width_height_ratio > 0.0)
        {
            return Err(Error::Config(format!(
                "global.width_height_ratio must be -1 or > 0, got {}",
                global.width_height_ratio
            )));
        }

        let det = &self.det;
        if det.limit_side_len < 32 {
            return Err(Error::Config(format!(
                "det.limit_side_len must be >= 32, got {}",
                det.limit_side_len
            )));
        }
        if det.mean.iter().any(|v| !v.is_finite())
            || det.std.iter().any(|v| !v.is_finite() || *v == 0.0)
        {
            return Err(Error::Config(
                "det mean/std must be finite and std non-zero".to_string(),
            ));
        }
        check_ratio("det.thresh", det.thresh)?;
        check_ratio("det.box_thresh", det.box_thresh)?;
        if det.max_candidates == 0 {
            return Err(Error::Config(
                "det.max_candidates must be greater than zero".to_string(),
            ));
        }
        if !(det.unclip_ratio.is_finite() && det.unclip_ratio > 0.0) {
            return Err(Error::Config(format!(
                "det.unclip_ratio must be > 0, got {}",
                det.unclip_ratio
            )));
        }
        if det.min_size == 0 {
            return Err(Error::Config(
                "det.min_size must be greater than zero".to_string(),
            ));
        }

        validate_image_shape("rec.image_shape", self.rec.image_shape)?;
        if self.rec.batch_num == 0 {
            return Err(Error::Config(
                "rec.batch_num must be greater than zero".to_string(),
            ));
        }
        if self.rec.max_image_width < self.rec.image_shape[2] {
            return Err(Error::Config(format!(
                "rec.max_image_width ({}) must be >= rec.image_shape[2] ({})",
                self.rec.max_image_width, self.rec.image_shape[2]
            )));
        }

        validate_image_shape("cls.image_shape", self.cls.image_shape)?;
        if self.cls.batch_num == 0 {
            return Err(Error::Config(
                "cls.batch_num must be greater than zero".to_string(),
            ));
        }
        check_ratio("cls.cls_thresh", self.cls.cls_thresh)?;
        if self.cls.labels.is_empty() {
            return Err(Error::Config("cls.labels must not be empty".to_string()));
        }

        if self.runtime.intra_threads == 0 {
            return Err(Error::Config(
                "runtime.intra_threads must be greater than zero".to_string(),
            ));
        }
        if self.runtime.inter_threads == 0 {
            return Err(Error::Config(
                "runtime.inter_threads must be greater than zero".to_string(),
            ));
        }

        Ok(())
    }
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            det_model: PathBuf::new(),
            rec_model: PathBuf::new(),
            rec_dict: None,
            cls_model: None,
            runtime: RuntimeConfig::default(),
            global: GlobalConfig::default(),
            det: DetConfig::default(),
            rec: RecConfig::default(),
            cls: ClsConfig::default(),
        }
    }
}

fn check_ratio(name: &str, value: f32) -> Result<()> {
    if !(value.is_finite() && (0.0..=1.0).contains(&value)) {
        return Err(Error::Config(format!(
            "{name} must be in range [0, 1], got {value}"
        )));
    }
    Ok(())
}

fn validate_image_shape(name: &str, shape: [usize; 3]) -> Result<()> {
    if shape[0] != 3 {
        return Err(Error::Config(format!(
            "{name}[0] must be 3 (BGR), got {}",
            shape[0]
        )));
    }
    if shape[1] == 0 || shape[2] == 0 {
        return Err(Error::Config(format!(
            "{name} height/width must be greater than zero, got {shape:?}"
        )));
    }
    Ok(())
}
