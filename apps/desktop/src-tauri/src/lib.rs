pub mod ai;
pub mod audio_stream;
pub mod capture;
pub mod commands;
pub mod graph;
pub mod llama;
pub mod platform;
pub mod state;

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Instant,
};

use serde::{Deserialize, Serialize};
use tauri::{
    image::Image,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, PhysicalPosition, PhysicalSize, Position, RunEvent, Size, WebviewWindow,
    WindowEvent, Wry,
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use voxi_screen_capture::ScreenCaptureMode;

use crate::state::{AppBackend, DesktopStage, DesktopViewState, TauriEmitter};

const RECORDING_SHORTCUT: &str = "CmdOrCtrl+Shift+0";
const SCREENSHOT_SHORTCUT: &str = "CmdOrCtrl+Shift+9";
const ANNOTATE_SHORTCUT: &str = "CmdOrCtrl+Shift+8";
const SCREEN_PAUSE_SHORTCUT: &str = "CmdOrCtrl+Shift+7";
#[cfg(target_os = "macos")]
const SHORTCUT_HINT: &str = "⌘⇧0";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_HINT: &str = "Ctrl+Shift+0";
#[cfg(target_os = "macos")]
const SNAP_HINT: &str = "⌘⇧9";
#[cfg(not(target_os = "macos"))]
const SNAP_HINT: &str = "Ctrl+Shift+9";
#[cfg(target_os = "macos")]
const PAUSE_SCREEN_HINT: &str = "⌘⇧7";
#[cfg(not(target_os = "macos"))]
const PAUSE_SCREEN_HINT: &str = "Ctrl+Shift+7";
const TRAY_ID: &str = "voxi-tray";
const TRAY_IDLE_BYTES: &[u8] = include_bytes!("../icons/tray-idle.png");
const TRAY_RECORDING_BYTES: &[u8] = include_bytes!("../icons/tray-recording.png");

#[derive(Clone, Eq, PartialEq)]
struct TrayRenderKey {
    stage: DesktopStage,
    lang: String,
    elapsed_secs: u64,
    processing_pct: u8,
    screen_active: bool,
    screen_paused: bool,
}

pub struct TrayController {
    toggle_item: MenuItem<Wry>,
    snap_item: MenuItem<Wry>,
    pause_screen_item: MenuItem<Wry>,
    show_item: MenuItem<Wry>,
    quit_item: MenuItem<Wry>,
    idle_icon: Option<Image<'static>>,
    recording_icon: Option<Image<'static>>,
    last_key: Mutex<Option<TrayRenderKey>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct WindowBounds {
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    maximized: bool,
}

struct WindowStateStore {
    path: PathBuf,
    last_saved: Mutex<Option<Instant>>,
}

fn position_visible_on_monitors(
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

fn restore_window_bounds(window: &WebviewWindow, path: &Path) {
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

fn save_window_bounds(app: &AppHandle, force: bool) {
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

fn format_mm_ss_or_hh_mm_ss(secs: u64) -> String {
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
    };

    {
        let mut last = ctrl.last_key.lock().unwrap_or_else(|e| e.into_inner());
        if last.as_ref() == Some(&key) {
            return;
        }
        *last = Some(key);
    }

    let is_en = view.settings.ui_language.eq_ignore_ascii_case("en");
    let shortcut_hint = SHORTCUT_HINT;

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
        format!("Take Screenshot ({SNAP_HINT})")
    } else {
        format!("Сделать скриншот ({SNAP_HINT})")
    });
    let _ = ctrl.snap_item.set_enabled(screen_active);
    let _ = ctrl.pause_screen_item.set_text(if screen_paused {
        if is_en {
            format!("Resume Screen Capture ({PAUSE_SCREEN_HINT})")
        } else {
            format!("Возобновить экран ({PAUSE_SCREEN_HINT})")
        }
    } else if is_en {
        format!("Pause Screen Capture ({PAUSE_SCREEN_HINT})")
    } else {
        format!("Пауза экрана ({PAUSE_SCREEN_HINT})")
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
        if is_recording {
            if let Some(icon) = ctrl.recording_icon.as_ref() {
                let _ = tray.set_icon(Some(icon.clone()));
            }
        } else if let Some(icon) = ctrl.idle_icon.as_ref() {
            let _ = tray.set_icon_templated(Some(icon.clone()));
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

fn toggle_recording_async(handle: AppHandle) {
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

fn capture_screenshot_async(handle: AppHandle) {
    tauri::async_runtime::spawn(async move {
        if let Some(backend) = handle.try_state::<Arc<AppBackend>>() {
            let backend = Arc::clone(backend.inner());
            let _ = tokio::task::spawn_blocking(move || backend.capture_screenshot_now()).await;
        }
    });
}

fn toggle_screen_pause_async(handle: AppHandle) {
    tauri::async_runtime::spawn(async move {
        if let Some(backend) = handle.try_state::<Arc<AppBackend>>() {
            let backend = Arc::clone(backend.inner());
            let _ =
                tokio::task::spawn_blocking(move || backend.toggle_screen_capture_pause()).await;
        }
    });
}

pub fn spawn_quick_annotate_window(
    app: &AppHandle,
    conv_id: &str,
    shot_id: &str,
) -> Result<(), String> {
    if let Some(existing) = app.get_webview_window("quick-annotate") {
        let _ = existing.destroy();
    }
    let url = format!("index.html?quickAnnotate=1&conv={conv_id}&shot={shot_id}");
    let win =
        tauri::WebviewWindowBuilder::new(app, "quick-annotate", tauri::WebviewUrl::App(url.into()))
            .title("Voxi — Quick Annotate")
            .inner_size(960.0, 640.0)
            .min_inner_size(640.0, 440.0)
            .center()
            .decorations(false)
            .always_on_top(true)
            .focused(true)
            .build()
            .map_err(|e| format!("Failed to open quick-annotate HUD: {e}"))?;
    let _ = win.set_focus();
    Ok(())
}

fn open_quick_annotate_async(handle: AppHandle) {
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

fn quit_gracefully(app: &AppHandle) {
    save_window_bounds(app, true);
    if let Some(backend) = app.try_state::<Arc<AppBackend>>() {
        let backend = Arc::clone(backend.inner());
        if backend.is_recording() {
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                let _ = tokio::time::timeout(
                    std::time::Duration::from_secs(8),
                    backend.stop_recording(),
                )
                .await;
                handle.exit(0);
            });
            return;
        }
    }
    app.exit(0);
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

pub fn sync_global_shortcut(app: &AppHandle, enabled: bool, screen_enabled: bool) {
    let manager = app.global_shortcut();
    let _ = manager.unregister_all();
    if enabled {
        let _ = manager.register(RECORDING_SHORTCUT);
        if screen_enabled {
            let _ = manager.register(SCREENSHOT_SHORTCUT);
            let _ = manager.register(ANNOTATE_SHORTCUT);
            let _ = manager.register(SCREEN_PAUSE_SHORTCUT);
        }
    }
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let app = tauri::Builder::default()
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state() != ShortcutState::Pressed {
                        return;
                    }
                    if let Ok(rec) = RECORDING_SHORTCUT.parse::<Shortcut>() {
                        if *shortcut == rec {
                            toggle_recording_async(app.clone());
                            return;
                        }
                    }
                    if let Ok(snap) = SCREENSHOT_SHORTCUT.parse::<Shortcut>() {
                        if *shortcut == snap {
                            capture_screenshot_async(app.clone());
                            return;
                        }
                    }
                    if let Ok(ann) = ANNOTATE_SHORTCUT.parse::<Shortcut>() {
                        if *shortcut == ann {
                            open_quick_annotate_async(app.clone());
                            return;
                        }
                    }
                    if let Ok(pause) = SCREEN_PAUSE_SHORTCUT.parse::<Shortcut>() {
                        if *shortcut == pause {
                            toggle_screen_pause_async(app.clone());
                        }
                    }
                })
                .build(),
        )
        .setup(|app| {
            let data_root = app.path().app_data_dir()?;
            let window_state_path = data_root.join("window_state.json");
            let emitter = Arc::new(TauriEmitter(app.handle().clone()));
            let backend = AppBackend::open(data_root, emitter).map_err(std::io::Error::other)?;
            let initial_view = backend.snapshot();
            let shortcut_enabled = initial_view.settings.global_shortcut_enabled;
            let screen_enabled =
                initial_view.settings.screen_capture.mode != ScreenCaptureMode::Off;
            let is_en = initial_view.settings.ui_language.eq_ignore_ascii_case("en");
            app.manage(backend);
            app.manage(WindowStateStore {
                path: window_state_path.clone(),
                last_saved: Mutex::new(None),
            });
            if let Some(main_window) = app.get_webview_window("main") {
                restore_window_bounds(&main_window, &window_state_path);
            }

            let shortcut_hint = SHORTCUT_HINT;
            let toggle_item = MenuItem::with_id(
                app,
                "toggle_rec",
                if is_en {
                    format!("Start Recording ({shortcut_hint})")
                } else {
                    format!("Начать запись ({shortcut_hint})")
                },
                true,
                None::<&str>,
            )?;
            let snap_item = MenuItem::with_id(
                app,
                "snap_screen",
                if is_en {
                    format!("Take Screenshot ({SNAP_HINT})")
                } else {
                    format!("Сделать скриншот ({SNAP_HINT})")
                },
                false,
                None::<&str>,
            )?;
            let pause_screen_item = MenuItem::with_id(
                app,
                "pause_screen",
                if is_en {
                    format!("Pause Screen Capture ({PAUSE_SCREEN_HINT})")
                } else {
                    format!("Пауза экрана ({PAUSE_SCREEN_HINT})")
                },
                false,
                None::<&str>,
            )?;
            let show_item = MenuItem::with_id(
                app,
                "show",
                if is_en {
                    "Open Voxi"
                } else {
                    "Открыть Voxi"
                },
                true,
                None::<&str>,
            )?;
            let quit_item = MenuItem::with_id(
                app,
                "quit",
                if is_en { "Quit" } else { "Выйти" },
                true,
                None::<&str>,
            )?;
            let menu = Menu::with_items(
                app,
                &[
                    &toggle_item,
                    &snap_item,
                    &pause_screen_item,
                    &show_item,
                    &quit_item,
                ],
            )?;

            let idle_icon = Image::from_bytes(TRAY_IDLE_BYTES)
                .or_else(|_| Image::from_bytes(include_bytes!("../icons/32x32.png")))
                .ok()
                .map(|img| img.to_owned());
            let recording_icon = Image::from_bytes(TRAY_RECORDING_BYTES)
                .ok()
                .map(|img| img.to_owned());

            if let Some(icon) = idle_icon.as_ref() {
                let _ = TrayIconBuilder::with_id(TRAY_ID)
                    .icon_templated(icon.clone())
                    .tooltip("Voxi")
                    .menu(&menu)
                    .show_menu_on_left_click(false)
                    .on_tray_icon_event(|tray, event| {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = event
                        {
                            show_main_window(tray.app_handle());
                        }
                    })
                    .on_menu_event(|app, event| match event.id.as_ref() {
                        "toggle_rec" => toggle_recording_async(app.clone()),
                        "snap_screen" => capture_screenshot_async(app.clone()),
                        "pause_screen" => toggle_screen_pause_async(app.clone()),
                        "show" => show_main_window(app),
                        "quit" => quit_gracefully(app),
                        _ => {}
                    })
                    .build(app);
            }

            app.manage(TrayController {
                toggle_item,
                snap_item,
                pause_screen_item,
                show_item,
                quit_item,
                idle_icon,
                recording_icon,
                last_key: Mutex::new(None),
            });
            sync_tray_and_window(app.handle(), &initial_view);

            sync_global_shortcut(app.handle(), shortcut_enabled, screen_enabled);
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                match event {
                    WindowEvent::Resized(_) | WindowEvent::Moved(_) => {
                        save_window_bounds(window.app_handle(), false);
                    }
                    WindowEvent::CloseRequested { api, .. } => {
                        save_window_bounds(window.app_handle(), true);
                        api.prevent_close();
                        let _ = window.hide();
                    }
                    _ => {}
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::start_recording,
            commands::stop_recording,
            commands::re_transcribe,
            commands::analyze_recording,
            commands::cancel_analysis,
            commands::batch_analyze_unanalyzed,
            commands::cancel_batch,
            commands::rename_speaker,
            commands::start_llama_server,
            commands::stop_llama_server,
            commands::download_llama_model,
            commands::test_ai_connection,
            commands::probe_local_ai_servers,
            commands::get_default_microphone,
            commands::select_recording,
            commands::rename_recording,
            commands::delete_recording,
            commands::copy_transcript,
            commands::copy_analysis,
            commands::copy_full_note,
            commands::copy_result_path,
            commands::open_result_folder,
            commands::update_settings,
            commands::download_model,
            commands::download_engine,
            commands::download_sherpa_engine,
            commands::get_storage_usage,
            commands::delete_storage_items,
            commands::cancel_download,
            commands::check_preflight,
            commands::copy_diagnostics,
            commands::open_permission_settings,
            commands::get_knowledge_graph,
            commands::ask_voxi,
            commands::export_obsidian,
            commands::open_directory,
            commands::check_updates,
            commands::install_update,
            commands::open_external_url,
            commands::capture_screenshot_now,
            commands::toggle_screen_capture_pause,
            commands::update_screenshot_annotations,
            commands::set_screenshot_status,
            commands::copy_screenshot_image,
            commands::open_quick_annotate_hud,
            commands::get_live_screenshot_context,
            commands::save_live_screenshot_annotations,
            commands::analyze_screenshot_visual,
        ])
        .build(tauri::generate_context!())?;

    app.run(|handle, event| match event {
        RunEvent::Exit => {
            save_window_bounds(handle, true);
            if let Some(backend) = handle.try_state::<Arc<AppBackend>>() {
                backend.shutdown();
            }
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen {
            has_visible_windows,
            ..
        } if !has_visible_windows => {
            show_main_window(handle);
        }
        _ => {}
    });

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_icons_decode_as_valid_44x44_png() {
        let idle = Image::from_bytes(TRAY_IDLE_BYTES).expect("decode tray-idle.png");
        assert_eq!((idle.width(), idle.height()), (44, 44));
        let rec = Image::from_bytes(TRAY_RECORDING_BYTES).expect("decode tray-recording.png");
        assert_eq!((rec.width(), rec.height()), (44, 44));
    }

    #[test]
    fn recording_shortcut_parses_cleanly() {
        for raw in [
            RECORDING_SHORTCUT,
            SCREENSHOT_SHORTCUT,
            ANNOTATE_SHORTCUT,
            SCREEN_PAUSE_SHORTCUT,
        ] {
            let parsed: Result<tauri_plugin_global_shortcut::Shortcut, _> = raw.parse();
            assert!(parsed.is_ok(), "invalid shortcut {raw}: {parsed:?}");
        }
    }
}
