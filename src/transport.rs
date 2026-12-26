//! Local transport for the OCR sidecar.
//!
//! Unix targets use Unix domain sockets. Windows targets use local named pipes
//! with an owner-only DACL, remote clients rejected, and a message-free byte
//! stream that carries the same newline-delimited JSON protocol.

/// A connected local sidecar stream.
#[cfg(unix)]
pub type LocalStream = std::os::unix::net::UnixStream;

/// Connect to a sidecar endpoint.
///
/// On Unix the endpoint is a socket path. On Windows it is a named pipe name
/// without the `\\.\pipe\` prefix.
#[cfg(unix)]
pub fn connect(path: impl AsRef<std::path::Path>) -> std::io::Result<LocalStream> {
    LocalStream::connect(path)
}

#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub use windows::{LocalStream, default_pipe_name, pipe_display_name};

#[cfg(windows)]
pub(crate) use windows::PipeListener;

/// Connect to a Windows sidecar named pipe by its logical name.
#[cfg(windows)]
pub fn connect(pipe_name: &str) -> std::io::Result<LocalStream> {
    LocalStream::connect(pipe_name)
}
