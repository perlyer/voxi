use std::io;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AsrEngine {
    #[default]
    Universal,
    Whisper,
    GigaAm,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiarizationProvider {
    #[default]
    Builtin,
    SherpaOnnx,
    LocalHttp,
    Cloud,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiarizationScope {
    #[default]
    OtherOnly,
    AllTracks,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiarizationModelKind {
    Segmentation,
    Embedding,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct DiarizationModelSpec {
    pub id: &'static str,
    pub kind: DiarizationModelKind,
    pub display_name: &'static str,
    pub size_mb: u64,
    pub file_name: &'static str,
    pub url: &'static str,
    #[serde(skip_serializing)]
    pub sha256: Option<&'static str>,
    pub is_archive: bool,
    pub description: &'static str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelId {
    // Built-in Universal GGUF engine (transcribe-cpp — zero external binaries)
    ParakeetTdtV3,
    ParakeetUltra,
    GigaAmV4RnntGguf,
    GigaAmV3RnntGguf,
    GigaAmV3CtcGguf,
    Qwen3Asr06B,
    Qwen3Asr17B,
    Canary1BV2,
    WhisperSmallGguf,
    WhisperMediumGguf,
    WhisperLargeV3TurboGguf,
    CohereTranscribe2Nano,
    CohereTranscribe2,
    SenseVoiceSmall,
    MoonshineBase,
    // Legacy Whisper.cpp external server models (kept for backwards compatibility)
    Base,
    Small,
    LargeV3Turbo,
    PodlodkaTurboRu,
    LargeV3,
    // Legacy Sherpa-ONNX GigaAM models (kept for backwards compatibility)
    GigaAmV3E2eRnnt,
    GigaAmV3E2eCtc,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ModelFileSpec {
    pub file_name: &'static str,
    pub url: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ModelSpec {
    pub id: ModelId,
    pub engine: AsrEngine,
    pub file_name: &'static str,
    pub size_mb: u64,
    pub sha256: &'static str,
    pub display_name: &'static str,
    pub description: &'static str,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendMode {
    #[default]
    Auto,
    Cpu,
    Cuda,
    Metal,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowsEngineKind {
    Cpu,
    Cuda,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SherpaEngineAsset {
    pub file_name: &'static str,
    pub sha256: &'static str,
    pub size_mb: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DownloadProgress {
    pub item: String,
    pub received_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PreflightIssue {
    pub id: String,
    pub fatal: bool,
    pub message: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PreflightReport {
    pub platform: String,
    pub server_path: Option<String>,
    pub can_auto_download_engine: bool,
    pub whisper_path: Option<String>,
    pub sherpa_path: Option<String>,
    pub can_auto_download_sherpa: bool,
    pub issues: Vec<PreflightIssue>,
}

#[derive(Debug)]
pub enum AssetError {
    Io(io::Error),
    Network(String),
    ChecksumMismatch { expected: String, actual: String },
    Cancelled,
    Archive(String),
}

impl std::fmt::Display for AssetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(err) => write!(f, "I/O error: {err}"),
            Self::Network(msg) => write!(f, "network error: {msg}"),
            Self::ChecksumMismatch { expected, actual } => {
                write!(f, "SHA-256 mismatch: expected {expected}, got {actual}")
            }
            Self::Cancelled => f.write_str("download cancelled"),
            Self::Archive(msg) => write!(f, "archive extraction error: {msg}"),
        }
    }
}

impl std::error::Error for AssetError {}

impl From<io::Error> for AssetError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

#[derive(Debug)]
pub enum ServerError {
    Spawn(String),
    StartupTimeout,
    Http(String),
    Parse(String),
}

impl std::fmt::Display for ServerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Spawn(msg) => write!(f, "failed to launch whisper-server: {msg}"),
            Self::StartupTimeout => f.write_str("whisper-server did not become ready in time"),
            Self::Http(msg) => write!(f, "whisper-server request failed: {msg}"),
            Self::Parse(msg) => write!(f, "failed to parse whisper-server response: {msg}"),
        }
    }
}

impl std::error::Error for ServerError {}
