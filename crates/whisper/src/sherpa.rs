use std::{
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::Deserialize;

use crate::server::ServerError;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SherpaModelKind {
    GigaAmCtc {
        model_path: PathBuf,
        tokens_path: PathBuf,
    },
    GigaAmRnnt {
        encoder_path: PathBuf,
        decoder_path: PathBuf,
        joiner_path: PathBuf,
        tokens_path: PathBuf,
    },
}

#[derive(Deserialize)]
struct SherpaOutputLine {
    text: Option<String>,
}

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn create() -> Result<Self, ServerError> {
        let base = env::temp_dir();
        let pid = std::process::id();
        for _ in 0..32 {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = base.join(format!("voxi-sherpa-{pid}-{nanos:x}-{seq}"));
            let mut builder = fs::DirBuilder::new();
            builder.recursive(false);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&dir) {
                Ok(()) => return Ok(Self { path: dir }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(ServerError::Spawn(e.to_string())),
            }
        }
        Err(ServerError::Spawn(
            "failed to create private sherpa temp directory".to_owned(),
        ))
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Ensures dynamic libraries bundled next to `sherpa-onnx-offline` (`bin/`, `../lib/`) resolve.
pub fn configure_sherpa_library_env(cmd: &mut Command, binary_path: &Path) {
    let Some(bin_dir) = binary_path.parent() else {
        return;
    };
    let mut dirs = vec![bin_dir.to_path_buf()];
    if let Some(parent) = bin_dir.parent() {
        let lib_dir = parent.join("lib");
        if lib_dir.is_dir() {
            dirs.push(lib_dir);
        }
    }

    let env_key = if cfg!(target_os = "macos") {
        "DYLD_LIBRARY_PATH"
    } else if cfg!(windows) {
        "PATH"
    } else {
        "LD_LIBRARY_PATH"
    };

    let mut all_paths = dirs;
    if let Some(existing) = env::var_os(env_key) {
        all_paths.extend(env::split_paths(&existing));
    }
    if let Ok(joined) = env::join_paths(all_paths) {
        cmd.env(env_key, joined);
    }
}

/// Parses one JSON object per WAV output line (`{"text":"..."}`) emitted on stdout by `sherpa-onnx-offline`.
pub fn parse_sherpa_stdout(stdout: &str) -> Result<Vec<String>, ServerError> {
    let mut results = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parsed: SherpaOutputLine = serde_json::from_str(trimmed)
            .map_err(|e| ServerError::Parse(format!("invalid sherpa-onnx output: {e}")))?;
        results.push(parsed.text.unwrap_or_default().trim().to_owned());
    }
    Ok(results)
}

fn build_sherpa_args(
    model: &SherpaModelKind,
    wav_paths: &[PathBuf],
    threads: usize,
) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = vec![
        "--decoding-method=greedy_search".into(),
        format!("--num-threads={}", threads.clamp(1, 8)).into(),
    ];
    match model {
        SherpaModelKind::GigaAmCtc {
            model_path,
            tokens_path,
        } => {
            args.push(format!("--nemo-ctc-model={}", model_path.display()).into());
            args.push(format!("--tokens={}", tokens_path.display()).into());
            args.push("--model-type=nemo_ctc".into());
        }
        SherpaModelKind::GigaAmRnnt {
            encoder_path,
            decoder_path,
            joiner_path,
            tokens_path,
        } => {
            args.push(format!("--encoder={}", encoder_path.display()).into());
            args.push(format!("--decoder={}", decoder_path.display()).into());
            args.push(format!("--joiner={}", joiner_path.display()).into());
            args.push(format!("--tokens={}", tokens_path.display()).into());
            args.push("--model-type=nemo_transducer".into());
        }
    }
    for wav_path in wav_paths {
        args.push(wav_path.as_os_str().to_os_string());
    }
    args
}

/// Runs a batch of 16 kHz mono WAV segments through `sherpa-onnx-offline`.
pub fn transcribe_wav_batch(
    binary_path: &Path,
    model: &SherpaModelKind,
    wav_chunks: &[Vec<u8>],
    threads: usize,
) -> Result<Vec<String>, ServerError> {
    if wav_chunks.is_empty() {
        return Ok(Vec::new());
    }

    let tmp = TempDirGuard::create()?;
    let mut wav_paths = Vec::with_capacity(wav_chunks.len());
    for (idx, bytes) in wav_chunks.iter().enumerate() {
        let path = tmp.path.join(format!("seg_{idx:04}.wav"));
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts
            .open(&path)
            .map_err(|e| ServerError::Spawn(e.to_string()))?;
        f.write_all(bytes)
            .map_err(|e| ServerError::Spawn(e.to_string()))?;
        wav_paths.push(path);
    }

    let mut cmd = Command::new(binary_path);
    configure_sherpa_library_env(&mut cmd, binary_path);
    cmd.args(build_sherpa_args(model, &wav_paths, threads));
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| ServerError::Spawn(format!("failed to launch sherpa-onnx-offline: {e}")))?;

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let stdout_reader = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut out) = stdout_pipe {
            let _ = out.read_to_end(&mut buf);
        }
        buf
    });
    let stderr_reader = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut err) = stderr_pipe {
            let _ = err.read_to_end(&mut buf);
        }
        buf
    });

    let timeout = Duration::from_secs((wav_chunks.len() as u64 * 15).clamp(120, 600));
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = stdout_reader.join();
                    let _ = stderr_reader.join();
                    return Err(ServerError::Spawn(format!(
                        "sherpa-onnx-offline timed out after {}s",
                        timeout.as_secs()
                    )));
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = stdout_reader.join();
                let _ = stderr_reader.join();
                return Err(ServerError::Spawn(format!(
                    "sherpa-onnx-offline wait failed: {err}"
                )));
            }
        }
    };

    let stdout_bytes = stdout_reader.join().unwrap_or_default();
    let stderr_bytes = stderr_reader.join().unwrap_or_default();

    if !status.success() {
        let stderr = String::from_utf8_lossy(&stderr_bytes);
        let tail: String = stderr
            .lines()
            .rev()
            .take(5)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" | ");
        return Err(ServerError::Spawn(format!(
            "sherpa-onnx-offline exited with {}: {}",
            status,
            tail.trim()
        )));
    }

    let stdout = String::from_utf8_lossy(&stdout_bytes);
    let parsed = parse_sherpa_stdout(&stdout)?;
    if parsed.len() != wav_chunks.len() {
        return Err(ServerError::Parse(format!(
            "sherpa-onnx-offline returned {} lines for {} audio chunks",
            parsed.len(),
            wav_chunks.len()
        )));
    }

    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_nemo_ctc_flag_for_gigaam_ctc() {
        let args = build_sherpa_args(
            &SherpaModelKind::GigaAmCtc {
                model_path: PathBuf::from("/m/model.int8.onnx"),
                tokens_path: PathBuf::from("/m/tokens.txt"),
            },
            &[PathBuf::from("/tmp/seg_0000.wav")],
            4,
        );
        let rendered: Vec<String> = args
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert!(rendered.contains(&"--model-type=nemo_ctc".to_owned()));
    }

    #[test]
    fn parses_sherpa_json_lines_and_ignores_blanks() {
        let out = "\n{\"text\": \" Привет, как дела с деплоем? \"}\n\n{\"text\": \"\"}\n{\"text\": \"Всё готово.\"}\n";
        let parsed = parse_sherpa_stdout(out).unwrap();
        assert_eq!(
            parsed,
            vec![
                "Привет, как дела с деплоем?".to_owned(),
                "".to_owned(),
                "Всё готово.".to_owned(),
            ]
        );
    }

    #[test]
    fn rejects_invalid_sherpa_stdout_json() {
        let err = parse_sherpa_stdout("not-json").unwrap_err();
        assert!(matches!(err, ServerError::Parse(_)));
    }

    #[cfg(unix)]
    #[test]
    fn temp_dir_guard_enforces_0700_and_removes_on_drop() {
        use std::os::unix::fs::PermissionsExt;
        let path = {
            let guard = TempDirGuard::create().unwrap();
            let meta = fs::symlink_metadata(&guard.path).unwrap();
            assert!(!meta.file_type().is_symlink());
            assert!(meta.file_type().is_dir());
            assert_eq!(meta.permissions().mode() & 0o777, 0o700);
            guard.path.clone()
        };
        assert!(!path.exists());
    }
}
