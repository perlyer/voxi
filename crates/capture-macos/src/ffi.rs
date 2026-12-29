use std::ffi::c_void;

#[repr(C)]
#[allow(dead_code)]
pub(crate) struct NativeSession {
    _private: [u8; 0],
}
pub(crate) type PcmCallback = unsafe extern "C" fn(*mut c_void, u32, *const f32, u32, u64, u64);
pub(crate) type EventCallback = unsafe extern "C" fn(*mut c_void, u32, u32, u64, u32, u32, u64);

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
extern "C" {
    fn voxi_capture_create(
        context: *mut c_void,
        event_callback: EventCallback,
        pcm_callback: PcmCallback,
    ) -> *mut NativeSession;
    fn voxi_capture_set_microphone(
        session: *mut NativeSession,
        microphone_uid: *const std::ffi::c_char,
    );
    fn voxi_capture_start(session: *mut NativeSession) -> i32;
    fn voxi_capture_stop(session: *mut NativeSession) -> i32;
    fn voxi_capture_destroy(session: *mut NativeSession);
    fn voxi_screen_capture_frame(
        scope_active_window: i32,
        max_dimension: u32,
        excluded_apps: *const std::ffi::c_char,
        out_rgba: *mut *mut u8,
        out_len: *mut usize,
        out_width: *mut u32,
        out_height: *mut u32,
        out_app_name: *mut *mut std::ffi::c_char,
        out_window_title: *mut *mut std::ffi::c_char,
    ) -> i32;
    fn voxi_screen_free_frame(
        rgba: *mut u8,
        app_name: *mut std::ffi::c_char,
        window_title: *mut std::ffi::c_char,
    );
    fn voxi_screen_ocr_image(
        image_bytes: *const u8,
        image_len: usize,
        out_text: *mut *mut std::ffi::c_char,
    ) -> i32;
    fn voxi_screen_free_text(text: *mut std::ffi::c_char);
    fn voxi_apple_intelligence_available() -> i32;
    fn voxi_apple_intelligence_generate(
        system_prompt: *const std::ffi::c_char,
        user_prompt: *const std::ffi::c_char,
        out_text: *mut *mut std::ffi::c_char,
        out_error: *mut *mut std::ffi::c_char,
    ) -> i32;
    fn voxi_apple_intelligence_free(ptr: *mut std::ffi::c_char);
    fn voxi_calendar_fetch_events(
        from_ms: i64,
        to_ms: i64,
        request_access: i32,
        out_json: *mut *mut std::ffi::c_char,
        out_error: *mut *mut std::ffi::c_char,
    ) -> i32;
    fn voxi_calendar_free(ptr: *mut std::ffi::c_char);
    fn voxi_send_notification(title: *const std::ffi::c_char, body: *const std::ffi::c_char)
        -> i32;
    fn voxi_mic_create(
        context: *mut c_void,
        pcm_callback: unsafe extern "C" fn(*mut c_void, *const f32, u32, u32),
    ) -> *mut NativeSession;
    fn voxi_mic_set_microphone(
        session: *mut NativeSession,
        microphone_uid: *const std::ffi::c_char,
    );
    fn voxi_mic_start(session: *mut NativeSession) -> i32;
    fn voxi_mic_stop(session: *mut NativeSession) -> i32;
    fn voxi_mic_destroy(session: *mut NativeSession);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
struct MicCallbackState {
    sink: std::sync::Arc<dyn voxi_capture_api::CaptureSink>,
    last_rate: std::sync::atomic::AtomicU32,
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
unsafe extern "C" fn mic_pcm_trampoline(
    context: *mut c_void,
    samples_ptr: *const f32,
    sample_count: u32,
    sample_rate: u32,
) {
    if context.is_null() || samples_ptr.is_null() || sample_count == 0 {
        return;
    }
    let state = unsafe { &*(context as *const MicCallbackState) };
    let prev_rate = state
        .last_rate
        .swap(sample_rate, std::sync::atomic::Ordering::AcqRel);
    if prev_rate != sample_rate && sample_rate > 0 {
        state
            .sink
            .push_event(voxi_capture_api::CaptureEvent::FormatChanged {
                role: voxi_domain::TrackRole::Microphone,
                sample_rate,
                channels: 1,
            });
    }
    let slice = unsafe { std::slice::from_raw_parts(samples_ptr, sample_count as usize) };
    state.sink.push_pcm(voxi_capture_api::PcmFrame {
        role: voxi_domain::TrackRole::Microphone,
        timestamp_ns: voxi_domain::TimestampNs(0),
        samples: slice.to_vec(),
    });
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub struct MacOsMicCapture {
    handle: *mut NativeSession,
    state: Option<std::ptr::NonNull<MicCallbackState>>,
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
unsafe impl Send for MacOsMicCapture {}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
impl Default for MacOsMicCapture {
    fn default() -> Self {
        Self {
            handle: std::ptr::null_mut(),
            state: None,
        }
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
impl MacOsMicCapture {
    pub fn start(
        &mut self,
        preferred_mic: Option<&str>,
        sink: std::sync::Arc<dyn voxi_capture_api::CaptureSink>,
    ) -> Result<(), voxi_capture_api::CaptureError> {
        let _ = self.stop();
        let boxed = Box::new(MicCallbackState {
            sink,
            last_rate: std::sync::atomic::AtomicU32::new(0),
        });
        let state_ptr = std::ptr::NonNull::from(Box::leak(boxed));
        let handle = unsafe { voxi_mic_create(state_ptr.as_ptr().cast(), mic_pcm_trampoline) };
        if handle.is_null() {
            let _ = unsafe { Box::from_raw(state_ptr.as_ptr()) };
            return Err(voxi_capture_api::CaptureError::NativeFailure(1));
        }
        if let Some(id) = preferred_mic.map(str::trim).filter(|s| !s.is_empty()) {
            if let Ok(c_id) = std::ffi::CString::new(id) {
                unsafe { voxi_mic_set_microphone(handle, c_id.as_ptr()) };
            }
        } else {
            unsafe { voxi_mic_set_microphone(handle, std::ptr::null()) };
        }
        let status = unsafe { voxi_mic_start(handle) };
        if status != 0 {
            let _ = unsafe { voxi_mic_stop(handle) };
            unsafe { voxi_mic_destroy(handle) };
            let _ = unsafe { Box::from_raw(state_ptr.as_ptr()) };
            return Err(voxi_capture_api::CaptureError::NativeFailure(
                status.unsigned_abs(),
            ));
        }
        self.handle = handle;
        self.state = Some(state_ptr);
        Ok(())
    }

    pub fn stop(&mut self) -> Result<(), voxi_capture_api::CaptureError> {
        if !self.handle.is_null() {
            let _ = unsafe { voxi_mic_stop(self.handle) };
            unsafe { voxi_mic_destroy(self.handle) };
            self.handle = std::ptr::null_mut();
        }
        if let Some(state_ptr) = self.state.take() {
            let _ = unsafe { Box::from_raw(state_ptr.as_ptr()) };
        }
        Ok(())
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
impl Drop for MacOsMicCapture {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CapturedRgbaFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub app_name: Option<String>,
    pub window_title: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NativeScreenError {
    ExcludedApp,
    PermissionDenied,
    Unavailable(String),
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub fn capture_screen_frame(
    scope_active_window: bool,
    max_dimension: u32,
    excluded_apps: &[String],
) -> Result<CapturedRgbaFrame, NativeScreenError> {
    use std::ffi::{CStr, CString};

    let joined = excluded_apps.join("\n");
    let c_excluded = CString::new(joined)
        .map_err(|e| NativeScreenError::Unavailable(format!("invalid exclusion pattern: {e}")))?;

    let mut rgba_ptr: *mut u8 = std::ptr::null_mut();
    let mut len: usize = 0;
    let mut width: u32 = 0;
    let mut height: u32 = 0;
    let mut app_ptr: *mut std::ffi::c_char = std::ptr::null_mut();
    let mut title_ptr: *mut std::ffi::c_char = std::ptr::null_mut();

    let rc = unsafe {
        voxi_screen_capture_frame(
            i32::from(scope_active_window),
            max_dimension,
            c_excluded.as_ptr(),
            &mut rgba_ptr,
            &mut len,
            &mut width,
            &mut height,
            &mut app_ptr,
            &mut title_ptr,
        )
    };

    let app_name = if app_ptr.is_null() {
        None
    } else {
        Some(
            unsafe { CStr::from_ptr(app_ptr) }
                .to_string_lossy()
                .into_owned(),
        )
    };
    let window_title = if title_ptr.is_null() {
        None
    } else {
        Some(
            unsafe { CStr::from_ptr(title_ptr) }
                .to_string_lossy()
                .into_owned(),
        )
    };

    if rc == 0 && !rgba_ptr.is_null() && len > 0 {
        let rgba = unsafe { std::slice::from_raw_parts(rgba_ptr, len) }.to_vec();
        unsafe { voxi_screen_free_frame(rgba_ptr, app_ptr, title_ptr) };
        Ok(CapturedRgbaFrame {
            width,
            height,
            rgba,
            app_name,
            window_title,
        })
    } else {
        unsafe { voxi_screen_free_frame(rgba_ptr, app_ptr, title_ptr) };
        match rc {
            2 => Err(NativeScreenError::ExcludedApp),
            -2 => Err(NativeScreenError::PermissionDenied),
            _ => Err(NativeScreenError::Unavailable(format!(
                "ScreenCaptureKit screenshot failed (code {rc})"
            ))),
        }
    }
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub fn capture_screen_frame(
    _scope_active_window: bool,
    _max_dimension: u32,
    _excluded_apps: &[String],
) -> Result<CapturedRgbaFrame, NativeScreenError> {
    Err(NativeScreenError::Unavailable(
        "macOS ScreenCaptureKit screen capture is only available on Apple Silicon macOS".to_owned(),
    ))
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub fn recognize_text_jpeg(image_bytes: &[u8]) -> Result<String, String> {
    use std::ffi::CStr;

    if image_bytes.is_empty() {
        return Ok(String::new());
    }
    let mut out_ptr: *mut std::ffi::c_char = std::ptr::null_mut();
    let rc =
        unsafe { voxi_screen_ocr_image(image_bytes.as_ptr(), image_bytes.len(), &mut out_ptr) };
    let text = if out_ptr.is_null() {
        String::new()
    } else {
        let s = unsafe { CStr::from_ptr(out_ptr) }
            .to_string_lossy()
            .into_owned();
        unsafe { voxi_screen_free_text(out_ptr) };
        s
    };
    if rc == 0 {
        Ok(text)
    } else {
        Err(format!("Apple Vision OCR failed with status {rc}"))
    }
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub fn recognize_text_jpeg(_image_bytes: &[u8]) -> Result<String, String> {
    Err("Apple Vision OCR is only available on Apple Silicon macOS".to_owned())
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub fn apple_intelligence_available() -> bool {
    unsafe { voxi_apple_intelligence_available() == 1 }
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub fn apple_intelligence_available() -> bool {
    false
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub fn apple_intelligence_generate(
    system_prompt: &str,
    user_prompt: &str,
) -> Result<String, String> {
    use std::ffi::{CStr, CString};

    let c_sys = CString::new(system_prompt)
        .map_err(|e| format!("Invalid system prompt for Apple Intelligence: {e}"))?;
    let c_user = CString::new(user_prompt)
        .map_err(|e| format!("Invalid user prompt for Apple Intelligence: {e}"))?;
    let mut out_text: *mut std::ffi::c_char = std::ptr::null_mut();
    let mut out_error: *mut std::ffi::c_char = std::ptr::null_mut();

    let rc = unsafe {
        voxi_apple_intelligence_generate(
            c_sys.as_ptr(),
            c_user.as_ptr(),
            &mut out_text,
            &mut out_error,
        )
    };

    let text = if out_text.is_null() {
        None
    } else {
        let s = unsafe { CStr::from_ptr(out_text) }
            .to_string_lossy()
            .into_owned();
        unsafe { voxi_apple_intelligence_free(out_text) };
        Some(s)
    };
    let err_msg = if out_error.is_null() {
        None
    } else {
        let s = unsafe { CStr::from_ptr(out_error) }
            .to_string_lossy()
            .into_owned();
        unsafe { voxi_apple_intelligence_free(out_error) };
        Some(s)
    };

    if rc == 0 {
        text.ok_or_else(|| "Apple Intelligence returned empty text".to_owned())
    } else {
        Err(err_msg.unwrap_or_else(|| format!("Apple Intelligence failed with status {rc}")))
    }
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub fn apple_intelligence_generate(
    _system_prompt: &str,
    _user_prompt: &str,
) -> Result<String, String> {
    Err("Apple Intelligence is only available on Apple Silicon macOS 26+".to_owned())
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub fn fetch_calendar_events(
    from_ms: i64,
    to_ms: i64,
    request_access: bool,
) -> Result<String, String> {
    use std::ffi::CStr;

    let mut out_json: *mut std::ffi::c_char = std::ptr::null_mut();
    let mut out_error: *mut std::ffi::c_char = std::ptr::null_mut();
    let rc = unsafe {
        voxi_calendar_fetch_events(
            from_ms,
            to_ms,
            i32::from(request_access),
            &mut out_json,
            &mut out_error,
        )
    };
    let json = if out_json.is_null() {
        None
    } else {
        let s = unsafe { CStr::from_ptr(out_json) }
            .to_string_lossy()
            .into_owned();
        unsafe { voxi_calendar_free(out_json) };
        Some(s)
    };
    let err_msg = if out_error.is_null() {
        None
    } else {
        let s = unsafe { CStr::from_ptr(out_error) }
            .to_string_lossy()
            .into_owned();
        unsafe { voxi_calendar_free(out_error) };
        Some(s)
    };
    if rc == 0 {
        Ok(json.unwrap_or_else(|| "[]".to_owned()))
    } else {
        Err(err_msg.unwrap_or_else(|| format!("Calendar fetch failed with status {rc}")))
    }
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub fn fetch_calendar_events(
    _from_ms: i64,
    _to_ms: i64,
    _request_access: bool,
) -> Result<String, String> {
    Ok("[]".to_owned())
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub fn send_native_notification(title: &str, body: &str) -> bool {
    use std::ffi::CString;

    let Ok(c_title) = CString::new(title) else {
        return false;
    };
    let Ok(c_body) = CString::new(body) else {
        return false;
    };
    unsafe { voxi_send_notification(c_title.as_ptr(), c_body.as_ptr()) == 1 }
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub fn send_native_notification(_title: &str, _body: &str) -> bool {
    false
}

#[doc(hidden)]
pub trait NativeCaptureBridge: Send {
    fn create(
        &mut self,
        context: *mut c_void,
        event_callback: EventCallback,
        pcm_callback: PcmCallback,
    ) -> *mut c_void;
    fn set_microphone(&mut self, _session: *mut c_void, _uid: Option<&str>) {}
    fn start(&mut self, session: *mut c_void) -> i32;
    fn stop(&mut self, session: *mut c_void) -> i32;
    fn destroy(&mut self, session: *mut c_void);
}

pub(crate) struct SystemNativeCaptureBridge;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
impl NativeCaptureBridge for SystemNativeCaptureBridge {
    fn create(
        &mut self,
        context: *mut c_void,
        event_callback: EventCallback,
        pcm_callback: PcmCallback,
    ) -> *mut c_void {
        unsafe { voxi_capture_create(context, event_callback, pcm_callback).cast() }
    }

    fn set_microphone(&mut self, session: *mut c_void, uid: Option<&str>) {
        if let Some(id) = uid.map(str::trim).filter(|s| !s.is_empty()) {
            if let Ok(c_id) = std::ffi::CString::new(id) {
                unsafe { voxi_capture_set_microphone(session.cast(), c_id.as_ptr()) };
            }
        } else {
            unsafe { voxi_capture_set_microphone(session.cast(), std::ptr::null()) };
        }
    }

    fn start(&mut self, session: *mut c_void) -> i32 {
        unsafe { voxi_capture_start(session.cast()) }
    }

    fn stop(&mut self, session: *mut c_void) -> i32 {
        unsafe { voxi_capture_stop(session.cast()) }
    }

    fn destroy(&mut self, session: *mut c_void) {
        unsafe { voxi_capture_destroy(session.cast()) }
    }
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
impl NativeCaptureBridge for SystemNativeCaptureBridge {
    fn create(
        &mut self,
        _context: *mut c_void,
        _event_callback: EventCallback,
        _pcm_callback: PcmCallback,
    ) -> *mut c_void {
        std::ptr::null_mut()
    }

    fn start(&mut self, _session: *mut c_void) -> i32 {
        -1
    }

    fn stop(&mut self, _session: *mut c_void) -> i32 {
        0
    }

    fn destroy(&mut self, _session: *mut c_void) {}
}
