#![cfg(unix)]

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::{fs::PermissionsExt, net::UnixStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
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

fn unique_socket_path() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "rapidocr-rs-test-{}-{nanos}.sock",
        std::process::id()
    ))
}

fn wait_for_socket(path: &Path, timeout: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if fs::symlink_metadata(path).is_ok() && UnixStream::connect(path).is_ok() {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}

fn send(stream: &mut UnixStream, value: &Value) {
    let mut payload = serde_json::to_vec(value).expect("JSON request");
    payload.push(b'\n');
    stream.write_all(&payload).expect("write request");
    stream.flush().expect("flush request");
}

fn receive(reader: &mut BufReader<UnixStream>) -> Value {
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
    let socket_path = unique_socket_path();
    let _ = fs::remove_file(&socket_path);
    let child = Command::new(env!("CARGO_BIN_EXE_rapidocr-rs"))
        .current_dir(repo_root())
        .args([
            "serve",
            "--socket",
            socket_path.to_str().expect("UTF-8 socket path"),
            "--models-dir",
            "models",
            "--tier",
            "small",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("sidecar should spawn");
    let _guard = ChildGuard(child);
    assert!(
        wait_for_socket(&socket_path, Duration::from_secs(30)),
        "sidecar did not create its socket in time"
    );
    let mode = fs::metadata(&socket_path)
        .expect("socket metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "sidecar socket must be owner-only");

    let mut stream = UnixStream::connect(&socket_path).expect("connect to sidecar");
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
