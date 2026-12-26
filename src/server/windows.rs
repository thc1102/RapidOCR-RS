use std::{io, sync::Arc};

use crate::{
    error::{Error, Result},
    transport::{PipeListener, pipe_display_name},
};

use super::{ConnectionLimits, State, incoming};

pub(super) fn listen(pipe_name: String, state: Arc<State>, limits: ConnectionLimits) -> Result<()> {
    let display = pipe_display_name(&pipe_name);
    let mut listener = PipeListener::bind(&pipe_name).map_err(|error| {
        if error.kind() == io::ErrorKind::PermissionDenied {
            Error::Config(format!(
                "{display} is already being served by another process or access was denied: {error}"
            ))
        } else {
            Error::Config(format!("cannot create named pipe {display}: {error}"))
        }
    })?;

    eprintln!(
        "rapidocr-rs: listening on {} (det={}, rec={}, cls={}, dictionary={} entries, threads={}/{})",
        display,
        state.info.det_model,
        state.info.rec_model,
        state.info.cls_model.as_deref().unwrap_or("disabled"),
        state.info.dictionary_entries,
        state.info.intra_threads,
        state.info.inter_threads,
    );

    loop {
        let stream = listener.accept().map_err(Error::Io)?;
        incoming(stream, &state, limits);
    }
}
