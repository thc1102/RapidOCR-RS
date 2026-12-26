#![cfg(any(unix, windows))]

use std::{
    fs,
    io::{self, BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use rapidocr_rs::transport::{self, LocalStream};
use serde_json::{Value, json};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn models_available() -> bool {
    let models = repo_root().join("models");
    models.join("PP-OCRv6_det_small.onnx").is_file()
        && models.join("PP-OCRv6_rec_small.onnx").is_file()
}

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_for_exit(child: &mut Child, timeout: Duration) -> Option<ExitStatus> {
    let start = Instant::now();
    while start.elapsed() < timeout {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) => thread::sleep(Duration::from_millis(50)),
            Err(error) => panic!("failed to poll sidecar process: {error}"),
        }
    }
    None
}

#[derive(Debug, Clone)]
struct Endpoint {
    #[cfg(unix)]
    socket: PathBuf,
    #[cfg(windows)]
    pipe: String,
}

impl Endpoint {
    fn unique() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        #[cfg(unix)]
        {
            Self {
                socket: std::env::temp_dir().join(format!(
                    "rapidocr-rs-test-{}-{nanos}.sock",
                    std::process::id()
                )),
            }
        }
        #[cfg(windows)]
        {
            Self {
                pipe: format!("rapidocr-rs-test-{}-{nanos}", std::process::id()),
            }
        }
    }

    fn connect(&self) -> io::Result<LocalStream> {
        #[cfg(unix)]
        {
            transport::connect(&self.socket)
        }
        #[cfg(windows)]
        {
            transport::connect(&self.pipe)
        }
    }

    fn display(&self) -> String {
        #[cfg(unix)]
        {
            self.socket.display().to_string()
        }
        #[cfg(windows)]
        {
            transport::pipe_display_name(&self.pipe)
        }
    }

    fn spawn_server(&self) -> Child {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rapidocr-rs"));
        command
            .current_dir(repo_root())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .arg("serve");
        #[cfg(unix)]
        command.arg("--socket").arg(&self.socket);
        #[cfg(windows)]
        command.arg("--pipe-name").arg(&self.pipe);
        command
            .args(["--models-dir", "models", "--tier", "small"])
            .spawn()
            .expect("sidecar should spawn")
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        #[cfg(unix)]
        let _ = fs::remove_file(&self.socket);
    }
}

fn wait_for_sidecar(endpoint: &Endpoint, timeout: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if endpoint.connect().is_ok() {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}

fn send(stream: &mut LocalStream, value: &Value) {
    let mut payload = serde_json::to_vec(value).expect("JSON request");
    payload.push(b'\n');
    stream.write_all(&payload).expect("write request");
    stream.flush().expect("flush request");
}

fn receive(reader: &mut BufReader<LocalStream>) -> Value {
    let mut line = String::new();
    reader.read_line(&mut line).expect("read response");
    assert!(
        !line.is_empty(),
        "sidecar closed the connection unexpectedly"
    );
    serde_json::from_str(&line).expect("response should be JSON")
}

#[test]
fn sidecar_health_and_ocr_roundtrip() {
    if !models_available() {
        eprintln!("skipping sidecar test: run scripts/fetch_models.sh small first");
        return;
    }
    let endpoint = Endpoint::unique();
    let child = endpoint.spawn_server();
    let _guard = ChildGuard(child);
    assert!(
        wait_for_sidecar(&endpoint, Duration::from_secs(30)),
        "sidecar did not listen on {} in time",
        endpoint.display()
    );

    #[cfg(unix)]
    {
        let mode = fs::metadata(&endpoint.socket)
            .expect("socket metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "sidecar socket must be owner-only");
    }

    let mut stream = endpoint.connect().expect("connect to sidecar");
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .expect("read timeout");
    let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));

    send(&mut stream, &json!({"op": "health", "id": "health-1"}));
    let health = receive(&mut reader);
    assert_eq!(health["ok"], true);
    assert_eq!(health["id"], "health-1");
    assert_eq!(health["result"]["status"], "ok");
    assert_eq!(health["result"]["protocol"], 1);
    assert_eq!(health["result"]["engine"]["dictionary_entries"], 18710);

    let image =
        fs::read(repo_root().join("tests/fixtures/sample_en_zh.png")).expect("fixture image");
    send(
        &mut stream,
        &json!({
            "op": "ocr",
            "id": 2,
            "image_base64": STANDARD.encode(image),
            "options": {"use_cls": true, "text_score": 0.5}
        }),
    );
    let response = receive(&mut reader);
    assert_eq!(response["ok"], true);
    assert_eq!(response["id"], 2);
    let texts: Vec<&str> = response["result"]["lines"]
        .as_array()
        .expect("lines array")
        .iter()
        .map(|line| line["text"].as_str().expect("line text"))
        .collect();
    assert_eq!(
        texts,
        vec![
            "RapidOCR-RS 2026",
            "文档图片识别测试",
            "ONNX Runtime / PP-OCRv6 / sidecar",
        ]
    );

    // A malformed frame yields a structured error, and the connection stays usable.
    stream
        .write_all(b"{not json}\n")
        .expect("write malformed request");
    stream.flush().expect("flush malformed request");
    let error = receive(&mut reader);
    assert_eq!(error["ok"], false);
    assert_eq!(error["error"]["code"], "bad_request");

    send(&mut stream, &json!({"op": "health"}));
    let health = receive(&mut reader);
    assert_eq!(health["ok"], true);
}

#[test]
fn second_server_with_same_endpoint_is_refused() {
    if !models_available() {
        eprintln!("skipping sidecar test: run scripts/fetch_models.sh small first");
        return;
    }
    let endpoint = Endpoint::unique();
    let first = endpoint.spawn_server();
    let _guard = ChildGuard(first);
    assert!(
        wait_for_sidecar(&endpoint, Duration::from_secs(30)),
        "sidecar did not listen on {} in time",
        endpoint.display()
    );

    let mut second = endpoint.spawn_server();
    let status = match wait_for_exit(&mut second, Duration::from_secs(20)) {
        Some(status) => status,
        None => {
            let _ = second.kill();
            let _ = second.wait();
            panic!(
                "second sidecar unexpectedly kept running on {}",
                endpoint.display()
            );
        }
    };
    assert!(
        !status.success(),
        "second sidecar should fail, exit status: {status}"
    );

    // The first sidecar is still healthy.
    let mut stream = endpoint.connect().expect("reconnect to first sidecar");
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .expect("read timeout");
    let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
    send(
        &mut stream,
        &json!({"op": "health", "id": "after-conflict"}),
    );
    let health = receive(&mut reader);
    assert_eq!(health["ok"], true);
    assert_eq!(health["id"], "after-conflict");
}
