use std::{path::Path, sync::OnceLock};

use ort::{
    ep::CPU,
    session::{Session, builder::GraphOptimizationLevel},
    value::{TensorElementType, ValueType},
};

use crate::{
    config::RuntimeConfig,
    error::{Error, Result},
};

static ENVIRONMENT: OnceLock<std::result::Result<ort::environment::Environment, String>> =
    OnceLock::new();

/// Return the process-wide ONNX Runtime environment, creating it once.
pub(crate) fn environment() -> Result<ort::environment::Environment> {
    let value = ENVIRONMENT.get_or_init(|| {
        ort::init()
            .with_name("rapidocr-rs")
            .with_telemetry(false)
            .build()
            .map_err(|error| error.to_string())
    });
    value.clone().map_err(Error::Ort)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModelKind {
    Det,
    Cls,
    Rec,
}

impl ModelKind {
    fn label(self) -> &'static str {
        match self {
            Self::Det => "detection",
            Self::Cls => "orientation classification",
            Self::Rec => "recognition",
        }
    }

    fn output_rank(self) -> usize {
        match self {
            Self::Det => 4,
            Self::Cls => 2,
            Self::Rec => 3,
        }
    }
}

/// Open one PP-OCR-family ONNX model and validate the tensor contract we rely on.
pub(crate) fn open_session(
    path: &Path,
    runtime: &RuntimeConfig,
    kind: ModelKind,
) -> Result<Session> {
    if !path.is_file() {
        return Err(Error::ModelNotFound(path.to_path_buf()));
    }
    let env = environment()?;
    let mut builder = Session::builder(&env)?;
    builder = builder
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(ort::Error::from)?;
    builder = builder
        .with_intra_threads(runtime.intra_threads)
        .map_err(ort::Error::from)?;
    builder = builder
        .with_inter_threads(runtime.inter_threads)
        .map_err(ort::Error::from)?;
    builder = builder
        .with_execution_providers([CPU::default()
            .with_arena_allocator(runtime.cpu_mem_arena)
            .build()])
        .map_err(ort::Error::from)?;
    let session = builder.commit_from_file(path)?;
    validate_session(path, &session, kind)?;
    Ok(session)
}

fn validate_session(path: &Path, session: &Session, kind: ModelKind) -> Result<()> {
    if session.inputs().len() != 1 {
        return Err(Error::ModelContract(format!(
            "{} model {} must expose exactly one input, found {}",
            kind.label(),
            path.display(),
            session.inputs().len()
        )));
    }
    if session.outputs().is_empty() {
        return Err(Error::ModelContract(format!(
            "{} model {} must expose at least one output",
            kind.label(),
            path.display()
        )));
    }

    let input = &session.inputs()[0];
    let (input_rank, input_channels) =
        tensor_rank_and_second_dim(input.dtype()).ok_or_else(|| {
            Error::ModelContract(format!(
                "{} model {} input `{}` is not a tensor",
                kind.label(),
                path.display(),
                input.name()
            ))
        })?;
    if !matches!(
        input.dtype(),
        ValueType::Tensor {
            ty: TensorElementType::Float32,
            ..
        }
    ) {
        return Err(Error::ModelContract(format!(
            "{} model {} input `{}` must be float32",
            kind.label(),
            path.display(),
            input.name()
        )));
    }
    if input_rank != 4 {
        return Err(Error::ModelContract(format!(
            "{} model {} input `{}` must have rank 4, found {input_rank}",
            kind.label(),
            path.display(),
            input.name()
        )));
    }
    if let Some(channels) = input_channels
        && channels != 3
    {
        return Err(Error::ModelContract(format!(
            "{} model {} input `{}` must have 3 channels, found {channels}",
            kind.label(),
            path.display(),
            input.name()
        )));
    }

    let output = &session.outputs()[0];
    let (output_rank, output_second_dim) =
        tensor_rank_and_second_dim(output.dtype()).ok_or_else(|| {
            Error::ModelContract(format!(
                "{} model {} output `{}` is not a tensor",
                kind.label(),
                path.display(),
                output.name()
            ))
        })?;
    if output_rank != kind.output_rank() {
        return Err(Error::ModelContract(format!(
            "{} model {} output `{}` must have rank {}, found {output_rank}",
            kind.label(),
            path.display(),
            output.name(),
            kind.output_rank()
        )));
    }
    if !matches!(
        output.dtype(),
        ValueType::Tensor {
            ty: TensorElementType::Float32,
            ..
        }
    ) {
        return Err(Error::ModelContract(format!(
            "{} model {} output `{}` must be float32",
            kind.label(),
            path.display(),
            output.name()
        )));
    }
    if kind == ModelKind::Det
        && let Some(channels) = output_second_dim
        && channels != 1
    {
        return Err(Error::ModelContract(format!(
            "detection model {} output `{}` must have 1 channel, found {channels}",
            path.display(),
            output.name()
        )));
    }

    Ok(())
}

fn tensor_rank_and_second_dim(dtype: &ValueType) -> Option<(usize, Option<usize>)> {
    let ValueType::Tensor { shape, .. } = dtype else {
        return None;
    };
    let second = shape
        .get(1)
        .copied()
        .and_then(|v| (v >= 0).then_some(v as usize));
    Some((shape.len(), second))
}

/// Check the static class dimension of a recognition output when available.
pub(crate) fn validate_rec_class_dim(
    path: &Path,
    session: &Session,
    class_count: usize,
) -> Result<()> {
    let output = &session.outputs()[0];
    let ValueType::Tensor { shape, .. } = output.dtype() else {
        return Ok(());
    };
    if let Some(classes) = shape.get(2).copied()
        && classes >= 0
        && classes as usize != class_count
    {
        return Err(Error::ModelContract(format!(
            "recognition model {} outputs {classes} classes but the dictionary has {class_count} entries",
            path.display()
        )));
    }
    Ok(())
}
