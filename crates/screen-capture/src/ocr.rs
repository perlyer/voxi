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
    let output = child.wait_with_output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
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

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn platform_ocr(_image_bytes: &[u8]) -> Result<Option<String>, String> {
    Ok(None)
}
