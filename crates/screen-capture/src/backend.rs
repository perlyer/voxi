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

#[cfg(any(windows, target_os = "linux"))]
fn matches_exclusion_pattern(
    app_name: Option<&str>,
    title: Option<&str>,
    excluded: &[String],
) -> bool {
    if let Some(t) = title {
        let lower = t.to_lowercase();
        if lower.contains("inprivate")
            || lower.contains("incognito")
            || lower.contains("private browsing")
            || lower.contains("приватный просмотр")
            || lower.contains("инкогнито")
        {
            return true;
        }
    }
    let app_lower = app_name.map(|s| s.to_lowercase()).unwrap_or_default();
    for pat in excluded {
        let p = pat.trim().to_lowercase();
        if !p.is_empty() && !app_lower.is_empty() && app_lower.contains(&p) {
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

        if width <= 0 || height <= 0 {
            return Err(CaptureFrameError::Unavailable(
                "No active desktop bounds available".to_owned(),
            ));
        }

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
        let mut bgra = vec![0u8; (width as usize) * (height as usize) * 4];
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
            let dib_ok = unsafe {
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
            if dib_ok == 0 {
                unsafe {
                    SelectObject(hdc_mem, old);
                    DeleteObject(hbmp);
                    DeleteDC(hdc_mem);
                    ReleaseDC(desktop, hdc_screen);
                }
                return Err(CaptureFrameError::Unavailable(
                    "Windows GetDIBits failed".to_owned(),
                ));
            }
        }
        unsafe {
            SelectObject(hdc_mem, old);
            DeleteObject(hbmp);
            DeleteDC(hdc_mem);
            ReleaseDC(desktop, hdc_screen);
        }
        if blt_ok == 0 {
            return Err(CaptureFrameError::Unavailable("BitBlt failed".to_owned()));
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

#[cfg(target_os = "linux")]
mod linux_capture {
    use std::{
        process::{Command, Stdio},
        sync::atomic::{AtomicU64, Ordering},
    };

    static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

    use super::*;

    fn active_window_meta() -> (Option<String>, Option<String>) {
        if let Ok(out) = Command::new("xdotool")
            .args(["getactivewindow", "getwindowname"])
            .output()
        {
            if out.status.success() {
                let title = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                if !title.is_empty() {
                    return (None, Some(title));
                }
            }
        }
        (None, None)
    }

    pub fn capture_cli(
        max_dimension: u32,
        excluded_apps: &[String],
    ) -> Result<RawScreenFrame, CaptureFrameError> {
        let (app_name, window_title) = active_window_meta();
        if matches_exclusion_pattern(app_name.as_deref(), window_title.as_deref(), excluded_apps) {
            return Err(CaptureFrameError::ExcludedApp);
        }

        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = std::env::temp_dir().join(format!("voxi-snap-{}-{seq}.png", std::process::id()));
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
                if status.success() && tmp.is_file() {
                    captured = true;
                    break;
                }
            }
        }
        if !captured {
            let _ = std::fs::remove_file(&tmp);
            return Err(CaptureFrameError::Unavailable(
                "No Linux screenshot utility found (install grim, gnome-screenshot, spectacle, or scrot)".to_owned(),
            ));
        }

        let bytes = std::fs::read(&tmp)
            .map_err(|e| CaptureFrameError::Unavailable(format!("Read temp screenshot: {e}")));
        let _ = std::fs::remove_file(&tmp);
        let bytes = bytes?;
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
