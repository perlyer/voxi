mod adapter;
mod control;
mod ffi;
#[cfg(test)]
mod tests;

pub use adapter::{
    blocked_test_callback_state, invoke_pcm_callback, test_callback_state, CallbackTestState,
    Lifecycle, MacOsCaptureAdapter,
};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub use ffi::MacOsMicCapture;
pub use ffi::{
    apple_intelligence_available, apple_intelligence_generate, capture_screen_frame,
    fetch_calendar_events, recognize_text_jpeg, send_native_notification, CapturedRgbaFrame,
    NativeCaptureBridge, NativeScreenError,
};
