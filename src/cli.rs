use std::{fs, path::PathBuf, time::Duration};

use clap::{Args, Parser, Subcommand, ValueEnum};
use serde_json::Value;

use rapidocr_rs::{EngineConfig, Error, ModelTier, OcrEngine, RecognizeOptions, Result};

#[derive(Debug, Parser)]
#[command(
    name = "rapidocr-rs",
    version,
    about = "PP-OCRv6 OCR engine and local sidecar (onnxruntime + Rust)"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run OCR locally on one image.
    Ocr(OcrArgs),
    /// Serve newline-delimited JSON requests over a Unix socket or Windows named pipe.
    Serve(ServeArgs),
    /// Send one OCR request to a running sidecar.
    Client(ClientArgs),
    /// Load the configured models and print engine metadata.
    Check(CheckArgs),
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum TierArg {
    Tiny,
    Small,
    Medium,
}

impl From<TierArg> for ModelTier {
    fn from(value: TierArg) -> Self {
        match value {
            TierArg::Tiny => ModelTier::Tiny,
            TierArg::Small => ModelTier::Small,
            TierArg::Medium => ModelTier::Medium,
        }
    }
}

#[derive(Debug, Clone, Args)]
struct ModelArgs {
    /// Directory containing the PP-OCRv6 ONNX models.
    #[arg(long, value_name = "DIR", default_value = "models")]
    models_dir: PathBuf,

    /// PP-OCRv6 model tier.
    #[arg(long, value_enum, default_value_t = TierArg::Small)]
    tier: TierArg,

    /// Override the detection model path.
    #[arg(long, value_name = "FILE")]
    det_model: Option<PathBuf>,

    /// Override the recognition model path.
    #[arg(long, value_name = "FILE")]
    rec_model: Option<PathBuf>,

    /// Override the fallback recognition dictionary (models normally embed it).
    #[arg(long, value_name = "FILE")]
    dict: Option<PathBuf>,

    /// Override the text-line orientation classifier path.
    #[arg(long, value_name = "FILE", conflicts_with = "no_cls")]
    cls_model: Option<PathBuf>,

    /// Disable loading and using the orientation classifier.
    #[arg(long)]
    no_cls: bool,

    /// ONNX Runtime intra-op threads (default: available CPUs, capped at 4).
    #[arg(long)]
    intra_threads: Option<usize>,

    /// ONNX Runtime inter-op threads.
    #[arg(long, default_value_t = 1)]
    inter_threads: usize,

    /// Enable ONNX Runtime's CPU memory arena (off by default to bound RSS).
    #[arg(long)]
    cpu_mem_arena: bool,
}

impl ModelArgs {
    fn engine_config(&self) -> EngineConfig {
        let mut config =
            EngineConfig::from_model_dir(&self.models_dir, self.tier.into(), !self.no_cls);
        if let Some(path) = &self.det_model {
            config.det_model = path.clone();
        }
        if let Some(path) = &self.rec_model {
            config.rec_model = path.clone();
        }
        if let Some(path) = &self.dict {
            config.rec_dict = Some(path.clone());
        }
        if let Some(path) = &self.cls_model {
            config.cls_model = Some(path.clone());
        }
        if self.no_cls {
            config.cls_model = None;
        }
        if let Some(threads) = self.intra_threads {
            config.runtime.intra_threads = threads;
        }
        config.runtime.inter_threads = self.inter_threads;
        config.runtime.cpu_mem_arena = self.cpu_mem_arena;
        config
    }
}

#[derive(Debug, Args)]
struct OcrArgs {
    #[command(flatten)]
    model: ModelArgs,

    /// Input image (PNG/JPEG/WebP/BMP/TIFF/GIF).
    image: PathBuf,

    /// Print the full result as pretty JSON.
    #[arg(long)]
    json: bool,

    /// Drop recognized lines below this confidence.
    #[arg(long)]
    text_score: Option<f32>,

    /// Detection binarization box threshold.
    #[arg(long)]
    box_thresh: Option<f32>,

    /// Detection unclip ratio.
    #[arg(long)]
    unclip_ratio: Option<f32>,
}

#[derive(Debug, Args)]
struct ServeArgs {
    #[command(flatten)]
    model: ModelArgs,

    /// Unix domain socket path.
    #[cfg(unix)]
    #[arg(long, value_name = "PATH", default_value = "/tmp/rapidocr-rs.sock")]
    socket: PathBuf,

    /// Named pipe name (default: rapidocr-rs-<current user SID>).
    #[cfg(windows)]
    #[arg(long, value_name = "NAME")]
    pipe_name: Option<String>,

    /// Maximum bytes per JSON request frame.
    #[arg(long, default_value_t = 64 * 1024 * 1024)]
    max_request_bytes: usize,

    /// Maximum decoded image bytes per request.
    #[arg(long, default_value_t = 32 * 1024 * 1024)]
    max_image_bytes: usize,

    /// Close idle client connections after this many seconds.
    #[arg(long, default_value_t = 300)]
    idle_timeout_secs: u64,

    /// Maximum concurrent client connections.
    #[arg(long, default_value_t = 32)]
    max_connections: usize,
}

#[derive(Debug, Args)]
struct ClientArgs {
    /// Unix domain socket path of the sidecar.
    #[cfg(unix)]
    #[arg(long, value_name = "PATH", default_value = "/tmp/rapidocr-rs.sock")]
    socket: PathBuf,

    /// Named pipe name of the sidecar (default: rapidocr-rs-<current user SID>).
    #[cfg(windows)]
    #[arg(long, value_name = "NAME")]
    pipe_name: Option<String>,

    /// Input image.
    image: PathBuf,

    /// Print the full response as pretty JSON.
    #[arg(long)]
    json: bool,

    /// Per-request text confidence threshold.
    #[arg(long)]
    text_score: Option<f32>,

    /// Per-request detection box threshold.
    #[arg(long)]
    box_thresh: Option<f32>,

    /// Per-request detection unclip ratio.
    #[arg(long)]
    unclip_ratio: Option<f32>,

    /// Ask the sidecar to skip orientation classification for this request.
    #[arg(long)]
    no_cls: bool,

    /// Client read timeout in seconds.
    #[arg(long, default_value_t = 120)]
    timeout_secs: u64,
}

#[derive(Debug, Args)]
struct CheckArgs {
    #[command(flatten)]
    model: ModelArgs,

    /// Print engine information as JSON.
    #[arg(long)]
    json: bool,
}

pub fn run() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Ocr(args) => run_ocr(args),
        Command::Serve(args) => run_serve(args),
        Command::Client(args) => run_client(args),
        Command::Check(args) => run_check(args),
    }
}

fn run_ocr(args: OcrArgs) -> Result<()> {
    if !args.image.is_file() {
        return Err(Error::Config(format!(
            "image file not found: {}",
            args.image.display()
        )));
    }
    let bytes = fs::read(&args.image)?;
    let mut engine = OcrEngine::new(args.model.engine_config())?;
    let options = RecognizeOptions {
        text_score: args.text_score,
        use_cls: None,
        box_thresh: args.box_thresh,
        unclip_ratio: args.unclip_ratio,
    };
    let result = engine.recognize(&bytes, &options)?;
    print_result(&result, args.json)
}

fn run_check(args: CheckArgs) -> Result<()> {
    let engine = OcrEngine::new(args.model.engine_config())?;
    if args.json {
        let text = serde_json::to_string_pretty(engine.info()).map_err(|error| {
            Error::Protocol(format!("failed to serialize engine info: {error}"))
        })?;
        println!("{text}");
    } else {
        let info = engine.info();
        println!("OK");
        println!("version: {}", info.version);
        println!("det_model: {}", info.det_model);
        println!("rec_model: {}", info.rec_model);
        println!(
            "cls_model: {}",
            info.cls_model.as_deref().unwrap_or("disabled")
        );
        println!("dictionary_entries: {}", info.dictionary_entries);
        println!("intra_threads: {}", info.intra_threads);
        println!("inter_threads: {}", info.inter_threads);
        println!("cpu_mem_arena: {}", info.cpu_mem_arena);
    }
    Ok(())
}

#[cfg(unix)]
fn run_serve(args: ServeArgs) -> Result<()> {
    let mut config = rapidocr_rs::server::ServerConfig::new(args.socket);
    config.max_request_bytes = args.max_request_bytes;
    config.max_image_bytes = args.max_image_bytes;
    config.idle_timeout = Duration::from_secs(args.idle_timeout_secs);
    config.max_connections = args.max_connections;
    let engine = OcrEngine::new(args.model.engine_config())?;
    rapidocr_rs::server::run(config, engine)
}

#[cfg(windows)]
fn run_serve(args: ServeArgs) -> Result<()> {
    let pipe_name = args
        .pipe_name
        .unwrap_or_else(rapidocr_rs::transport::default_pipe_name);
    let mut config = rapidocr_rs::server::ServerConfig::new(pipe_name);
    config.max_request_bytes = args.max_request_bytes;
    config.max_image_bytes = args.max_image_bytes;
    config.idle_timeout = Duration::from_secs(args.idle_timeout_secs);
    config.max_connections = args.max_connections;
    let engine = OcrEngine::new(args.model.engine_config())?;
    rapidocr_rs::server::run(config, engine)
}

#[cfg(not(any(unix, windows)))]
fn run_serve(_args: ServeArgs) -> Result<()> {
    Err(Error::Config(
        "serve requires a Unix domain socket or a Windows named pipe".to_string(),
    ))
}

#[cfg(any(unix, windows))]
fn run_client(args: ClientArgs) -> Result<()> {
    use std::io::{BufRead, BufReader, Write};

    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use rapidocr_rs::protocol::Request;

    if !args.image.is_file() {
        return Err(Error::Config(format!(
            "image file not found: {}",
            args.image.display()
        )));
    }
    let bytes = fs::read(&args.image)?;
    let request = Request::Ocr {
        id: Some(Value::String("cli".to_string())),
        image_base64: STANDARD.encode(bytes),
        options: RecognizeOptions {
            text_score: args.text_score,
            use_cls: args.no_cls.then_some(false),
            box_thresh: args.box_thresh,
            unclip_ratio: args.unclip_ratio,
        },
    };
    let mut stream = connect_client(&args)?;
    let timeout = Some(Duration::from_secs(args.timeout_secs.max(1)));
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;

    let mut payload = serde_json::to_vec(&request)
        .map_err(|error| Error::Protocol(format!("failed to serialize request: {error}")))?;
    payload.push(b'\n');
    stream.write_all(&payload)?;
    stream.flush()?;

    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    if line.trim().is_empty() {
        return Err(Error::Protocol(
            "sidecar closed the connection without a response".to_string(),
        ));
    }
    let response: Value = serde_json::from_str(&line)
        .map_err(|error| Error::Protocol(format!("invalid response from sidecar: {error}")))?;
    let ok = response.get("ok").and_then(Value::as_bool).unwrap_or(false);
    if !ok {
        let code = response
            .pointer("/error/code")
            .and_then(Value::as_str)
            .unwrap_or("unknown_error");
        let message = response
            .pointer("/error/message")
            .and_then(Value::as_str)
            .unwrap_or("sidecar returned an error");
        return Err(Error::Protocol(format!("{code}: {message}")));
    }
    let result = response.get("result").cloned().unwrap_or(Value::Null);
    if args.json {
        let text = serde_json::to_string_pretty(&result)
            .map_err(|error| Error::Protocol(format!("failed to format response: {error}")))?;
        println!("{text}");
    } else {
        print_value_text(&result);
    }
    Ok(())
}

#[cfg(unix)]
fn connect_client(args: &ClientArgs) -> Result<rapidocr_rs::transport::LocalStream> {
    rapidocr_rs::transport::LocalStream::connect(&args.socket).map_err(|error| {
        Error::Config(format!(
            "failed to connect to sidecar at {}: {error}",
            args.socket.display()
        ))
    })
}

#[cfg(windows)]
fn connect_client(args: &ClientArgs) -> Result<rapidocr_rs::transport::LocalStream> {
    let pipe_name = args
        .pipe_name
        .clone()
        .unwrap_or_else(rapidocr_rs::transport::default_pipe_name);
    rapidocr_rs::transport::connect(&pipe_name).map_err(|error| {
        Error::Config(format!(
            "failed to connect to sidecar at {}: {error}",
            rapidocr_rs::transport::pipe_display_name(&pipe_name)
        ))
    })
}

#[cfg(not(any(unix, windows)))]
fn run_client(_args: ClientArgs) -> Result<()> {
    Err(Error::Config(
        "client requires a Unix domain socket or a Windows named pipe".to_string(),
    ))
}

fn print_result(result: &rapidocr_rs::OcrResult, json: bool) -> Result<()> {
    if json {
        let text = serde_json::to_string_pretty(result)
            .map_err(|error| Error::Protocol(format!("failed to serialize result: {error}")))?;
        println!("{text}");
    } else {
        println!("{}", result.text());
    }
    Ok(())
}

fn print_value_text(result: &Value) {
    if let Some(lines) = result.get("lines").and_then(Value::as_array) {
        for line in lines {
            if let Some(text) = line.get("text").and_then(Value::as_str) {
                println!("{text}");
            }
        }
    }
}
