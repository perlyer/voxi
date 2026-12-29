use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use crate::process_utils::configure_sherpa_library_env;

const MAX_DIR_WALK_DEPTH: usize = 32;

pub fn path_size_bytes(path: &Path) -> u64 {
    path_size_bytes_bounded(path, 0)
}

fn path_size_bytes_bounded(path: &Path, depth: usize) -> u64 {
    if depth > MAX_DIR_WALK_DEPTH {
        return 0;
    }
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() {
        return 0;
    }
    if meta.is_file() {
        return meta.len();
    }
    if meta.is_dir() {
        let Ok(entries) = fs::read_dir(path) else {
            return 0;
        };
        return entries
            .flatten()
            .map(|entry| path_size_bytes_bounded(&entry.path(), depth + 1))
            .sum();
    }
    0
}

pub(super) fn collect_part_files(dir: &Path) -> Vec<PathBuf> {
    collect_part_files_bounded(dir, 0)
}

fn collect_part_files_bounded(dir: &Path, depth: usize) -> Vec<PathBuf> {
    let mut found = Vec::new();
    if depth > MAX_DIR_WALK_DEPTH {
        return found;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return found;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            if path.extension().and_then(|e| e.to_str()) == Some("downloading") {
                found.push(path);
            } else {
                found.extend(collect_part_files_bounded(&path, depth + 1));
            }
        } else if ft.is_file() && path.extension().and_then(|e| e.to_str()) == Some("part") {
            found.push(path);
        }
    }
    found
}

pub(super) fn server_binary_name() -> &'static str {
    if cfg!(windows) {
        "whisper-server.exe"
    } else {
        "whisper-server"
    }
}

pub(super) fn sherpa_binary_name() -> &'static str {
    if cfg!(windows) {
        "sherpa-onnx-offline.exe"
    } else {
        "sherpa-onnx-offline"
    }
}

pub(super) fn find_in_path_or_standard_dirs(binary_name: &str) -> Option<PathBuf> {
    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            if !dir.is_absolute() {
                continue;
            }
            let candidate = dir.join(binary_name);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }

    for dir in standard_platform_bin_dirs() {
        let candidate = dir.join(binary_name);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }

    None
}

fn standard_platform_bin_dirs() -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        vec![
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ]
    } else if cfg!(target_os = "linux") {
        let mut dirs = vec![PathBuf::from("/usr/local/bin"), PathBuf::from("/usr/bin")];
        if let Some(home) = env::var_os("HOME") {
            dirs.push(PathBuf::from(home).join(".local/bin"));
        }
        dirs
    } else {
        Vec::new()
    }
}

pub(super) fn missing_server_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "whisper-server not found. Install via Homebrew: `brew install whisper-cpp`, or specify its path in Settings."
    } else if cfg!(windows) {
        "whisper-server.exe not found. Click 'Download Whisper Engine' in Settings."
    } else {
        "whisper-server not found. Install whisper.cpp and ensure `whisper-server` is in PATH (or set its path in Settings)."
    }
}

pub(super) fn missing_sherpa_hint() -> &'static str {
    "sherpa-onnx-offline not found. Click 'Download sherpa-onnx' in Settings or specify its path."
}

fn run_command_output_with_timeout(
    mut cmd: Command,
    timeout: std::time::Duration,
) -> Result<(std::process::ExitStatus, Vec<u8>, Vec<u8>), String> {
    use std::io::Read;
    use std::process::Stdio;
    use std::time::Instant;

    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let stdout_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(pipe) = stdout_pipe {
            let _ = pipe.take(1024 * 1024).read_to_end(&mut buf);
        }
        buf
    });
    let stderr_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(pipe) = stderr_pipe {
            let _ = pipe.take(1024 * 1024).read_to_end(&mut buf);
        }
        buf
    });

    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let stdout = stdout_reader.join().unwrap_or_default();
                let stderr = stderr_reader.join().unwrap_or_default();
                return Ok((status, stdout, stderr));
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    drop(stdout_reader);
                    drop(stderr_reader);
                    return Err(format!("timed out after {}s", timeout.as_secs()));
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                drop(stdout_reader);
                drop(stderr_reader);
                return Err(err.to_string());
            }
        }
    }
}

pub(super) fn probe_server_help(path: &Path) -> Result<(), String> {
    let mut cmd = Command::new(path);
    cmd.arg("--help");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let (status, _stdout, stderr_bytes) =
        run_command_output_with_timeout(cmd, std::time::Duration::from_secs(5))?;
    if status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&stderr_bytes);
        let code = status
            .code()
            .map_or_else(|| "signal".to_owned(), |c| c.to_string());
        Err(format!("exit {code} {}", stderr.trim()))
    }
}

pub(super) fn probe_sherpa_help(path: &Path) -> Result<(), String> {
    let mut cmd = Command::new(path);
    configure_sherpa_library_env(&mut cmd, path);
    cmd.arg("--help");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let (status, stdout_bytes, stderr_bytes) =
        run_command_output_with_timeout(cmd, std::time::Duration::from_secs(5))?;
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&stdout_bytes),
        String::from_utf8_lossy(&stderr_bytes)
    );
    if status.success() || combined.contains("Usage:") {
        Ok(())
    } else {
        let code = status
            .code()
            .map_or_else(|| "signal".to_owned(), |c| c.to_string());
        Err(format!("exit {code} {}", combined.trim()))
    }
}

pub(super) fn is_executable(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && (meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

pub(super) fn find_file_recursive(dir: &Path, target_name: &str) -> Option<PathBuf> {
    find_file_recursive_bounded(dir, target_name, 0)
}

fn find_file_recursive_bounded(dir: &Path, target_name: &str, depth: usize) -> Option<PathBuf> {
    if depth > MAX_DIR_WALK_DEPTH {
        return None;
    }
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        if ft.is_dir() {
            if let Some(found) = find_file_recursive_bounded(&path, target_name, depth + 1) {
                return Some(found);
            }
        } else if ft.is_file()
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(target_name))
        {
            return Some(path);
        }
    }
    None
}
