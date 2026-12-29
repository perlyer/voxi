use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Instant,
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, Position, Size, WebviewWindow};
use tauri_plugin_autostart::ManagerExt as AutostartManagerExt;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct WindowBounds {
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    maximized: bool,
}

pub struct WindowStateStore {
    pub(crate) path: PathBuf,
    pub(crate) last_saved: Mutex<Option<Instant>>,
    pub(crate) main_hidden_since: Mutex<Option<Instant>>,
}

pub(crate) fn mark_main_hidden(app: &AppHandle) {
    if let Some(store) = app.try_state::<WindowStateStore>() {
        *store
            .main_hidden_since
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }
}

pub(crate) fn clear_main_hidden(app: &AppHandle) {
    if let Some(store) = app.try_state::<WindowStateStore>() {
        *store
            .main_hidden_since
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
    }
}

pub(crate) fn position_visible_on_monitors(
    window: &WebviewWindow,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
) -> bool {
    let Ok(monitors) = window.available_monitors() else {
        return false;
    };
    monitors.into_iter().any(|monitor| {
        let pos = monitor.position();
        let size = monitor.size();
        let right = pos.x.saturating_add(size.width as i32);
        let bottom = pos.y.saturating_add(size.height as i32);
        x + (width as i32) > pos.x + 80
            && x < right - 80
            && y + (height as i32) > pos.y + 40
            && y < bottom - 40
    })
}

pub(crate) fn restore_window_bounds(window: &WebviewWindow, path: &Path) {
    let Ok(bytes) = std::fs::read(path) else {
        return;
    };
    let Ok(bounds) = serde_json::from_slice::<WindowBounds>(&bytes) else {
        return;
    };
    if !(760..=6000).contains(&bounds.width) || !(520..=4000).contains(&bounds.height) {
        return;
    }
    let _ = window.set_size(Size::Physical(PhysicalSize::new(
        bounds.width,
        bounds.height,
    )));
    if bounds.x > -10_000
        && bounds.y > -10_000
        && position_visible_on_monitors(window, bounds.x, bounds.y, bounds.width, bounds.height)
    {
        let _ = window.set_position(Position::Physical(PhysicalPosition::new(
            bounds.x, bounds.y,
        )));
    }
    if bounds.maximized {
        let _ = window.maximize();
    }
}

pub(crate) fn save_window_bounds(app: &AppHandle, force: bool) {
    let Some(store) = app.try_state::<WindowStateStore>() else {
        return;
    };
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if !force {
        let mut guard = store.last_saved.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if let Some(prev) = *guard {
            if now.duration_since(prev).as_millis() < 500 {
                return;
            }
        }
        *guard = Some(now);
    }
    let Ok(size) = window.inner_size() else {
        return;
    };
    let Ok(pos) = window.outer_position() else {
        return;
    };
    if size.width < 400 || size.height < 300 || pos.x <= -10_000 || pos.y <= -10_000 {
        return;
    }
    let maximized = window.is_maximized().unwrap_or(false);
    let bounds = WindowBounds {
        width: size.width,
        height: size.height,
        x: pos.x,
        y: pos.y,
        maximized,
    };
    if let Ok(json) = serde_json::to_vec(&bounds) {
        let _ = std::fs::write(&store.path, json);
    }
}

pub fn spawn_quick_annotate_window(
    app: &AppHandle,
    conv_id: &str,
    shot_id: &str,
) -> Result<(), String> {
    static QUICK_ANNOTATE_OPENING: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
    if QUICK_ANNOTATE_OPENING
        .compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::AcqRel,
            std::sync::atomic::Ordering::Acquire,
        )
        .is_err()
    {
        if let Some(existing) = app.get_webview_window("quick-annotate") {
            let _ = existing.set_focus();
        }
        return Ok(());
    }
    struct ResetOpening;
    impl Drop for ResetOpening {
        fn drop(&mut self) {
            QUICK_ANNOTATE_OPENING.store(false, std::sync::atomic::Ordering::Release);
        }
    }
    let _guard = ResetOpening;

    if let Some(existing) = app.get_webview_window("quick-annotate") {
        let _ = existing.destroy();
    }
    let url = format!("index.html?quickAnnotate=1&conv={conv_id}&shot={shot_id}");
    let win = match tauri::WebviewWindowBuilder::new(
        app,
        "quick-annotate",
        tauri::WebviewUrl::App(url.into()),
    )
    .title("Voxi — Quick Annotate")
    .inner_size(960.0, 640.0)
    .min_inner_size(640.0, 440.0)
    .center()
    .decorations(false)
    .always_on_top(true)
    .focused(true)
    .build()
    {
        Ok(win) => win,
        Err(err) => {
            if let Some(existing) = app.get_webview_window("quick-annotate") {
                let _ = existing.set_focus();
                return Ok(());
            }
            return Err(format!("Failed to open quick-annotate HUD: {err}"));
        }
    };
    let _ = win.set_focus();
    Ok(())
}

pub(crate) fn show_main_window(app: &AppHandle) {
    clear_main_hidden(app);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    if let Ok(window) =
        tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::App("index.html".into()))
            .title("Voxi")
            .inner_size(980.0, 680.0)
            .min_inner_size(760.0, 520.0)
            .build()
    {
        if let Some(store) = app.try_state::<WindowStateStore>() {
            restore_window_bounds(&window, &store.path);
        }
        let _ = window.show();
        let _ = window.set_focus();
    }
}

pub fn spawn_dictation_hud_window(app: &AppHandle, position: &str) -> Result<(), String> {
    const HUD_W: f64 = 196.0;
    const HUD_H: f64 = 30.0;
    let target_pos = app.primary_monitor().ok().flatten().map(|monitor| {
        let scale = monitor.scale_factor();
        let w = monitor.size().width as f64 / scale;
        let h = monitor.size().height as f64 / scale;
        let x = ((w - HUD_W) / 2.0).max(16.0);
        let y = if position == "top" {
            44.0
        } else {
            (h - 72.0).max(16.0)
        };
        (x, y)
    });
    if let Some(existing) = app.get_webview_window("dictation-hud") {
        let _ = existing.set_size(Size::Logical(tauri::LogicalSize::new(HUD_W, HUD_H)));
        if let Some((x, y)) = target_pos {
            let _ = existing.set_position(Position::Logical(tauri::LogicalPosition::new(x, y)));
        }
        let _ = existing.show();
        return Ok(());
    }
    let mut builder = tauri::WebviewWindowBuilder::new(
        app,
        "dictation-hud",
        tauri::WebviewUrl::App("index.html?dictationHud=1".into()),
    )
    .title("Voxi Dictation")
    .inner_size(HUD_W, HUD_H)
    .resizable(false)
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .always_on_top(true)
    .focused(false)
    .skip_taskbar(true);
    if let Some((x, y)) = target_pos {
        builder = builder.position(x, y);
    }
    builder
        .build()
        .map_err(|e| format!("Failed to spawn dictation HUD: {e}"))?;
    Ok(())
}

static DICTATION_HUD_GEN: AtomicU64 = AtomicU64::new(1);

pub(crate) fn bump_dictation_hud_generation() -> u64 {
    DICTATION_HUD_GEN.fetch_add(1, Ordering::AcqRel) + 1
}

pub(crate) fn should_auto_hide_dictation_hud(
    expected_gen: u64,
    current_gen: u64,
    phase: crate::state::DictationPhase,
) -> bool {
    current_gen == expected_gen
        && matches!(
            phase,
            crate::state::DictationPhase::Idle
                | crate::state::DictationPhase::Done
                | crate::state::DictationPhase::Error
        )
}

pub(crate) async fn run_toggle_dictation_with_hud(
    app: &AppHandle,
    backend: &Arc<crate::state::AppBackend>,
) -> Result<crate::state::DictationStatusView, String> {
    let hud_pos = backend.dictation_hud_position();
    bump_dictation_hud_generation();
    match backend.toggle_dictation().await {
        Ok(st) => {
            if st.phase == crate::state::DictationPhase::Idle {
                bump_dictation_hud_generation();
                hide_dictation_hud_window(app);
                return Ok(st);
            }
            let hide_gen = bump_dictation_hud_generation();
            let _ = spawn_dictation_hud_window(app, &hud_pos);
            let delay_ms = match st.phase {
                crate::state::DictationPhase::Done => Some(1_100_u64),
                crate::state::DictationPhase::Error => Some(2_500_u64),
                _ => None,
            };
            if let Some(ms) = delay_ms {
                let h = app.clone();
                let b = Arc::clone(backend);
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
                    if should_auto_hide_dictation_hud(
                        hide_gen,
                        DICTATION_HUD_GEN.load(Ordering::Acquire),
                        b.dictation_status().phase,
                    ) {
                        hide_dictation_hud_window(&h);
                    }
                });
            }
            Ok(st)
        }
        Err(err) => {
            backend.emit_dictation_error(err.clone());
            let hide_gen = bump_dictation_hud_generation();
            let _ = spawn_dictation_hud_window(app, &hud_pos);
            let h = app.clone();
            let b = Arc::clone(backend);
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(2_500)).await;
                if should_auto_hide_dictation_hud(
                    hide_gen,
                    DICTATION_HUD_GEN.load(Ordering::Acquire),
                    b.dictation_status().phase,
                ) {
                    hide_dictation_hud_window(&h);
                }
            });
            Err(err)
        }
    }
}

pub fn hide_dictation_hud_window(app: &AppHandle) {
    if let Some(existing) = app.get_webview_window("dictation-hud") {
        let _ = existing.hide();
    }
}

pub fn sync_autostart(app: &AppHandle, enabled: bool) {
    let autostart = app.autolaunch();
    if enabled {
        let _ = autostart.enable();
    } else {
        let _ = autostart.disable();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::DictationPhase;

    #[test]
    fn dictation_hud_auto_hide_guard_rejects_stale_gen_and_active_phases() {
        assert!(should_auto_hide_dictation_hud(5, 5, DictationPhase::Done));
        assert!(should_auto_hide_dictation_hud(5, 5, DictationPhase::Error));
        assert!(should_auto_hide_dictation_hud(5, 5, DictationPhase::Idle));
        assert!(!should_auto_hide_dictation_hud(5, 6, DictationPhase::Done));
        assert!(!should_auto_hide_dictation_hud(
            5,
            5,
            DictationPhase::Recording
        ));
        assert!(!should_auto_hide_dictation_hud(
            5,
            5,
            DictationPhase::Transcribing
        ));
    }
}
