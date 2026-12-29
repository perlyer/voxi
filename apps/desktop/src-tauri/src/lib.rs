pub mod ai;
pub(crate) mod ai_types;
pub mod audio_stream;
pub mod calendar;
pub mod capture;
pub mod cli;
pub mod commands;
pub mod graph;
pub mod llama;
pub mod mcp;
pub(crate) mod mcp_config;
pub mod platform;
pub(crate) mod settings_store;
pub mod state;
pub(crate) mod storage_io;
mod tray;
pub mod webhooks;
mod window;

pub use cli::{is_cli_subcommand, run_cli};
pub use mcp::run_mcp_stdio;
pub use tray::{sync_global_shortcut, sync_tray_and_window, TrayController};
pub use window::{spawn_quick_annotate_window, sync_autostart};

use std::sync::{atomic::Ordering, Arc, Mutex};

use tauri::{
    image::Image,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Manager, RunEvent, WindowEvent,
};
use tauri_plugin_autostart::MacosLauncher;
use tauri_plugin_global_shortcut::{Shortcut, ShortcutState};
use voxi_screen_capture::ScreenCaptureMode;

use crate::{
    state::{AppBackend, TauriEmitter},
    tray::{
        capture_screenshot_async, format_shortcut_hint, open_quick_annotate_async, quit_gracefully,
        toggle_dictation_async, toggle_recording_async, toggle_screen_pause_async, ActiveShortcuts,
        EXIT_ALLOWED, TRAY_ID, TRAY_IDLE_BYTES, TRAY_RECORDING_BYTES,
    },
    window::{
        clear_main_hidden, mark_main_hidden, restore_window_bounds, save_window_bounds,
        show_main_window, WindowStateStore,
    },
};

pub(crate) fn request_app_exit(app: &tauri::AppHandle, code: i32) {
    EXIT_ALLOWED.store(true, Ordering::SeqCst);
    app.exit(code);
}

fn start_tray_memory_reaper(app: tauri::AppHandle, backend: Arc<AppBackend>) {
    let weak = Arc::downgrade(&backend);
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(20));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            let Some(backend) = weak.upgrade() else {
                break;
            };
            if !backend.is_tray_memory_saver_enabled() {
                continue;
            }
            if !backend.is_idle_for_tray_saver() {
                continue;
            }
            let should_destroy = app
                .try_state::<WindowStateStore>()
                .and_then(|store| *store.main_hidden_since.lock().ok()?)
                .is_some_and(|since| since.elapsed().as_secs() >= 60);
            if !should_destroy {
                continue;
            }
            if let Some(main_win) = app.get_webview_window("main") {
                save_window_bounds(&app, true);
                let _ = main_win.destroy();
            }
        }
    });
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let cli_args: Vec<String> = std::env::args().collect();
    let cli_start_hidden = cli_args.iter().any(|a| a == "--start-hidden");
    let cli_toggle_recording = cli_args.iter().any(|a| a == "--toggle-recording");

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--start-hidden"]),
        ))
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if argv.iter().any(|a| a == "--toggle-recording") {
                toggle_recording_async(app.clone());
            } else {
                show_main_window(app);
            }
        }))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state() != ShortcutState::Pressed {
                        return;
                    }
                    let cfg = app
                        .try_state::<ActiveShortcuts>()
                        .and_then(|s| s.0.lock().ok().map(|g| g.clone()))
                        .unwrap_or_default();
                    if let Ok(rec) = cfg.toggle_recording.parse::<Shortcut>() {
                        if *shortcut == rec {
                            toggle_recording_async(app.clone());
                            return;
                        }
                    }
                    if let Ok(snap) = cfg.quick_screenshot.parse::<Shortcut>() {
                        if *shortcut == snap {
                            capture_screenshot_async(app.clone());
                            return;
                        }
                    }
                    if let Ok(ann) = cfg.quick_annotate.parse::<Shortcut>() {
                        if *shortcut == ann {
                            open_quick_annotate_async(app.clone());
                            return;
                        }
                    }
                    if let Ok(pause) = cfg.toggle_screen_pause.parse::<Shortcut>() {
                        if *shortcut == pause {
                            toggle_screen_pause_async(app.clone());
                            return;
                        }
                    }
                    if let Ok(dict) = cfg.toggle_dictation.parse::<Shortcut>() {
                        if *shortcut == dict {
                            toggle_dictation_async(app.clone());
                        }
                    }
                })
                .build(),
        )
        .setup(move |app| {
            let data_root = app.path().app_data_dir()?;
            let window_state_path = data_root.join("window_state.json");
            let emitter = Arc::new(TauriEmitter(app.handle().clone()));
            let backend = AppBackend::open(data_root, emitter).map_err(std::io::Error::other)?;
            AppBackend::start_idle_reaper(&backend);
            AppBackend::start_settings_watcher(&backend);
            AppBackend::start_call_detector(&backend);
            AppBackend::start_calendar_brief_scheduler(&backend);
            start_tray_memory_reaper(app.handle().clone(), Arc::clone(&backend));
            let initial_view = backend.snapshot();
            let shortcut_enabled = initial_view.settings.global_shortcut_enabled;
            let shortcuts_cfg = initial_view.settings.shortcuts.clone();
            let screen_enabled =
                initial_view.settings.screen_capture.mode != ScreenCaptureMode::Off;
            let dictation_enabled = initial_view.settings.dictation_enabled;
            let start_hidden = cli_start_hidden || initial_view.settings.start_hidden;
            let autostart_enabled = initial_view.settings.autostart_enabled;
            let is_en = initial_view.settings.ui_language.eq_ignore_ascii_case("en");
            app.manage(ActiveShortcuts(Mutex::new(shortcuts_cfg.clone())));
            app.manage(backend);
            app.manage(WindowStateStore {
                path: window_state_path.clone(),
                last_saved: Mutex::new(None),
                main_hidden_since: Mutex::new(if start_hidden {
                    Some(std::time::Instant::now())
                } else {
                    None
                }),
            });
            if let Some(main_window) = app.get_webview_window("main") {
                restore_window_bounds(&main_window, &window_state_path);
                if start_hidden {
                    let _ = main_window.hide();
                }
            }

            let shortcut_hint = format_shortcut_hint(&shortcuts_cfg.toggle_recording);
            let snap_hint = format_shortcut_hint(&shortcuts_cfg.quick_screenshot);
            let pause_screen_hint = format_shortcut_hint(&shortcuts_cfg.toggle_screen_pause);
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
                    format!("Take Screenshot ({snap_hint})")
                } else {
                    format!("Сделать скриншот ({snap_hint})")
                },
                false,
                None::<&str>,
            )?;
            let pause_screen_item = MenuItem::with_id(
                app,
                "pause_screen",
                if is_en {
                    format!("Pause Screen Capture ({pause_screen_hint})")
                } else {
                    format!("Пауза экрана ({pause_screen_hint})")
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
                last_recording_icon: std::sync::atomic::AtomicBool::new(false),
                last_key: Mutex::new(None),
            });
            sync_tray_and_window(app.handle(), &initial_view);

            sync_global_shortcut(
                app.handle(),
                shortcut_enabled,
                screen_enabled,
                dictation_enabled,
                &shortcuts_cfg,
            );
            if autostart_enabled {
                sync_autostart(app.handle(), true);
            }
            if cli_toggle_recording {
                toggle_recording_async(app.handle().clone());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                match event {
                    WindowEvent::Resized(_) | WindowEvent::Moved(_) => {
                        save_window_bounds(window.app_handle(), false);
                    }
                    WindowEvent::Focused(true) => {
                        clear_main_hidden(window.app_handle());
                        if let Some(backend) = window.app_handle().try_state::<Arc<AppBackend>>() {
                            let backend = Arc::clone(backend.inner());
                            tauri::async_runtime::spawn_blocking(move || {
                                backend.sync_external_settings_and_emit();
                            });
                        }
                    }
                    WindowEvent::CloseRequested { api, .. } => {
                        save_window_bounds(window.app_handle(), true);
                        mark_main_hidden(window.app_handle());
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
            commands::save_live_memo,
            commands::add_live_bookmark,
            commands::get_upcoming_meetings,
            commands::generate_meeting_brief,
            commands::start_recording_for_meeting,
            commands::toggle_dictation,
            commands::cancel_dictation,
            commands::get_dictation_status,
            commands::get_dictation_history,
            commands::list_people,
            commands::re_transcribe,
            commands::analyze_recording,
            commands::run_ai_templates,
            commands::delete_ai_note,
            commands::update_ai_note,
            commands::enhance_user_notes,
            commands::export_ai_notes,
            commands::propose_ai_config,
            commands::get_ai_config_prompt,
            commands::get_mcp_config_snippet,
            commands::pick_export_folder,
            commands::pick_template_markdown,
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
            commands::list_audio_inputs,
            commands::import_audio_files,
            commands::pick_and_import_audio_files,
            commands::pick_custom_gguf_model,
            commands::unload_asr_model,
            commands::select_recording,
            commands::rename_recording,
            commands::delete_recording,
            commands::set_recording_project,
            commands::update_user_notes,
            commands::search_recordings,
            commands::copy_transcript,
            commands::copy_analysis,
            commands::copy_full_note,
            commands::copy_result_path,
            commands::open_result_folder,
            commands::update_settings,
            commands::download_model,
            commands::download_engine,
            commands::download_sherpa_engine,
            commands::download_diarization_model,
            commands::pick_diarization_file,
            commands::test_diarization_endpoint,
            commands::get_storage_usage,
            commands::delete_storage_items,
            commands::cancel_download,
            commands::check_preflight,
            commands::copy_diagnostics,
            commands::open_permission_settings,
            commands::ask_voxi,
            commands::cancel_ask,
            commands::list_ask_sessions,
            commands::get_ask_session,
            commands::delete_ask_session,
            commands::export_obsidian,
            commands::check_updates,
            commands::install_update,
            commands::open_external_url,
            commands::dismiss_detected_call,
            commands::ignore_call_detection_app,
            commands::test_webhook,
            commands::capture_screenshot_now,
            commands::toggle_screen_capture_pause,
            commands::update_screenshot_annotations,
            commands::set_screenshot_status,
            commands::delete_screenshot,
            commands::copy_screenshot_image,
            commands::open_quick_annotate_hud,
            commands::get_live_screenshot_context,
            commands::save_live_screenshot_annotations,
            commands::analyze_screenshot_visual,
        ])
        .build(tauri::generate_context!())?;

    app.run(|handle, event| match event {
        RunEvent::ExitRequested { api, .. } => {
            if !EXIT_ALLOWED.load(Ordering::SeqCst) {
                if let Some(backend) = handle.try_state::<Arc<AppBackend>>() {
                    let is_rec = backend.is_recording();
                    let tray_saver = backend.is_tray_memory_saver_enabled();
                    if is_rec {
                        api.prevent_exit();
                        quit_gracefully(handle);
                    } else if tray_saver {
                        api.prevent_exit();
                    }
                }
            }
        }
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
        let defaults = crate::state::ShortcutsSettings::default();
        for raw in [
            defaults.toggle_recording.as_str(),
            defaults.quick_screenshot.as_str(),
            defaults.quick_annotate.as_str(),
            defaults.toggle_screen_pause.as_str(),
            defaults.toggle_dictation.as_str(),
        ] {
            let parsed: Result<tauri_plugin_global_shortcut::Shortcut, _> = raw.parse();
            assert!(parsed.is_ok(), "invalid shortcut {raw}: {parsed:?}");
        }
    }
}
