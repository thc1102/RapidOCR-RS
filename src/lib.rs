//! A self-contained PP-OCRv6 OCR pipeline built on ONNX Runtime and a local
//! sidecar protocol.

mod cls;
pub mod config;
mod det;
mod engine;
pub mod error;
mod image;
mod model;
pub mod protocol;
mod rec;
mod resize;
#[cfg(any(unix, windows))]
pub mod server;
pub mod transport;
pub mod types;

pub use config::{
    ClsConfig, DetConfig, EngineConfig, GlobalConfig, LimitType, ModelTier, RecConfig,
    RuntimeConfig,
};
pub use engine::{EngineInfo, OcrEngine};
pub use error::{Error, Result};
pub use image::BgrImage;
pub use types::{OcrLine, OcrResult, Orientation, Quad, RecognizeOptions, Timings};
