use std::sync::{Arc, Mutex};

use crate::CaptureScope;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RawScreenFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub app_name: Option<String>,
    pub window_title: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CaptureFrameError {
    ExcludedApp,
    PermissionDenied,
    Unavailable(String),
}

pub trait ScreenFrameProvider: Send {
    fn capture(
        &mut self,
        scope: CaptureScope,
        max_dimension: u32,
        excluded_apps: &[String],
    ) -> Result<RawScreenFrame, CaptureFrameError>;
}

#[derive(Default)]
pub struct PlatformScreenProvider;

impl ScreenFrameProvider for PlatformScreenProvider {
    fn capture(
        &mut self,
        scope: CaptureScope,
        max_dimension: u32,
        excluded_apps: &[String],
    ) -> Result<RawScreenFrame, CaptureFrameError> {
        platform_capture(scope, max_dimension, excluded_apps)
    }
}

#[cfg(target_os = "macos")]
fn platform_capture(
    scope: CaptureScope,
    max_dimension: u32,
    excluded_apps: &[String],
) -> Result<RawScreenFrame, CaptureFrameError> {
    use voxi_capture_macos::{capture_screen_frame, NativeScreenError};

    let active_window = matches!(scope, CaptureScope::ActiveWindow);
    match capture_screen_frame(active_window, max_dimension, excluded_apps) {
        Ok(frame) => Ok(RawScreenFrame {
            width: frame.width,
            height: frame.height,
            rgba: frame.rgba,
            app_name: frame.app_name,
            window_title: frame.window_title,
        }),
        Err(NativeScreenError::ExcludedApp) => Err(CaptureFrameError::ExcludedApp),
        Err(NativeScreenError::PermissionDenied) => Err(CaptureFrameError::PermissionDenied),
        Err(NativeScreenError::Unavailable(msg)) => Err(CaptureFrameError::Unavailable(msg)),
    }
}

#[cfg(windows)]
fn platform_capture(
    scope: CaptureScope,
    max_dimension: u32,
    excluded_apps: &[String],
) -> Result<RawScreenFrame, CaptureFrameError> {
    windows_capture::capture_gdi(scope, max_dimension, excluded_apps)
}

#[cfg(target_os = "linux")]
fn platform_capture(
    _scope: CaptureScope,
    max_dimension: u32,
    excluded_apps: &[String],
) -> Result<RawScreenFrame, CaptureFrameError> {
    linux_capture::capture_cli(max_dimension, excluded_apps)
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
fn platform_capture(
    _scope: CaptureScope,
    _max_dimension: u32,
    _excluded_apps: &[String],
) -> Result<RawScreenFrame, CaptureFrameError> {
    Err(CaptureFrameError::Unavailable(
        "Screen capture is not supported on this platform".to_owned(),
    ))
}

#[cfg(any(windows, target_os = "linux", test))]
fn matches_exclusion_pattern(
    app_name: Option<&str>,
    title: Option<&str>,
    excluded: &[String],
) -> bool {
    let title_lower = title.map(|s| s.to_lowercase()).unwrap_or_default();
    if !title_lower.is_empty()
        && (title_lower.contains("inprivate")
            || title_lower.contains("incognito")
            || title_lower.contains("private browsing")
            || title_lower.contains("приватный просмотр")
            || title_lower.contains("инкогнито"))
    {
        return true;
    }
    let app_lower = app_name.map(|s| s.to_lowercase()).unwrap_or_default();
    for pat in excluded {
        let p = pat.trim().to_lowercase();
        if p.is_empty() {
            continue;
        }
        if (!app_lower.is_empty() && app_lower.contains(&p))
            || (!title_lower.is_empty() && title_lower.contains(&p))
        {
            return true;
        }
    }
    false
}

#[cfg(any(windows, target_os = "linux"))]
fn downscale_rgba_if_needed(rgba: image::RgbaImage, max_dimension: u32) -> (u32, u32, Vec<u8>) {
    let (w, h) = rgba.dimensions();
    let cap = max_dimension.max(64);
    let longest = w.max(h);
    if longest <= cap {
        return (w, h, rgba.into_raw());
    }
    let scale = f64::from(cap) / f64::from(longest);
    let nw = ((f64::from(w) * scale).round() as u32).max(1);
    let nh = ((f64::from(h) * scale).round() as u32).max(1);
    let resized = image::imageops::resize(&rgba, nw, nh, image::imageops::FilterType::Triangle);
    (nw, nh, resized.into_raw())
}

#[cfg(windows)]
mod windows_capture {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::Path};

    use windows_sys::Win32::{
        Foundation::{HWND, RECT},
        Graphics::Gdi::{
            BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
            GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
            DIB_RGB_COLORS, RGBQUAD, SRCCOPY,
        },
        System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
        },
        UI::WindowsAndMessaging::{
            GetDesktopWindow, GetForegroundWindow, GetSystemMetrics, GetWindowRect,
            GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, SM_CXSCREEN,
            SM_CYSCREEN,
        },
    };

    use super::*;

    fn read_window_title(hwnd: HWND) -> Option<String> {
        let len = unsafe { GetWindowTextLengthW(hwnd) };
        if len <= 0 {
            return None;
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let written = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if written <= 0 {
            return None;
        }
        Some(
            OsString::from_wide(&buf[..written as usize])
                .to_string_lossy()
                .into_owned(),
        )
    }

    fn read_process_name(hwnd: HWND) -> Option<String> {
        let mut pid: u32 = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == 0 {
            return None;
        }
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle == 0 {
            return None;
        }
        let mut buf = vec![0u16; 512];
        let mut size = buf.len() as u32;
        let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size) };
        unsafe { windows_sys::Win32::Foundation::CloseHandle(handle) };
        if ok == 0 || size == 0 {
            return None;
        }
        let full = OsString::from_wide(&buf[..size as usize])
            .to_string_lossy()
            .into_owned();
        Path::new(&full)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
    }

    pub fn capture_gdi(
        scope: CaptureScope,
        max_dimension: u32,
        excluded_apps: &[String],
    ) -> Result<RawScreenFrame, CaptureFrameError> {
        let fg = unsafe { GetForegroundWindow() };
        let mut app_name = if fg != 0 { read_process_name(fg) } else { None };
        let mut window_title = if fg != 0 { read_window_title(fg) } else { None };

        let fg_is_voxi = app_name
            .as_deref()
            .map(|s| s.to_lowercase().contains("voxi"))
            .unwrap_or(false);
        if fg_is_voxi {
            if matches_exclusion_pattern(Some("Voxi"), window_title.as_deref(), excluded_apps) {
                return Err(CaptureFrameError::ExcludedApp);
            }
            app_name = None;
            window_title = None;
        } else if matches_exclusion_pattern(
            app_name.as_deref(),
            window_title.as_deref(),
            excluded_apps,
        ) {
            return Err(CaptureFrameError::ExcludedApp);
        }

        let (x, y, width, height) =
            if !fg_is_voxi && matches!(scope, CaptureScope::ActiveWindow) && fg != 0 {
                let mut rect = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                if unsafe { GetWindowRect(fg, &mut rect) } != 0
                    && rect.right - rect.left >= 40
                    && rect.bottom - rect.top >= 40
                {
                    (
                        rect.left,
                        rect.top,
                        rect.right - rect.left,
                        rect.bottom - rect.top,
                    )
                } else {
                    (0, 0, unsafe { GetSystemMetrics(SM_CXSCREEN) }, unsafe {
                        GetSystemMetrics(SM_CYSCREEN)
                    })
                }
            } else {
                (0, 0, unsafe { GetSystemMetrics(SM_CXSCREEN) }, unsafe {
                    GetSystemMetrics(SM_CYSCREEN)
                })
            };

        const MAX_GDI_DIM: i32 = 16_384;
        const MAX_GDI_BYTES: usize = 256 * 1024 * 1024;
        if width <= 0 || height <= 0 || width > MAX_GDI_DIM || height > MAX_GDI_DIM {
            return Err(CaptureFrameError::Unavailable(
                "No valid active desktop bounds available".to_owned(),
            ));
        }
        let Some(buf_len) = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .filter(|&n| n <= MAX_GDI_BYTES)
        else {
            return Err(CaptureFrameError::Unavailable(
                "Desktop capture dimensions exceed buffer limit".to_owned(),
            ));
        };

        let desktop = unsafe { GetDesktopWindow() };
        let hdc_screen = unsafe { GetDC(desktop) };
        if hdc_screen == 0 {
            return Err(CaptureFrameError::Unavailable("GetDC failed".to_owned()));
        }
        let hdc_mem = unsafe { CreateCompatibleDC(hdc_screen) };
        let hbmp = unsafe { CreateCompatibleBitmap(hdc_screen, width, height) };
        if hdc_mem == 0 || hbmp == 0 {
            if hbmp != 0 {
                unsafe { DeleteObject(hbmp) };
            }
            if hdc_mem != 0 {
                unsafe { DeleteDC(hdc_mem) };
            }
            unsafe { ReleaseDC(desktop, hdc_screen) };
            return Err(CaptureFrameError::Unavailable(
                "CreateCompatibleBitmap failed".to_owned(),
            ));
        }

        let old = unsafe { SelectObject(hdc_mem, hbmp) };
        let blt_ok = unsafe { BitBlt(hdc_mem, 0, 0, width, height, hdc_screen, x, y, SRCCOPY) };
        // Deselect bitmap from memory DC BEFORE GetDIBits per Microsoft's GDI contract.
        unsafe { SelectObject(hdc_mem, old) };
        let mut bgra = vec![0u8; buf_len];
        let mut dib_ok = 0;
        if blt_ok != 0 {
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [RGBQUAD {
                    rgbBlue: 0,
                    rgbGreen: 0,
                    rgbRed: 0,
                    rgbReserved: 0,
                }],
            };
            dib_ok = unsafe {
                GetDIBits(
                    hdc_mem,
                    hbmp,
                    0,
                    height as u32,
                    bgra.as_mut_ptr().cast(),
                    &mut bmi,
                    DIB_RGB_COLORS,
                )
            };
        }
        unsafe {
            DeleteObject(hbmp);
            DeleteDC(hdc_mem);
            ReleaseDC(desktop, hdc_screen);
        }
        if blt_ok == 0 {
            return Err(CaptureFrameError::Unavailable("BitBlt failed".to_owned()));
        }
        if dib_ok == 0 {
            return Err(CaptureFrameError::Unavailable(
                "Windows GetDIBits failed".to_owned(),
            ));
        }

        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2);
            px[3] = 255;
        }
        let img = image::RgbaImage::from_raw(width as u32, height as u32, bgra)
            .ok_or_else(|| CaptureFrameError::Unavailable("Invalid GDI buffer".to_owned()))?;
        let (out_w, out_h, rgba) = downscale_rgba_if_needed(img, max_dimension);
        Ok(RawScreenFrame {
            width: out_w,
            height: out_h,
            rgba,
            app_name,
            window_title,
        })
    }
}

#[cfg(any(target_os = "linux", all(unix, test)))]
struct PrivateTempDir(std::path::PathBuf);

#[cfg(any(target_os = "linux", all(unix, test)))]
impl PrivateTempDir {
    fn create(prefix: &str) -> std::io::Result<Self> {
        use std::os::unix::fs::DirBuilderExt;
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::time::{SystemTime, UNIX_EPOCH};

        static SEQ: AtomicU64 = AtomicU64::new(1);
        let base = std::env::temp_dir();
        let pid = std::process::id();
        for _ in 0..32 {
            let seq = SEQ.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let candidate = base.join(format!("{prefix}-{pid}-{nanos:x}-{seq}"));
            match std::fs::DirBuilder::new().mode(0o700).create(&candidate) {
                Ok(()) => return Ok(Self(candidate)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "Failed to create private temporary directory",
        ))
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

#[cfg(any(target_os = "linux", all(unix, test)))]
impl Drop for PrivateTempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(target_os = "linux")]
mod linux_capture {
    use std::process::{Command, Stdio};

    use super::*;

    fn parse_xprop_wm_class(raw: &str) -> Option<String> {
        let after_eq = raw.split_once('=')?.1;
        let quoted: Vec<&str> = after_eq.split('"').skip(1).step_by(2).collect();
        quoted
            .last()
            .or_else(|| quoted.first())
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    }

    fn active_window_meta() -> (Option<String>, Option<String>) {
        let win_id = Command::new("xdotool")
            .arg("getactivewindow")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .filter(|s| !s.is_empty());

        let Some(win_id) = win_id else {
            return (None, None);
        };

        let title = Command::new("xdotool")
            .args(["getwindowname", &win_id])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .filter(|s| !s.is_empty());

        let app_from_pid = Command::new("xdotool")
            .args(["getwindowpid", &win_id])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .trim()
                    .parse::<u32>()
                    .ok()
            })
            .and_then(|pid| std::fs::read_to_string(format!("/proc/{pid}/comm")).ok())
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());

        let app_name = app_from_pid.or_else(|| {
            Command::new("xprop")
                .args(["-id", &win_id, "WM_CLASS"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| parse_xprop_wm_class(&String::from_utf8_lossy(&o.stdout)))
        });

        (app_name, title)
    }

    pub fn capture_cli(
        max_dimension: u32,
        excluded_apps: &[String],
    ) -> Result<RawScreenFrame, CaptureFrameError> {
        let (app_name, window_title) = active_window_meta();
        if !excluded_apps.is_empty() && app_name.is_none() && window_title.is_none() {
            // Fail closed when privacy exclusions are configured but active window metadata
            // cannot be inspected (e.g. Wayland without portal metadata or missing xdotool).
            return Err(CaptureFrameError::ExcludedApp);
        }
        if matches_exclusion_pattern(app_name.as_deref(), window_title.as_deref(), excluded_apps) {
            return Err(CaptureFrameError::ExcludedApp);
        }

        let tmp_dir = PrivateTempDir::create("voxi-snap").map_err(|e| {
            CaptureFrameError::Unavailable(format!("Create private screenshot temp dir: {e}"))
        })?;
        let tmp = tmp_dir.path().join("snap.png");
        let path_str = tmp.to_string_lossy().into_owned();
        let candidates: &[(&str, &[&str])] = &[
            ("grim", &[path_str.as_str()]),
            ("gnome-screenshot", &["-f", path_str.as_str()]),
            ("spectacle", &["-b", "-n", "-o", path_str.as_str()]),
            ("scrot", &["-o", path_str.as_str()]),
            ("import", &["-window", "root", path_str.as_str()]),
        ];

        let mut captured = false;
        for (bin, args) in candidates {
            let _ = std::fs::remove_file(&tmp);
            if let Ok(status) = Command::new(bin)
                .args(*args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
            {
                if status.success()
                    && std::fs::symlink_metadata(&tmp)
                        .map(|m| !m.file_type().is_symlink() && m.file_type().is_file())
                        .unwrap_or(false)
                {
                    captured = true;
                    break;
                }
            }
        }
        if !captured {
            return Err(CaptureFrameError::Unavailable(
                "No Linux screenshot utility found (install grim, gnome-screenshot, spectacle, or scrot)".to_owned(),
            ));
        }

        let bytes = std::fs::read(&tmp)
            .map_err(|e| CaptureFrameError::Unavailable(format!("Read temp screenshot: {e}")))?;
        let dyn_img = image::load_from_memory(&bytes)
            .map_err(|e| CaptureFrameError::Unavailable(format!("Decode screenshot: {e}")))?;
        let (w, h, rgba) = downscale_rgba_if_needed(dyn_img.to_rgba8(), max_dimension);
        Ok(RawScreenFrame {
            width: w,
            height: h,
            rgba,
            app_name,
            window_title,
        })
    }
}

/// Deterministic mock frame provider for unit and integration tests.
#[derive(Clone)]
pub struct MockScreenProvider {
    frames: Arc<Mutex<Vec<Result<RawScreenFrame, CaptureFrameError>>>>,
    cursor: Arc<Mutex<usize>>,
}

impl MockScreenProvider {
    pub fn from_results(results: Vec<Result<RawScreenFrame, CaptureFrameError>>) -> Self {
        Self {
            frames: Arc::new(Mutex::new(results)),
            cursor: Arc::new(Mutex::new(0)),
        }
    }

    pub fn solid(
        width: u32,
        height: u32,
        color: [u8; 4],
        app: &str,
        title: &str,
    ) -> RawScreenFrame {
        let mut rgba = vec![0u8; (width * height * 4) as usize];
        for px in rgba.chunks_exact_mut(4) {
            px.copy_from_slice(&color);
        }
        RawScreenFrame {
            width,
            height,
            rgba,
            app_name: Some(app.to_owned()),
            window_title: Some(title.to_owned()),
        }
    }
}

impl ScreenFrameProvider for MockScreenProvider {
    fn capture(
        &mut self,
        _scope: CaptureScope,
        _max_dimension: u32,
        _excluded_apps: &[String],
    ) -> Result<RawScreenFrame, CaptureFrameError> {
        let frames = self.frames.lock().unwrap();
        if frames.is_empty() {
            return Err(CaptureFrameError::Unavailable("No mock frames".to_owned()));
        }
        let mut idx = self.cursor.lock().unwrap();
        let pos = (*idx).min(frames.len() - 1);
        *idx += 1;
        frames[pos].clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_exclusion_pattern_checks_both_app_and_window_title() {
        let excluded = vec![
            "1Password".to_owned(),
            "KeePassXC".to_owned(),
            "Voxi".to_owned(),
        ];
        // App name absent (e.g. elevated Windows process or Linux fallback): window title still blocks.
        assert!(matches_exclusion_pattern(
            None,
            Some("Vault — 1Password"),
            &excluded
        ));
        assert!(matches_exclusion_pattern(
            Some("keepassxc"),
            Some("Database.kdbx"),
            &excluded
        ));
        assert!(matches_exclusion_pattern(Some("Voxi"), None, &excluded));
        // Private/incognito titles blocked even with empty excluded list.
        assert!(matches_exclusion_pattern(
            Some("Firefox"),
            Some("New Tab — Private Browsing"),
            &[]
        ));
        assert!(matches_exclusion_pattern(
            Some("Chrome"),
            Some("Новая вкладка — Инкогнито"),
            &[]
        ));
        assert!(!matches_exclusion_pattern(
            Some("Figma"),
            Some("Design System"),
            &excluded
        ));
    }

    #[cfg(unix)]
    #[test]
    fn private_temp_dir_has_0700_permissions_and_cleans_up_on_drop() {
        use std::os::unix::fs::PermissionsExt;
        let path = {
            let dir = PrivateTempDir::create("voxi-snap-test").unwrap();
            let meta = std::fs::symlink_metadata(dir.path()).unwrap();
            assert!(!meta.file_type().is_symlink());
            assert!(meta.file_type().is_dir());
            assert_eq!(meta.permissions().mode() & 0o777, 0o700);
            dir.path().to_path_buf()
        };
        assert!(!path.exists());
    }
}
