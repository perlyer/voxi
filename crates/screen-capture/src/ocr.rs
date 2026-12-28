pub fn recognize_text_from_jpeg(image_bytes: &[u8]) -> Result<Option<String>, String> {
    if image_bytes.is_empty() {
        return Ok(None);
    }
    platform_ocr(image_bytes)
}

#[cfg(target_os = "macos")]
fn platform_ocr(image_bytes: &[u8]) -> Result<Option<String>, String> {
    let text = voxi_capture_macos::recognize_text_jpeg(image_bytes)?;
    let trimmed = text.trim().to_owned();
    if trimmed.is_empty() {
        Ok(None)
    } else {
        Ok(Some(trimmed))
    }
}

#[cfg(any(target_os = "linux", all(test, unix)))]
fn wait_child_stdout_with_timeout(
    mut child: std::process::Child,
    timeout: std::time::Duration,
) -> Option<Vec<u8>> {
    use std::io::Read;
    use std::time::Instant;

    let stdout_pipe = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout_pipe.take(4 * 1024 * 1024).read_to_end(&mut buf);
        buf
    });

    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let bytes = reader.join().unwrap_or_default();
                return status.success().then_some(bytes);
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    // Detach reader: a grandchild process may still hold stdout open.
                    drop(reader);
                    return None;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                drop(reader);
                return None;
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn run_tesseract(image_bytes: &[u8], lang: &str) -> Option<String> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut child = Command::new("tesseract")
        .args(["stdin", "stdout", "-l", lang])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(image_bytes);
    }
    let stdout = wait_child_stdout_with_timeout(child, std::time::Duration::from_secs(15))?;
    Some(String::from_utf8_lossy(&stdout).trim().to_owned())
}

#[cfg(target_os = "linux")]
fn platform_ocr(image_bytes: &[u8]) -> Result<Option<String>, String> {
    let text = run_tesseract(image_bytes, "rus+eng")
        .or_else(|| run_tesseract(image_bytes, "eng"))
        .unwrap_or_default();
    if text.is_empty() {
        Ok(None)
    } else {
        Ok(Some(text))
    }
}

#[cfg(windows)]
fn platform_ocr(_image_bytes: &[u8]) -> Result<Option<String>, String> {
    // Graceful no-op fallback when WinRT OCR isn't invoked out-of-process.
    Ok(None)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn platform_ocr(_image_bytes: &[u8]) -> Result<Option<String>, String> {
    Ok(None)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    #[test]
    fn wait_child_stdout_with_timeout_returns_output_and_kills_slow_child() {
        let fast = Command::new("sh")
            .args(["-c", "printf hello"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let out = wait_child_stdout_with_timeout(fast, Duration::from_secs(2)).unwrap();
        assert_eq!(out, b"hello");

        let slow = Command::new("sh")
            .args(["-c", "exec sleep 10"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let started = Instant::now();
        assert!(wait_child_stdout_with_timeout(slow, Duration::from_millis(120)).is_none());
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
