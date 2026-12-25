use std::{path::Path, time::Instant};

use ort::{
    inputs,
    session::Session,
    value::{Tensor, ValueType},
};

use crate::{
    config::{ClsConfig, RuntimeConfig},
    error::{Error, Result},
    image::BgrImage,
    model::{ModelKind, open_session},
    resize::normalize_bgr_into,
};

const CLS_MEAN: [f32; 3] = [0.5; 3];
const CLS_STD: [f32; 3] = [0.5; 3];

#[derive(Debug, Clone, PartialEq)]
pub struct ClsResult {
    pub label: String,
    pub score: f32,
}

#[derive(Debug)]
pub struct ClsOutput {
    pub results: Vec<ClsResult>,
    pub elapsed_ms: f64,
}

pub struct Classifier {
    session: Session,
    input_name: String,
    config: ClsConfig,
}

impl Classifier {
    pub fn new(model: &Path, config: ClsConfig, runtime: &RuntimeConfig) -> Result<Self> {
        let session = open_session(model, runtime, ModelKind::Cls)?;
        if let ValueType::Tensor { shape, .. } = session.outputs()[0].dtype()
            && let Some(classes) = shape.get(1).copied()
            && classes >= 0
            && classes as usize != config.labels.len()
        {
            return Err(Error::ModelContract(format!(
                "classifier model {} outputs {classes} classes but {} labels were configured",
                model.display(),
                config.labels.len()
            )));
        }
        let input_name = session.inputs()[0].name().to_string();
        Ok(Self {
            session,
            input_name,
            config,
        })
    }

    /// Classify every crop, rotating 180°-oriented crops in place.
    pub fn classify_and_rotate(&mut self, images: &mut [BgrImage]) -> Result<ClsOutput> {
        let start = Instant::now();
        if images.is_empty() {
            return Ok(ClsOutput {
                results: Vec::new(),
                elapsed_ms: 0.0,
            });
        }

        let [channels, image_h, image_w] = self.config.image_shape;
        let sample_len = channels
            .checked_mul(image_h)
            .and_then(|v| v.checked_mul(image_w))
            .ok_or_else(|| Error::Config("cls image shape overflow".to_string()))?;

        let mut order: Vec<usize> = (0..images.len()).collect();
        order.sort_by(|&a, &b| {
            let ar = images[a].width() as f64 / images[a].height() as f64;
            let br = images[b].width() as f64 / images[b].height() as f64;
            ar.total_cmp(&br)
        });

        let mut results = vec![
            ClsResult {
                label: String::new(),
                score: 0.0,
            };
            images.len()
        ];

        for batch_start in (0..order.len()).step_by(self.config.batch_num) {
            let batch_end = (batch_start + self.config.batch_num).min(order.len());
            let batch_size = batch_end - batch_start;
            let mut batch = vec![0.0_f32; sample_len * batch_size];

            for (slot, &image_index) in order[batch_start..batch_end].iter().enumerate() {
                let image = &images[image_index];
                let (x, cropped_w) = cls_crop_region(image, &self.config);
                let crop = image.crop_rect(x, 0, cropped_w, image.height())?;
                let resized_w = cls_resized_width(&crop, image_h, image_w);
                let resized = crop.resize(resized_w, image_h)?;
                let base = slot * sample_len;
                normalize_bgr_into(
                    resized.data(),
                    resized.width(),
                    resized.height(),
                    CLS_MEAN,
                    CLS_STD,
                    &mut batch[base..base + sample_len],
                    0,
                    image_h * image_w,
                    image_w,
                )?;
            }

            let tensor =
                Tensor::<f32>::from_array(([batch_size, channels, image_h, image_w], batch))?;
            let outputs = self
                .session
                .run(inputs![self.input_name.as_str() => tensor])?;
            let (shape, probabilities) = outputs[0].try_extract_tensor::<f32>()?;
            if shape.len() != 2 || shape[0] as usize != batch_size {
                return Err(Error::Decode(format!(
                    "unexpected classifier output shape {shape:?}; expected [{batch_size}, {}]",
                    self.config.labels.len()
                )));
            }
            let classes = usize::try_from(shape[1])
                .map_err(|_| Error::Decode("negative classifier class count".to_string()))?;
            if classes == 0 || probabilities.len() < batch_size * classes {
                return Err(Error::Decode(
                    "classifier output is empty or truncated".to_string(),
                ));
            }

            for row in 0..batch_size {
                let offset = row * classes;
                let mut best_index = 0_usize;
                let mut best_score = f32::NEG_INFINITY;
                for (index, score) in probabilities[offset..offset + classes].iter().enumerate() {
                    if *score > best_score {
                        best_score = *score;
                        best_index = index;
                    }
                }
                let label = self
                    .config
                    .labels
                    .get(best_index)
                    .cloned()
                    .unwrap_or_else(|| best_index.to_string());
                let image_index = order[batch_start + row];
                results[image_index] = ClsResult {
                    label: label.clone(),
                    score: best_score,
                };
                if label.contains("180") && best_score > self.config.cls_thresh {
                    images[image_index] = images[image_index].rotate_180();
                }
            }
        }

        Ok(ClsOutput {
            results,
            elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
        })
    }
}

fn cls_crop_region(image: &BgrImage, config: &ClsConfig) -> (usize, usize) {
    let [_, image_h, image_w] = config.image_shape;
    let width = image.width();
    if !config.crop_long_lines {
        return (0, width);
    }
    let keep_w = ((image.height() as f64 * image_w as f64 / image_h as f64).ceil() as usize).max(1);
    if width > keep_w {
        let left = (width - keep_w) / 2;
        (left, keep_w.min(width - left))
    } else {
        (0, width)
    }
}

fn cls_resized_width(image: &BgrImage, image_h: usize, image_w: usize) -> usize {
    let ratio = image.width() as f64 / image.height() as f64;
    let target = (image_h as f64 * ratio).ceil() as usize;
    if target > image_w {
        image_w
    } else {
        target.max(1)
    }
}

#[cfg(test)]
mod tests {
    use super::cls_crop_region;
    use crate::{config::ClsConfig, image::BgrImage};

    #[test]
    fn long_lines_are_center_cropped() {
        let image = BgrImage::new(1000, 10, vec![0; 1000 * 10 * 3]).unwrap();
        let config = ClsConfig::default();
        let (left, width) = cls_crop_region(&image, &config);
        assert_eq!(width, 40);
        assert_eq!(left, 480);
    }

    #[test]
    fn short_lines_are_not_cropped() {
        let image = BgrImage::new(120, 30, vec![0; 120 * 30 * 3]).unwrap();
        let config = ClsConfig::default();
        assert_eq!(cls_crop_region(&image, &config), (0, 120));
    }
}
