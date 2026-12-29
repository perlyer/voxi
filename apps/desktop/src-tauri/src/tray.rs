use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

use tauri::{image::Image, menu::MenuItem, AppHandle, Manager, Wry};
use tauri_plugin_global_shortcut::GlobalShortcutExt;

use crate::{
    state::{AppBackend, DesktopStage, DesktopViewState, ShortcutsSettings},
    window::{save_window_bounds, spawn_quick_annotate_window},
};

pub(crate) fn format_shortcut_hint(raw: &str) -> String {
    let parts: Vec<&str> = raw
        .split('+')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if cfg!(target_os = "macos") {
        parts
            .into_iter()
            .map(|p| match p.to_ascii_lowercase().as_str() {
                "cmdorctrl" | "cmd" | "command" | "super" | "meta" => "⌘".to_owned(),
                "ctrl" | "control" => "⌃".to_owned(),
                "alt" | "option" => "⌥".to_owned(),
                "shift" => "⇧".to_owned(),
                other => other.to_ascii_uppercase(),
            })
            .collect::<Vec<_>>()
            .join("")
    } else {
        parts
            .into_iter()
            .map(|p| match p.to_ascii_lowercase().as_str() {
                "cmdorctrl" => "Ctrl".to_owned(),
                other => other.to_owned(),
            })
            .collect::<Vec<_>>()
            .join("+")
    }
}

pub(crate) const TRAY_ID: &str = "voxi-tray";
pub(crate) const TRAY_IDLE_BYTES: &[u8] = include_bytes!("../icons/tray-idle.png");
pub(crate) const TRAY_RECORDING_BYTES: &[u8] = include_bytes!("../icons/tray-recording.png");

#[derive(Clone, Eq, PartialEq)]
pub(crate) struct TrayRenderKey {
    stage: DesktopStage,
    lang: String,
    elapsed_secs: u64,
    processing_pct: u8,
    screen_active: bool,
    screen_paused: bool,
    rec_shortcut: String,
    snap_shortcut: String,
    pause_shortcut: String,
}

pub struct TrayController {
    pub(crate) toggle_item: MenuItem<Wry>,
    pub(crate) snap_item: MenuItem<Wry>,
    pub(crate) pause_screen_item: MenuItem<Wry>,
    pub(crate) show_item: MenuItem<Wry>,
    pub(crate) quit_item: MenuItem<Wry>,
    pub(crate) idle_icon: Option<Image<'static>>,
    pub(crate) recording_icon: Option<Image<'static>>,
    pub(crate) last_recording_icon: std::sync::atomic::AtomicBool,
    pub(crate) last_key: Mutex<Option<TrayRenderKey>>,
}

pub(crate) fn format_mm_ss_or_hh_mm_ss(secs: u64) -> String {
    let h = secs / 3_600;
    let m = (secs % 3_600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

pub fn sync_tray_and_window(app: &AppHandle, view: &DesktopViewState) {
    let Some(ctrl) = app.try_state::<TrayController>() else {
        return;
    };
    let elapsed_secs = view
        .recording
        .as_ref()
        .map(|r| r.elapsed_ms / 1000)
        .unwrap_or(0);
    let processing_pct = view.processing.as_ref().map(|p| p.percent).unwrap_or(0);
    let screen_status = view
        .recording
        .as_ref()
        .and_then(|r| r.screen_capture.as_ref());
    let screen_active = view.stage == DesktopStage::Recording && screen_status.is_some();
    let screen_paused = screen_status.is_some_and(|s| s.paused);
    let key = TrayRenderKey {
        stage: view.stage,
        lang: view.settings.ui_language.clone(),
        elapsed_secs,
        processing_pct,
        screen_active,
        screen_paused,
        rec_shortcut: view.settings.shortcuts.toggle_recording.clone(),
        snap_shortcut: view.settings.shortcuts.quick_screenshot.clone(),
        pause_shortcut: view.settings.shortcuts.toggle_screen_pause.clone(),
    };

    {
        let mut last = ctrl.last_key.lock().unwrap_or_else(|e| e.into_inner());
        if last.as_ref() == Some(&key) {
            return;
        }
        *last = Some(key);
    }

    let is_en = view.settings.ui_language.eq_ignore_ascii_case("en");
    let shortcut_hint = format_shortcut_hint(&view.settings.shortcuts.toggle_recording);
    let snap_hint = format_shortcut_hint(&view.settings.shortcuts.quick_screenshot);
    let pause_screen_hint = format_shortcut_hint(&view.settings.shortcuts.toggle_screen_pause);

    let (toggle_text, toggle_enabled, tray_title, tooltip, window_title, is_recording) =
        match view.stage {
            DesktopStage::Recording => {
                let timer = format_mm_ss_or_hh_mm_ss(elapsed_secs);
                let toggle = if is_en {
                    format!("Stop Recording ({timer})")
                } else {
                    format!("Остановить запись ({timer})")
                };
                let tip = if is_en {
                    format!("Voxi — Recording {timer}")
                } else {
                    format!("Voxi — Идёт запись {timer}")
                };
                (
                    toggle,
                    true,
                    format!("● {timer}"),
                    tip,
                    format!("Voxi — ● {timer}"),
                    true,
                )
            }
            DesktopStage::Processing => {
                let toggle = if is_en {
                    format!("Transcribing… ({processing_pct}%)")
                } else {
                    format!("Транскрипция… ({processing_pct}%)")
                };
                let tip = if is_en {
                    format!("Voxi — Transcribing {processing_pct}%")
                } else {
                    format!("Voxi — Транскрипция {processing_pct}%")
                };
                (
                    toggle,
                    false,
                    String::new(),
                    tip,
                    format!("Voxi — {processing_pct}%"),
                    false,
                )
            }
            _ => {
                let toggle = if is_en {
                    format!("Start Recording ({shortcut_hint})")
                } else {
                    format!("Начать запись ({shortcut_hint})")
                };
                (
                    toggle,
                    true,
                    String::new(),
                    "Voxi".to_owned(),
                    "Voxi".to_owned(),
                    false,
                )
            }
        };

    let _ = ctrl.toggle_item.set_text(&toggle_text);
    let _ = ctrl.toggle_item.set_enabled(toggle_enabled);
    let _ = ctrl.snap_item.set_text(if is_en {
        format!("Take Screenshot ({snap_hint})")
    } else {
        format!("Сделать скриншот ({snap_hint})")
    });
    let _ = ctrl.snap_item.set_enabled(screen_active);
    let _ = ctrl.pause_screen_item.set_text(if screen_paused {
        if is_en {
            format!("Resume Screen Capture ({pause_screen_hint})")
        } else {
            format!("Возобновить экран ({pause_screen_hint})")
        }
    } else if is_en {
        format!("Pause Screen Capture ({pause_screen_hint})")
    } else {
        format!("Пауза экрана ({pause_screen_hint})")
    });
    let _ = ctrl.pause_screen_item.set_enabled(screen_active);
    let _ = ctrl.show_item.set_text(if is_en {
        "Open Voxi"
    } else {
        "Открыть Voxi"
    });
    let _ = ctrl
        .quit_item
        .set_text(if is_en { "Quit" } else { "Выйти" });

    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let prev_rec = ctrl
            .last_recording_icon
            .swap(is_recording, std::sync::atomic::Ordering::AcqRel);
        if prev_rec != is_recording {
            if is_recording {
                if let Some(icon) = ctrl.recording_icon.as_ref() {
                    let _ = tray.set_icon(Some(icon.clone()));
                }
            } else if let Some(icon) = ctrl.idle_icon.as_ref() {
                let _ = tray.set_icon_templated(Some(icon.clone()));
            }
        }
        let _ = tray.set_title(if tray_title.is_empty() {
            None::<&str>
        } else {
            Some(tray_title.as_str())
        });
        let _ = tray.set_tooltip(Some(tooltip));
    }

    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_title(&window_title);
    }
}

pub(crate) fn toggle_recording_async(handle: AppHandle) {
    tauri::async_runtime::spawn(async move {
        if let Some(backend) = handle.try_state::<Arc<AppBackend>>() {
            let backend = Arc::clone(backend.inner());
            if backend.is_recording() {
                let _ = backend.stop_recording().await;
            } else {
                let _ = backend.start_recording().await;
            }
        }
    });
}

pub(crate) fn toggle_dictation_async(handle: AppHandle) {
    tauri::async_runtime::spawn(async move {
        if let Some(backend) = handle.try_state::<Arc<AppBackend>>() {
            let backend = Arc::clone(backend.inner());
            let hud_pos = backend.snapshot().settings.dictation_hud_position;
            match backend.toggle_dictation().await {
                Ok(st) => {
                    if st.phase == crate::state::DictationPhase::Idle {
                        crate::window::hide_dictation_hud_window(&handle);
                        return;
                    }
                    let _ = crate::window::spawn_dictation_hud_window(&handle, &hud_pos);
                    let delay_ms = match st.phase {
                        crate::state::DictationPhase::Done => Some(1_100_u64),
                        crate::state::DictationPhase::Error => Some(2_500_u64),
                        _ => None,
                    };
                    if let Some(ms) = delay_ms {
                        let h = handle.clone();
                        tauri::async_runtime::spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
                            crate::window::hide_dictation_hud_window(&h);
                        });
                    }
                }
                Err(err) => {
                    backend.emit_dictation_error(err);
                    let _ = crate::window::spawn_dictation_hud_window(&handle, &hud_pos);
                    let h = handle.clone();
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(2_500)).await;
                        crate::window::hide_dictation_hud_window(&h);
                    });
                }
            }
        }
    });
}

pub(crate) fn capture_screenshot_async(handle: AppHandle) {
    tauri::async_runtime::spawn(async move {
        if let Some(backend) = handle.try_state::<Arc<AppBackend>>() {
            let backend = Arc::clone(backend.inner());
            let _ = tokio::task::spawn_blocking(move || backend.capture_screenshot_now()).await;
        }
    });
}

pub(crate) fn toggle_screen_pause_async(handle: AppHandle) {
    tauri::async_runtime::spawn(async move {
        if let Some(backend) = handle.try_state::<Arc<AppBackend>>() {
            let backend = Arc::clone(backend.inner());
            let _ =
                tokio::task::spawn_blocking(move || backend.toggle_screen_capture_pause()).await;
        }
    });
}

pub(crate) fn open_quick_annotate_async(handle: AppHandle) {
    tauri::async_runtime::spawn(async move {
        if let Some(backend) = handle.try_state::<Arc<AppBackend>>() {
            let backend = Arc::clone(backend.inner());
            if let Ok(Ok((conv_id, entry))) =
                tokio::task::spawn_blocking(move || backend.capture_screenshot_now()).await
            {
                let _ = spawn_quick_annotate_window(&handle, &conv_id, &entry.id);
            }
        }
    });
}

pub(crate) static EXIT_ALLOWED: AtomicBool = AtomicBool::new(false);
pub(crate) static EXIT_STOPPING: AtomicBool = AtomicBool::new(false);

pub(crate) fn quit_gracefully(app: &AppHandle) {
    save_window_bounds(app, true);
    if let Some(backend) = app.try_state::<Arc<AppBackend>>() {
        let backend = Arc::clone(backend.inner());
        if backend.is_recording() {
            if EXIT_STOPPING
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                return;
            }
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                let _ = tokio::time::timeout(
                    std::time::Duration::from_secs(8),
                    backend.stop_recording_for_shutdown(),
                )
                .await;
                EXIT_ALLOWED.store(true, Ordering::Release);
                handle.exit(0);
            });
            return;
        }
    }
    EXIT_ALLOWED.store(true, Ordering::Release);
    app.exit(0);
}

pub(crate) struct ActiveShortcuts(pub(crate) Mutex<ShortcutsSettings>);

pub fn sync_global_shortcut(
    app: &AppHandle,
    enabled: bool,
    screen_enabled: bool,
    dictation_enabled: bool,
    shortcuts: &ShortcutsSettings,
) {
    if let Some(active) = app.try_state::<ActiveShortcuts>() {
        if let Ok(mut guard) = active.0.lock() {
            *guard = shortcuts.clone();
        }
    }
    let manager = app.global_shortcut();
    let _ = manager.unregister_all();
    if enabled {
        if !shortcuts.toggle_recording.trim().is_empty() {
            let _ = manager.register(shortcuts.toggle_recording.as_str());
        }
        if dictation_enabled && !shortcuts.toggle_dictation.trim().is_empty() {
            let _ = manager.register(shortcuts.toggle_dictation.as_str());
        }
        if screen_enabled {
            for raw in [
                shortcuts.quick_screenshot.as_str(),
                shortcuts.quick_annotate.as_str(),
                shortcuts.toggle_screen_pause.as_str(),
            ] {
                if !raw.trim().is_empty() {
                    let _ = manager.register(raw);
                }
            }
        }
    }
}
