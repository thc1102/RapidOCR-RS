use std::{fs, path::Path, time::Instant};

use ort::{inputs, session::Session, value::Tensor};

use crate::{
    config::{RecConfig, RuntimeConfig},
    error::{Error, Result},
    image::BgrImage,
    model::{ModelKind, open_session, validate_rec_class_dim},
    resize::normalize_bgr_into,
};

const REC_MEAN: [f32; 3] = [0.5; 3];
const REC_STD: [f32; 3] = [0.5; 3];
const MAX_REC_BATCH_FLOATS: usize = 64_000_000;

#[derive(Debug, Clone, PartialEq)]
pub struct RecLine {
    pub text: String,
    pub score: f32,
}

#[derive(Debug)]
pub struct RecOutput {
    pub lines: Vec<RecLine>,
    pub elapsed_ms: f64,
}

/// Dictionary and CTC greedy decoder for PP-OCR recognition outputs.
#[derive(Debug, Clone)]
pub struct CtcDecoder {
    characters: Vec<String>,
}

impl CtcDecoder {
    pub fn from_metadata(raw: &str) -> Result<Self> {
        let lines = raw.lines().map(ToOwned::to_owned).collect();
        Self::new(lines)
    }

    pub fn from_file(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path).map_err(|error| {
            Error::Config(format!(
                "failed to read recognition dictionary {}: {error}",
                path.display()
            ))
        })?;
        let lines = raw
            .lines()
            .map(|line| line.trim_end_matches('\r').to_string())
            .collect();
        Self::new(lines)
    }

    fn new(mut characters: Vec<String>) -> Result<Self> {
        if characters.is_empty() {
            return Err(Error::Config("recognition dictionary is empty".to_string()));
        }
        // PP-OCR CTC output inserts the space class last and uses index 0 as blank.
        characters.push(" ".to_string());
        characters.insert(0, "blank".to_string());
        Ok(Self { characters })
    }

    pub fn len(&self) -> usize {
        self.characters.len()
    }

    fn decode_row(&self, logits: &[f32], timesteps: usize, classes: usize) -> Result<RecLine> {
        if classes != self.characters.len() {
            return Err(Error::Decode(format!(
                "recognition output has {classes} classes but dictionary has {}",
                self.characters.len()
            )));
        }
        if logits.len() < timesteps * classes {
            return Err(Error::Decode(
                "recognition output tensor is truncated".to_string(),
            ));
        }
        let mut text = String::new();
        let mut confidences = Vec::new();
        let mut previous = usize::MAX;

        for timestep in 0..timesteps {
            let row = &logits[timestep * classes..(timestep + 1) * classes];
            let mut token = 0_usize;
            let mut best = f32::NEG_INFINITY;
            for (index, value) in row.iter().enumerate() {
                if *value > best {
                    best = *value;
                    token = index;
                }
            }
            let keep = token != 0 && token != previous;
            previous = token;
            if !keep {
                continue;
            }
            let character = self.characters.get(token).ok_or_else(|| {
                Error::Decode(format!(
                    "recognition token {token} is outside dictionary of size {}",
                    self.characters.len()
                ))
            })?;
            text.push_str(character);
            confidences.push(round5(f64::from(best)));
        }

        let score = if confidences.is_empty() {
            0.0
        } else {
            round5(confidences.iter().sum::<f64>() / confidences.len() as f64) as f32
        };
        Ok(RecLine { text, score })
    }
}

pub struct Recognizer {
    session: Session,
    input_name: String,
    config: RecConfig,
    decoder: CtcDecoder,
}

impl Recognizer {
    pub fn new(
        model_path: &Path,
        dict_path: Option<&Path>,
        config: RecConfig,
        runtime: &RuntimeConfig,
    ) -> Result<Self> {
        let session = open_session(model_path, runtime, ModelKind::Rec)?;
        let decoder = match session
            .metadata()
            .ok()
            .and_then(|metadata| metadata.custom("character"))
            .filter(|raw| !raw.trim().is_empty())
        {
            Some(raw) => CtcDecoder::from_metadata(&raw)?,
            None => {
                let path = dict_path.ok_or_else(|| {
                    Error::Config(format!(
                        "recognition model {} has no embedded character metadata; pass --dict <path>",
                        model_path.display()
                    ))
                })?;
                CtcDecoder::from_file(path)?
            }
        };
        validate_rec_class_dim(model_path, &session, decoder.len())?;
        let input_name = session.inputs()[0].name().to_string();
        Ok(Self {
            session,
            input_name,
            config,
            decoder,
        })
    }

    pub fn dictionary_size(&self) -> usize {
        self.decoder.len()
    }

    pub fn recognize(&mut self, images: &[BgrImage]) -> Result<RecOutput> {
        let start = Instant::now();
        if images.is_empty() {
            return Ok(RecOutput {
                lines: Vec::new(),
                elapsed_ms: 0.0,
            });
        }

        let [channels, image_h, image_w] = self.config.image_shape;
        let mut order: Vec<usize> = (0..images.len()).collect();
        order.sort_by(|&a, &b| {
            let ar = images[a].width() as f64 / images[a].height() as f64;
            let br = images[b].width() as f64 / images[b].height() as f64;
            ar.total_cmp(&br)
        });

        let mut lines: Vec<Option<RecLine>> = vec![None; images.len()];
        for batch_start in (0..order.len()).step_by(self.config.batch_num) {
            let batch_end = (batch_start + self.config.batch_num).min(order.len());
            let batch_indices = &order[batch_start..batch_end];
            let batch_size = batch_indices.len();

            let mut max_wh_ratio = image_w as f64 / image_h as f64;
            for &index in batch_indices {
                let image = &images[index];
                max_wh_ratio = max_wh_ratio.max(image.width() as f64 / image.height() as f64);
            }
            let max_ratio_by_width = self.config.max_image_width as f64 / image_h as f64;
            max_wh_ratio = max_wh_ratio.min(max_ratio_by_width);
            let batch_width = ((image_h as f64 * max_wh_ratio) as usize).max(image_w);
            let sample_len = channels
                .checked_mul(image_h)
                .and_then(|v| v.checked_mul(batch_width))
                .ok_or_else(|| Error::Config("recognition batch shape overflow".to_string()))?;
            let total_len = sample_len
                .checked_mul(batch_size)
                .ok_or_else(|| Error::Config("recognition batch size overflow".to_string()))?;
            if total_len > MAX_REC_BATCH_FLOATS {
                return Err(Error::ImageTooLarge(format!(
                    "recognition batch would allocate {total_len} floats, above the {MAX_REC_BATCH_FLOATS}-float safety limit"
                )));
            }
            let mut batch = vec![0.0_f32; total_len];

            for (slot, &image_index) in batch_indices.iter().enumerate() {
                let image = &images[image_index];
                let ratio = image.width() as f64 / image.height() as f64;
                let resized_w = ((image_h as f64 * ratio).ceil() as usize)
                    .min(batch_width)
                    .max(1);
                let resized = image.resize(resized_w, image_h)?;
                let base = slot * sample_len;
                normalize_bgr_into(
                    resized.data(),
                    resized.width(),
                    resized.height(),
                    REC_MEAN,
                    REC_STD,
                    &mut batch[base..base + sample_len],
                    0,
                    image_h * batch_width,
                    batch_width,
                )?;
            }

            let tensor =
                Tensor::<f32>::from_array(([batch_size, channels, image_h, batch_width], batch))?;
            let outputs = self
                .session
                .run(inputs![self.input_name.as_str() => tensor])?;
            let (shape, logits) = outputs[0].try_extract_tensor::<f32>()?;
            if shape.len() != 3 || shape[0] as usize != batch_size {
                return Err(Error::Decode(format!(
                    "unexpected recognition output shape {shape:?}; expected [{batch_size}, T, C]"
                )));
            }
            let timesteps = usize::try_from(shape[1])
                .map_err(|_| Error::Decode("negative recognition timestep count".to_string()))?;
            let classes = usize::try_from(shape[2])
                .map_err(|_| Error::Decode("negative recognition class count".to_string()))?;
            let per_sample = timesteps
                .checked_mul(classes)
                .ok_or_else(|| Error::Decode("recognition tensor size overflow".to_string()))?;
            if logits.len() < per_sample * batch_size {
                return Err(Error::Decode(
                    "recognition output tensor is truncated".to_string(),
                ));
            }

            for (slot, &image_index) in batch_indices.iter().enumerate() {
                let offset = slot * per_sample;
                let line = self.decoder.decode_row(
                    &logits[offset..offset + per_sample],
                    timesteps,
                    classes,
                )?;
                lines[image_index] = Some(line);
            }
        }

        let lines = lines
            .into_iter()
            .map(|line| {
                line.ok_or_else(|| Error::Decode("recognition result is missing".to_string()))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(RecOutput {
            lines,
            elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
        })
    }
}

fn round5(value: f64) -> f64 {
    (value * 100_000.0).round_ties_even() / 100_000.0
}

#[cfg(test)]
mod tests {
    use super::CtcDecoder;

    #[test]
    fn ctc_removes_blanks_and_adjacent_duplicates() {
        let decoder = CtcDecoder::new(vec!["a".into(), "b".into()]).unwrap();
        // classes: blank, a, b, space
        let timesteps = 5;
        let classes = 4;
        let mut logits = vec![0.0_f32; timesteps * classes];
        logits[1] = 0.9; // a
        logits[classes + 1] = 0.8; // a (duplicate, dropped)
        logits[2 * classes] = 0.99; // blank (dropped)
        logits[3 * classes + 2] = 0.7; // b
        logits[4 * classes + 3] = 0.6; // space
        let line = decoder.decode_row(&logits, timesteps, classes).unwrap();
        assert_eq!(line.text, "ab ");
        let expected = ((0.9_f64 + 0.7 + 0.6) / 3.0 * 100_000.0).round_ties_even() / 100_000.0;
        assert!((f64::from(line.score) - expected).abs() < 1e-6);
    }

    #[test]
    fn ctc_empty_output_is_empty_text_with_zero_score() {
        let decoder = CtcDecoder::new(vec!["a".into()]).unwrap();
        let logits = vec![0.0_f32; 3];
        let line = decoder.decode_row(&logits, 1, 3).unwrap();
        assert_eq!(line.text, "");
        assert_eq!(line.score, 0.0);
    }
}
