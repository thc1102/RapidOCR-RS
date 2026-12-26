use std::{
    fs, io,
    os::unix::{
        fs::{FileTypeExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::error::{Error, Result};

use super::{ConnectionLimits, State, incoming};

struct SocketGuard(PathBuf);

impl Drop for SocketGuard {
    fn drop(&mut self) {
        if let Ok(metadata) = fs::symlink_metadata(&self.0)
            && metadata.file_type().is_socket()
        {
            let _ = fs::remove_file(&self.0);
        }
    }
}

struct UmaskGuard(libc::mode_t);

impl Drop for UmaskGuard {
    fn drop(&mut self) {
        unsafe {
            libc::umask(self.0);
        }
    }
}

pub(super) fn listen(
    socket_path: PathBuf,
    state: Arc<State>,
    limits: ConnectionLimits,
) -> Result<()> {
    prepare_socket_path(&socket_path)?;
    let listener = {
        // Ensure the socket is created with 0600 even before we chmod it.
        let _umask = UmaskGuard(unsafe { libc::umask(0o177) });
        UnixListener::bind(&socket_path)?
    };
    fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600))?;
    let _socket_guard = SocketGuard(socket_path.clone());

    eprintln!(
        "rapidocr-rs: listening on {} (det={}, rec={}, cls={}, dictionary={} entries, threads={}/{})",
        socket_path.display(),
        state.info.det_model,
        state.info.rec_model,
        state.info.cls_model.as_deref().unwrap_or("disabled"),
        state.info.dictionary_entries,
        state.info.intra_threads,
        state.info.inter_threads,
    );

    for accepted in listener.incoming() {
        let stream = match accepted {
            Ok(stream) => stream,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(Error::Io(error)),
        };
        incoming(stream, &state, limits);
    }
    Ok(())
}

fn prepare_socket_path(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if !metadata.file_type().is_socket() {
                return Err(Error::Config(format!(
                    "{} already exists and is not a Unix socket",
                    path.display()
                )));
            }
            match UnixStream::connect(path) {
                Ok(_) => {
                    return Err(Error::Config(format!(
                        "{} is already being served by another process",
                        path.display()
                    )));
                }
                Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
                    fs::remove_file(path)?;
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(Error::Config(format!(
                        "cannot probe existing socket {}: {error}",
                        path.display()
                    )));
                }
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(Error::Io(error)),
    }
    Ok(())
}
