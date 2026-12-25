//! Unix-domain-socket sidecar server.

use std::{
    fs,
    io::{self, BufRead, BufReader, BufWriter, Write},
    os::unix::{
        fs::{FileTypeExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::Serialize;
use serde_json::Value;

use crate::{
    engine::{EngineInfo, OcrEngine},
    error::{Error, Result},
    protocol::{PROTOCOL_VERSION, Request, Response},
    types::RecognizeOptions,
};

/// Configuration for the sidecar listener.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub socket_path: PathBuf,
    pub max_request_bytes: usize,
    pub max_image_bytes: usize,
    pub idle_timeout: Duration,
    pub max_connections: usize,
}

impl ServerConfig {
    pub fn new(socket_path: impl Into<PathBuf>) -> Self {
        Self {
            socket_path: socket_path.into(),
            max_request_bytes: 64 * 1024 * 1024,
            max_image_bytes: 32 * 1024 * 1024,
            idle_timeout: Duration::from_secs(300),
            max_connections: 32,
        }
    }
}

struct State {
    engine: Mutex<OcrEngine>,
    info: EngineInfo,
    started: Instant,
    active_connections: Arc<AtomicUsize>,
    max_connections: usize,
}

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

struct ConnectionGuard {
    active: Arc<AtomicUsize>,
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.active.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Clone, Copy)]
struct ConnectionLimits {
    max_request_bytes: usize,
    max_image_bytes: usize,
    idle_timeout: Duration,
}

/// Bind the socket and serve until the listener fails or the process exits.
pub fn run(config: ServerConfig, engine: OcrEngine) -> Result<()> {
    if config.socket_path.as_os_str().is_empty() {
        return Err(Error::Config("socket path must not be empty".to_string()));
    }
    if config.max_request_bytes == 0 || config.max_image_bytes == 0 {
        return Err(Error::Config(
            "request and image limits must be greater than zero".to_string(),
        ));
    }
    if config.max_connections == 0 {
        return Err(Error::Config(
            "max_connections must be greater than zero".to_string(),
        ));
    }

    prepare_socket_path(&config.socket_path)?;
    let listener = {
        // Ensure the socket is created with 0600 even before we chmod it.
        let _umask = UmaskGuard(unsafe { libc::umask(0o177) });
        UnixListener::bind(&config.socket_path)?
    };
    fs::set_permissions(&config.socket_path, fs::Permissions::from_mode(0o600))?;
    let _socket_guard = SocketGuard(config.socket_path.clone());

    let state = Arc::new(State {
        info: engine.info().clone(),
        engine: Mutex::new(engine),
        started: Instant::now(),
        active_connections: Arc::new(AtomicUsize::new(0)),
        max_connections: config.max_connections,
    });
    let limits = ConnectionLimits {
        max_request_bytes: config.max_request_bytes,
        max_image_bytes: config.max_image_bytes,
        idle_timeout: config.idle_timeout,
    };

    eprintln!(
        "rapidocr-rs: listening on {} (det={}, rec={}, cls={}, dictionary={} entries, threads={}/{})",
        config.socket_path.display(),
        state.info.det_model,
        state.info.rec_model,
        state.info.cls_model.as_deref().unwrap_or("disabled"),
        state.info.dictionary_entries,
        state.info.intra_threads,
        state.info.inter_threads,
    );

    for incoming in listener.incoming() {
        let stream = match incoming {
            Ok(stream) => stream,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(Error::Io(error)),
        };

        let active = state.active_connections.fetch_add(1, Ordering::SeqCst) + 1;
        if active > state.max_connections {
            state.active_connections.fetch_sub(1, Ordering::SeqCst);
            let mut writer = BufWriter::new(stream);
            let error = Error::Busy(format!(
                "{} concurrent connections are already active",
                state.max_connections
            ));
            let _ = write_response(&mut writer, &Response::from_error(None, &error));
            continue;
        }
        let guard = ConnectionGuard {
            active: Arc::clone(&state.active_connections),
        };
        let state = Arc::clone(&state);
        let spawn = thread::Builder::new()
            .name("rapidocr-conn".to_string())
            .spawn(move || {
                let _guard = guard;
                handle_connection(stream, state, limits);
            });
        if let Err(error) = spawn {
            eprintln!("rapidocr-rs: failed to spawn connection thread: {error}");
        }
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

fn handle_connection(stream: UnixStream, state: Arc<State>, limits: ConnectionLimits) {
    if let Err(error) = stream.set_read_timeout(Some(limits.idle_timeout)) {
        eprintln!("rapidocr-rs: failed to set socket read timeout: {error}");
    }
    if let Err(error) = stream.set_write_timeout(Some(Duration::from_secs(60))) {
        eprintln!("rapidocr-rs: failed to set socket write timeout: {error}");
    }
    let reader_stream = match stream.try_clone() {
        Ok(stream) => stream,
        Err(error) => {
            eprintln!("rapidocr-rs: failed to clone client socket: {error}");
            return;
        }
    };
    let mut reader = BufReader::new(reader_stream);
    let mut writer = BufWriter::new(stream);

    loop {
        match read_limited_line(&mut reader, limits.max_request_bytes) {
            Ok(None) => break,
            Ok(Some(line)) => {
                if line.iter().all(u8::is_ascii_whitespace) {
                    continue;
                }
                let response = handle_line(&line, &state, limits.max_image_bytes);
                if let Err(error) = write_response(&mut writer, &response) {
                    eprintln!("rapidocr-rs: failed to write response: {error}");
                    break;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                let error = Error::RequestTooLarge(format!(
                    "request exceeds {} bytes",
                    limits.max_request_bytes
                ));
                let _ = write_response(&mut writer, &Response::from_error(None, &error));
                break;
            }
            Err(error) => {
                if !matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) {
                    eprintln!("rapidocr-rs: failed to read request: {error}");
                }
                break;
            }
        }
    }
}

fn handle_line(line: &[u8], state: &State, max_image_bytes: usize) -> Response {
    let request: Request = match serde_json::from_slice(line) {
        Ok(request) => request,
        Err(error) => {
            return Response::from_error(
                None,
                &Error::Protocol(format!("invalid request: {error}")),
            );
        }
    };
    match request {
        Request::Health { id } => {
            let result = HealthResult {
                status: "ok",
                protocol: PROTOCOL_VERSION,
                uptime_ms: state.started.elapsed().as_millis() as u64,
                engine: &state.info,
            };
            match serde_json::to_value(result) {
                Ok(result) => Response::success(id, result),
                Err(error) => Response::from_error(
                    id,
                    &Error::Protocol(format!("failed to serialize health result: {error}")),
                ),
            }
        }
        Request::Ocr {
            id,
            image_base64,
            options,
        } => match run_ocr(state, &image_base64, &options, max_image_bytes) {
            Ok(result) => Response::success(id, result),
            Err(error) => Response::from_error(id, &error),
        },
    }
}

fn run_ocr(
    state: &State,
    image_base64: &str,
    options: &RecognizeOptions,
    max_image_bytes: usize,
) -> Result<Value> {
    let bytes = decode_image_base64(image_base64, max_image_bytes)?;
    let mut engine = state
        .engine
        .lock()
        .map_err(|_| Error::Ort("OCR engine lock is poisoned".to_string()))?;
    let result = engine.recognize(&bytes, options)?;
    serde_json::to_value(result)
        .map_err(|error| Error::Protocol(format!("failed to serialize OCR result: {error}")))
}

fn decode_image_base64(encoded: &str, max_image_bytes: usize) -> Result<Vec<u8>> {
    let encoded = encoded.trim();
    let max_encoded = max_image_bytes
        .saturating_mul(4)
        .div_ceil(3)
        .saturating_add(8);
    if encoded.len() > max_encoded {
        return Err(Error::ImageTooLarge(format!(
            "base64 image payload exceeds the {max_image_bytes}-byte decoded limit"
        )));
    }
    let bytes = STANDARD
        .decode(encoded.as_bytes())
        .map_err(|error| Error::Image(format!("invalid base64 image payload: {error}")))?;
    if bytes.len() > max_image_bytes {
        return Err(Error::ImageTooLarge(format!(
            "decoded image is {} bytes; limit is {max_image_bytes}",
            bytes.len()
        )));
    }
    Ok(bytes)
}

fn write_response(writer: &mut BufWriter<UnixStream>, response: &Response) -> io::Result<()> {
    let mut line = serde_json::to_vec(response)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    line.push(b'\n');
    writer.write_all(&line)?;
    writer.flush()
}

/// Read one newline-delimited frame with a hard cap. If the peer sends more than
/// `limit` bytes without a newline, return `InvalidData` without buffering it.
fn read_limited_line<R: BufRead>(reader: &mut R, limit: usize) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            if line.is_empty() {
                return Ok(None);
            }
            return Ok(Some(line));
        }
        if let Some(position) = available.iter().position(|byte| *byte == b'\n') {
            if line.len().saturating_add(position) > limit {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "frame is too long",
                ));
            }
            line.extend_from_slice(&available[..position]);
            reader.consume(position + 1);
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            return Ok(Some(line));
        }
        let length = available.len();
        if line.len().saturating_add(length) > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "frame is too long",
            ));
        }
        line.extend_from_slice(available);
        reader.consume(length);
    }
}

#[derive(Serialize)]
struct HealthResult<'a> {
    status: &'static str,
    protocol: u32,
    uptime_ms: u64,
    engine: &'a EngineInfo,
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::{decode_image_base64, read_limited_line};
    use base64::{Engine as _, engine::general_purpose::STANDARD};

    #[test]
    fn reads_crlf_and_multiple_frames() {
        let mut input = Cursor::new(b"one\r\ntwo\nthree".to_vec());
        assert_eq!(
            read_limited_line(&mut input, 32).unwrap().as_deref(),
            Some(&b"one"[..])
        );
        assert_eq!(
            read_limited_line(&mut input, 32).unwrap().as_deref(),
            Some(&b"two"[..])
        );
        assert_eq!(
            read_limited_line(&mut input, 32).unwrap().as_deref(),
            Some(&b"three"[..])
        );
        assert!(read_limited_line(&mut input, 32).unwrap().is_none());
    }

    #[test]
    fn rejects_oversized_frame_before_buffering_it() {
        let mut input = Cursor::new(vec![b'x'; 64]);
        let error = read_limited_line(&mut input, 8).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    }

    #[test]
    fn base64_limit_is_enforced() {
        let encoded = STANDARD.encode([1_u8; 16]);
        assert!(decode_image_base64(&encoded, 16).is_ok());
        assert!(decode_image_base64(&encoded, 15).is_err());
        assert!(decode_image_base64("not base64!!!", 1024).is_err());
    }
}
