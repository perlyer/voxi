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
    stdin_bytes: Option<Vec<u8>>,
    timeout: std::time::Duration,
) -> Option<Vec<u8>> {
    use std::io::{Read, Write};
    use std::time::Instant;

    let stdin_writer = child
        .stdin
        .take()
        .zip(stdin_bytes)
        .map(|(mut pipe, bytes)| {
            std::thread::spawn(move || {
                let _ = pipe.write_all(&bytes);
            })
        });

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
                if let Some(writer) = stdin_writer {
                    let _ = writer.join();
                }
                let bytes = reader.join().unwrap_or_default();
                return status.success().then_some(bytes);
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    // Detach reader/writer: a grandchild process may still hold pipes open.
                    drop(stdin_writer);
                    drop(reader);
                    return None;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                drop(stdin_writer);
                drop(reader);
                return None;
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn run_tesseract(image_bytes: &[u8], lang: &str) -> Option<String> {
    use std::process::{Command, Stdio};

    let child = Command::new("tesseract")
        .args(["stdin", "stdout", "-l", lang])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = wait_child_stdout_with_timeout(
        child,
        Some(image_bytes.to_vec()),
        std::time::Duration::from_secs(15),
    )?;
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
        let out = wait_child_stdout_with_timeout(fast, None, Duration::from_secs(2)).unwrap();
        assert_eq!(out, b"hello");

        let slow = Command::new("sh")
            .args(["-c", "exec sleep 10"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let started = Instant::now();
        // Large stdin payload (> OS pipe buffer) must not block the timeout enforcement.
        assert!(wait_child_stdout_with_timeout(
            slow,
            Some(vec![0xAB; 512 * 1024]),
            Duration::from_millis(120),
        )
        .is_none());
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
