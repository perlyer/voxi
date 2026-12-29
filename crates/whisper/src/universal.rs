use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

use transcribe_cpp::{Backend, Feature, Model, ModelOptions, RunOptions, Session, Task};

use crate::{assets::BackendMode, server::RawWhisperSegment, types::ServerError};

static BACKENDS_INIT: OnceLock<Result<(), String>> = OnceLock::new();

fn ensure_backends_initialized() -> Result<(), ServerError> {
    let res = BACKENDS_INIT.get_or_init(|| {
        transcribe_cpp::init_backends_default()
            .map_err(|e| format!("Failed to initialize transcribe.cpp backends: {e}"))
    });
    match res {
        Ok(()) => Ok(()),
        Err(msg) => Err(ServerError::Http(msg.clone())),
    }
}

fn map_backend(mode: BackendMode) -> Backend {
    match mode {
        BackendMode::Auto => Backend::Auto,
        BackendMode::Cpu => Backend::Cpu,
        BackendMode::Metal => Backend::Metal,
        BackendMode::Cuda => Backend::Auto,
    }
}

/// Quick header check verifying a user-selected custom file is a regular file (>= 24 bytes)
/// starting with the `GGUF` magic bytes and a supported GGUF format version (1..=3).
pub fn is_valid_gguf_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if !meta.file_type().is_file() || meta.len() < 24 {
        return false;
    }
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut header = [0u8; 8];
    if f.read_exact(&mut header).is_err() || &header[..4] != b"GGUF" {
        return false;
    }
    let version = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    (1..=3).contains(&version)
}

struct LoadedUniversalModel {
    model_path: PathBuf,
    backend: BackendMode,
    session: Session,
    supports_prompt: bool,
    supports_vocabulary: bool,
    last_used: Instant,
}

/// Manages an in-process `transcribe-cpp` GGUF session with automatic idle RAM/VRAM unloading.
#[derive(Clone)]
pub struct UniversalAsrManager {
    inner: Arc<Mutex<Option<LoadedUniversalModel>>>,
    unload_timeout_secs: Arc<AtomicU64>,
}

impl Default for UniversalAsrManager {
    fn default() -> Self {
        Self::new(300)
    }
}

impl UniversalAsrManager {
    pub fn new(unload_timeout_secs: u64) -> Self {
        let mgr = Self {
            inner: Arc::new(Mutex::new(None)),
            unload_timeout_secs: Arc::new(AtomicU64::new(unload_timeout_secs)),
        };
        let weak_inner = Arc::downgrade(&mgr.inner);
        let timeout_ref = Arc::clone(&mgr.unload_timeout_secs);
        let _ = std::thread::Builder::new()
            .name("voxi-asr-idle-gc".to_owned())
            .spawn(move || loop {
                std::thread::sleep(Duration::from_secs(15));
                let Some(inner) = weak_inner.upgrade() else {
                    break;
                };
                let timeout = timeout_ref.load(Ordering::Relaxed);
                if timeout == 0 {
                    continue;
                }
                if let Ok(mut guard) = inner.try_lock() {
                    if let Some(loaded) = guard.as_ref() {
                        if loaded.last_used.elapsed() >= Duration::from_secs(timeout) {
                            *guard = None;
                        }
                    }
                };
            });
        mgr
    }

    pub fn set_unload_timeout_secs(&self, secs: u64) {
        self.unload_timeout_secs.store(secs, Ordering::Relaxed);
    }

    pub fn unload(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            *guard = None;
        }
    }

    /// Convenience helper accepting 16 kHz mono i16 PCM directly from Voxi's VAD segments.
    pub fn transcribe_pcm_i16(
        &self,
        model_path: &Path,
        backend: BackendMode,
        pcm_16k: &[i16],
        language: &str,
        vocabulary: &[String],
    ) -> Result<Vec<RawWhisperSegment>, ServerError> {
        let pcm_f32: Vec<f32> = pcm_16k.iter().map(|&s| f32::from(s) / 32768.0).collect();
        self.transcribe_pcm(model_path, backend, &pcm_f32, language, vocabulary)
    }

    /// Runs local GGUF speech recognition on 16 kHz mono float32 PCM audio.
    pub fn transcribe_pcm(
        &self,
        model_path: &Path,
        backend: BackendMode,
        pcm_16k: &[f32],
        language: &str,
        vocabulary: &[String],
    ) -> Result<Vec<RawWhisperSegment>, ServerError> {
        if pcm_16k.is_empty() {
            return Ok(Vec::new());
        }
        ensure_backends_initialized()?;

        let mut guard = self
            .inner
            .lock()
            .map_err(|_| ServerError::Http("universal ASR mutex poisoned".to_owned()))?;

        let needs_reload = match guard.as_ref() {
            Some(loaded) => loaded.model_path != model_path || loaded.backend != backend,
            None => true,
        };

        if needs_reload {
            // Free previous model first so we never hold two GGUF models in memory at once.
            *guard = None;
            let model = Model::load_with(
                model_path,
                &ModelOptions {
                    backend: map_backend(backend),
                    ..Default::default()
                },
            )
            .map_err(|e| {
                ServerError::Http(format!(
                    "Failed to load GGUF model {}: {e}",
                    model_path.display()
                ))
            })?;
            let supports_prompt = model.supports(Feature::ContextPrompt);
            let supports_vocabulary = model.supports(Feature::Vocabulary);
            let session = model
                .session()
                .map_err(|e| ServerError::Http(format!("Create ASR session failed: {e}")))?;

            *guard = Some(LoadedUniversalModel {
                model_path: model_path.to_path_buf(),
                backend,
                session,
                supports_prompt,
                supports_vocabulary,
                last_used: Instant::now(),
            });
        }

        let loaded = guard.as_mut().expect("loaded model initialized above");
        loaded.last_used = Instant::now();

        let lang_opt = {
            let trimmed = language.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
                None
            } else {
                Some(trimmed.to_owned())
            }
        };

        let clean_vocab: Vec<String> = vocabulary
            .iter()
            .map(|w| w.trim())
            .filter(|w| !w.is_empty())
            .map(ToOwned::to_owned)
            .collect();

        let mut opts = RunOptions {
            language: lang_opt,
            task: Task::Transcribe,
            ..Default::default()
        };
        if !clean_vocab.is_empty() {
            if loaded.supports_vocabulary {
                opts.vocabulary = clean_vocab;
            } else if loaded.supports_prompt {
                let prompt: String = clean_vocab.join(", ").chars().take(600).collect();
                opts.prompt = Some(prompt);
            }
        }

        let transcript = loaded
            .session
            .run(pcm_16k, &opts)
            .map_err(|e| ServerError::Http(format!("transcribe-cpp failed: {e}")))?;

        loaded.last_used = Instant::now();

        let text = transcript.text.trim().to_owned();
        if text.is_empty() {
            return Ok(Vec::new());
        }

        if !transcript.segments.is_empty() {
            let mut out = Vec::with_capacity(transcript.segments.len());
            for seg in transcript.segments {
                let seg_text = seg.text.trim().to_owned();
                if seg_text.is_empty() {
                    continue;
                }
                let start_ms = seg.t0_ms.max(0) as u64;
                let end_ms = (seg.t1_ms.max(0) as u64).max(start_ms);
                out.push(RawWhisperSegment {
                    start_ms,
                    end_ms,
                    text: seg_text,
                    no_speech_prob: 0.0,
                });
            }
            if !out.is_empty() {
                return Ok(out);
            }
        }

        let duration_ms = ((pcm_16k.len() as u64) * 1_000) / 16_000;
        Ok(vec![RawWhisperSegment {
            start_ms: 0,
            end_ms: duration_ms.max(100),
            text,
            no_speech_prob: 0.0,
        }])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn validates_gguf_magic_header() {
        let mut valid = NamedTempFile::new().unwrap();
        let mut hdr = [0u8; 24];
        hdr[..4].copy_from_slice(b"GGUF");
        hdr[4..8].copy_from_slice(&3u32.to_le_bytes());
        valid.write_all(&hdr).unwrap();
        assert!(is_valid_gguf_file(valid.path()));

        let mut truncated = NamedTempFile::new().unwrap();
        truncated.write_all(b"GGUF\x03\x00\x00\x00").unwrap();
        assert!(!is_valid_gguf_file(truncated.path()));

        let mut bad_ver = NamedTempFile::new().unwrap();
        let mut bad_hdr = [0u8; 24];
        bad_hdr[..4].copy_from_slice(b"GGUF");
        bad_hdr[4..8].copy_from_slice(&99u32.to_le_bytes());
        bad_ver.write_all(&bad_hdr).unwrap();
        assert!(!is_valid_gguf_file(bad_ver.path()));

        let mut invalid = NamedTempFile::new().unwrap();
        invalid.write_all(&[0u8; 24]).unwrap();
        assert!(!is_valid_gguf_file(invalid.path()));
    }
}
