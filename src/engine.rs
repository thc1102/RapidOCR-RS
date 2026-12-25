use std::time::Instant;

use serde::Serialize;

use crate::{
    cls::{Classifier, ClsResult},
    config::{EngineConfig, GlobalConfig},
    det::Detector,
    error::{Error, Result},
    image::BgrImage,
    rec::Recognizer,
    types::{OcrLine, OcrResult, Orientation, Quad, RecognizeOptions, Timings},
};

/// Immutable metadata about the loaded models, exposed by the sidecar health call.
#[derive(Debug, Clone, Serialize)]
pub struct EngineInfo {
    pub version: String,
    pub det_model: String,
    pub rec_model: String,
    pub cls_model: Option<String>,
    pub dictionary_entries: usize,
    pub use_cls: bool,
    pub intra_threads: usize,
    pub inter_threads: usize,
    pub cpu_mem_arena: bool,
}

/// Full PP-OCRv6 pipeline: detection, optional orientation classification, recognition.
pub struct OcrEngine {
    detector: Detector,
    classifier: Option<Classifier>,
    recognizer: Recognizer,
    config: EngineConfig,
    info: EngineInfo,
}

impl OcrEngine {
    pub fn new(config: EngineConfig) -> Result<Self> {
        config.validate()?;
        let detector = Detector::new(&config.det_model, config.det.clone(), &config.runtime)?;
        let recognizer = Recognizer::new(
            &config.rec_model,
            config.rec_dict.as_deref(),
            config.rec.clone(),
            &config.runtime,
        )?;
        let classifier = match &config.cls_model {
            Some(path) => Some(Classifier::new(path, config.cls.clone(), &config.runtime)?),
            None => None,
        };
        let info = EngineInfo {
            version: env!("CARGO_PKG_VERSION").to_string(),
            det_model: config.det_model.display().to_string(),
            rec_model: config.rec_model.display().to_string(),
            cls_model: config
                .cls_model
                .as_ref()
                .map(|path| path.display().to_string()),
            dictionary_entries: recognizer.dictionary_size(),
            use_cls: classifier.is_some(),
            intra_threads: config.runtime.intra_threads,
            inter_threads: config.runtime.inter_threads,
            cpu_mem_arena: config.runtime.cpu_mem_arena,
        };
        Ok(Self {
            detector,
            classifier,
            recognizer,
            config,
            info,
        })
    }

    pub fn info(&self) -> &EngineInfo {
        &self.info
    }

    pub fn config(&self) -> &EngineConfig {
        &self.config
    }

    /// Decode image bytes and run OCR.
    pub fn recognize(
        &mut self,
        image_bytes: &[u8],
        options: &RecognizeOptions,
    ) -> Result<OcrResult> {
        let start = Instant::now();
        let resolved = self.resolve_options(options)?;
        let decode_start = Instant::now();
        let image = BgrImage::decode(image_bytes)?;
        let decode_ms = decode_start.elapsed().as_secs_f64() * 1000.0;
        self.run_owned(image, resolved, start, decode_ms, Instant::now())
    }

    /// Run OCR on an already decoded image. Takes a copy because the internal
    /// preprocessing step resizes in place.
    pub fn recognize_image(
        &mut self,
        image: &BgrImage,
        options: &RecognizeOptions,
    ) -> Result<OcrResult> {
        let start = Instant::now();
        let resolved = self.resolve_options(options)?;
        self.run_owned(image.clone(), resolved, start, 0.0, start)
    }

    fn resolve_options(&self, options: &RecognizeOptions) -> Result<ResolvedOptions> {
        let text_score = options.text_score.unwrap_or(self.config.global.text_score);
        let box_thresh = options.box_thresh.unwrap_or(self.config.det.box_thresh);
        let unclip_ratio = options.unclip_ratio.unwrap_or(self.config.det.unclip_ratio);
        let use_cls = options.use_cls.unwrap_or(self.classifier.is_some());
        if !(text_score.is_finite() && (0.0..=1.0).contains(&text_score)) {
            return Err(Error::Config(format!(
                "text_score must be in range [0, 1], got {text_score}"
            )));
        }
        if !(box_thresh.is_finite() && (0.0..=1.0).contains(&box_thresh)) {
            return Err(Error::Config(format!(
                "box_thresh must be in range [0, 1], got {box_thresh}"
            )));
        }
        if !(unclip_ratio.is_finite() && unclip_ratio > 0.0) {
            return Err(Error::Config(format!(
                "unclip_ratio must be > 0, got {unclip_ratio}"
            )));
        }
        if use_cls && self.classifier.is_none() {
            return Err(Error::Config(
                "orientation classification was requested but no classifier model is loaded; pass --cls-model or set use_cls=false"
                    .to_string(),
            ));
        }
        Ok(ResolvedOptions {
            text_score,
            box_thresh,
            unclip_ratio,
            use_cls,
        })
    }

    fn run_owned(
        &mut self,
        original: BgrImage,
        options: ResolvedOptions,
        start: Instant,
        decode_ms: f64,
        preprocess_start: Instant,
    ) -> Result<OcrResult> {
        let original_width = original.width();
        let original_height = original.height();

        let (preprocessed, ratio_w, ratio_h) = resize_within_bounds(
            original,
            self.config.global.min_side_len,
            self.config.global.max_side_len,
        )?;
        let (padded, pad_top) = if self.config.global.use_vertical_padding {
            apply_vertical_padding(&preprocessed, &self.config.global)?
        } else {
            (preprocessed, 0)
        };
        let preprocess_ms = preprocess_start.elapsed().as_secs_f64() * 1000.0;

        let det = self
            .detector
            .detect(&padded, options.box_thresh, options.unclip_ratio)?;
        if det.boxes.is_empty() {
            return Ok(OcrResult {
                width: original_width as u32,
                height: original_height as u32,
                lines: Vec::new(),
                timings_ms: Timings {
                    decode_ms,
                    preprocess_ms,
                    det_ms: det.elapsed_ms,
                    cls_ms: 0.0,
                    rec_ms: 0.0,
                    total_ms: start.elapsed().as_secs_f64() * 1000.0,
                },
            });
        }

        let mut crops = Vec::with_capacity(det.boxes.len());
        for quad in &det.boxes {
            crops.push(padded.crop_quad(quad)?);
        }

        let mut cls_results: Vec<Option<ClsResult>> = vec![None; crops.len()];
        let mut cls_ms = 0.0;
        if options.use_cls
            && let Some(classifier) = self.classifier.as_mut()
        {
            let cls = classifier.classify_and_rotate(&mut crops)?;
            cls_ms = cls.elapsed_ms;
            for (slot, result) in cls_results.iter_mut().zip(cls.results) {
                *slot = Some(result);
            }
        }

        let rec = self.recognizer.recognize(&crops)?;
        let mut lines = Vec::new();
        for (index, line) in rec.lines.into_iter().enumerate() {
            if line.text.trim().is_empty() || line.score < options.text_score {
                continue;
            }
            let bbox = map_box_to_original(
                &det.boxes[index],
                pad_top,
                ratio_w,
                ratio_h,
                original_width,
                original_height,
            );
            let orientation = cls_results[index].take().map(|cls| Orientation {
                label: cls.label,
                score: cls.score,
            });
            lines.push(OcrLine {
                text: line.text,
                score: line.score,
                bbox,
                orientation,
            });
        }

        Ok(OcrResult {
            width: original_width as u32,
            height: original_height as u32,
            lines,
            timings_ms: Timings {
                decode_ms,
                preprocess_ms,
                det_ms: det.elapsed_ms,
                cls_ms,
                rec_ms: rec.elapsed_ms,
                total_ms: start.elapsed().as_secs_f64() * 1000.0,
            },
        })
    }
}

struct ResolvedOptions {
    text_score: f32,
    box_thresh: f32,
    unclip_ratio: f32,
    use_cls: bool,
}

/// Resize so the maximum side is at most `max_side_len` and the minimum side is
/// at least `min_side_len`, rounding dimensions to multiples of 32. Returns
/// `(image, ratio_w, ratio_h)` where `original = resized * ratio`.
fn resize_within_bounds(
    image: BgrImage,
    min_side_len: usize,
    max_side_len: usize,
) -> Result<(BgrImage, f32, f32)> {
    let original_width = image.width();
    let original_height = image.height();
    let mut current = image;

    let max_side = current.width().max(current.height());
    if max_side_len != 0 && max_side > max_side_len {
        let ratio = max_side_len as f64 / max_side as f64;
        let (new_w, new_h) = rounded_resize_dims(current.width(), current.height(), ratio)?;
        current = current.resize(new_w, new_h)?;
    }

    let min_side = current.width().min(current.height());
    if min_side < min_side_len {
        let ratio = min_side_len as f64 / min_side as f64;
        let (new_w, new_h) = rounded_resize_dims(current.width(), current.height(), ratio)?;
        current = current.resize(new_w, new_h)?;
    }

    let ratio_w = original_width as f32 / current.width() as f32;
    let ratio_h = original_height as f32 / current.height() as f32;
    Ok((current, ratio_w, ratio_h))
}

fn rounded_resize_dims(width: usize, height: usize, ratio: f64) -> Result<(usize, usize)> {
    let mut new_w = (width as f64 * ratio).floor() as usize;
    let mut new_h = (height as f64 * ratio).floor() as usize;
    new_w = (((new_w as f64) / 32.0).round_ties_even() as usize * 32).max(32);
    new_h = (((new_h as f64) / 32.0).round_ties_even() as usize * 32).max(32);
    if new_w == 0 || new_h == 0 {
        return Err(Error::Image(
            "preprocessing resize produced a zero dimension".to_string(),
        ));
    }
    Ok((new_w, new_h))
}

fn apply_vertical_padding(image: &BgrImage, config: &GlobalConfig) -> Result<(BgrImage, usize)> {
    let width = image.width();
    let height = image.height();
    let use_ratio_limit = config.width_height_ratio != -1.0
        && width as f64 / height as f64 > f64::from(config.width_height_ratio);
    if height > config.min_height && !use_ratio_limit {
        return Ok((image.clone(), 0));
    }
    let new_height = if config.width_height_ratio == -1.0 {
        config.min_height * 2
    } else {
        ((width as f64 / f64::from(config.width_height_ratio)) as usize).max(config.min_height) * 2
    };
    let padding = new_height.abs_diff(height) / 2;
    Ok((image.pad_vertical(padding, padding)?, padding))
}

fn map_box_to_original(
    quad: &Quad,
    pad_top: usize,
    ratio_w: f32,
    ratio_h: f32,
    width: usize,
    height: usize,
) -> Quad {
    let max_x = width as f32;
    let max_y = height as f32;
    let mut out = *quad;
    for point in &mut out {
        point[0] = (point[0] * ratio_w).clamp(0.0, max_x);
        point[1] = ((point[1] - pad_top as f32) * ratio_h).clamp(0.0, max_y);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{apply_vertical_padding, map_box_to_original, rounded_resize_dims};
    use crate::{config::GlobalConfig, image::BgrImage};

    #[test]
    fn rounded_dims_are_multiples_of_32() {
        assert_eq!(rounded_resize_dims(1007, 503, 0.5).unwrap(), (512, 256));
    }

    #[test]
    fn short_wide_image_gets_vertical_padding() {
        let image = BgrImage::new(1000, 10, vec![0; 1000 * 10 * 3]).unwrap();
        let (padded, top) = apply_vertical_padding(&image, &GlobalConfig::default()).unwrap();
        assert_eq!(padded.width(), 1000);
        // new height = max(1000/8, 30) * 2 = 250; padding = (250 - 10) / 2 = 120.
        assert_eq!(padded.height(), 250);
        assert_eq!(top, 120);
    }

    #[test]
    fn padding_is_skipped_for_normal_lines() {
        let image = BgrImage::new(800, 200, vec![0; 800 * 200 * 3]).unwrap();
        let (padded, top) = apply_vertical_padding(&image, &GlobalConfig::default()).unwrap();
        assert_eq!(padded.height(), 200);
        assert_eq!(top, 0);
    }

    #[test]
    fn boxes_are_mapped_back_to_original_space() {
        let quad = [[10.0, 120.0], [110.0, 120.0], [110.0, 140.0], [10.0, 140.0]];
        let mapped = map_box_to_original(&quad, 120, 1.0, 1.0, 1000, 10);
        assert_eq!(mapped[0], [10.0, 0.0]);
        assert_eq!(mapped[2], [110.0, 10.0]);
    }
}
