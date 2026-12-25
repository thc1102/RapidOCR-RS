use std::path::PathBuf;

use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

/// All errors surfaced by the library, CLI, and sidecar.
#[derive(Debug, Error)]
pub enum Error {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("invalid configuration: {0}")]
    Config(String),

    #[error("model file not found: {0}")]
    ModelNotFound(PathBuf),

    #[error("model I/O contract mismatch: {0}")]
    ModelContract(String),

    #[error("invalid image: {0}")]
    Image(String),

    #[error("image is too large: {0}")]
    ImageTooLarge(String),

    #[error("ONNX Runtime error: {0}")]
    Ort(String),

    #[error("recognition decode error: {0}")]
    Decode(String),

    #[error("protocol error: {0}")]
    Protocol(String),

    #[error("request is too large: {0}")]
    RequestTooLarge(String),

    #[error("server is busy: {0}")]
    Busy(String),
}

impl Error {
    /// Stable, machine-readable error code for the sidecar protocol.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Io(_) => "io_error",
            Self::Config(_) => "config_error",
            Self::ModelNotFound(_) => "model_not_found",
            Self::ModelContract(_) => "model_contract_error",
            Self::Image(_) => "invalid_image",
            Self::ImageTooLarge(_) => "image_too_large",
            Self::Ort(_) => "inference_error",
            Self::Decode(_) => "decode_error",
            Self::Protocol(_) => "bad_request",
            Self::RequestTooLarge(_) => "request_too_large",
            Self::Busy(_) => "server_busy",
        }
    }

    /// Whether retrying the identical request could plausibly succeed.
    pub fn retryable(&self) -> bool {
        matches!(self, Self::Io(_) | Self::Ort(_) | Self::Busy(_))
    }
}

impl From<ort::Error> for Error {
    fn from(value: ort::Error) -> Self {
        Self::Ort(value.to_string())
    }
}

impl From<image::ImageError> for Error {
    fn from(value: image::ImageError) -> Self {
        Self::Image(value.to_string())
    }
}
