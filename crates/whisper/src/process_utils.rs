use std::{
    env,
    fs::{self, OpenOptions},
    io::{Read, Seek, SeekFrom},
    net::TcpListener,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

const LOG_TAIL_MAX_BYTES: u64 = 16 * 1024;
static LOG_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

pub(crate) fn create_private_log_dir() -> std::io::Result<PathBuf> {
    let base = std::env::temp_dir();
    let pid = std::process::id();
    for _ in 0..32 {
        let seq = LOG_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let candidate = base.join(format!("voxi-whisper-{pid}-{nanos:x}-{seq}"));
        let mut builder = fs::DirBuilder::new();
        builder.recursive(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "failed to create private whisper-server log directory",
    ))
}

pub(crate) fn create_private_log_file(dir: &Path) -> std::io::Result<(PathBuf, fs::File)> {
    let path = dir.join("whisper-server.log");
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts.open(&path)?;
    Ok((path, file))
}

/// Reads up to the last 16 KiB of `path` and joins the last 3 non-empty lines with ` | `.
pub fn read_log_tail(path: &Path, max_chars: Option<usize>) -> String {
    let Ok(mut file) = fs::File::open(path) else {
        return String::new();
    };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    if len > LOG_TAIL_MAX_BYTES {
        let _ = file.seek(SeekFrom::Start(len - LOG_TAIL_MAX_BYTES));
    }
    let mut raw = Vec::new();
    if file.take(LOG_TAIL_MAX_BYTES).read_to_end(&mut raw).is_err() {
        return String::new();
    }
    let joined = String::from_utf8_lossy(&raw)
        .lines()
        .rev()
        .filter(|l| !l.trim().is_empty())
        .take(3)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(" | ");
    match max_chars {
        Some(limit) => joined.chars().take(limit).collect(),
        None => joined,
    }
}

/// Binds an ephemeral loopback port and returns the assigned port number.
pub fn pick_free_port() -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    Ok(listener.local_addr()?.port())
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
